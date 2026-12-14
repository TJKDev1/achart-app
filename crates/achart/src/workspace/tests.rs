use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use achart_core::{AppEdit, ChartId, ChartState, Graph, Repaired, SavedEdit, Timestamp, WindowId};
use achart_desktop::{Preferences, SavedWindow, WORKSPACE_FILE, WindowKey};
use achart_view::{ChartLayout, Viewport};

use super::{
    dropped_message, end_repair, lays_out, new_chart, open, sample_node, set_aside, show_unshown,
};
use crate::bundled::SAMPLE_SOURCE;
use crate::test_support::{empty_folder, empty_host, host_with_sample};

fn preferences(folder: &std::path::Path) -> Preferences {
    Preferences::empty(folder.join("preferences.toml"))
}

#[test]
fn the_first_run_starts_a_workspace_with_the_sample_source() {
    let folder = empty_folder("first-run");
    let mut host = host_with_sample(&folder);
    let started = open(&mut host, &preferences(&folder), &folder).unwrap();
    assert_eq!(
        sample_node(&host),
        Some(started.source),
        "the chart's source"
    );
    assert_eq!(host.graph().descriptions().count(), 1, "one node");
    assert!(!started.as_saved, "nothing was saved yet");
    assert!(started.set_aside.is_none(), "nothing was damaged");
}

#[test]
fn a_saved_workspace_opens_with_its_source_and_chart() {
    let folder = empty_folder("reopen");
    let mut host = host_with_sample(&folder);
    let first = open(&mut host, &preferences(&folder), &folder).unwrap();
    let mut chart = new_chart();
    chart.viewport = Some(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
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
    let reopened = open(&mut reopened_host, &preferences(&folder), &folder).unwrap();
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
    open(&mut host, &preferences(&folder), &folder).unwrap();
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
    let reopened = open(&mut reopened_host, &preferences(&folder), &folder).unwrap();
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
    let started = open(&mut host, &preferences(&folder), &folder).unwrap();
    assert_eq!(
        sample_node(&host),
        Some(started.source),
        "a sample was added"
    );
    assert!(!started.as_saved, "the added node isn't saved yet");
}

#[test]
fn a_damaged_workspace_is_set_aside_and_a_new_one_starts() {
    let folder = empty_folder("damaged");
    let file = folder.join(WORKSPACE_FILE);
    fs::write(&file, "not a workspace").unwrap();
    let mut host = host_with_sample(&folder);
    let started = open(&mut host, &preferences(&folder), &folder).unwrap();
    let set_aside = started.set_aside.expect("the file was set aside");
    assert_eq!(
        set_aside.to,
        folder.join("workspace.json.damaged"),
        "beside the old name"
    );
    assert_eq!(
        fs::read_to_string(&set_aside.to).unwrap(),
        "not a workspace",
        "the damaged file is kept as it was"
    );
    assert!(!file.exists(), "the damaged file is gone from its place");
    assert_eq!(
        host.graph()
            .descriptions()
            .next()
            .map(|(_, d)| d.kind.as_str()),
        Some(SAMPLE_SOURCE),
        "a new workspace with the sample"
    );
    assert!(!started.as_saved, "the new workspace isn't saved");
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
fn dropped_steps_are_reported_with_their_count() {
    let message = |undo_dropped, redo_dropped| {
        dropped_message(Repaired {
            undo_dropped,
            redo_dropped,
        })
    };
    assert_eq!(message(0, 0), None, "nothing dropped");
    let end = "that no longer apply to the workspace as opened";
    assert_eq!(
        message(1, 0),
        Some(format!("dropped 1 saved undo step {end}"))
    );
    assert_eq!(
        message(0, 1),
        Some(format!("dropped 1 saved undo step {end}"))
    );
    assert_eq!(
        message(2, 3),
        Some(format!("dropped 5 saved undo steps {end}"))
    );
}

#[test]
fn a_graph_edited_before_the_open_still_starts_without_a_repair() {
    let folder = empty_folder("edited-first");
    let mut host = host_with_sample(&folder);
    assert!(host.graph_mut().add_window(WindowId(1)));
    let started = open(&mut host, &preferences(&folder), &folder).unwrap();
    assert_eq!(
        sample_node(&host),
        Some(started.source),
        "the sample was added"
    );
    let repaired = end_repair(&mut host, &started.relaid);
    assert_eq!(repaired, Repaired::default(), "no repair was open");
    assert!(host.graph().can_undo(), "the add is an ordinary step");
}
