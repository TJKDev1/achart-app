//! What the paper broker makes of the host's switch for its strategy.

use std::cell::RefCell;
use std::rc::Rc;

use achart_core::Validity;
use achart_desktop::SwitchedOff;

use super::*;

/// The place of the broker's input for a strategy's orders.
const ORDERS_INPUT: usize = 1;

/// An order with its size, its limit and whether it only closes.
type Order = (f64, f64, bool);

/// What a strategy does in its next step.
#[derive(Debug, Default)]
struct Next {
    /// It starts over, and knows of no order before.
    starts_over: bool,
    places: Vec<Order>,
}

/// A strategy that does what a test puts here.
#[derive(Debug)]
struct Strategy(Rc<RefCell<Next>>);

impl Node for Strategy {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        let (time, number) = (ColumnType::Timestamp, ColumnType::F64);
        let columns = [
            ("time", time),
            ("id", ColumnType::I64),
            ("quantity", number),
            ("limit", number),
            ("stop", number),
            ("until", time),
            ("cancels", time),
            ("closes", ColumnType::Bool),
        ];
        vec![Schema {
            tags: vec!["orders".into()],
            ..schema(Some(time), &columns)
        }]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let next = self.0.take();
        let mut changes = Vec::new();
        if next.starts_over || context.starting_over() {
            changes.push(Change::Reset(rows(&[], context.now())));
        }
        if !next.places.is_empty() {
            changes.push(Change::Append(rows(&next.places, context.now())));
        }
        Ok(vec![changes])
    }
}

/// The rows of `orders`, all placed at `now`.
fn rows(orders: &[Order], now: Timestamp) -> Dataset {
    let count = orders.len();
    let times = |time: Timestamp| ColumnValues::Timestamp(vec![time; count]);
    let numbers = |of: fn(&Order) -> f64| ColumnValues::F64(orders.iter().map(of).collect());
    let empty = |name: &str, values| {
        Column::with_validity(name, values, Validity::from_bools(vec![false; count]))
    };
    let closes = orders.iter().map(|&(.., closes)| closes);
    let columns = vec![
        Column::new("time", times(now)),
        Column::new("id", ColumnValues::I64((0..).take(count).collect())),
        Column::new("quantity", numbers(|&(size, ..)| size)),
        Column::new("limit", numbers(|&(_, limit, _)| limit)),
        empty("stop", numbers(|_| 0.0)),
        Column::new("until", times(NewOrder::UNTIL_CANCELLED)),
        empty("cancels", times(Timestamp(0))),
        Column::new("closes", ColumnValues::Bool(closes.collect())),
    ];
    Dataset::new(columns, Some("time")).unwrap()
}

/// Adds a strategy that feeds `broker`, and returns where a test puts what it does next.
fn connect(host: &mut Host, broker: NodeId) -> Rc<RefCell<Next>> {
    let next = Rc::default();
    let description = NodeDescription {
        kind: "test.strategy".into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    let graph = host.graph_mut();
    let strategy = graph.add_node(Box::new(Strategy(Rc::clone(&next))), description);
    let orders = broker.input(ORDERS_INPUT);
    graph.connect(strategy.output(0), orders).unwrap();
    next
}

/// Goes on so many minutes. The source has a new price with each new bar.
fn steps(setup: &mut Setup, count: usize) {
    for _ in 0..count {
        setup.step();
    }
}

/// The numbers in `column` of the output `port`, from the first row.
fn numbers(host: &Host, port: OutputPort, column: &str) -> Vec<f64> {
    let rows = host.graph().output(port).unwrap();
    let ColumnValues::F64(values) = &rows.column(column).unwrap().values else {
        panic!("{column} has no numbers");
    };
    values.clone()
}

/// Why the last of the answers at `port` came.
fn last_reason(host: &Host, port: OutputPort) -> String {
    let answers = host.graph().output(port).unwrap();
    let ColumnValues::Str(reasons) = &answers.column("reason").unwrap().values else {
        panic!("reasons are texts");
    };
    reasons.get(answers.row_count() - 1).unwrap().to_owned()
}

/// The host's gate sends the broker an empty reset when a strategy starts over that the user switched
/// off. The broker takes that for the end of what would open a position, and nothing else.
#[test]
fn a_strategy_that_starts_over_while_off_keeps_only_what_closes() {
    let mut setup = Setup::new("broker-strategy-off");
    let broker = setup.set_up();
    steps(&mut setup, 4);
    let strategy = connect(&mut setup.host, broker);
    setup.step();
    // It fills at any price here.
    strategy.borrow_mut().places = vec![(2.0, 1_000.0, false)];
    steps(&mut setup, 20);
    let position = |setup: &Setup| standing(&setup.host, broker, "position");
    assert_eq!(position(&setup), Some(2.0));
    let by_hand = NewOrder {
        limit: Some(1.0),
        until: Some(NewOrder::UNTIL_CANCELLED),
        ..NewOrder::market(3.0)
    };
    let request = setup.host.order_by_hand(broker, HandOrder::Place(by_hand));
    request.unwrap();
    // Neither of these does.
    strategy.borrow_mut().places = vec![(1.0, 1.0, false), (-1.0, 9_000.0, true)];
    steps(&mut setup, 20);
    let ports = setup.host.broker_ports(broker).unwrap();
    let resting = |setup: &Setup| {
        let mut sizes = numbers(&setup.host, ports.open_orders, "remaining");
        sizes.sort_by(f64::total_cmp);
        sizes
    };
    assert_eq!(resting(&setup), [-1.0, 1.0, 3.0]);

    // Off holds back what comes, and what rests stays.
    let off = setup.host.switch_strategy_off(broker);
    assert_eq!(off, Ok(SwitchedOff::Now));
    strategy.borrow_mut().places = vec![(1.0, 1_000.0, false)];
    steps(&mut setup, 20);
    assert_eq!(position(&setup), Some(2.0));
    assert_eq!(resting(&setup), [-1.0, 1.0, 3.0]);

    strategy.borrow_mut().starts_over = true;
    steps(&mut setup, 2);
    assert_eq!(resting(&setup), [-1.0, 3.0]);
    assert_eq!(last_reason(&setup.host, ports.fills), "reset");
    assert_eq!(position(&setup), Some(2.0));
}
