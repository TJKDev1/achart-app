//! What the prices do to the orders that rest, and how an order ends.

use super::claims::claimed;
use super::{Answer, Doing, Reason};
use crate::amounts::{Market, Side, part_of, value};
use crate::orders::{Expired, Kind, Life, Name, OWN_IDS, Order, Row};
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
        // The older ones go first. So if the bar reaches both, a stop goes before the target beside
        // it, which was made after it or after what it replaced. A sale at the market in the place of
        // one of the two goes before the other, whichever that is.
        let is_later = |order: &Order| !(order.sells_at_market() && order.of.is_some());
        // An order placed meanwhile, such as a stop, waits for the next price.
        let resting = self.account.resting.iter();
        let mut turns: Vec<_> = resting.map(|order| (is_later(order), order.name)).collect();
        turns.sort_by_key(|&(is_later, name)| (name.strategy, is_later));
        let mut kept_back = Vec::new();
        for (_, name) in turns {
            let Some(at) = self.account.position_of(name) else {
                continue;
            };
            let market = self.account.market;
            let Some(order) = self.account.resting.get_mut(at) else {
                continue;
            };
            let claim = order.claim();
            if !counts || (order.is_target() && kept_back.contains(&claim)) {
                continue;
            }
            let was_reached = order.reached;
            if let Some(price) = price_for(order, bar, market) {
                self.fill(at, price, bar);
                self.settle(Time::MIN);
            } else if order.is_stop() && order.reached != was_reached {
                // The bar can't tell whether the price was at the target before the stop, so the
                // target goes on with the next closing price.
                kept_back.push(claim);
                let resting = self.account.resting.iter_mut();
                for order in resting.filter(|order| order.is_target() && order.is_on(claim)) {
                    order.after = order.after.max(bar.time);
                }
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
        if order.side == Side::Sell {
            self.sold_beside(&order, size);
            if self.account.held > 0 {
                self.cut_sales(order.name.strategy);
            }
        }
        self.place_exits(&order, size, bar);
    }

    /// What `sale` may sell now. One by hand has its coins. A strategy's that ends at once
    /// leaves what orders by hand and stops that were reached claim, which can be more than when it
    /// was placed, and a stop that was reached leaves what the user sells at the market.
    fn unclaimed_for(&self, sale: &Order) -> i64 {
        let is_last = sale.sells_what_is_left();
        let others = self.account.resting.iter();
        let kept = others.filter(|other| {
            !other.is_on(sale.claim())
                && if other.name.strategy {
                    is_last && other.is_stop() && other.is_market()
                } else {
                    is_last || other.sells_at_market()
                }
        });
        self.account.held - claimed(kept)
    }

    /// Cuts the sales that rest down to what is held, after one from the input `strategy` names sold
    /// a part of it. Those that are set aside are cut too, so all have their coins once they are
    /// taken back.
    fn cut_sales(&mut self, strategy: bool) {
        for claim in self.claims_to_cut(strategy) {
            // What a strategy sells at once may count on the same coins as an order by hand, which
            // isn't cut for it.
            let sales = self.account.alive(self.at).filter(|order| {
                // A sale at the market is cut when it trades.
                !order.sells_at_market() && (claim.of.strategy || !order.sells_what_is_left())
            });
            let excess = claimed(sales) - self.account.held;
            for name in self.sales_on(claim.of, |order| order.gives_way(strategy)) {
                self.cut(name, claim.size - excess, Reason::NothingFree);
            }
        }
    }

    /// Cuts the order called `name` down to `left`, or ends it for `reason` if that is too small.
    pub(super) fn cut(&mut self, name: Name, left: i64, reason: Reason) {
        let smallest = self.account.market.smallest();
        let order = self.account.order_mut(name);
        let Some(order) = order.filter(|order| order.size > left) else {
            return;
        };
        if left < smallest {
            self.end(name, reason);
        } else {
            order.size = left;
            let order = order.clone();
            self.say_resting(&order, Some(Reason::CutToFree));
        }
    }

    /// Places the stop and the target that `entry` asks for, for the `size` it bought in `bar`. They
    /// count as placed then, so they wait for the next closing price.
    ///
    /// If the price is past the stop already, that closes at the market.
    fn place_exits(&mut self, entry: &Order, size: i64, bar: &Bar) {
        // Nor do they see a bar from before their order by hand (see `place`).
        let newest = self.account.newest_time();
        let exit = Order {
            age: 0,
            side: Side::Sell,
            size,
            asked: size,
            limit: None,
            stop: None,
            reached: false,
            life: Life::Until(UNTIL_CANCELLED),
            stop_loss: None,
            take_profit: None,
            worst: 1,
            costs: self.account.costs,
            after: if entry.name.strategy {
                newest
            } else {
                newest.max(entry.after)
            },
            fresh: true,
            aside: false,
            of: Some(entry.name.time),
            kind: Kind::Other,
            ..entry.clone()
        };
        if let Some(price) = entry.stop_loss {
            let stop = self.account.market.price(price);
            self.place_stop(&Order {
                stop: Some(price),
                reached: bar.close.is_some_and(|close| close <= stop),
                ..exit.clone()
            });
        }
        if let Some(price) = entry.take_profit {
            self.place_target(price, &exit);
        }
    }

    /// Places `stop`, which came with an order and still has the name of that one.
    fn place_stop(&mut self, stop: &Order) {
        let entry = stop.name;
        let seen = self.account.seen(entry.strategy);
        if let Some(id) = stop.stop_id.or_else(|| seen.stop_id(entry)) {
            let name = Name { id, ..entry };
            seen.names.insert(name);
            self.place_exit(Order {
                name,
                stop_id: None,
                ..stop.clone()
            });
        }
    }

    /// Places a target at `price` on the claim of `like`, and as that one otherwise.
    pub(super) fn place_target(&mut self, price: i64, like: &Order) {
        let entry = like.claim();
        let seen = self.account.seen(entry.strategy);
        let Some(id) = seen.target_id(entry, like.target_id) else {
            return;
        };
        let name = Name { id, ..entry };
        seen.names.insert(name);
        self.place_exit(Order {
            name,
            limit: Some(price),
            stop: None,
            reached: false,
            stop_id: None,
            kind: Kind::Target,
            ..like.clone()
        });
        // While a row of its time can come, its name is known without this.
        let expired = self.account.expired.iter_mut();
        let expired = expired.map(|expired| &mut expired.order);
        let known = self.account.resting.iter_mut().chain(expired);
        for order in known.filter(|order| order.is_on(entry) && order.target_id.is_some()) {
            order.target_id = Some(id + 2 * OWN_IDS);
        }
    }

    fn place_exit(&mut self, mut order: Order) {
        order.age = self.account.next_age();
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
        if !self.account.resting.iter().any(|order| order.aside) {
            return;
        }
        let after = self.account.newest_time().max(since);
        // The one that would be cut last comes back first.
        for claim in self.claims_to_cut(false).into_iter().rev() {
            let strategy = claim.of.strategy;
            // It needs its coins beside the others that count on theirs. An order by hand never gives
            // way to a strategy's, and can have the coins of one that sells what is left.
            let counts = |order: &&Order| {
                order.is_on(claim.of)
                    || (!order.aside
                        && (strategy || !order.name.strategy || !order.sells_what_is_left()))
            };
            if claimed(self.account.alive(self.at).filter(counts)) > self.account.held {
                continue;
            }
            for name in self.sales_on(claim.of, |order| order.aside) {
                if let Some(order) = self.account.order_mut(name) {
                    order.aside = false;
                    // That counts as placing it, so it waits for the next closing price.
                    order.fresh = true;
                    order.after = order.after.max(after);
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
