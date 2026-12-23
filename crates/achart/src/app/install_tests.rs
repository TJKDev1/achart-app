//! Installs whose module compiles on a worker (engine #519): what the window shows while it
//! compiles and once it ends.

use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_core::Timestamp;
use achart_desktop::{
    Host, LogicalSize, ManagerRequest, MultiWindowApp, NewChart, PluginLoaded, WindowKey,
};
use achart_draw::input::{Input, Modifiers, PointerAction, PointerEvent};
use achart_draw::{Command, Point};

use super::AChart;
use super::tests::app;
use crate::picker::{NOTICE_FOR, Picker};
use crate::test_support::{
    CATALOG_ID, FEED_ID, SECOND_CATALOG_ID, broken_feed_wasm, catalog_wasm, commanded_feed_wasm,
    empty_folder, feed_wasm, finish_loads, second_catalog_wasm, tool_feed_wasm,
};
use crate::trust::Shown;
use crate::workspace;

const SIZE: LogicalSize<u32> = LogicalSize::new(800, 600);

/// Whether `window` draws the text `text`.
fn draws_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    app.draw(host, window, SIZE)
        .unwrap()
        .iter()
        .any(|command| matches!(command, Command::Text { content, .. } if content == text))
}

/// Opens the install prompt for `wasm`, approves it and carries the decision out at the next
/// input in `window`, as the user would.
fn install(app: &mut AChart, host: &mut Host, folder: &Path, window: WindowKey, wasm: &[u8]) {
    approve(app, host, folder, window, wasm);
    assert!(app.trust.installs_in(window), "the install started");
}

/// Approves the prompt for `wasm` in `window`, whatever its install then does.
fn approve(app: &mut AChart, host: &mut Host, folder: &Path, window: WindowKey, wasm: &[u8]) {
    let file = folder.join("plugin.wasm");
    fs::write(&file, wasm).unwrap();
    app.trust.start_install(host, &file).unwrap();
    let Some(Shown::Install { prompt, .. }) = &mut app.trust.shown else {
        panic!("the install prompt is open");
    };
    prompt.approve();
    move_pointer(app, host, window);
}

/// Moves the pointer in `window`, which carries out what the user decided in a prompt there.
fn move_pointer(app: &mut AChart, host: &mut Host, window: WindowKey) {
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(1.0, 1.0),
        modifiers: Modifiers::default(),
    });
    app.input(host, window, &moved, SIZE).unwrap();
}

/// Finishes the one load begun, as the event loop does, and passes it to the app. Returns
/// whether the windows should draw again.
fn finish(app: &mut AChart, host: &mut Host) -> bool {
    let loaded = finish_loads(host, 1).pop().unwrap();
    app.plugin_loaded(host, loaded).unwrap()
}

#[test]
fn an_install_shows_installing_until_it_loads() {
    let folder = empty_folder("app-install");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    assert!(!app.trust.is_open(), "the prompt closed");
    assert!(draws_text(&mut app, &mut host, window, "Installing"));
    app.before_step(&mut host, Timestamp(NOTICE_FOR + 1))
        .unwrap();
    app.before_step(&mut host, Timestamp(2 * NOTICE_FOR + 2))
        .unwrap();
    assert!(
        draws_text(&mut app, &mut host, window, "Installing"),
        "it stays while the module compiles"
    );

    assert!(finish(&mut app, &mut host), "draws again");
    assert!(host.manifest(FEED_ID).is_some(), "loaded");
    assert!(draws_text(&mut app, &mut host, window, "Installed"));
    assert!(!draws_text(&mut app, &mut host, window, "Installing"));
}

#[test]
fn an_install_that_doesnt_compile_says_so() {
    let folder = empty_folder("app-install-broken");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &broken_feed_wasm());
    assert!(finish(&mut app, &mut host));
    assert!(host.manifest(FEED_ID).is_none(), "nothing runs");
    assert!(draws_text(&mut app, &mut host, window, "Install failed"));
}

#[test]
fn an_installed_tool_joins_the_keymap_and_says_installed() {
    let folder = empty_folder("app-install-tool");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let command = crate::bundled::tool_command(FEED_ID).unwrap();
    let key = achart_desktop::chord_from_text("primary+j").unwrap();
    let mut keys = host.preferences().unwrap().keys().clone();
    keys.set(
        key,
        Some(achart_desktop::CommandRef {
            owner: achart_desktop::Owner::App,
            command: command.clone(),
        }),
    );
    host.preferences_mut().unwrap().set_keys(keys).unwrap();
    app.rebuild_keymap(&mut host);
    let bound = |app: &AChart| {
        app.keymap
            .bindings()
            .iter()
            .any(|binding| binding.command.command == command)
    };
    assert!(!bound(&app), "no such command yet");
    approve(&mut app, &mut host, &folder, window, &tool_feed_wasm());
    assert!(draws_text(&mut app, &mut host, window, "Installed"));
    assert!(bound(&app), "the user's key runs it at once");

    let mut broken = tool_feed_wasm();
    broken.extend_from_slice(&[1, 1, 0]);
    host.unload_plugin(FEED_ID).unwrap();
    approve(&mut app, &mut host, &folder, window, &broken);
    assert!(draws_text(&mut app, &mut host, window, "Install failed"));
}

#[test]
fn a_second_install_while_the_first_compiles_takes_its_place() {
    let folder = empty_folder("app-install-twice");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    assert!(draws_text(&mut app, &mut host, window, "Installing"));
    assert!(finish(&mut app, &mut host), "one load ends");
    assert!(draws_text(&mut app, &mut host, window, "Installed"));
    assert!(host.finish_loads().is_empty(), "the first was cancelled");
}

#[test]
fn installing_shows_until_the_last_install_in_the_window_ends() {
    let folder = empty_folder("app-install-two");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    install(&mut app, &mut host, &folder, window, &catalog_wasm());
    // Both may compile by the same step, so take both results and give the app one at a time.
    let [first, second] = <[_; 2]>::try_from(finish_loads(&mut host, 2)).unwrap();
    assert!(app.plugin_loaded(&mut host, first).unwrap(), "one ends");
    assert!(draws_text(&mut app, &mut host, window, "Installed"));
    app.before_step(&mut host, Timestamp(0)).unwrap();
    app.before_step(&mut host, Timestamp(NOTICE_FOR)).unwrap();
    assert!(
        draws_text(&mut app, &mut host, window, "Installing"),
        "the other hasn't ended"
    );
    assert!(
        app.plugin_loaded(&mut host, second).unwrap(),
        "the other ends"
    );
    app.before_step(&mut host, Timestamp(NOTICE_FOR + 1))
        .unwrap();
    app.before_step(&mut host, Timestamp(2 * NOTICE_FOR + 1))
        .unwrap();
    assert!(!draws_text(&mut app, &mut host, window, "Installing"));
}

#[test]
fn removing_one_of_two_installs_mid_compile_keeps_installing() {
    let folder = empty_folder("app-install-remove-one");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    install(&mut app, &mut host, &folder, window, &catalog_wasm());
    app.trust.open_manager(&host).unwrap();
    app.trust
        .request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
    move_pointer(&mut app, &mut host, window);
    // Close the manager so the window draws its notice.
    app.trust.shown = None;
    assert!(
        draws_text(&mut app, &mut host, window, "Installing"),
        "the catalog still compiles"
    );
}

#[test]
fn an_installed_plugins_command_reaches_the_keymap() {
    let folder = empty_folder("app-install-command");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let has_mark = |app: &AChart| {
        let keymap = &app.keymap;
        keymap
            .bindings()
            .iter()
            .chain(keymap.shadowed())
            .any(|binding| binding.command.command == "mark")
    };
    install(&mut app, &mut host, &folder, window, &commanded_feed_wasm());
    assert!(!has_mark(&app), "not before it loads");
    assert!(finish(&mut app, &mut host));
    assert!(has_mark(&app));
}

#[test]
fn a_switch_of_workspace_mid_compile_shows_the_end_nowhere() {
    let folder = empty_folder("app-install-switch");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    app.new_workspace(&mut host, "other").unwrap();
    assert!(!app.trust.installs_in(window), "the old key is forgotten");
    assert!(finish(&mut app, &mut host));
    assert!(host.manifest(FEED_ID).is_some(), "loaded all the same");
    for key in app.windows.keys() {
        assert!(!draws_text(&mut app, &mut host, key, "Installed"));
    }
}

#[test]
fn closing_the_window_mid_compile_still_loads_the_plugin() {
    let folder = empty_folder("app-install-close");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    let other = app.windows.open(&mut host, new).unwrap().0;
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    app.close(&mut host, window);

    assert!(finish(&mut app, &mut host), "draws again");
    assert!(host.manifest(FEED_ID).is_some(), "loaded all the same");
    assert!(
        !app.notices.shows(window),
        "the closed window shows nothing"
    );
    assert!(!app.notices.shows(other), "nor does another");
}

#[test]
fn removing_a_plugin_mid_compile_takes_installing_down() {
    let folder = empty_folder("app-install-remove");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    app.trust.open_manager(&host).unwrap();
    app.trust
        .request(&mut host, ManagerRequest::Remove(FEED_ID.into()));
    move_pointer(&mut app, &mut host, window);
    assert!(!host.is_compiling(FEED_ID), "cancelled");
    // Close the manager so the window draws its notice.
    app.trust.shown = None;
    assert!(!draws_text(&mut app, &mut host, window, "Installing"));
}

#[test]
fn a_load_the_app_didnt_begin_changes_nothing() {
    let folder = empty_folder("app-install-other");
    let (mut app, mut host) = app(&folder);
    let loaded = PluginLoaded {
        plugin: FEED_ID.into(),
        result: Ok(None),
    };
    assert!(!app.plugin_loaded(&mut host, loaded).unwrap());
}

#[test]
fn a_catalog_installed_with_the_picker_open_gets_its_tab() {
    let folder = empty_folder("app-install-picker");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.picker = Some(Picker::open(&mut host, window, chart, None));
    let tabs = |app: &AChart| {
        let picker = app.picker.as_ref().unwrap();
        picker
            .view()
            .tabs
            .iter()
            .map(|tab| tab.plugin.clone())
            .collect::<Vec<_>>()
    };
    assert!(tabs(&app).is_empty(), "no catalog is loaded");

    install(&mut app, &mut host, &folder, window, &catalog_wasm());
    assert!(finish(&mut app, &mut host));
    assert_eq!(
        host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID],
        "its tab is the current one, so its catalog starts"
    );
    let after = tabs(&app);
    assert_eq!(
        after.iter().filter(|plugin| *plugin == CATALOG_ID).count(),
        1,
        "{after:?}"
    );
    let picker = app.picker.as_mut().unwrap();
    picker.plugin_loaded(&mut host, CATALOG_ID);
    picker.plugin_loaded(&mut host, crate::bundled::SAMPLE_SOURCE);
    assert_eq!(
        tabs(&app),
        after,
        "no tab twice, and none for a source without one"
    );
}

#[test]
fn a_plugin_with_no_catalog_adds_no_tab() {
    let folder = empty_folder("app-install-picker-none");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.picker = Some(Picker::open(&mut host, window, chart, None));
    let count = |app: &AChart| app.picker.as_ref().unwrap().view().tabs.len();
    let before = count(&app);
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    assert!(finish(&mut app, &mut host));
    assert_eq!(count(&app), before);
}

#[test]
fn a_catalog_installed_beside_the_current_tab_waits_to_start() {
    let folder = empty_folder("app-install-picker-other");
    let (mut app, mut host) = app(&folder);
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.picker = Some(Picker::open(&mut host, window, chart, None));
    install(&mut app, &mut host, &folder, window, &catalog_wasm());
    assert!(finish(&mut app, &mut host));
    assert_eq!(app.picker.as_ref().unwrap().view().tabs.len(), 2);
    assert_eq!(
        host.open_catalogs().collect::<Vec<_>>(),
        [SECOND_CATALOG_ID],
        "only the current tab's catalog runs"
    );
}
