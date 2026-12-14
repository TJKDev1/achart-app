use std::fs;
use std::path::PathBuf;

use achart_core::{ChartId, ChartState, Graph, Timestamp, WindowId};
use achart_desktop::{Preferences, SavedWindow, WORKSPACE_FILE};
use achart_view::{ChartLayout, Viewport};

use super::{new_chart, open, sample_node, set_aside, show_unshown};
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
    assert!(show_unshown(&graph, &mut windows, &unshown_charts));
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
        !show_unshown(&graph, &mut windows, &[ChartId(99)]),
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
