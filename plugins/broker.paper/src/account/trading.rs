//! What the prices do to the orders that rest, and how an order ends.

use super::{Answer, Doing, Reason};
use crate::amounts::{Market, Side, part_of, value};
use crate::orders::{Expired, Life, Name, Order, Row};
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
                    } else if self.account.shows(bar.time) {
                        let bar = bar.known(self.account.market);
                        self.see(&bar);
                        self.expire(bar.time - 1);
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
        // When the last bar of an order ended isn't known here, only when it opened.
        self.expire(Time::MIN);
        self.trade_all(&bar, is_new);
    }

    /// Ends the orders whose time is over at the bar shown, before any trades there, since they
    /// claim nothing any more. Their last bar went on until `end`, if that is known.
    fn expire(&mut self, end: Time) {
        let at = self.at;
        let resting = &mut self.account.resting;
        let over: Vec<_> = resting.extract_if(.., |order| order.is_over(at)).collect();
        for order in over {
            let ended = self.ended(&order, Reason::Expired);
            self.answers.push(ended);
            // A strategy dates its rows by the bar, and the user by the clock during it.
            let end = if order.name.strategy { Time::MIN } else { end };
            if order.side == Side::Sell
                && let Some(last) = order.last_bar()
            {
                let last = last.max(end);
                self.account.expired.push(Expired { order, last });
            }
        }
        self.settle(Time::MIN);
    }

    fn see(&mut self, bar: &Bar) {
        self.at = bar.time;
        self.account.bar = Some(bar.time);
        self.account.close = bar.close.or(self.account.close);
        let newest = self.account.newest;
        if newest.is_none_or(|(newest, _)| bar.time >= newest) {
            let before = newest.filter(|(newest, _)| *newest == bar.time);
            let close = bar.close.or(before.and_then(|(_, close)| close));
            self.account.newest = Some((bar.time, close));
        }
    }

    /// Lets the orders trade at `bar` if it `counts`, those by hand before those of a strategy
    /// (engine ADR 0105).
    fn trade_all(&mut self, bar: &Bar, counts: bool) {
        // An order placed meanwhile, such as a stop, waits for the next price.
        let mut names: Vec<_> = self
            .account
            .resting
            .iter()
            .map(|order| order.name)
            .collect();
        names.sort_by_key(|name| name.strategy);
        for name in names {
            let Some(at) = self.account.position_of(name) else {
                continue;
            };
            let market = self.account.market;
            let Some(order) = self.account.resting.get_mut(at) else {
                continue;
            };
            if counts && let Some(price) = price_for(order, bar, market) {
                self.fill(at, price, bar);
                self.settle(Time::MIN);
            }
        }
    }

    /// Fills the order at `at` in the list at `price`, all of it or what the cash pays for or no
    /// order by hand claims.
    fn fill(&mut self, at: usize, price: i64, bar: &Bar) {
        let order = self.account.resting.remove(at);
        let (size, cut, ends) = match order.side {
            Side::Buy => {
                let size = affordable(&order, price, self.account.free_cash(self.at));
                (size, Reason::CutToCash, Reason::NoCash)
            }
            Side::Sell => {
                let size = order.size.min(self.unclaimed_for(&order));
                (size, Reason::CutToFree, Reason::NothingFree)
            }
        };
        if size < self.account.market.smallest() {
            let ended = self.ended(&order, ends);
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
            reason: (size < order.size).then_some(cut),
            ..self.about_order(&order)
        };
        self.answers.push(answer);
        if order.side == Side::Sell && self.account.held > 0 {
            self.cut_sales(order.name.strategy);
        }
        if let Some(price) = order.stop_loss {
            self.place_stop(&order, size, (price, bar));
        }
    }

    /// What `sale` may sell now. One by hand has its coins. A strategy's that ends at once
    /// leaves what orders by hand and stops that were reached claim, which can be more than when it
    /// was placed, and a stop that was reached leaves what the user sells at the market.
    fn unclaimed_for(&self, sale: &Order) -> i64 {
        let is_last = sale.sells_what_is_left();
        let others = self.account.resting.iter();
        let kept = others.filter(|other| {
            other.side == Side::Sell
                && if other.name.strategy {
                    is_last && other.is_stop() && other.is_market()
                } else {
                    is_last || other.sells_at_market()
                }
        });
        self.account.held - kept.map(|other| other.size).sum::<i64>()
    }

    /// Cuts the sales that rest down to what is held, after one from the input `strategy` names sold
    /// a part of it. Those that are set aside are cut too, so all have their coins once they are
    /// taken back.
    fn cut_sales(&mut self, strategy: bool) {
        for (name, size) in self.sales_to_cut(strategy) {
            // What a strategy sells at once may count on the same coins as an order by hand, which
            // isn't cut for it.
            let claims = self.account.alive(self.at).filter(|order| {
                // A sale at the market is cut when it trades.
                let is_claim = order.side == Side::Sell && !order.sells_at_market();
                is_claim && (name.strategy || !order.sells_what_is_left())
            });
            let claimed: i64 = claims.map(|order| order.size).sum();
            if claimed <= self.account.held {
                continue;
            }
            let left = size - (claimed - self.account.held);
            if left < self.account.market.smallest() {
                self.end(name, Reason::NothingFree);
            } else if let Some(order) = self.account.order_mut(name) {
                order.size = left;
                let order = order.clone();
                self.say_resting(&order, Some(Reason::CutToFree));
            }
        }
    }

    /// The sales that give way to one at the market from the input `strategy` names, with their
    /// sizes and in that order (engine ADR 0105): first those of the same input, since what it sells
    /// is most likely its own. Of each input a stop goes after the others, so what is left keeps
    /// it, and the newest goes first.
    pub(super) fn sales_to_cut(&self, strategy: bool) -> Vec<(Name, i64)> {
        let resting = self.account.alive(self.at).rev();
        let mut sales: Vec<_> = resting.filter(|order| order.gives_way(strategy)).collect();
        // It keeps the order of those that are equal.
        sales.sort_by_key(|order| (order.name.strategy != strategy, order.is_stop()));
        let sales = sales.into_iter().map(|order| (order.name, order.size));
        sales.collect()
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
        // Nor does it see a bar from before its order by hand (see `place`).
        let newest = self.account.newest_time();
        let after = if name.strategy {
            newest
        } else {
            newest.max(entry.after)
        };
        let order = Order {
            name,
            age: self.account.next_age(),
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
            after,
            fresh: true,
            aside: false,
            of: Some(entry.name.time),
        };
        self.say_resting(&order, None);
        self.account.rest(order);
    }

    /// Ends the order called `name`, if it rests. If its time is over, that is why (engine ADR 0105).
    pub(super) fn end(&mut self, name: Name, reason: Reason) {
        if let Some(at) = self.account.position_of(name) {
            let order = self.account.resting.remove(at);
            let reason = if order.is_over(self.at) {
                Reason::Expired
            } else {
                reason
            };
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
    /// back each that was set aside once it has its coins beside the sales at the market that still
    /// wait. The user does that at the time `since`, and may have seen bars the account doesn't know.
    pub(super) fn settle(&mut self, since: Time) {
        if self.account.held == 0 {
            self.end_all(Reason::Closed, |order| order.side == Side::Sell);
            self.account.expired.clear();
        }
        let account = &*self.account;
        if !account.resting.iter().any(|order| order.aside) {
            return;
        }
        let sales = || {
            let alive = account.alive(self.at);
            alive.filter(|order| order.side == Side::Sell)
        };
        let live = || sales().filter(|order| !order.sells_at_market() && !order.aside);
        let mut claimed: i64 = live().map(|order| order.size).sum();
        // An order by hand can have the coins of these too, also of one that comes back here.
        let left_over = live().filter(|order| order.sells_what_is_left());
        let mut left_over: i64 = left_over.map(|order| order.size).sum();
        let [by_hand, by_strategy] = [false, true].map(|strategy| -> i64 {
            let waits = |order: &&Order| order.sells_at_market() && order.name.strategy == strategy;
            sales().filter(waits).map(|order| order.size).sum()
        });
        let after = account.newest_time().max(since);
        // The one that would be cut last comes back first.
        for (name, size) in self.sales_to_cut(false).into_iter().rev() {
            // An order by hand never gives way to a strategy's.
            let waiting = by_hand
                + if name.strategy {
                    by_strategy
                } else {
                    -left_over
                };
            if claimed + waiting + size > self.account.held {
                continue;
            }
            if let Some(order) = self.account.order_mut(name)
                && order.aside
            {
                order.aside = false;
                // That counts as placing it, so it waits for the next closing price.
                order.fresh = true;
                order.after = order.after.max(after);
                claimed += size;
                if order.sells_what_is_left() {
                    left_over += size;
                }
            }
        }
    }

    /// Refuses the `row` that asks for an order called `name`.
    pub(super) fn refuse(&mut self, name: Name, row: &Row, reason: Reason) {
        let known = |number: Option<f64>| number.filter(|number| number.is_finite());
        // What it was to replace says what it would have been.
        let old = row.replaces.and_then(|time| {
            let old = Name { time, ..name };
            let expired = self.account.expired.iter().map(|expired| &expired.order);
            let mut known = self.account.resting.iter().chain(expired);
            known.find(|order| order.name == old)
        });
        let (closes, of) = row.refused(old.map(|old| (old.side == Side::Sell, old.of)));
        let answer = Answer {
            asked: known(row.quantity),
            limit: known(row.limit),
            stop: known(row.stop),
            closes,
            of,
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
            of: order.of,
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
            of: None,
            reason: None,
        }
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
