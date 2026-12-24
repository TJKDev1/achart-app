//! The orders: the rows that ask for them, and those that rest.

use crate::Time;
use crate::amounts::{Costs, Market, Round, Side, value};

/// What names an order: the input it came from, the time it was placed and its id among the orders
/// of that time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name {
    /// Whether it came from `orders`, and not from `hand_orders`.
    pub strategy: bool,
    /// The time of the row that placed it.
    pub time: Time,
    /// Its id. The broker gives the stop of an order the order's id and a multiple of 2^32.
    pub id: i64,
}

impl Name {
    /// The later of `bar` and the bar a strategy decided on, by which it dates its order. That one
    /// may not have been shown yet. An order by hand is dated by the clock.
    pub(crate) fn placed_in(self, bar: Time) -> Time {
        if self.strategy {
            bar.max(self.time)
        } else {
            bar
        }
    }
}

/// A row of `orders` or `hand_orders`: an order, a replacement or a cancel (engine ADR 0049 and
/// 0105). A column the row has no value in is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    /// When the order was decided on or confirmed.
    pub time: Time,
    /// Its id, without which the row is no order.
    pub id: Option<i64>,
    /// The size, above 0 to buy and below 0 to sell. Without one the row places nothing.
    pub quantity: Option<f64>,
    /// The worst price it may fill at.
    pub limit: Option<f64>,
    /// The price it waits for.
    pub stop: Option<f64>,
    /// The last time it rests at. Without one it lives for one bar.
    pub until: Option<Time>,
    /// The time of the order with this id to cancel. The rest of the row then counts for nothing.
    pub cancels: Option<Time>,
    /// The time of the resting order with this id to replace.
    pub replaces: Option<Time>,
    /// Whether it may only make the position smaller. On a spot market every sale does.
    pub closes: bool,
    /// The price at which what it buys is sold again.
    pub stop_loss: Option<f64>,
    /// The price at which what it buys is sold at a profit. There are no such orders yet, so a row
    /// that has one is refused: an order that rests without it would be a promise nobody keeps.
    pub take_profit: Option<f64>,
    /// Whether the order that a row by hand cancels came from `orders`.
    pub strategy: bool,
    /// Whether it waited too long for the account to be read. Its order is refused then, since the
    /// price it was meant for may be long gone. A cancel is never too late.
    pub late: bool,
}

impl Row {
    /// Whether the order it asks for closes, and the time of the order that one came with, for the
    /// answer that refuses it. `old` says both of the order it was to replace, if that one is known.
    pub(crate) fn refused(&self, old: Option<(bool, Option<Time>)>) -> (bool, Option<Time>) {
        let sells = self
            .quantity
            .is_some_and(|quantity| quantity.is_finite() && quantity.is_sign_negative());
        let is_new_stop = sells && self.stop.is_some() && self.replaces.is_none();
        // A stop placed by itself has its own time there.
        let own = || is_new_stop.then_some(self.time);
        old.unwrap_or_else(|| (self.closes || sells, own()))
    }
}

/// How long an order lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Life {
    /// The first bar after the one it was `placed` in that has the prices it needs. It has that
    /// bar's time once it came. `placed` is `Time::MAX` until the first bar after a gap arrives.
    OneBar {
        placed: Time,
        bar: Option<Time>,
    },
    Until(Time),
}

/// An order that rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) name: Name,
    /// Its place among the orders, above that of any older one. One that takes the place of another
    /// is as old as that one, also if that one had expired.
    pub(crate) age: i64,
    pub(crate) side: Side,
    /// In steps. It fills whole or ends, so this is also what is left of it.
    pub(crate) size: i64,
    /// The size it was placed with, before any cut.
    pub(crate) asked: i64,
    pub(crate) limit: Option<i64>,
    pub(crate) stop: Option<i64>,
    /// Whether the price reached the stop. The order is then a limit or a market order.
    pub(crate) reached: bool,
    pub(crate) life: Life,
    /// The price of the stop it gets once it fills, in steps.
    pub(crate) stop_loss: Option<i64>,
    /// The id of that stop, once no row can take it any more.
    pub(crate) stop_id: Option<i64>,
    /// The price its claim counts with.
    pub(crate) worst: i64,
    pub(crate) costs: Costs,
    /// It fills only at closing prices up to this bar.
    pub(crate) after: Time,
    /// Whether it was placed in this step, whose closing price it doesn't fill at.
    pub(crate) fresh: bool,
    /// Whether it is set aside for an order that closes at the market.
    pub(crate) aside: bool,
    /// The time of the order it came with as a stop, or of the one whose place it took.
    pub(crate) of: Option<Time>,
}

impl Order {
    /// Whether it fills at the next price, whatever that is.
    pub(crate) fn is_market(&self) -> bool {
        self.limit.is_none() && (self.stop.is_none() || self.reached)
    }

    /// The time of the last bar it can fill in, or `None` if its one bar hasn't come yet.
    pub(crate) fn last_bar(&self) -> Option<Time> {
        match self.life {
            Life::OneBar { bar, .. } => bar,
            Life::Until(until) => Some(until),
        }
    }

    /// Whether its time is over at a bar that opened at `time`. It can't fill then and claims
    /// nothing, also while it hasn't ended yet.
    pub(crate) fn is_over(&self, time: Time) -> bool {
        self.last_bar().is_some_and(|last| time > last)
    }

    /// Whether it is a stop: a sale with a stop price, also after the price reached it.
    pub(crate) fn is_stop(&self) -> bool {
        self.side == Side::Sell && self.stop.is_some()
    }

    /// Whether it is a sale placed at the market, which takes coins from the others. A stop that was
    /// reached only sells its own.
    pub(crate) fn sells_at_market(&self) -> bool {
        self.side == Side::Sell && self.limit.is_none() && self.stop.is_none()
    }

    /// Whether it is a strategy's sale that ends at once. It may wait for a price until then, and an
    /// order by hand can count on the same coins, since what those claim is taken off when it trades
    /// (engine ADR 0105).
    pub(crate) fn sells_what_is_left(&self) -> bool {
        let ends_at_once = self.sells_at_market() || matches!(self.life, Life::OneBar { .. });
        self.name.strategy && self.side == Side::Sell && ends_at_once
    }

    /// Whether it gives way to a sale at the market from the input `strategy` names. An order by hand
    /// never does to a strategy's, and one that was reached only does as a strategy's to one by hand,
    /// which trades first.
    pub(crate) fn gives_way(&self, strategy: bool) -> bool {
        let is_first = if self.name.strategy == strategy {
            self.is_market()
        } else {
            strategy
        };
        self.side == Side::Sell && !self.sells_at_market() && !is_first
    }

    /// Whether a row dated `time` can still replace it once its time is over: only a sale, and only
    /// if it could fill then.
    pub(crate) fn can_be_replaced(&self, time: Time) -> bool {
        self.side == Side::Sell && !self.is_over(time)
    }

    /// What `size` steps at `price` cost with the fee.
    pub(crate) fn cost(&self, price: i64, size: i64) -> i128 {
        let value = value(price, size);
        value + self.costs.fee_on(value)
    }

    /// The cash that no other order may use.
    pub(crate) fn claimed_cash(&self) -> i128 {
        match self.side {
            Side::Buy => self.cost(self.worst, self.size),
            Side::Sell => 0,
        }
    }
}

/// A sale that ended only because its time was over. A row can still replace it that was decided on
/// before (engine ADR 0105).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Expired {
    pub(crate) order: Order,
    /// The last time such a row can have.
    pub(crate) last: Time,
}

/// The numbers of a row, in steps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub(crate) side: Side,
    pub(crate) size: i64,
    pub(crate) limit: Option<i64>,
    pub(crate) stop: Option<i64>,
    pub(crate) stop_loss: Option<i64>,
}

impl Asked {
    /// What `row` asks for, or `None` if a number of it can't be or it wants a target.
    ///
    /// A price between two steps goes to the one that is no worse than asked: a limit to the better
    /// price for the user, and a stop to the later one. Only a buy has a stop-loss, and that is
    /// below the price the order counts with, which for one at the market is the `last`.
    pub(crate) fn read(
        row: &Row,
        quantity: f64,
        (market, last): (Market, Option<i64>),
    ) -> Option<Self> {
        let side = if quantity.is_sign_positive() {
            Side::Buy
        } else {
            Side::Sell
        };
        if side == Side::Buy && row.closes || row.take_profit.is_some() {
            return None;
        }
        let (better, later) = match side {
            Side::Buy => (Round::Down, Round::Up),
            Side::Sell => (Round::Up, Round::Down),
        };
        // `None` for a price that isn't one, and `Some(None)` for no price.
        let steps = |price: Option<f64>, round| match price {
            Some(price) => market.price_steps(price, round).map(Some),
            None => Some(None),
        };
        let (limit, stop) = (steps(row.limit, better)?, steps(row.stop, later)?);
        let stop_loss = steps(row.stop_loss, Round::Down)?;
        let is_below = |price: Option<i64>| price.is_none_or(|price| stop_loss < Some(price));
        if stop_loss.is_some() && !(side == Side::Buy && is_below(limit.or(stop).or(last))) {
            return None;
        }
        Some(Self {
            side,
            size: market.size_steps(quantity.abs())?,
            limit,
            stop,
            stop_loss,
        })
    }
}
