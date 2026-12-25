//! What an account goes through while its chart shows something else: other bars, another market, or
//! nothing at all. Its orders, its broker and the source of its prices stay as they are.

use achart_core::{SeriesId, Setting, WindowId};
use achart_desktop::{ConnectionState, OrderName, TimeframeOutcome, WindowKey};
use achart_host::catalog::{Entry, EntryKind};

use super::*;
use crate::charts::Picked;
use crate::test_support::{BROKEN_CATALOG_ID, broken_catalog_wasm, redo, undo};

const QUARTER: i64 = 15 * MINUTE;

/// An order that rests: its name, how much of it is left, its limit and its stop.
type Resting = (i64, i64, f64, Option<f64>, Option<f64>);

/// All that a change of the chart must leave alone.
#[derive(Debug, PartialEq)]
struct Kept {
    broker: Settings,
    source: Settings,
    wires: Vec<(OutputPort, usize)>,
    resting: Vec<Resting>,
    position: Option<f64>,
    cash: Option<f64>,
}

/// A workspace whose chart can open symbols of the sample's module under [`BROKEN_CATALOG_ID`]. Nothing
/// asks that catalog itself, which the module lacks.
fn markets(name: &str) -> Setup {
    let mut setup = Setup::new(name);
    setup.host.load_plugin(&broken_catalog_wasm(), &[]).unwrap();
    setup
}

impl Setup {
    /// Opens `symbol` on the chart as the user does, with the feed's prices from `start` on.
    fn open(&mut self, symbol: &str, start: f64) {
        let entry = Entry {
            id: symbol.into(),
            title: symbol.into(),
            detail: String::new(),
            kind: EntryKind::Symbol(symbol.into()),
            settings: Settings::new().with("start", start),
            timeframes: Vec::new(),
        };
        let picked = Picked {
            plugin: BROKEN_CATALOG_ID.into(),
            entry,
            timeframe: None,
            window: self.window(),
            chart: self.chart,
        };
        let (host, windows) = (&mut self.host, &mut self.windows);
        let opened = charts::open(host, windows, &self.bars, &picked, &[]);
        assert!(opened.unwrap());
    }

    fn window(&self) -> WindowKey {
        self.windows.keys()[0]
    }

    /// Loads bars of `timeframe` on the chart as its button does.
    fn load(&mut self, timeframe: &str) {
        let (key, chart) = (self.window(), self.chart);
        let set = self
            .windows
            .set_timeframe(&mut self.host, key, chart, timeframe);
        assert!(
            matches!(set, Ok(TimeframeOutcome::Loaded { .. })),
            "{set:?}"
        );
        let shown = charts::source_timeframe(&self.host, chart);
        assert_eq!(shown.as_deref(), Some(timeframe));
    }

    /// Lets a quarter of an hour pass `times` times, each with a new price.
    fn quarters(&mut self, times: usize) {
        for _ in 0..times {
            self.now += QUARTER;
            step(&mut self.host, self.now);
        }
    }

    fn source(&self, broker: NodeId) -> NodeId {
        feeding(&self.host, broker, BARS_INPUT).unwrap().node
    }

    /// The last price that `broker` got.
    fn price(&self, broker: NodeId) -> f64 {
        let bars = feeding(&self.host, broker, BARS_INPUT).unwrap();
        *numbers(&self.host, bars, "close").last().unwrap()
    }

    fn order(&mut self, broker: NodeId, order: NewOrder) {
        let order = NewOrder {
            until: Some(NewOrder::UNTIL_CANCELLED),
            ..order
        };
        let request = self.host.order_by_hand(broker, HandOrder::Place(order));
        let request = request.unwrap();
        self.quarters(6);
        let state = self.host.hand_order_state(request);
        let is_known = matches!(state, Some(HandOrderState::Answered(OrderName { .. })));
        assert!(is_known, "{state:?}");
    }

    /// Gives the chart's market an account that holds 2, with a limit and a stop at rest that no price
    /// gets near.
    fn with_orders(&mut self) -> NodeId {
        let broker = self.set_up();
        self.quarters(4);
        self.order(broker, NewOrder::market(2.0));
        assert_eq!(standing(&self.host, broker, "position"), Some(2.0));
        let far = self.price(broker) / 100.0;
        let limit = Some(far);
        self.order(
            broker,
            NewOrder {
                limit,
                ..NewOrder::market(1.0)
            },
        );
        self.stop(broker, -1.0, far);
        assert_eq!(self.resting(broker).len(), 2);
        broker
    }

    /// Trades `quantity` once the price is at `stop`.
    fn stop(&mut self, broker: NodeId, quantity: f64, stop: f64) {
        let stop = Some(stop);
        self.order(
            broker,
            NewOrder {
                stop,
                ..NewOrder::market(quantity)
            },
        );
    }

    /// Puts a stop at either side of the price, so it comes to one of them, but not yet.
    fn stops_on_both_sides(&mut self, broker: NodeId) {
        let price = self.price(broker);
        self.stop(broker, -1.0, price * 0.95);
        self.stop(broker, 1.0, price * 1.05);
        assert_eq!(self.resting(broker).len(), 4, "with those of before");
    }

    fn resting(&self, broker: NodeId) -> Vec<Resting> {
        let port = self.host.broker_ports(broker).unwrap().open_orders;
        let column = |name: &str| numbers(&self.host, port, name);
        let count = column("remaining").len();
        let maybe = |name: &str, row: usize| Some(column(name)[row]).filter(|it| it.is_finite());
        let (times, ids) = (
            whole(&self.host, port, "time"),
            whole(&self.host, port, "id"),
        );
        let order = |row| {
            let left = column("remaining")[row];
            (
                times[row],
                ids[row],
                left,
                maybe("limit", row),
                maybe("stop", row),
            )
        };
        (0..count).map(order).collect()
    }

    fn kept(&self, broker: NodeId) -> Kept {
        self.no_chart_draws_an_accounts_source();
        let wires = self.host.graph().connections(broker);
        let into = wires.iter().filter(|wire| wire.to.node == broker);
        Kept {
            broker: settings(&self.host, broker),
            source: settings(&self.host, self.source(broker)),
            wires: into.map(|wire| (wire.from, wire.to.port)).collect(),
            resting: self.resting(broker),
            position: standing(&self.host, broker, "position"),
            cash: standing(&self.host, broker, "cash"),
        }
    }

    /// Neither the broker nor its source starts over in the next step, which would drop what they know.
    fn runs_on(&self, broker: NodeId) {
        for node in [broker, self.source(broker)] {
            assert_eq!(self.host.graph().will_start_over(node), Some(false));
        }
    }

    /// If one did, a change of that chart would change the prices of the account.
    fn no_chart_draws_an_accounts_source(&self) {
        let graph = self.host.graph();
        let own: Vec<_> = brokers(&self.host).map(|it| self.source(it)).collect();
        assert!(!own.is_empty());
        for (_, series) in graph.series_in_order() {
            assert!(series.inputs.iter().all(|port| !own.contains(&port.node)));
        }
    }

    /// Lets time pass until `broker` filled one of the [stops](Self::stops_on_both_sides), and returns
    /// what it holds then.
    fn until_a_stop_filled(&mut self, broker: NodeId) -> f64 {
        for _ in 0..400 {
            let held = standing(&self.host, broker, "position");
            if held != Some(2.0) {
                return held.unwrap();
            }
            self.quarters(1);
        }
        panic!("the price never came to a stop");
    }

    /// Saves the workspace in `folder` and opens it again as a new run of the app.
    fn restarted(mut self, folder: &str) -> Self {
        let folder = empty_folder(folder);
        let saved = self.windows.saved();
        self.host.save_workspace(&folder, &saved).unwrap();
        drop(self.host);
        let mut host = host(&folder);
        host.load_plugin(&broken_catalog_wasm(), &[]).unwrap();
        let started = workspace::open(&mut host, &folder, Access::Free, Location::Named);
        let bars = bars();
        let opened = crate::open_windows(&mut host, &started.unwrap(), &bars, &mut Dialogs::new());
        let mut again = Self {
            host,
            windows: opened.unwrap().0,
            chart: self.chart,
            bars,
            now: self.now,
        };
        again.quarters(4);
        again
    }
}

fn numbers(host: &Host, port: OutputPort, column: &str) -> Vec<f64> {
    let column = host.graph().output(port).and_then(|it| it.column(column));
    match column.map(|column| &column.values) {
        Some(ColumnValues::F64(values)) => values.clone(),
        other => panic!("no numbers: {other:?}"),
    }
}

fn whole(host: &Host, port: OutputPort, column: &str) -> Vec<i64> {
    let column = host.graph().output(port).and_then(|it| it.column(column));
    match column.map(|column| &column.values) {
        Some(ColumnValues::I64(values)) => values.clone(),
        Some(ColumnValues::Timestamp(times)) => times.iter().map(|time| time.0).collect(),
        other => panic!("no whole numbers: {other:?}"),
    }
}

/// Draws what `broker` filled behind the chart's candles.
fn show_fills(setup: &mut Setup, broker: NodeId) -> SeriesId {
    let line = crate::test_support::line_wasm();
    setup.host.load_series_plugin(&line).unwrap();
    let fills = setup.host.broker_ports(broker).unwrap().hand_fills;
    let (_, candles) = charts::candles_of(setup.host.graph(), setup.chart).unwrap();
    let schema = plugin_schema(&setup.host, crate::bundled::LINE).unwrap();
    let price = schema.defaults().with("column", "price");
    let series = achart_core::Series {
        kind: crate::bundled::LINE.into(),
        settings: price.encode().unwrap(),
        settings_version: Some(schema.version),
        inputs: vec![fills],
        ..candles.clone()
    };
    setup.host.graph_mut().add_series(series).unwrap()
}

#[test]
fn other_bars_on_the_chart_leave_the_account_alone() {
    for with_fills in [false, true] {
        let mut setup = markets("broker-timeframes");
        setup.open("ONE", 100.0);
        let broker = setup.with_orders();
        if with_fills {
            show_fills(&mut setup, broker);
            setup.quarters(1);
        }
        for timeframe in ["4h", "15m", "1h"] {
            let before = setup.kept(broker);
            setup.load(timeframe);
            assert_eq!(setup.kept(broker), before, "{timeframe}");
            setup.runs_on(broker);
            setup.quarters(2);
            assert_eq!(setup.kept(broker), before, "{timeframe}, later");
        }
    }
}

/// Goes from the market with the orders to another one with `other` and back.
fn there_and_back(setup: &mut Setup, other: impl Fn(&mut Setup)) -> NodeId {
    setup.open("ONE", 100.0);
    let one = setup.with_orders();
    let before = setup.kept(one);
    setup.open("TWO", 500.0);
    other(setup);
    assert_eq!(setup.kept(one), before);
    setup.runs_on(one);
    setup.quarters(2);
    setup.open("ONE", 100.0);
    let market = market_of(&setup.host, setup.chart).unwrap();
    assert_eq!(broker_of(&setup.host, &market), Some(one));
    assert_eq!(setup.kept(one), before);
    setup.runs_on(one);
    one
}

#[test]
fn each_market_goes_on_while_the_chart_shows_the_other() {
    let mut setup = markets("broker-two-markets");
    let one = there_and_back(&mut setup, |setup| {
        let two = setup.set_up();
        setup.quarters(4);
        let price = setup.price(two);
        assert!(price > 250.0, "{price} is of the other market");
        // Each has claimed a name of its own.
        for broker in brokers(&setup.host) {
            let state = setup.host.connection_state(broker);
            assert_eq!(state, Some(ConnectionState::Connected));
        }
    });
    setup.stops_on_both_sides(one);
    setup.open("TWO", 500.0);
    let held = setup.until_a_stop_filled(one);

    let mut again = setup.restarted("broker-two-markets-again");
    assert_eq!(brokers(&again.host).count(), 2);
    assert_eq!(standing(&again.host, one, "position"), Some(held));
    let kept = again.kept(one);
    again.open("ONE", 100.0);
    assert_eq!(again.kept(one), kept);
    again.runs_on(one);
}

#[test]
fn a_market_without_an_account_gets_none_by_itself() {
    let mut setup = markets("broker-no-second");
    let without = |setup: &mut Setup| {
        setup.quarters(2);
        let market = market_of(&setup.host, setup.chart).unwrap();
        assert_eq!(broker_of(&setup.host, &market), None);
    };
    let one = there_and_back(&mut setup, without);
    let mut again = setup.restarted("broker-no-second-again");
    let kept = again.kept(one);
    again.open("TWO", 500.0);
    without(&mut again);
    again.open("ONE", 100.0);
    assert_eq!(again.kept(one), kept);
}

/// The value of a layer that every node of the plugin reads.
fn give(host: &mut Host, scope: TargetScope, plugin: &str, field: &str, value: Setting) {
    let target = LayerTarget {
        plugin: plugin.into(),
        scope,
        variant: Variant::All,
    };
    host.set_layer_value(&target, field, Some(value)).unwrap();
}

#[test]
fn no_default_reaches_an_account_whenever_it_changes() {
    for scope in [TargetScope::Defaults, TargetScope::Workspace] {
        // What the default is when the account is added, and what it is later. The account has 15
        // minutes itself, which a node only keeps from a layer that says so.
        for (before, after) in [("1h", "4h"), ("4h", "1h"), ("15m", "4h")] {
            let mut setup = markets("broker-defaults");
            setup.open("ONE", 100.0);
            let host = &mut setup.host;
            give(
                host,
                scope.clone(),
                BROKEN_CATALOG_ID,
                "interval",
                before.into(),
            );
            let broker = setup.with_orders();
            let kept = setup.kept(broker);
            assert_eq!(kept.source.str("interval"), Ok("15m"));
            let host = &mut setup.host;
            give(
                host,
                scope.clone(),
                BROKEN_CATALOG_ID,
                "interval",
                after.into(),
            );
            give(
                host,
                scope.clone(),
                BROKEN_CATALOG_ID,
                "volatility",
                0.5.into(),
            );
            give(host, scope.clone(), PAPER_BROKER, "fee", 9.0.into());
            assert_eq!(setup.kept(broker), kept, "{scope:?} {before} {after}");
            setup.runs_on(broker);
        }
    }
}

/// A default for the resets would start the account over when it is added again.
#[test]
fn an_account_that_is_added_again_goes_on_whatever_the_default_for_its_resets() {
    let mut setup = markets("broker-resets");
    setup.open("ONE", 100.0);
    let yours = [("resets", Some(Setting::Int(3)))];
    let host = &mut setup.host;
    host.set_your_defaults(PAPER_BROKER, &Variant::All, &yours)
        .unwrap();
    let broker = setup.with_orders();
    assert_eq!(settings(&setup.host, broker).int("resets"), Ok(0));
    let held = standing(&setup.host, broker, "position");
    assert!(held.is_some_and(|held| held > 0.0));

    setup.host.graph_mut().remove(broker);
    setup.quarters(1);
    let again = setup.set_up();
    setup.quarters(4);
    assert_ne!(again, broker);
    assert_eq!(standing(&setup.host, again, "position"), held);
}

#[test]
fn a_stop_fills_once_its_chart_is_closed() {
    let mut setup = markets("broker-closed-chart");
    setup.open("ONE", 100.0);
    let broker = setup.with_orders();
    setup.stops_on_both_sides(broker);
    let kept = setup.kept(broker);
    let key = setup.window();
    assert!(setup.windows.close(&mut setup.host, key));
    assert!(!setup.host.graph().has_window(WindowId(key.0)));
    assert_eq!(setup.kept(broker), kept);
    setup.runs_on(broker);
    setup.until_a_stop_filled(broker);
}

#[test]
fn a_removed_broker_takes_its_source_along_and_undo_brings_both_back() {
    let mut setup = markets("broker-removed");
    setup.open("ONE", 100.0);
    let nodes = |setup: &Setup| setup.host.graph().descriptions().count();
    let without = nodes(&setup);
    let broker = setup.with_orders();
    let (with, kept, source) = (nodes(&setup), setup.kept(broker), setup.source(broker));
    assert!(setup.host.graph_mut().remove(broker));
    assert_eq!(
        nodes(&setup),
        without,
        "the source and the orders' node too"
    );
    undo(&mut setup.host, &mut setup.windows);
    assert_eq!((nodes(&setup), setup.source(broker)), (with, source));
    setup.quarters(4);
    assert_eq!(setup.kept(broker), kept, "it has its orders again");
    redo(&mut setup.host, &mut setup.windows);
    assert_eq!(nodes(&setup), without);
}
