//! What the prices do to the orders that rest, and how an order ends.

use super::{Answer, Doing, OWN_IDS, Reason};
use crate::amounts::{Market, Side, value};
use crate::orders::{Exit, Life, Name, Order};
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
                    if self.account.jumps {
                        self.jump(bar);
                    } else if self.account.bar.is_none_or(|newest| bar.time >= newest) {
                        self.see(bar);
                        self.trade_all(bar, true);
                    }
                }
            }
        }
    }

    /// Goes on at `bar` after a gap. Only its closing price counts, and only if it is new: a bar
    /// from before may come again with a price from before an order was placed.
    fn jump(&mut self, bar: &Bar) {
        let is_new = match self.account.bar {
            Some(newest) => {
                bar.time > newest || (bar.time == newest && bar.close != self.account.close)
            }
            None => true,
        };
        for order in &mut self.account.resting {
            order.after = order.after.max(bar.time);
        }
        self.account.jumps = false;
        self.see(bar);
        self.trade_all(bar, is_new);
    }

    fn see(&mut self, bar: &Bar) {
        self.account.bar = Some(bar.time);
        let close = bar
            .close
            .filter(|&close| self.account.steps_down(close).is_some());
        self.account.close = close.or(self.account.close);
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
            ..self.about(order.name)
        };
        self.answers.push(answer);
        if let Some(exit) = order.exit {
            self.place_exit(&order, size, (exit, bar));
        }
    }

    /// Places the stop or the target for the `size` that `entry` bought in `bar`. It counts as
    /// placed then, so it waits for the next closing price.
    ///
    /// If the price is past the stop already, it closes at the market.
    fn place_exit(&mut self, entry: &Order, size: i64, (exit, bar): (Exit, &Bar)) {
        let Some(name) = self.name_exit(entry.name) else {
            return;
        };
        let (limit, stop) = match exit {
            Exit::Stop(price) => (None, Some(price)),
            Exit::Target(price) => (Some(price), None),
        };
        let market = self.account.market;
        let is_past = |stop: i64| bar.close.is_some_and(|close| close <= market.price(stop));
        let order = Order {
            name,
            side: Side::Sell,
            size,
            limit,
            stop,
            reached: stop.is_some_and(is_past),
            life: Life::Until(UNTIL_CANCELLED),
            exit: None,
            worst: 1,
            costs: self.account.costs,
            after: bar.time,
            fresh: true,
            aside: false,
        };
        self.rest(order, None);
    }

    /// The name of the order that sells what the one called `entry` bought: its time, and its id
    /// with the first free multiple of 2^32. Its id is under 2^32, or that of what it replaced.
    fn name_exit(&mut self, entry: Name) -> Option<Name> {
        let names = &mut self.account.seen(entry.strategy).names;
        // One more try than there are names, so one of them is free.
        let free = (1_i64..).take(names.len() + 1).find_map(|turn| {
            let id = turn.checked_mul(OWN_IDS)?.checked_add(entry.id)?;
            let name = Name { id, ..entry };
            (!names.contains(&name)).then_some(name)
        })?;
        names.insert(free);
        Some(free)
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
        let bar = self.account.bar.unwrap_or(Time::MIN);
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
        order.after = order.after.max(bar);
        if cut.is_some() {
            let order = order.clone();
            self.say_resting(&order, cut);
        }
    }

    pub(super) fn refuse(&mut self, name: Name, reason: Reason) {
        let answer = Answer {
            reason: Some(reason),
            ..self.about(name)
        };
        self.answers.push(answer);
    }

    /// The answer that `order` ended without a fill.
    pub(super) fn ended(&mut self, order: &Order, reason: Reason) -> Answer {
        Answer {
            reason: Some(reason),
            ..self.about(order.name)
        }
    }

    /// Answers that `order` rests, and why it is smaller than it was, if it is.
    pub(super) fn say_resting(&mut self, order: &Order, cut: Option<Reason>) {
        let answer = Answer {
            remaining: order.side.signed(self.account.market.size(order.size)),
            reason: cut,
            ..self.about(order.name)
        };
        self.answers.push(answer);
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
            reason: None,
        }
    }
}

/// Whether the time of `order` is over at a bar that opened at `time`.
fn is_over(order: &Order, time: Time) -> bool {
    match order.life {
        Life::OneBar(bar) => bar.is_some_and(|bar| time > bar),
        Life::Until(until) => time > until,
    }
}

/// Where `order` fills at the prices of `bar` it may use, in steps, if it does.
fn price_for(order: &mut Order, bar: &Bar, market: Market) -> Option<i64> {
    let rested_before = bar.time > order.after;
    if order.aside || (order.fresh && !rested_before) {
        return None;
    }
    let shown = if rested_before {
        Shown::whole(bar)
    } else {
        Shown::closing(bar)
    };
    let done = trade(order, shown, market);
    if rested_before && done != Trade::Missing && order.life == Life::OneBar(None) {
        order.life = Life::OneBar(Some(bar.time));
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
        let more = size | 1 << bit;
        if more <= order.size && order.cost(price, more) <= cash {
            more
        } else {
            size
        }
    })
}
