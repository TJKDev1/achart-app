//! Tests of the account, one for each rule.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use super::{Account, Answer, MAX_AT_ONE_TIME, MAX_RESTING, OWN_IDS, ROOM_TO_SELL, Reason, Step};
use crate::{Bar, Costs, Market, Name, Prices, Row, Time, UNTIL_CANCELLED};

mod by_hand;
mod cases;
mod claims;
mod closing;
mod expired;
mod first;
mod keeping;
mod random;
mod saying;
mod table;
mod targets;
mod turns;

/// An account with 1,000 in cash and what it answered, in a market of cents and thousandths whose
/// smallest order is 0.01.
struct Paper {
    account: Account,
    now: Time,
    answers: Vec<Answer>,
}

impl Paper {
    /// Without a fee or slippage, after a first bar at 100 that opened at 0.
    fn new() -> Self {
        Self::with(0, 0)
    }

    fn with(fee: u32, slippage: u32) -> Self {
        let market = Market::new(2, 3, Some(0.01)).unwrap();
        let costs = Costs::new(fee, slippage).unwrap();
        let mut paper = Self {
            account: Account::new(market, costs, 1_000.0).unwrap(),
            now: 1,
            answers: Vec::new(),
        };
        paper.jump(tick(0, 100.0));
        paper
    }

    fn step(&mut self, step: Step) -> Vec<Answer> {
        self.now += 1;
        let answers = self.account.step(&Step {
            now: self.now,
            ..step
        });
        self.answers.extend(&answers);
        answers
    }

    fn see(&mut self, bar: Bar) -> Vec<Answer> {
        self.step(live([bar]))
    }

    fn jump(&mut self, bar: Bar) -> Vec<Answer> {
        self.step(Step {
            prices: Prices::Jump(bar),
            ..Step::default()
        })
    }

    /// Sends `row` by hand, dated by its step, and returns its name and the answers.
    fn hand(&mut self, row: Row) -> (Name, Vec<Answer>) {
        let time = self.now + 1;
        let id = row.id.or(Some(0));
        let answers = self.step(Step {
            hand_rows: vec![Row { time, id, ..row }],
            ..Step::default()
        });
        (by_hand_at(time), answers)
    }

    /// Buys `size` at the market by hand, at a next closing price of `price` in the bar at 0.
    fn hold(&mut self, size: f64, price: f64) {
        let (name, _) = self.hand(order(size));
        let answers = self.see(tick(0, price));
        assert_eq!(fills(&answers), [(name, size, price)]);
    }

    fn position(&self) -> f64 {
        self.account.standing().position
    }

    /// The names of the resting orders with what is left of each.
    fn resting(&self) -> Vec<(Name, f64)> {
        let open = self.account.open_orders().into_iter();
        open.map(|order| (order.name, order.remaining)).collect()
    }
}

/// A bar with one price.
fn tick(time: Time, price: f64) -> Bar {
    bar(time, [price; 4])
}

fn bar(time: Time, [open, high, low, close]: [f64; 4]) -> Bar {
    Bar {
        time,
        open: Some(open),
        high: Some(high),
        low: Some(low),
        close: Some(close),
    }
}

fn live<const N: usize>(bars: [Bar; N]) -> Step {
    Step {
        prices: Prices::Live(bars.into()),
        ..Step::default()
    }
}

/// An order at the market that rests until cancelled.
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

fn stop(quantity: f64, stop: f64) -> Row {
    Row {
        stop: Some(stop),
        ..order(quantity)
    }
}

/// The row of a strategy that decided at `time`.
fn decided(time: Time, id: i64, row: Row) -> Row {
    Row {
        time,
        id: Some(id),
        ..row
    }
}

fn by_hand_at(time: Time) -> Name {
    Name {
        strategy: false,
        time,
        id: 0,
    }
}

/// The name of the stop of `name`.
fn stop_of(name: Name) -> Name {
    Name {
        id: name.id + OWN_IDS,
        ..name
    }
}

/// The name of the `n`th target of `name`, counted from 1.
fn target_of(name: Name, n: i64) -> Name {
    Name {
        id: name.id + 2 * n * OWN_IDS,
        ..name
    }
}

/// What filled, with its size and price.
fn fills(answers: &[Answer]) -> Vec<(Name, f64, f64)> {
    let filled = answers.iter().filter_map(|answer| {
        let price = answer.price?;
        Some((answer.name, answer.quantity, price))
    });
    filled.collect()
}

/// The answers that carry a reason, with it.
fn reasons(answers: &[Answer]) -> Vec<(Name, Reason)> {
    let given = answers
        .iter()
        .filter_map(|answer| Some((answer.name, answer.reason?)));
    given.collect()
}

/// The reasons alone.
fn why(answers: &[Answer]) -> Vec<Reason> {
    reasons(answers).into_iter().map(|(_, why)| why).collect()
}
