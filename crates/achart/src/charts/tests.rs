use achart_chart::{ChartView, Problem, SeriesProblem};
use achart_core::{
    AxisId, Change, ChartId, Column, ColumnSpec, ColumnType, ColumnValues, Context, Dataset, Graph,
    Input, Node, NodeDescription, NodeError, NodeId, OutputPort, Owner, PaneId, Placement, Schema,
    SchemaMismatch, Series, Settings, Timestamp,
};
use achart_desktop::{
    AddToChart, Beside, EntryError, Host, LogicalSize, NewChart, PaneChoice, Preferences, Variant,
    WindowKey, Windows,
};
use achart_draw::theme::ColorToken;
use achart_draw::{Command, Paint, Rect};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};
use achart_host::manifest::Permission;
use achart_host::read_settings_schema;
use achart_series::Unfit;

use achart_view::{AxisSide, Chart, Direction, LinkGroup, Place};

use super::{
    Bars, NotOpened, OnShow, Picked, bars_of, bars_port, candles_of, feed_readers, name_charts,
    open, open_window, place_missing_bars, show_bars, source_of, sources, volume_of, your_defaults,
};
use crate::bundled::{
    CANDLES, KRAKEN_HOSTS, KRAKEN_SOURCE, LINE, MOVING_AVERAGE, OSCILLATOR, RSI, SAMPLE_SOURCE,
    SAMPLE_SYMBOL, VOLUME,
};
use crate::test_support::{
    CATALOG_ID, bars, bars_with_volume, empty_folder, hand_empty_preferences, host_with_catalog,
    kraken_wasm, line_wasm, moving_average_wasm, oscillator_wasm, rsi_wasm, undo, volume_wasm,
};
use crate::workspace;

/// A host with the sample source, the candles and the catalog test plugin, the sample's node,
/// and one window of one chart, which draws the sample's candles.
struct Setup {
    host: Host,
    sample: NodeId,
    bars: Bars,
    windows: Windows,
    key: WindowKey,
    chart: ChartId,
}

fn setup(name: &str) -> Setup {
    let folder = empty_folder(name);
    let host = host_with_catalog(&folder);
    setup_on(host, &folder, bars())
}

/// The [`setup`] with the volume plugin loaded, so its chart shows volume under the candles.
fn setup_with_volume(name: &str) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    host.load_series_plugin(&volume_wasm()).unwrap();
    setup_on(host, &folder, bars_with_volume())
}

fn setup_on(mut host: Host, folder: &std::path::Path, bars: Bars) -> Setup {
    hand_empty_preferences(&mut host, folder);
    let sample = workspace::add_sample(&mut host).unwrap();
    let mut windows = workspace::new_windows(&host);
    let key = open_window(&mut host, &mut windows, &bars, sample).unwrap();
    let chart = windows.window(key).unwrap().focus().unwrap();
    Setup {
        host,
        sample,
        bars,
        windows,
        key,
        chart,
    }
}

/// The entry for `symbol` as the catalog test plugin lists it.
fn entry(symbol: &str) -> Entry {
    let minutes = |count: u32| Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("minutes", i64::from(count)),
    };
    Entry {
        id: symbol.into(),
        title: format!("{symbol}/USD"),
        detail: "Test exchange".into(),
        kind: EntryKind::Symbol(symbol.into()),
        settings: Settings::new().with("symbol", symbol),
        timeframes: vec![minutes(1), minutes(5)],
    }
}

impl Setup {
    fn picked(&self, entry: Entry, timeframe: Option<usize>) -> Picked {
        Picked {
            plugin: CATALOG_ID.into(),
            entry,
            timeframe,
            window: self.key,
            chart: self.chart,
        }
    }

    fn open(&mut self, picked: &Picked) -> Result<bool, NotOpened> {
        let matches = std::collections::BTreeMap::new();
        let linked = super::linked(self.host.graph(), &self.windows, picked, &matches)?;
        open(
            &mut self.host,
            &mut self.windows,
            &self.bars,
            picked,
            &linked,
        )
    }

    /// The source the chart owns, if any.
    fn shown(&self) -> Option<NodeId> {
        source_of(self.host.graph(), self.chart)
    }

    /// The node whose bars the chart's candles draw.
    fn candles_on(&self) -> Option<NodeId> {
        let (_, series) = candles_of(self.host.graph(), self.chart)?;
        let [input] = series.inputs[..] else {
            panic!("candles read one input: {series:?}");
        };
        Some(input.node)
    }

    /// The node whose bars the chart's volume draws.
    fn volume_on(&self) -> Option<NodeId> {
        let (_, series) = volume_of(self.host.graph(), self.chart)?;
        let [input] = series.inputs[..] else {
            panic!("volume reads one input: {series:?}");
        };
        Some(input.node)
    }

    fn symbol(&self) -> String {
        self.host.graph().chart(self.chart).unwrap().symbol.clone()
    }

    fn settings(&self, node: NodeId) -> Settings {
        Settings::decode(&self.host.graph().description(node).unwrap().settings).unwrap()
    }

    /// The window's draw list, after the series on its charts got ready, as the app draws it.
    fn draw(&mut self) -> Vec<Command> {
        let commands = self.draw_with_problems();
        let problems = self.host.series_mut().take_problems();
        assert!(problems.is_empty(), "{problems:?}");
        commands
    }

    /// [`draw`](Self::draw), whatever problems the series have.
    fn draw_with_problems(&mut self) -> Vec<Command> {
        self.host.before_frame(&self.windows.shown_charts(self.key));
        let (graph, series) = self.host.draw_parts();
        self.windows
            .draw(graph, series, self.key, LogicalSize::new(800, 600))
            .unwrap()
    }
}

/// Whether `commands`, or those they clip, hold candle bodies, which only the candles draw.
fn draws_candles(commands: &[Command]) -> bool {
    !filled(
        commands,
        [ColorToken::CandleUpBody, ColorToken::CandleDownBody],
    )
    .is_empty()
}

/// The volume bars in `commands`, which only the volume series draws.
fn volume_bars(commands: &[Command]) -> Vec<Rect> {
    filled(commands, [ColorToken::VolumeUp, ColorToken::VolumeDown])
}

/// The rectangles `commands`, or those they clip, fill in one of `colors`.
fn filled(commands: &[Command], colors: [ColorToken; 2]) -> Vec<Rect> {
    commands
        .iter()
        .flat_map(|command| {
            if let Command::Clip { commands, .. } = command {
                return filled(commands, colors);
            }
            if let Command::FillRects {
                color: Paint::Token(token),
                rects,
            } = command
                && colors.contains(token)
            {
                return rects.clone();
            }
            Vec::new()
        })
        .collect()
}

#[test]
fn a_new_window_draws_the_samples_bars_as_candles_through_the_plugin() {
    let mut setup = setup("charts-candles");
    let graph = setup.host.graph();
    let (_, series) = candles_of(graph, setup.chart).unwrap();
    assert_eq!(series.kind, CANDLES);
    assert_eq!(series.inputs, [setup.sample.output(0)], "the sample's bars");
    assert_eq!(series.owner, Some(Owner::Chart(setup.chart)));
    let layout = setup.windows.window(setup.key).unwrap().layout().unwrap();
    let pane = &layout.chart(setup.chart).unwrap().panes.panes()[0];
    assert_eq!(
        series.placements,
        [Placement {
            chart: setup.chart,
            pane: pane.id,
            axis: pane.axes[0].id,
        }],
        "on the main pane"
    );
    assert_eq!(series.settings, setup.bars.candles.encoded);
    assert!(!draws_candles(&setup.draw()), "no bars yet");

    setup.host.graph_mut().wake(setup.sample);
    setup.host.step(Timestamp(60_000_000_000)).unwrap();
    assert!(draws_candles(&setup.draw()), "the sample's bars as candles");
}

#[test]
fn one_undo_takes_back_a_new_window_with_its_candles() {
    let mut setup = setup("charts-undo-window");
    undo(&mut setup.host, &mut setup.windows);
    let graph = setup.host.graph();
    assert_eq!(graph.series_in_order().count(), 0, "the candles");
    assert_eq!(graph.charts().count(), 0, "the chart");
    assert!(setup.windows.keys().is_empty(), "and the window");
}

#[test]
fn an_entry_gives_a_chart_with_no_source_one_and_one_undo_takes_it_back() {
    let mut setup = setup("charts-add");
    assert_eq!(setup.shown(), None, "a new chart shows the sample");
    assert_eq!(setup.candles_on(), Some(setup.sample));
    let picked = setup.picked(entry("SYM042"), Some(1));
    setup.open(&picked).unwrap();

    let graph = setup.host.graph();
    let state = graph.chart(setup.chart).unwrap();
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        ("SYM042", "5m"),
        "the entry's symbol and the chosen timeframe"
    );
    let node = setup.shown().unwrap();
    assert_eq!(graph.owner(node), Some(Owner::Chart(setup.chart)));
    assert_eq!(graph.description(node).unwrap().kind, CATALOG_ID);
    let settings = setup.settings(node);
    assert_eq!(settings.get("symbol"), Some(&"SYM042".into()));
    assert_eq!(settings.get("minutes"), Some(&5_i64.into()));
    assert_eq!(setup.candles_on(), Some(node), "the candles draw its bars");
    assert_eq!(graph.series_in_order().count(), 1, "the same candles");
    assert!(
        graph.description(setup.sample).is_some(),
        "the sample stays for the other charts"
    );

    undo(&mut setup.host, &mut setup.windows);
    let graph = setup.host.graph();
    assert!(
        graph.description(node).is_none(),
        "one undo removes the source"
    );
    assert_eq!(setup.candles_on(), Some(setup.sample), "the sample's again");
    assert_eq!(setup.symbol(), "SAMPLE", "and the symbol");
    assert_eq!(setup.windows.keys(), [setup.key], "the window stays");
}

/// Adds a moving average of `source` to `chart`, and returns its node.
fn add_average(setup: &mut Setup, chart: ChartId, source: &str) -> NodeId {
    let defaults = your_defaults(&setup.host, MOVING_AVERAGE);
    let add = AddToChart {
        plugin: MOVING_AVERAGE,
        inputs: &Settings::new().with("source", source),
        chart,
        pane: PaneChoice::Price,
        series: LINE,
        your_defaults: defaults.as_your_defaults(),
    };
    let added = setup.windows.add_to_chart(&mut setup.host, &add);
    added.unwrap().node
}

/// The node `reader` reads, if any.
fn feeding(graph: &Graph, reader: NodeId) -> Option<NodeId> {
    let wires = graph.connections(reader);
    let mut into = wires.iter().filter(|wire| wire.to.node == reader);
    into.next().map(|wire| wire.from.node)
}

#[test]
fn a_charts_averages_follow_its_candles_to_a_new_source() {
    let mut setup = setup("charts-averages");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let average = add_average(&mut setup, chart, "close");
    // A second chart, whose average stays on the sample.
    let other = open_window(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    );
    let other = setup
        .windows
        .window(other.unwrap())
        .unwrap()
        .focus()
        .unwrap();
    let elsewhere = add_average(&mut setup, other, "close");

    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    let source = setup.shown();
    assert!(source.is_some());
    let graph = setup.host.graph();
    assert_eq!(
        feeding(graph, average),
        source,
        "it averages the new symbol"
    );
    assert_eq!(feeding(graph, elsewhere), Some(setup.sample));

    undo(&mut setup.host, &mut setup.windows);
    let graph = setup.host.graph();
    assert_eq!(feeding(graph, average), Some(setup.sample), "in one step");
}

#[test]
fn a_charts_rsi_follows_its_candles_and_keeps_its_pane() {
    let mut setup = setup("charts-rsi");
    setup.host.load_plugin(&rsi_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&oscillator_wasm()).unwrap();
    let defaults = your_defaults(&setup.host, RSI);
    let add = AddToChart {
        plugin: RSI,
        inputs: &Settings::new(),
        chart: setup.chart,
        pane: PaneChoice::New,
        series: OSCILLATOR,
        your_defaults: defaults.as_your_defaults(),
    };
    let added = setup.windows.add_to_chart(&mut setup.host, &add).unwrap();
    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    let graph = setup.host.graph();
    assert_eq!(feeding(graph, added.node), setup.shown());
    let line = graph.series(added.series[0]).unwrap();
    assert_eq!(line.placements, [added.placement]);
    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(
        feeding(setup.host.graph(), added.node),
        Some(setup.sample),
        "in one step"
    );
}

/// Adds an average that reads the column of the average `first`, and returns its node.
fn add_average_of(setup: &mut Setup, chart: ChartId, first: NodeId) -> NodeId {
    let second = add_average(setup, chart, "ma");
    let graph = setup.host.graph_mut();
    let _before = graph.disconnect(second.input(0));
    graph.connect(first.output(0), second.input(0)).unwrap();
    second
}

#[test]
fn an_average_of_an_average_stays_on_it_when_the_symbol_changes() {
    let mut setup = setup("charts-averages-nested");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let first = add_average(&mut setup, chart, "close");
    let second = add_average_of(&mut setup, chart, first);

    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    let graph = setup.host.graph();
    assert_eq!(feeding(graph, first), setup.shown());
    assert_eq!(feeding(graph, second), Some(first), "not the bars");

    feed_readers(&mut setup.host, chart, None);
    assert_eq!(feeding(setup.host.graph(), second), Some(first));
}

#[test]
fn an_averages_line_isnt_the_charts_candles() {
    let mut setup = setup("charts-averages-alone");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let _average = add_average(&mut setup, chart, "close");
    let (candles, _) = candles_of(setup.host.graph(), chart).unwrap();
    setup.host.graph_mut().remove_series(candles).unwrap();
    assert_eq!(candles_of(setup.host.graph(), chart), None);
}

/// The sources that `chart`'s candles, its volume if it has any, and `average` read.
fn sources_read(graph: &Graph, chart: ChartId, average: NodeId) -> [Option<NodeId>; 3] {
    let read = |series: Option<(_, &Series)>| Some(series?.1.inputs.first()?.node);
    [
        read(candles_of(graph, chart)),
        read(volume_of(graph, chart)),
        feeding(graph, average),
    ]
}

#[test]
fn a_symbol_moves_candles_volume_and_averages_on_linked_and_split_charts_in_one_step() {
    let mut setup = setup_with_volume("charts-volume-averages");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let (key, chart, sample) = (setup.key, setup.chart, setup.sample);
    let Setup {
        host,
        windows,
        bars,
        ..
    } = &mut setup;
    let linked_key = open_window(host, windows, bars, sample).unwrap();
    let linked = windows.window(linked_key).unwrap().focus().unwrap();
    // As the shell splits a chart: a chart of one pane, which gets candles and no volume.
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: SAMPLE_SYMBOL.into(),
        timeframe: String::new(),
    };
    let layout = new.chart.clone();
    let beside = Beside {
        next_to: chart,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let split = windows.split(host, key, beside, new).unwrap();
    show_bars(host.graph_mut(), bars, split, &layout, sample).unwrap();
    for (key, chart) in [(key, chart), (linked_key, linked), (key, split)] {
        let group = Some(LinkGroup(1));
        windows.set_link_group(host, key, chart, group).unwrap();
    }
    let charts = [(chart, true), (linked, true), (split, false)];
    let charts =
        charts.map(|(chart, volume)| (chart, volume, add_average(&mut setup, chart, "close")));
    let all_read = |setup: &Setup, source: &dyn Fn(ChartId) -> Option<NodeId>| {
        for (chart, volume, average) in charts {
            let source = source(chart);
            assert!(source.is_some(), "{chart} has a source");
            assert_eq!(
                sources_read(setup.host.graph(), chart, average),
                [source, source.filter(|_| volume), source],
                "{chart}"
            );
        }
    };
    all_read(&setup, &|_| Some(sample));

    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    let graph = setup.host.graph();
    let owned = charts.map(|(chart, ..)| (chart, source_of(graph, chart)));
    all_read(&setup, &|chart| {
        owned.iter().find(|(id, _)| *id == chart)?.1
    });

    undo(&mut setup.host, &mut setup.windows);
    all_read(&setup, &|_| Some(sample));
}

#[test]
fn a_line_charts_averages_follow_its_line_to_a_new_source() {
    let mut setup = setup("charts-averages-line");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let average = add_average(&mut setup, chart, "close");
    assert!(setup.host.set_chart_type(chart, LINE).unwrap());
    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    let source = setup.shown();
    assert!(source.is_some());
    assert_eq!(setup.candles_on(), source, "the line draws the new symbol");
    assert_eq!(feeding(setup.host.graph(), average), source);
    let series = setup.host.graph().series_in_order().count();
    assert_eq!(series, 2, "the line and the average, with no candles added");
}

/// How many lines of more than one point `commands`, or those they clip, hold.
fn drawn_lines(commands: &[Command]) -> usize {
    let mut lines = 0;
    for command in commands {
        if let Command::Clip { commands, .. } = command {
            lines += drawn_lines(commands);
        } else if let Command::Polyline { points, .. } = command {
            lines += usize::from(points.len() > 1);
        }
    }
    lines
}

#[test]
fn an_average_the_new_source_cant_feed_shows_nothing_until_one_can() {
    let mut setup = setup("charts-averages-unfed");
    setup.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let now = Timestamp(1_000_000_000_000_000);
    setup.host.step(now).unwrap();
    let before = drawn_lines(&setup.draw_with_problems());
    let average = add_average(&mut setup, chart, "volume");
    setup.host.step(now).unwrap();
    assert_eq!(
        drawn_lines(&setup.draw_with_problems()),
        before + 1,
        "the average"
    );

    // The test catalog's rows have a close and no volume.
    let picked = setup.picked(entry("SYM042"), None);
    setup.open(&picked).unwrap();
    setup.host.step(now).unwrap();
    assert_eq!(setup.candles_on(), setup.shown(), "the symbol still opens");
    assert_eq!(feeding(setup.host.graph(), average), None);
    assert_eq!(
        drawn_lines(&setup.draw_with_problems()),
        before,
        "no old symbol's values"
    );

    // Its candles draw a source with volume again, as when the user switches back.
    let sample = setup.sample.output(0);
    let (id, candles) = candles_of(setup.host.graph(), chart).unwrap();
    let candles = Series {
        inputs: vec![sample],
        ..candles.clone()
    };
    setup.host.graph_mut().set_series(id, candles).unwrap();
    feed_readers(&mut setup.host, chart, None);
    setup.host.step(now).unwrap();
    assert_eq!(feeding(setup.host.graph(), average), Some(setup.sample));
    assert_eq!(
        drawn_lines(&setup.draw_with_problems()),
        before + 1,
        "it draws again"
    );
}

#[test]
fn a_new_window_of_the_sample_shows_its_symbol() {
    let setup = setup("charts-sample-symbol");
    assert_eq!(setup.symbol(), SAMPLE_SYMBOL);
}

#[test]
fn a_chart_with_no_symbol_takes_its_sources() {
    let mut setup = setup("charts-name");
    // A chart whose source no named chart draws: it opened an entry, then lost its symbol.
    let (key, orphan) = open_linked(&mut setup);
    let picked = Picked {
        window: key,
        chart: orphan,
        ..setup.picked(entry("SYM077"), None)
    };
    setup.open(&picked).unwrap();
    setup.host.set_chart_symbol(orphan, String::new()).unwrap();
    setup.open(&setup.picked(entry("SYM042"), None)).unwrap();
    let node = setup.shown().unwrap();
    // Two charts with no symbol, as a split makes: one drawing the entry's source, one the
    // sample's, and a third with no candles.
    let (_, split) = open_linked(&mut setup);
    let (_, sampled) = open_linked(&mut setup);
    let (_, bare) = open_linked(&mut setup);
    let layout = workspace::new_chart();
    let graph = setup.host.graph_mut();
    show_bars(graph, &setup.bars, split, &layout, node).unwrap();
    show_bars(graph, &setup.bars, sampled, &layout, setup.sample).unwrap();
    let picked = crate::test_support::SECOND_CATALOG_ID;
    assert_eq!(super::follower_plugin(graph, split, picked), CATALOG_ID);
    assert_eq!(super::follower_plugin(graph, sampled, picked), picked);
    assert_eq!(super::follower_plugin(graph, bare, picked), picked);
    let symbol = |setup: &Setup, chart| setup.host.graph().chart(chart).unwrap().symbol.clone();

    assert_eq!(
        name_charts(&mut setup.host, &[sampled]),
        Ok(1),
        "only the chart given"
    );
    let named = setup.host.graph().chart(sampled).unwrap();
    assert_eq!(named.timeframe, "1h", "the sample's");
    assert_eq!(
        symbol(&setup, sampled),
        SAMPLE_SYMBOL,
        "the sample's symbol"
    );
    assert_eq!(symbol(&setup, split), "", "not given, so not named");

    let all = [setup.chart, orphan, split, sampled, bare];
    assert_eq!(
        name_charts(&mut setup.host, &all),
        Ok(1),
        "only the unnamed"
    );
    assert_eq!(
        symbol(&setup, split),
        "SYM042",
        "the symbol of its source's chart"
    );
    assert_eq!(symbol(&setup, bare), "", "no candles, no symbol");
    assert_eq!(
        symbol(&setup, orphan),
        "",
        "no named chart draws its source, so it takes no other chart's symbol"
    );
}

#[test]
fn a_second_entry_loads_in_the_source_the_first_added() {
    let mut setup = setup("charts-again");
    setup.open(&setup.picked(entry("SYM001"), None)).unwrap();
    let node = setup.shown().unwrap();
    assert_eq!(
        setup.settings(node).get("minutes"),
        Some(&1_i64.into()),
        "no choice takes the first timeframe"
    );
    setup.open(&setup.picked(entry("SYM002"), Some(1))).unwrap();
    assert_eq!(setup.shown(), Some(node), "the same node");
    assert_eq!(setup.candles_on(), Some(node));
    assert_eq!(setup.settings(node).get("symbol"), Some(&"SYM002".into()));
    assert_eq!(setup.symbol(), "SYM002");

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(
        setup.settings(node).get("symbol"),
        Some(&"SYM001".into()),
        "one undo takes back the second entry only"
    );
    assert_eq!(setup.symbol(), "SYM001");
    assert_eq!(setup.candles_on(), Some(node));
}

/// Opens BTC/USD on the chart as the Kraken catalog lists it, and returns its source.
fn open_kraken(setup: &mut Setup) -> NodeId {
    let grants = [
        Permission::Net(KRAKEN_HOSTS.iter().map(|&host| host.into()).collect()),
        Permission::Storage,
    ];
    setup.host.load_plugin(&kraken_wasm(), &grants).unwrap();
    let entry = Entry {
        id: "BTC/USD".into(),
        title: "BTC/USD".into(),
        detail: "Kraken spot".into(),
        kind: EntryKind::Symbol("BTC/USD".into()),
        settings: Settings::new().with("pair", "BTC/USD"),
        timeframes: Vec::new(),
    };
    let picked = Picked {
        plugin: KRAKEN_SOURCE.into(),
        ..setup.picked(entry, None)
    };
    setup.open(&picked).unwrap();
    setup.shown().unwrap()
}

#[test]
fn a_kraken_entry_puts_the_charts_candles_on_a_kraken_source() {
    let mut setup = setup("charts-kraken");
    let node = open_kraken(&mut setup);
    let graph = setup.host.graph();
    assert_eq!(graph.description(node).unwrap().kind, KRAKEN_SOURCE);
    assert_eq!(setup.candles_on(), Some(node), "its candles");
    assert_eq!(setup.symbol(), "BTC/USD");
}

/// What each series and each node with an input reads, by its kind.
fn what_is_read(graph: &Graph) -> Vec<(String, OutputPort)> {
    let series = graph.series_in_order().flat_map(|(_, series)| {
        series
            .inputs
            .iter()
            .map(|&from| (series.kind.clone(), from))
    });
    let nodes = graph.descriptions().flat_map(|(node, description)| {
        let wires = graph.connections(node).into_iter();
        wires
            .filter(move |wire| wire.to.node == node)
            .map(|wire| (description.kind.clone(), wire.from))
    });
    series.chain(nodes).collect()
}

#[test]
fn krakens_market_terms_are_an_output_that_no_chart_reads() {
    let folder = empty_folder("charts-kraken-terms");
    let mut host = host_with_catalog(&folder);
    host.load_series_plugin(&volume_wasm()).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    let mut setup = setup_on(host, &folder, bars_with_volume());
    // One that moves to Kraken with its chart, and one that is added there.
    let chart = setup.chart;
    let moved = add_average(&mut setup, chart, "close");
    let node = open_kraken(&mut setup);
    let added = add_average(&mut setup, chart, "volume");

    let bars = node.output(0);
    let check = |graph: &Graph| {
        assert!(graph.output_schema(node.output(1)).is_some(), "the terms");
        assert_eq!(bars_port(graph, node), bars);
        assert_eq!(bars_of(graph, chart), Some(bars));
        assert_eq!(sources(graph).iter().filter(|&&it| it == node).count(), 1);
        let mut read = what_is_read(graph);
        read.retain(|(_, from)| from.node == node);
        read.sort();
        let kinds = [CANDLES, VOLUME, MOVING_AVERAGE, MOVING_AVERAGE];
        assert_eq!(read, kinds.map(|kind| (kind.to_owned(), bars)));
        let offered = graph.output_schema(bars).unwrap().columns.iter();
        let offered: Vec<_> = offered.map(|column| column.name.as_str()).collect();
        assert_eq!(offered, ["time", "open", "high", "low", "close", "volume"]);
    };
    check(setup.host.graph());
    for average in [moved, added] {
        assert_eq!(feeding(setup.host.graph(), average), Some(node));
    }

    // Opened again it reads the same.
    let saved = folder.join("workspace");
    let windows = setup.windows.saved();
    setup.host.save_workspace(&saved, &windows).unwrap();
    setup.host.open_workspace(&saved).unwrap();
    check(setup.host.graph());
}

#[test]
fn an_entry_that_fails_leaves_the_graph_as_it_was() {
    let mut setup = setup("charts-invalid");
    let revision = setup.host.graph().revision();
    let mut bad = entry("SYM000");
    bad.settings = bad.settings.with("colour", "red");
    let error = setup.open(&setup.picked(bad, None)).unwrap_err();
    assert!(
        matches!(error, NotOpened::Entry(EntryError::Invalid(_))),
        "{error:?}"
    );
    assert_eq!(error.label(), "Invalid entry");
    assert_eq!(setup.host.graph().revision(), revision, "no edit");
    assert_eq!(setup.candles_on(), Some(setup.sample));
}

#[test]
fn a_closed_chart_opens_nothing() {
    let mut setup = setup("charts-closed");
    let picked = setup.picked(entry("SYM000"), None);
    setup.windows.close(&mut setup.host, setup.key);
    let error = setup.open(&picked).unwrap_err();
    assert!(matches!(error, NotOpened::NoChart), "{error:?}");
    assert_eq!(error.label(), "Chart closed");
    assert_eq!(setup.host.graph().windows().count(), 0);
}

/// A setup whose first chart draws `SYM001`, and a split of it that isn't linked to it and draws
/// the same source.
fn setup_with_split(name: &str) -> (Setup, ChartId, NodeId) {
    let mut setup = setup(name);
    setup.open(&setup.picked(entry("SYM001"), None)).unwrap();
    let source = setup.shown().unwrap();
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: "SYM001".into(),
        timeframe: String::new(),
    };
    let layout = new.chart.clone();
    let beside = Beside {
        next_to: setup.chart,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let Setup {
        host,
        windows,
        bars,
        key,
        ..
    } = &mut setup;
    let split = windows.split(host, *key, beside, new).unwrap();
    show_bars(host.graph_mut(), bars, split, &layout, source).unwrap();
    (setup, split, source)
}

/// The node whose bars the candles of `chart` draw.
fn drawn_by(setup: &Setup, chart: ChartId) -> Option<NodeId> {
    bars_of(setup.host.graph(), chart).map(|port| port.node)
}

#[test]
fn a_split_keeps_its_symbol_and_source_when_the_other_chart_opens_an_entry() {
    let (mut setup, split, source) = setup_with_split("charts-split-open");
    setup.open(&setup.picked(entry("SYM002"), None)).unwrap();
    let opened = setup.shown().unwrap();
    assert_ne!(opened, source, "each chart has a source of its own");
    assert_eq!(setup.candles_on(), Some(opened));
    assert_eq!(setup.symbol(), "SYM002");
    let symbol = |node| setup.settings(node).get("symbol").cloned();
    assert_eq!(symbol(opened), Some("SYM002".into()));
    assert_eq!(symbol(source), Some("SYM001".into()));
    assert_eq!(drawn_by(&setup, split), Some(source));
    assert_eq!(source_of(setup.host.graph(), split), Some(source));
    assert_eq!(setup.host.graph().chart(split).unwrap().symbol, "SYM001");

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.symbol(), "SYM001", "one undo takes it back");
    assert_eq!(setup.candles_on(), Some(source));
    assert_eq!(drawn_by(&setup, split), Some(source));
}

#[test]
fn a_pick_of_what_a_chart_shows_already_leaves_its_split_and_the_history_alone() {
    let (mut setup, split, source) = setup_with_split("charts-split-same");
    let steps = setup.host.graph().undo_label().map(str::to_owned);
    assert!(!setup.open(&setup.picked(entry("SYM001"), None)).unwrap());
    assert_eq!(setup.shown(), Some(source), "no copy of the source");
    assert_eq!(setup.candles_on(), Some(source));
    assert_eq!(drawn_by(&setup, split), Some(source));
    let graph = setup.host.graph();
    assert_eq!(graph.undo_label().map(str::to_owned), steps, "no step");
    let kind = |node| graph.description(node).unwrap().kind.clone();
    let copies = sources(graph)
        .into_iter()
        .filter(|&node| kind(node) == CATALOG_ID);
    assert_eq!(copies.count(), 1, "one feed");

    let other_time = setup.picked(entry("SYM001"), Some(1));
    assert!(setup.open(&other_time).unwrap(), "another timeframe opens");
    assert_ne!(setup.shown(), Some(source));
    assert_eq!(drawn_by(&setup, split), Some(source));
}

#[test]
fn a_chart_shows_the_same_only_if_bars_symbol_and_timeframe_all_match() {
    let (setup, _, source) = setup_with_split("charts-on-show");
    let on_show = || OnShow::of(&setup.host, setup.chart);
    let shown = on_show();
    assert_eq!(shown.node, Some(source));
    let elsewhere = OnShow {
        node: Some(setup.sample),
        ..on_show()
    };
    assert!(shown.is_same(&elsewhere), "from whichever node");
    let others = [
        OnShow {
            description: None,
            ..on_show()
        },
        OnShow {
            symbol: "SYM002".into(),
            ..on_show()
        },
        OnShow {
            timeframe: "1w".into(),
            ..on_show()
        },
    ];
    for other in others {
        assert!(!shown.is_same(&other), "{other:?}");
    }
}

#[test]
fn a_split_takes_over_the_source_of_a_closed_chart() {
    let (mut setup, split, source) = setup_with_split("charts-split-close");
    let (key, chart) = (setup.key, setup.chart);
    setup
        .windows
        .close_chart(&mut setup.host, key, chart)
        .unwrap();
    assert!(setup.host.graph().chart(chart).is_none());
    assert_eq!(drawn_by(&setup, split), Some(source), "it still has prices");
    assert_eq!(source_of(setup.host.graph(), split), Some(source));

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.shown(), Some(source), "one undo gives it back");
}

#[test]
fn closing_the_window_stops_its_sources_and_one_undo_opens_it_again() {
    let mut setup = setup("charts-close");
    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    let node = setup.shown().unwrap();
    let before = setup.windows.saved();
    setup.windows.close(&mut setup.host, setup.key);
    let graph = setup.host.graph();
    assert!(graph.description(node).is_none(), "the source stops");
    assert_eq!(graph.series_in_order().count(), 0, "the candles go");
    assert!(graph.description(setup.sample).is_some());

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.windows.saved(), before, "the window, with its layout");
    assert!(setup.host.graph().description(node).is_some(), "the source");
    assert_eq!(setup.candles_on(), Some(node), "and its candles");
}

#[test]
fn charts_without_series_get_candles_in_one_step() {
    let mut setup = setup("charts-missing");
    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    let node = setup.shown().unwrap();
    let (id, _) = candles_of(setup.host.graph(), setup.chart).unwrap();
    setup.host.graph_mut().remove_series(id);
    let second = open_window(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    )
    .unwrap();
    let (second_id, _) = candles_of(
        setup.host.graph(),
        setup.windows.window(second).unwrap().focus().unwrap(),
    )
    .unwrap();
    setup.host.graph_mut().remove_series(second_id);

    let placed = place_missing_bars(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    )
    .unwrap();
    assert_eq!(placed, 2);
    assert_eq!(setup.candles_on(), Some(node), "the chart's own source");
    let second_chart = setup.windows.window(second).unwrap().focus().unwrap();
    let (_, series) = candles_of(setup.host.graph(), second_chart).unwrap();
    assert_eq!(series.inputs, [setup.sample.output(0)], "or the sample");
    let again = place_missing_bars(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    );
    assert_eq!(again, Ok(0), "each chart has its candles");

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.host.graph().series_in_order().count(), 0, "one step");
}

#[test]
fn a_new_workspaces_chart_shows_volume_at_the_foot_of_the_price_on_a_hidden_axis() {
    let mut setup = setup_with_volume("charts-volume");
    let layout = setup.windows.window(setup.key).unwrap().layout().unwrap();
    let panes = &layout.chart(setup.chart).unwrap().panes;
    let [pane] = panes.panes() else {
        panic!("the price's pane alone: {panes:?}");
    };
    let [price, foot] = pane.axes[..] else {
        panic!("the price's axis, then volume's: {pane:?}");
    };
    assert_eq!(price.side, AxisSide::Right, "the price keeps its labels");
    let new = workspace::new_chart();
    assert_eq!(
        price.margins,
        new.panes.panes()[0].axes[0].margins,
        "and a new chart's margins"
    );
    assert_eq!(foot.side, AxisSide::Hidden, "volume has no labels");

    let (_, volume) = volume_of(setup.host.graph(), setup.chart).unwrap();
    assert_eq!(volume.kind, VOLUME);
    assert_eq!(volume.owner, Some(Owner::Chart(setup.chart)));
    assert_eq!(volume.inputs, [setup.sample.output(0)]);
    assert_eq!(volume.settings_version, Some(1));
    assert_eq!(
        volume.placements,
        [Placement {
            chart: setup.chart,
            pane: pane.id,
            axis: foot.id,
        }]
    );
    let (_, candles) = candles_of(setup.host.graph(), setup.chart).unwrap();
    assert_eq!(candles.placements[0].axis, price.id, "on the price's axis");
    let kinds: Vec<&str> = setup
        .host
        .graph()
        .series_in_order()
        .map(|(_, series)| series.kind.as_str())
        .collect();
    assert_eq!(kinds, [CANDLES, VOLUME], "the readout is the candles'");

    setup.host.graph_mut().wake(setup.sample);
    setup.host.step(Timestamp(60_000_000_000)).unwrap();
    let commands = setup.draw();
    assert!(draws_candles(&commands));
    let bars = volume_bars(&commands);
    assert!(!bars.is_empty(), "volume bars");
    // The plot of the 600 pixel window ends 24 pixels from its edges.
    let top = 24.0 + 552.0 * 0.84;
    assert!(
        bars.iter().all(|bar| bar.y >= top - 0.5),
        "all in the bottom 16%: {bars:?}"
    );
    assert!(
        bars.iter().any(|bar| bar.y < top + 30.0),
        "and the tallest near its top: {bars:?}"
    );
}

#[test]
fn without_the_volume_plugin_a_new_workspaces_chart_has_the_price_pane_alone() {
    let setup = setup("charts-no-volume");
    assert_eq!(setup.volume_on(), None);
    let layout = setup.windows.window(setup.key).unwrap().layout().unwrap();
    assert_eq!(
        layout.chart(setup.chart).unwrap(),
        &workspace::new_chart(),
        "no axis for volume"
    );
}

#[test]
fn volume_follows_the_candles_to_the_source_of_an_entry_in_one_step() {
    let mut setup = setup_with_volume("charts-volume-entry");
    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    let node = setup.shown().unwrap();
    assert_eq!(setup.candles_on(), Some(node));
    assert_eq!(setup.volume_on(), Some(node));

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.candles_on(), Some(setup.sample));
    assert_eq!(setup.volume_on(), Some(setup.sample));
}

#[test]
fn volume_saved_in_a_pane_of_its_own_stays_there_when_an_entry_opens() {
    let mut setup = setup_with_volume("charts-volume-own-pane");
    let (id, volume) = volume_of(setup.host.graph(), setup.chart).unwrap();
    let own_pane = Placement {
        chart: setup.chart,
        pane: PaneId(7),
        axis: AxisId(8),
    };
    let volume = Series {
        placements: vec![own_pane],
        ..volume.clone()
    };
    setup.host.graph_mut().set_series(id, volume).unwrap();

    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    let (_, volume) = volume_of(setup.host.graph(), setup.chart).unwrap();
    assert_eq!(volume.placements, [own_pane]);
    assert_eq!(setup.volume_on(), setup.shown());
}

#[test]
fn removed_volume_stays_away_until_an_undo_brings_it_back() {
    let mut setup = setup_with_volume("charts-volume-removed");
    let (id, _) = volume_of(setup.host.graph(), setup.chart).unwrap();
    setup.host.graph_mut().remove_series(id);
    setup.open(&setup.picked(entry("SYM000"), None)).unwrap();
    assert_eq!(setup.volume_on(), None, "a new source doesn't add it");

    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.volume_on(), None, "the removal is its own step");
    undo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.volume_on(), Some(setup.sample));
}

/// A source of two bars without volume.
#[derive(Debug)]
struct Prices(Dataset);

impl Prices {
    fn new() -> Self {
        let times = vec![Timestamp(0), Timestamp(60_000_000_000)];
        let mut columns = vec![Column::new("time", ColumnValues::Timestamp(times))];
        for (name, prices) in [
            ("open", [10.0, 12.0]),
            ("high", [13.0, 14.0]),
            ("low", [9.0, 8.0]),
            ("close", [12.0, 9.0]),
        ] {
            columns.push(Column::new(name, ColumnValues::F64(prices.to_vec())));
        }
        Self(Dataset::new(columns, Some("time")).unwrap())
    }
}

impl Node for Prices {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![self.0.schema()]
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![vec![Change::Reset(self.0.clone())]])
    }
}

#[test]
fn a_source_without_volume_draws_its_candles_and_no_volume_bars() {
    let mut setup = setup_with_volume("charts-source-without-volume");
    let description = NodeDescription {
        kind: "test.prices".into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    let graph = setup.host.graph_mut();
    let node = graph.add_node(Box::new(Prices::new()), description);
    let layout = setup.windows.window(setup.key).unwrap().layout().unwrap();
    let layout = layout.chart(setup.chart).unwrap();
    show_bars(graph, &setup.bars, setup.chart, layout, node).unwrap();
    graph.wake(node);
    setup.host.step(Timestamp(60_000_000_000)).unwrap();

    setup.host.before_frame(&[setup.chart]);
    let problems = setup.host.series_mut().take_problems();
    let (volume, _) = volume_of(setup.host.graph(), setup.chart).unwrap();
    let missing = Problem::Unfit(Unfit::Input {
        input: 0,
        mismatch: SchemaMismatch::MissingColumn {
            column: "volume".into(),
        },
    });
    assert_eq!(
        problems,
        [SeriesProblem {
            series: volume,
            kind: missing,
        }],
        "the one problem the notices leave out"
    );
    let commands = setup.draw();
    assert!(draws_candles(&commands));
    assert!(volume_bars(&commands).is_empty());
}

#[test]
fn a_chart_saved_with_volume_draws_its_candles_without_the_volume_plugin() {
    let mut setup = setup_with_volume("charts-volume-unloaded");
    setup.host.unload_plugin_keeping(VOLUME).unwrap();
    setup.host.graph_mut().wake(setup.sample);
    setup.host.step(Timestamp(60_000_000_000)).unwrap();
    setup.host.before_frame(&[setup.chart]);
    let problems = setup.host.series_mut().take_problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(matches!(problems[0].kind, Problem::UnknownKind(_)));
    let commands = setup.draw();
    assert!(draws_candles(&commands));
    assert!(volume_bars(&commands).is_empty());
}

#[test]
fn volume_starts_with_the_settings_in_the_preferences() {
    let folder = empty_folder("charts-volume-preferences");
    let mut host = host_with_catalog(&folder);
    host.load_series_plugin(&volume_wasm()).unwrap();
    let schema = read_settings_schema(&volume_wasm()).unwrap().unwrap();
    let mut preferences = Preferences::empty(folder.join("preferences.toml"));
    let narrow = schema.defaults().with("bar_fraction", 0.4);
    preferences
        .set_plugin(VOLUME, &schema, narrow.clone())
        .unwrap();
    let mut bars = bars();
    bars.add_volume(&schema, &preferences).unwrap();

    let setup = setup_on(host, &folder, bars);
    let (_, volume) = volume_of(setup.host.graph(), setup.chart).unwrap();
    assert_eq!(Settings::decode(&volume.settings).unwrap(), narrow);
}

/// Sets `minutes` in your defaults for the catalog test plugin, and a rule for `SYM007`.
fn set_catalog_defaults(host: &mut Host) {
    host.set_your_defaults(
        CATALOG_ID,
        &Variant::All,
        &[("minutes", Some(5_i64.into()))],
    )
    .unwrap();
    let rule = Variant::Symbol("SYM007".into());
    host.set_your_defaults(CATALOG_ID, &rule, &[("minutes", Some(15_i64.into()))])
        .unwrap();
}

#[test]
fn your_defaults_are_only_what_the_user_set() {
    let mut setup = setup("charts-defaults");
    let unset = your_defaults(&setup.host, CATALOG_ID);
    assert_eq!(unset.values, Settings::new(), "no schema defaults");
    assert!(unset.variants.is_empty(), "no rules yet");
    set_catalog_defaults(&mut setup.host);
    let yours = your_defaults(&setup.host, CATALOG_ID);
    assert_eq!(yours.version, 1, "the schema's version");
    assert_eq!(
        yours.values,
        Settings::new().with("minutes", 5_i64),
        "the user's value only"
    );
    assert_eq!(yours.variants.len(), 1, "and the rule");
    let unknown = your_defaults(&setup.host, "no.such");
    assert_eq!(
        (unknown.version, unknown.values, unknown.variants.len()),
        (1, Settings::new(), 0),
        "no plugin, no values"
    );
}

#[test]
fn an_entry_copies_your_defaults_and_their_rules_as_the_file_holds_them() {
    let mut setup = setup("charts-defaults-copy");
    set_catalog_defaults(&mut setup.host);
    setup.open(&setup.picked(entry("SYM001"), None)).unwrap();
    assert!(
        setup.host.outdated_defaults_copies().is_empty(),
        "the copy holds no schema defaults and keeps the rule: {:?}",
        setup.host.outdated_defaults_copies()
    );
}

#[test]
fn each_error_has_a_short_label() {
    let labels = [
        NotOpened::NoChart.label(),
        NotOpened::Graph(String::new()).label(),
        NotOpened::Entry(EntryError::NoSuchTimeframe(3)).label(),
        NotOpened::Entry(EntryError::NoCatalog(String::new())).label(),
        NotOpened::Entry(EntryError::NotASource(setup("charts-labels").sample)).label(),
    ];
    assert_eq!(
        labels,
        [
            "Chart closed",
            "Couldn't open",
            "No such timeframe",
            "Source not loaded",
            "Can't replace source",
        ]
    );
    for label in labels {
        assert!(label.split(' ').count() <= 3, "{label} is a few words");
    }
}

#[test]
fn each_error_says_what_went_wrong_in_full() {
    assert_eq!(NotOpened::NoChart.to_string(), "the chart closed");
    assert_eq!(
        NotOpened::Graph("no window".into()).to_string(),
        "no window"
    );
    let entry = NotOpened::Entry(EntryError::NoSuchTimeframe(3));
    assert_eq!(entry.to_string(), "the entry has no timeframe 3");
}

/// Opens a window of a chart in link group 1, with no series, and returns its key and chart.
fn open_linked(setup: &mut Setup) -> (WindowKey, ChartId) {
    let new = NewChart {
        view: ChartView::new(),
        chart: Chart {
            link: Some(LinkGroup(1)),
            ..workspace::new_chart()
        },
        symbol: String::new(),
        timeframe: String::new(),
    };
    setup.windows.open(&mut setup.host, new).unwrap()
}

#[test]
fn a_symbol_entry_sets_the_linked_charts_symbol_in_the_same_step() {
    let mut setup = setup("charts-linked");
    let (key, chart) = open_linked(&mut setup);
    let (_, other) = open_linked(&mut setup);
    let (_, sampled) = open_linked(&mut setup);
    show_bars(
        setup.host.graph_mut(),
        &setup.bars,
        sampled,
        &workspace::new_chart(),
        setup.sample,
    )
    .unwrap();
    let picked = Picked {
        window: key,
        chart,
        ..setup.picked(entry("SYM042"), None)
    };
    setup.open(&picked).unwrap();
    let symbol = |setup: &Setup, chart| setup.host.graph().chart(chart).unwrap().symbol.clone();
    assert_eq!(symbol(&setup, chart), "SYM042");
    assert_eq!(symbol(&setup, other), "SYM042", "the linked chart follows");
    for follower in [other, sampled] {
        let source = source_of(setup.host.graph(), follower).unwrap();
        assert_eq!(setup.settings(source).str("symbol").unwrap(), "SYM042");
        let (_, candles) = candles_of(setup.host.graph(), follower).unwrap();
        assert_eq!(candles.inputs, [source.output(0)]);
    }
    assert_eq!(setup.host.graph().undo_label(), Some("Symbol changed"));
    assert_eq!(
        symbol(&setup, setup.chart),
        "SAMPLE",
        "a chart in no group doesn't"
    );
    assert!(
        candles_of(setup.host.graph(), chart).is_some(),
        "candles placed"
    );

    let mut stale = check_unmatched_symbols(&mut setup, picked);
    undo(&mut setup.host, &mut setup.windows);
    assert!(matches!(
        stale.ready(&mut setup.host, Timestamp(0)),
        Err(NotOpened::Stale)
    ));
    assert_eq!(symbol(&setup, chart), "", "one undo takes back the group");
    assert_eq!(symbol(&setup, other), "");
    assert!(candles_of(setup.host.graph(), chart).is_none());
}

/// Check that a prefix and a silent catalog leave the graph alone, then
/// return a pending selection so the caller can invalidate it with Undo.
fn check_unmatched_symbols(setup: &mut Setup, picked: Picked) -> crate::picker::linked::Lookup {
    // A different catalog must supply an exact match for the existing followers.
    // A prefix lists several symbols but none of them is the prefix itself.
    let revision = setup.host.graph().revision();
    let mut next = Picked {
        plugin: crate::test_support::SECOND_CATALOG_ID.into(),
        ..picked
    };
    for query in ["SYM", "silent"] {
        next.entry = entry(query);
        let mut lookup = crate::picker::linked::Lookup::new(&setup.host, &setup.windows, &next)
            .unwrap()
            .unwrap();
        assert!(!lookup.ready(&mut setup.host, Timestamp(0)).unwrap());
        if query == "silent" {
            assert!(
                !lookup
                    .ready(&mut setup.host, Timestamp(crate::picker::TIMEOUT - 1))
                    .unwrap()
            );
            assert!(matches!(
                lookup.ready(&mut setup.host, Timestamp(crate::picker::TIMEOUT)),
                Err(NotOpened::TimedOut)
            ));
        } else {
            // 120 partial matches, 50 to a page. Only the last page rules it out.
            assert!(!lookup.ready(&mut setup.host, Timestamp(1)).unwrap());
            assert!(matches!(
                lookup.ready(&mut setup.host, Timestamp(2)),
                Err(NotOpened::Unavailable)
            ));
        }
        assert_eq!(setup.host.graph().revision(), revision);
    }
    next.entry = entry("SYM043");
    crate::picker::linked::Lookup::new(&setup.host, &setup.windows, &next)
        .unwrap()
        .unwrap()
}

#[test]
fn a_refused_series_takes_back_every_candle_the_step_placed() {
    let mut setup = setup("charts-refused");
    let (first, _) = candles_of(setup.host.graph(), setup.chart).unwrap();
    setup.host.graph_mut().remove_series(first);
    let second = open_window(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    )
    .unwrap();
    let gone = setup.windows.window(second).unwrap().focus().unwrap();
    // The window still lays the chart out, but the graph no longer has it to own a series.
    setup.host.graph_mut().remove_chart(gone);
    let series = setup.host.graph().series_in_order().count();

    let error = place_missing_bars(
        &mut setup.host,
        &mut setup.windows,
        &setup.bars,
        setup.sample,
    )
    .unwrap_err();
    assert!(error.contains("chart"), "{error}");
    assert_eq!(
        setup.host.graph().series_in_order().count(),
        series,
        "no series stays"
    );
    assert!(
        candles_of(setup.host.graph(), setup.chart).is_none(),
        "the first chart's candles went back"
    );
    assert!(
        setup.windows.keys().contains(&setup.key),
        "its window stays"
    );
}

/// A node with the outputs it's given and no inputs, which never changes them.
#[derive(Debug)]
struct Outputs(Vec<Schema>);

impl Node for Outputs {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        self.0.clone()
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![Vec::new(); self.0.len()])
    }
}

/// A schema keyed by `key` with `columns`, each a name and a type.
fn schema(key: Option<ColumnType>, columns: &[(&str, ColumnType)]) -> Schema {
    Schema {
        columns: columns
            .iter()
            .map(|&(name, column_type)| ColumnSpec::new(name, column_type))
            .collect(),
        key,
        tags: Vec::new(),
    }
}

#[test]
fn the_candles_read_the_first_output_of_bars() {
    use ColumnType::{F64, I64, Timestamp as Time};
    let bars = [("open", F64), ("high", F64), ("low", F64), ("close", F64)];
    let mut ints = bars;
    ints[0].1 = I64;
    let outputs = vec![
        schema(Some(Time), &[("close", F64)]),
        schema(Some(Time), &ints),
        schema(None, &bars),
        schema(Some(I64), &bars),
        schema(Some(Time), &bars),
        schema(Some(Time), &bars),
    ];
    let mut graph = Graph::new();
    let description = |kind: &str| NodeDescription {
        kind: kind.into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    let node = graph.add_node(Box::new(Outputs(outputs)), description("bars"));
    assert_eq!(
        bars_port(&graph, node),
        node.output(4),
        "time-keyed f64 prices"
    );

    let closes = vec![schema(Some(Time), &[("close", F64)])];
    let other = graph.add_node(Box::new(Outputs(closes)), description("closes"));
    assert_eq!(
        bars_port(&graph, other),
        other.output(0),
        "the first if none"
    );
}

#[test]
fn a_chart_with_no_source_and_no_sample_opens_empty() {
    let mut setup = setup("no-sample");
    let (host, windows, bars) = (&mut setup.host, &mut setup.windows, &setup.bars);
    let key = open_window(host, windows, bars, None).unwrap();
    let chart = windows.window(key).unwrap().focus().unwrap();
    assert!(candles_of(host.graph(), chart).is_none());
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "");
    assert_eq!(place_missing_bars(host, windows, bars, None), Ok(0));
    assert_eq!(place_missing_bars(host, windows, bars, setup.sample), Ok(1));
}

#[test]
fn volume_gets_no_axis_once_removed_or_without_a_source() {
    let mut setup = setup_with_volume("volume-removed");
    let axes = |windows: &Windows, key| {
        let layout = windows.window(key).unwrap().layout().unwrap();
        layout.charts()[0].1.panes.panes()[0].axes.len()
    };
    assert_eq!(axes(&setup.windows, setup.key), 2);
    let (host, windows, bars) = (&mut setup.host, &mut setup.windows, &setup.bars);
    let empty = open_window(host, windows, bars, None).unwrap();
    assert_eq!(axes(windows, empty), 1, "no source to draw volume of");
    host.unload_plugin_keeping(VOLUME).unwrap();
    let removed = open_window(host, windows, bars, setup.sample).unwrap();
    assert_eq!(axes(windows, removed), 1, "nothing would use it");
}

#[test]
fn a_linked_chart_whose_source_was_removed_follows_the_pick() {
    let mut setup = setup("charts-linked-removed");
    let (key, chart) = open_linked(&mut setup);
    let (_, sampled) = open_linked(&mut setup);
    let layout = workspace::new_chart();
    let graph = setup.host.graph_mut();
    show_bars(graph, &setup.bars, sampled, &layout, setup.sample).unwrap();
    setup.host.unload_plugin_keeping(SAMPLE_SOURCE).unwrap();
    let picked = Picked {
        window: key,
        chart,
        ..setup.picked(entry("SYM042"), None)
    };
    let lookup = crate::picker::linked::Lookup::new(&setup.host, &setup.windows, &picked);
    assert!(lookup.unwrap().is_none(), "no other catalog to ask");
    setup.open(&picked).unwrap();
    let source = source_of(setup.host.graph(), sampled).unwrap();
    assert_eq!(setup.settings(source).str("symbol").unwrap(), "SYM042");
}

#[test]
fn a_price_line_whose_source_was_removed_moves_to_the_picked_one() {
    let mut setup = setup("charts-line-removed");
    setup.host.load_series_plugin(&line_wasm()).unwrap();
    let chart = setup.chart;
    let line = format!("{}{LINE}", achart_desktop::CHART_TYPE_COMMAND);
    let changed = setup.host.run_chart_type_command(chart, &line);
    assert!(changed.unwrap().unwrap());
    setup.host.unload_plugin_keeping(SAMPLE_SOURCE).unwrap();
    setup.open(&setup.picked(entry("SYM007"), None)).unwrap();
    let source = setup.shown().unwrap();
    let graph = setup.host.graph();
    let series: Vec<_> = graph.series_in_order().map(|(_, series)| series).collect();
    assert_eq!(series.len(), 1, "no second price series");
    assert_eq!(series[0].kind, LINE);
    assert_eq!(series[0].inputs, [source.output(0)]);
}
