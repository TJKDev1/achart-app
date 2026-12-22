//! What each chart draws, and opening an entry of a source's catalog on a chart (engine
//! ADR 0067).
//!
//! A window's charts are the graph's charts, with the same ids (engine ADR 0066), and a chart
//! draws the series the graph places on it (engine ADR 0065). Every chart gets a series of the
//! bundled `chart.candles` on its main pane, owned by the chart, which draws the bars of the
//! source the chart owns, or the sample source's if it owns none. Opening an entry gives the
//! chart such a source, or loads the entry in the one it has, and points its candles at it.

use std::collections::BTreeMap;

use achart_chart::ChartView;
use achart_core::{
    AxisId, ChartId, ColumnType, Graph, NodeId, OutputPort, Owner, PaneId, Placement, Schema,
    Series, SeriesId, Walked,
};
use achart_desktop::{
    EntryError, Host, NewChart, OpenEntry, Preferences, SavedDefaults, WindowKey, Windows,
};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind};
use achart_host::settings_schema::SettingsSchema;
use achart_view::Chart;

use crate::bundled::{CANDLES, LINE, SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::{preferences, workspace};

/// How every chart draws its source's bars: a series of [`CANDLES`] that starts with these
/// settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bars {
    /// The settings a new series starts with, encoded as the graph keeps them.
    pub(crate) settings: Vec<u8>,
    settings_version: u32,
}

impl Bars {
    /// Candles with the settings in `schema`, the plugin's, as the plugin's section of
    /// `preferences` sets them.
    ///
    /// # Errors
    ///
    /// If the settings don't encode.
    pub(crate) fn new(schema: &SettingsSchema, preferences: &Preferences) -> Result<Self, String> {
        let settings = preferences
            .plugin(CANDLES, schema)
            .encode()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            settings,
            settings_version: schema.version,
        })
    }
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

/// The series that draws the prices of the graph's chart `chart`, which owns it: its candles, or
/// the line it shows in their place once the user picks that chart type. A line that draws an
/// added plugin's column, such as a moving average, isn't one.
pub(crate) fn candles_of(graph: &Graph, chart: ChartId) -> Option<(SeriesId, &Series)> {
    let reads_a_source = |series: &Series| {
        let inputs = series
            .inputs
            .first()
            .map(|output| graph.inputs(output.node));
        inputs.flatten().is_some_and(<[_]>::is_empty)
    };
    graph.series_in_order().find(|(_, series)| {
        series.owner == Some(Owner::Chart(chart))
            && (series.kind == CANDLES || (series.kind == LINE && reads_a_source(series)))
    })
}

/// Gives each of `charts` that has no symbol the symbol of the source its candles draw, so the
/// top bar, the chart's tab and its readout say what it shows, and returns how many it named.
/// The sample source's symbol is [`SAMPLE_SYMBOL`]; another source's is that of a chart of the
/// graph whose candles draw the same source, such as the chart a new one was split from. A
/// chart with no candles, or whose source no named chart draws, stays as it is.
///
/// A chart's symbol picks the settings its nodes and series resolve with (engine ADR 0062), so
/// each goes through [`Host::set_chart_symbol`], in the undo group the caller has open.
///
/// # Errors
///
/// If the host refuses a symbol. The charts named before it keep theirs.
pub(crate) fn name_charts(host: &mut Host, charts: &[ChartId]) -> Result<usize, String> {
    let graph = host.graph();
    let drawn: Vec<(ChartId, NodeId, String)> = graph
        .charts()
        .filter_map(|(chart, state)| {
            let (_, candles) = candles_of(graph, chart)?;
            Some((chart, candles.inputs.first()?.node, state.symbol.clone()))
        })
        .collect();
    let mut named = 0;
    for &(chart, source, ref symbol) in &drawn {
        if !symbol.is_empty() || !charts.contains(&chart) {
            continue;
        }
        let is_sample = host
            .graph()
            .description(source)
            .is_some_and(|description| description.kind == SAMPLE_SOURCE);
        let symbol = if is_sample {
            Some(SAMPLE_SYMBOL.to_owned())
        } else {
            drawn
                .iter()
                .find(|(_, other, symbol)| *other == source && !symbol.is_empty())
                .map(|(_, _, symbol)| symbol.clone())
        };
        let Some(symbol) = symbol else {
            continue;
        };
        host.set_chart_symbol(chart, symbol)
            .map_err(|error| format!("couldn't name {chart}: {error}"))?;
        named += 1;
    }
    Ok(named)
}

/// Where a chart laid out as `chart` puts its main series: its first pane's first axis.
fn main_pane(chart: &Chart) -> Option<(PaneId, AxisId)> {
    let pane = chart.panes.panes().first()?;
    Some((pane.id, pane.axes.first()?.id))
}

/// The output of `source` the candles read: the first whose schema has a time key and the
/// `f64` columns `open`, `high`, `low` and `close`, or the first output if none has, where the
/// candles report the columns they miss.
pub(crate) fn bars_port(graph: &Graph, source: NodeId) -> OutputPort {
    let is_bars = |schema: &Schema| {
        schema.key == Some(ColumnType::Timestamp)
            && BARS.iter().all(|&name| {
                schema
                    .columns
                    .iter()
                    .any(|column| column.name == name && column.column_type == ColumnType::F64)
            })
    };
    (0..)
        .map(|port| source.output(port))
        .map_while(|port| Some((port, graph.output_schema(port)?)))
        .find(|(_, schema)| is_bars(schema))
        .map_or_else(|| source.output(0), |(port, _)| port)
}

/// The columns of the bars the candles draw.
const BARS: [&str; 4] = ["open", "high", "low", "close"];

/// Points the candles of the graph's chart `chart`, laid out as `layout`, at the bars of
/// `source` ([`bars_port`]), or places them on its main pane if it has none.
///
/// # Errors
///
/// If the layout has no pane, or the graph refuses the series.
pub(crate) fn show_bars(
    graph: &mut Graph,
    bars: &Bars,
    chart: ChartId,
    layout: &Chart,
    source: NodeId,
) -> Result<(), String> {
    let input = bars_port(graph, source);
    if let Some((id, series)) = candles_of(graph, chart) {
        if series.inputs == [input] {
            return Ok(());
        }
        let series = Series {
            inputs: vec![input],
            ..series.clone()
        };
        return graph
            .set_series(id, series)
            .map_err(|error| error.to_string());
    }
    let (pane, axis) = main_pane(layout).ok_or("the chart has no pane")?;
    let series = Series {
        kind: CANDLES.into(),
        settings: bars.settings.clone(),
        settings_version: Some(bars.settings_version),
        inputs: vec![input],
        owner: Some(Owner::Chart(chart)),
        placements: vec![Placement { chart, pane, axis }],
    };
    graph
        .add_series(series)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The output the candles of the graph's chart `chart` draw, if it has them.
pub(crate) fn bars_of(graph: &Graph, chart: ChartId) -> Option<OutputPort> {
    candles_of(graph, chart)?.1.inputs.first().copied()
}

/// Feeds the bars the candles of `chart` draw to the first input of each of its nodes if nothing
/// feeds it, and to each input that `moved_from` feeds, the bars they drew before. A moving average follows its chart to
/// another source this way, and reads again once its column is one the source has.
///
/// A node the bars can't feed, such as an average of a column they lack, is left without an input
/// and started over, so it shows nothing rather than another symbol's values. The caller holds
/// the edit's undo group open.
pub(crate) fn feed_readers(host: &mut Host, chart: ChartId, moved_from: Option<OutputPort>) {
    let graph = host.graph();
    let Some(bars) = bars_of(graph, chart) else {
        return;
    };
    let mut unfed = Vec::new();
    for node in graph.owned_by(Owner::Chart(chart)) {
        let wires = graph.connections(node);
        for index in 0..graph.inputs(node).map_or(0, <[_]>::len) {
            let input = node.input(index);
            let feeding = wires.iter().find(|wire| wire.to == input);
            let from = feeding.map(|wire| wire.from);
            // Another input may be meant to stay open, so only the first is filled.
            let unwired = from.is_none() && index == 0;
            if unwired || (from.is_some() && from == moved_from && from != Some(bars)) {
                unfed.push(input);
            }
        }
    }
    for input in unfed {
        let _before = host.graph_mut().disconnect(input);
        let Err(error) = host.graph_mut().connect(bars, input) else {
            continue;
        };
        if host.graph().output(input.node.output(0)).is_none() {
            continue;
        }
        crate::report(&format!("a node of {chart} can't read its bars: {error}"));
        let cleared = host.with_factory(|graph, factory| graph.restart(input.node, factory));
        if let Err(error) = cleared {
            crate::report(&format!("couldn't clear its old values: {error}"));
        }
    }
}

/// Opens a window of a new chart of `sample`'s bars, showing [`SAMPLE_SYMBOL`], as one undo
/// step, and returns its key. The
/// first window of a new workspace opens in the start's repair, so no undo closes it.
///
/// # Errors
///
/// If the graph refuses the chart or its candles. Nothing changes then.
pub(crate) fn open_window(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    sample: NodeId,
) -> Result<WindowKey, String> {
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: SAMPLE_SYMBOL.into(),
        timeframe: String::new(),
    };
    let layout = new.chart.clone();
    host.graph_mut().begin_group();
    let opened = windows
        .open(host, new)
        .map_err(|error| error.to_string())
        .and_then(|(key, chart)| {
            show_bars(host.graph_mut(), bars, chart, &layout, sample)?;
            Ok(key)
        });
    if opened.is_err() {
        abandon(host, windows);
        return opened;
    }
    host.graph_mut().end_group();
    opened
}

/// Gives each chart the windows show that has no series the candles of the source it owns, or
/// of `sample`, as one undo step, and returns how many it gave. A workspace saved before the
/// charts drew series has none.
///
/// At the start the app makes it in the repair [`workspace::open`] starts, outside the undo
/// history, so a first undo after opening such a workspace keeps the candles.
///
/// # Errors
///
/// If the graph refuses a series. Nothing changes then.
pub(crate) fn place_missing_bars(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    sample: NodeId,
) -> Result<usize, String> {
    let mut without = Vec::new();
    for key in windows.keys() {
        let Some(layout) = windows.window(key).and_then(|window| window.layout()) else {
            continue;
        };
        for (chart, state) in layout.charts() {
            let placed = host.graph().series_in_order().any(|(_, series)| {
                series
                    .placements
                    .iter()
                    .any(|placement| placement.chart == chart)
            });
            if !placed {
                without.push((chart, state.clone()));
            }
        }
    }
    // A group with no edits leaves no step.
    host.graph_mut().begin_group();
    for (chart, layout) in &without {
        let source = source_of(host.graph(), *chart).unwrap_or(sample);
        if let Err(error) = show_bars(host.graph_mut(), bars, *chart, layout, source) {
            abandon(host, windows);
            return Err(error);
        }
    }
    host.graph_mut().end_group();
    Ok(without.len())
}

/// Takes back the undo group the graph has open, and the windows with it. A failure to is
/// reported, and the edits stay.
fn abandon(host: &mut Host, windows: &mut Windows) {
    match host.with_factory(|graph, factory| graph.abandon_group(factory)) {
        Ok(walked) => {
            let app_edits = if let Walked::Step { app_edits, .. } = walked {
                app_edits
            } else {
                Vec::new()
            };
            let _others = windows.walked(host.graph(), &app_edits, |_, _, _| ChartView::new());
        }
        Err(error) => crate::report(&format!("couldn't take back a part-made edit: {error}")),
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
    /// The window and the chart to open it on.
    pub(crate) window: WindowKey,
    pub(crate) chart: ChartId,
}

/// Why an entry didn't open. The graph is as it was.
#[derive(Debug)]
pub(crate) enum NotOpened {
    /// A linked source couldn't load the exact symbol.
    Unavailable,
    /// Another edit invalidated the pending selection.
    Stale,
    /// The linked catalogs took too long to answer.
    TimedOut,
    /// The window or its chart closed while the picker was open.
    NoChart,
    /// The graph refused the chart's candles or its symbol.
    Graph(String),
    /// The host refused the entry.
    Entry(EntryError),
}

impl NotOpened {
    /// A few words for the picker to show.
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Unavailable => "Symbol unavailable",
            Self::Stale => "Selection cancelled",
            Self::TimedOut => "Search timed out",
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
            Self::Unavailable => f.write_str("a linked source couldn't supply the symbol"),
            Self::Stale => f.write_str("the workspace changed during the symbol search"),
            Self::TimedOut => f.write_str("the linked symbol search timed out"),
            Self::NoChart => f.write_str("the chart closed"),
            Self::Graph(error) => f.write_str(error),
            Self::Entry(error) => write!(f, "{error}"),
        }
    }
}

/// Your defaults for `plugin`, for a catalog of it or the workspace's copy an entry of it
/// takes: only the values the user set in the host's preferences, and the rules for a symbol
/// or a timeframe, so a default the plugin changes later isn't frozen in the copy. None for a
/// plugin with no settings schema.
pub(crate) fn your_defaults(host: &Host, plugin: &str) -> SavedDefaults {
    host.settings_schemas()
        .find(|&(id, _)| id == plugin)
        .map_or_else(
            || SavedDefaults {
                version: 1,
                ..SavedDefaults::default()
            },
            |(_, schema)| preferences::of(host).your_defaults(plugin, schema),
        )
}

/// The source to ask for each other chart in the group. A split can still draw its
/// parent's source. Give it its own node of that plugin when it follows the symbol.
/// A chart with no bars yet can open the picked entry itself.
pub(crate) fn followers(
    graph: &Graph,
    windows: &Windows,
    picked: &Picked,
) -> Result<Vec<(WindowKey, ChartId, String)>, NotOpened> {
    let mut targets = Vec::new();
    if !matches!(picked.entry.kind, EntryKind::Symbol(_)) {
        return Ok(targets);
    }
    let chart = windows
        .window(picked.window)
        .and_then(|window| window.layout()?.chart(picked.chart))
        .ok_or(NotOpened::NoChart)?;
    let Some(group) = chart.link else {
        return Ok(targets);
    };
    for key in windows.keys() {
        let Some(layout) = windows.window(key).and_then(|window| window.layout()) else {
            continue;
        };
        for id in layout.charts_in(group) {
            if id == picked.chart {
                continue;
            }
            let plugin = follower_plugin(graph, id, &picked.plugin)?;
            targets.push((key, id, plugin));
        }
    }
    Ok(targets)
}

/// The shared sample is a placeholder with no catalog. Only a borrowed sample
/// can give way to the picked plugin; an owned source must answer for itself.
fn follower_plugin(graph: &Graph, chart: ChartId, picked: &str) -> Result<String, NotOpened> {
    let owned = source_of(graph, chart);
    let source = owned.or_else(|| Some(candles_of(graph, chart)?.1.inputs.first()?.node));
    let Some(node) = source else {
        return Ok(picked.to_owned());
    };
    let kind = &graph.description(node).ok_or(NotOpened::Unavailable)?.kind;
    if owned.is_none() && kind == SAMPLE_SOURCE {
        return Ok(picked.to_owned());
    }
    Ok(kind.clone())
}

/// Opens the selection and its exact matches in one undo step. Only the last edit
/// publishes, once every chart has its source and candles.
pub(crate) fn open(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    picked: &Picked,
    matches: &BTreeMap<String, Entry>,
) -> Result<(), NotOpened> {
    let mut linked = Vec::new();
    for (window, chart, plugin) in followers(host.graph(), windows, picked)? {
        let entry = if plugin == picked.plugin {
            &picked.entry
        } else {
            matches
                .get(&plugin)
                .filter(|entry| entry.kind == picked.entry.kind)
                .ok_or(NotOpened::Unavailable)?
        };
        let state = host.graph().chart(chart).ok_or(NotOpened::NoChart)?;
        let timeframe = entry
            .timeframes
            .iter()
            .position(|frame| frame.chart_timeframe() == state.timeframe);
        linked.push(Picked {
            plugin,
            chart,
            window,
            timeframe,
            entry: entry.clone(),
        });
    }
    let label = match picked.entry.kind {
        EntryKind::Symbol(_) => "Symbol changed",
        EntryKind::File | EntryKind::Metric => "Source changed",
    };
    host.graph_mut().begin_group_with_label(label);
    let opened = (|| {
        for selection in std::iter::once(picked).chain(&linked) {
            load(host, windows, bars, selection)?;
        }
        if let EntryKind::Symbol(symbol) = &picked.entry.kind {
            windows
                .set_symbol(host, picked.window, picked.chart, symbol)
                .map_err(|error| NotOpened::Graph(error.to_string()))?;
        }
        Ok(())
    })();
    if let Err(error) = opened {
        let walked = host
            .with_factory(|graph, factory| graph.abandon_group(factory))
            .map_err(|undo| {
                NotOpened::Graph(format!("{error}, and the edits it made stay: {undo}"))
            })?;
        if let Walked::Step { app_edits, .. } = walked {
            let _others = windows.walked(host.graph(), &app_edits, |_, _, _| ChartView::new());
        }
        return Err(error);
    }
    host.graph_mut().end_group();
    Ok(())
}

/// Loads one chart without publishing a change to the group.
fn load(host: &mut Host, windows: &Windows, bars: &Bars, picked: &Picked) -> Result<(), NotOpened> {
    let chart = picked.chart;
    let layout = windows
        .window(picked.window)
        .and_then(|window| window.layout()?.chart(chart))
        .filter(|_| host.graph().chart(chart).is_some())
        .ok_or(NotOpened::NoChart)?;
    let yours = your_defaults(host, &picked.plugin);
    let before = bars_of(host.graph(), chart);
    let opened = host
        .open_entry(&OpenEntry {
            plugin: &picked.plugin,
            entry: &picked.entry,
            timeframe: picked.timeframe,
            chart,
            source: source_of(host.graph(), chart),
            linked: &[],
            your_defaults: yours.as_your_defaults(),
            pane: None,
        })
        .map_err(NotOpened::Entry)?;
    show_bars(host.graph_mut(), bars, chart, layout, opened.node).map_err(NotOpened::Graph)?;
    feed_readers(host, chart, before);
    name_charts(host, &[chart]).map_err(NotOpened::Graph)?;
    Ok(())
}

#[cfg(test)]
mod tests;
