//! What the prices do to the orders that rest, and how an order ends.

use super::{Answer, Doing, Reason};
use crate::amounts::{Market, Side, part_of, value};
use crate::orders::{Life, Name, Order, Row};
use crate::prices::{Bar, Prices, Shown, Trade, trade};
use crate::{Time, UNTIL_CANCELLED};

impl Doing<'_> {
    /// Lets the orders trade at `prices`.
    pub(super) fn show(&mut self, prices: &Prices) {
        match prices {
            Prices::None => {}
            Prices::Jump(bar) => self.jump(bar),
            Prices::Live(bars) => {
                for bar in bars {
                    let shown = self.account.bar;
                    if self.account.jumps {
                        self.jump(bar);
                    } else if shown.is_none_or(|shown| bar.time >= shown) {
                        let bar = bar.known(self.account.market);
                        self.see(&bar);
                        self.trade_all(&bar, true);
                    }
                }
            }
        }
    }

    /// Goes on at `bar` after a gap. Only its closing price counts, and only if it is new: a bar
    /// from before may come again with a price from before an order was placed.
    fn jump(&mut self, bar: &Bar) {
        let bar = bar.known(self.account.market);
        let is_new = self.account.newest.is_none_or(|(newest, close)| {
            bar.time > newest || (bar.time == newest && bar.close != close)
        });
        for order in &mut self.account.resting {
            order.after = order.after.max(bar.time);
            if let Life::OneBar { placed, bar: its } = &mut order.life {
                // Its bar may be gone, or the ones up to it. After a jump back it counts from the bar
                // shown now. One that is new counts as any other.
                *placed = order.name.placed_in(bar.time).min(*placed);
                *its = its.map(|its| its.min(bar.time));
            }
        }
        self.account.jumps = false;
        self.see(&bar);
        self.trade_all(&bar, is_new);
    }

    fn see(&mut self, bar: &Bar) {
        self.account.bar = Some(bar.time);
        self.account.close = bar.close.or(self.account.close);
        let newest = self.account.newest;
        if newest.is_none_or(|(newest, _)| bar.time >= newest) {
            let before = newest.filter(|(newest, _)| *newest == bar.time);
            let close = bar.close.or(before.and_then(|(_, close)| close));
            self.account.newest = Some((bar.time, close));
        }
    }

    /// Ends the orders whose time is over at `bar`, and lets the others trade there if it `counts`.
    fn trade_all(&mut self, bar: &Bar, counts: bool) {
        // An order placed meanwhile, such as a stop, waits for the next price.
        let names: Vec<_> = self
            .account
            .resting
            .iter()
            .map(|order| order.name)
            .collect();
        for name in names {
            let Some(at) = self.account.position_of(name) else {
                continue;
            };
            let market = self.account.market;
            let Some(order) = self.account.resting.get_mut(at) else {
                continue;
            };
            if is_over(order, bar.time) {
                self.end(name, Reason::Expired);
            } else if counts && let Some(price) = price_for(order, bar, market) {
                self.fill(at, price, bar);
            }
            self.settle();
        }
    }

    /// Fills the order at `at` in the list at `price`, all of it or what the cash pays for.
    fn fill(&mut self, at: usize, price: i64, bar: &Bar) {
        let order = self.account.resting.remove(at);
        let size = match order.side {
            Side::Buy => affordable(&order, price, self.account.free_cash()),
            Side::Sell => order.size,
        };
        if size < self.account.market.smallest() {
            let ended = self.ended(&order, Reason::NoCash);
            self.answers.push(ended);
            return;
        }
        let value = value(price, size);
        let fee = order.costs.fee_on(value);
        match order.side {
            Side::Buy => {
                let held = self.account.held;
                let before = part_of(self.account.paid, held);
                self.account.paid = (before + value, held + size);
                self.account.cash -= value + fee;
                self.account.held += size;
            }
            Side::Sell => {
                self.account.cash += value - fee;
                self.account.held -= size;
            }
        }
        let market = self.account.market;
        let answer = Answer {
            quantity: order.side.signed(market.size(size)),
            price: Some(market.price(price)),
            fee: market.cash(fee),
            reason: (size < order.size).then_some(Reason::CutToCash),
            ..self.about_order(&order)
        };
        self.answers.push(answer);
        if let Some(price) = order.stop_loss {
            self.place_stop(&order, size, (price, bar));
        }
    }

    /// Places the stop at `price` for the `size` that `entry` bought in `bar`. It counts as placed
    /// then, so it waits for the next closing price.
    ///
    /// If the price is past the stop already, it closes at the market.
    fn place_stop(&mut self, entry: &Order, size: i64, (price, bar): (i64, &Bar)) {
        let seen = self.account.seen(entry.name.strategy);
        let Some(id) = entry.stop_id.or_else(|| seen.stop_id(entry.name)) else {
            return;
        };
        let name = Name { id, ..entry.name };
        seen.names.insert(name);
        let stop = self.account.market.price(price);
        let order = Order {
            name,
            side: Side::Sell,
            size,
            asked: size,
            limit: None,
            stop: Some(price),
            reached: bar.close.is_some_and(|close| close <= stop),
            life: Life::Until(UNTIL_CANCELLED),
            stop_loss: None,
            stop_id: None,
            worst: 1,
            costs: self.account.costs,
            after: self.account.newest_time(),
            fresh: true,
            aside: false,
        };
        self.rest(order, None);
    }

    /// Ends the order called `name`, if it rests.
    pub(super) fn end(&mut self, name: Name, reason: Reason) {
        if let Some(at) = self.account.position_of(name) {
            let order = self.account.resting.remove(at);
            let ended = self.ended(&order, reason);
            self.answers.push(ended);
        }
    }

    /// Ends every resting order that `is_meant`.
    pub(super) fn end_all(&mut self, reason: Reason, is_meant: impl Fn(&Order) -> bool) {
        let meant = self.account.resting.iter().filter(|order| is_meant(order));
        let names: Vec<_> = meant.map(|order| order.name).collect();
        for name in names {
            self.end(name, reason);
        }
    }

    /// Brings the closing orders in line with what is held: ends them once nothing is, and takes
    /// back what was set aside once no order closes at the market any more.
    pub(super) fn settle(&mut self) {
        if self.account.held == 0 {
            self.end_all(Reason::Closed, |order| order.side == Side::Sell);
        }
        if self.account.resting.iter().any(Order::sells_at_market) {
            return;
        }
        let aside = self.account.resting.iter().filter(|order| order.aside);
        let names: Vec<_> = aside.map(|order| order.name).collect();
        for name in names {
            self.take_back(name);
        }
    }

    /// Lets the order called `name` rest again for what stays unsold. That counts as placing it, so
    /// it waits for the next closing price.
    fn take_back(&mut self, name: Name) {
        let (free, market) = (self.account.free_coins(), self.account.market);
        let newest = self.account.newest_time();
        let order = self
            .account
            .resting
            .iter_mut()
            .find(|order| order.name == name);
        let Some(order) = order else {
            return;
        };
        if free < market.smallest() {
            return self.end(name, Reason::NothingFree);
        }
        let cut = (free < order.size).then_some(Reason::CutToFree);
        order.size = order.size.min(free);
        order.aside = false;
        order.fresh = true;
        order.after = order.after.max(newest);
        if cut.is_some() {
            let order = order.clone();
            self.say_resting(&order, cut);
        }
    }

    /// Refuses the `row` that asks for an order called `name`.
    pub(super) fn refuse(&mut self, name: Name, row: &Row, reason: Reason) {
        let known = |number: Option<f64>| number.filter(|number| number.is_finite());
        let asked = known(row.quantity);
        let answer = Answer {
            asked,
            limit: known(row.limit),
            stop: known(row.stop),
            closes: asked.is_some_and(f64::is_sign_negative),
            reason: Some(reason),
            ..self.about(name)
        };
        self.answers.push(answer);
    }

    /// The answer that `order` ended without a fill.
    pub(super) fn ended(&mut self, order: &Order, reason: Reason) -> Answer {
        Answer {
            reason: Some(reason),
            ..self.about_order(order)
        }
    }

    /// Answers that `order` rests, and why it is smaller than it was, if it is.
    pub(super) fn say_resting(&mut self, order: &Order, cut: Option<Reason>) {
        let answer = Answer {
            remaining: order.side.signed(self.account.market.size(order.size)),
            reason: cut,
            ..self.about_order(order)
        };
        self.answers.push(answer);
    }

    /// The same as [`about`](Self::about) for an order that was placed.
    fn about_order(&mut self, order: &Order) -> Answer {
        let market = self.account.market;
        let price = |steps: Option<i64>| steps.map(|steps| market.price(steps));
        Answer {
            asked: Some(order.side.signed(market.size(order.asked))),
            limit: price(order.limit),
            stop: price(order.stop),
            closes: order.side == Side::Sell,
            ..self.about(order.name)
        }
    }

    /// An answer about `name` that nothing filled and nothing rests, dated no earlier than the last
    /// one for its input.
    fn about(&mut self, name: Name) -> Answer {
        let bar = self.account.bar;
        let date = if name.strategy { bar } else { Some(self.now) };
        let seen = self.account.seen(name.strategy);
        seen.last_answer = seen.last_answer.max(date.unwrap_or(name.time));
        Answer {
            name,
            time: seen.last_answer,
            quantity: 0.0,
            price: None,
            remaining: 0.0,
            fee: 0.0,
            asked: None,
            limit: None,
            stop: None,
            closes: false,
            reason: None,
        }
    }
}

/// Whether the time of `order` is over at a bar that opened at `time`.
fn is_over(order: &Order, time: Time) -> bool {
    match order.life {
        Life::OneBar { bar, .. } => bar.is_some_and(|bar| time > bar),
        Life::Until(until) => time > until,
    }
}

/// Where `order` fills at the prices of `bar` it may use, in steps, if it does.
fn price_for(order: &mut Order, bar: &Bar, market: Market) -> Option<i64> {
    let rested_before = bar.time > order.after;
    let shown = if rested_before {
        Shown::whole(bar)
    } else {
        Shown::closing(bar)
    };
    // One that is set aside doesn't trade, nor does one placed in this step at its closing price.
    // The bar is one of theirs all the same, if it has the prices they need.
    let done = if order.aside || (order.fresh && !rested_before) {
        match trade(&mut order.clone(), shown, market) {
            Trade::Missing => Trade::Missing,
            Trade::At(_) | Trade::No | Trade::ReachedInside => Trade::No,
        }
    } else {
        trade(order, shown, market)
    };
    if let Life::OneBar { placed, bar: its } = &mut order.life
        && bar.time > *placed
        && done != Trade::Missing
    {
        *its = Some(bar.time);
    }
    match done {
        Trade::At(price) => Some(price),
        Trade::ReachedInside => {
            // This bar's high and low may be from before the stop.
            order.after = bar.time;
            None
        }
        Trade::No | Trade::Missing => None,
    }
}

/// The largest part of `order` that `cash` pays for at `price`.
fn affordable(order: &Order, price: i64, cash: i128) -> i64 {
    // From the highest bit of a size down, so it takes the same few turns for any size.
    (0..i64::BITS - 1).rev().fold(0, |size, bit| {
        let more = size + (1 << bit);
        if more <= order.size && order.cost(price, more) <= cash {
            more
        } else {
            size
        }
    })
}
