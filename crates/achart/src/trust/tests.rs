use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use achart_core::Settings;
use achart_desktop::{
    CatalogRestart, Choice, Host, InstallError, LogicalSize, ManagerRequest, ManagerStage,
    PermissionPrompt, PluginFolder, Regranted, RowState, TrustMark, WindowKey, YourDefaults,
};
use achart_draw::input::{NamedKey, TextEvent};
use achart_draw::theme::{Mode, Theme};
use achart_draw::{Color, Command, Paint, Rect};
use achart_host::manifest::Permission;

use super::{Ended, ManagerClock, Origin, RemovalOutcome, Shown, Trust};
use crate::bundled;
use crate::installed::{self, approved};
use crate::test_support::{
    CATALOG_ID, FEED_ID, PROVIDER_ID, broken_feed_wasm, catalog_wasm, empty_folder, feed_wasm,
    finish_loads, host_with_sample, kraken_wasm, long_id_tool_wasm, moving_average_wasm,
    named_key_press, provider_wasm, sample_wasm, series_feed_wasm, shell_wasm,
    tool_and_node_feed_wasm, tool_feed_wasm, trendline_wasm, user_wasm, volume_wasm,
};
use crate::trust_mark;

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
        Some(Shown::Setup { .. } | Shown::Manager(_)) | None => panic!("no prompt is open"),
    }
}

/// What the user approved for the feed, as the next start reads it.
fn stored(folder: &Path) -> Option<Vec<Permission>> {
    let plugin = installs(folder).plugin(FEED_ID).unwrap()?;
    Some(approved(&plugin))
}

/// Finishes the load of the install `trust` began, as the event loop does, and says whether
/// the plugin loaded.
fn load(host: &mut Host, trust: &mut Trust) -> bool {
    assert!(
        trust.installing.keys().any(|id| host.is_compiling(id)),
        "no install started a load"
    );
    let loaded = finish_loads(host, 1);
    trust
        .install_ended(host, &loaded[0])
        .expect("an install began it")
        .loaded
}

fn host_name() -> Permission {
    Permission::Net(vec!["api.example.com".into()])
}

#[test]
fn approving_an_install_installs_the_plugin_and_loads_it() {
    let folder = empty_folder("install");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&host, &file).unwrap();
    assert!(!trust.settle(&mut host), "the user hasn't decided yet");
    prompt(&mut trust).approve();
    assert!(trust.settle(&mut host), "decided");
    assert!(!trust.is_open(), "the prompt closed");
    assert!(host.is_compiling(FEED_ID), "it compiles on a worker");
    assert!(host.manifest(FEED_ID).is_none(), "not loaded yet");
    assert!(load(&mut host, &mut trust), "loaded once it compiled");
    assert!(host.manifest(FEED_ID).is_some(), "loaded");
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
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).refuse();
    assert!(trust.settle(&mut host), "decided");
    assert_eq!(stored(&folder), None, "not installed");
    assert!(host.manifest(FEED_ID).is_none(), "not loaded");
}

#[test]
fn a_refused_permission_stays_refused_on_the_next_install() {
    let folder = empty_folder("remember");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&host, &file).unwrap();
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
    trust.start_install(&host, &file).unwrap();
    assert_eq!(
        prompt(&mut trust).items()[0].choice,
        Choice::Refuse,
        "the prompt starts from the user's answer"
    );
}

#[test]
fn a_bundled_plugin_cant_be_installed() {
    let folder = empty_folder("bundled-id");
    let (mut host, mut trust, _) = setup(&folder);
    let file = folder.join("sample.wasm");
    fs::write(&file, sample_wasm()).unwrap();
    let error = trust.start_install(&host, &file).unwrap_err();
    assert!(error.contains("bundles"), "says why: {error}");
    assert!(!trust.is_open(), "no prompt");

    // An older app may have installed this id before it was bundled.
    let id = bundled::SAMPLE_SOURCE;
    let copy = installs(&folder).folder().join(id);
    fs::create_dir_all(&copy).unwrap();
    fs::copy(file, copy.join("plugin.wasm")).unwrap();
    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(id.into()));
    assert!(!copy.exists(), "the skipped install is gone");
    assert!(host.manifest(id).is_some(), "the bundled source stays");
    assert_eq!(trust.take_removed(), None, "it keeps its pin");
}

#[test]
fn a_file_that_isnt_a_plugin_cant_be_installed() {
    let folder = empty_folder("not-a-plugin");
    let (host, mut trust, _) = setup(&folder);
    let file = folder.join("notes.wasm");
    fs::write(&file, b"not wasm").unwrap();
    assert!(trust.start_install(&host, &file).is_err(), "refused");
    assert!(!trust.is_open(), "no prompt");
}

#[test]
fn the_manager_lists_the_bundled_plugins_that_loaded_and_asks_the_app_to_change_them() {
    let folder = empty_folder("manager-bundled");
    let (mut host, mut trust, _) = setup(&folder);
    let grants = [
        Permission::Net(bundled::KRAKEN_HOSTS.iter().map(|&h| h.into()).collect()),
        Permission::Storage,
    ];
    host.load_plugin(&kraken_wasm(), &grants).unwrap();
    host.load_plugin(&shell_wasm(), &[]).unwrap();
    host.load_series_plugin(&volume_wasm()).unwrap();
    host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    trust.open_manager(&host).unwrap();
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager is open");
    };
    let rows: Vec<_> = manager
        .bundled()
        .iter()
        .map(|row| {
            (
                row.id.as_str(),
                row.kind.as_str(),
                row.required,
                row.granted.len(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (bundled::SAMPLE_SOURCE, "Data", false, 0),
            (bundled::KRAKEN_SOURCE, "Data", false, 2),
            (bundled::CANDLES, "Series", true, 0),
            (bundled::VOLUME, "Series", false, 0),
            (bundled::MOVING_AVERAGE, "Indicator", false, 0),
            (bundled::SHELL_DEFAULT, "Layout", true, 0),
        ],
        "loaded plugins in table order, with their grants; line was not loaded"
    );
    assert!(
        manager.bundled().iter().all(|row| !row.version.is_empty()),
        "each with its version"
    );
    assert!(manager.rows().is_empty(), "nothing installed");
    trust.request(&mut host, ManagerRequest::RestoreDefaults);
    assert!(trust.is_open(), "the manager stays open");
    assert_eq!(
        trust.take_bundled_request(),
        Some(ManagerRequest::RestoreDefaults)
    );
    assert_eq!(trust.take_bundled_request(), None, "once");
    trust.request(&mut host, ManagerRequest::Install);
    assert!(!trust.is_open());
    let message = trust.take_manager_message().unwrap();
    assert!(message.contains("achart --install plugin.wasm"));
}

#[test]
fn reviewing_in_the_manager_saves_the_new_answer_and_returns_to_it() {
    let folder = empty_folder("review");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);

    trust.open_manager(&host).unwrap();
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager is open");
    };
    assert_eq!(manager.rows().len(), 1, "the feed is listed");
    trust.request(&mut host, ManagerRequest::Review(FEED_ID.into()));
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
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    load(&mut host, &mut trust);
    assert_eq!(trust.take_regranted(), None, "an install isn't a review");

    trust.review(&host, FEED_ID).unwrap();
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

    trust.review(&host, FEED_ID).unwrap();
    prompt(&mut trust).choose(0, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(
        trust.take_regranted(),
        Some((FEED_ID.into(), Regranted::default())),
        "no catalog of it runs"
    );
    assert_eq!(trust.take_regranted(), None, "once");

    trust.review(&host, FEED_ID).unwrap();
    prompt(&mut trust).choose(0, Choice::Allow);
    prompt(&mut trust).refuse();
    trust.settle(&mut host);
    assert!(!trust.is_open());
    assert_eq!(trust.take_regranted(), None, "Escape keeps the grants");
}

#[test]
fn the_picker_cant_review_a_bundled_or_missing_plugin() {
    let folder = empty_folder("review-picker-none");
    let (host, mut trust, _) = setup(&folder);
    let bundled = trust.review(&host, bundled::SAMPLE_SOURCE).unwrap_err();
    assert!(bundled.contains("bundles"), "{bundled}");
    let missing = trust.review(&host, FEED_ID).unwrap_err();
    assert!(missing.contains("isn't installed"), "{missing}");
    assert!(!trust.is_open());
}

#[test]
fn removing_in_the_manager_deletes_the_install() {
    let folder = empty_folder("remove");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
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
        trust.take_removed().map(|removed| removed.id).as_deref(),
        Some(FEED_ID),
        "the app hears of it"
    );
    assert_eq!(trust.take_removed(), None, "once");
    trust.request(&mut host, ManagerRequest::Close);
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
        trust.start_install(&host, &file).unwrap();
        prompt(&mut trust).approve();
        trust.settle(&mut host);
        load(&mut host, &mut trust);
    }
    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(PROVIDER_ID.into()));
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
    trust.request(&mut host, ManagerRequest::RemoveAnyway(PROVIDER_ID.into()));
    assert!(
        installs(&folder).plugin(PROVIDER_ID).unwrap().is_none(),
        "removed"
    );
    assert!(
        host.manifest(PROVIDER_ID).is_some(),
        "still needed until quit"
    );
    assert!(!trust.is_open(), "the notice is visible");
}

#[test]
fn the_manager_lists_a_plugin_nobody_decided_on_for_review() {
    let folder = empty_folder("needs-review");
    let (mut host, mut trust, file) = setup(&folder);
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    fs::remove_file(installs(&folder).folder().join(FEED_ID).join("grants")).unwrap();
    trust.open_manager(&host).unwrap();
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
    let escape = named_key_press(NamedKey::Escape);
    assert!(
        trust.draw(&theme, size, host.measurer()).is_empty(),
        "nothing draws while closed"
    );
    assert!(
        !trust.input(&mut host, &escape, &theme, size),
        "closed screen takes no input"
    );

    trust.start_install(&host, &file).unwrap();
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(has_text(&drawn, FEED_ID), "the prompt draws the plugin id");
    assert!(
        trust.input(&mut host, &escape, &theme, size),
        "Escape closes the prompt and redraws"
    );
    assert!(!trust.is_open(), "Escape refused and closed the prompt");

    trust.open_manager(&host).unwrap();
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(has_text(&drawn, ""), "the manager draws text");
    assert!(
        trust.input(&mut host, &escape, &theme, size),
        "Escape closes the manager and redraws"
    );
    assert!(!trust.is_open(), "the manager closed");
}

#[test]
fn trust_mark_is_passed_to_install_review_and_manager_screens() {
    let folder = empty_folder("trust-mark-screens");
    let (mut host, mut trust, file) = setup(&folder);
    let mark = TrustMark::new("◆", Color::rgb(11, 114, 133)).unwrap();
    host.set_trust_mark(Some(mark.clone()));
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(800, 600);
    let draws_mark = |cmds: &[Command]| {
        has_text(cmds, mark.symbol()) && cmds.iter().any(|cmd| {
            matches!(cmd, Command::FillRects { color, .. } | Command::FillTriangles { color, .. }
                    if *color == Paint::Color(mark.color()))
        })
    };

    trust.start_install(&host, &file).unwrap();
    assert!(
        draws_mark(&trust.draw(&theme, size, host.measurer())),
        "install prompt draws the trust mark"
    );
    prompt(&mut trust).approve();
    assert!(trust.settle(&mut host), "approved install settles");

    trust.open_manager(&host).unwrap();
    assert!(
        draws_mark(&trust.draw(&theme, size, host.measurer())),
        "plugin manager draws the trust mark"
    );

    trust.review(&host, FEED_ID).unwrap();
    assert!(
        draws_mark(&trust.draw(&theme, size, host.measurer())),
        "review prompt draws the trust mark"
    );
}

#[test]
fn failed_trust_mark_save_keeps_setup_open_with_error_and_defers_install() {
    let folder = empty_folder("trust-mark-save-fail");
    let (mut host, mut trust, file) = setup(&folder);
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(900, 700);
    let bad_path = folder.join("blocked");
    fs::create_dir(&bad_path).unwrap();

    trust.open_setup(bad_path, Some(file));
    assert!(
        trust.input(&mut host, &named_key_press(NamedKey::Enter), &theme, size),
        "failed save redraws with an error"
    );
    assert!(
        matches!(trust.shown, Some(Shown::Setup { .. })),
        "setup stays open instead of advancing to install"
    );
    assert!(
        host.trust_mark().is_none(),
        "unsaved mark is not given to the host"
    );
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(
        has_text(&drawn, "Couldn't save"),
        "short error label appears on the setup screen"
    );
}

#[test]
fn confirming_setup_saves_mark_updates_host_and_opens_deferred_install() {
    let folder = empty_folder("trust-mark-first-start");
    let (mut host, mut trust, file) = setup(&folder);
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(900, 700);
    let mark_path = trust_mark::path_in(&folder);

    trust.open_setup(mark_path.clone(), Some(file));
    let drawn = trust.draw(&theme, size, host.measurer());
    assert!(
        has_text(&drawn, "Choose trust mark"),
        "setup draws its heading"
    );
    assert!(
        !trust.text(&mut host, &TextEvent::Commit(String::new()), &theme),
        "empty IME commit with no focused field changes nothing"
    );
    assert!(
        trust.input(&mut host, &named_key_press(NamedKey::Enter), &theme, size),
        "Enter confirms setup and redraws"
    );
    let saved = trust_mark::load(&mark_path)
        .unwrap()
        .expect("trust-mark.toml written on confirm");
    assert_eq!(host.trust_mark(), Some(&saved), "host receives saved mark");
    assert!(
        matches!(trust.shown, Some(Shown::Install { .. })),
        "deferred --install opens right after setup confirms"
    );
    let install_draw = trust.draw(&theme, size, host.measurer());
    assert!(
        has_text(&install_draw, saved.symbol()),
        "install prompt draws the newly saved trust mark"
    );
}

#[test]
fn a_review_from_the_manager_applies_to_the_running_catalog_at_once() {
    let folder = empty_folder("review-manager-catalog");
    let (mut host, mut trust, _) = setup(&folder);
    let file = folder.join("catalog.wasm");
    fs::write(&file, catalog_wasm()).unwrap();
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).choose(0, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    load(&mut host, &mut trust);
    let defaults = YourDefaults {
        version: 1,
        values: &Settings::new(),
        variants: &[],
    };
    host.open_catalog(CATALOG_ID, defaults).unwrap();

    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Review(CATALOG_ID.into()));
    prompt(&mut trust).choose(0, Choice::Allow);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert!(
        matches!(trust.shown, Some(Shown::Manager(_))),
        "the manager opens again"
    );
    assert_eq!(
        trust
            .take_regranted()
            .map(|(id, regranted)| (id, regranted.catalog)),
        Some((CATALOG_ID.into(), CatalogRestart::Restarted)),
        "the catalog started again with storage, not at the next start"
    );
}

/// Opens the install prompt for `file` and approves every permission.
fn approve_install(host: &mut Host, trust: &mut Trust, file: &Path) {
    trust.start_install(host, file).unwrap();
    prompt(trust).approve();
    assert!(trust.settle(host), "decided");
}

#[test]
fn an_install_shows_in_its_window_until_it_loads() {
    let folder = empty_folder("install-window");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    let window = WindowKey(4);
    assert_eq!(trust.take_began(window), Some(window));
    assert_eq!(trust.take_began(window), None, "once");
    assert!(trust.installs_in(window));
    assert!(!trust.installs_in(WindowKey(5)));
    let loaded = finish_loads(&mut host, 1);
    assert_eq!(
        trust.install_ended(&host, &loaded[0]),
        Some(Ended {
            window: Some(window),
            loaded: true
        }),
        "the window that showed it, and it loaded"
    );
    assert!(!trust.installs_in(window), "it ended");
    assert_eq!(trust.install_ended(&host, &loaded[0]), None, "ended once");
}

#[test]
fn a_switch_of_workspace_forgets_the_window_of_an_install() {
    let folder = empty_folder("install-forget");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    let window = WindowKey(4);
    assert_eq!(trust.take_began(window), Some(window));
    trust.forget_windows();
    assert!(!trust.installs_in(window));
    let loaded = finish_loads(&mut host, 1);
    assert_eq!(
        trust.install_ended(&host, &loaded[0]),
        Some(Ended {
            window: None,
            loaded: true
        }),
        "it still ends, shown nowhere"
    );
}

#[test]
fn a_module_that_doesnt_compile_is_installed_but_not_loaded() {
    let folder = empty_folder("install-broken");
    let (mut host, mut trust, file) = setup(&folder);
    fs::write(&file, broken_feed_wasm()).unwrap();
    approve_install(&mut host, &mut trust, &file);
    assert!(!load(&mut host, &mut trust), "it didn't load");
    assert!(host.manifest(FEED_ID).is_none(), "nothing runs");
    assert!(stored(&folder).is_some(), "the install stays for review");
}

#[test]
fn a_plugin_that_cant_start_loading_ends_its_install_at_once() {
    let folder = empty_folder("install-not-a-node");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    trust.take_began(WindowKey(2));
    fs::write(&file, series_feed_wasm()).unwrap();
    approve_install(&mut host, &mut trust, &file);
    assert!(!host.is_compiling(FEED_ID), "the first stopped");
    assert_eq!(trust.take_began(WindowKey(2)), None, "nothing compiles");
    assert_eq!(
        trust.take_cancelled(),
        Some(WindowKey(2)),
        "the window that showed the first hears of it"
    );
    assert!(!trust.installs_in(WindowKey(2)));
}

#[test]
fn the_manager_lists_a_bundled_tool_that_loaded_by_its_name() {
    let folder = empty_folder("manager-tool");
    let (mut host, trust, _) = setup(&folder);
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    let manifest = achart_host::read_manifest(&trendline_wasm()).unwrap();
    let mut trust = trust.with_modules(crate::test_support::bundled_folder(&folder));
    trust.open_manager(&host).unwrap();
    let Some(Shown::Manager(manager)) = &trust.shown else {
        panic!("the manager is open");
    };
    let mut rows = manager.bundled().iter();
    let row = rows.find(|row| row.id == bundled::TRENDLINE).unwrap();
    assert_eq!(row.name, "Trend line");
    assert_eq!(row.kind, "Tool");
    assert_eq!(row.version, manifest.version);
    assert!(!row.required && row.granted.is_empty());
}

#[test]
fn an_installed_tool_loads_at_once_and_unloads_when_removed() {
    let folder = empty_folder("install-tool");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    trust.take_began(WindowKey(2));
    fs::write(&file, tool_feed_wasm()).unwrap();
    approve_install(&mut host, &mut trust, &file);
    assert_eq!(
        trust.take_cancelled(),
        Some(WindowKey(2)),
        "the earlier file with its id stopped compiling"
    );
    assert!(host.finish_loads().is_empty());
    assert_eq!(trust.take_tool_loaded(), Some(true));
    assert_eq!(trust.take_tool_loaded(), None, "once");
    host.set_active_tool(Some(FEED_ID)).unwrap();

    approve_install(&mut host, &mut trust, &file);
    assert_eq!(
        trust.take_tool_loaded(),
        None,
        "one that runs already keeps its module until the next start"
    );

    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
    assert_eq!(host.active_tool(), None);
    assert!(host.set_active_tool(Some(FEED_ID)).is_err(), "it's gone");
    assert_eq!(
        trust.take_removed().unwrap().outcome,
        RemovalOutcome::Stopped
    );
}

#[test]
fn a_plugin_that_replaces_a_running_tool_waits_for_the_next_start() {
    let folder = empty_folder("install-over-tool");
    let (mut host, mut trust, file) = setup(&folder);
    host.load_tool_plugin(&tool_feed_wasm()).unwrap();
    approve_install(&mut host, &mut trust, &file);
    assert!(!host.is_compiling(FEED_ID), "the tool runs under its id");
    assert_eq!(trust.take_began(WindowKey(1)), None);
    assert!(stored(&folder).is_some(), "installed for the next start");
    host.set_active_tool(Some(FEED_ID)).unwrap();
}

#[test]
fn a_tool_the_app_cant_run_isnt_installed() {
    let folder = empty_folder("install-bad-tool");
    let (host, mut trust, file) = setup(&folder);
    for (wasm, reason) in [
        (long_id_tool_wasm(), "too long"),
        (tool_and_node_feed_wasm(), "another role"),
    ] {
        fs::write(&file, wasm).unwrap();
        let error = trust.start_install(&host, &file).unwrap_err();
        assert!(error.contains(reason), "{error}");
        assert!(!trust.is_open(), "no prompt to approve it in");
    }
}

#[test]
fn a_tool_that_doesnt_compile_ends_its_install_as_failed() {
    let folder = empty_folder("install-broken-tool");
    let (mut host, mut trust, file) = setup(&folder);
    let mut broken = tool_feed_wasm();
    // Section 1 (types) again, 1 byte long, holding 0 types.
    broken.extend_from_slice(&[1, 1, 0]);
    fs::write(&file, broken).unwrap();
    approve_install(&mut host, &mut trust, &file);
    assert_eq!(trust.take_tool_loaded(), Some(false));
    assert!(stored(&folder).is_some(), "the install stays for review");
}

#[test]
fn a_second_install_while_the_first_compiles_loads_with_its_answers() {
    let folder = empty_folder("install-twice");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    assert_eq!(trust.take_began(WindowKey(1)), Some(WindowKey(1)));
    trust.start_install(&host, &file).unwrap();
    prompt(&mut trust).choose(2, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(
        trust.take_began(WindowKey(2)),
        Some(WindowKey(1)),
        "it shows where the first did"
    );
    let loaded = finish_loads(&mut host, 1);
    assert_eq!(loaded.len(), 1, "the first load was cancelled");
    assert!(trust.install_ended(&host, &loaded[0]).unwrap().loaded);
    let grants = host.grants(FEED_ID).unwrap();
    assert!(
        !grants.allows(&Permission::Storage),
        "with the narrower answers"
    );
    assert!(grants.allows(&host_name()));
}

#[test]
fn a_review_while_an_install_compiles_loads_it_with_the_new_answers() {
    let folder = empty_folder("install-review");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    trust.review(&host, FEED_ID).unwrap();
    prompt(&mut trust).choose(2, Choice::Refuse);
    prompt(&mut trust).approve();
    trust.settle(&mut host);
    assert_eq!(trust.take_regranted(), None, "nothing runs to regrant");
    assert!(host.is_compiling(FEED_ID), "it compiles again");
    assert!(load(&mut host, &mut trust), "and loads");
    let grants = host.grants(FEED_ID).unwrap();
    assert!(!grants.allows(&Permission::Storage), "without storage");
    assert!(grants.allows(&host_name()), "with the rest");
}

#[test]
fn removing_a_plugin_while_it_compiles_cancels_its_load() {
    let folder = empty_folder("install-remove");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    trust.take_began(WindowKey(3));
    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
    assert!(!host.is_compiling(FEED_ID), "cancelled");
    assert_eq!(
        trust.take_cancelled(),
        Some(WindowKey(3)),
        "the window hears of it"
    );
    assert_eq!(trust.take_cancelled(), None, "once");
    assert_eq!(
        trust.take_removed().map(|removed| removed.id).as_deref(),
        Some(FEED_ID)
    );
}

#[test]
fn removing_a_running_plugin_unloads_it() {
    let folder = empty_folder("remove-running");
    let (mut host, mut trust, file) = setup(&folder);
    approve_install(&mut host, &mut trust, &file);
    trust.take_began(WindowKey(3));
    load(&mut host, &mut trust);
    trust.open_manager(&host).unwrap();
    trust.request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
    assert_eq!(trust.take_cancelled(), None);
    assert!(host.manifest(FEED_ID).is_none(), "unloaded at once");
}

#[test]
fn the_manager_takes_typed_text_at_the_middle_of_its_window() {
    let folder = empty_folder("manager-text-area");
    let (host, mut trust, _) = setup(&folder);
    assert_eq!(trust.text_area(), None);
    trust.open_manager(&host).unwrap();
    let theme = Theme::new(Mode::Dark);
    let size = LogicalSize::new(800, 600);
    let _drawn = trust.draw(&theme, size, host.measurer());
    let area = trust.text_area().unwrap();
    let middle = Rect {
        x: 400.0,
        y: 300.0,
        width: 0.0,
        height: 0.0,
    };
    assert_eq!((area.field, area.caret), (middle, middle));
    trust.close_manager();
    assert!(!trust.is_open());
}

#[test]
fn a_manager_clock_reads_nanoseconds() {
    let clock = ManagerClock::at(|| 1_500_000_000);
    assert_eq!(clock.now(), Duration::from_millis(1500));
    assert_eq!(format!("{clock:?}"), "ManagerClock");
}
