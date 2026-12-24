//! The account: what it holds, the orders that rest and what one step does to them.

use std::collections::BTreeSet;

use crate::Time;
use crate::amounts::{Costs, Market, Round, Side, value};
use crate::orders::{Life, Name, Order, Row};
use crate::prices::Prices;

/// The most orders that rest at once, so that a saved account stays under what the store takes in
/// one call.
const MAX_RESTING: usize = 200;
/// How many more sales may rest, and as many again at the market. The user can always get out.
const ROOM_TO_SELL: usize = 50;
/// The most orders of one input at one time, for the same reason.
const MAX_AT_ONE_TIME: usize = 250;
/// The ids a strategy may choose from, and how far the ids the broker makes are apart.
const OWN_IDS: i64 = 1 << 32;

/// What one update of the node brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// The time of the update.
    pub now: Time,
    /// Whether `orders` was reset. The strategy's opening orders are cancelled then, as a strategy
    /// that starts over knows nothing of them, and its closing ones stay. Engine ADR 0106 does so
    /// with live orders, and paper follows it to try the path a live order takes.
    pub strategy_reset: bool,
    /// The rows appended to `orders`, in order. Never those of a reset.
    pub strategy_rows: Vec<Row>,
    /// What came of the prices.
    pub prices: Prices,
    /// The rows appended to `hand_orders`, in order.
    pub hand_rows: Vec<Row>,
}

/// News about one order, as a row of `fills` or `hand_fills`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    /// The order. One of a strategy goes to `fills`, and one by hand to `hand_fills`.
    pub name: Name,
    /// The newest bar's time for an order of a strategy, and the step's for one by hand.
    pub time: Time,
    /// What filled, below 0 for a sale, or 0. An order that was cut down has only what it traded.
    pub quantity: f64,
    /// What each unit cost or brought in, if it filled.
    pub price: Option<f64>,
    /// What still rests, below 0 for a sale, or 0 once the order ended.
    pub remaining: f64,
    /// The fee paid on this fill.
    pub fee: f64,
    /// Why the order was refused, ended without a fill or is smaller than it was asked for.
    pub reason: Option<Reason>,
}

/// Why an order was refused, ended without a fill or is smaller than it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Its row is dated before the last one of its input.
    Late,
    /// A number or its id can't be: a buy that closes, a stop-loss above the price, NaN.
    Invalid,
    /// It is under the market's smallest order.
    TooSmall,
    /// The account can't hold as much.
    TooLarge,
    /// The free cash doesn't cover it.
    NoCash,
    /// Cut down to what the cash paid for, since the price was worse than the order counted with.
    CutToCash,
    /// Nothing is held that another order doesn't claim.
    NothingFree,
    /// Cut down to what is held and no other order claims.
    CutToFree,
    /// No price has arrived yet that a market order could count with.
    NoPrice,
    /// Too many orders rest.
    TooMany,
    /// The order it replaces has ended.
    Gone,
    /// Another order took its place.
    Replaced,
    /// A row cancelled it.
    Cancelled,
    /// Its strategy started over.
    Reset,
    /// Its time is over.
    Expired,
    /// The position it would make smaller is gone.
    Closed,
}

/// An order that rests, as a row of `open_orders`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenOrder {
    /// The order.
    pub name: Name,
    /// The size, below 0 for a sale.
    pub remaining: f64,
    /// Its limit.
    pub limit: Option<f64>,
    /// The price it waits for.
    pub stop: Option<f64>,
    /// The last time it rests at, or `None` for one bar.
    pub until: Option<Time>,
    /// Whether it can only make the position smaller.
    pub closes: bool,
    /// The price at which what it buys is sold again.
    pub stop_loss: Option<f64>,
    /// Whether it is set aside until an order that closes at the market has ended.
    pub aside: bool,
}

/// What the account holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    /// The coins held.
    pub position: f64,
    /// The coins no resting order claims.
    pub free_position: f64,
    /// The cash.
    pub cash: f64,
    /// The cash no resting order claims.
    pub free_cash: f64,
    /// The profit or loss since the start with the coins at the last closing price, or `None` if
    /// none has arrived and coins are held.
    pub pnl: Option<f64>,
}

/// The names and times of one input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    /// The time of its last row that isn't a cancel.
    last_row: Time,
    /// The time of its last answer.
    last_answer: Time,
    /// The names of the orders that rest, those dated at `last_row`, and those that the stop of an
    /// order that rests might get. Any other name is of an earlier row, which is refused.
    names: BTreeSet<Name>,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            last_row: Time::MIN,
            last_answer: Time::MIN,
            names: BTreeSet::new(),
        }
    }
}

/// A paper broker's account in one market.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    market: Market,
    costs: Costs,
    /// The cash it started with.
    start: i128,
    cash: i128,
    /// The coins held, in steps.
    held: i64,
    /// The orders that rest, in the order they were placed.
    resting: Vec<Order>,
    by_hand: Seen,
    by_strategy: Seen,
    /// The last bar shown. After a jump back it is older than `newest`.
    bar: Option<Time>,
    /// The last closing price shown.
    close: Option<f64>,
    /// The newest bar ever seen, with its closing price. An order is placed in it, whatever is
    /// shown since, so no bar it could have seen counts as one after it.
    newest: Option<(Time, Option<f64>)>,
    /// Whether the next bar comes after a gap, as the first one does.
    jumps: bool,
}

/// What a step does, with its answers so far.
struct Doing<'a> {
    account: &'a mut Account,
    now: Time,
    answers: Vec<Answer>,
}

impl Account {
    /// An account that holds `balance` in cash, or `None` if that is below 0, over 10^12 or not a
    /// number. To start over, make a new one.
    #[must_use]
    pub fn new(market: Market, costs: Costs, balance: f64) -> Option<Self> {
        let start = market.balance(balance)?;
        Some(Self {
            market,
            costs,
            start,
            cash: start,
            held: 0,
            resting: Vec::new(),
            by_hand: Seen::default(),
            by_strategy: Seen::default(),
            bar: None,
            close: None,
            newest: None,
            jumps: true,
        })
    }

    /// The market it trades.
    #[must_use]
    pub fn market(&self) -> Market {
        self.market
    }

    /// Sets what orders placed from now on cost. Those that rest keep what they claimed with.
    pub fn set_costs(&mut self, costs: Costs) {
        self.costs = costs;
    }

    /// Does what `step` asks for, and returns the news about each order it touched, in order.
    pub fn step(&mut self, step: &Step) -> Vec<Answer> {
        for order in &mut self.resting {
            order.fresh = false;
        }
        let mut doing = Doing {
            account: self,
            now: step.now,
            answers: Vec::new(),
        };
        if step.strategy_reset {
            doing.end_all(Reason::Reset, |order| {
                order.name.strategy && order.side == Side::Buy
            });
        }
        for row in &step.strategy_rows {
            doing.take_in(row, true);
        }
        doing.show(&step.prices);
        for row in &step.hand_rows {
            doing.take_in(row, false);
        }
        let answers = doing.answers;
        self.forget_names();
        answers
    }

    /// The orders that rest, in the order they were placed.
    #[must_use]
    pub fn open_orders(&self) -> Vec<OpenOrder> {
        let price = |steps: Option<i64>| steps.map(|steps| self.market.price(steps));
        let open = self.resting.iter().map(|order| OpenOrder {
            name: order.name,
            remaining: order.side.signed(self.market.size(order.size)),
            limit: price(order.limit),
            stop: price(order.stop),
            until: match order.life {
                Life::OneBar { .. } => None,
                Life::Until(until) => Some(until),
            },
            closes: order.side == Side::Sell,
            stop_loss: price(order.stop_loss),
            aside: order.aside,
        });
        open.collect()
    }

    /// What it holds now.
    #[must_use]
    pub fn standing(&self) -> Standing {
        let close = self.last_price();
        let worth = if self.held == 0 {
            Some(0)
        } else {
            close.map(|close| value(close, self.held))
        };
        Standing {
            position: self.market.size(self.held),
            free_position: self.market.size(self.free_coins()),
            cash: self.market.cash(self.cash),
            free_cash: self.market.cash(self.free_cash()),
            pnl: worth.map(|worth| self.market.cash(self.cash + worth - self.start)),
        }
    }

    fn free_cash(&self) -> i128 {
        self.cash - self.resting.iter().map(Order::claimed_cash).sum::<i128>()
    }

    fn free_coins(&self) -> i64 {
        self.held - self.resting.iter().map(Order::claimed_coins).sum::<i64>()
    }

    /// The newest bar ever seen.
    fn newest_time(&self) -> Time {
        self.newest.map_or(Time::MIN, |(time, _)| time)
    }

    /// The last closing price in steps, or `None` before the first.
    fn last_price(&self) -> Option<i64> {
        self.market.price_steps(self.close?, Round::Down)
    }

    fn position_of(&self, name: Name) -> Option<usize> {
        self.resting.iter().position(|order| order.name == name)
    }

    fn seen(&mut self, strategy: bool) -> &mut Seen {
        if strategy {
            &mut self.by_strategy
        } else {
            &mut self.by_hand
        }
    }

    /// Drops the names that no row and no order can take again.
    fn forget_names(&mut self) {
        // A stop has its order's time, and its id and a multiple of 2^32.
        let kind = |name: &Name| (name.strategy, name.time, name.id.rem_euclid(OWN_IDS));
        let with_stop = self
            .resting
            .iter()
            .filter(|order| order.stop_loss.is_some());
        let making: BTreeSet<_> = with_stop.map(|order| kind(&order.name)).collect();
        let resting: BTreeSet<_> = self.resting.iter().map(|order| order.name).collect();
        for seen in [&mut self.by_hand, &mut self.by_strategy] {
            let last = seen.last_row;
            seen.names.retain(|name| {
                name.time == last || resting.contains(name) || making.contains(&kind(name))
            });
        }
    }
}

mod placing;
mod trading;

#[cfg(test)]
mod tests;
