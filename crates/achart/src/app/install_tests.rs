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
    CATALOG_ID, FEED_ID, broken_feed_wasm, catalog_wasm, empty_folder, feed_wasm, finish_loads,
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
fn a_second_install_while_the_first_compiles_says_so() {
    let folder = empty_folder("app-install-twice");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    install(&mut app, &mut host, &folder, window, &feed_wasm());
    assert!(draws_text(&mut app, &mut host, window, "Still installing"));
    assert!(finish(&mut app, &mut host), "the first loads");
    assert!(draws_text(&mut app, &mut host, window, "Installed"));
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
    app.trust.shown = None;
    assert!(!draws_text(&mut app, &mut host, window, "Installing"));
}

#[test]
fn a_load_no_install_began_changes_nothing() {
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
    let before = tabs(&app);
    assert!(!before.iter().any(|plugin| plugin == CATALOG_ID));

    install(&mut app, &mut host, &folder, window, &catalog_wasm());
    assert!(finish(&mut app, &mut host));
    let after = tabs(&app);
    assert_eq!(
        after.iter().filter(|plugin| *plugin == CATALOG_ID).count(),
        1,
        "{after:?}"
    );
    let picker = app.picker.as_mut().unwrap();
    picker.plugin_loaded(&host, CATALOG_ID);
    picker.plugin_loaded(&host, crate::bundled::SAMPLE_SOURCE);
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
