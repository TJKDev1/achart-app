//! The sources a restored plugin brings back that no chart wants any more. A live source keeps
//! its feed, so one the user can't see or remove mustn't come back (#74).

use std::collections::BTreeSet;

use achart_core::{ChartId, Graph, NodeId, Owner};
use achart_desktop::Host;

use crate::charts::{bars_of, feed_readers};
use crate::picker;

/// Whether `graph` still has the chart or window `owner`.
fn exists(graph: &Graph, owner: Owner) -> bool {
    match owner {
        Owner::Chart(chart) => graph.chart(chart).is_some(),
        Owner::Window(window) => graph.windows().any(|other| other == window),
    }
}

/// The nodes `host` keeps of the plugin `id` whose chart or window closed while the plugin was
/// removed. Building them again would leave them with no owner, as the shared sample never had
/// one, so this has to be asked before the plugin loads.
pub(crate) fn orphans(host: &Host, id: &str) -> Vec<NodeId> {
    host.unbuilt_nodes()
        .iter()
        .filter(|entry| entry.node.description.kind == id)
        .filter(|entry| {
            entry
                .owner
                .is_some_and(|owner| !exists(host.graph(), owner))
        })
        .map(|entry| entry.node.id)
        .collect()
}

/// Settles `orphans` once their plugin is loaded: one that a chart still draws, such as a split of
/// the closed chart, becomes that chart's, and the rest go, in one undo step.
pub(crate) fn settle_orphans(host: &mut Host, orphans: &[NodeId]) {
    if orphans.is_empty() {
        return;
    }
    let graph = host.graph_mut();
    graph.begin_group_with_label("Closed chart's source removed");
    for &node in orphans {
        // The host may have failed to build it.
        if graph.description(node).is_none() {
            continue;
        }
        let taken = drawn_on(graph, node)
            .is_some_and(|chart| graph.set_owner(node, Some(Owner::Chart(chart))).is_ok());
        if !taken {
            let _removed = graph.remove(node);
        }
    }
    graph.end_group();
}

/// A chart that shows a series that reads `node`.
fn drawn_on(graph: &Graph, node: NodeId) -> Option<ChartId> {
    graph
        .series_in_order()
        .filter(|(_, series)| series.inputs.iter().any(|port| port.node == node))
        .find_map(|(_, series)| series.placements.first())
        .map(|placement| placement.chart)
}

/// Whether a series or another node reads `node`, counting the wires `host` keeps for nodes
/// whose plugin is missing. A kept wire to an input that something else feeds by now is stale.
fn is_read(host: &Host, node: NodeId) -> bool {
    let graph = host.graph();
    let drawn = graph
        .series_in_order()
        .any(|(_, series)| series.inputs.iter().any(|port| port.node == node));
    drawn
        || !graph.connections(node).is_empty()
        || host
            .unconnected()
            .iter()
            .map(|wire| wire.connection)
            .filter(|wire| wire.from.node == node)
            .any(|wire| {
                let feeds = graph.connections(wire.to.node);
                !feeds.iter().any(|other| other.to == wire.to)
            })
}

/// Removes each source of the plugin `id` that its chart replaced while the plugin was removed, in
/// one undo step, and returns how many: nothing reads it, and the chart owns another source that
/// something does read. Opening an entry replaces a chart's source at once while it's live.
pub(crate) fn drop_replaced(host: &mut Host, id: &str) -> usize {
    let graph = host.graph();
    let is_source = |node: NodeId| graph.inputs(node).is_some_and(<[_]>::is_empty);
    let replaced: Vec<NodeId> = graph
        .descriptions()
        .filter(|(node, description)| description.kind == id && is_source(*node))
        .map(|(node, _)| node)
        .filter(|&node| {
            let Some(owner @ Owner::Chart(_)) = graph.owner(node) else {
                return false;
            };
            !is_read(host, node)
                && graph
                    .owned_by(owner)
                    .into_iter()
                    .any(|other| is_source(other) && is_read(host, other))
        })
        .collect();
    if !replaced.is_empty() {
        let graph = host.graph_mut();
        graph.begin_group_with_label("Replaced source removed");
        for &node in &replaced {
            let _removed = graph.remove(node);
        }
        graph.end_group();
    }
    replaced.len()
}

/// [`drop_replaced`] for every plugin with a catalog, after a restore and when a workspace opens:
/// a plugin may have been restored while another workspace was open. Returns how many sources
/// went.
pub(crate) fn drop_all_replaced(host: &mut Host) -> usize {
    picker::sources(host)
        .iter()
        .map(|id| drop_replaced(host, id))
        .sum()
}

/// Points the nodes of each chart, such as its moving averages, at the bars the chart draws, if they
/// lack an input or read a source the chart has moved on from, in one undo step. Returns on how
/// many charts it did.
///
/// A chart feeds its nodes when it changes source ([`feed_readers`]), but not those whose plugin
/// is removed then: a restore wires them to the source they read before, whose values belong to
/// another symbol. A source another chart owns was picked on purpose, so a node that reads one
/// keeps it.
pub(crate) fn feed_all_moved(host: &mut Host) -> usize {
    let graph = host.graph();
    let is_source = |node: NodeId| graph.inputs(node).is_some_and(<[_]>::is_empty);
    let mut moved = Vec::new();
    for (chart, _) in graph.charts() {
        let Some(bars) = bars_of(graph, chart).filter(|bars| is_source(bars.node)) else {
            continue;
        };
        let owner = Owner::Chart(chart);
        let (mut unfed, mut before) = (false, BTreeSet::new());
        for node in graph.owned_by(owner).into_iter().filter(|&n| !is_source(n)) {
            let wires: Vec<_> = graph
                .connections(node)
                .into_iter()
                .filter(|wire| wire.to.node == node)
                .collect();
            let could_read = graph
                .inputs(node)
                .and_then(<[_]>::first)
                .zip(graph.output_schema(bars));
            unfed |= !wires.iter().any(|wire| wire.to == node.input(0))
                && could_read.is_some_and(|(wants, has)| has.satisfies(wants).is_ok());
            before.extend(wires.iter().map(|wire| wire.from).filter(|from| {
                from.node != bars.node
                    && is_source(from.node)
                    && graph.owner(from.node).is_none_or(|of| of == owner)
            }));
        }
        if unfed || !before.is_empty() {
            moved.push((chart, before));
        }
    }
    host.graph_mut()
        .begin_group_with_label("Indicators reconnected");
    for (chart, before) in &moved {
        feed_readers(host, *chart, None);
        for &from in before {
            feed_readers(host, *chart, Some(from));
        }
    }
    host.graph_mut().end_group();
    moved.len()
}

#[cfg(test)]
mod tests;
