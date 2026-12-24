//! The prices a step brings, and where an order fills at them.

use crate::Time;
use crate::amounts::{Market, Round, Side};
use crate::orders::Order;

/// A bar as it is now. A price the bar has no value for is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    /// When it opened.
    pub time: Time,
    /// Its first price.
    pub open: Option<f64>,
    /// Its highest price so far.
    pub high: Option<f64>,
    /// Its lowest price so far.
    pub low: Option<f64>,
    /// Its last price so far.
    pub close: Option<f64>,
}

/// What a step says of the prices.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Prices {
    /// Nothing new.
    #[default]
    None,
    /// The newest bar changed or new ones began, in the order they did.
    Live(Vec<Bar>),
    /// The bars were set anew or an old one changed, as after a gap in the feed. This is the newest
    /// one now.
    Jump(Bar),
}

/// The prices of a bar that an order can fill at.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    open: Option<f64>,
    high: Option<f64>,
    low: Option<f64>,
}

impl Shown {
    /// The whole of `bar`, for an order that rested before it began.
    pub(crate) fn whole(bar: &Bar) -> Self {
        Self {
            open: bar.open,
            high: bar.high,
            low: bar.low,
        }
    }

    /// Only the closing price of `bar`.
    pub(crate) fn closing(bar: &Bar) -> Self {
        Self {
            open: bar.close,
            high: bar.close,
            low: bar.close,
        }
    }

    /// Without what isn't a price of `market`.
    fn known(self, market: Market) -> Self {
        let known = |price: Option<f64>| {
            let is_price = |&price: &f64| {
                let steps = |round| market.price_steps(price, round);
                steps(Round::Down).is_some() && steps(Round::Up).is_some()
            };
            price.filter(is_price)
        };
        Self {
            open: known(self.open),
            high: known(self.high),
            low: known(self.low),
        }
    }
}

/// What an order does at some prices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trade {
    /// It fills at this price, in steps.
    At(i64),
    /// It doesn't fill.
    No,
    /// Its stop was reached during the bar, and its limit doesn't allow that price.
    ReachedInside,
    /// The bar lacks a price the order needs.
    Missing,
}

/// Where `order` fills at the prices `shown`, by the table of engine ADR 0049. Marks its stop as
/// reached if it is.
pub(crate) fn trade(order: &mut Order, shown: Shown, market: Market) -> Trade {
    let Shown { open, high, low } = shown.known(market);
    let Some(open) = open else {
        return Trade::Missing;
    };
    let round = match order.side {
        Side::Buy => Round::Up,
        Side::Sell => Round::Down,
    };
    let at_open = market
        .price_steps(open, round)
        .map_or(Trade::Missing, Trade::At);
    if order.is_market() {
        return with_slippage(order, at_open);
    }
    let (Some(high), Some(low)) = (high, low) else {
        return Trade::Missing;
    };
    // The prices of the bar furthest toward a stop and toward a limit.
    let (toward_stop, toward_limit) = match order.side {
        Side::Buy => (high, low),
        Side::Sell => (low, high),
    };
    let side = order.side;
    let is_past_stop = |price: f64, stop: i64| match side {
        Side::Buy => price >= market.price(stop),
        Side::Sell => price <= market.price(stop),
    };
    let is_allowed = |price: f64, limit: i64| match side {
        Side::Buy => price <= market.price(limit),
        Side::Sell => price >= market.price(limit),
    };
    if let Some(stop) = order.stop.filter(|_| !order.reached) {
        if !is_past_stop(open, stop) {
            if !is_past_stop(toward_stop, stop) {
                return Trade::No;
            }
            order.reached = true;
            let allows = |limit| is_allowed(market.price(stop), limit);
            return if order.limit.is_none_or(allows) {
                with_slippage(order, Trade::At(stop))
            } else {
                Trade::ReachedInside
            };
        }
        order.reached = true;
    }
    match order.limit {
        Some(limit) if is_allowed(open, limit) => with_slippage(order, at_open),
        Some(limit) if is_allowed(toward_limit, limit) => Trade::At(limit),
        Some(_) => Trade::No,
        None => with_slippage(order, at_open),
    }
}

/// `trade` at a price made worse by the slippage, but no worse than the order's limit.
fn with_slippage(order: &Order, trade: Trade) -> Trade {
    let Trade::At(price) = trade else {
        return trade;
    };
    let slipped = order.costs.slipped(price, order.side);
    let allowed = order.limit.map_or(slipped, |limit| match order.side {
        Side::Buy => slipped.min(limit),
        Side::Sell => slipped.max(limit),
    });
    Trade::At(allowed)
}
