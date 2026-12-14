//! What each chart plots, and opening an entry of a source's catalog on a chart (engine
//! ADR 0067).
//!
//! A chart plots the closes of the source its chart in the graph owns, or the sample source's if
//! it owns none. Opening an entry gives the chart such a source, or loads the entry in the one
//! it has.
//!
//! Until the engine opens windows through the graph's chart edits (engine #357), a window's
//! layout numbers its charts apart from the graph. The app pairs them: window `key` is the
//! graph's window of the same id, and the layout's charts, in order of id, are the graph's charts
//! in that window, in order of id. The app adds the graph's window and charts the first time an
//! entry opens in them, and removes the window when the user closes it.

use achart_chart::{ChartView, Plot};
use achart_core::Settings;
use achart_core::{ChartId, ChartState, Graph, NodeId, Owner, WindowId};
use achart_desktop::{
    EntryError, Host, OpenEntry, Preferences, SavedWindow, WindowKey, Windows, YourDefaults,
};
use achart_draw::theme::{ColorToken, LengthToken};
use achart_draw::{Dash, Length, Paint, Stroke};
use achart_host::catalog::Entry;
use achart_view::ChartLayout;

use crate::report;

/// The graph's window for the app's window `key`.
pub(crate) fn graph_window(key: WindowKey) -> WindowId {
    WindowId(key.0)
}

/// The graph's chart that the chart `chart` of window `key`, laid out by `layout`, pairs with,
/// if the graph has it.
pub(crate) fn graph_chart(
    graph: &Graph,
    key: WindowKey,
    layout: &ChartLayout,
    chart: ChartId,
) -> Option<ChartId> {
    let position = layout_order(layout).iter().position(|&id| id == chart)?;
    graph_charts_in(graph, key).get(position).copied()
}

/// The chart ids of `layout`, in order.
fn layout_order(layout: &ChartLayout) -> Vec<ChartId> {
    let mut ids: Vec<ChartId> = layout.charts().into_iter().map(|(id, _)| id).collect();
    ids.sort_unstable();
    ids
}

/// The graph's charts in the graph's window for `key`, in order of id.
fn graph_charts_in(graph: &Graph, key: WindowKey) -> Vec<ChartId> {
    let window = graph_window(key);
    let mut ids: Vec<ChartId> = graph
        .charts()
        .filter(|(_, state)| state.window == window)
        .map(|(id, _)| id)
        .collect();
    ids.sort_unstable();
    ids
}

/// The source the graph's chart `chart` owns: its first node with no inputs.
pub(crate) fn source_of(graph: &Graph, chart: ChartId) -> Option<NodeId> {
    graph
        .owned_by(Owner::Chart(chart))
        .into_iter()
        .find(|&node| graph.inputs(node).is_some_and(<[_]>::is_empty))
}

/// Every source of the graph: each node with no inputs, in order of id.
pub(crate) fn sources(graph: &Graph) -> Vec<NodeId> {
    graph
        .descriptions()
        .map(|(node, _)| node)
        .filter(|&node| graph.inputs(node).is_some_and(<[_]>::is_empty))
        .collect()
}

/// The line of `source`'s closes, in the theme's line colour and width.
pub(crate) fn close_of(source: NodeId) -> Plot {
    Plot {
        port: source.output(0),
        column: "close".into(),
        stroke: Stroke {
            color: Paint::Token(ColorToken::Line),
            width: Length::Token(LengthToken::LineWidth),
            dash: Dash::SOLID,
        },
    }
}

/// The source the chart `chart` of window `key` shows, of the windows `saved`: the one its
/// graph chart owns, if it has one.
pub(crate) fn shown_source(
    graph: &Graph,
    saved: &[SavedWindow],
    key: WindowKey,
    chart: ChartId,
) -> Option<NodeId> {
    let layout = saved
        .iter()
        .find(|window| window.key == key.0)?
        .layout
        .as_ref()?;
    source_of(graph, graph_chart(graph, key, layout, chart)?)
}

/// What the chart `chart` of window `key`, of the windows `saved`, plots: the closes of the
/// source it shows ([`shown_source`]), or `sample`'s.
pub(crate) fn view_in(
    graph: &Graph,
    saved: &[SavedWindow],
    key: WindowKey,
    chart: ChartId,
    sample: NodeId,
) -> ChartView {
    let source = shown_source(graph, saved, key, chart).unwrap_or(sample);
    ChartView::new(vec![close_of(source)])
}

/// Makes every chart follow the graph, after an edit or an undo changed it: a chart with a graph
/// chart takes that chart's symbol, which goes out on `symbol.1` to the charts linked to it if it
/// changed, and plots the source it owns. Each window keeps its layout, theme layers and key, and
/// the window that had the keyboard keeps it.
pub(crate) fn refresh_views(graph: &Graph, windows: &mut Windows, sample: NodeId) {
    for window in windows.saved() {
        let key = WindowKey(window.key);
        let Some(layout) = &window.layout else {
            continue;
        };
        for (chart, state) in layout.charts() {
            let Some(graph_chart) = graph_chart(graph, key, layout, chart) else {
                continue;
            };
            let Some(symbol) = graph
                .chart(graph_chart)
                .map(|chart| chart.symbol.as_str())
                .filter(|symbol| !symbol.is_empty())
            else {
                continue;
            };
            if state.symbol.as_deref() != Some(symbol) {
                // The window and its chart are there, as `saved` gave them.
                let _changed = windows.set_symbol(key, chart, symbol);
            }
        }
    }
    let saved = windows.saved();
    let focused = windows.focused();
    // `Windows` has no call to give one chart a new view, so every window is built again
    // (TJKDev1/achartengine#443).
    let restored = windows.restore(&saved, |key, chart, _| {
        view_in(graph, &saved, key, chart, sample)
    });
    // The windows are the ones `saved` gave, which pass the checks `restore` makes.
    if let Err(error) = restored {
        report(&format!("couldn't show the charts' new sources: {error}"));
    }
    if let Some(key) = focused {
        windows.set_focused(key, true);
    }
}

/// An entry the user picked in a source's catalog, to open on a chart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picked {
    /// The plugin whose catalog listed it.
    pub(crate) plugin: String,
    pub(crate) entry: Entry,
    /// The timeframe the user chose, by its index in the entry's.
    pub(crate) timeframe: Option<usize>,
    /// The window and the chart of its layout to open it on.
    pub(crate) window: WindowKey,
    pub(crate) chart: ChartId,
}

/// Why an entry didn't open. The graph is as it was.
#[derive(Debug)]
pub(crate) enum NotOpened {
    /// The window or its chart closed while the picker was open.
    NoChart,
    /// The graph refused to add the chart's window or chart.
    Graph(String),
    /// The host refused the entry.
    Entry(EntryError),
}

impl NotOpened {
    /// A few words for the picker to show.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::NoChart => "Chart closed",
            Self::Graph(_) => "Couldn't open",
            Self::Entry(error) => match error {
                EntryError::Invalid(_) => "Invalid entry",
                EntryError::NoSuchTimeframe(_) => "No such timeframe",
                EntryError::NotStarted(_) => "Source didn't start",
                EntryError::NoCatalog(_) => "Source not loaded",
                EntryError::NotASource(_) | EntryError::NotOnChart { .. } => "Can't replace source",
                EntryError::NotTakenBack { .. } | EntryError::Stack(_) => "Couldn't open",
            },
        }
    }
}

impl std::fmt::Display for NotOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoChart => f.write_str("the chart closed"),
            Self::Graph(error) => f.write_str(error),
            Self::Entry(error) => write!(f, "{error}"),
        }
    }
}

/// The values a new node of `plugin` starts with, as your defaults for a catalog or an entry
/// of it: the plugin's section of `preferences`, for its settings schema's version.
pub(crate) fn your_defaults(
    host: &Host,
    preferences: &Preferences,
    plugin: &str,
) -> (u32, Settings) {
    host.settings_schemas()
        .find(|&(id, _)| id == plugin)
        .map_or_else(
            || (1, Settings::new()),
            |(_, schema)| (schema.version, preferences.plugin(plugin, schema)),
        )
}

/// Opens `picked` on its chart as one undo step: the graph's window and chart if the chart has
/// none yet, and the edits of [`Host::open_entry`], which loads the entry in the chart's source
/// or adds one. Then every chart follows the graph ([`refresh_views`]): a symbol entry's symbol
/// becomes the chart's in its window too, which publishes it on `symbol.1` for the charts linked
/// to it.
///
/// The charts linked to it take the symbol only in their layouts. Loading it in their own
/// sources, which the graph's charts and the undo step would hold, is achart-app #27.
///
/// # Errors
///
/// Why it didn't open. The graph is then as it was.
pub(crate) fn open(
    host: &mut Host,
    windows: &mut Windows,
    preferences: &Preferences,
    picked: &Picked,
    sample: NodeId,
) -> Result<(), NotOpened> {
    let layout = windows
        .window(picked.window)
        .and_then(|window| window.layout())
        .filter(|layout| layout.chart(picked.chart).is_some())
        .cloned()
        .ok_or(NotOpened::NoChart)?;
    let (version, values) = your_defaults(host, preferences, &picked.plugin);
    host.graph_mut().begin_group();
    let opened = (|| {
        let chart = add_graph_chart(host.graph_mut(), picked.window, &layout, picked.chart)?;
        let source = source_of(host.graph(), chart);
        host.open_entry(&OpenEntry {
            plugin: &picked.plugin,
            entry: &picked.entry,
            timeframe: picked.timeframe,
            chart,
            source,
            linked: &[],
            your_defaults: YourDefaults {
                version,
                values: &values,
                variants: &[],
            },
            pane: None,
        })
        .map_err(NotOpened::Entry)
    })();
    if let Err(error) = opened {
        // Takes back the graph's window and chart, if the group added them.
        if let Err(undo) = host.with_factory(|graph, factory| graph.abandon_group(factory)) {
            return Err(NotOpened::Graph(format!(
                "{error}, and the chart it added stays: {undo}"
            )));
        }
        return Err(error);
    }
    host.graph_mut().end_group();
    refresh_views(host.graph(), windows, sample);
    Ok(())
}

/// The graph's chart for the chart `chart` of window `key`, laid out by `layout`, adding the
/// graph's window and as many charts as the pairing needs.
fn add_graph_chart(
    graph: &mut Graph,
    key: WindowKey,
    layout: &ChartLayout,
    chart: ChartId,
) -> Result<ChartId, NotOpened> {
    let window = graph_window(key);
    if !graph.has_window(window) && !graph.add_window(window) {
        return Err(NotOpened::Graph(format!("couldn't add {window}")));
    }
    let order = layout_order(layout);
    let position = order
        .iter()
        .position(|&id| id == chart)
        .ok_or(NotOpened::NoChart)?;
    for added in graph_charts_in(graph, key).len()..=position {
        let symbol = order
            .get(added)
            .and_then(|&id| layout.chart(id)?.symbol.clone())
            .unwrap_or_default();
        let state = ChartState {
            symbol,
            timeframe: String::new(),
            window,
        };
        graph
            .add_chart(state)
            .map_err(|error| NotOpened::Graph(error.to_string()))?;
    }
    graph_charts_in(graph, key)
        .get(position)
        .copied()
        .ok_or(NotOpened::NoChart)
}

/// Removes the graph's window for `key`, with its charts and the sources they own, after the
/// app closed that window, so its sources stop.
///
/// The removal goes into the undo history, but an undo wouldn't open the app's window again.
/// The app has no undo command yet; closing a window becomes undoable as a whole, or leaves the
/// history, before it gets one (achart-app #40).
pub(crate) fn remove_graph_window(graph: &mut Graph, key: WindowKey) {
    // A window no entry opened in has none.
    let _removed = graph.remove_window(graph_window(key));
}

#[cfg(test)]
mod tests;
