//! Tests of the paper accounts with the real broker. Their source is the sample's module under
//! another id, which makes up its prices without a network.

use std::path::Path;

use achart_core::{
    Change, Column, ColumnValues, Context, Dataset, Input, Node, NodeDescription, NodeError,
    StrValues, Timestamp,
};
use achart_desktop::{Dialogs, HandOrder, HandOrderState, NewOrder};

use super::*;
use crate::bundled::KRAKEN_SOURCE;
use crate::charts::{Bars, open_window, show_bars, sources};
use crate::in_use::Access;
use crate::test_support::{
    FEED_ID, Outputs, add_kraken, add_plugin_node, bars, empty_folder, feed_wasm,
    hand_empty_preferences, host_with_sample, kraken_wasm, load_paper, schema,
};
use crate::workspace::{self, Location};

mod changes;
mod claim;
mod strategy;

const MILLISECOND: i64 = 1_000_000;
const MINUTE: i64 = 60_000_000_000;
/// A whole hour.
const START: i64 = 1_766_592_000_000_000_000;

/// A workspace with one chart of made-up prices that have a symbol.
struct Setup {
    host: Host,
    windows: achart_desktop::Windows,
    chart: ChartId,
    bars: Bars,
    now: i64,
}

fn host(folder: &Path) -> Host {
    let mut host = host_with_sample(folder);
    hand_empty_preferences(&mut host, folder);
    host.load_plugin(&feed_wasm(), &[]).unwrap();
    let table = crate::bundled::table();
    let kraken = table.iter().find(|plugin| plugin.id == KRAKEN_SOURCE);
    load_paper(&mut host);
    host.load_plugin(&kraken_wasm(), &kraken.unwrap().grants)
        .unwrap();
    host
}

impl Setup {
    fn new(name: &str) -> Self {
        let folder = empty_folder(name);
        let mut host = host(&folder);
        let mut windows = workspace::new_windows(&host);
        let bars = bars();
        let sample = add_plugin_node(&mut host, SAMPLE_SOURCE);
        let window = open_window(&mut host, &mut windows, &bars, sample).unwrap();
        let chart = windows.window(window).unwrap().focus().unwrap();
        let mut setup = Self {
            host,
            windows,
            chart,
            bars,
            now: START,
        };
        setup.show(FEED_ID, "ONE");
        setup
    }

    /// Puts the chart on a new source of `plugin`, under the name `symbol`.
    fn show(&mut self, plugin: &str, symbol: &str) -> NodeId {
        let source = add_plugin_node(&mut self.host, plugin);
        let layout = workspace::new_chart();
        let graph = self.host.graph_mut();
        show_bars(graph, &self.bars, self.chart, &layout, source).unwrap();
        self.host
            .set_chart_symbol(self.chart, symbol.into())
            .unwrap();
        source
    }

    fn set_up(&mut self) -> NodeId {
        set_up(&mut self.host, self.chart).unwrap().unwrap()
    }

    fn step(&mut self) {
        self.now += MINUTE;
        step(&mut self.host, self.now);
    }
}

fn step(host: &mut Host, now: i64) {
    for source in sources(host.graph()) {
        host.graph_mut().wake(source);
    }
    host.step(Timestamp(now)).unwrap();
    // The host's answers to a claim or a save come in a step of their own, long before the next price.
    for answered in 1..=2 {
        host.step(Timestamp(now + answered * MILLISECOND)).unwrap();
    }
}

/// The node that feeds the input at `place` of `broker`.
fn feeding(host: &Host, broker: NodeId, place: usize) -> Option<OutputPort> {
    let wires = host.graph().connections(broker);
    let wire = wires.iter().find(|wire| wire.to == broker.input(place));
    wire.map(|wire| wire.from)
}

fn settings(host: &Host, node: NodeId) -> Settings {
    Settings::decode(&host.graph().description(node).unwrap().settings).unwrap()
}

#[test]
fn a_broker_has_a_source_of_its_own_in_bars_of_15_minutes() {
    let mut setup = Setup::new("broker-own-source");
    let shown = charts::bars_of(setup.host.graph(), setup.chart).unwrap();
    let layer = settings(&setup.host, shown.node).with("start", 250.0);
    let encoded = layer.encode().unwrap();
    let mut description = setup.host.graph().description(shown.node).unwrap().clone();
    description.settings = encoded;
    setup.host.replace(shown.node, description).unwrap();

    let broker = setup.set_up();
    let (host, graph) = (&setup.host, setup.host.graph());
    let own = feeding(host, broker, BARS_INPUT).unwrap();
    assert_ne!(own.node, shown.node);
    assert_eq!(graph.owner(own.node), Some(Owner::Node(broker)));
    assert_eq!(graph.description(own.node).unwrap().kind, FEED_ID);
    let copied = settings(host, own.node);
    assert_eq!(copied.str("interval"), Ok("15m"));
    assert_eq!(copied.f64("start"), Ok(250.0), "the rest is as the chart's");
    assert_eq!(settings(host, shown.node).str("interval"), Ok("1h"));
    // This source says nothing of its market.
    assert_eq!(feeding(host, broker, TERMS_INPUT), None);
    let account = settings(host, broker);
    assert_eq!(account.str(setting::MARKET), Ok("test.feed:ONE"));
    assert_eq!(account.str(setting::ACCOUNT), Ok("paper:test.feed:ONE"));
    assert_eq!(account.bool(setting::MARKET_TERMS), Ok(false));
    assert_eq!(account.f64("balance"), Ok(10_000.0));
}

#[test]
fn krakens_broker_reads_which_market_it_gets() {
    let mut setup = Setup::new("broker-kraken");
    setup.show(KRAKEN_SOURCE, "BTC/USD");
    let broker = setup.set_up();
    let own = feeding(&setup.host, broker, BARS_INPUT).unwrap().node;
    assert_eq!(
        feeding(&setup.host, broker, BARS_INPUT),
        Some(own.output(0))
    );
    assert_eq!(
        feeding(&setup.host, broker, TERMS_INPUT),
        Some(own.output(1))
    );
    let account = settings(&setup.host, broker);
    assert_eq!(account.str(setting::MARKET), Ok("src.kraken:BTC/USD"));
    assert_eq!(account.bool(setting::MARKET_TERMS), Ok(true));
    let own = settings(&setup.host, own);
    assert_eq!(own.str("pair"), Ok("BTC/USD"));
    assert_eq!(own.str("interval"), Ok("15m"));
}

#[test]
fn a_market_has_one_account_and_another_market_another() {
    let mut setup = Setup::new("broker-one-each");
    let one = setup.set_up();
    let revision = setup.host.graph().revision();
    assert_eq!(setup.set_up(), one);
    assert_eq!(setup.host.graph().revision(), revision, "no edit");

    setup.show(FEED_ID, "TWO");
    assert_eq!(broker_of(&setup.host, "test.feed:TWO"), None);
    let two = setup.set_up();
    assert_ne!(one, two);
    assert_eq!(brokers(&setup.host).count(), 2);
    let market = market_of(&setup.host, setup.chart).unwrap();
    assert_eq!(broker_of(&setup.host, &market), Some(two));
    setup.show(FEED_ID, "ONE");
    assert_eq!(setup.set_up(), one, "it is still there");
}

#[test]
fn one_undo_takes_back_all_of_it() {
    let mut setup = Setup::new("broker-undo");
    let nodes = |host: &Host| host.graph().descriptions().count();
    let before = nodes(&setup.host);
    setup.set_up();
    assert_eq!(nodes(&setup.host), before + 3, "the host's own node too");
    assert_eq!(setup.host.graph().undo_label(), Some("Paper account"));
    crate::test_support::undo(&mut setup.host, &mut setup.windows);
    assert_eq!(nodes(&setup.host), before);
}

#[test]
fn a_chart_of_the_sample_or_without_a_symbol_has_no_market() {
    let mut setup = Setup::new("broker-no-market");
    let before = setup.host.graph().descriptions().count();
    setup.show(SAMPLE_SOURCE, "SAMPLE");
    assert_eq!(set_up(&mut setup.host, setup.chart), Ok(None));
    setup.show(FEED_ID, "");
    assert_eq!(set_up(&mut setup.host, setup.chart), Ok(None));
    let added = setup.host.graph().descriptions().count() - before;
    assert_eq!(added, 2, "only the two sources of this test");
}

/// The host keeps only so much of a node's settings, and drops the rest without a word.
#[test]
fn a_market_whose_name_a_panel_cant_show_gets_no_account() {
    for name in [&"T".repeat(70_000), "ONE\nconnected", "ONE\tUSD"] {
        let mut setup = Setup::new("broker-odd-name");
        setup.show(FEED_ID, name);
        let added = set_up(&mut setup.host, setup.chart);
        assert!(matches!(added, Err(NoAccount::Failed(_))), "{added:?}");
    }
}

#[test]
fn the_nearest_timeframe_is_the_shorter_of_two_as_near() {
    let field = |options: &[&str]| {
        let option = |value: &&str| achart_host::settings_schema::Choice {
            value: (*value).into(),
            label: (*value).into(),
        };
        let setup = plugin_field();
        Field {
            kind: FieldKind::Choice {
                default: options[0].into(),
                options: options.iter().map(option).collect(),
            },
            ..setup
        }
    };
    for (options, nearest) in [
        (&["1m", "15m", "1h"][..], Some("15m")),
        (&["1h", "900s", "1d"], Some("900s")),
        (&["20m", "10m"], Some("10m")),
        (&["10m", "20m"], Some("10m")),
        (&["1d", "4h", "1M"], Some("4h")),
        (&["100t", "1M", "odd"], None),
    ] {
        assert_eq!(nearest_timeframe(&field(options)), nearest, "{options:?}");
    }
}

/// Any field of a real schema, to change.
fn plugin_field() -> Field {
    let schema = achart_host::read_settings_schema(&feed_wasm()).unwrap();
    schema.unwrap().fields().next().unwrap().clone()
}

/// The newest value of `column` in the broker's positions.
fn standing(host: &Host, broker: NodeId, column: &str) -> Option<f64> {
    let positions = host.broker_ports(broker).unwrap().positions;
    let column = host.graph().output(positions?)?.column(column)?;
    let ColumnValues::F64(values) = &column.values else {
        panic!("{column:?} has no numbers");
    };
    values.last().copied()
}

#[test]
fn the_log_says_why_a_market_got_no_account() {
    let most = format!("there are {MOST_ACCOUNTS} already");
    assert_eq!(NoAccount::TooMany.to_string(), most);
    let failed = NoAccount::Failed("no such chart".into());
    assert_eq!(failed.to_string(), "no such chart");
}

/// The way from Trade to an order that is still there after the app was closed.
#[test]
fn an_order_by_hand_fills_and_the_position_is_there_after_a_restart() {
    let folder = empty_folder("broker-restart");
    let mut setup = Setup::new("broker-restart-first");
    let broker = setup.set_up();
    for _ in 0..4 {
        setup.step();
    }
    assert_eq!(standing(&setup.host, broker, "cash"), Some(10_000.0));
    let order = HandOrder::Place(NewOrder::market(2.0));
    let request = setup.host.order_by_hand(broker, order).unwrap();
    // The source has a new price with each new bar.
    for _ in 0..20 {
        setup.step();
    }
    let state = setup.host.hand_order_state(request);
    assert!(
        matches!(state, Some(HandOrderState::Answered(_))),
        "{state:?}"
    );
    assert_eq!(standing(&setup.host, broker, "position"), Some(2.0));
    let cash = standing(&setup.host, broker, "cash").unwrap();
    assert!(cash < 10_000.0, "{cash}");
    setup
        .host
        .save_workspace(&folder, &setup.windows.saved())
        .unwrap();

    let mut now = setup.now;
    // Its account is its own as long as it runs.
    drop(setup);
    let mut again = host(&folder);
    again.open_workspace(&folder).unwrap();
    assert_eq!(connect_all(&mut again), 0, "it is connected");
    assert_eq!(brokers(&again).collect::<Vec<_>>(), [broker]);
    for _ in 0..4 {
        now += MINUTE;
        step(&mut again, now);
    }
    assert_eq!(standing(&again, broker, "position"), Some(2.0));
    assert_eq!(standing(&again, broker, "cash"), Some(cash));
}

#[test]
fn a_broker_of_an_older_workspace_gets_orders_by_hand_once() {
    let mut setup = Setup::new("broker-older");
    let broker = add_plugin_node(&mut setup.host, PAPER_BROKER);
    let bars = charts::bars_of(setup.host.graph(), setup.chart).unwrap();
    let graph = setup.host.graph_mut();
    graph.connect(bars, broker.input(BARS_INPUT)).unwrap();
    let hand_orders = 2;
    assert_eq!(feeding(&setup.host, broker, hand_orders), None);
    assert_eq!(connect_all(&mut setup.host), 1);
    assert!(feeding(&setup.host, broker, hand_orders).is_some());
    assert_eq!(connect_all(&mut setup.host), 0);
}

/// An account belongs to the market that this output names, so nothing like it may count.
#[test]
fn only_an_output_with_the_market_and_its_currency_as_texts_names_a_market() {
    let named = |columns: &[(&str, ColumnType)]| schema(None, columns);
    let place = |outputs: Vec<Schema>| {
        let mut graph = Graph::with_seed(1);
        let description = NodeDescription {
            kind: "test".into(),
            settings: Vec::new(),
            settings_version: 1,
        };
        let source = graph.add_node(Box::new(Outputs(outputs)), description);
        market_port(&graph, source).map(|port| {
            assert_eq!(port.node, source);
            port.port
        })
    };
    let (text, number) = (ColumnType::Str, ColumnType::F64);
    let right = || named(&[("price", number), (MARKET, text), (CURRENCY, text)]);
    assert_eq!(place(vec![right()]), Some(0));
    for wrong in [
        named(&[(MARKET, number), (CURRENCY, text)]),
        named(&[(MARKET, text), (CURRENCY, number)]),
        named(&[(MARKET, text)]),
        named(&[(CURRENCY, text)]),
        named(&[("name", text), (CURRENCY, text)]),
        named(&[(MARKET, text), ("name", text)]),
        named(&[("close", number)]),
    ] {
        assert_eq!(place(vec![wrong.clone()]), None, "{wrong:?}");
        assert_eq!(place(vec![wrong, right()]), Some(1));
    }
}

/// A source whose bars say nothing of their market, which it names in its second output.
#[derive(Debug)]
struct Named(&'static str);

impl Node for Named {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        let text = ColumnType::Str;
        let time = Some(ColumnType::Timestamp);
        let prices = ["open", "high", "low", "close"].map(|name| (name, ColumnType::F64));
        let bars = [&[("time", ColumnType::Timestamp)][..], &prices].concat();
        let named = [
            ("time", ColumnType::Timestamp),
            (MARKET, text),
            (CURRENCY, text),
        ];
        vec![schema(time, &bars), schema(time, &named)]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let text = |name: &str, text: &str| {
            let text = StrValues::from_strs([text]).unwrap();
            Column::new(name, ColumnValues::Str(text))
        };
        let columns = vec![
            Column::new("time", ColumnValues::Timestamp(vec![context.now()])),
            text(MARKET, self.0),
            text(CURRENCY, "USD"),
        ];
        let row = Dataset::new(columns, Some("time")).unwrap();
        Ok(vec![Vec::new(), vec![Change::Reset(row)]])
    }
}

/// The account of a market is found by this name, so what the source says goes before the chart's.
#[test]
fn a_market_has_the_name_that_its_source_gives() {
    let mut setup = Setup::new("broker-named");
    let description = NodeDescription {
        kind: FEED_ID.into(),
        settings: Settings::new().encode().unwrap(),
        settings_version: 1,
    };
    let node = Box::new(Named("exchange:ONE/USD"));
    let source = setup.host.graph_mut().add_node(node, description);
    let layout = workspace::new_chart();
    let graph = setup.host.graph_mut();
    show_bars(graph, &setup.bars, setup.chart, &layout, source).unwrap();
    let market = |setup: &Setup| market_of(&setup.host, setup.chart);
    assert_eq!(market(&setup).as_deref(), Some("test.feed:ONE"));
    setup.step();
    assert_eq!(market(&setup).as_deref(), Some("exchange:ONE/USD"));
}

/// Such a workspace is saved with the wire, though the user changed nothing.
#[test]
fn an_older_workspace_counts_as_changed_once_its_broker_takes_orders_by_hand() {
    for had_the_wire in [true, false] {
        let folder = empty_folder("broker-older-saved");
        let mut setup = Setup::new("broker-older-first");
        let broker = setup.set_up();
        let hand_orders = 2;
        if !had_the_wire {
            let from = feeding(&setup.host, broker, hand_orders).unwrap().node;
            assert!(setup.host.graph_mut().remove(from));
        }
        assert_eq!(
            feeding(&setup.host, broker, hand_orders).is_some(),
            had_the_wire
        );
        let saved = setup.windows.saved();
        setup.host.save_workspace(&folder, &saved).unwrap();
        drop(setup);

        let mut host = host(&folder);
        let started = workspace::open(&mut host, &folder, Access::Free, Location::Named).unwrap();
        assert!(started.as_saved);
        let opened = crate::open_windows(&mut host, &started, &bars(), &mut Dialogs::new());
        assert_eq!(opened.unwrap().1, had_the_wire);
        let broker = brokers(&host).next().unwrap();
        assert!(feeding(&host, broker, hand_orders).is_some());
    }
}

/// Kraken's node names its market as the app does while the node hasn't run.
#[test]
fn a_source_that_has_not_run_goes_by_the_charts_symbol() {
    let mut setup = Setup::new("broker-market-name");
    let kraken = add_kraken(&mut setup.host);
    assert!(market_port(setup.host.graph(), kraken).is_some());
    setup.show(KRAKEN_SOURCE, "ETH/USD");
    let market = market_of(&setup.host, setup.chart);
    assert_eq!(market.as_deref(), Some("src.kraken:ETH/USD"));
}
