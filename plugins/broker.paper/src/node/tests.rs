//! Tests of the node in a graph, with sources that a test writes to. The graph checks that every
//! output keeps its schema and begins with a reset.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, plugin_node_in};
use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnSpec, ColumnType, ColumnValues, Context, Dataset, Graph,
    Input, Node, NodeDescription, NodeError, NodeId, Precision, Schema, StrValues, Timestamp,
    Validity,
};
use achart_sdk::host::ErrorKind;
use achart_sdk::host::source::ConnectionState;
use achart_sdk::settings_schema::ToSchema as _;
use achart_sdk::{Settings, SettingsCodec as _};
use achart_trading::{hand_orders_schema, orders_schema, reason};

use super::Paper;
use crate::settings::{SETTINGS, wanted};
use crate::store::fake::{Ask, Fault, Shared};
use crate::{Row, Time, UNTIL_CANCELLED};

const SECOND: Time = 1_000_000_000;
const MINUTE: Time = 60 * SECOND;
/// The time of the first bar.
const START: Time = 1_766_592_000 * SECOND;

/// The account's market, and another.
const MARKET: &str = "src.test:BTC/USD";
const OTHER: &str = "src.test:ETH/USD";

/// The numbers a source says of its market.
const SOURCES_TERMS: [&str; 3] = ["min_size", "size_step", "price_step"];

/// The ports of the broker's inputs and outputs.
const BARS: usize = 0;
const ORDERS: usize = 1;
const HAND_ORDERS: usize = 2;
const TERMS: usize = 3;
const FILLS: usize = 0;
const HAND_FILLS: usize = 1;
const OPEN_ORDERS: usize = 2;
const POSITIONS: usize = 3;
const OWN_TERMS: usize = 4;

type Queue = Rc<RefCell<VecDeque<Change>>>;

/// A source that sends what a test puts in its queue.
#[derive(Debug)]
struct Script {
    schema: Schema,
    queue: Queue,
}

impl Node for Script {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![self.schema.clone()]
    }

    fn update(
        &mut self,
        _context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        Ok(vec![self.queue.borrow_mut().drain(..).collect()])
    }

    fn live_window(&self) -> u64 {
        u64::MAX
    }
}

/// The broker in a graph, with its sources.
struct Run {
    graph: Graph,
    broker: NodeId,
    /// The source of each input, whether or not it is connected.
    sources: Vec<(NodeId, Queue)>,
    store: Shared,
    now: Time,
    /// Has the host of the built module answer what that claims, and gives what the module last told it
    /// of its account.
    settle_claims: Option<Box<dyn Fn(NodeId) -> Option<ConnectionState>>>,
}

fn described() -> NodeDescription {
    NodeDescription {
        kind: "test".into(),
        settings: Vec::new(),
        settings_version: 1,
    }
}

fn defaults() -> Settings {
    SETTINGS.to_schema().defaults()
}

/// The defaults without a fee and slippage.
fn free() -> Settings {
    let costs = defaults().with("fee", 0.0).with("slippage", 0.0);
    costs.with("market", MARKET)
}

fn bars_schema() -> Schema {
    let price = |name| ColumnSpec::new(name, ColumnType::F64);
    Schema {
        columns: vec![
            ColumnSpec::new("time", ColumnType::Timestamp),
            price("open"),
            price("high"),
            price("low"),
            price("close"),
            price("volume"),
        ],
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

/// What a source says of its market.
fn source_schema() -> Schema {
    let of = |names: &[&str], of: ColumnType| {
        let columns = names.iter().map(|&name| ColumnSpec::new(name, of));
        columns.collect::<Vec<_>>()
    };
    let columns = [
        of(&["time"], ColumnType::Timestamp),
        of(&["market", "currency"], ColumnType::Str),
        of(&SOURCES_TERMS, ColumnType::F64),
    ];
    Schema {
        columns: columns.concat(),
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

impl Run {
    fn new(store: &Shared, settings: &Settings) -> Self {
        let node = Paper::new(wanted(settings).unwrap(), store.clone());
        Self::of(Box::new(node), store)
    }

    /// `node`, with its bars and its orders by hand connected. The clock is that of `store`.
    fn of(node: Box<dyn Node>, store: &Shared) -> Self {
        let mut graph = Graph::with_seed(1);
        let broker = graph.add_node(node, described());
        let schemas = [
            bars_schema(),
            orders_schema(),
            hand_orders_schema(),
            source_schema(),
        ];
        let sources = schemas.map(|schema| {
            let queue = Queue::default();
            let empty = if schema == bars_schema() {
                // With the decimals of the price.
                bars(&[])
            } else {
                Dataset::empty(&schema).unwrap()
            };
            queue.borrow_mut().push_back(Change::Reset(empty));
            let source = Script {
                schema,
                queue: Rc::clone(&queue),
            };
            (graph.add_node(Box::new(source), described()), queue)
        });
        let mut run = Self {
            graph,
            broker,
            sources: sources.into(),
            store: store.clone(),
            now: START.max(store.0.borrow().now),
            settle_claims: None,
        };
        run.connect(BARS);
        run.connect(HAND_ORDERS);
        run
    }

    /// One whose account is open, with a first bar at 100.
    fn opened(store: &Shared) -> Self {
        let mut run = Self::new(store, &free());
        run.bar(0, 100.0);
        run.settle();
        run
    }

    fn connect(&mut self, port: usize) {
        let from = self.sources[port].0.output(0);
        self.graph.connect(from, self.broker.input(port)).unwrap();
    }

    /// Steps a millisecond later, with the broker woken as by an answer of the store.
    fn step(&mut self) {
        self.now += 1_000_000;
        {
            let mut stored = self.store.0.borrow_mut();
            stored.updates += 1;
            stored.now = self.now;
        }
        for (source, _) in &self.sources {
            self.graph.wake(*source);
        }
        self.graph.wake(self.broker);
        self.settle_claims();
        self.graph.step(Timestamp(self.now)).unwrap();
        self.settle_claims();
    }

    /// Has the host answer the claims of a built module, and gives how far that says its account is.
    fn settle_claims(&self) -> Option<ConnectionState> {
        self.settle_claims
            .as_ref()
            .and_then(|settle| settle(self.broker))
    }

    /// The built module in `host`.
    fn module(host: &TestHost, clock: &Shared) -> Self {
        const FUEL: u64 = 100_000_000;
        let wasm = achart_host_wasmtime::build_plugin!().unwrap();
        let settings = free().encode().unwrap();
        let (node, link) = plugin_node_in(host, &wasm, &settings, FUEL).unwrap();
        let host = host.clone();
        Self {
            settle_claims: Some(Box::new(move |broker| {
                host.settle_claims([(broker, &link)]);
                link.connection()
            })),
            ..Self::of(node, clock)
        }
    }

    /// Steps until the store has nothing to say any more.
    fn settle(&mut self) {
        for _ in 0..6 {
            self.step();
        }
    }

    fn send(&mut self, port: usize, change: Change) {
        self.sources[port].1.borrow_mut().push_back(change);
    }

    /// A bar that opened `minutes` after the start and is at `price` all through. It is there when
    /// it opens, if that isn't over.
    fn bar(&mut self, minutes: i64, price: f64) {
        self.now = self.now.max(START + minutes * MINUTE);
        self.send(BARS, Change::Append(bars(&[(minutes, price)])));
        self.step();
    }

    /// The bar that is on goes to `price`.
    fn tick(&mut self, minutes: i64, price: f64) {
        self.send(BARS, Change::UpdateLast(bars(&[(minutes, price)])));
        self.step();
    }

    /// Sends `row` at the time of the next step, which is its time too unless it has one.
    fn order(&mut self, port: usize, row: Row) -> Time {
        let time = if row.time == 0 {
            self.now + 1_000_000
        } else {
            row.time
        };
        let row = Row { time, ..row };
        self.send(port, Change::Append(order_rows(port, &[row])));
        self.step();
        time
    }

    fn output(&self, port: usize) -> Option<&Dataset> {
        self.graph.output(self.broker.output(port))
    }

    /// The numbers of a column, with `None` where one is missing.
    fn numbers(&self, port: usize, column: &str) -> Vec<Option<f64>> {
        let rows = self.output(port).unwrap();
        let column = rows.column(column).unwrap();
        let ColumnValues::F64(values) = &column.values else {
            panic!("{column:?} has no numbers");
        };
        let values = values.iter().enumerate();
        values
            .map(|(row, &value)| column.is_valid(row).then_some(value))
            .collect()
    }

    fn times(&self, port: usize, column: &str) -> Vec<Time> {
        let rows = self.output(port).unwrap();
        let ColumnValues::Timestamp(times) = &rows.column(column).unwrap().values else {
            panic!("{column} has no times");
        };
        times.iter().map(|time| time.0).collect()
    }

    /// The reasons in a fills output, "" where there is none.
    fn reasons(&self, port: usize) -> Vec<String> {
        let rows = self.output(port).unwrap();
        let ColumnValues::Str(words) = &rows.column("reason").unwrap().values else {
            panic!("the reasons are no words");
        };
        (0..rows.row_count())
            .map(|row| words.get(row).unwrap().to_owned())
            .collect()
    }

    /// What fills told: the quantities and their reasons.
    fn told(&self, port: usize) -> Vec<(f64, String)> {
        let filled = self.numbers(port, "quantity").into_iter().flatten();
        filled.zip(self.reasons(port)).collect()
    }

    fn flags(&self, port: usize, column: &str) -> Vec<bool> {
        let rows = self.output(port).unwrap();
        let ColumnValues::Bool(flags) = &rows.column(column).unwrap().values else {
            panic!("{column} has no flags");
        };
        flags.clone()
    }

    fn ids(&self, port: usize, column: &str) -> Vec<i64> {
        let rows = self.output(port).unwrap();
        let ColumnValues::I64(ids) = &rows.column(column).unwrap().values else {
            panic!("{column} has no whole numbers");
        };
        ids.clone()
    }

    fn position(&self) -> f64 {
        let held = self.numbers(POSITIONS, "position");
        held.last().copied().flatten().unwrap()
    }
}

fn number(name: &str, values: Vec<f64>) -> Column {
    Column::new(name, ColumnValues::F64(values))
}

fn time(name: &str, values: impl Iterator<Item = Time>) -> Column {
    Column::new(
        name,
        ColumnValues::Timestamp(values.map(Timestamp).collect()),
    )
}

fn bars(rows: &[(i64, f64)]) -> Dataset {
    let price = |name| Column {
        meta: ColumnMeta {
            precision: Precision::Decimals(2),
            ..ColumnMeta::default()
        },
        ..number(name, rows.iter().map(|row| row.1).collect())
    };
    let columns = vec![
        time("time", rows.iter().map(|row| START + row.0 * MINUTE)),
        price("open"),
        price("high"),
        price("low"),
        price("close"),
        number("volume", vec![1.0; rows.len()]),
    ];
    Dataset::new(columns, Some("time")).unwrap()
}

/// `rows` as the schema of the input `port` has them.
fn order_rows(port: usize, rows: &[Row]) -> Dataset {
    let maybe = |name: &str, of: fn(&Row) -> Option<f64>| {
        let values = rows.iter().map(|row| of(row).unwrap_or_default());
        let valid = Validity::from_bools(rows.iter().map(|row| of(row).is_some()));
        Column::with_validity(name, ColumnValues::F64(values.collect()), valid)
    };
    let when = |name: &str, of: fn(&Row) -> Option<Time>| {
        let values = rows
            .iter()
            .map(|row| Timestamp(of(row).unwrap_or_default()));
        let valid = Validity::from_bools(rows.iter().map(|row| of(row).is_some()));
        Column::with_validity(name, ColumnValues::Timestamp(values.collect()), valid)
    };
    let flag = |name: &str, of: fn(&Row) -> bool| {
        Column::new(name, ColumnValues::Bool(rows.iter().map(of).collect()))
    };
    let ids = rows.iter().map(|row| row.id.unwrap_or(1));
    let mut columns = vec![
        time("time", rows.iter().map(|row| row.time)),
        Column::new("id", ColumnValues::I64(ids.collect())),
        maybe("quantity", |row| row.quantity),
        maybe("limit", |row| row.limit),
        maybe("stop", |row| row.stop),
        when("until", |row| row.until),
        when("cancels", |row| row.cancels),
        flag("closes", |row| row.closes),
        when("replaces", |row| row.replaces),
        maybe("stop_loss", |row| row.stop_loss),
        maybe("take_profit", |row| row.take_profit),
    ];
    if port == HAND_ORDERS {
        columns.push(flag("strategy", |row| row.strategy));
    }
    Dataset::new(columns, Some("time")).unwrap()
}

fn order(quantity: f64) -> Row {
    Row {
        quantity: Some(quantity),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    }
}

fn limit(quantity: f64, limit: f64) -> Row {
    Row {
        limit: Some(limit),
        ..order(quantity)
    }
}

/// A source's row about `market`, whose terms are missing until it knows them.
fn told_of(market: &str, terms: Option<[f64; 3]>) -> Dataset {
    let text = |name: &str, text: &str| {
        Column::new(
            name,
            ColumnValues::Str(StrValues::from_strs([text]).unwrap()),
        )
    };
    let mut columns = vec![
        time("time", [START].into_iter()),
        text("market", market),
        text("currency", "USD"),
    ];
    let terms = terms.unwrap_or([f64::NAN; 3]);
    let numbers = SOURCES_TERMS.into_iter().zip(terms);
    columns.extend(numbers.map(|(name, value)| number(name, vec![value])));
    Dataset::new(columns, Some("time")).unwrap()
}

#[test]
fn nothing_but_an_empty_list_of_fills_is_said_until_the_account_is_read() {
    let store = Shared::default();
    let mut run = Run::new(&store, &free());
    store.be_slow(true);
    run.bar(0, 100.0);
    run.order(HAND_ORDERS, order(1.0));
    run.settle();
    assert_eq!(run.output(FILLS).unwrap().row_count(), 0);
    for port in [HAND_FILLS, OPEN_ORDERS, POSITIONS, OWN_TERMS] {
        assert!(run.output(port).is_none(), "{port}");
    }
    store.be_slow(false);
    run.settle();
    assert_eq!(run.told(HAND_FILLS), [(0.0, String::new())], "it rests");
    assert_eq!(run.output(OPEN_ORDERS).unwrap().row_count(), 1);
    assert_eq!(run.numbers(POSITIONS, "cash"), [Some(10_000.0)]);
    assert_eq!(run.numbers(OWN_TERMS, "min_size"), [Some(1e-8)]);
}

#[test]
fn an_order_for_an_account_that_another_node_has_is_refused_with_that_word() {
    let store = Shared::default();
    store.another_has("paper", true);
    let mut run = Run::new(&store, &free());
    run.bar(0, 100.0);
    run.settle();
    run.order(HAND_ORDERS, order(1.0));
    run.settle();
    assert_eq!(run.told(HAND_FILLS), [(0.0, reason::IN_USE.to_owned())]);
    // Any row here would say that nothing rests.
    for port in [OPEN_ORDERS, POSITIONS, OWN_TERMS] {
        assert!(run.output(port).is_none(), "{port}");
    }
}

#[test]
fn an_order_by_hand_fills_and_is_there_after_a_restart() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    let bought = run.order(
        HAND_ORDERS,
        Row {
            stop_loss: Some(90.0),
            ..order(2.0)
        },
    );
    run.tick(0, 110.0);
    run.settle();
    let nothing = String::new;
    // It rested, filled, and got its stop.
    let told = [(0.0, nothing()), (2.0, nothing()), (0.0, nothing())];
    assert_eq!(run.told(HAND_FILLS), told);
    assert_eq!(run.numbers(HAND_FILLS, "price"), [None, Some(110.0), None]);
    assert_eq!(run.numbers(HAND_FILLS, "fee"), [None, Some(0.0), None]);
    assert_eq!(run.times(HAND_FILLS, "order"), [bought; 3]);
    let check = |run: &Run| {
        assert_eq!(run.output(FILLS).unwrap().row_count(), 0);
        assert_eq!(run.numbers(OPEN_ORDERS, "remaining"), [Some(-2.0)]);
        assert_eq!(run.numbers(OPEN_ORDERS, "stop"), [Some(90.0)]);
        assert_eq!(run.times(OPEN_ORDERS, "of"), [bought]);
        assert_eq!(run.position(), 2.0);
        assert_eq!(run.numbers(POSITIONS, "average"), [Some(110.0)]);
        assert_eq!(run.numbers(POSITIONS, "free"), [Some(0.0)]);
        assert_eq!(
            run.flags(OPEN_ORDERS, "kept"),
            [true],
            "also while the app is closed"
        );
        assert_eq!(run.numbers(POSITIONS, "cash"), [Some(9_780.0)]);
        assert_eq!(run.numbers(POSITIONS, "pnl"), [Some(20.0)]);
    };
    run.tick(0, 120.0);
    check(&run);

    let mut run = Run::new(&store, &free());
    run.bar(5, 120.0);
    run.settle();
    check(&run);
    // Of an order that ended the last row is kept.
    assert_eq!(run.told(HAND_FILLS), [(2.0, nothing())]);
    assert_eq!(run.numbers(HAND_FILLS, "price"), [Some(110.0)]);
    assert_eq!(run.times(HAND_FILLS, "order"), [bought]);
}

#[test]
fn a_strategy_and_the_user_each_get_their_own_answers() {
    let mut run = Run::opened(&Shared::default());
    run.connect(ORDERS);
    run.bar(1, 100.0);
    run.settle();
    // A strategy dates its orders by the bar it decided on.
    let decided = |minutes: i64, row: Row| Row {
        time: START + minutes * MINUTE,
        ..row
    };
    run.order(ORDERS, decided(1, order(1.0)));
    run.order(HAND_ORDERS, limit(3.0, 50.0));
    run.bar(2, 101.0);
    run.settle();
    assert_eq!(
        run.told(FILLS),
        [(0.0, String::new()), (1.0, String::new())]
    );
    assert_eq!(run.numbers(FILLS, "price"), [None, Some(101.0)]);
    assert_eq!(run.told(HAND_FILLS), [(0.0, String::new())]);
    assert_eq!(run.numbers(HAND_FILLS, "remaining"), [Some(3.0)]);
    assert_eq!(run.numbers(HAND_FILLS, "fee"), [None]);
    assert_eq!(run.position(), 1.0);

    // A cancel by hand of the strategy's order is answered to the strategy.
    let rests = run.order(ORDERS, decided(2, limit(1.0, 60.0)));
    run.settle();
    let cancel = Row {
        cancels: Some(rests),
        strategy: true,
        ..Row::default()
    };
    run.order(HAND_ORDERS, cancel);
    run.settle();
    assert_eq!(run.reasons(FILLS), ["", "", "", reason::CANCELLED]);
    assert_eq!(run.told(HAND_FILLS).len(), 1);
}

#[test]
fn a_node_that_starts_over_says_all_of_it_again() {
    let mut run = Run::opened(&Shared::default());
    run.order(HAND_ORDERS, order(1.0));
    run.tick(0, 100.0);
    run.order(HAND_ORDERS, limit(1.0, 50.0));
    run.settle();
    let outputs = |run: &Run| {
        let ports = [FILLS, HAND_FILLS, OPEN_ORDERS, POSITIONS, OWN_TERMS];
        ports.map(|port| run.output(port).cloned().unwrap())
    };
    let before = outputs(&run);
    // To connect an input starts it over.
    run.connect(ORDERS);
    run.settle();
    assert_eq!(outputs(&run), before);
    assert_eq!(run.told(HAND_FILLS).len(), 3);
}

/// An account whose strategy holds 1 with a stop at 90, and has a buy that rests at 50.
fn with_a_strategy(store: &Shared) -> Run {
    let mut run = Run::opened(store);
    run.connect(ORDERS);
    run.bar(1, 100.0);
    run.settle();
    let decided = |row: Row| Row {
        time: START + MINUTE,
        ..row
    };
    let bought = Row {
        stop_loss: Some(90.0),
        ..order(1.0)
    };
    run.order(ORDERS, decided(bought));
    run.bar(2, 100.0);
    run.settle();
    let rests = Row {
        time: START + 2 * MINUTE,
        ..limit(2.0, 50.0)
    };
    run.order(ORDERS, rests);
    run.settle();
    assert_eq!(run.position(), 1.0);
    assert_eq!(resting(&run), [-1.0, 2.0]);
    run
}

/// What is left of each order that rests, the sales first.
fn resting(run: &Run) -> Vec<f64> {
    let left = run.numbers(OPEN_ORDERS, "remaining");
    let mut left: Vec<_> = left.into_iter().flatten().collect();
    left.sort_by(f64::total_cmp);
    left
}

#[test]
fn a_broker_that_is_built_again_ends_no_order_of_its_strategy() {
    let store = Shared::default();
    with_a_strategy(&store);
    let mut again = Run::new(&store, &free());
    again.connect(ORDERS);
    again.bar(3, 100.0);
    again.settle();
    assert_eq!(resting(&again), [-1.0, 2.0]);
    again.tick(3, 80.0);
    again.settle();
    assert_eq!(again.position(), 0.0, "the stop still works");
}

#[test]
fn a_broker_that_only_starts_over_ends_no_order_of_its_strategy() {
    let mut run = with_a_strategy(&Shared::default());
    // A new wire starts the node over, and every input begins with a reset.
    run.connect(TERMS);
    run.settle();
    assert_eq!(resting(&run), [-1.0, 2.0]);
    assert!(!run.reasons(FILLS).contains(&reason::RESET.to_owned()));
}

#[test]
fn a_strategy_that_starts_over_loses_its_buy_and_keeps_its_stop() {
    let mut run = with_a_strategy(&Shared::default());
    let empty = Dataset::empty(&orders_schema()).unwrap();
    run.send(ORDERS, Change::Reset(empty));
    run.settle();
    assert_eq!(resting(&run), [-1.0]);
    let last = run.reasons(FILLS).pop();
    assert_eq!(last.as_deref(), Some(reason::RESET));
    run.tick(2, 80.0);
    run.settle();
    assert_eq!(run.position(), 0.0, "the stop still works");
}

#[test]
fn a_position_has_one_row_for_each_bar() {
    let mut run = Run::opened(&Shared::default());
    run.order(HAND_ORDERS, order(1.0));
    run.tick(0, 100.0);
    run.settle();
    run.tick(0, 105.0);
    run.bar(1, 95.0);
    assert_eq!(run.numbers(POSITIONS, "pnl"), [Some(5.0), Some(-5.0)]);
    assert_eq!(run.times(POSITIONS, "time"), [START, START + MINUTE]);
    // The source starts over, and its last bar is an older one.
    run.send(BARS, Change::Reset(bars(&[(0, 90.0)])));
    run.step();
    assert_eq!(run.numbers(POSITIONS, "pnl"), [Some(5.0), Some(-10.0)]);
    run.bar(2, 101.0);
    assert_eq!(run.numbers(POSITIONS, "pnl").last(), Some(&Some(1.0)));
    assert_eq!(run.times(POSITIONS, "time").len(), 3);
}

#[test]
fn older_bars_and_rows_from_before_the_start_do_nothing() {
    let store = Shared::default();
    let mut run = Run::new(&store, &free());
    let old = Row {
        time: START,
        ..order(5.0)
    };
    run.send(HAND_ORDERS, Change::Reset(order_rows(HAND_ORDERS, &[old])));
    run.bar(0, 100.0);
    run.settle();
    assert_eq!(run.output(OPEN_ORDERS).unwrap().row_count(), 0);

    run.order(HAND_ORDERS, order(1.0));
    let older = bars(&[(-2, 1.0), (-1, 2.0)]);
    run.send(
        BARS,
        Change::Revise {
            rows: 0..0,
            with: older,
        },
    );
    run.settle();
    assert_eq!(run.position(), 0.0, "an older price isn't one to fill at");
    run.tick(0, 100.0);
    run.settle();
    assert_eq!(run.position(), 1.0);
}

#[test]
fn without_an_account_an_order_is_refused_and_later_the_account_is_all_there() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.order(HAND_ORDERS, order(1.0));
    run.tick(0, 100.0);
    run.settle();

    store.wrong(Ask::Get, Fault::Later(ErrorKind::Failed), 1);
    let mut run = Run::new(&store, &free());
    run.bar(0, 100.0);
    run.settle();
    assert!(run.output(HAND_FILLS).is_none(), "nothing was asked");
    let refused = run.order(HAND_ORDERS, limit(3.0, 50.0));
    assert_eq!(run.told(HAND_FILLS), [(0.0, reason::NO_ACCOUNT.into())]);
    assert_eq!(run.numbers(HAND_FILLS, "asked"), [Some(3.0)]);
    assert_eq!(run.numbers(HAND_FILLS, "limit"), [Some(50.0)]);
    assert_eq!(run.times(HAND_FILLS, "order"), [refused]);
    for port in [OPEN_ORDERS, POSITIONS, OWN_TERMS] {
        assert!(run.output(port).is_none(), "{port}");
    }

    run.now += 10 * SECOND;
    run.tick(0, 100.0);
    run.settle();
    assert_eq!(
        run.told(HAND_FILLS),
        [(1.0, String::new()), (0.0, reason::NO_ACCOUNT.into())]
    );
    assert_eq!(run.position(), 1.0);
}

/// The answer to a read wakes the node too. If that were a reason to read again, a store that fails
/// would keep it busy for ever.
#[test]
fn an_account_that_cant_be_read_is_read_again_only_for_a_reason() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.order(HAND_ORDERS, order(1.0));
    run.tick(0, 100.0);
    run.settle();

    store.wrong(Ask::Get, Fault::Later(ErrorKind::Failed), 1);
    let mut run = Run::new(&store, &free());
    run.bar(0, 100.0);
    run.settle();
    assert!(store.asked(Ask::Get) > 0);
    for _ in 0..3 {
        run.now += 10 * SECOND;
        run.settle();
    }
    assert_eq!(store.asked(Ask::Get), 0, "nothing came");
    run.tick(0, 100.0);
    run.settle();
    assert_eq!(
        run.position(),
        1.0,
        "a price came, and the account is there"
    );
}

#[test]
fn the_open_orders_change_in_the_update_that_says_so() {
    let mut run = Run::opened(&Shared::default());
    run.order(HAND_ORDERS, limit(1.0, 50.0));
    let said = |run: &Run| run.output(HAND_FILLS).map_or(0, Dataset::row_count);
    for _ in 0..6 {
        if said(&run) == 0 {
            run.step();
        }
    }
    assert_eq!(said(&run), 1);
    assert_eq!(
        run.numbers(OPEN_ORDERS, "remaining"),
        [Some(1.0)],
        "at once"
    );
    // And in no other: the host reads the list again each time.
    let version = run.graph.output_version(run.broker.output(OPEN_ORDERS));
    run.settle();
    run.tick(0, 99.0);
    assert_eq!(
        run.graph.output_version(run.broker.output(OPEN_ORDERS)),
        version
    );
}

#[test]
fn only_the_bars_are_required() {
    let node = Paper::new(wanted(&free()).unwrap(), Shared::default());
    let optional = [BARS, ORDERS, HAND_ORDERS, TERMS].map(|port| node.input_is_optional(port));
    assert_eq!(optional, [false, true, true, true]);
}

#[test]
fn a_new_account_waits_for_the_markets_terms_and_a_saved_one_doesnt() {
    let store = Shared::default();
    let settings = free().with("market_terms", true);
    let mut run = Run::new(&store, &settings);
    run.connect(TERMS);
    run.send(TERMS, Change::Append(told_of(MARKET, None)));
    run.bar(0, 100.0);
    for _ in 0..3 {
        run.settle();
        run.now += 24 * 60 * MINUTE;
    }
    assert!(run.output(OPEN_ORDERS).is_none());
    assert!(store.keys_now().is_empty());
    let terms = told_of(MARKET, Some([0.002, 0.000_1, 0.1]));
    run.send(TERMS, Change::UpdateLast(terms));
    run.settle();
    let check = |run: &Run| {
        assert_eq!(run.numbers(OWN_TERMS, "min_size"), [Some(0.002)]);
        assert_eq!(run.numbers(OWN_TERMS, "size_step"), [Some(0.0001)]);
        assert_eq!(run.numbers(OWN_TERMS, "price_step"), [Some(0.1)]);
    };
    check(&run);
    run.order(HAND_ORDERS, limit(1.0, 50.0));
    run.settle();

    let mut run = Run::new(&store, &settings);
    run.settle();
    check(&run);
    assert_eq!(run.output(OPEN_ORDERS).unwrap().row_count(), 1);
}

/// A saved account that holds 1 with a stop at 90, and whose source says its market.
fn with_a_stop(store: &Shared, settings: &Settings) -> Run {
    let mut run = Run::new(store, settings);
    run.connect(TERMS);
    let terms = told_of(MARKET, Some([0.001, 0.001, 0.01]));
    run.send(TERMS, Change::Append(terms));
    run.bar(0, 100.0);
    run.settle();
    let bought = Row {
        stop_loss: Some(90.0),
        ..order(1.0)
    };
    run.order(HAND_ORDERS, bought);
    run.tick(0, 100.0);
    run.settle();
    assert_eq!(run.position(), 1.0);
    run
}

/// Another market's price would sell the position at once, for a price nobody ever paid.
#[test]
fn a_broker_connected_to_another_market_takes_no_price_and_no_order() {
    let store = Shared::default();
    let settings = free().with("market_terms", true);
    drop(with_a_stop(&store, &settings));

    let mut run = Run::new(&store, &settings);
    run.connect(TERMS);
    run.connect(ORDERS);
    run.send(TERMS, Change::Append(told_of(OTHER, Some([1.0; 3]))));
    run.bar(5, 3.0);
    run.settle();
    run.tick(5, 2.0);
    let stop = run.times(OPEN_ORDERS, "time")[0];
    let bought = run.times(OPEN_ORDERS, "of")[0];
    run.order(HAND_ORDERS, order(1.0));
    run.order(HAND_ORDERS, limit(1.0, 50.0));
    let moved = Row {
        id: Some(run.ids(OPEN_ORDERS, "id")[0]),
        replaces: Some(stop),
        stop: Some(1.0),
        ..order(-1.0)
    };
    run.order(HAND_ORDERS, moved);
    run.order(ORDERS, order(1.0));
    // A strategy's order never had the name of one by hand.
    run.order(ORDERS, moved);
    run.bar(6, 4.0);
    run.settle();
    assert_eq!(run.numbers(OPEN_ORDERS, "stop"), [Some(90.0)]);
    assert!(run.output(POSITIONS).is_none(), "at which price?");
    assert_eq!(run.reasons(HAND_FILLS)[1..], [reason::NO_PRICE; 3]);
    assert_eq!(
        run.numbers(HAND_FILLS, "asked")[1..],
        [1.0, 1.0, -1.0].map(Some)
    );
    // The refused move says which stop it was about, so nobody takes the position for a bare one.
    assert_eq!(run.times(HAND_FILLS, "of")[1..], [0, 0, bought]);
    assert_eq!(run.reasons(FILLS), [reason::NO_PRICE; 2]);
    assert_eq!(run.times(FILLS, "of"), [0, 0]);

    // With its own market again it goes on, and the stop is as it was.
    let own = told_of(MARKET, Some([0.001, 0.001, 0.01]));
    run.send(TERMS, Change::Reset(own));
    run.send(BARS, Change::Reset(bars(&[(7, 100.0)])));
    run.step();
    run.settle();
    assert_eq!(run.position(), 1.0);
    run.bar(8, 89.0);
    run.settle();
    assert_eq!(run.position(), 0.0);
}

#[test]
fn a_cancel_works_whatever_the_market() {
    let store = Shared::default();
    let settings = free().with("market_terms", true);
    drop(with_a_stop(&store, &settings));
    let mut run = Run::new(&store, &settings);
    run.connect(TERMS);
    run.send(TERMS, Change::Append(told_of(OTHER, None)));
    run.bar(5, 3.0);
    run.settle();
    let cancel = Row {
        // The stop has an id of the broker's own.
        id: Some(run.ids(OPEN_ORDERS, "id")[0]),
        cancels: Some(run.times(OPEN_ORDERS, "time")[0]),
        ..Row::default()
    };
    run.order(HAND_ORDERS, cancel);
    run.settle();
    assert_eq!(run.output(OPEN_ORDERS).unwrap().row_count(), 0);
}

#[test]
fn a_new_account_never_begins_in_another_market() {
    let store = Shared::default();
    let mut run = Run::new(&store, &free());
    run.connect(TERMS);
    run.send(TERMS, Change::Append(told_of(OTHER, Some([0.001; 3]))));
    run.bar(0, 100.0);
    run.settle();
    assert!(run.output(OPEN_ORDERS).is_none());
    assert!(store.keys_now().is_empty());
    assert_eq!(
        store.0.borrow().reports,
        [ConnectionState::Connecting, ConnectionState::Error]
    );
}

/// A price counts only once the source said whose it is.
#[test]
fn a_saved_account_waits_for_the_markets_name_and_not_for_its_terms() {
    let store = Shared::default();
    let settings = free().with("market_terms", true);
    drop(with_a_stop(&store, &settings));
    let mut run = Run::new(&store, &settings);
    run.connect(TERMS);
    run.bar(5, 80.0);
    run.settle();
    assert_eq!(run.output(OPEN_ORDERS).unwrap().row_count(), 1);
    run.send(TERMS, Change::Append(told_of(MARKET, None)));
    run.settle();
    assert_eq!(
        run.position(),
        0.0,
        "the price after the gap is at the stop"
    );
}

#[test]
fn the_terms_say_what_the_settings_and_the_bars_do() {
    let mut run = Run::new(&Shared::default(), &defaults());
    run.bar(0, 100.0);
    run.settle();
    let term = |name| run.numbers(OWN_TERMS, name)[0];
    assert_eq!(term("taker_fee"), Some(0.004));
    assert_eq!(term("maker_fee"), Some(0.004));
    assert_eq!(term("slippage"), Some(0.0005));
    assert_eq!(term("price_step"), Some(0.01));
    assert_eq!(term("size_step"), Some(1e-8));
    assert_eq!(term("min_value"), None);
    assert_eq!(run.ids(OWN_TERMS, "exits"), [2], "a stop and a target");
}

#[test]
fn a_buy_that_rests_claims_its_cash() {
    let mut run = Run::opened(&Shared::default());
    run.order(HAND_ORDERS, limit(3.0, 50.0));
    run.settle();
    assert_eq!(run.numbers(POSITIONS, "cash"), [Some(10_000.0)]);
    assert_eq!(run.numbers(POSITIONS, "free_cash"), [Some(9_850.0)]);
}

/// The stop and the target of an order, as the outputs have them.
#[test]
fn an_order_brings_its_stop_and_its_target() {
    let mut run = Run::opened(&Shared::default());
    let with_both = |row| Row {
        stop_loss: Some(40.0),
        take_profit: Some(120.0),
        ..row
    };
    run.order(HAND_ORDERS, with_both(limit(1.0, 50.0)));
    run.settle();
    assert_eq!(run.numbers(OPEN_ORDERS, "take_profit"), [Some(120.0)]);
    run.order(HAND_ORDERS, with_both(order(1.0)));
    run.settle();
    run.bar(2, 100.0);
    run.settle();
    let prices = |run: &Run, name| run.numbers(OPEN_ORDERS, name);
    assert_eq!(prices(&run, "stop"), [None, Some(40.0), None]);
    assert_eq!(prices(&run, "limit"), [Some(50.0), None, Some(120.0)]);
    assert_eq!(prices(&run, "take_profit"), [Some(120.0), None, None]);
    run.bar(3, 125.0);
    run.settle();
    let told = run.told(HAND_FILLS);
    assert_eq!(told.last(), Some(&(0.0, reason::PARTNER_FILLED.to_owned())));
    assert_eq!(run.position(), 0.0);
}

#[test]
fn an_order_is_refused_while_the_markets_steps_cant_be_used() {
    let store = Shared::default();
    let mut run = Run::new(&store, &free().with("market_terms", true));
    run.connect(TERMS);
    let wrong = told_of(MARKET, Some([0.001, 0.001, 1e-13]));
    run.send(TERMS, Change::Append(wrong));
    run.bar(0, 100.0);
    run.settle();
    run.order(HAND_ORDERS, order(1.0));
    assert!(run.output(HAND_FILLS).is_none(), "they may still come");
    run.now += 10 * SECOND;
    run.tick(0, 100.0);
    assert_eq!(run.told(HAND_FILLS), [(0.0, reason::NO_ACCOUNT.into())]);
    assert!(store.keys_now().is_empty());
    // The panels would say for ever that it loads.
    assert_eq!(
        store.0.borrow().reports,
        [ConnectionState::Connecting, ConnectionState::Error]
    );
    let right = told_of(MARKET, Some([0.001, 0.001, 0.01]));
    run.send(TERMS, Change::Reset(right));
    run.settle();
    let states = store.0.borrow().reports.clone();
    assert_eq!(states.last(), Some(&ConnectionState::Connected));
}

#[test]
fn an_account_that_is_read_again_says_nothing_twice() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.order(HAND_ORDERS, order(1.0));
    run.tick(0, 100.0);
    run.settle();
    store.wrong(Ask::Set, Fault::Later(ErrorKind::Failed), 3);
    run.order(HAND_ORDERS, limit(2.0, 50.0));
    run.settle();
    assert_eq!(run.told(HAND_FILLS).len(), 2, "what isn't saved isn't told");
    run.now += 10 * SECOND;
    run.tick(0, 100.0);
    run.settle();
    assert_eq!(
        run.told(HAND_FILLS),
        [
            (0.0, String::new()),
            (1.0, String::new()),
            (0.0, reason::NO_ACCOUNT.into())
        ]
    );
    assert_eq!(run.position(), 1.0);
}

#[test]
fn the_module_keeps_its_account_in_the_hosts_store() {
    let (host, clock) = (TestHost::default(), Shared::default());
    let mut run = Run::module(&host, &clock);
    run.bar(0, 100.0);
    run.settle();
    run.order(
        HAND_ORDERS,
        Row {
            stop_loss: Some(90.0),
            ..order(2.0)
        },
    );
    run.tick(0, 110.0);
    run.settle();
    assert_eq!(run.position(), 2.0);
    // The app reads this of the node to say how far the account is.
    assert_eq!(run.settle_claims(), Some(ConnectionState::Connected));

    // Another copy of the app has it for a moment.
    let name = ("broker.paper".to_owned(), crate::Ledger::claim("paper"));
    host.claimed_elsewhere.borrow_mut().insert(name.clone());
    let freed = std::mem::take(&mut *host.claims.borrow_mut());
    drop(freed);
    let mut run = Run::module(&host, &clock);
    run.bar(1, 120.0);
    run.settle();
    assert_eq!(run.settle_claims(), Some(ConnectionState::Offline));
    run.order(HAND_ORDERS, order(1.0));
    run.settle();
    assert_eq!(run.told(HAND_FILLS), [(0.0, reason::IN_USE.to_owned())]);
    host.claimed_elsewhere.borrow_mut().remove(&name);

    let mut run = Run::module(&host, &clock);
    run.bar(1, 120.0);
    run.settle();
    assert_eq!(run.position(), 2.0);
    assert_eq!(run.numbers(OPEN_ORDERS, "stop"), [Some(90.0)]);
    assert_eq!(run.told(HAND_FILLS), [(2.0, String::new())]);
    // The stop still works.
    run.bar(2, 80.0);
    run.settle();
    assert_eq!(run.position(), 0.0);
}

/// What a broker logs whose source says `told`, after an earlier one whose source said `before`.
fn logged(before: Option<Dataset>, told: Dataset) -> Vec<String> {
    let (host, clock) = (TestHost::default(), Shared::default());
    for told in before.into_iter().chain([told]) {
        drop(host.logs.take());
        let mut run = Run::module(&host, &clock);
        run.connect(TERMS);
        run.send(TERMS, Change::Append(told));
        run.bar(0, 100.0);
        run.settle();
        run.order(HAND_ORDERS, limit(1.0, 50.0));
        run.tick(0, 101.0);
        run.settle();
    }
    let lines = host.logs.take();
    lines.iter().map(|line| format!("{line:?}")).collect()
}

#[test]
fn the_log_says_once_why_there_is_no_account() {
    let another = logged(None, told_of(OTHER, None));
    let [line] = &another[..] else {
        panic!("one line: {another:?}");
    };
    assert!(line.contains(MARKET) && line.contains(OTHER), "{line}");
    let wrong = || told_of(MARKET, Some([0.001, 0.001, 1e-13]));
    let unusable = logged(None, wrong());
    let [line] = &unusable[..] else {
        panic!("one line: {unusable:?}");
    };
    assert!(line.contains(MARKET) && line.contains("steps"), "{line}");
    // A saved account has its own.
    let right = told_of(MARKET, Some([0.001, 0.001, 0.01]));
    assert_eq!(logged(Some(right), wrong()), [""; 0]);
}
