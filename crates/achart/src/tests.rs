use std::ffi::OsString;
use std::path::{Path, PathBuf};

use achart_chart::ChartView;
use achart_core::{ChartId, ChartState, Settings, Timestamp, WindowId};
use achart_desktop::{Host, NewChart, Preferences, SavedWindow, WindowKey, Windows};
use achart_host::catalog::{Entry, EntryKind};
use achart_view::{Beside, ChartLayout, Direction, Place, Viewport};

use super::{
    ICONS, app, install_arg, load_plugins, open_windows, set_aside_message, start, window_icon,
};
use crate::bundled::{self, CANDLES, SAMPLE_SOURCE};
use crate::charts::{self, Picked};
use crate::installed;
use crate::test_support::{
    CATALOG_ID, bars, candles_wasm, empty_folder, empty_host, host_with_catalog, host_with_sample,
    redo, sample_wasm, undo,
};
use crate::workspace::{self, Started};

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

/// The workspace in `folder` opened as the app starts it, on a new host with the sample source
/// and the candles.
fn reopen(folder: &Path) -> (Host, Started, Windows) {
    let mut host = host_with_sample(folder);
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let (started, windows, _) = start(&mut host, &preferences, folder, &bars()).unwrap();
    (host, started, windows)
}

/// A chart that shows every bar, for a window or a split.
fn new_chart() -> NewChart {
    NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    }
}

/// The symbol of the graph's chart `chart`.
fn symbol(host: &Host, chart: ChartId) -> &str {
    &host.graph().chart(chart).unwrap().symbol
}

/// The charts the layout of `window` shows, in its order.
fn shown(windows: &Windows, window: WindowKey) -> Vec<ChartId> {
    let layout = windows.window(window).and_then(|window| window.layout());
    layout.map_or_else(Vec::new, |layout| {
        layout.charts().iter().map(|&(id, _)| id).collect()
    })
}

/// Saves a workspace that needs every repair at the next open: it has no sample source, its
/// charts have no candles, and window 1's chart is in no layout. Its history is four steps: the
/// open of window 0's chart, the add of window 1 and its chart, and two symbols on window 0's
/// chart, `BTC` then `ETH`. Returns window 0's chart and window 1's.
fn save_a_workspace_to_repair(folder: &Path) -> (ChartId, ChartId) {
    let mut host = host_with_sample(folder);
    let mut windows = Windows::new(host.bus());
    let (key, first) = windows.open(&mut host, new_chart()).unwrap();
    let graph = host.graph_mut();
    graph.begin_group();
    assert!(graph.add_window(WindowId(1)));
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window: WindowId(1),
    };
    let unshown = graph.add_chart(state).unwrap();
    graph.end_group();
    for symbol in ["BTC", "ETH"] {
        windows.set_symbol(&mut host, key, first, symbol).unwrap();
    }
    host.save_workspace(folder, &windows.saved()).unwrap();
    (first, unshown)
}

#[test]
fn the_first_undo_after_a_repair_takes_back_the_last_saved_step() {
    let folder = empty_folder("repair-undo");
    let (first, unshown) = save_a_workspace_to_repair(&folder);
    let (mut host, started, mut windows) = reopen(&folder);
    assert!(!started.as_saved, "the repair changed the graph");
    assert_eq!(
        shown(&windows, WindowKey(1)),
        [unshown],
        "the chart adopted"
    );
    let candles = |host: &Host| {
        [first, unshown].map(|chart| charts::candles_of(host.graph(), chart).is_some())
    };
    assert_eq!(candles(&host), [true, true], "both charts got candles");

    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "BTC", "the last saved step");
    assert_eq!(candles(&host), [true, true], "the repair stays");
    assert_eq!(workspace::sample_node(&host), Some(started.source));
    assert_eq!(shown(&windows, WindowKey(1)), [unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "");
    assert!(
        !host.graph().can_undo(),
        "the steps that added the charts the candles are on are gone"
    );

    redo(&mut host, &mut windows);
    redo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "ETH");
    assert!(!host.graph().can_redo());
}

#[test]
fn a_saved_and_reopened_repair_undoes_the_same_steps() {
    let folder = empty_folder("repair-reopen");
    let (first, unshown) = save_a_workspace_to_repair(&folder);
    let (mut host, _, mut windows) = reopen(&folder);
    undo(&mut host, &mut windows);
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut host, started, mut windows) = reopen(&folder);
    assert!(started.as_saved, "nothing left to repair");
    assert_eq!(symbol(&host, first), "BTC");
    assert_eq!(shown(&windows, WindowKey(1)), [unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "");
    assert!(!host.graph().can_undo(), "down to the same floor");
    redo(&mut host, &mut windows);
    redo(&mut host, &mut windows);
    assert_eq!(
        symbol(&host, first),
        "ETH",
        "and the step to redo was saved"
    );
    assert!(charts::candles_of(host.graph(), unshown).is_some());
}

#[test]
fn a_layout_step_of_a_window_that_adopted_a_chart_is_dropped() {
    let folder = empty_folder("repair-layout");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let bars = bars();
    let mut host = host_with_sample(&folder);
    let sample = workspace::add_sample(&mut host, &preferences).unwrap();
    let mut windows = Windows::new(host.bus());
    let key = charts::open_window(&mut host, &mut windows, &bars, sample).unwrap();
    let first = windows.window(key).unwrap().focus().unwrap();
    // A chart in window 0 with its candles, which no layout shows.
    let graph = host.graph_mut();
    graph.begin_group();
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window: WindowId(key.0),
    };
    let unshown = graph.add_chart(state).unwrap();
    let layout = workspace::new_chart();
    charts::show_bars(graph, &bars, unshown, &layout, sample).unwrap();
    graph.end_group();
    // A split of window 0, whose layout doesn't have that chart, with its candles.
    host.graph_mut().begin_group();
    let beside = Beside {
        next_to: first,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let split = windows.split(&mut host, key, beside, new_chart()).unwrap();
    charts::show_bars(host.graph_mut(), &bars, split, &layout, sample).unwrap();
    host.graph_mut().end_group();
    windows.set_symbol(&mut host, key, first, "BTC").unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut host, started, mut windows) = reopen(&folder);
    assert_eq!(started.relaid, [key.0].into(), "window 0 adopted the chart");
    assert_eq!(shown(&windows, key), [first, split, unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(symbol(&host, first), "", "the symbol was the last step");
    assert!(
        !host.graph().can_undo(),
        "the split was dropped, which would lay window 0 out without the chart"
    );
    assert_eq!(shown(&windows, key), [first, split, unshown]);
}

#[test]
fn a_new_workspaces_first_window_is_outside_the_history() {
    let folder = empty_folder("repair-new");
    let (mut host, _, windows) = reopen(&folder);
    assert_eq!(windows.keys(), [WindowKey(0)]);
    assert!(!host.graph().can_undo(), "nothing to undo");
    assert!(
        matches!(host.undo(), Ok(achart_core::Walked::Nothing)),
        "an undo walks nothing"
    );
    host.save_workspace(&folder, &windows.saved()).unwrap();
    let (host, _, windows) = reopen(&folder);
    assert_eq!(windows.keys(), [WindowKey(0)], "nor after a save");
    assert!(!host.graph().can_undo());
}
