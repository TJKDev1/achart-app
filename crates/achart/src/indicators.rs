//! The indicators on a chart, such as an average or RSI, and taking them off it (#176).
//!
//! An indicator is a node the chart owns that reads something, with the series that draw it. One
//! that reads another goes with it, since it has nothing left to read.

use std::collections::BTreeSet;

use achart_core::{
    ChartId, Connection, NodeDescription, NodeId, Owner, PaneId, SeriesId, Settings,
};
use achart_desktop::{ChartWindow, Host, WindowKey, Windows};
use achart_host::{Command, SettingsCodec as _};

use crate::report;
use crate::settings_ui::catalog::indicator_name;

/// The app's command that lists the indicators to remove, in the search and in a chart's menu.
pub(crate) const REMOVE: &str = "indicators.remove";
/// What the ids of the commands that remove an indicator start with. The node's number follows, or
/// [`ALL`].
pub(crate) const REMOVE_ONE: &str = "indicators.remove.";
/// What follows [`REMOVE_ONE`] to remove every one of a chart, before the chart's number.
pub(crate) const ALL: &str = "all.";

/// An indicator on a chart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Indicator {
    pub(crate) node: NodeId,
    /// Its plugin's id.
    pub(crate) plugin: String,
    /// What it goes by, such as `EMA 20`.
    pub(crate) name: String,
    /// The names of those that read it, directly or not, and go with it.
    pub(crate) readers: Vec<String>,
}

impl Indicator {
    /// The id of the command that removes it. The search orders rows that fit alike by their ids, as
    /// text, so the number is as long for every node and they come in the order they were added.
    pub(crate) fn command(&self) -> String {
        format!("{REMOVE_ONE}{:020}", self.node.index())
    }

    /// What removes it, with what else goes: `Remove EMA 20` or `Remove RSI 14 with EMA 9`.
    pub(crate) fn remove_label(&self) -> String {
        format!("Remove {}{}", self.name, self.with_readers())
    }

    /// As [`remove_label`](Self::remove_label), beside its name: `Remove` or `Remove with EMA 9`.
    pub(crate) fn remove_here_label(&self) -> String {
        format!("Remove{}", self.with_readers())
    }

    /// What goes with it, if anything does.
    fn with_readers(&self) -> String {
        match &self.readers[..] {
            [] => String::new(),
            [reader] => format!(" with {reader}"),
            readers => format!(" with {} others", readers.len()),
        }
    }

    /// The undo step that removed it, which its toast shows: `EMA 20 removed`.
    pub(crate) fn removed_label(&self) -> String {
        match &self.readers[..] {
            [] => format!("{} removed", self.name),
            readers => removed_label(readers.len() + 1),
        }
    }
}

/// The commands that remove one of `indicators`, those on `chart`, and all of them if there are
/// several.
pub(crate) fn commands(chart: ChartId, indicators: &[Indicator]) -> Vec<Command> {
    let mut commands: Vec<Command> = indicators
        .iter()
        .map(|indicator| Command::new(indicator.command(), indicator.remove_label()))
        .collect();
    if indicators.len() > 1 {
        commands.push(Command::new(
            format!("{REMOVE_ONE}{ALL}{}", chart.0),
            remove_all_label(indicators.len()),
        ));
    }
    commands
}

/// What removes all `count` indicators, at least two.
pub(crate) fn remove_all_label(count: usize) -> String {
    format!("Remove {count} indicators")
}

/// The undo step that removed `count` indicators, at least two.
pub(crate) fn removed_label(count: usize) -> String {
    format!("{count} indicators removed")
}

/// The indicators on `chart`, in the order they were added. Those of a removed plugin, which `host`
/// keeps for a restore, are among them.
pub(crate) fn on(host: &Host, chart: ChartId) -> Vec<Indicator> {
    let wires = wires(host);
    let nodes = nodes_on(host, chart, &wires);
    let named = |node: NodeId| name_of(host, node);
    nodes
        .iter()
        .map(|&node| Indicator {
            node,
            plugin: described(host, node).map_or_else(String::new, |node| node.kind.clone()),
            name: named(node),
            readers: with_readers(&wires, &nodes, &[node])
                .into_iter()
                .filter(|&reader| reader != node)
                .map(named)
                .collect(),
        })
        .collect()
}

/// The chart and the indicators on it that `which` names, what follows [`REMOVE_ONE`] in a command's
/// id: one, or each on the chart. `None` if they are gone.
pub(crate) fn named(host: &Host, which: &str) -> Option<(ChartId, Vec<Indicator>)> {
    let mut charts = host.graph().charts().map(|(chart, _)| chart);
    if let Some(number) = which.strip_prefix(ALL) {
        let chart = charts.find(|chart| chart.0.to_string() == number)?;
        return Some((chart, on(host, chart)));
    }
    let number: usize = which.parse().ok()?;
    charts.find_map(|chart| {
        let mut indicators = on(host, chart).into_iter();
        let one = indicators.find(|one| one.node.index() == number)?;
        Some((chart, vec![one]))
    })
}

/// Whether any chart has an indicator.
pub(crate) fn any(host: &Host) -> bool {
    let wires = wires(host);
    let mut charts = host.graph().charts();
    charts.any(|(chart, _)| !nodes_on(host, chart, &wires).is_empty())
}

/// Takes `nodes` off `chart`, with the indicators that read them, the series that draw them and the
/// panes that empties, as one undo step called `label`. The nodes of a removed plugin have to be
/// built for it ([`crate::app::AChart::with_kept`]).
///
/// A node that another chart still draws or reads goes to that chart.
pub(crate) fn remove(
    host: &mut Host,
    windows: &mut Windows,
    (chart, nodes): (ChartId, &[NodeId]),
    label: &str,
) {
    let wires = wires(host);
    let gone = with_readers(&wires, &nodes_on(host, chart, &wires), nodes);
    let (series, panes) = drawn_by(host, chart, &gone);
    host.graph_mut().begin_group_with_label(label);
    for id in series {
        drop(host.graph_mut().remove_series(id));
    }
    // The last added first, so a reader goes before what it reads.
    for &node in gone.iter().rev() {
        match reader_elsewhere(host, node) {
            Some(other) => {
                let _owned = host.graph_mut().set_owner(node, Some(Owner::Chart(other)));
            }
            None => {
                let _removed = host.graph_mut().remove(node);
            }
        }
    }
    close_empty(host, windows, chart, &panes);
    host.graph_mut().end_group();
}

/// Every wire, those `host` keeps for the nodes of a removed plugin too.
fn wires(host: &Host) -> Vec<Connection> {
    let graph = host.graph();
    let built = graph.descriptions().flat_map(|(node, _)| {
        graph
            .connections(node)
            .into_iter()
            .filter(move |wire| wire.to.node == node)
    });
    let kept = host.unconnected().iter().map(|wire| wire.connection);
    built.chain(kept).collect()
}

/// The nodes `chart` owns that read something, in the order they were added.
fn nodes_on(host: &Host, chart: ChartId, wires: &[Connection]) -> Vec<NodeId> {
    let graph = host.graph();
    let built = graph
        .owned_by(Owner::Chart(chart))
        .into_iter()
        .filter(|&node| graph.inputs(node).is_some_and(|inputs| !inputs.is_empty()));
    let kept = host
        .unbuilt_nodes()
        .iter()
        .filter(|entry| entry.owner == Some(Owner::Chart(chart)))
        .filter(|entry| {
            host.removed_plugins()
                .contains_key(&entry.node.description.kind)
        })
        .map(|entry| entry.node.id)
        .filter(|&node| wires.iter().any(|wire| wire.to.node == node));
    let nodes: BTreeSet<NodeId> = built.chain(kept).collect();
    nodes.into_iter().collect()
}

/// `nodes` and those of `all` that read one of them, directly or not, in the order of `all`.
fn with_readers(wires: &[Connection], all: &[NodeId], nodes: &[NodeId]) -> Vec<NodeId> {
    let mut gone: BTreeSet<NodeId> = nodes.iter().copied().collect();
    loop {
        let readers: Vec<NodeId> = wires
            .iter()
            .filter(|wire| gone.contains(&wire.from.node) && !gone.contains(&wire.to.node))
            .map(|wire| wire.to.node)
            .filter(|reader| all.contains(reader))
            .collect();
        if readers.is_empty() {
            break;
        }
        gone.extend(readers);
    }
    all.iter()
        .copied()
        .filter(|node| gone.contains(node))
        .collect()
}

/// The series of `chart` that draw one of `nodes`, and the panes they are in.
fn drawn_by(host: &Host, chart: ChartId, nodes: &[NodeId]) -> (Vec<SeriesId>, BTreeSet<PaneId>) {
    let graph = host.graph();
    let drawing = graph.series_in_order().filter(|(_, series)| {
        series.owner == Some(Owner::Chart(chart))
            && series.inputs.iter().any(|port| nodes.contains(&port.node))
    });
    let mut panes = BTreeSet::new();
    let mut ids = Vec::new();
    for (id, series) in drawing {
        ids.push(id);
        let here = series.placements.iter().filter(|at| at.chart == chart);
        panes.extend(here.map(|at| at.pane));
    }
    (ids, panes)
}

/// The chart of a series or a node that still reads `node`.
fn reader_elsewhere(host: &Host, node: NodeId) -> Option<ChartId> {
    let graph = host.graph();
    let chart_of = |owner: Option<Owner>| match owner {
        Some(Owner::Chart(chart)) => Some(chart),
        Some(Owner::Window(_) | Owner::Node(_)) | None => None,
    };
    let drawn = graph
        .series_in_order()
        .filter(|(_, series)| series.inputs.iter().any(|port| port.node == node))
        .find_map(|(_, series)| chart_of(series.owner));
    drawn.or_else(|| {
        let wires = graph.connections(node);
        let mut readers = wires.iter().filter(|wire| wire.from.node == node);
        readers.find_map(|wire| chart_of(graph.owner(wire.to.node)))
    })
}

/// Closes those of `panes` that no series of `chart` is in any more. The last pane stays. One that
/// can't close is reported and stays empty.
fn close_empty(host: &mut Host, windows: &mut Windows, chart: ChartId, panes: &BTreeSet<PaneId>) {
    let Some(window) = host
        .graph()
        .chart(chart)
        .map(|state| WindowKey(state.window.0))
    else {
        return;
    };
    let layout = windows.window(window).and_then(ChartWindow::layout);
    let Some(mut left) = layout.and_then(|layout| Some(layout.chart(chart)?.panes.clone())) else {
        return;
    };
    for &pane in panes {
        if host.graph().series_in_pane(chart, pane).next().is_none() {
            // The layout refuses to lose its last pane.
            let _index = left.remove_pane(pane);
        }
    }
    if let Err(error) = windows.set_panes(host, window, chart, left) {
        report(&format!(
            "couldn't close the empty panes of {chart}: {error}"
        ));
    }
}

/// What `node`, built or kept for a restore, goes by.
fn name_of(host: &Host, node: NodeId) -> String {
    let Some(description) = described(host, node) else {
        return "Indicator".to_owned();
    };
    let settings = Settings::decode(&description.settings).unwrap_or_default();
    indicator_name(host, &description.kind, &settings)
}

/// The description of `node`, built or kept for a restore.
fn described(host: &Host, node: NodeId) -> Option<&NodeDescription> {
    host.graph().description(node).or_else(|| {
        let mut unbuilt = host.unbuilt_nodes().iter();
        Some(
            &unbuilt
                .find(|entry| entry.node.id == node)?
                .node
                .description,
        )
    })
}
