//! The watchlist's symbols and the sources that feed their prices (ADR 0006).
//!
//! The list belongs to the workspace: the graph keeps it as undoable state it doesn't read
//! ([`saved`]), so an edit is a step of the undo history, a save writes it, and it outlasts
//! closing the panel. Each symbol is a [`Listed`]: the catalog entry the user picked, and the
//! node that brings its bars while a panel is open.
//!
//! [`fit`] makes the graph match the list: with a panel open, every listed symbol has a source
//! wired to its row; with none, no source runs. A price is so fetched only for a symbol the user
//! listed, and only while the panel is open.
//!
//! The sources belong to no chart or window, so windows that each show the panel share them.

use std::fmt;

use achart_core::{Connection, Graph, NodeDescription, NodeId, OutputPort, Settings};
use achart_desktop::{Host, WindowKey, Windows};
use achart_host::SettingsCodec as _;
use achart_host::catalog::Entry;

pub(crate) use self::listed::Listed;
use self::listed::feed_of;
use self::saved::{Item, List};
use crate::bundled::{SAMPLE_SYMBOL, WATCHLIST};
use crate::{charts, preferences, report};

mod listed;
mod saved;

/// The most symbols the list holds. Each has a connection of its own while the panel is open, and
/// Kraken takes about 150 new ones from an address in 10 minutes, the charts' included: showing a
/// full list seven times in that time makes 140.
pub(crate) const MAX_SYMBOLS: usize = 20;
/// The label of the step [`settle`] makes. A walk of the history carries on through it, since
/// the graph and the list differ on its other side.
pub(crate) const SETTLED: &str = "Watchlist updated";
/// The panel's setting that holds its rows, one a line: `+` if a port brings the row's bars, or
/// `-`, then the symbol.
const ROWS: &str = "rows";

/// Why a symbol didn't join the list, or the list couldn't be kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotAdded {
    /// The entry is a file or a metric, or its symbol can't be a row.
    NotASymbol,
    /// The symbol is on the list, from this source or another.
    AlreadyListed,
    Full,
    /// A newer app wrote the list, or it is damaged, so this app leaves it as it is.
    Unreadable,
    /// The graph refused the edit.
    Graph(String),
}

/// Puts `entry` of `plugin` at the end of the list, as one undo step.
///
/// # Errors
///
/// Why it didn't join. The list stays as it was.
pub(crate) fn add(
    host: &mut Host,
    windows: &mut Windows,
    plugin: &str,
    entry: &Entry,
) -> Result<(), NotAdded> {
    let new = Listed::new(plugin, entry).ok_or(NotAdded::NotASymbol)?;
    let mut list = saved::read(host.graph())?;
    if list.has(new.symbol()) {
        return Err(NotAdded::AlreadyListed);
    }
    if list.symbols().count() >= MAX_SYMBOLS {
        return Err(NotAdded::Full);
    }
    let label = format!("{} added", new.symbol());
    list.items.push(Item::Listed(new));
    grouped(host, windows, &label, |host, _| {
        saved::write(host.graph_mut(), &list)?;
        fit(host)
    })
}

/// Takes `symbol` off the list and stops its source, as one undo step. Returns whether it was
/// on it.
///
/// # Errors
///
/// If the graph refuses. The list stays as it was.
pub(crate) fn remove(
    host: &mut Host,
    windows: &mut Windows,
    symbol: &str,
) -> Result<bool, NotAdded> {
    let mut list = saved::read(host.graph())?;
    let Some(gone) = list.take(symbol) else {
        return Ok(false);
    };
    grouped(host, windows, &format!("{symbol} removed"), |host, _| {
        if let Some(feed) = gone.feed {
            drop_feed(host, &mut list, feed, &gone.plugin);
        }
        saved::write(host.graph_mut(), &list)?;
        fit(host)
    })?;
    Ok(true)
}

/// Opens the watchlist in `window` and starts its sources, as one undo step. A workspace that
/// never had a list starts one with the sample source's symbol, if a chart shows it.
///
/// # Errors
///
/// If the plugin isn't loaded or the graph refuses. Nothing changes then.
pub(crate) fn show(
    host: &mut Host,
    windows: &mut Windows,
    window: WindowKey,
) -> Result<(), NotAdded> {
    grouped(host, windows, "Watchlist shown", |host, windows| {
        let shows_sample = host
            .graph()
            .charts()
            .any(|(_, chart)| chart.symbol == SAMPLE_SYMBOL);
        if !saved::exists(host.graph()) && shows_sample {
            let list = List {
                items: vec![Item::Listed(Listed::sample())],
                ..List::default()
            };
            saved::write(host.graph_mut(), &list)?;
        }
        windows
            .open_panel(host, window, WATCHLIST, panel_settings("")?)
            .map_err(refused)?;
        fit(host)
    })
}

/// Closes the watchlist in `window`, as one undo step, and stops the sources if it was the last
/// one open. The list stays. Does nothing if the window has none.
///
/// # Errors
///
/// If the graph refuses. The panel stays open then.
pub(crate) fn hide(
    host: &mut Host,
    windows: &mut Windows,
    window: WindowKey,
) -> Result<(), NotAdded> {
    let Some(panel) = panel_in(host, windows, window) else {
        return Ok(());
    };
    grouped(host, windows, "Watchlist hidden", |host, windows| {
        windows.close_panel(host, window, panel).map_err(refused)?;
        fit(host)
    })
}

/// Closes `window` with what it owns, and stops the watchlist's sources if it held the last
/// one, as one undo step.
pub(crate) fn close_window(host: &mut Host, windows: &mut Windows, window: WindowKey) {
    if panel_in(host, windows, window).is_none() {
        windows.close(host, window);
        return;
    }
    let closed = grouped(host, windows, "Window closed", |host, windows| {
        windows.close(host, window);
        fit(host)
    });
    if let Err(error) = closed {
        report(&format!("couldn't stop the watchlist's prices: {error}"));
        windows.close(host, window);
    }
}

/// Fits the graph to the list after an edit from elsewhere, as an undo step a walk of the
/// history carries on through ([`SETTLED`]). It tries each source that doesn't run once more.
pub(crate) fn settle(host: &mut Host, windows: &mut Windows) {
    if let Err(error) = grouped(host, windows, SETTLED, |host, _| fit(host)) {
        report(&format!("couldn't update the watchlist: {error}"));
    }
}

/// The symbols on the list, in order. None if the list doesn't read.
pub(crate) fn symbols(graph: &Graph) -> Vec<Listed> {
    saved::read(graph).map_or_else(
        |_unreadable| Vec::new(),
        |list| list.symbols().cloned().collect(),
    )
}

/// Whether this app can read the list the workspace holds.
pub(crate) fn is_readable(graph: &Graph) -> bool {
    saved::read(graph).is_ok()
}

/// The open watchlist panels, in every window.
pub(crate) fn panels(graph: &Graph) -> Vec<NodeId> {
    graph
        .descriptions()
        .filter(|(_, description)| description.kind == WATCHLIST)
        .map(|(node, _)| node)
        .collect()
}

/// The watchlist open in `window`, if it has one.
pub(crate) fn panel_in(host: &Host, windows: &Windows, window: WindowKey) -> Option<NodeId> {
    let panels = windows.window(window)?.panels();
    panels
        .iter()
        .copied()
        .find(|&node| is_kind(host.graph(), node, WATCHLIST))
}

/// Whether the graph and the list differ in a way [`fit`] mends: a panel lacks its rows or a
/// wire, or a source runs that no row shows. True after the shell opened or closed a panel by
/// itself, and after a plugin went. A source that doesn't run isn't one: it may have failed, and
/// only [`settle`] after its plugin loads tries it again.
pub(crate) fn needs_fit(host: &Host) -> bool {
    let Ok(list) = saved::read(host.graph()) else {
        return false;
    };
    let (rows, ports) = rows_of(host, &list);
    list_fetches_unseen(host.graph(), &list)
        || panels(host.graph())
            .iter()
            .any(|&panel| !is_wired(host.graph(), panel, &rows, &ports))
}

/// Whether a source of the list runs that no row shows.
pub(crate) fn fetches_unseen(host: &Host) -> bool {
    saved::read(host.graph()).is_ok_and(|list| list_fetches_unseen(host.graph(), &list))
}

fn list_fetches_unseen(graph: &Graph, list: &List) -> bool {
    let closed = panels(graph).is_empty();
    list.items.iter().any(|item| match item {
        Item::Listed(one) => closed && one.running(graph).is_some(),
        Item::Unread(fields) => {
            feed_of(fields).is_some_and(|(node, plugin)| is_kind(graph, node, plugin))
        }
    }) || list
        .dropped
        .iter()
        .any(|(&node, plugin)| is_kind(graph, node, plugin))
}

/// Makes the graph match the list: starts each listed symbol's source and wires it to every open
/// watchlist, or stops them all if none is open, and stops every source no row shows. A symbol
/// whose plugin isn't loaded, or whose source doesn't start, keeps its row without a price.
/// Changes nothing where they match, or where the list doesn't read.
///
/// The edits join the undo group the caller has open.
///
/// # Errors
///
/// If the graph refuses an edit. The caller takes back its group.
fn fit(host: &mut Host) -> Result<(), NotAdded> {
    let Ok(before) = saved::read(host.graph()) else {
        return Ok(());
    };
    let mut list = before.clone();
    stop_unseen(host, &mut list);
    if panels(host.graph()).is_empty() {
        for one in list.symbols_mut() {
            // A node that waits for its plugin keeps its place on the list, so it's stopped
            // when the plugin brings it back.
            if let Some(node) = one.running(host.graph()) {
                host.graph_mut().remove(node);
                one.feed = None;
            }
        }
    } else {
        start_missing(host, &mut list);
    }
    if list != before {
        saved::write(host.graph_mut(), &list)?;
    }
    let (rows, ports) = rows_of(host, &list);
    for panel in panels(host.graph()) {
        wire(host, panel, &rows, &ports)?;
    }
    Ok(())
}

/// Stops the sources of removed symbols that came back with their plugin, and those of symbols
/// this app can't read.
fn stop_unseen(host: &mut Host, list: &mut List) {
    for item in &list.items {
        if let Item::Unread(fields) = item
            && let Some((node, plugin)) = feed_of(fields)
            && is_kind(host.graph(), node, plugin)
        {
            host.graph_mut().remove(node);
        }
    }
    list.dropped.retain(|&node, plugin| {
        if is_kind(host.graph(), node, plugin) {
            host.graph_mut().remove(node);
        }
        waits_for_plugin(host, node)
    });
}

/// Starts the source of each listed symbol that has none running. The sample's always runs.
fn start_missing(host: &mut Host, list: &mut List) {
    let mut replaced = Vec::new();
    for one in list.symbols_mut() {
        if one.is_sample() || one.running(host.graph()).is_some() {
            continue;
        }
        match start(host, one) {
            // The row keeps the node it had, which the engine puts back once its plugin loads.
            Err(error) => report(&format!("no prices for {}: {error}", one.symbol())),
            Ok(node) => {
                replaced.extend(one.feed.replace(node).map(|old| (old, one.plugin.clone())));
            }
        }
    }
    for (node, plugin) in replaced {
        drop_feed(host, list, node, &plugin);
    }
}

/// Starts the source of `one` and returns its node.
fn start(host: &mut Host, one: &Listed) -> Result<NodeId, String> {
    let schema = host
        .settings_schemas()
        .find(|&(id, _)| id == one.plugin)
        .map(|(_, schema)| schema.clone())
        .ok_or_else(|| format!("{} isn't loaded", one.plugin))?;
    let values = one
        .entry
        .node_settings(one.timeframe())
        .ok_or("its entry has no such timeframe")?;
    let yours = preferences::of(host).plugin(&one.plugin, &schema);
    let settings = values.iter().fold(yours, |settings, (name, value)| {
        settings.with(name, value.clone())
    });
    let settings = settings.encode().map_err(|error| error.to_string())?;
    let defaults = charts::your_defaults(host, &one.plugin);
    host.add_node(&one.plugin, settings, defaults.as_your_defaults())
        .map_err(|error| error.to_string())
}

/// Removes `node`, a source of `plugin` no row shows any more. If it waits for its plugin, the
/// app can't remove it yet, so `list` keeps it for [`stop_unseen`].
fn drop_feed(host: &mut Host, list: &mut List, node: NodeId, plugin: &str) {
    if is_kind(host.graph(), node, plugin) {
        host.graph_mut().remove(node);
    } else if waits_for_plugin(host, node) {
        list.dropped.insert(node, plugin.to_owned());
    }
}

/// Whether the engine keeps `node` out of the graph until its plugin loads.
fn waits_for_plugin(host: &Host, node: NodeId) -> bool {
    host.unbuilt_nodes()
        .iter()
        .any(|unbuilt| unbuilt.node.id == node)
}

fn is_kind(graph: &Graph, node: NodeId, kind: &str) -> bool {
    graph
        .description(node)
        .is_some_and(|description| description.kind == kind)
}

/// The panel's rows for `list`, and the output each of its ports reads.
fn rows_of(host: &Host, list: &List) -> (String, Vec<OutputPort>) {
    let mut ports = Vec::new();
    let mut lines = Vec::new();
    for one in list.symbols() {
        let bars = one.bars(host);
        let mark = if bars.is_some() { '+' } else { '-' };
        lines.push(format!("{mark}{}", one.symbol()));
        ports.extend(bars);
    }
    (lines.join("\n"), ports)
}

/// The connections into `panel`, in the order of its input ports.
fn wires(graph: &Graph, panel: NodeId) -> Vec<Connection> {
    let mut wires = graph.connections(panel);
    wires.retain(|wire| wire.to.node == panel);
    wires.sort_by_key(|wire| wire.to.port);
    wires
}

fn is_wired(graph: &Graph, panel: NodeId, rows: &str, ports: &[OutputPort]) -> bool {
    let shows = graph
        .description(panel)
        .and_then(|description| Settings::decode(&description.settings).ok())
        .is_some_and(|settings| settings.str(ROWS).is_ok_and(|shown| shown == rows));
    let wires = wires(graph, panel);
    shows
        && wires.len() == ports.len()
        && wires
            .iter()
            .zip(ports)
            .all(|(wire, port)| wire.from == *port)
}

/// Gives `panel` its `rows` and feeds its ports from `ports`, in order.
///
/// The wires are feedback edges. A node waits for the first rows of each source on a plain wire,
/// so one source that never answers would keep every other price from showing.
fn wire(host: &mut Host, panel: NodeId, rows: &str, ports: &[OutputPort]) -> Result<(), NotAdded> {
    if is_wired(host.graph(), panel, rows, ports) {
        return Ok(());
    }
    let settings = panel_settings(rows)?;
    let Some(description) = host.graph().description(panel).cloned() else {
        return Ok(());
    };
    if description.settings != settings {
        host.replace(
            panel,
            NodeDescription {
                settings,
                ..description
            },
        )
        .map_err(refused)?;
    }
    let kept = wires(host.graph(), panel);
    let graph = host.graph_mut();
    for (index, &from) in ports.iter().enumerate() {
        let to = panel.input(index);
        match kept.iter().find(|wire| wire.to == to) {
            Some(wire) if wire.from == from => continue,
            Some(_) => {
                let _old = graph.disconnect(to);
            }
            None => {}
        }
        graph.connect_feedback(from, to).map_err(refused)?;
    }
    Ok(())
}

fn panel_settings(rows: &str) -> Result<Vec<u8>, NotAdded> {
    Settings::new().with(ROWS, rows).encode().map_err(refused)
}

/// Runs `edits` as one undo step named `label`, and takes them all back if they fail.
fn grouped(
    host: &mut Host,
    windows: &mut Windows,
    label: &str,
    edits: impl FnOnce(&mut Host, &mut Windows) -> Result<(), NotAdded>,
) -> Result<(), NotAdded> {
    host.graph_mut().begin_group_with_label(label);
    let made = edits(host, windows);
    if made.is_ok() {
        host.graph_mut().end_group();
    } else {
        charts::abandon(host, windows);
    }
    made
}

fn refused(error: impl fmt::Display) -> NotAdded {
    NotAdded::Graph(error.to_string())
}

impl NotAdded {
    /// A few words for the picker to show.
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::NotASymbol => "Not a symbol",
            Self::AlreadyListed => "Already listed",
            Self::Full => "Watchlist full",
            Self::Unreadable => "Watchlist unreadable",
            Self::Graph(_) => "Couldn't add",
        }
    }
}

impl fmt::Display for NotAdded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotASymbol => "the entry isn't a symbol a row can show",
            Self::AlreadyListed => "the symbol is on the watchlist",
            Self::Full => "the watchlist is full",
            Self::Unreadable => "the watchlist is damaged or from a newer AChart",
            Self::Graph(error) => error,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
