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
    /// The price at which what it buys is sold with a profit. An order has this or a stop-loss.
    pub target: Option<f64>,
    /// Whether the order that a row by hand cancels came from `orders`.
    pub strategy: bool,
}

/// How long an order lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Life {
    /// One bar, whose time it has once that bar arrived.
    OneBar(Option<Time>),
    Until(Time),
}

/// The order that sells what a buy bought, once it fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    /// A stop at this price, in steps.
    Stop(i64),
    /// A limit at this price, in steps.
    Target(i64),
}

/// An order that rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) name: Name,
    pub(crate) side: Side,
    /// In steps. It fills whole or ends, so this is also what is left of it.
    pub(crate) size: i64,
    pub(crate) limit: Option<i64>,
    pub(crate) stop: Option<i64>,
    /// Whether the price reached the stop. The order is then a limit or a market order.
    pub(crate) reached: bool,
    pub(crate) life: Life,
    pub(crate) exit: Option<Exit>,
    /// The price its claim counts with.
    pub(crate) worst: i64,
    pub(crate) costs: Costs,
    /// It fills only at closing prices up to this bar.
    pub(crate) after: Time,
    /// Whether it was placed in this step, whose closing price it doesn't fill at.
    pub(crate) fresh: bool,
    /// Whether it is set aside for an order that closes at the market.
    pub(crate) aside: bool,
}

impl Order {
    /// Whether it fills at the next price, whatever that is.
    pub(crate) fn is_market(&self) -> bool {
        self.limit.is_none() && (self.stop.is_none() || self.reached)
    }

    /// Whether it is a sale that takes coins from the others.
    pub(crate) fn sells_at_market(&self) -> bool {
        self.side == Side::Sell && self.is_market()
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

    /// The coins that no other order may sell.
    pub(crate) fn claimed_coins(&self) -> i64 {
        if self.side == Side::Buy || self.aside {
            return 0;
        }
        self.size
    }
}

/// The numbers of a row, in steps.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub(crate) side: Side,
    pub(crate) size: i64,
    pub(crate) limit: Option<i64>,
    pub(crate) stop: Option<i64>,
    pub(crate) exit: Option<Exit>,
}

impl Asked {
    /// What `row` asks for, or `None` if a number of it can't be.
    ///
    /// A price between two steps goes to the one that is no worse than asked: a limit to the better
    /// price for the user, and a stop to the later one. Only a buy has a stop-loss or a target, not
    /// both, and it is on the right side of the order's own price.
    pub(crate) fn read(row: &Row, quantity: f64, market: Market) -> Option<Self> {
        let side = if quantity > 0.0 {
            Side::Buy
        } else {
            Side::Sell
        };
        if side == Side::Buy && row.closes {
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
        let entry = limit.or(stop);
        let stop_loss = steps(row.stop_loss, Round::Down)?;
        let target = steps(row.target, Round::Up)?;
        let exit = match (stop_loss, target) {
            (None, None) => None,
            (Some(loss), None) if entry.is_none_or(|entry| loss < entry) => Some(Exit::Stop(loss)),
            (None, Some(gain)) if entry.is_none_or(|entry| gain > entry) => {
                Some(Exit::Target(gain))
            }
            (Some(_), _) | (_, Some(_)) => return None,
        };
        if side == Side::Sell && exit.is_some() {
            return None;
        }
        Some(Self {
            side,
            size: market.size_steps(quantity.abs())?,
            limit,
            stop,
            exit,
        })
    }
}
