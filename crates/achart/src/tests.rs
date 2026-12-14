use std::ffi::OsString;
use std::path::PathBuf;

use achart_core::{ChartState, Settings, Timestamp, WindowId};
use achart_desktop::{Preferences, SavedWindow, WindowKey};
use achart_host::catalog::{Entry, EntryKind};
use achart_view::{ChartLayout, Viewport};

use super::{ICONS, app, install_arg, load_plugins, open_windows, set_aside_message, window_icon};
use crate::bundled::{self, CANDLES, SAMPLE_SOURCE};
use crate::charts::{self, Picked};
use crate::installed;
use crate::test_support::{
    CATALOG_ID, bars, candles_wasm, empty_folder, empty_host, host_with_catalog, host_with_sample,
    sample_wasm, undo,
};
use crate::workspace;

#[test]
fn each_icon_is_square_rgba_of_its_side() {
    for (side, rgba) in ICONS {
        let pixels = usize::try_from(side * side).unwrap();
        assert_eq!(rgba.len(), pixels * 4, "four bytes a pixel at {side}");
    }
    // `with_rgba` replaces an image of a side the icon already has.
    let sides = ICONS.iter().map(|&(side, _)| side);
    assert!(
        sides.is_sorted_by(|a, b| a < b),
        "the smallest first, no side twice"
    );
    assert!(window_icon().is_ok(), "the system makes an icon of them");
}

#[test]
fn the_only_argument_is_a_plugin_to_install() {
    let args = |list: &[&str]| install_arg(list.iter().map(OsString::from));
    assert_eq!(args(&[]), Ok(None), "no arguments");
    assert_eq!(
        args(&["--install", "feed.wasm"]),
        Ok(Some(PathBuf::from("feed.wasm"))),
        "a file to install"
    );
    assert!(args(&["--install"]).is_err(), "no file");
    assert!(args(&["feed.wasm"]).is_err(), "no flag");
    assert!(
        args(&["--install", "a.wasm", "b.wasm"]).is_err(),
        "two files"
    );
}

#[test]
fn every_app_command_has_its_keybinding() {
    let commands = app::commands();
    assert_eq!(
        commands.keybindings.len(),
        commands.commands.len(),
        "each chord parses"
    );
}

#[test]
fn a_new_workspace_gets_one_window_of_the_samples_candles() {
    let folder = empty_folder("open-new");
    let mut host = host_with_sample(&folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let (windows, as_saved) = open_windows(&mut host, &started, &bars()).unwrap();
    assert_eq!(windows.keys(), [WindowKey(0)]);
    assert!(!as_saved, "a new workspace was never saved");
    let chart = windows.window(WindowKey(0)).unwrap().focus().unwrap();
    let (_, candles) = charts::candles_of(host.graph(), chart).unwrap();
    assert_eq!(candles.inputs, [started.source.output(0)]);
}

#[test]
fn every_saved_window_opens_again_and_charts_saved_without_series_get_candles() {
    let folder = empty_folder("open-windows");
    let mut host = host_with_sample(&folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let mut zoomed = workspace::new_chart();
    zoomed.viewport = Some(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
    let mut saved = Vec::new();
    for (key, chart) in [(2, workspace::new_chart()), (5, zoomed)] {
        let window = WindowId(key);
        let graph = host.graph_mut();
        assert!(graph.add_window(window));
        let state = ChartState {
            symbol: String::new(),
            timeframe: String::new(),
            window,
        };
        let id = graph.add_chart(state).unwrap();
        let layout = ChartLayout::single(id, chart);
        saved.push(SavedWindow::new(key, Some(layout), Vec::new()));
    }
    started.windows = saved;
    started.as_saved = true;
    let (windows, as_saved) = open_windows(&mut host, &started, &bars()).unwrap();
    assert_eq!(
        windows.keys(),
        [WindowKey(2), WindowKey(5)],
        "each with its key"
    );
    assert_eq!(windows.saved(), started.windows, "and its charts' ranges");
    assert!(!as_saved, "the charts got candles since");
    let kinds: Vec<&str> = host
        .graph()
        .series_in_order()
        .map(|(_, series)| series.kind.as_str())
        .collect();
    assert_eq!(kinds, [CANDLES, CANDLES]);
}

#[test]
fn a_reopened_workspace_draws_the_candles_of_the_source_an_entry_opened() {
    let folder = empty_folder("reopen-entry");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_catalog(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let bars = bars();
    let (mut windows, _) = open_windows(&mut host, &started, &bars).unwrap();
    let key = windows.keys()[0];
    let chart = windows.window(key).unwrap().focus().unwrap();
    let picked = Picked {
        plugin: CATALOG_ID.into(),
        entry: Entry {
            id: "SYM007".into(),
            title: "SYM007/USD".into(),
            detail: String::new(),
            kind: EntryKind::Symbol("SYM007".into()),
            settings: Settings::new().with("symbol", "SYM007"),
            timeframes: Vec::new(),
        },
        timeframe: None,
        window: key,
        chart,
    };
    charts::open(&mut host, &mut windows, &preferences, &bars, &picked).unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let mut reopened = host_with_catalog(&folder);
    let started = workspace::open(&mut reopened, &preferences, &folder).unwrap();
    assert!(started.as_saved);
    let (mut windows, as_saved) = open_windows(&mut reopened, &started, &bars).unwrap();
    assert!(as_saved, "the candles were saved");
    let graph = reopened.graph();
    let shown = charts::source_of(graph, chart).unwrap();
    assert_eq!(graph.description(shown).unwrap().kind, CATALOG_ID);
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    assert_eq!(candles.inputs, [shown.output(0)], "its candles draw it");
    assert_eq!(graph.chart(chart).unwrap().symbol, "SYM007");

    // The history was saved too: one undo takes the entry back.
    undo(&mut reopened, &mut windows);
    let graph = reopened.graph();
    assert!(charts::source_of(graph, chart).is_none());
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    assert_eq!(candles.inputs, [started.source.output(0)], "the sample's");
}

#[test]
fn a_damaged_workspace_says_where_its_file_went() {
    let folder = empty_folder("set-aside-message");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    assert_eq!(set_aside_message(&started), None, "a new workspace");
    std::fs::write(
        folder.join(achart_desktop::WORKSPACE_FILE),
        "not a workspace",
    )
    .unwrap();
    let mut host = host_with_sample(&folder);
    let started = workspace::open(&mut host, &preferences, &folder).unwrap();
    let message = set_aside_message(&started).unwrap();
    let to = folder.join("workspace.json.damaged");
    assert!(
        message.ends_with(&format!(
            "moved its file to {} and started a new one",
            to.display()
        )),
        "{message}"
    );
}

#[test]
fn the_plugins_load_unless_a_required_one_is_missing() {
    let folder = empty_folder("load-plugins");
    let installs = installed::folder_in(&folder);
    let table = bundled::table();
    std::fs::write(folder.join("src.sample.wasm"), sample_wasm()).unwrap();
    let error = load_plugins(&mut empty_host(&folder), &folder, &installs, &table).unwrap_err();
    assert!(
        error.starts_with("the app needs chart.candles from "),
        "{error}"
    );
    assert!(error.ends_with("scripts/build-plugins.sh"), "{error}");

    std::fs::write(folder.join("chart.candles.wasm"), candles_wasm()).unwrap();
    let loaded = load_plugins(&mut empty_host(&folder), &folder, &installs, &table).unwrap();
    assert_eq!(loaded.ids, [CANDLES, SAMPLE_SOURCE]);
    assert!(
        loaded.series_schema(CANDLES).is_some(),
        "with the candles' schema"
    );
}
