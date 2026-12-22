use std::fmt::Debug;

use achart_core::{
    Change, ChartId, ColumnSpec, ColumnType, Context, Input, Node, NodeDescription, NodeError,
    NodeId, Owner, Schema,
};
use achart_desktop::Host;

use super::{drop_all_replaced, drop_replaced};
use crate::app::tests::app;
use crate::bundled::SAMPLE_SOURCE;
use crate::charts::{candles_of, show_bars};
use crate::test_support::{empty_folder, host_with_sample};
use crate::workspace::add_sample;

/// A node with one output of closes unless it `reads` one, as an alert would.
#[derive(Debug)]
struct Closes {
    reads: bool,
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
        self.reads.then(closes).into_iter().collect()
    }

    fn outputs(&self) -> Vec<Schema> {
        (!self.reads).then(closes).into_iter().collect()
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new(); usize::from(!self.reads)])
    }
}

const KIND: &str = "test.kind";

/// Adds a node of [`KIND`] owned by `chart`.
fn add(host: &mut Host, chart: ChartId, reads: bool) -> NodeId {
    let description = NodeDescription {
        kind: KIND.into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    host.graph_mut()
        .add_owned(Box::new(Closes { reads }), description, Owner::Chart(chart))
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
