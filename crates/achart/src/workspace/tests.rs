use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_core::{
    AppEdit, ChartId, ChartState, Graph, LoadError, NodeId, Repaired, SavedEdit, Timestamp,
    WindowId,
};
use achart_desktop::{
    PLUGINS_FOLDER, Preferences, SavedWindow, WORKSPACE_FILE, WindowKey, WorkspaceError,
};
use achart_view::{ChartLayout, Viewport};

use super::{
    Location, Unopened, dropped_message, end_repair, is_damaged, lays_out, new_chart, open,
    sample_node, set_aside, show_unshown, switch,
};
use crate::bundled::SAMPLE_SOURCE;
use crate::in_use::Access;
use crate::test_support::{
    CATALOG_ID, catalog_store, empty_folder, empty_host, hand_empty_preferences, host_for,
    host_with_sample, run_catalog, store_at,
};

#[test]
fn the_first_run_starts_a_workspace_with_the_sample_source() {
    let folder = empty_folder("first-run");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert_eq!(sample_node(&host), started.source, "the chart's source");
    assert_eq!(host.graph().descriptions().count(), 1, "one node");
    assert!(!started.as_saved, "nothing was saved yet");
    assert!(started.unopened.is_none(), "nothing was damaged");
    assert!(started.saves(), "the new workspace saves");
}

#[test]
fn a_new_workspaces_sample_source_takes_your_defaults() {
    let folder = empty_folder("first-run-defaults");
    let mut host = host_with_sample(&folder);
    let schema = host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .map(|(_, schema)| schema.clone())
        .unwrap();
    let mut preferences = Preferences::empty(folder.join("preferences.toml"));
    let history = preferences
        .plugin(SAMPLE_SOURCE, &schema)
        .with("history", 250_i64);
    preferences
        .set_plugin(SAMPLE_SOURCE, &schema, history)
        .unwrap();
    host.set_preferences(preferences);
    open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert!(
        host.outdated_defaults_copies().is_empty(),
        "the workspace's copy holds your defaults: {:?}",
        host.outdated_defaults_copies()
    );
}

#[test]
fn a_saved_workspace_opens_with_its_source_and_chart() {
    let folder = empty_folder("reopen");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let first = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let mut chart = new_chart();
    chart.range =
        achart_view::ChartRange::Fixed(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
    let window = WindowId(3);
    assert!(host.graph_mut().add_window(window));
    let state = ChartState {
        symbol: "SAMPLE".into(),
        timeframe: String::new(),
        window,
    };
    let id = host.graph_mut().add_chart(state).unwrap();
    let windows = [SavedWindow::new(
        3,
        Some(ChartLayout::single(id, chart)),
        Vec::new(),
    )];
    host.save_workspace(&folder, &windows).unwrap();

    let mut reopened_host = host_with_sample(&folder);
    hand_empty_preferences(&mut reopened_host, &folder);
    let reopened = open(&mut reopened_host, &folder, Access::Free, Location::Named).unwrap();
    assert_eq!(
        reopened.source, first.source,
        "the saved node, not a new one"
    );
    assert_eq!(
        reopened_host.graph().descriptions().count(),
        1,
        "no node added"
    );
    assert_eq!(
        reopened.windows, windows,
        "the saved window, with its range"
    );
    assert!(reopened.as_saved, "the graph is the saved one");
    assert_eq!(
        reopened_host.graph().chart(id).unwrap().symbol,
        "SAMPLE",
        "the graph keeps the chart's symbol"
    );
}

#[test]
fn a_chart_no_window_shows_opens_in_a_window_of_its_own() {
    let folder = empty_folder("unshown");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let window = WindowId(4);
    assert!(host.graph_mut().add_window(window));
    let state = ChartState {
        symbol: "SAMPLE".into(),
        timeframe: String::new(),
        window,
    };
    let chart = host.graph_mut().add_chart(state).unwrap();
    // No layout shows the chart.
    host.save_workspace(&folder, &[]).unwrap();

    let mut reopened_host = host_with_sample(&folder);
    hand_empty_preferences(&mut reopened_host, &folder);
    let reopened = open(&mut reopened_host, &folder, Access::Free, Location::Named).unwrap();
    let layout = ChartLayout::single(chart, new_chart());
    assert_eq!(
        reopened.windows,
        [SavedWindow::new(4, Some(layout), Vec::new())],
        "its graph window's, showing every bar"
    );
    assert!(
        reopened_host.graph().chart(chart).is_some(),
        "the chart stays"
    );
    assert!(!reopened.as_saved, "the windows changed since the save");
}

#[test]
fn an_unshown_chart_joins_its_windows_layout() {
    let mut graph = Graph::new();
    let window = WindowId(2);
    assert!(graph.add_window(window));
    let state = ChartState {
        symbol: String::new(),
        timeframe: String::new(),
        window,
    };
    let shown_chart = graph.add_chart(state.clone()).unwrap();
    let unshown = graph.add_chart(state.clone()).unwrap();
    assert!(graph.add_window(WindowId(5)));
    let panels_only = graph
        .add_chart(ChartState {
            window: WindowId(5),
            ..state
        })
        .unwrap();
    let mut windows = vec![
        SavedWindow::new(5, None, Vec::new()),
        SavedWindow::new(
            2,
            Some(ChartLayout::single(shown_chart, new_chart())),
            Vec::new(),
        ),
    ];
    let unshown_charts = [unshown, ChartId(99), panels_only];
    assert_eq!(
        show_unshown(&graph, &mut windows, &unshown_charts),
        BTreeSet::from([WindowKey(2), WindowKey(5)]),
        "both windows changed"
    );
    assert_eq!(
        windows.iter().map(|window| window.key).collect::<Vec<_>>(),
        [2, 5],
        "in order of key"
    );
    let layout = windows[0].layout.as_ref().unwrap();
    let ids: Vec<ChartId> = layout.charts().iter().map(|&(id, _)| id).collect();
    assert_eq!(ids, [shown_chart, unshown], "beside the chart it had");
    assert_eq!(
        windows[1].layout,
        Some(ChartLayout::single(panels_only, new_chart())),
        "a window of panels alone takes it as its only chart"
    );
    assert!(
        show_unshown(&graph, &mut windows, &[ChartId(99)]).is_empty(),
        "a chart the graph doesn't have shows nowhere"
    );
}

#[test]
fn a_saved_workspace_without_the_sample_gets_one() {
    let folder = empty_folder("no-sample");
    empty_host(&folder).save_workspace(&folder, &[]).unwrap();
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert_eq!(sample_node(&host), started.source, "a sample was added");
    assert!(!started.as_saved, "the added node isn't saved yet");
}

/// Each file under `folder` by its path inside it, with its bytes.
fn files_in(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let inside = path.strip_prefix(folder).unwrap().to_path_buf();
                files.insert(inside, fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// A workspace folder holding `file` as its `workspace.json`, and a store of `test.feed`, a
/// plugin the app doesn't load.
fn workspace_with_store(test: &str, file: &[u8]) -> PathBuf {
    let folder = empty_folder(test);
    fs::write(folder.join(WORKSPACE_FILE), file).unwrap();
    let store = folder.join(PLUGINS_FOLDER).join("test.feed");
    fs::create_dir_all(&store).unwrap();
    fs::write(store.join("store"), b"the feed's store").unwrap();
    folder
}

#[test]
fn stores_in_a_folder_without_a_workspace_file_are_kept_and_used() {
    // What a save that a crash stopped before `workspace.json` leaves.
    let folder = empty_folder("stores-without-file");
    let plugins = folder.join(PLUGINS_FOLDER);
    for (plugin, store) in [
        ("test.feed", b"feed".to_vec()),
        (CATALOG_ID, catalog_store("9")),
    ] {
        fs::create_dir_all(plugins.join(plugin)).unwrap();
        fs::write(plugins.join(plugin).join("store"), store).unwrap();
    }
    let (mut host, unsaved) = host_for(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert!(started.unopened.is_none(), "a new workspace");
    run_catalog(&mut host);
    host.save_workspace(&folder, &[]).unwrap();

    let catalog = store_at(&plugins.join(CATALOG_ID).join("store"));
    assert_eq!(
        catalog.get("updates").map(String::as_str),
        Some("2"),
        "its own store"
    );
    assert_eq!(
        fs::read(plugins.join("test.feed").join("store")).unwrap(),
        b"feed",
        "the save kept another plugin's store"
    );
    assert!(!unsaved.exists(), "nothing went to the unsaved stores");
}

#[test]
fn a_workspace_from_a_newer_app_is_left_as_it_was() {
    let folder = workspace_with_store("newer", br#"{"version": 4000000000}"#);
    let before = files_in(&folder);
    let (mut host, unsaved) = host_for(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert!(
        matches!(started.unopened, Some(Unopened::LeftAlone(_))),
        "{:?}",
        started.unopened
    );
    assert!(!started.saves(), "the app saves nothing this run");
    assert_eq!(sample_node(&host), started.source, "a new workspace");
    assert!(!started.as_saved, "the new workspace isn't saved");

    // The new workspace runs, and a plugin keeps its store in the unsaved stores.
    run_catalog(&mut host);
    let store = store_at(&unsaved.join(CATALOG_ID).join("store"));
    assert_eq!(store.get("updates").map(String::as_str), Some("2"));
    assert_eq!(files_in(&folder), before, "nothing in the folder changed");
}

#[test]
fn a_damaged_workspace_is_set_aside_with_its_stores_and_a_new_one_starts() {
    // Not UTF-8, so not text: a file cut short in the middle of a character.
    let damaged = b"{\"version\": 7, \"nodes\": [\xE2\x82";
    let folder = workspace_with_store("damaged", damaged);
    let before = files_in(&folder);
    let (mut host, _) = host_for(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    let Some(Unopened::SetAside { to, .. }) = &started.unopened else {
        panic!("the folder was set aside: {:?}", started.unopened);
    };
    let mut beside = folder.as_os_str().to_owned();
    beside.push(".damaged");
    assert_eq!(*to, PathBuf::from(beside), "beside the old name");
    assert_eq!(
        files_in(to),
        before,
        "the file and its stores, as they were"
    );
    assert!(!folder.exists(), "gone from its place");
    assert!(started.saves(), "the new workspace saves");
    assert_eq!(
        host.graph()
            .descriptions()
            .next()
            .map(|(_, d)| d.kind.as_str()),
        Some(SAMPLE_SOURCE),
        "a new workspace with the sample"
    );
    assert!(!started.as_saved, "the new workspace isn't saved");

    run_catalog(&mut host);
    host.save_workspace(&folder, &[]).unwrap();
    assert!(folder.join(WORKSPACE_FILE).is_file(), "the new one saved");
    let store = store_at(&folder.join("stores-1").join(CATALOG_ID).join("store"));
    assert_eq!(
        store.get("updates").map(String::as_str),
        Some("2"),
        "copied in"
    );
    assert_eq!(files_in(to), before, "the save left the old stores alone");
}

#[test]
fn a_workspace_outside_the_data_folder_that_doesnt_open_is_refused_and_left_as_it_is() {
    let damaged: &[u8] = b"{\"version\": 7, \"nodes\": [\xE2\x82";
    let newer: &[u8] = br#"{"version": 4000000000}"#;
    let foreign: &[u8] = br#"{"version": 2, "projects": {"app": "apps/app"}}"#;
    for (case, file) in [("damaged", damaged), ("newer", newer), ("foreign", foreign)] {
        let folder = workspace_with_store(&format!("refused-elsewhere-{case}"), file);
        fs::write(folder.join("notes.txt"), b"the user's").unwrap();
        let before = files_in(&folder);
        let (mut host, _) = host_for(&folder);
        hand_empty_preferences(&mut host, &folder);
        let error = open(&mut host, &folder, Access::Free, Location::Elsewhere).unwrap_err();
        assert!(
            error.to_string().contains("leaves the folder"),
            "{case}: {error}"
        );
        assert_eq!(files_in(&folder), before, "{case}: every file as it was");

        let error = switch(&mut host, &folder, Location::Elsewhere).unwrap_err();
        assert!(error.graph_kept, "{case}: the host keeps its graph");
        assert_eq!(files_in(&folder), before, "{case}: a switch leaves it too");
    }
}

#[test]
fn a_folder_in_the_workspaces_folder_is_named_and_any_other_elsewhere() {
    let data = empty_folder("location");
    let workspaces = data.join("workspaces");
    assert_eq!(
        Location::of(&workspaces, &workspaces.join("a")),
        Location::Named
    );
    assert_eq!(
        Location::of(&workspaces, &data.join("a")),
        Location::Elsewhere
    );
    assert_eq!(
        Location::of(&workspaces, &workspaces.join("a/b")),
        Location::Elsewhere
    );
}

#[test]
fn damaged_files_are_set_aside_while_newer_and_unreadable_ones_stay_untouched() {
    let io = |kind| WorkspaceError::Io {
        path: PathBuf::from(WORKSPACE_FILE),
        error: io::Error::from(kind),
    };
    let load = WorkspaceError::Load(LoadError::IdTooHigh {
        node: NodeId::from_index(1 << 20),
    });
    let read = |text: &str| {
        let folder = empty_folder("read-error");
        fs::write(folder.join(WORKSPACE_FILE), text).unwrap();
        empty_host(&folder).open_workspace(&folder).unwrap_err()
    };
    let cases = [
        (io(io::ErrorKind::InvalidData), true, "not UTF-8"),
        (
            io(io::ErrorKind::PermissionDenied),
            false,
            "not allowed to read",
        ),
        (load, true, "a graph that doesn't load"),
        (
            read(r#"{"version": 4000000000}"#),
            false,
            "a newer format version",
        ),
        (read("not a workspace"), true, "not valid workspace JSON"),
    ];
    for (error, damaged, case) in cases {
        assert_eq!(is_damaged(&error), damaged, "{case}: {error}");
    }
}

#[test]
fn set_aside_never_overwrites_an_older_damaged_file() {
    let folder = empty_folder("set-aside");
    let file = folder.join(WORKSPACE_FILE);
    let names = [
        "workspace.json.damaged",
        "workspace.json.damaged.1",
        "workspace.json.damaged.2",
    ];
    for (round, name) in names.iter().enumerate() {
        fs::write(&file, format!("round {round}")).unwrap();
        let to = set_aside(&file).unwrap();
        assert_eq!(to, folder.join(name), "round {round}");
    }
    let kept: Vec<String> = names
        .iter()
        .map(|name| fs::read_to_string(folder.join(name)).unwrap())
        .collect();
    assert_eq!(kept, ["round 0", "round 1", "round 2"], "each file kept");
    let missing: PathBuf = folder.join("missing.json");
    assert!(
        set_aside(&missing).is_err(),
        "a missing file can't be moved"
    );
}

/// An app edit of the layouts of the windows `keys`, as `Windows` writes one: netstrings of the
/// tag, then each key and its layout.
fn layout_edit(tag: &str, keys: &[u64]) -> SavedEdit {
    let netstring = |text: &str| format!("{}:{text},", text.len());
    let mut text = netstring(tag);
    for key in keys {
        text.push_str(&netstring(&key.to_string()));
        text.push_str(&netstring("null"));
    }
    SavedEdit::App(AppEdit {
        apply: text.into_bytes(),
        take_back: Vec::new(),
    })
}

#[test]
fn a_step_lays_out_a_window_only_through_a_layout_edit_naming_it() {
    let relaid = BTreeSet::from([WindowKey(2)]);
    let tag = "achart-desktop.layouts.1";
    assert!(lays_out(&[layout_edit(tag, &[1, 2])], &relaid));
    assert!(
        !lays_out(&[layout_edit(tag, &[1])], &relaid),
        "another window"
    );
    assert!(
        !lays_out(&[layout_edit("achart-desktop.layouts.2", &[2])], &relaid),
        "a version walked skips"
    );
    assert!(
        !lays_out(&[layout_edit("app.other", &[2])], &relaid),
        "not a layout"
    );
    let damaged = SavedEdit::App(AppEdit {
        apply: b"24:achart-desktop.layouts.1,1:2,9:".to_vec(),
        take_back: Vec::new(),
    });
    assert!(!lays_out(&[damaged], &relaid), "cut short");
    assert!(
        !lays_out(&[SavedEdit::RemoveWindow { id: WindowId(2) }], &relaid),
        "the graph checks its own edits"
    );
    let take_back = SavedEdit::App(AppEdit {
        apply: Vec::new(),
        take_back: b"24:achart-desktop.layouts.1,1:2,4:null,".to_vec(),
    });
    assert!(lays_out(&[take_back], &relaid), "either side");
}

#[test]
fn repair_reports_counts_only_for_lost_steps_and_settings() {
    let migration = |count| super::migration_message("Candles", count);
    assert_eq!(migration(0), None);
    assert_eq!(
        migration(1).as_deref(),
        Some("reset 1 setting while upgrading Candles")
    );
    assert_eq!(
        migration(2).as_deref(),
        Some("reset 2 settings while upgrading Candles")
    );

    let message = |undo_dropped, redo_dropped| {
        dropped_message(Repaired {
            undo_dropped,
            redo_dropped,
        })
    };
    assert_eq!(message(0, 0), None, "nothing dropped");
    assert_eq!(
        message(1, 0).as_deref(),
        Some("Repair removed 1 history step")
    );
    assert_eq!(
        message(0, 1).as_deref(),
        Some("Repair removed 1 history step")
    );
    assert_eq!(
        message(2, 3).as_deref(),
        Some("Repair removed 5 history steps")
    );
}

#[test]
fn a_graph_edited_before_the_open_still_starts_without_a_repair() {
    let folder = empty_folder("edited-first");
    let mut host = host_with_sample(&folder);
    assert!(host.graph_mut().add_window(WindowId(1)));
    hand_empty_preferences(&mut host, &folder);
    let started = open(&mut host, &folder, Access::Free, Location::Named).unwrap();
    assert_eq!(sample_node(&host), started.source, "the sample was added");
    let repaired = end_repair(&mut host, &started.relaid);
    assert_eq!(repaired, Repaired::default(), "no repair was open");
    assert!(host.graph().can_undo(), "the add is an ordinary step");
}

#[test]
fn a_new_chart_shows_its_newest_bars_at_a_readable_width() {
    let achart_view::ChartRange::Latest(latest) = new_chart().range else {
        panic!("a new chart follows its newest bars");
    };
    assert!((latest.bar_width() - 7.5).abs() < f64::EPSILON);
    assert!((latest.room() - 4.0).abs() < f64::EPSILON);
}

#[test]
fn a_new_chart_keeps_its_prices_clear_of_the_panes_edges() {
    let chart = new_chart();
    let [pane] = chart.panes.panes() else {
        panic!("one pane");
    };
    let margins = pane.axes[0].margins;
    assert!((margins.top - 0.15).abs() < f64::EPSILON);
    assert!((margins.bottom - 0.07).abs() < f64::EPSILON);
}
