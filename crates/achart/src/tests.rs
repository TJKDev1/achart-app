use std::ffi::OsString;
use std::path::{Path, PathBuf};

use achart_chart::ChartView;
use achart_core::{ChartId, ChartState, Settings, Timestamp, WindowId};
use achart_desktop::{Host, NewChart, Preferences, SavedWindow, TrustMark, WindowKey, Windows};
use achart_draw::Color;
use achart_draw::theme::ColorToken;
use achart_host::catalog::{Entry, EntryKind};
use achart_view::{Beside, ChartLayout, Direction, Place, Viewport};

use super::{
    ICONS, app, install_arg, load_plugins, new_host, open_theme, open_trust, open_windows,
    release_unsaved, saver_for, start, start_notices, stores_before_open, theme_folder,
    unopened_message, window_icon,
};
use crate::app::Saver;
use crate::bundled::{self, CANDLES, SAMPLE_SOURCE, SAMPLE_SYMBOL, SHELL_DEFAULT};
use crate::charts::{self, Picked};
use crate::installed;
use crate::test_support::{
    CATALOG_ID, bars, candles_wasm, catalog_wasm, empty_folder, empty_host, host_for,
    host_with_catalog, host_with_sample, redo, run_catalog, sample_wasm, shell_wasm, store_at,
    undo,
};
use crate::trust_mark;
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

/// What `start` gives for the workspace in `folder` after `workspace.json` is set to `file`.
fn started_with(folder: &Path, file: &[u8]) -> (Started, Windows) {
    std::fs::write(folder.join(achart_desktop::WORKSPACE_FILE), file).unwrap();
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut unsaved = folder.as_os_str().to_owned();
    unsaved.push(".unsaved");
    let mut host = host_with_sample(Path::new(&unsaved));
    let (started, windows, _) = start(&mut host, &preferences, folder, &bars()).unwrap();
    (started, windows)
}

/// The label of the notice `notices` draw in `window`, if any.
fn notice_in(notices: &crate::notice::Notices, window: WindowKey) -> Option<String> {
    let theme = achart_draw::theme::Theme::new(achart_draw::theme::Mode::Dark);
    let size = achart_desktop::LogicalSize::new(800, 600);
    notices
        .draw(window, &theme, size)
        .into_iter()
        .find_map(|command| {
            let achart_draw::Command::Text { content, .. } = command else {
                return None;
            };
            Some(content)
        })
}

#[test]
fn a_workspace_that_opens_has_no_message_or_notice() {
    let folder = empty_folder("opens-quietly");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let (started, windows, _) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    assert_eq!(unopened_message(&started, &folder), None, "a new workspace");
    let window = windows.keys()[0];
    assert_eq!(notice_in(&start_notices(&started, &windows), window), None);
}

#[test]
fn a_damaged_workspace_says_where_it_went() {
    let folder = empty_folder("set-aside-message");
    let (started, windows) = started_with(&folder, b"\xFF");
    let message = unopened_message(&started, &folder).unwrap();
    assert!(
        message.starts_with(&format!(
            "couldn't open the workspace in {} (",
            folder.display()
        )),
        "{message}"
    );
    let mut to = folder.into_os_string();
    to.push(".damaged");
    assert!(
        message.ends_with(&format!(
            "moved it to {} and started a new one",
            PathBuf::from(to).display()
        )),
        "{message}"
    );
    let notices = start_notices(&started, &windows);
    let window = windows.keys()[0];
    assert_eq!(
        notice_in(&notices, window).as_deref(),
        Some("Damaged workspace set aside")
    );
    let other = WindowKey(window.0 + 1);
    assert_eq!(notice_in(&notices, other), None, "only the first window");
}

#[test]
fn a_workspace_left_alone_says_the_run_saves_nothing() {
    let folder = empty_folder("left-alone-message");
    let (started, windows) = started_with(&folder, br#"{"version": 4000000000}"#);
    let message = unopened_message(&started, &folder).unwrap();
    let shown = folder.display();
    assert!(
        message.starts_with(&format!(
            "couldn't open the workspace in {shown} (workspace.json has format version"
        )),
        "{message}"
    );
    assert!(
        message.ends_with(&format!(
            "left it as it is, and this run saves nothing. To start a new workspace, quit, move \
             or delete {shown}, and start again"
        )),
        "{message}"
    );
    let notices = start_notices(&started, &windows);
    for window in [windows.keys()[0], WindowKey(windows.keys()[0].0 + 1)] {
        assert_eq!(
            notice_in(&notices, window).as_deref(),
            Some("Workspace not opened, not saving"),
            "every window, {window:?}"
        );
    }
}

#[test]
fn only_a_workspace_the_app_may_write_gets_a_saver() {
    let minutes = |count: i64| Timestamp(count * 60_000_000_000);
    // Whether the saver's first due autosave writes, with nothing changed since the start.
    let writes = |saver: &mut Saver, host: &mut Host, windows: &Windows| {
        saver.autosave(host, windows, minutes(0)).unwrap();
        saver.autosave(host, windows, minutes(5)).unwrap()
    };

    let folder = empty_folder("saver-for");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let (started, windows, as_saved) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    let mut saver = saver_for(started, as_saved, folder.clone(), &mut host, &windows).unwrap();
    assert!(writes(&mut saver, &mut host, &windows), "a new workspace");

    let mut host = host_with_sample(&folder);
    let (started, windows, as_saved) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    let mut saver = saver_for(started, as_saved, folder.clone(), &mut host, &windows).unwrap();
    assert!(!writes(&mut saver, &mut host, &windows), "as saved");

    let left_alone = empty_folder("saver-for-left-alone");
    let (started, windows) = started_with(&left_alone, br#"{"version": 4000000000}"#);
    assert!(
        saver_for(started, false, left_alone, &mut host, &windows).is_none(),
        "a workspace left alone"
    );
}

#[test]
fn a_new_workspace_after_a_damaged_one_saves_at_once_and_keeps_its_stores_there() {
    let folder = empty_folder("set-aside-saves");
    std::fs::write(folder.join(achart_desktop::WORKSPACE_FILE), b"\xFF").unwrap();
    let preferences = Preferences::empty(folder.join("app").join("preferences.toml"));
    let (mut host, unsaved) = host_for(&folder);
    let (started, windows, as_saved) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    let saver = saver_for(started, as_saved, folder.clone(), &mut host, &windows);
    assert!(
        folder.join(achart_desktop::WORKSPACE_FILE).is_file(),
        "saved at once"
    );
    run_catalog(&mut host);
    let store = store_at(
        &folder
            .join(achart_desktop::PLUGINS_FOLDER)
            .join(CATALOG_ID)
            .join("store"),
    );
    assert_eq!(
        store.get("updates").map(String::as_str),
        Some("2"),
        "in the folder"
    );
    assert!(!unsaved.exists(), "not in the unsaved stores");
    assert!(saver.is_some(), "the new workspace saves");
}

#[test]
fn a_failed_save_after_a_damaged_one_leaves_the_saver_to_try_again() {
    let folder = empty_folder("set-aside-save-fails");
    let workspace = folder.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join(achart_desktop::WORKSPACE_FILE), b"\xFF").unwrap();
    let preferences = Preferences::empty(folder.join("app").join("preferences.toml"));
    let (mut host, _) = host_for(&workspace);
    let (started, windows, as_saved) = start(&mut host, &preferences, &workspace, &bars()).unwrap();
    // A file where the new workspace's folder goes, so the save can't write it.
    std::fs::write(&workspace, b"").unwrap();
    let mut saver = saver_for(started, as_saved, workspace.clone(), &mut host, &windows).unwrap();
    std::fs::remove_file(&workspace).unwrap();
    saver.autosave(&mut host, &windows, Timestamp(0)).unwrap();
    let wrote = saver
        .autosave(&mut host, &windows, Timestamp(300_000_000_000))
        .unwrap();
    assert!(wrote, "the first autosave writes it");
}

fn bundled_themes_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("assets")
        .join("themes")
}

#[test]
fn a_run_that_leaves_its_workspace_alone_reads_none_of_its_theme() {
    // Not text, so a theme file the app reads is reported as left out.
    let unreadable = [0xFF, 0xFE];
    let opened = empty_folder("theme-opened");
    std::fs::write(opened.join("theme.toml"), unreadable).unwrap();
    // Beside its own `theme.toml`, which isn't there.
    let preferences = Preferences::empty(opened.join("app").join("preferences.toml"));
    let mut host = host_with_sample(&opened);
    let (started, mut windows, _) = start(&mut host, &preferences, &opened, &bars()).unwrap();
    let bundled_themes = bundled_themes_dir();
    let opened_theme = open_theme(
        &preferences,
        &bundled_themes,
        theme_folder(&started, &opened),
        &mut windows,
    );
    assert_eq!(
        opened_theme.theme_files.workspace,
        Some(opened.join("theme.toml")),
        "a new one"
    );
    assert_eq!(
        opened_theme.problems.len(),
        1,
        "read it: {:?}",
        opened_theme.problems
    );

    let left_alone = empty_folder("theme-left-alone");
    let (started, mut windows) = started_with(&left_alone, br#"{"version": 4000000000}"#);
    std::fs::write(left_alone.join("theme.toml"), unreadable).unwrap();
    // Beside its own `theme.toml`, which isn't there.
    let preferences = Preferences::empty(left_alone.join("app").join("preferences.toml"));
    let left_theme = open_theme(
        &preferences,
        &bundled_themes,
        theme_folder(&started, &left_alone),
        &mut windows,
    );
    assert_eq!(
        left_theme.theme_files.workspace, None,
        "not that workspace's"
    );
    assert!(
        left_theme.problems.is_empty(),
        "didn't read it: {:?}",
        left_theme.problems
    );
}

#[test]
fn open_theme_defaults_to_bundled_achart() {
    let folder = empty_folder("bundled-achart-theme");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let (_, mut windows, _) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    let opened = open_theme(
        &preferences,
        &bundled_themes_dir(),
        Some(&folder),
        &mut windows,
    );
    assert_eq!(opened.appearance.theme, bundled::DEFAULT_THEME);
    assert_eq!(opened.theme_files.default_theme(), bundled::DEFAULT_THEME);
    assert!(
        opened.problems.is_empty(),
        "no missing bundled files: {:?}",
        opened.problems
    );
    assert_eq!(
        opened.theme.color(ColorToken::Background),
        Color::rgb(0x09, 0x16, 0x19),
        "loads AChart's dark teal-cast canvas rather than the engine's built-in base"
    );
}

#[test]
fn open_theme_maps_legacy_default_preference_to_bundled_achart() {
    let folder = empty_folder("bundled-achart-legacy");
    let legacy_path = folder.join("preferences.toml");
    std::fs::write(
        &legacy_path,
        "[app]\ntheme = \"default\"\nmode = \"light\"\n",
    )
    .unwrap();
    let legacy = Preferences::open(&legacy_path).unwrap();
    let mut host = host_with_sample(&folder);
    let (_, mut windows, _) = start(&mut host, &legacy, &folder, &bars()).unwrap();
    let opened = open_theme(&legacy, &bundled_themes_dir(), Some(&folder), &mut windows);
    assert_eq!(opened.appearance.theme, bundled::DEFAULT_THEME);
    assert!(opened.problems.is_empty(), "{:?}", opened.problems);
    assert_eq!(
        opened.theme.color(ColorToken::Background),
        Color::rgb(0xF3, 0xF9, 0xFA),
        "loads AChart's light off-white canvas"
    );
}

#[test]
fn open_trust_runs_setup_when_trust_mark_is_missing_or_corrupt() {
    let folder = empty_folder("open-trust-setup");
    let installs = installed::folder_in(&folder);
    let mut host = empty_host(&folder);

    let missing = open_trust(&mut host, &folder, installs.clone(), bundled::table(), None);
    assert!(missing.is_open(), "missing trust-mark.toml opens setup");
    assert!(host.trust_mark().is_none(), "host has no mark yet");

    std::fs::write(trust_mark::path_in(&folder), "not valid toml").unwrap();
    let corrupt = open_trust(&mut host, &folder, installs, bundled::table(), None);
    assert!(corrupt.is_open(), "unreadable trust-mark.toml opens setup");
    assert!(host.trust_mark().is_none(), "corrupt mark isn't loaded");
}

#[test]
fn open_trust_loads_saved_mark_and_handles_install_argument() {
    let folder = empty_folder("open-trust-saved");
    let installs = installed::folder_in(&folder);
    let mut host = empty_host(&folder);
    let mark = TrustMark::new("◆", Color::rgb(11, 114, 133)).unwrap();
    trust_mark::save(&trust_mark::path_in(&folder), &mark).unwrap();

    let open = |host: &mut Host, install: Option<&Path>| {
        open_trust(host, &folder, installs.clone(), bundled::table(), install)
    };
    assert!(
        !open(&mut host, None).is_open(),
        "no --install argument stays closed"
    );
    assert_eq!(host.trust_mark(), Some(&mark), "host receives saved mark");
    assert!(
        !open(&mut host, Some(&folder.join("missing.wasm"))).is_open(),
        "unreadable module reports and stays closed"
    );

    let plugin = folder.join("catalog.wasm");
    std::fs::write(&plugin, catalog_wasm()).unwrap();
    assert!(
        open(&mut host, Some(&plugin)).is_open(),
        "valid module opens the permission prompt"
    );
}

#[test]
fn releasing_the_unsaved_stores_deletes_their_folder_and_lock_file() {
    let data = empty_folder("release-unsaved");
    let (unsaved, _) = crate::unsaved::Unsaved::claim(&data, 5);
    let store = unsaved.folder().join("test.feed");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::write(store.join("store"), b"unsaved").unwrap();
    release_unsaved(unsaved);
    let left: Vec<_> = std::fs::read_dir(data.join("unsaved"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn only_a_workspace_with_a_file_claims_the_unsaved_stores() {
    let data = empty_folder("stores-before-open");
    let folder = data.join("workspaces").join("default");
    let (stores, unsaved) = stores_before_open(&data, &folder);
    assert_eq!(
        stores,
        folder.join(achart_desktop::PLUGINS_FOLDER),
        "a new workspace"
    );
    assert!(unsaved.is_none(), "no claim");
    assert!(!data.join("unsaved").exists(), "nothing made");

    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(achart_desktop::WORKSPACE_FILE), b"{}").unwrap();
    let (stores, unsaved) = stores_before_open(&data, &folder);
    let unsaved = unsaved.expect("a claim");
    assert_eq!(stores, unsaved.folder(), "the claimed folder");
    assert_eq!(stores, crate::unsaved::folder_of(&data, std::process::id()));
    release_unsaved(unsaved);
}

#[test]
fn a_start_that_changed_a_saved_workspace_saves_at_the_first_autosave() {
    let folder = empty_folder("saver-for-repaired");
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    let mut host = host_with_sample(&folder);
    let mut started = workspace::open(&mut host, &preferences, &folder).unwrap();
    // A window whose chart has no candles, as charts were saved before they drew series.
    let window = WindowId(2);
    assert!(host.graph_mut().add_window(window));
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window,
    };
    let chart = host.graph_mut().add_chart(state).unwrap();
    let layout = ChartLayout::single(chart, workspace::new_chart());
    started.windows = vec![SavedWindow::new(2, Some(layout), Vec::new())];
    host.save_workspace(&folder, &started.windows).unwrap();

    let mut host = host_with_sample(&folder);
    let (started, windows, as_saved) = start(&mut host, &preferences, &folder, &bars()).unwrap();
    assert!(!as_saved, "the chart got candles");
    assert_eq!(windows.saved(), started.windows, "the windows are as saved");
    let mut saver = saver_for(started, as_saved, folder, &mut host, &windows).unwrap();
    saver.autosave(&mut host, &windows, Timestamp(0)).unwrap();
    let wrote = saver
        .autosave(&mut host, &windows, Timestamp(300_000_000_000))
        .unwrap();
    assert!(wrote, "the candles need saving");
}

#[test]
fn the_apps_host_keeps_a_plugins_store_in_the_folder_it_is_given() {
    let data = empty_folder("new-host");
    let stores = data.join("stores");
    let mut host = new_host(&data, &stores).unwrap();
    let storage = [achart_host::manifest::Permission::Storage];
    host.load_plugin(&catalog_wasm(), &storage).unwrap();
    run_catalog(&mut host);
    let store = store_at(&stores.join(CATALOG_ID).join("store"));
    assert_eq!(
        store.get("updates").map(String::as_str),
        Some("2"),
        "within the quota"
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
        error.starts_with("the app needs chart.candles, shell.default from "),
        "{error}"
    );
    assert!(error.ends_with("scripts/build-plugins.sh"), "{error}");

    std::fs::write(folder.join("chart.candles.wasm"), candles_wasm()).unwrap();
    std::fs::write(folder.join("shell.default.wasm"), shell_wasm()).unwrap();
    let loaded = load_plugins(&mut empty_host(&folder), &folder, &installs, &table).unwrap();
    assert_eq!(loaded.ids, [CANDLES, SHELL_DEFAULT, SAMPLE_SOURCE]);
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
    // Both charts have their symbol, so opening names none and drops no step for that.
    let state = ChartState {
        symbol: SAMPLE_SYMBOL.into(),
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
    let named = NewChart {
        symbol: SAMPLE_SYMBOL.into(),
        ..new_chart()
    };
    let split = windows.split(&mut host, key, beside, named).unwrap();
    charts::show_bars(host.graph_mut(), &bars, split, &layout, sample).unwrap();
    host.graph_mut().end_group();
    windows.set_symbol(&mut host, key, first, "BTC").unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();

    let (mut host, started, mut windows) = reopen(&folder);
    assert_eq!(started.relaid, [key].into(), "window 0 adopted the chart");
    assert_eq!(shown(&windows, key), [first, split, unshown]);
    undo(&mut host, &mut windows);
    assert_eq!(
        symbol(&host, first),
        SAMPLE_SYMBOL,
        "the symbol was the last step"
    );
    assert!(
        !host.graph().can_undo(),
        "the split was dropped, which would lay window 0 out without the chart"
    );
    assert_eq!(shown(&windows, key), [first, split, unshown]);
}

#[test]
fn a_workspace_saved_with_an_unnamed_sample_chart_opens_it_named() {
    let folder = empty_folder("repair-name");
    let (mut host, _, mut windows) = reopen(&folder);
    let key = WindowKey(0);
    let chart = windows.window(key).unwrap().focus().unwrap();
    // As a workspace saved before charts took their source's symbol.
    windows.set_symbol(&mut host, key, chart, "").unwrap();
    host.save_workspace(&folder, &windows.saved()).unwrap();
    let (host, _, _) = reopen(&folder);
    assert_eq!(symbol(&host, chart), SAMPLE_SYMBOL);
    assert!(!host.graph().can_undo(), "named outside the history");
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
