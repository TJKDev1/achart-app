//! The account and its answers as bytes.

use std::collections::BTreeSet;

use super::{Account, Answer, Reason, Seen};
use crate::amounts::{Costs, Market, Side};
use crate::ledger::{Reader, Unreadable, Writer};
use crate::orders::{Expired, Life, Name, Order};

impl Account {
    pub(crate) fn write(&self, to: &mut Writer) {
        self.market.write(to);
        self.costs.write(to);
        to.put(self.start.to_le_bytes());
        to.put(self.cash.to_le_bytes());
        to.int(self.held);
        to.put(self.paid.0.to_le_bytes());
        to.int(self.paid.1);
        to.list(&self.resting, |to, order| order.write(to));
        to.list(&self.expired, |to, expired| {
            expired.order.write(to);
            to.int(expired.last);
        });
        for seen in [&self.by_hand, &self.by_strategy] {
            to.int(seen.last_row);
            to.int(seen.last_answer);
            // The others are those of the resting orders. All of these have the time of the last row.
            let ended = seen
                .names
                .iter()
                .filter(|&&name| self.position_of(name).is_none());
            to.list(ended, |to, name| to.int(name.id));
        }
        to.maybe(self.bar, Writer::int);
        to.maybe(self.close, Writer::float);
        to.maybe(self.newest, |to, (time, close)| {
            to.int(time);
            to.maybe(close, Writer::float);
        });
    }

    /// The account as it was, but for a gap: what the feed sent meanwhile is unknown, so nothing
    /// fills at a price that arrived in between.
    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        let market = Market::read(from)?;
        let costs = Costs::read(from)?;
        let start = from.take().map(i128::from_le_bytes)?;
        let cash = from.take().map(i128::from_le_bytes)?;
        let held = from.int()?;
        let paid = (from.take().map(i128::from_le_bytes)?, from.int()?);
        let resting = from.list(Order::read)?;
        let expired = from.list(|from| {
            Ok(Expired {
                order: Order::read(from)?,
                last: from.int()?,
            })
        })?;
        let by_hand = Seen::read(from, false, &resting)?;
        let by_strategy = Seen::read(from, true, &resting)?;
        Ok(Self {
            market,
            costs,
            start,
            cash,
            held,
            paid,
            resting,
            expired,
            by_hand,
            by_strategy,
            bar: from.maybe(Reader::int)?,
            close: from.maybe(Reader::float)?,
            newest: from.maybe(|from| Ok((from.int()?, from.maybe(Reader::float)?)))?,
            jumps: true,
        })
    }
}

impl Seen {
    fn read(from: &mut Reader<'_>, strategy: bool, resting: &[Order]) -> Result<Self, Unreadable> {
        let last_row = from.int()?;
        let last_answer = from.int()?;
        let ended = from.list(Reader::int)?.into_iter().map(|id| Name {
            strategy,
            time: last_row,
            id,
        });
        let resting = resting.iter().map(|order| order.name);
        let names: BTreeSet<_> = resting
            .filter(|name| name.strategy == strategy)
            .chain(ended)
            .collect();
        Ok(Self {
            last_row,
            last_answer,
            names,
        })
    }
}

impl Order {
    fn write(&self, to: &mut Writer) {
        self.name.write(to);
        to.int(self.age);
        to.flag(self.side == Side::Buy);
        to.int(self.size);
        to.int(self.asked);
        to.maybe(self.limit, Writer::int);
        to.maybe(self.stop, Writer::int);
        to.flag(self.reached);
        match self.life {
            Life::OneBar { placed, bar } => {
                to.flag(true);
                to.int(placed);
                to.maybe(bar, Writer::int);
            }
            Life::Until(until) => {
                to.flag(false);
                to.int(until);
            }
        }
        to.maybe(self.stop_loss, Writer::int);
        to.maybe(self.stop_id, Writer::int);
        to.int(self.worst);
        self.costs.write(to);
        to.int(self.after);
        to.flag(self.aside);
        to.maybe(self.of, Writer::int);
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        Ok(Self {
            name: Name::read(from)?,
            age: from.int()?,
            side: if from.flag()? { Side::Buy } else { Side::Sell },
            size: from.int()?,
            asked: from.int()?,
            limit: from.maybe(Reader::int)?,
            stop: from.maybe(Reader::int)?,
            reached: from.flag()?,
            life: if from.flag()? {
                Life::OneBar {
                    placed: from.int()?,
                    bar: from.maybe(Reader::int)?,
                }
            } else {
                Life::Until(from.int()?)
            },
            stop_loss: from.maybe(Reader::int)?,
            stop_id: from.maybe(Reader::int)?,
            worst: from.int()?,
            costs: Costs::read(from)?,
            after: from.int()?,
            // It is in the step that placed it only, and a save comes after that.
            fresh: false,
            aside: from.flag()?,
            of: from.maybe(Reader::int)?,
        })
    }
}

impl Answer {
    /// Without what still rests, since only the last answer to an order is kept.
    fn write(&self, to: &mut Writer) {
        self.name.write(to);
        to.int(self.time);
        to.float(self.quantity);
        to.maybe(self.price, Writer::float);
        to.float(self.fee);
        to.maybe(self.asked, Writer::float);
        to.maybe(self.limit, Writer::float);
        to.maybe(self.stop, Writer::float);
        to.flag(self.closes);
        to.maybe(self.of, Writer::int);
        to.maybe(self.reason, |to, reason| to.put([reason as u8]));
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        Ok(Self {
            name: Name::read(from)?,
            time: from.int()?,
            quantity: from.float()?,
            price: from.maybe(Reader::float)?,
            remaining: 0.0,
            fee: from.float()?,
            asked: from.maybe(Reader::float)?,
            limit: from.maybe(Reader::float)?,
            stop: from.maybe(Reader::float)?,
            closes: from.flag()?,
            of: from.maybe(Reader::int)?,
            reason: from.maybe(|from| {
                let [place] = from.take()?;
                let reason = Reason::ALL.get(usize::from(place));
                reason.copied().ok_or(Unreadable::Damaged)
            })?,
        })
    }

    pub(crate) fn write_all(answers: &[Self], to: &mut Writer) {
        to.list(answers, |to, answer| answer.write(to));
    }

    pub(crate) fn read_all(from: &mut Reader<'_>) -> Result<Vec<Self>, Unreadable> {
        from.list(Self::read)
    }
}

impl Name {
    fn write(self, to: &mut Writer) {
        to.flag(self.strategy);
        to.int(self.time);
        to.int(self.id);
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        Ok(Self {
            strategy: from.flag()?,
            time: from.int()?,
            id: from.int()?,
        })
    }
}

#[cfg(test)]
mod tests;
