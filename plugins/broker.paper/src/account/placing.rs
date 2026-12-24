//! Taking in a row: placing, replacing and cancelling an order.

use super::{Doing, MAX_AT_ONE_TIME, MAX_RESTING, OWN_IDS, ROOM_TO_SELL, Reason};
use crate::Time;
use crate::amounts::{MAX_STEPS, Side};
use crate::orders::{Asked, Life, Name, Order, Row};

impl Doing<'_> {
    /// Does what `row` asks for. A row without an id or a size is no order, and one with a name
    /// taken in before is skipped, since its answers couldn't be told apart.
    pub(super) fn take_in(&mut self, row: &Row, strategy: bool) {
        let Some(id) = row.id else {
            return;
        };
        if let Some(time) = row.cancels {
            let strategy = strategy || row.strategy;
            self.end(Name { strategy, time, id }, Reason::Cancelled);
            self.settle();
            return;
        }
        let Some(quantity) = row.quantity.filter(|&quantity| quantity != 0.0) else {
            return;
        };
        let name = Name {
            strategy,
            time: row.time,
            id,
        };
        let seen = self.account.seen(strategy);
        if seen.names.contains(&name) {
            return;
        }
        if row.time < seen.last_row {
            return self.refuse(name, Reason::Late);
        }
        let at_that_time = seen.names.iter().filter(|other| other.time == row.time);
        if at_that_time.count() >= MAX_AT_ONE_TIME {
            return self.refuse(name, Reason::TooMany);
        }
        seen.last_row = row.time;
        seen.names.insert(name);
        let placed = match row.replaces {
            Some(time) => self.replace(Name { time, ..name }, (name, row, quantity)),
            None if (0..OWN_IDS).contains(&id) => self.place((name, row, quantity), None),
            None => Err(Reason::Invalid),
        };
        if let Err(reason) = placed {
            self.refuse(name, reason);
        }
        self.settle();
    }

    /// Places the order in the place of the one called `old`, which stays if it can't.
    ///
    /// An order fills whole or ends, so there is never a part to take off the new one's size.
    fn replace(&mut self, old: Name, new: (Name, &Row, f64)) -> Result<(), Reason> {
        let at = self.account.position_of(old).ok_or(Reason::Gone)?;
        // Out of the way first, since the new one may use what the old one claims.
        let old = self.account.resting.remove(at);
        let is_same_side = new.2.is_sign_positive() == (old.side == Side::Buy);
        let answered = self.answers.len();
        let placed = if is_same_side {
            self.place(new, Some(&old))
        } else {
            Err(Reason::Invalid)
        };
        if placed.is_err() {
            self.account.resting.insert(at, old);
        } else {
            let ended = self.ended(&old, Reason::Replaced);
            self.answers.insert(answered, ended);
        }
        placed
    }

    /// Places the order of `row`, in the place of `old` if there is one.
    fn place(
        &mut self,
        (name, row, quantity): (Name, &Row, f64),
        old: Option<&Order>,
    ) -> Result<(), Reason> {
        let account = &*self.account;
        let last = account.last_price();
        let asked = Asked::read(row, quantity, (account.market, last)).ok_or(Reason::Invalid)?;
        if asked.size < account.market.smallest() {
            return Err(Reason::TooSmall);
        }
        let one_bar = Life::OneBar {
            placed: account.bar.unwrap_or(Time::MIN),
            bar: None,
        };
        let at_market = asked.limit.is_none() && asked.stop.is_none();
        let mut order = Order {
            name,
            side: asked.side,
            size: asked.size,
            limit: asked.limit,
            stop: asked.stop,
            reached: false,
            life: row.until.map_or(one_bar, Life::Until),
            stop_loss: asked.stop_loss,
            worst: self.worst_price(&asked)?,
            costs: account.costs,
            after: self.placed_in(name),
            fresh: true,
            aside: !at_market && old.is_some_and(|old| old.aside),
        };
        // Whatever rests, the user can get out. A replacement adds no order.
        let room = match order.side {
            Side::Buy => MAX_RESTING,
            Side::Sell if at_market => MAX_RESTING + 2 * ROOM_TO_SELL,
            Side::Sell => MAX_RESTING + ROOM_TO_SELL,
        };
        if old.is_none() && self.account.resting.len() >= room {
            return Err(Reason::TooMany);
        }
        let cut = match order.side {
            Side::Buy => self.check_buy(&order).map(|()| None)?,
            Side::Sell => self.cut_sale(&mut order)?,
        };
        self.rest(order, cut);
        Ok(())
    }

    /// The bar an order called `name` is placed in. A strategy that decided on the newest bar can
    /// send its row only later, and the bar it is dated by may not have arrived here.
    fn placed_in(&self, name: Name) -> Time {
        let newest = self.account.newest_time();
        if name.strategy {
            newest.max(name.time)
        } else {
            newest
        }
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
            .resting
            .iter()
            .filter(|other| other.side == Side::Buy);
        // Each part is at most `MAX_STEPS`, so the sum of all the orders fits.
        let coming: i64 = buys.map(|other| other.size).sum();
        if account.held + coming + order.size > MAX_STEPS {
            return Err(Reason::TooLarge);
        }
        if order.claimed_cash() > account.free_cash() {
            return Err(Reason::NoCash);
        }
        Ok(())
    }

    /// Cuts the sale `order` down to the coins it may use. One at the market sets others aside for
    /// what it lacks. Returns why it is smaller, if it is.
    ///
    /// One in the place of an order that was set aside is set aside too, and may be as large as it
    /// can be once nothing sells at the market any more.
    fn cut_sale(&mut self, order: &mut Order) -> Result<Option<Reason>, Reason> {
        let strategy = order.name.strategy;
        let (at_market, aside) = (order.is_market(), order.aside);
        let may_set_aside =
            |other: &Order| at_market && !other.is_market() && (!strategy || other.name.strategy);
        let leaves_out = |other: &Order| may_set_aside(other) || (aside && other.is_market());
        let sales = self
            .account
            .resting
            .iter()
            .filter(|other| other.side == Side::Sell);
        // What was set aside before is used only by an order that could set it aside itself.
        let claimed: i64 = sales
            .filter(|other| !leaves_out(other))
            .map(|other| other.size)
            .sum();
        let free = (self.account.held - claimed).max(0);
        if free == 0 {
            return Err(Reason::NothingFree);
        }
        if free < self.account.market.smallest() {
            return Err(Reason::TooSmall);
        }
        let cut = (order.size > free).then_some(Reason::CutToFree);
        order.size = order.size.min(free);
        // The newest goes first, until enough is free.
        let mut lacks = order.size - self.account.free_coins();
        for other in self.account.resting.iter_mut().rev() {
            if lacks > 0 && other.side == Side::Sell && !other.aside && may_set_aside(other) {
                other.aside = true;
                lacks -= other.size;
            }
        }
        Ok(cut)
    }

    /// Lets `order` rest, and says so.
    pub(super) fn rest(&mut self, order: Order, cut: Option<Reason>) {
        self.say_resting(&order, cut);
        self.account.resting.push(order);
    }
}
