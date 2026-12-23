use std::fmt::Debug;

use achart_core::{
    Change, ChartId, ColumnSpec, ColumnType, Context, Input, Node, NodeDescription, NodeError,
    NodeId, Owner, Schema, WindowId,
};
use achart_desktop::Host;

use super::{
    drop_all_replaced, drop_replaced, feed_all_moved, hand_over, kept_for, orphans, owns_kept,
    settle, unread,
};
use crate::app::tests::app;
use crate::bundled::{KRAKEN_SOURCE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::charts::{candles_of, feed_readers, open_window, show_bars, waits};
use crate::test_support::{
    add_kraken, add_plugin_node, empty_folder, full_app, host_with_sample, kraken_wasm,
    moving_average_wasm,
};
use crate::workspace::{add_sample, sample_node};

/// A node with one output of closes unless it `reads` anything, as an alert would.
#[derive(Debug)]
struct Closes {
    reads: Vec<Schema>,
}

fn closes() -> Schema {
    Schema {
        columns: vec![ColumnSpec::new("close", ColumnType::F64)],
        key: None,
        tags: Vec::new(),
    }
}

impl Node for Closes {
    fn inputs(&self) -> Vec<Schema> {
        self.reads.clone()
    }

    fn outputs(&self) -> Vec<Schema> {
        self.reads.is_empty().then(closes).into_iter().collect()
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new(); usize::from(self.reads.is_empty())])
    }
}

const KIND: &str = "test.kind";

/// Adds a node of [`KIND`] owned by `chart`, which reads closes if it `reads`.
fn add(host: &mut Host, chart: ChartId, reads: bool) -> NodeId {
    let inputs = reads.then(|| closes().columns);
    add_reader(host, chart, inputs.as_slice())
}

/// Adds a node of [`KIND`] owned by `chart`, with an input for each of `inputs`, its columns.
fn add_reader(host: &mut Host, chart: ChartId, inputs: &[Vec<ColumnSpec>]) -> NodeId {
    let description = NodeDescription {
        kind: KIND.into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    let reads = inputs.iter().map(|columns| Schema {
        columns: columns.clone(),
        key: None,
        tags: Vec::new(),
    });
    let node = Closes {
        reads: reads.collect(),
    };
    host.graph_mut()
        .add_owned(Box::new(node), description, Owner::Chart(chart))
        .unwrap()
}

#[test]
fn only_an_unread_source_beside_one_that_is_read_goes() {
    let folder = empty_folder("sources-replaced");
    let (app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, layout) = layout.charts()[0];
    let first = add(&mut host, chart, false);
    let second = add(&mut host, chart, false);
    assert_eq!(
        drop_replaced(&mut host, KIND),
        0,
        "the chart draws the shared sample, so neither replaced the other"
    );

    let reader = add(&mut host, chart, true);
    let graph = host.graph_mut();
    graph.connect(first.output(0), reader.input(0)).unwrap();
    show_bars(graph, &app.bars, chart, layout, second).unwrap();
    assert!(candles_of(graph, chart).is_some());
    let unread_reader = add(&mut host, chart, true);
    assert_eq!(drop_replaced(&mut host, KIND), 0, "each is read");
    let unread = add(&mut host, chart, false);
    let shared = add(&mut host, chart, false);
    host.graph_mut().set_owner(shared, None).unwrap();
    assert_eq!(drop_replaced(&mut host, "test.other"), 0);
    assert_eq!(drop_all_replaced(&mut host), 0, "no source to pick");
    assert_eq!(drop_replaced(&mut host, KIND), 1);
    let graph = host.graph();
    assert!(graph.description(unread).is_none());
    for node in [first, second, reader, unread_reader, shared] {
        assert!(graph.description(node).is_some(), "{node} stays");
    }
}

#[test]
fn a_source_read_by_a_node_whose_plugin_is_missing_stays() {
    let folder = empty_folder("sources-unbuilt-reader");
    let (app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, layout) = layout.charts()[0];
    let [drawn, source] = [(); 2].map(|()| {
        let node = add_sample(&mut host).unwrap();
        let owner = Some(Owner::Chart(chart));
        host.graph_mut().set_owner(node, owner).unwrap();
        node
    });
    show_bars(host.graph_mut(), &app.bars, chart, layout, drawn).unwrap();
    let reader = add(&mut host, chart, true);
    let graph = host.graph_mut();
    graph.connect(source.output(0), reader.input(0)).unwrap();
    let saved = folder.join("saved");
    host.save_workspace(&saved, &app.windows.saved()).unwrap();

    let mut host = host_with_sample(&saved);
    host.open_workspace(&saved).unwrap();
    assert_eq!(host.unconnected().len(), 1, "no plugin builds the reader");
    assert!(host.graph().connections(source).is_empty());
    assert_eq!(drop_replaced(&mut host, SAMPLE_SOURCE), 0);
}

#[test]
fn a_node_is_an_orphan_only_once_its_owner_is_gone() {
    let folder = empty_folder("sources-orphans");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let other = open_window(&mut host, &mut app.windows, &app.bars, None).unwrap();
    let other_chart = app.windows.window(other).unwrap().focus().unwrap();
    let owners = [
        Owner::Chart(chart),
        Owner::Window(WindowId(window.0)),
        Owner::Chart(other_chart),
        Owner::Window(WindowId(other.0)),
    ];
    let nodes = owners.map(|owner| {
        let node = add_kraken(&mut host);
        host.graph_mut().set_owner(node, Some(owner)).unwrap();
        node
    });
    let shared = add_kraken(&mut host);
    assert!(!owns_kept(&host, &[chart]), "nothing is removed");
    host.unload_plugin_keeping(KRAKEN_SOURCE).unwrap();
    assert_eq!(host.unbuilt_nodes().len(), 5);
    assert!(owns_kept(&host, &[ChartId(99), chart]));
    assert!(!owns_kept(&host, &[ChartId(99)]));
    assert!(
        orphans(&host, KRAKEN_SOURCE).is_empty(),
        "every owner is there"
    );
    app.windows.close(&mut host, other);
    assert_eq!(orphans(&host, KRAKEN_SOURCE), nodes[2..]);
    assert!(!orphans(&host, KRAKEN_SOURCE).contains(&shared));
    assert!(orphans(&host, SAMPLE_SOURCE).is_empty());
}

#[test]
fn an_indicator_follows_its_chart_from_any_source() {
    let folder = empty_folder("sources-cross-chart");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let sample = sample_node(&host).unwrap();
    let other = open_window(&mut host, &mut app.windows, &app.bars, None).unwrap();
    let other = app.windows.window(other).unwrap().focus().unwrap();
    let theirs = add_kraken(&mut host);
    let owner = Some(Owner::Chart(other));
    host.graph_mut().set_owner(theirs, owner).unwrap();
    let reader = add(&mut host, chart, true);
    let read_theirs = |host: &mut Host| {
        let graph = host.graph_mut();
        graph.disconnect(reader.input(0));
        graph.connect(theirs.output(0), reader.input(0)).unwrap();
    };
    let from = |host: &Host| {
        let wires = host.graph().connections(reader);
        wires.first().map(|wire| wire.from.node)
    };
    read_theirs(&mut host);
    assert_eq!(feed_all_moved(&mut host), 1);
    assert_eq!(from(&host), Some(sample), "its chart draws the sample");
    assert_eq!(feed_all_moved(&mut host), 0);

    read_theirs(&mut host);
    host.unload_plugin_keeping(KRAKEN_SOURCE).unwrap();
    assert_eq!(from(&host), None);
    assert_eq!(feed_all_moved(&mut host), 1, "it doesn't wait for theirs");
    assert_eq!(from(&host), Some(sample));
}

#[test]
fn an_input_waits_for_the_source_its_chart_draws() {
    let folder = empty_folder("sources-wait-drawn");
    let (app, mut host, window) = full_app(&folder);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, layout) = layout.charts()[0];
    let kraken = add_kraken(&mut host);
    show_bars(host.graph_mut(), &app.bars, chart, layout, kraken).unwrap();
    let reader = add(&mut host, chart, true);
    let graph = host.graph_mut();
    graph.connect(kraken.output(0), reader.input(0)).unwrap();
    assert!(!waits(&host, chart, reader.input(0)), "it's fed");
    host.unload_plugin_keeping(KRAKEN_SOURCE).unwrap();
    assert!(waits(&host, chart, reader.input(0)));
    let revision = host.graph().revision();
    feed_readers(&mut host, chart, None);
    assert_eq!(
        host.graph().revision(),
        revision,
        "nothing to do until then"
    );
    host.load_plugin(&kraken_wasm(), &[]).unwrap();
    let wires = host.graph().connections(reader);
    assert_eq!(wires.first().map(|wire| wire.from.node), Some(kraken));
}

#[test]
fn an_input_waits_for_another_indicator() {
    let folder = empty_folder("sources-wait-indicator");
    let (app, mut host, window) = full_app(&folder);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let sample = sample_node(&host).unwrap();
    let average = add_plugin_node(&mut host, MOVING_AVERAGE);
    let graph = host.graph_mut();
    let owner = Some(Owner::Chart(chart));
    graph.set_owner(average, owner).unwrap();
    graph.connect(sample.output(0), average.input(0)).unwrap();
    let reader = add_reader(&mut host, chart, &[Vec::new(), closes().columns]);
    let graph = host.graph_mut();
    graph.connect(average.output(0), reader.input(0)).unwrap();
    assert_eq!(feed_all_moved(&mut host), 0, "it reads the average");
    host.unload_plugin_keeping(MOVING_AVERAGE).unwrap();
    assert_eq!(feed_all_moved(&mut host), 0);
    feed_readers(&mut host, chart, None);
    assert!(
        host.graph().connections(reader).is_empty(),
        "both stay open"
    );
    host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    let wires = host.graph().connections(reader);
    assert_eq!(wires.len(), 1, "the second was never fed");
    assert_eq!(wires[0].from.node, average);
}

#[test]
fn an_edit_needs_the_plugins_its_charts_own_or_read() {
    let folder = empty_folder("sources-kept-for");
    let (app, mut host, window) = full_app(&folder);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let other = ChartId(99);
    let kraken = add_kraken(&mut host);
    let average = add_plugin_node(&mut host, MOVING_AVERAGE);
    let graph = host.graph_mut();
    graph.connect(kraken.output(0), average.input(0)).unwrap();
    assert!(kept_for(&host, &[chart]).is_empty(), "both are there");
    host.unload_plugin_keeping(KRAKEN_SOURCE).unwrap();
    assert!(kept_for(&host, &[chart]).is_empty(), "no chart's");
    let owner = Some(Owner::Chart(chart));
    host.graph_mut().set_owner(average, owner).unwrap();
    let kinds = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
    assert_eq!(kept_for(&host, &[chart]), kinds(&[KRAKEN_SOURCE]));
    assert!(kept_for(&host, &[other]).is_empty());
    host.unload_plugin_keeping(MOVING_AVERAGE).unwrap();
    let both = kinds(&[KRAKEN_SOURCE, MOVING_AVERAGE]);
    assert_eq!(kept_for(&host, &[other, chart]), both);
}

#[test]
fn an_unowned_source_goes_to_the_chart_that_reads_it_or_goes() {
    let folder = empty_folder("sources-settle");
    let (app, mut host, window) = full_app(&folder);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, layout) = layout.charts()[0];
    let [drawn, read, unread] = [(); 3].map(|()| add_kraken(&mut host));
    show_bars(host.graph_mut(), &app.bars, chart, layout, drawn).unwrap();
    let reader = add(&mut host, chart, true);
    let graph = host.graph_mut();
    graph.connect(read.output(0), reader.input(0)).unwrap();
    let source = add_kraken(&mut host);
    let unowned = add(&mut host, chart, true);
    let graph = host.graph_mut();
    graph.set_owner(unowned, None).unwrap();
    graph.connect(source.output(0), unowned.input(0)).unwrap();
    assert_eq!(settle(&mut host, &[]), 3, "the sample has no catalog");
    assert!(host.graph().description(source).is_some(), "it's read");
    assert_eq!(host.graph().owner(source), None);
    let graph = host.graph();
    assert_eq!(graph.owner(drawn), Some(Owner::Chart(chart)));
    assert_eq!(graph.owner(read), Some(Owner::Chart(chart)));
    assert!(graph.description(unread).is_none(), "no screen shows it");
    let sample = sample_node(&host).unwrap();
    assert_eq!(host.graph().owner(sample), None);
    assert_eq!(settle(&mut host, &[sample]), 1, "one asked for goes too");
}

#[test]
fn a_source_is_unread_only_if_no_screen_shows_it() {
    let folder = empty_folder("sources-unread");
    let (app, mut host, window) = full_app(&folder);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, layout) = layout.charts()[0];
    let [drawn, charts, windows, unowned] = [(); 4].map(|()| add_kraken(&mut host));
    add_reader(&mut host, chart, &[closes().columns]);
    let graph = host.graph_mut();
    let window = Owner::Window(WindowId(window.0));
    graph.set_owner(charts, Some(Owner::Chart(chart))).unwrap();
    graph.set_owner(windows, Some(window)).unwrap();
    show_bars(graph, &app.bars, chart, layout, drawn).unwrap();
    assert_eq!(unread(&host), [charts, unowned].into());
}

#[test]
fn only_a_chart_that_stays_takes_a_source_over() {
    let folder = empty_folder("sources-hand-over");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = sample_node(&host).unwrap();
    let other = open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let [first, second] =
        [window, other].map(|window| app.windows.window(window).unwrap().focus().unwrap());
    let own = |host: &mut Host| {
        let owner = Some(Owner::Chart(first));
        host.graph_mut().set_owner(sample, owner).unwrap();
    };
    own(&mut host);
    hand_over(host.graph_mut(), &[first, second]);
    assert_eq!(host.graph().owner(sample), Some(Owner::Chart(first)));
    hand_over(host.graph_mut(), &[first]);
    assert_eq!(host.graph().owner(sample), Some(Owner::Chart(second)));
}
