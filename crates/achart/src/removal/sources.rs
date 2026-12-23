//! The sources a restored plugin brings back that no chart wants any more. A live source keeps
//! its feed, so one the user can't see or remove mustn't come back (#74).

use std::collections::BTreeSet;

use achart_core::{ChartId, Graph, NodeId, Owner};
use achart_desktop::Host;

use crate::charts::{bars_of, feed_readers, waits};
use crate::picker;
use crate::removal::removed;

/// Whether `graph` still has the chart or window `owner`.
fn exists(graph: &Graph, owner: Owner) -> bool {
    match owner {
        Owner::Chart(chart) => graph.chart(chart).is_some(),
        Owner::Window(window) => graph.windows().any(|other| other == window),
    }
}

/// The label of the undo step the app tidies up in ([`tidy`], [`settle`]). The user made no such
/// step, so undo and redo walk it with the one before it.
pub(crate) const TIDY: &str = "Restore tidied up";

/// The nodes `host` keeps of the plugin `id` whose chart or window closed while the plugin was
/// removed. Building them again leaves them with no owner, so this has to be asked before the
/// plugin loads.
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

/// The removed plugins with a node, kept by `host`, that one of `charts` owns, or that feeds a
/// node one of them owns: those an edit of the charts can change.
pub(crate) fn kept_for(host: &Host, charts: &[ChartId]) -> BTreeSet<String> {
    let graph = host.graph();
    let unbuilt = host.unbuilt_nodes();
    let owner = |node: NodeId| {
        let kept = || unbuilt.iter().find(|entry| entry.node.id == node)?.owner;
        graph.owner(node).or_else(kept)
    };
    let is_theirs =
        |node: NodeId| matches!(owner(node), Some(Owner::Chart(chart)) if charts.contains(&chart));
    let feeds = |node: NodeId| {
        let mut wires = host.unconnected().iter().map(|wire| wire.connection);
        wires.any(|wire| wire.from.node == node && is_theirs(wire.to.node))
    };
    removed(host)
        .filter(|(id, _)| {
            unbuilt
                .iter()
                .filter(|entry| entry.node.description.kind == *id)
                .map(|entry| entry.node.id)
                .any(|node| is_theirs(node) || feeds(node))
        })
        .map(|(id, _)| id.to_owned())
        .collect()
}

/// Whether `host` keeps a node of a removed plugin that one of `charts` owns.
pub(crate) fn owns_kept(host: &Host, charts: &[ChartId]) -> bool {
    let mut owners = host.unbuilt_nodes().iter().map(|entry| entry.owner);
    owners.any(|owner| matches!(owner, Some(Owner::Chart(chart)) if charts.contains(&chart)))
}

/// The sources from a catalog that `host` runs for a chart, or for no owner, although nothing
/// reads them, so no screen shows that their feed is open. A window shows the nodes it owns.
pub(crate) fn unread(host: &Host) -> BTreeSet<NodeId> {
    let catalogs = picker::sources(host);
    let graph = host.graph();
    let is_source = |node: NodeId| graph.inputs(node).is_some_and(<[_]>::is_empty);
    graph
        .descriptions()
        .filter(|(_, description)| catalogs.contains(&description.kind))
        .map(|(node, _)| node)
        .filter(|&node| is_source(node) && !matches!(graph.owner(node), Some(Owner::Window(_))))
        .filter(|&node| !is_read(host, node))
        .collect()
}

/// Puts right what a restore, or a workspace opened after one, brings back as it was before the
/// plugin was removed, in one undo step, and returns whether there was anything:
///
/// - `orphans`, and each source from a catalog that no chart owns, get the chart that draws them
///   as their owner, or go;
/// - the nodes of a chart read what it draws now ([`feed_all_moved`]);
/// - a source its chart replaced goes ([`drop_replaced`]).
///
/// The app's own edits leave nothing of this ([`crate::app::AChart::with_kept`]). It's for a plugin
/// that couldn't load for the edit, and a workspace saved by another version.
pub(crate) fn tidy(host: &mut Host, orphans: &[NodeId]) -> bool {
    host.graph_mut().begin_group_with_label(TIDY);
    let settled = settle(host, orphans);
    // Before the last, which keeps a source that an average still reads.
    let refed = feed_all_moved(host);
    let replaced = drop_all_replaced(host);
    host.graph_mut().end_group();
    settled + refed + replaced > 0
}

/// Gives each of `orphans`, and each unowned source from a catalog, to the chart that reads it, or
/// removes it if nothing does, in one undo step. Returns how many it did. The shared sample has no
/// catalog, so it stays.
pub(crate) fn settle(host: &mut Host, orphans: &[NodeId]) -> usize {
    let catalogs = picker::sources(host);
    let graph = host.graph();
    let lost: Vec<(NodeId, Option<ChartId>)> = graph
        .descriptions()
        .filter(|&(node, _)| graph.owner(node).is_none())
        .filter(|(node, description)| {
            orphans.contains(node) || catalogs.contains(&description.kind)
        })
        .map(|(node, _)| (node, reader_of(graph, node)))
        // One that only a node without a chart reads has no chart to go to.
        .filter(|&(node, reader)| reader.is_some() || !is_read(host, node))
        .collect();
    // The app asks at each of its steps, and there's nearly always nothing.
    if lost.is_empty() {
        return 0;
    }
    let graph = host.graph_mut();
    graph.begin_group_with_label(TIDY);
    for &(node, reader) in &lost {
        if let Some(chart) = reader {
            let _owned = graph.set_owner(node, Some(Owner::Chart(chart)));
        } else {
            let _removed = graph.remove(node);
        }
    }
    graph.end_group();
    lost.len()
}

/// Gives each source of the charts of `closing`, which are about to close, to a chart that stays
/// and draws it, such as a split of its chart. The caller holds the close's undo group open.
pub(crate) fn hand_over(graph: &mut Graph, closing: &[ChartId]) {
    let owned: Vec<NodeId> = closing
        .iter()
        .flat_map(|&chart| graph.owned_by(Owner::Chart(chart)))
        .collect();
    for node in owned {
        let heir = readers_of(graph, node).find(|chart| !closing.contains(chart));
        if let Some(heir) = heir {
            let _owned = graph.set_owner(node, Some(Owner::Chart(heir)));
        }
    }
}

/// The charts that show a series that reads `node`, in the order of the series.
fn readers_of(graph: &Graph, node: NodeId) -> impl Iterator<Item = ChartId> {
    graph
        .series_in_order()
        .filter(move |(_, series)| series.inputs.iter().any(|port| port.node == node))
        .flat_map(|(_, series)| series.placements.iter().map(|placement| placement.chart))
}

/// The chart to own `node`: the first that draws it, or else that owns a node that reads it.
fn reader_of(graph: &Graph, node: NodeId) -> Option<ChartId> {
    readers_of(graph, node).next().or_else(|| {
        graph
            .connections(node)
            .into_iter()
            .filter(|wire| wire.from.node == node)
            .find_map(|wire| match graph.owner(wire.to.node)? {
                Owner::Chart(chart) => Some(chart),
                Owner::Window(_) => None,
            })
    })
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

/// Removes each source of the plugin `id` that its chart replaced while the plugin was removed, and
/// returns how many: nothing reads it, and the chart owns another source that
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
        graph.begin_group();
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
/// lack an input or read a source the chart has moved on from. Returns on how many charts it did.
/// An input that waits for a plugin that isn't loaded isn't lacking ([`waits`]).
///
/// A chart feeds its nodes when it changes source ([`feed_readers`]). No screen wires one to
/// another chart's source on purpose, so a node that reads a source its chart doesn't draw was left
/// behind, whoever owns the source. One that reads another indicator keeps it.
pub(crate) fn feed_all_moved(host: &mut Host) -> usize {
    let graph = host.graph();
    let is_source = |node: NodeId| graph.inputs(node).is_some_and(<[_]>::is_empty);
    let mut moved = Vec::new();
    for (chart, _) in graph.charts() {
        let Some(bars) = bars_of(graph, chart).filter(|bars| is_source(bars.node)) else {
            continue;
        };
        let (mut unfed, mut before) = (false, BTreeSet::new());
        for node in graph
            .owned_by(Owner::Chart(chart))
            .into_iter()
            .filter(|&n| !is_source(n))
        {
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
                && !waits(host, chart, node.input(0))
                && could_read.is_some_and(|(wants, has)| has.satisfies(wants).is_ok());
            let from = wires.iter().map(|wire| wire.from);
            before.extend(from.filter(|from| from.node != bars.node && is_source(from.node)));
        }
        if unfed || !before.is_empty() {
            moved.push((chart, before));
        }
    }
    host.graph_mut().begin_group();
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
