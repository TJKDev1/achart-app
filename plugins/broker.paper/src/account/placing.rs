//! Taking in a row: placing, replacing and cancelling an order.

use super::claims::claimed;
use super::{Doing, MAX_AT_ONE_TIME, MAX_RESTING, ROOM_TO_SELL, Reason};
use crate::Time;
use crate::amounts::{MAX_STEPS, Side};
use crate::orders::{Asked, Expired, Kind, Life, Name, OWN_IDS, Order, Row};

impl Doing<'_> {
    /// Does what `row` asks for. A row without an id or a size is no order, and one with a name
    /// taken in before is skipped, since its answers couldn't be told apart.
    pub(super) fn take_in(&mut self, row: &Row, strategy: bool) {
        let Some(id) = row.id else {
            return;
        };
        let since = self.known_since(strategy);
        if let Some(time) = row.cancels {
            let strategy = strategy || row.strategy;
            return self.cancel(Name { strategy, time, id }, since);
        }
        let Some(quantity) = row.quantity.filter(|&quantity| quantity != 0.0) else {
            return;
        };
        let name = Name {
            strategy,
            time: row.time,
            id,
        };
        let seen = self.account.seen_mut(strategy);
        if seen.names.contains(&name) {
            return;
        }
        if row.late || row.time < seen.last_row {
            return self.refuse(name, row, Reason::Late);
        }
        let at_that_time = seen.names.iter().filter(|other| other.time == row.time);
        if at_that_time.count() >= MAX_AT_ONE_TIME {
            return self.refuse(name, row, Reason::TooMany);
        }
        seen.last_row = row.time;
        seen.names.insert(name);
        let placed = match row.replaces {
            Some(time) => self.replace(Name { time, ..name }, (name, row, quantity)),
            None if (0..OWN_IDS).contains(&id) => self.place((name, row, quantity), None),
            None => Err(Reason::Invalid),
        };
        if let Err(reason) = placed {
            self.refuse(name, row, reason);
        }
        self.settle(since);
    }

    /// The time up to which the one who gives a row may know bars that the account doesn't: now for
    /// one by hand. A strategy knows only those that the account was shown.
    fn known_since(&self, strategy: bool) -> Time {
        if strategy { Time::MIN } else { self.now }
    }

    /// Cancels the order called `name`, unless its time is over. That one ends as expired, and a row
    /// that was decided on before can still move it, so a stop is kept rather than lost (engine ADR
    /// 0105).
    fn cancel(&mut self, name: Name, since: Time) {
        let is_over = |order: &Order| order.name == name && order.is_over(self.at);
        if !self.account.resting.iter().any(is_over) {
            self.end(name, Reason::Cancelled);
            self.settle(since);
        }
    }

    /// Places the order in the place of the one called `old`, which stays if it can't.
    fn replace(&mut self, old: Name, new: (Name, &Row, f64)) -> Result<(), Reason> {
        let Some(at) = self.account.position_of(old) else {
            return self.replace_expired(old, new);
        };
        // Out of the way first, since the new one may use what the old one claims.
        let old = self.account.resting.remove(at);
        let answered = self.answers.len();
        // Its time can be over in the bar the row came with, though its end isn't told yet.
        let is_gone = old.is_over(self.at) && !old.can_be_replaced(new.1.time);
        let placed = if is_gone {
            Err(Reason::Gone)
        } else {
            self.place_instead(new, &old, true)
        };
        if placed.is_err() {
            self.account.resting.insert(at, old);
        } else {
            let ended = self.ended(&old, Reason::Replaced);
            self.answers.insert(answered, ended);
        }
        placed
    }

    /// The same for one that has expired. Its end was told already.
    fn replace_expired(&mut self, old: Name, new: (Name, &Row, f64)) -> Result<(), Reason> {
        let mut expired = self.account.expired.iter();
        let is_old = |expired: &Expired| expired.order.name == old && new.1.time <= expired.last;
        let at = expired.position(is_old).ok_or(Reason::Gone)?;
        let old = self.account.expired.remove(at);
        let placed = self.place_instead(new, &old.order, false);
        if placed.is_err() {
            self.account.expired.insert(at, old);
        }
        placed
    }

    /// Places the new order if it trades the same way as the old one. On a spot market a sale only
    /// closes and a buy only opens, so neither can take the place of the other (engine ADR 0105).
    /// `rested` says whether the old one still did.
    fn place_instead(
        &mut self,
        new: (Name, &Row, f64),
        old: &Order,
        rested: bool,
    ) -> Result<(), Reason> {
        if new.2.is_sign_positive() == (old.side == Side::Buy) {
            self.place(new, Some((rested, old)))
        } else {
            Err(Reason::Invalid)
        }
    }

    /// Places the order of `row`, in the place of `old` if there is one, which comes with whether it
    /// still rested.
    fn place(
        &mut self,
        (name, row, quantity): (Name, &Row, f64),
        old: Option<(bool, &Order)>,
    ) -> Result<(), Reason> {
        let since = self.known_since(name.strategy);
        let account = &*self.account;
        let last = account.last_price();
        let asked = Asked::read(row, quantity, (account.market, last)).ok_or(Reason::Invalid)?;
        let at_market = asked.limit.is_none() && asked.stop.is_none();
        let is_stop = asked.side == Side::Sell && asked.stop.is_some();
        // That its time is over goes before any other reason. The old order stays if there is one, so
        // the new one is refused, and ends otherwise (engine ADR 0105).
        let life = self
            .life_of((name, row), old.map(|(_, old)| old).filter(|_| !at_market))
            .ok_or(if old.is_some() {
                Reason::Late
            } else {
                Reason::Expired
            })?;
        // A sale stays on the claim of the old one. What a buy will buy has exits of its own.
        let old_sale = old.map(|(_, old)| old).filter(|old| old.side == Side::Sell);
        let size = self.size_of(&asked, name.time, old_sale)?;
        let mut order = Order {
            name,
            age: old.map_or_else(|| account.next_age(), |(_, old)| old.age),
            side: asked.side,
            size,
            asked: asked.size,
            limit: asked.limit,
            stop: asked.stop,
            reached: false,
            life,
            stop_loss: asked.stop_loss,
            stop_id: None,
            take_profit: asked.take_profit.filter(|_| asked.side == Side::Buy),
            target_id: old_sale.and_then(|old| old.target_id),
            worst: self.worst_price(&asked)?,
            costs: account.costs,
            // After a restart a bar can come that was on before the order, and is newer than all the
            // account knows. The user, who saw it, asked by now at the latest, whatever the row says.
            after: account.newest_time().max(name.time).max(since),
            fresh: true,
            aside: !at_market && old.is_some_and(|(_, old)| old.aside),
            of: old
                .and_then(|(_, old)| old.of)
                .or(is_stop.then_some(name.time)),
            kind: if old_sale.is_some_and(Order::is_target) {
                Kind::Target
            } else {
                Kind::Other
            },
        };
        let target = asked.take_profit.filter(|_| is_stop);
        if !self.may_have_exits(&order, target, old_sale) {
            return Err(Reason::Invalid);
        }
        if !self.has_room_for(&order, target, old) {
            return Err(Reason::TooMany);
        }
        let cut = match order.side {
            Side::Buy => self.check_buy(&order).map(|()| None)?,
            Side::Sell => self.cut_sale(&mut order, old.map(|(_, old)| old.size))?,
        };
        self.say_resting(&order, cut);
        self.account.resting.push(order.clone());
        if let Some(price) = target {
            self.put_target(price, &order);
        }
        Ok(())
    }

    /// The size of the order that a row dated `time` `asked` for, in the place of the `old` sale if
    /// it takes the place of one.
    ///
    /// An order fills whole, so only what the sale beside the old one sold since then comes off. Where
    /// that isn't known any more, the order gets no more than the old one had left, which every such
    /// sale was taken off. A refusal could cost the stop, if this is the last bar of the old one.
    fn size_of(&self, asked: &Asked, time: Time, old: Option<&Order>) -> Result<i64, Reason> {
        let sold = self.account.sold.iter();
        let since =
            sold.filter(|sold| sold.time >= time && old.is_some_and(|old| old.is_on(sold.of)));
        let size = since.fold(asked.size, |left, sold| sold.left_of(left));
        // An order that came with no other and is no stop never had a sale beside it.
        let unknown = old.filter(|old| {
            old.of.is_some() && time <= self.account.seen(old.name.strategy).forgotten
        });
        let size = unknown.map_or(size, |old| old.size.min(size));
        if size == 0 && asked.size > 0 {
            return Err(Reason::Gone);
        }
        if size < self.account.market.smallest() {
            return Err(Reason::TooSmall);
        }
        Ok(size)
    }

    /// Whether `order` may rest too, and a new `target` beside it. Whatever rests, the user can get
    /// out. One in the place of `old` adds none, and a buy counts as the exits it will have.
    fn has_room_for(
        &self,
        order: &Order,
        target: Option<i64>,
        old: Option<(bool, &Order)>,
    ) -> bool {
        let room = match order.side {
            Side::Buy => MAX_RESTING,
            Side::Sell if order.sells_at_market() => MAX_RESTING + 2 * ROOM_TO_SELL,
            Side::Sell => MAX_RESTING + ROOM_TO_SELL,
        };
        let old_places = old.map_or(0, |(rested, old)| if rested { old.places() } else { 0 });
        let beside = target.filter(|_| self.target_on(order.claim()).is_none());
        let places = order.places() + usize::from(beside.is_some());
        // The old one is out of the list already.
        let taken: usize = self.account.resting.iter().map(Order::places).sum();
        places <= old_places || taken + places <= room
    }

    /// Whether `new` can have the target it asks for, and be on the claim of the `old` sale if it
    /// takes the place of one. There, at most one stop and one target may rest (engine ADR 0105).
    fn may_have_exits(&self, new: &Order, target: Option<i64>, old: Option<&Order>) -> bool {
        // The target of a stop that ends with its bar would outlive it.
        let is_kept = target.is_none() || matches!(new.life, Life::Until(_));
        let is_second = |other: &Order| {
            let stops = new.is_stop() || old.is_some_and(Order::is_stop);
            let was_target = old.is_some_and(Order::is_target);
            (other.is_stop() && stops) || (other.is_target() && was_target)
        };
        is_kept && self.sales_on(new.claim(), is_second).is_empty()
    }

    /// The target that rests on the claim `of`.
    fn target_on(&self, of: Name) -> Option<Name> {
        let targets = self.sales_on(of, Order::is_target);
        targets.first().copied()
    }

    /// Moves the target beside `stop` to `price`, or places one that lives as long as the stop.
    fn put_target(&mut self, price: i64, stop: &Order) {
        let Some(name) = self.target_on(stop.claim()) else {
            return self.place_target(price, stop);
        };
        if let Some(target) = self.account.order_mut(name) {
            target.limit = Some(price);
            // As any order that is placed, it waits for the next closing price.
            target.fresh = true;
            target.after = target.after.max(stop.after);
            let target = target.clone();
            self.say_resting(&target, None);
        }
    }

    /// How long the order of `row` lives, or `None` if that is over already.
    ///
    /// Without an `until` it lives for one bar. In the place of a stop or a target it lives as long as
    /// that one, so a row that moves a stop and leaves `until` out doesn't end it with the next bar.
    fn life_of(&self, (name, row): (Name, &Row), old: Option<&Order>) -> Option<Life> {
        let of_exit = old.filter(|old| old.is_stop() || old.is_target());
        let kept = match of_exit.map(|old| old.life) {
            Some(Life::Until(until)) => Some(until),
            Some(Life::OneBar { .. }) | None => None,
        };
        // The clock is past the bar shown, which `until` names by the time it opened. So a row by hand
        // goes by its own time only while it isn't known which bar is on.
        let now = if name.strategy || self.account.jumps {
            self.at.max(row.time)
        } else {
            self.at
        };
        if let Some(until) = row.until.or(kept) {
            return (until >= now).then_some(Life::Until(until));
        }
        let account = &*self.account;
        // After a gap it isn't known which bar is on, so its own is the first that arrives.
        let shown = account.bar.filter(|_| !account.jumps);
        Some(Life::OneBar {
            placed: name.placed_in(shown.unwrap_or(Time::MAX)),
            bar: None,
        })
    }

    /// The price a buy counts with: the limit, or else the stop or the last closing price with the
    /// slippage. A sale claims no cash, so any price does.
    fn worst_price(&self, asked: &Asked) -> Result<i64, Reason> {
        if asked.side == Side::Sell {
            return Ok(1);
        }
        let account = &*self.account;
        let price = asked.stop.or(account.last_price());
        let slipped = price.map(|price| account.costs.slipped(price, asked.side));
        asked.limit.or(slipped).ok_or(Reason::NoPrice)
    }

    fn check_buy(&self, order: &Order) -> Result<(), Reason> {
        let account = &*self.account;
        let buys = account
            .alive(self.at)
            .filter(|other| other.side == Side::Buy);
        // Each part is at most `MAX_STEPS`, so the sum of all the orders fits.
        let coming: i64 = buys.map(|other| other.size).sum();
        if account.held + coming + order.size > MAX_STEPS {
            return Err(Reason::TooLarge);
        }
        if order.claimed_cash() > account.free_cash(self.at) {
            return Err(Reason::NoCash);
        }
        Ok(())
    }

    /// Cuts the sale `order` down to the coins it may use. One at the market sets others aside for
    /// what it lacks. Returns why it is smaller, if it is.
    ///
    /// One in the place of an order that was set aside may be as large as that one, which would come
    /// back whole. For more it needs coins that no sale at the market waits to sell. The sale beside
    /// it counts on the same coins as it does.
    fn cut_sale(&mut self, order: &mut Order, old: Option<i64>) -> Result<Option<Reason>, Reason> {
        let (strategy, own) = (order.name.strategy, order.claim());
        let at_market = order.is_market();
        let account = &*self.account;
        // Orders by hand go first, so a strategy's sale that ends at once has only what they leave
        // it. One at the market sets aside those of them that wait for a price.
        let goes_later = |other: &Order| {
            !strategy && other.sells_what_is_left() && (!at_market || other.sells_at_market())
        };
        // What was set aside before is used only by an order that could set it aside itself.
        let leaves_out =
            |other: &Order| goes_later(other) || (at_market && other.gives_way(strategy));
        let sales = || {
            let alive = account.alive(self.at);
            alive.filter(|other| !other.is_on(own))
        };
        let mut free = (account.held - claimed(sales().filter(|other| !leaves_out(other)))).max(0);
        if let Some(old) = old.filter(|_| order.aside) {
            let sales = sales().filter(|other| !other.sells_at_market() && !goes_later(other));
            let beside = account.alive(self.at).filter(|other| other.is_on(own));
            free = free.max(old.max(claimed(beside)).min(account.held - claimed(sales)));
        }
        if free == 0 {
            return Err(Reason::NothingFree);
        }
        if free < account.market.smallest() {
            return Err(Reason::TooSmall);
        }
        let cut = (order.size > free).then_some(Reason::CutToFree);
        order.size = order.size.min(free);
        if !at_market {
            return Ok(cut);
        }
        // In the order in which they are cut once it fills, until enough is free.
        let live = claimed(sales().filter(|other| !other.aside && !goes_later(other)));
        let mut lacks = order.size - (account.held - live);
        for claim in self.claims_to_cut(strategy) {
            let gives_way = |other: &Order| !other.aside && other.gives_way(strategy);
            let names = self.sales_on(claim.of, gives_way);
            if lacks <= 0 || claim.of == own || names.is_empty() {
                continue;
            }
            lacks -= claim.size - claim.kept;
            for name in names {
                if let Some(other) = self.account.order_mut(name) {
                    // One that was reached waits for the same price, and is cut before it trades.
                    other.aside = !other.is_market();
                }
            }
        }
        Ok(cut)
    }
}
