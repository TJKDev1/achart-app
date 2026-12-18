use std::fs;
use std::path::{Path, PathBuf};

use achart_desktop::{
    Choice, Host, InstallError, LogicalSize, ManagerRequest, ManagerStage, PermissionPrompt,
    PluginFolder, RowState,
};
use achart_draw::Command;
use achart_draw::input::{Input, Key, KeyEvent, KeyState, Modifiers, NamedKey};
use achart_draw::theme::{Mode, Theme};
use achart_host::manifest::Permission;

use super::{Origin, Shown, Trust};
use crate::bundled;
use crate::installed::{self, approved};
use crate::test_support::{
    FEED_ID, PROVIDER_ID, empty_folder, feed_wasm, host_with_sample, provider_wasm, sample_wasm,
    user_wasm,
};

/// A host with the sample source, the trust screens for plugins installed in `folder`, and
/// the feed's module written to a file there.
fn setup(folder: &Path) -> (Host, Trust, PathBuf) {
    let host = host_with_sample(&folder.join("workspace"));
    let trust = Trust::new(installs(folder), bundled::table());
    let file = folder.join("feed.wasm");
    fs::write(&file, feed_wasm()).unwrap();
    (host, trust, file)
}

fn installs(folder: &Path) -> PluginFolder {
    installed::folder_in(folder)
}

fn prompt(trust: &mut Trust) -> &mut PermissionPrompt {
    match &mut trust.shown {
        Some(Shown::Install { prompt, .. } | Shown::Review { prompt, .. }) => prompt,
        Some(Shown::Manager(_)) | None => panic!("no prompt is open"),
    }
}

/// What the user approved for the feed, as the next start reads it.
fn stored(folder: &Path) -> Option<Vec<Permission>> {
    let plugin = installs(folder).plugin(FEED_ID).unwrap()?;
    Some(approved(&plugin))
}

fn host_name() -> Permission {
    Permission::Net(vec!["api.example.com".into()])
}

#[test]
fn approving_an_install_installs_the_plugin_and_loads_it() {
    let folder = empty_folder("install");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    assert!(!trust.settle(&mut host), "the user hasn't decided yet");
    prompt(&mut trust).approve();
    assert!(trust.settle(&mut host), "decided");
    assert!(!trust.is_open(), "the prompt closed");
    assert!(host.manifest(FEED_ID).is_some(), "loaded at once");
    assert_eq!(
        stored(&folder),
        Some(vec![
            host_name(),
            Permission::Secrets(vec!["feed-key".into()]),
            Permission::Storage
        ]),
        "every permission, as the prompt starts"
    );
}

#[test]
fn refusing_an_install_installs_nothing() {
    let folder = empty_folder("refuse");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    prompt(&mut trust).refuse();
    assert!(trust.settle(&mut host), "decided");
    assert_eq!(stored(&folder), None, "not installed");
    assert!(host.manifest(FEED_ID).is_none(), "not loaded");
}

#[test]
fn a_refused_permission_stays_refused_on_the_next_install() {
    let folder = empty_folder("remember");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    assert!(
        prompt(&mut trust).choose(0, Choice::Refuse),
        "the host refused"
    );
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(
        stored(&folder),
        Some(vec![
            Permission::Secrets(vec!["feed-key".into()]),
            Permission::Storage
        ]),
        "the host left out"
    );
    trust.start_install(&file).unwrap();
    assert_eq!(
        prompt(&mut trust).items()[0].choice,
        Choice::Refuse,
        "the prompt starts from the user's answer"
    );
}

#[test]
fn a_bundled_plugin_cant_be_installed() {
    let folder = empty_folder("bundled-id");
    let (_, mut trust, _) = setup(&folder);
    let file = folder.join("sample.wasm");
    fs::write(&file, sample_wasm()).unwrap();
    let error = trust.start_install(&file).unwrap_err();
    assert!(error.contains("bundles"), "says why: {error}");
    assert!(!trust.is_open(), "no prompt");
}

#[test]
fn a_file_that_isnt_a_plugin_cant_be_installed() {
    let folder = empty_folder("not-a-plugin");
    let (_, mut trust, _) = setup(&folder);
    let file = folder.join("notes.wasm");
    fs::write(&file, b"not wasm").unwrap();
    assert!(trust.start_install(&file).is_err(), "refused");
    assert!(!trust.is_open(), "no prompt");
}

#[test]
fn reviewing_in_the_manager_saves_the_new_answer_and_returns_to_it() {
    let folder = empty_folder("review");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);

    trust.open_manager().unwrap();
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager is open");
    };
    assert_eq!(manager.rows().len(), 1, "the feed is listed");
    trust.request(&host, ManagerRequest::Review(FEED_ID.into()));
    assert!(
        matches!(trust.shown, Some(Shown::Review { .. })),
        "the prompt opened"
    );
    prompt(&mut trust).choose(2, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert!(
        matches!(trust.shown, Some(Shown::Manager(_))),
        "back in the manager"
    );
    assert_eq!(
        stored(&folder),
        Some(vec![
            host_name(),
            Permission::Secrets(vec!["feed-key".into()])
        ]),
        "storage refused"
    );
}

#[test]
fn a_review_from_the_picker_closes_and_reports_a_change_of_grants() {
    let folder = empty_folder("review-picker");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(trust.take_regranted(), None, "an install isn't a review");

    trust.review(FEED_ID).unwrap();
    assert!(matches!(
        trust.shown,
        Some(Shown::Review {
            from: Origin::Picker,
            ..
        })
    ));
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert!(!trust.is_open(), "the picker shows again, not the manager");
    assert_eq!(
        trust.take_regranted(),
        None,
        "the same answer changes nothing"
    );

    trust.review(FEED_ID).unwrap();
    prompt(&mut trust).choose(0, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(trust.take_regranted().as_deref(), Some(FEED_ID));
    assert_eq!(trust.take_regranted(), None, "once");

    trust.review(FEED_ID).unwrap();
    prompt(&mut trust).choose(0, Choice::Allow);
    prompt(&mut trust).refuse();
    trust.settle(&mut host);
    assert!(!trust.is_open());
    assert_eq!(trust.take_regranted(), None, "Escape keeps the grants");
}

#[test]
fn the_picker_cant_review_a_bundled_or_missing_plugin() {
    let folder = empty_folder("review-picker-none");
    let (_, mut trust, _) = setup(&folder);
    let bundled = trust.review(bundled::SAMPLE_SOURCE).unwrap_err();
    assert!(bundled.contains("bundles"), "{bundled}");
    let missing = trust.review(FEED_ID).unwrap_err();
    assert!(missing.contains("isn't installed"), "{missing}");
    assert!(!trust.is_open());
}

#[test]
fn removing_in_the_manager_deletes_the_install() {
    let folder = empty_folder("remove");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    trust.open_manager().unwrap();
    trust.request(&host, ManagerRequest::Remove(FEED_ID.into()));
    assert!(
        matches!(
            installs(&folder).plugin(FEED_ID),
            Ok(None) | Err(InstallError::NotInstalled(_))
        ),
        "removed"
    );
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager stays open");
    };
    assert!(manager.rows().is_empty(), "and lists nothing");
    assert_eq!(
        trust.take_removed().as_deref(),
        Some(FEED_ID),
        "the app hears of it"
    );
    assert_eq!(trust.take_removed(), None, "once");
    trust.request(&host, ManagerRequest::Close);
    assert!(!trust.is_open(), "closed");
}

#[test]
fn removing_a_plugin_others_need_asks_first_then_removes_it_anyway() {
    let folder = empty_folder("remove-needed");
    let (mut host, mut trust, _) = setup(&folder);
    for (name, wasm) in [
        ("provider.wasm", provider_wasm()),
        ("user.wasm", user_wasm()),
    ] {
        let file = folder.join(name);
        fs::write(&file, wasm).unwrap();
        trust.start_install(&file).unwrap();
        prompt(&mut trust).approve();
        trust.settle(&mut host);
    }
    trust.open_manager().unwrap();
    trust.request(&host, ManagerRequest::Remove(PROVIDER_ID.into()));
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager stays open");
    };
    assert_eq!(
        manager.stage(),
        &ManagerStage::ConfirmRemove {
            id: PROVIDER_ID.into(),
            left_without: vec!["test.user".into()],
        },
        "asks, naming the plugin left without it"
    );
    assert!(
        installs(&folder).plugin(PROVIDER_ID).unwrap().is_some(),
        "still installed"
    );
    trust.request(&host, ManagerRequest::RemoveAnyway(PROVIDER_ID.into()));
    assert!(
        installs(&folder).plugin(PROVIDER_ID).unwrap().is_none(),
        "removed"
    );
}

#[test]
fn the_manager_lists_a_plugin_nobody_decided_on_for_review() {
    let folder = empty_folder("needs-review");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    fs::remove_file(installs(&folder).folder().join(FEED_ID).join("grants")).unwrap();
    trust.open_manager().unwrap();
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager is open");
    };
    assert!(
        matches!(
            manager.rows()[0].state,
            RowState::Ready { decided: false, .. }
        ),
        "listed as undecided"
    );
}

fn has_text(commands: &[Command], needle: &str) -> bool {
    commands.iter().any(|command| {
        if let Command::Text { content, .. } = command {
            content.contains(needle)
        } else if let Command::Clip { commands, .. } = command {
            has_text(commands, needle)
        } else {
            false
        }
    })
}

#[test]
fn trust_screens_draw_and_handle_input_while_open() {
    let folder = empty_folder("trust-draw-input");
    let (mut host, mut trust, file) = setup(&folder);
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(800, 600);
    let escape = Input::Key(KeyEvent {
        key: Key::Named(NamedKey::Escape),
        unmodified: Key::Named(NamedKey::Escape),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    });
    assert!(
        trust.draw(&theme, size, host.measurer()).is_empty(),
        "nothing draws while closed"
    );
    assert!(
        !trust.input(&mut host, &escape, &theme, size),
        "closed screen takes no input"
    );

    trust.start_install(&file).unwrap();
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(has_text(&drawn, FEED_ID), "the prompt draws the plugin id");
    assert!(
        trust.input(&mut host, &escape, &theme, size),
        "Escape closes the prompt and redraws"
    );
    assert!(!trust.is_open(), "Escape refused and closed the prompt");

    trust.open_manager().unwrap();
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(has_text(&drawn, ""), "the manager draws text");
    assert!(
        !trust.input(&mut host, &escape, &theme, size),
        "Escape does nothing on the manager's list"
    );
    assert!(trust.is_open(), "the manager stays open");
}
