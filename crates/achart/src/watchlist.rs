//! The watchlist's symbols and the sources that feed their prices (ADR 0006).
//!
//! The list belongs to the workspace. The graph keeps it as a settings layer, which it doesn't
//! read, under a key of the app's own ([`LAYER`]), so an edit is a step of the undo history, a
//! save writes it, and it outlasts closing the panel. Each symbol is a [`Listed`]: the catalog
//! entry the user picked, and the node that brings its bars while a panel is open.
//!
//! [`fit`] makes the graph match the list: with a panel open, every listed symbol has a source
//! wired to its row; with none, no source runs. A price is so fetched only for a symbol the user
//! listed, and only while the panel is open.
//!
//! The sources belong to no chart or window, so windows that each show the panel share them.

use achart_chart::ChartView;
use achart_core::{
    ChartId, ColumnType, Connection, Graph, LayerScope, NodeDescription, NodeId, OutputPort,
    Setting, Settings, SettingsLayer, Walked,
};
use achart_desktop::{Host, WindowKey, Windows};
use achart_host::catalog::{CatalogAnswer, Entry, EntryKind, Page, TimeUnit};
use achart_host::{MAX_LAYER_BYTES, SettingsCodec as _};

use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL, WATCHLIST};
use crate::{charts, preferences, report, workspace};

/// The key of the settings layer that holds the list.
const LAYER: &[u8] = b"achart.watchlist";
/// The version of the list's layout in its layer.
const VERSION: u32 = 1;
/// The most symbols the list holds. Each one has a connection of its own while the panel is
/// open, and Kraken takes about 150 new ones from an address in 10 minutes.
pub(crate) const MAX_SYMBOLS: usize = 50;
/// The panel's setting that holds its rows, one a line: `+` if a port brings the row's bars, or
/// `-`, then the symbol.
const ROWS: &str = "rows";
/// Stands for no node in a symbol's text.
const NO_FEED: &str = "-";

/// A symbol on the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    /// The source plugin that brings its prices.
    pub(crate) plugin: String,
    /// The entry of the plugin's catalog, which opens the symbol on a chart too.
    pub(crate) entry: Entry,
    /// The node that brings its bars, which the graph has only while a panel is open and the
    /// plugin is loaded. The sample source's is the workspace's own, and isn't kept here.
    feed: Option<NodeId>,
}

/// Why a symbol didn't join the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotAdded {
    /// The entry is a file or a metric, or its symbol can't be a row.
    NotASymbol,
    /// The symbol is on the list, from this source or another.
    Listed,
    Full,
    /// The graph refused the edit.
    Graph(String),
}

impl NotAdded {
    /// A few words for the picker to show.
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::NotASymbol => "Not a symbol",
            Self::Listed => "Already listed",
            Self::Full => "Watchlist full",
            Self::Graph(_) => "Couldn't add",
        }
    }
}

impl Listed {
    /// The entry `entry` of `plugin`, if it's a symbol a row can show.
    fn new(plugin: &str, entry: &Entry) -> Option<Self> {
        let listed = Self {
            plugin: plugin.to_owned(),
            entry: entry.clone(),
            feed: None,
        };
        // A row is a line of the panel's setting.
        let shows = !listed.symbol().is_empty() && !listed.symbol().chars().any(char::is_control);
        shows.then_some(listed)
    }

    /// The bundled sample source, which has no catalog.
    fn sample() -> Self {
        Self {
            plugin: SAMPLE_SOURCE.into(),
            entry: Entry {
                id: SAMPLE_SYMBOL.into(),
                title: SAMPLE_SYMBOL.into(),
                detail: String::new(),
                kind: EntryKind::Symbol(SAMPLE_SYMBOL.into()),
                settings: Settings::new(),
                timeframes: Vec::new(),
            },
            feed: None,
        }
    }

    pub(crate) fn is_sample(&self) -> bool {
        self.plugin == SAMPLE_SOURCE
    }

    /// The symbol, or an empty text for an entry that isn't one, which the list never holds.
    pub(crate) fn symbol(&self) -> &str {
        match &self.entry.kind {
            EntryKind::Symbol(symbol) => symbol,
            EntryKind::File | EntryKind::Metric => "",
        }
    }

    /// The timeframe the prices come in, by its index: hours, so the change over a day is close
    /// to 24 hours old, or else days, or else the entry's first.
    fn timeframe(&self) -> Option<usize> {
        let at = |unit| {
            self.entry
                .timeframes
                .iter()
                .position(|frame| frame.count == 1 && frame.unit == unit)
        };
        at(TimeUnit::Hours).or_else(|| at(TimeUnit::Days))
    }

    /// Its text in the layer: the node, the plugin and the entry in hex, between tabs.
    fn encode(&self) -> Result<String, String> {
        let page = Page {
            entries: vec![self.entry.clone()],
            next: None,
        };
        let bytes = CatalogAnswer::Page(page)
            .encode()
            .map_err(|error| error.to_string())?;
        let feed = self
            .feed
            .map_or_else(|| NO_FEED.to_owned(), |node| node.index().to_string());
        Ok(format!("{feed}\t{}\t{}", self.plugin, to_hex(&bytes)))
    }

    /// Reads what [`encode`](Self::encode) wrote, or `None` for anything else.
    fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split('\t');
        let (feed, plugin, entry) = (parts.next()?, parts.next()?, parts.next()?);
        let CatalogAnswer::Page(page) = CatalogAnswer::decode(&from_hex(entry)?).ok()? else {
            return None;
        };
        Some(Self {
            feed: feed.parse().ok().map(NodeId::from_index),
            ..Self::new(plugin, page.entries.first()?)?
        })
    }

    /// The output that brings its bars, if its source runs.
    fn bars(&self, host: &Host) -> Option<OutputPort> {
        let graph = host.graph();
        let node = if self.is_sample() {
            workspace::sample_node(host)?
        } else {
            self.feed
                .filter(|&node| is_kind(graph, node, &self.plugin))?
        };
        let port = charts::bars_port(graph, node);
        let schema = graph.output_schema(port)?;
        let has_close = schema
            .columns
            .iter()
            .any(|column| column.name == "close" && column.column_type == ColumnType::F64);
        (has_close && schema.key == Some(ColumnType::Timestamp)).then_some(port)
    }
}

fn is_kind(graph: &Graph, node: NodeId, kind: &str) -> bool {
    graph
        .description(node)
        .is_some_and(|description| description.kind == kind)
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a String can't fail.
        let _written = write!(text, "{byte:02x}");
        text
    })
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// The list the graph holds. A symbol that doesn't read, or repeats one, is left out.
pub(crate) fn listed(graph: &Graph) -> Vec<Listed> {
    let Some(values) = graph
        .layer(LAYER)
        .and_then(|layer| Settings::decode(&layer.values).ok())
    else {
        return Vec::new();
    };
    let mut list: Vec<Listed> = Vec::new();
    for (_, value) in values.iter() {
        if let Setting::Str(text) = value
            && let Some(read) = Listed::decode(text)
            && !list.iter().any(|known| known.symbol() == read.symbol())
        {
            list.push(read);
        }
    }
    list
}

/// Keeps `list` in the graph's layer.
fn store(host: &mut Host, list: &[Listed]) -> Result<(), NotAdded> {
    let mut values = Settings::new();
    for (index, one) in list.iter().enumerate() {
        // Settings are in the order of their names, so the names keep the list's.
        values = values.with(
            format!("{index:03}"),
            one.encode().map_err(NotAdded::Graph)?,
        );
    }
    let values = values
        .encode()
        .map_err(|error| NotAdded::Graph(error.to_string()))?;
    if !fits_a_layer(values.len()) {
        return Err(NotAdded::Full);
    }
    let layer = SettingsLayer {
        scope: LayerScope::Workspace,
        version: VERSION,
        values,
    };
    host.graph_mut()
        .set_layer(LAYER.to_vec(), layer)
        .map_err(|error| NotAdded::Graph(error.to_string()))
}

/// Whether the engine reads a layer of `bytes` bytes.
const fn fits_a_layer(bytes: usize) -> bool {
    bytes <= MAX_LAYER_BYTES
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

/// Whether the graph needs [`fit`]: a panel lacks its rows or a wire, or sources run with no
/// panel open. True after the shell or the engine opened or closed a panel by itself.
pub(crate) fn is_loose(host: &Host) -> bool {
    let list = listed(host.graph());
    let panels = panels(host.graph());
    if panels.is_empty() {
        return list.iter().any(|one| {
            one.feed
                .is_some_and(|node| is_kind(host.graph(), node, &one.plugin))
        });
    }
    let (rows, ports) = rows_of(host, &list);
    panels
        .iter()
        .any(|&panel| !is_wired(host.graph(), panel, &rows, &ports))
}

/// The panel's rows for `list`, and the output each of its ports reads.
fn rows_of(host: &Host, list: &[Listed]) -> (String, Vec<OutputPort>) {
    let mut ports = Vec::new();
    let mut lines = Vec::new();
    for one in list {
        let bars = one.bars(host);
        let mark = if bars.is_some() { '+' } else { '-' };
        lines.push(format!("{mark}{}", one.symbol()));
        ports.extend(bars);
    }
    (lines.join("\n"), ports)
}

/// The output that feeds each input port of `panel` over a feedback edge, by port.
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

/// Makes the graph match the list: starts each listed symbol's source and wires it to every open
/// watchlist, or stops them all if none is open. A symbol whose plugin isn't loaded, or whose
/// source doesn't start, keeps its row without a price. Changes nothing where they match.
///
/// The edits join the undo group the caller has open.
///
/// # Errors
///
/// If the graph refuses an edit. The caller takes back its group.
pub(crate) fn fit(host: &mut Host) -> Result<(), String> {
    let mut list = listed(host.graph());
    let panels = panels(host.graph());
    let open = !panels.is_empty();
    for one in &mut list {
        let runs = one
            .feed
            .is_some_and(|node| is_kind(host.graph(), node, &one.plugin));
        if one.is_sample() || runs == open {
            continue;
        }
        if open {
            match start(host, one) {
                // Without its plugin the row keeps the node it had: the engine puts that node
                // back once the plugin loads again.
                Err(error) => report(&format!("no prices for {}: {error}", one.symbol())),
                Ok(node) => one.feed = Some(node),
            }
        } else {
            stop(host, one);
        }
    }
    // An empty list the graph never held stays out of it.
    if !list.is_empty() {
        store(host, &list).map_err(|error| format!("couldn't keep the watchlist: {error:?}"))?;
    }
    let (rows, ports) = rows_of(host, &list);
    for panel in panels {
        wire(host, panel, &rows, &ports)?;
    }
    Ok(())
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

/// Stops the source of `one`, if it runs.
fn stop(host: &mut Host, one: &mut Listed) {
    if let Some(node) = one.feed.take()
        && is_kind(host.graph(), node, &one.plugin)
    {
        host.graph_mut().remove(node);
    }
}

/// Gives `panel` its `rows` and feeds its ports from `ports`, in order.
///
/// The wires are feedback edges. A node waits for the first rows of each source on a plain wire,
/// so one source that never answers would keep every other price from showing.
fn wire(host: &mut Host, panel: NodeId, rows: &str, ports: &[OutputPort]) -> Result<(), String> {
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
        .map_err(|error| error.to_string())?;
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
        graph
            .connect_feedback(from, to)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn panel_settings(rows: &str) -> Result<Vec<u8>, String> {
    Settings::new()
        .with(ROWS, rows)
        .encode()
        .map_err(|error| error.to_string())
}

/// Runs `edits` as one undo step named `label`, and takes them all back if they fail.
fn grouped<E: From<String>>(
    host: &mut Host,
    windows: &mut Windows,
    label: &str,
    edits: impl FnOnce(&mut Host, &mut Windows) -> Result<(), E>,
) -> Result<(), E> {
    host.graph_mut().begin_group_with_label(label);
    let made = edits(host, windows);
    if made.is_ok() {
        host.graph_mut().end_group();
        return made;
    }
    match host.with_factory(|graph, factory| graph.abandon_group(factory)) {
        Ok(Walked::Step { app_edits, .. }) => {
            let _others = windows.walked(host.graph(), &app_edits, |_, _, _| ChartView::new());
        }
        Ok(_) => {}
        Err(error) => report(&format!("couldn't take back a part-made edit: {error}")),
    }
    made
}

impl From<String> for NotAdded {
    fn from(error: String) -> Self {
        Self::Graph(error)
    }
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
    let mut list = listed(host.graph());
    if list.iter().any(|one| one.symbol() == new.symbol()) {
        return Err(NotAdded::Listed);
    }
    if list.len() >= MAX_SYMBOLS {
        return Err(NotAdded::Full);
    }
    let label = format!("{} added", new.symbol());
    list.push(new);
    grouped(host, windows, &label, |host, _| {
        store(host, &list)?;
        fit(host).map_err(NotAdded::Graph)
    })
}

/// Takes `symbol` off the list and stops its source, as one undo step. Returns whether it was
/// on it.
///
/// # Errors
///
/// If the graph refuses. The list stays as it was.
pub(crate) fn remove(host: &mut Host, windows: &mut Windows, symbol: &str) -> Result<bool, String> {
    let mut list = listed(host.graph());
    let Some(at) = list.iter().position(|one| one.symbol() == symbol) else {
        return Ok(false);
    };
    let mut gone = list.remove(at);
    grouped(host, windows, &format!("{symbol} removed"), |host, _| {
        stop(host, &mut gone);
        store(host, &list).map_err(|error| format!("{error:?}"))?;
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
) -> Result<(), String> {
    grouped(host, windows, "Watchlist shown", |host, windows| {
        let is_new = host.graph().layer(LAYER).is_none();
        let shows_sample = host
            .graph()
            .charts()
            .any(|(_, chart)| chart.symbol == SAMPLE_SYMBOL);
        if is_new && shows_sample {
            store(host, &[Listed::sample()]).map_err(|error| format!("{error:?}"))?;
        }
        windows
            .open_panel(host, window, WATCHLIST, panel_settings("")?)
            .map_err(|error| error.to_string())?;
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
) -> Result<(), String> {
    let Some(panel) = panel_in(host, windows, window) else {
        return Ok(());
    };
    grouped(host, windows, "Watchlist hidden", |host, windows| {
        windows
            .close_panel(host, window, panel)
            .map_err(|error| error.to_string())?;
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

/// Fits the graph to the list again as one undo step, after an edit from elsewhere.
pub(crate) fn settle(host: &mut Host, windows: &mut Windows) {
    if let Err(error) = grouped(host, windows, "Watchlist updated", |host, _| fit(host)) {
        report(&format!("couldn't update the watchlist: {error}"));
    }
}

/// Points `charts` at the workspace's sample source, as one undo step: clicking the sample's
/// row opens no catalog entry, since the source has no catalog.
///
/// # Errors
///
/// If the graph refuses. The charts stay as they were.
pub(crate) fn open_sample(
    host: &mut Host,
    windows: &mut Windows,
    bars: &charts::Bars,
    (window, chart): (WindowKey, ChartId),
) -> Result<(), String> {
    let sample = workspace::sample_node(host).ok_or("the workspace has no sample source")?;
    grouped(host, windows, "Symbol changed", |host, windows| {
        for (key, chart) in with_linked(windows, window, chart) {
            let layout = windows
                .window(key)
                .and_then(|window| window.layout()?.chart(chart).cloned())
                .ok_or("the chart closed")?;
            let owned = charts::source_of(host.graph(), chart);
            charts::show_bars(host.graph_mut(), bars, chart, &layout, sample)?;
            if let Some(owned) = owned {
                host.graph_mut().remove(owned);
            }
            host.set_chart_timeframe(chart, String::new())
                .map_err(|error| error.to_string())?;
        }
        windows
            .set_symbol(host, window, chart, SAMPLE_SYMBOL)
            .map(drop)
            .map_err(|error| error.to_string())
    })
}

/// `chart` of `window` and the charts linked to it in every window, each once.
fn with_linked(windows: &Windows, window: WindowKey, chart: ChartId) -> Vec<(WindowKey, ChartId)> {
    let layout = |key| {
        windows
            .window(key)
            .and_then(achart_desktop::ChartWindow::layout)
    };
    let link = layout(window)
        .and_then(|layout| layout.chart(chart))
        .and_then(|chart| chart.link);
    let Some(group) = link else {
        return vec![(window, chart)];
    };
    windows
        .keys()
        .into_iter()
        .filter_map(|key| Some((key, layout(key)?)))
        .flat_map(|(key, layout)| {
            let charts = layout.charts_in(group);
            charts.into_iter().map(move |chart| (key, chart))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
