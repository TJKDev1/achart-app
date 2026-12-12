use std::fs;
use std::path::PathBuf;

use achart_core::Timestamp;
use achart_desktop::{Preferences, SavedWindow, WORKSPACE_FILE};
use achart_view::{ChartLayout, Viewport};

use super::{new_chart, open, sample_node, set_aside};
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
    chart.symbol = Some("SAMPLE".into());
    chart.viewport = Some(Viewport::new(Timestamp(10), Timestamp(20)).unwrap());
    let windows = [SavedWindow {
        key: 3,
        layout: Some(ChartLayout::single(chart)),
        panels: Vec::new(),
    }];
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
