//! The orders: the rows that ask for them, and those that rest.

use crate::Time;
use crate::amounts::{Costs, Market, Round, Side, value};

/// The ids a strategy may choose from, and how far the ids the broker makes are apart.
pub(crate) const OWN_IDS: i64 = 1 << 32;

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
    /// The price at which what it buys is sold at a gain. In a row that places or moves a stop, the
    /// price of the target beside that one.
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

/// What an order was made as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A target, or what took the place of one.
    Target,
    /// Any other, such as a limit order in the place of a stop.
    Other,
}

/// When an order trades among those of its input that one bar reaches, as in the engine's
/// `BacktestBroker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Turn {
    /// A sale that ends at once, which the others leave their coins.
    AtOnce,
    AsItCame,
    /// A target, so a bar that reaches the stop beside it too sells at the stop.
    Last,
}

/// An order that rests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub(crate) name: Name,
    /// Above that of any older one. One that takes the place of another is as old as that one, also if
    /// that one had expired.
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
    /// The price of the target it gets once it fills, in steps.
    pub(crate) take_profit: Option<i64>,
    /// The id of the next target on its claim, once no row can take it any more.
    pub(crate) target_id: Option<i64>,
    /// The price its claim counts with.
    pub(crate) worst: i64,
    pub(crate) costs: Costs,
    /// It fills only at closing prices up to this bar.
    pub(crate) after: Time,
    /// Whether it was placed in this step, whose closing price it doesn't fill at.
    pub(crate) fresh: bool,
    /// Whether it is set aside for an order that closes at the market.
    pub(crate) aside: bool,
    /// The time of the order it came with as a stop or a target, or of the one whose place it took.
    pub(crate) of: Option<Time>,
    pub(crate) kind: Kind,
}

/// A sale of coins that another one on its claim was there for too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sold {
    /// The [claim](Order::claim) of both.
    pub(crate) of: Name,
    /// When, as the rows of its input are dated.
    pub(crate) time: Time,
    /// The coins that those beside it would have sold until then.
    pub(crate) claimed: i64,
    pub(crate) size: i64,
}

impl Sold {
    /// What is left of an order for `size`, once this is off. It gets no more than both would still
    /// sell.
    pub(crate) fn left_of(&self, size: i64) -> i64 {
        size.min(self.claimed.max(size) - self.size).max(0)
    }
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

    /// Whether it is a target: a sale with only a limit that came with an order or a stop, or that
    /// took the place of one.
    pub(crate) fn is_target(&self) -> bool {
        self.kind == Kind::Target && self.stop.is_none() && self.limit.is_some()
    }

    /// The order that a sale came with, whose name no other claim has. A stop, its target and all that
    /// takes their places have the same. It is the sale's own if it came with none.
    pub(crate) fn claim(&self) -> Name {
        Name {
            time: self.of.unwrap_or(self.name.time),
            id: self.name.id % OWN_IDS,
            ..self.name
        }
    }

    /// Whether it is a sale on the claim `of`.
    pub(crate) fn is_on(&self, of: Name) -> bool {
        self.side == Side::Sell && self.claim() == of
    }

    /// Whether it is a sale placed at the market, which takes coins from the others. A stop that was
    /// reached only sells its own.
    pub(crate) fn sells_at_market(&self) -> bool {
        self.side == Side::Sell && self.limit.is_none() && self.stop.is_none()
    }

    /// Whether it is a sale that trades or ends in the first bar it can.
    fn ends_at_once(&self) -> bool {
        self.sells_at_market()
            || (self.side == Side::Sell && matches!(self.life, Life::OneBar { .. }))
    }

    /// When it trades among the orders of its input.
    pub(crate) fn turn(&self) -> Turn {
        if self.ends_at_once() {
            Turn::AtOnce
        } else if self.is_target() {
            Turn::Last
        } else {
            Turn::AsItCame
        }
    }

    /// Whether it is a strategy's sale that ends at once. It may wait for a price until then, and an
    /// order by hand can count on the same coins, since what those claim is taken off when it trades
    /// (engine ADR 0105).
    pub(crate) fn sells_what_is_left(&self) -> bool {
        self.name.strategy && self.ends_at_once()
    }

    /// Whether a sale at the market from the input `strategy` names leaves it its coins. An order by
    /// hand keeps them from a strategy's. Of one input, so does one that waits for the same price.
    pub(crate) fn is_before_a_sale(&self, strategy: bool) -> bool {
        if self.name.strategy == strategy {
            self.is_market()
        } else {
            strategy
        }
    }

    /// Whether it gives way to a sale at the market from the input `strategy` names. One that was
    /// reached only does as a strategy's to one by hand, which trades first.
    pub(crate) fn gives_way(&self, strategy: bool) -> bool {
        self.side == Side::Sell && !self.sells_at_market() && !self.is_before_a_sale(strategy)
    }

    /// Whether a row dated `time` can still replace it once its time is over: only a sale, and only
    /// if it could fill then.
    pub(crate) fn can_be_replaced(&self, time: Time) -> bool {
        self.side == Side::Sell && !self.is_over(time)
    }

    /// How many orders rest because of it, now or once it filled. A buy with a stop and a target
    /// becomes two.
    pub(crate) fn places(&self) -> usize {
        1 + usize::from(self.stop_loss.is_some() && self.take_profit.is_some())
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
    pub(crate) take_profit: Option<i64>,
}

impl Asked {
    /// What `row` asks for, or `None` if a number of it can't be.
    ///
    /// A price between two steps goes to the one that is no worse than asked: a limit and a target to
    /// the better price for the user, and a stop to the later one. Only a buy has a stop-loss, and
    /// that is below the price the order counts with, which for one at the market is the `last`. Its
    /// target is above that. A stop can have a target too, above it and not yet reached by the
    /// `last`. No order has more exits than the market takes.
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
        let stop_loss = steps(row.stop_loss, Round::Down)?;
        let is_below = |price: Option<i64>| price.is_none_or(|price| stop_loss < Some(price));
        if stop_loss.is_some() && !(side == Side::Buy && is_below(limit.or(stop).or(last))) {
            return None;
        }
        let take_profit = steps(row.take_profit, Round::Up)?;
        let is_above = |price: Option<i64>| take_profit > price;
        let may_have_target = match side {
            Side::Buy => is_above(limit.or(stop).or(last)) && is_above(stop_loss),
            Side::Sell => stop.is_some() && is_above(stop) && is_above(last),
        };
        if take_profit.is_some() && !may_have_target {
            return None;
        }
        // The stop of a sale is one of the exits of what is held.
        let is_exit = stop.is_some() && side == Side::Sell;
        let exits = [is_exit, stop_loss.is_some(), take_profit.is_some()];
        let exits = exits.into_iter().filter(|&is_there| is_there).count();
        if exits > market.exits().max(usize::from(is_exit)) {
            return None;
        }
        Some(Self {
            side,
            size: market.size_steps(quantity.abs())?,
            limit,
            stop,
            stop_loss,
            take_profit,
        })
    }
}
