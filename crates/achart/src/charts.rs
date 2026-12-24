//! What each chart draws, and opening an entry of a source's catalog on a chart (engine
//! ADR 0067).
//!
//! A window's charts are the graph's charts, with the same ids (engine ADR 0066), and a chart
//! draws the series the graph places on it (engine ADR 0065). Every chart gets a series of the
//! bundled `chart.candles` on its main pane, owned by the chart, which draws the bars of the
//! source the chart owns, or the sample source's if it owns none. Opening an entry gives the
//! chart such a source, or loads the entry in the one it has, and points its candles at it.
//!
//! A new workspace's chart also gets a series of the bundled `chart.volume` at the foot of the
//! price's pane, on a hidden axis of its own, which reads the same bars as the candles.

use std::collections::BTreeMap;

use achart_chart::ChartView;
use achart_core::{
    AbandonError, AxisId, ChartId, ColumnType, Graph, InputPort, NodeDescription, NodeId,
    OutputPort, Owner, PaneId, Placement, Schema, Series, SeriesId, Settings, Unbuilt, Walked,
};
use achart_desktop::{
    EntryError, Host, NewChart, OpenEntry, Preferences, SavedDefaults, WindowKey, Windows,
};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};
use achart_host::settings_schema::{Field, FieldKind, SettingsSchema};
use achart_view::{AxisMargins, AxisSide, Chart, YAxis};

use crate::bundled::{CANDLES, LINE, SAMPLE_SOURCE, SAMPLE_SYMBOL, VOLUME};
use crate::removal::sources::TIDY;
use crate::settings_ui::catalog::plugin_schema;
use crate::{preferences, workspace};

/// How the charts draw their source's bars: every chart with a series of [`CANDLES`], and a new
/// workspace's chart with one of [`VOLUME`] too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bars {
    pub(crate) candles: StartingSettings,
    /// `None` if the volume plugin didn't load at the start, when a new workspace's chart shows
    /// no volume.
    volume: Option<StartingSettings>,
}

/// The settings a new series starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartingSettings {
    /// The settings, encoded as the graph keeps them.
    pub(crate) encoded: Vec<u8>,
    /// The version of the schema they fit.
    version: u32,
}

impl StartingSettings {
    /// The defaults in `schema`, the schema of the plugin `kind`, with the plugin's section of
    /// `preferences` applied.
    fn new(kind: &str, schema: &SettingsSchema, preferences: &Preferences) -> Result<Self, String> {
        let encoded = preferences
            .plugin(kind, schema)
            .encode()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            encoded,
            version: schema.version,
        })
    }
}

impl Bars {
    /// Candles with the settings in `schema`, the plugin's, as the plugin's section of
    /// `preferences` sets them.
    ///
    /// # Errors
    ///
    /// If the settings don't encode.
    pub(crate) fn new(schema: &SettingsSchema, preferences: &Preferences) -> Result<Self, String> {
        Ok(Self {
            candles: StartingSettings::new(CANDLES, schema, preferences)?,
            volume: None,
        })
    }

    /// Adds volume to a new workspace's chart. Its settings are the defaults in the volume
    /// plugin's `schema`, with the plugin's section of `preferences` applied.
    ///
    /// # Errors
    ///
    /// If the settings don't encode. The candles stay as they were.
    pub(crate) fn add_volume(
        &mut self,
        schema: &SettingsSchema,
        preferences: &Preferences,
    ) -> Result<(), String> {
        self.volume = Some(StartingSettings::new(VOLUME, schema, preferences)?);
        Ok(())
    }
}

/// The source the graph's chart `chart` owns: its first node with no inputs.
pub(crate) fn source_of(graph: &Graph, chart: ChartId) -> Option<NodeId> {
    graph
        .owned_by(Owner::Chart(chart))
        .into_iter()
        .find(|&node| graph.inputs(node).is_some_and(<[_]>::is_empty))
}

/// Every source of the graph: each node with outputs and no inputs, in order of id. A panel, such as
/// the watchlist, may have neither.
pub(crate) fn sources(graph: &Graph) -> Vec<NodeId> {
    graph
        .descriptions()
        .map(|(node, _)| node)
        .filter(|&node| graph.inputs(node).is_some_and(<[_]>::is_empty))
        .filter(|&node| graph.output_schema(node.output(0)).is_some())
        .collect()
}

/// The series that draws the prices of the graph's chart `chart`, which owns it: its candles, or
/// the line it shows in their place once the user picks that chart type. A line that draws an
/// added plugin's column, such as a moving average, isn't one. While a line's source is removed
/// with its plugin nothing here tells what it read, so then the chart's first such line counts.
/// That assumes each chart has a price series, which comes before any average. No screen removes
/// one today; once one does, check here that the missing node isn't an average's.
pub(crate) fn candles_of(graph: &Graph, chart: ChartId) -> Option<(SeriesId, &Series)> {
    // Whether the node the series reads is a source, or `None` if the graph lacks the node.
    let reads_a_source = |series: &Series| {
        let output = series.inputs.first()?;
        graph.inputs(output.node).map(<[_]>::is_empty)
    };
    let owned = || {
        graph
            .series_in_order()
            .filter(|(_, series)| series.owner == Some(Owner::Chart(chart)))
    };
    owned()
        .find(|(_, series)| {
            series.kind == CANDLES || (series.kind == LINE && reads_a_source(series) == Some(true))
        })
        .or_else(|| {
            owned().find(|(_, series)| series.kind == LINE && reads_a_source(series).is_none())
        })
}

/// The volume bars the graph's chart `chart` owns, if it has them.
pub(crate) fn volume_of(graph: &Graph, chart: ChartId) -> Option<(SeriesId, &Series)> {
    graph
        .series_in_order()
        .find(|(_, series)| series.kind == VOLUME && series.owner == Some(Owner::Chart(chart)))
}

/// Gives each of `charts` that has no symbol the symbol of the source its candles draw, so the
/// top bar, the chart's tab and its readout say what it shows, and returns how many it named.
/// The sample source's symbol is [`SAMPLE_SYMBOL`]; another source's is that of a chart of the
/// graph whose candles draw the same source, such as the chart a new one was split from. A
/// chart with no candles, or whose source no named chart draws, stays as it is. Each it names gets
/// its source's timeframe too, if it has none ([`name_timeframes`]).
///
/// A chart's symbol picks the settings its nodes and series resolve with (engine ADR 0062), so
/// each goes through [`Host::set_chart_symbol`], in the undo group the caller has open.
///
/// # Errors
///
/// The first name the host refuses. The other charts get theirs.
pub(crate) fn name_charts(host: &mut Host, charts: &[ChartId]) -> Result<usize, String> {
    let graph = host.graph();
    let drawn: Vec<(ChartId, NodeId, String)> = graph
        .charts()
        .filter_map(|(chart, state)| {
            let (_, candles) = candles_of(graph, chart)?;
            Some((chart, candles.inputs.first()?.node, state.symbol.clone()))
        })
        .collect();
    let mut named = Vec::new();
    let mut result = Ok(());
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
        match host.set_chart_symbol(chart, symbol) {
            Ok(()) => named.push(chart),
            Err(error) => result = result.and(Err(format!("couldn't name {chart}: {error}"))),
        }
    }
    let has_none = |chart: &ChartId| {
        let state = host.graph().chart(*chart);
        state.is_some_and(|state| state.timeframe.is_empty())
    };
    let without: Vec<ChartId> = named.iter().copied().filter(has_none).collect();
    let timed = name_timeframes(host, &without);
    result.and(timed).map(|()| named.len())
}

/// Whether `field` picks how long a source's bars are: the choice that answers to "timeframe". Its
/// options are the names charts have for a timeframe, such as `4h`.
pub(crate) fn is_timeframe(field: &Field) -> bool {
    matches!(field.kind, FieldKind::Choice { .. })
        && field.aliases.iter().any(|alias| alias == "timeframe")
}

/// The plugin of the source `source` and its [timeframe field](is_timeframe), if it has one.
pub(crate) fn timeframe_field(host: &Host, source: NodeId) -> Option<(&str, &Field)> {
    let plugin = host.graph().description(source)?.kind.as_str();
    let field = plugin_schema(host, plugin)?
        .fields()
        .find(|field| is_timeframe(field))?;
    Some((plugin, field))
}

/// The timeframe of the bars that `source` loads, as its settings give it, if that reads as one.
fn loaded_timeframe(host: &Host, source: NodeId) -> Option<String> {
    let (_, field) = timeframe_field(host, source)?;
    let settings = &host.graph().description(source)?.settings;
    let settings = Settings::decode(settings).ok()?;
    let timeframe = settings.str(&field.name).ok()?;
    count_and_unit(timeframe)?;
    Some(timeframe.to_owned())
}

/// The timeframe of the bars that `chart` draws ([`loaded_timeframe`]).
pub(crate) fn source_timeframe(host: &Host, chart: ChartId) -> Option<String> {
    loaded_timeframe(host, bars_of(host.graph(), chart)?.node)
}

/// The charts that say another timeframe than their bars have. One that says none isn't among them.
pub(crate) fn misnamed(host: &Host) -> Vec<ChartId> {
    let named = host.graph().charts();
    let named = named.filter(|(_, state)| !state.timeframe.is_empty());
    named
        .filter(|(chart, state)| {
            let loaded = source_timeframe(host, *chart);
            loaded.is_some_and(|loaded| !is_same_timeframe(&loaded, &state.timeframe))
        })
        .map(|(chart, _)| chart)
        .collect()
}

/// Names the timeframe of each of `charts` as its source gives it ([`source_timeframe`]).
///
/// A setting for the charts of one timeframe can give their source another, so that no name fits,
/// or keep one of the chart's nodes from starting, so that the host refuses the name. Such a chart
/// says none.
///
/// # Errors
///
/// The first name the host refuses. The other charts get theirs.
pub(crate) fn name_timeframes(host: &mut Host, charts: &[ChartId]) -> Result<(), String> {
    let name = |host: &mut Host, chart, timeframe| {
        host.set_chart_timeframe(chart, timeframe)
            .map_err(|error| format!("couldn't name the timeframe of {chart}: {error}"))
    };
    let mut result = Ok(());
    for &chart in charts {
        let shown = host.graph().chart(chart).map(|state| &state.timeframe);
        let differs = |loaded: &String| shown.is_some_and(|it| !is_same_timeframe(loaded, it));
        let Some(timeframe) = source_timeframe(host, chart).filter(differs) else {
            continue;
        };
        let mut named = name(host, chart, timeframe);
        if misnamed(host).contains(&chart) {
            named = named.and(name(host, chart, String::new()));
        }
        result = result.and(named);
    }
    result
}

/// Names the charts that say another timeframe than their bars have ([`misnamed`]), in an undo step
/// that goes with the one before it ([`TIDY`]). A name the host refuses is reported.
pub(crate) fn tidy_names(host: &mut Host) {
    let misnamed = misnamed(host);
    if misnamed.is_empty() {
        return;
    }
    host.graph_mut().begin_group_with_label(TIDY);
    if let Err(error) = name_timeframes(host, &misnamed) {
        crate::report(&error);
    }
    host.graph_mut().end_group();
}

/// What each chart shows, from before a step for [`only_renamed`] after it.
pub(crate) fn on_show(host: &Host) -> BTreeMap<ChartId, OnShow> {
    let charts = host.graph().charts();
    charts
        .map(|(chart, _)| (chart, OnShow::of(host, chart)))
        .collect()
}

/// Whether the step made since `before` only changed what charts say their timeframe is, from or to
/// something their bars don't bear out. The host makes no such step any more, but workspaces of
/// earlier versions have them in their history.
pub(crate) fn only_renamed(host: &Host, before: &BTreeMap<ChartId, OnShow>) -> bool {
    let after = on_show(host);
    let is_unfounded = |chart: ChartId, timeframe: &str| {
        let loaded = || source_timeframe(host, chart);
        !timeframe.is_empty() && !loaded().is_some_and(|it| is_same_timeframe(&it, timeframe))
    };
    let mut renamed = before
        .iter()
        .filter_map(|(&chart, old)| Some((chart, old, after.get(&chart)?)))
        .filter(|(_, old, new)| old.timeframe != new.timeframe)
        .peekable();
    renamed.peek().is_some()
        && renamed.all(|(chart, old, new)| {
            old.is_same_but_timeframe(new)
                && (is_unfounded(chart, &old.timeframe) || is_unfounded(chart, &new.timeframe))
        })
}

/// The timeframe of the bars each chart draws, from before an edit for [`name_changed`] after it.
pub(crate) fn timeframes(host: &Host) -> BTreeMap<ChartId, Option<String>> {
    let charts = host.graph().charts();
    charts
        .map(|(chart, _)| (chart, source_timeframe(host, chart)))
        .collect()
}

/// Names each chart whose bars have another timeframe than in `before`, the [`timeframes`] from
/// before an edit, in the undo group the caller has open.
///
/// # Errors
///
/// As for [`name_timeframes`].
pub(crate) fn name_changed(
    host: &mut Host,
    before: &BTreeMap<ChartId, Option<String>>,
) -> Result<(), String> {
    let after = timeframes(host).into_iter();
    let changed: Vec<ChartId> = after
        .filter(|(chart, timeframe)| before.get(chart) != Some(timeframe))
        .map(|(chart, _)| chart)
        .chain(misnamed(host))
        .collect();
    name_timeframes(host, &changed)
}

/// What `timeframe` says as a chart names it ([`Timeframe::chart_timeframe`]).
pub(crate) fn count_and_unit(timeframe: &str) -> Option<(u32, TimeUnit)> {
    let (at, unit) = timeframe.char_indices().last()?;
    let unit = match unit {
        't' => TimeUnit::Ticks,
        's' => TimeUnit::Seconds,
        'm' => TimeUnit::Minutes,
        'h' => TimeUnit::Hours,
        'd' => TimeUnit::Days,
        'w' => TimeUnit::Weeks,
        'M' => TimeUnit::Months,
        _ => return None,
    };
    let count = timeframe.get(..at)?.parse().ok()?;
    (count > 0).then_some((count, unit))
}

/// How long the bars of `timeframe` are, in seconds, or in ticks or months, whose length in seconds
/// isn't fixed.
pub(crate) fn length(timeframe: &str) -> Option<(u64, TimeUnit)> {
    let (count, unit) = count_and_unit(timeframe)?;
    let (seconds, unit) = match unit {
        TimeUnit::Ticks | TimeUnit::Seconds | TimeUnit::Months => (1, unit),
        TimeUnit::Minutes => (60, TimeUnit::Seconds),
        TimeUnit::Hours => (3_600, TimeUnit::Seconds),
        TimeUnit::Days => (86_400, TimeUnit::Seconds),
        TimeUnit::Weeks => (604_800, TimeUnit::Seconds),
    };
    Some((u64::from(count) * seconds, unit))
}

/// Whether both name bars of the same length, as `60m` and `1h` do.
pub(crate) fn is_same_timeframe(one: &str, other: &str) -> bool {
    one == other || length(one).is_some_and(|one| length(other) == Some(one))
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
/// `source` ([`bars_port`]), or places them on its main pane if it has none. The chart's volume
/// follows the candles. One the user removed stays away.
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
    show_output(graph, bars, chart, layout, input)
}

/// As [`show_bars`], for the output `input`. Its node may be missing with its plugin, and the
/// chart then draws once the plugin is back.
///
/// # Errors
///
/// As [`show_bars`].
pub(crate) fn show_output(
    graph: &mut Graph,
    bars: &Bars,
    chart: ChartId,
    layout: &Chart,
    input: OutputPort,
) -> Result<(), String> {
    if let Some((id, volume)) = volume_of(graph, chart) {
        let volume = volume.clone();
        read_from(graph, id, volume, input)?;
    }
    if let Some((id, candles)) = candles_of(graph, chart) {
        let candles = candles.clone();
        return read_from(graph, id, candles, input);
    }
    let (pane, axis) = main_pane(layout).ok_or("the chart has no pane")?;
    let placement = Placement { chart, pane, axis };
    add_series(graph, CANDLES, &bars.candles, input, placement)
}

/// Adds a series of `kind` that reads `input` and starts with the settings in `start`, at
/// `placement` and owned by the chart there.
fn add_series(
    graph: &mut Graph,
    kind: &str,
    start: &StartingSettings,
    input: OutputPort,
    placement: Placement,
) -> Result<(), String> {
    let series = Series {
        kind: kind.into(),
        settings: start.encoded.clone(),
        settings_version: Some(start.version),
        inputs: vec![input],
        owner: Some(Owner::Chart(placement.chart)),
        placements: vec![placement],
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

/// The output that `input` was wired to when its node, or the one it reads, was last built, if the
/// host keeps the wire because one of them isn't now.
fn kept_wire(host: &Host, input: InputPort) -> Option<OutputPort> {
    host.unconnected()
        .iter()
        .map(|wire| wire.connection)
        .find(|wire| wire.to == input)
        .map(|wire| wire.from)
}

/// Whether `input`, of a node of `chart`, lacks its data only until a plugin is back: the host
/// keeps its wire from the source the chart draws, or from another indicator. An input of a source
/// the chart no longer draws doesn't wait, since a chart's indicators follow it.
pub(crate) fn waits(host: &Host, chart: ChartId, input: InputPort) -> bool {
    let Some(from) = kept_wire(host, input) else {
        return false;
    };
    let missing = |entry: &Unbuilt| entry.node.id == from.node;
    if !host.unbuilt_nodes().iter().any(missing) {
        return false;
    }
    let drawn = bars_of(host.graph(), chart).is_some_and(|bars| bars.node == from.node);
    let is_indicator = || {
        let mut wires = host.unconnected().iter().map(|wire| wire.connection);
        wires.any(|wire| wire.to.node == from.node)
    };
    drawn || is_indicator()
}

/// Feeds the bars the candles of `chart` draw to the first input of each of its nodes if nothing
/// feeds it, and to each input that `moved_from` feeds, the bars they drew before. A moving
/// average follows its chart to another source this way, and reads again once its column is one
/// the source has. The candles and the volume are series, not nodes: [`show_bars`] moves those.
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
            let unwired = from.is_none() && index == 0 && !waits(host, chart, input);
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

/// Makes series `id`, which is `series`, read `input` alone, if it doesn't already.
fn read_from(
    graph: &mut Graph,
    id: SeriesId,
    series: Series,
    input: OutputPort,
) -> Result<(), String> {
    if series.inputs == [input] {
        return Ok(());
    }
    let inputs = vec![input];
    graph
        .set_series(id, Series { inputs, ..series })
        .map_err(|error| error.to_string())
}

/// Keeps volume in the lowest 16% of the price's pane.
const VOLUME_MARGINS: AxisMargins = AxisMargins {
    top: 0.84,
    bottom: 0.0,
};

/// Adds an axis for volume at the foot of the price's pane, without labels, and returns the pane
/// and the axis.
///
/// It goes after the pane's other axes, since the first is the price's ([`main_pane`]).
fn add_volume_axis(chart: &mut Chart) -> Result<(PaneId, AxisId), String> {
    let (pane, _) = main_pane(chart).ok_or("the chart has no pane")?;
    let id = chart
        .panes
        .add_axis(pane, AxisSide::Hidden)
        .map_err(|error| error.to_string())?;
    let axis = chart
        .panes
        .axis(id)
        .copied()
        .ok_or("the new axis is gone")?;
    chart
        .panes
        .set_axis(YAxis {
            margins: VOLUME_MARGINS,
            ..axis
        })
        .map_err(|error| error.to_string())?;
    Ok((pane, id))
}

/// Opens a window of a new chart of `sample`'s bars, showing [`SAMPLE_SYMBOL`] and their timeframe,
/// as one undo step, and returns its key. Without a sample the chart is empty, with no symbol, until
/// the user opens something on it. The first window of a new workspace opens in the start's repair,
/// so no undo closes it.
///
/// # Errors
///
/// If the graph refuses the chart or its series. Nothing changes then.
pub(crate) fn open_window(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    sample: impl Into<Option<NodeId>>,
) -> Result<WindowKey, String> {
    let sample = sample.into();
    let mut chart = workspace::new_chart();
    // Without a source, or with volume removed, nothing would use its axis.
    let volume = match &bars.volume {
        Some(start) if sample.is_some() && host.manifest(VOLUME).is_some() => {
            Some((start, add_volume_axis(&mut chart)?))
        }
        Some(_) | None => None,
    };
    let new = NewChart {
        view: ChartView::new(),
        chart,
        symbol: sample.map_or_else(String::new, |_| SAMPLE_SYMBOL.into()),
        timeframe: sample
            .and_then(|sample| loaded_timeframe(host, sample))
            .unwrap_or_default(),
    };
    let layout = new.chart.clone();
    host.graph_mut().begin_group();
    let opened = windows
        .open(host, new)
        .map_err(|error| error.to_string())
        .and_then(|(key, chart)| {
            let Some(sample) = sample else {
                return Ok(key);
            };
            let graph = host.graph_mut();
            show_bars(graph, bars, chart, &layout, sample)?;
            // After the candles, because the corner readout and the first legend row are those
            // of the pane's first series.
            if let Some((start, (pane, axis))) = volume {
                let placement = Placement { chart, pane, axis };
                add_series(graph, VOLUME, start, bars_port(graph, sample), placement)?;
            }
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
/// of `sample`, as one undo step, and returns how many it gave. A chart with neither stays
/// empty. A workspace saved before the charts drew series has none.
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
    sample: impl Into<Option<NodeId>>,
) -> Result<usize, String> {
    let sample = sample.into();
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
    let mut given = 0;
    for (chart, layout) in &without {
        let Some(source) = source_of(host.graph(), *chart).or(sample) else {
            continue;
        };
        given += 1;
        if let Err(error) = show_bars(host.graph_mut(), bars, *chart, layout, source) {
            abandon(host, windows);
            return Err(error);
        }
    }
    host.graph_mut().end_group();
    Ok(given)
}

/// Takes back the undo group the graph has open, and the windows with it. A failure to is
/// reported, and the edits stay.
pub(crate) fn abandon(host: &mut Host, windows: &mut Windows) {
    if let Err(error) = try_abandon(host, windows) {
        crate::report(&format!("couldn't take back a part-made edit: {error}"));
    }
}

/// [`abandon`], for a caller that says itself what a failure means.
pub(crate) fn try_abandon(host: &mut Host, windows: &mut Windows) -> Result<(), AbandonError> {
    let walked = host.with_factory(|graph, factory| graph.abandon_group(factory))?;
    let app_edits = if let Walked::Step { app_edits, .. } = walked {
        app_edits
    } else {
        Vec::new()
    };
    let _others = windows.walked(host.graph(), &app_edits, |_, _, _| ChartView::new());
    Ok(())
}

/// What tells `chart` from the others of `window`, if there are others: its symbol and timeframe as
/// the shell shows them, such as `BTC/USD 1h`, or `Chart 2` for an empty one, as its tab says. Two
/// that would read the same have their places among the tabs too, such as `BTC/USD 1h · 2`.
pub(crate) fn name_among(
    host: &Host,
    windows: &Windows,
    window: WindowKey,
    chart: ChartId,
) -> Option<String> {
    let charts = windows.window(window)?.layout()?.charts();
    if charts.len() < 2 {
        return None;
    }
    let reads = |id: ChartId| {
        let state = host.graph().chart(id)?;
        let is_empty = state.symbol.is_empty();
        (!is_empty).then(|| {
            let timeframe = timeframe_label(&state.timeframe);
            format!("{} {timeframe}", state.symbol)
                .trim_end()
                .to_owned()
        })
    };
    let place = charts.iter().position(|&(id, _)| id == chart)? + 1;
    let Some(name) = reads(chart) else {
        return Some(format!("Chart {place}"));
    };
    let alike = charts
        .iter()
        .filter(|&&(id, _)| reads(id).as_ref() == Some(&name));
    Some(if alike.count() > 1 {
        format!("{name} · {place}")
    } else {
        name
    })
}

/// How the shell writes a timeframe: days and weeks in upper case, as `1D`, and the others as they
/// are.
fn timeframe_label(timeframe: &str) -> String {
    let count = timeframe.strip_suffix(['d', 'w']);
    if count.is_some_and(|count| !count.is_empty()) {
        timeframe.to_ascii_uppercase()
    } else {
        timeframe.to_owned()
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
    /// The chart's source has no bars of the timeframe.
    NoTimeframe,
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
            Self::NoTimeframe => "No such timeframe",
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
            Self::NoTimeframe => f.write_str("the chart's source has no bars of that timeframe"),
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
            let plugin = follower_plugin(graph, id, &picked.plugin);
            targets.push((key, id, plugin));
        }
    }
    Ok(targets)
}

/// The sample is a placeholder with no catalog, so it gives way to the picked plugin, also a copy
/// of it that only this chart draws. Any other source must answer for itself. A chart whose source
/// was removed with its plugin follows as one with no source.
fn follower_plugin(graph: &Graph, chart: ChartId, picked: &str) -> String {
    let source =
        source_of(graph, chart).or_else(|| Some(candles_of(graph, chart)?.1.inputs.first()?.node));
    // A source whose plugin is removed isn't in the graph, so it can't answer.
    let live = source.and_then(|node| graph.description(node));
    match live {
        Some(node) if node.kind != SAMPLE_SOURCE => node.kind.clone(),
        Some(_) | None => picked.to_owned(),
    }
}

/// The pick of each chart that follows `picked`'s ([`followers`]): the picked entry, or the match
/// for its symbol that `matches` has from its own source, in the timeframe the chart shows.
pub(crate) fn linked(
    graph: &Graph,
    windows: &Windows,
    picked: &Picked,
    matches: &BTreeMap<String, Entry>,
) -> Result<Vec<Picked>, NotOpened> {
    let mut linked = Vec::new();
    for (window, chart, plugin) in followers(graph, windows, picked)? {
        let entry = if plugin == picked.plugin {
            &picked.entry
        } else {
            matches
                .get(&plugin)
                .filter(|entry| entry.kind == picked.entry.kind)
                .ok_or(NotOpened::Unavailable)?
        };
        let state = graph.chart(chart).ok_or(NotOpened::NoChart)?;
        let timeframe = timeframe_like(&entry.timeframes, &state.timeframe);
        linked.push(Picked {
            plugin,
            chart,
            window,
            timeframe,
            entry: entry.clone(),
        });
    }
    Ok(linked)
}

/// The place in `timeframes` of the one a chart in `chart_timeframe` shows, if it's there.
pub(crate) fn timeframe_like(timeframes: &[Timeframe], chart_timeframe: &str) -> Option<usize> {
    timeframes
        .iter()
        .position(|timeframe| timeframe.chart_timeframe() == chart_timeframe)
}

/// Opens the selection and the picks of the charts linked to it ([`linked`]) in one undo step.
/// Only the last edit publishes, once every chart has its source and candles.
///
/// Returns whether the edits stay. They go if each chart shows the entry already: the engine gives
/// a chart whose source an unlinked chart draws too a copy of it, whatever the entry.
pub(crate) fn open(
    host: &mut Host,
    windows: &mut Windows,
    bars: &Bars,
    picked: &Picked,
    linked: &[Picked],
) -> Result<bool, NotOpened> {
    let charts = || std::iter::once(picked).chain(linked).map(|pick| pick.chart);
    let on_show = |host: &Host| charts().map(|chart| OnShow::of(host, chart)).collect();
    let before: Vec<OnShow> = on_show(host);
    let chosen = picked.entry.timeframes.get(picked.timeframe.unwrap_or(0));
    let chosen = chosen.map(Timeframe::chart_timeframe);
    let keeps_symbol = |symbol: &String| before.iter().all(|chart| chart.symbol == *symbol);
    let (label, new_symbol) = match &picked.entry.kind {
        EntryKind::Symbol(symbol)
            if keeps_symbol(symbol)
                && chosen.is_some_and(|chosen| before.iter().any(|it| it.timeframe != chosen)) =>
        {
            ("Timeframe changed", None)
        }
        EntryKind::Symbol(symbol) => ("Symbol changed", Some(symbol)),
        EntryKind::File | EntryKind::Metric => ("Source changed", None),
    };
    host.graph_mut().begin_group_with_label(label);
    let opened = (|| {
        for selection in std::iter::once(picked).chain(linked) {
            load(host, windows, bars, selection)?;
        }
        // This names every chart in the group, though a picked timeframe loads no bars for the others.
        if let Some(symbol) = new_symbol {
            windows
                .set_symbol(host, picked.window, picked.chart, symbol)
                .map_err(|error| NotOpened::Graph(error.to_string()))?;
        }
        Ok(())
    })();
    if let Err(error) = opened {
        try_abandon(host, windows)
            .map_err(|undo| NotOpened::Graph(format!("{error}, and its edits stay: {undo}")))?;
        return Err(error);
    }
    let after = on_show(host);
    let shows_the_same = before.iter().zip(&after).all(|(old, new)| old.is_same(new));
    let is_copied = before
        .iter()
        .zip(&after)
        .any(|(old, new)| old.node != new.node);
    if shows_the_same && is_copied {
        try_abandon(host, windows).map_err(|undo| NotOpened::Graph(undo.to_string()))?;
        return Ok(false);
    }
    host.graph_mut().end_group();
    Ok(true)
}

/// What a chart shows of an entry.
#[derive(Debug)]
pub(crate) struct OnShow {
    /// The source whose bars it draws.
    node: Option<NodeId>,
    /// That of the source, also while its plugin is removed.
    description: Option<NodeDescription>,
    symbol: String,
    timeframe: String,
}

impl OnShow {
    fn of(host: &Host, chart: ChartId) -> Self {
        let graph = host.graph();
        let node = bars_of(graph, chart).map(|bars| bars.node);
        let state = graph.chart(chart);
        let kept = |node| {
            let mut kept = host.unbuilt_nodes().iter().map(|entry| &entry.node);
            kept.find(|kept| kept.id == node)
                .map(|kept| &kept.description)
        };
        Self {
            node,
            description: node
                .and_then(|node| graph.description(node).or_else(|| kept(node)))
                .cloned(),
            symbol: state.map(|chart| chart.symbol.clone()).unwrap_or_default(),
            timeframe: state
                .map(|chart| chart.timeframe.clone())
                .unwrap_or_default(),
        }
    }

    /// Whether `other` shows the same bars under the same name, from whichever node.
    fn is_same(&self, other: &Self) -> bool {
        self.description == other.description
            && self.symbol == other.symbol
            && self.timeframe == other.timeframe
    }

    /// Whether `other` differs at most in its timeframe's name.
    fn is_same_but_timeframe(&self, other: &Self) -> bool {
        self.node == other.node
            && self.description == other.description
            && self.symbol == other.symbol
    }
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
