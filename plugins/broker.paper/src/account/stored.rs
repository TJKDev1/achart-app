//! The account and its answers as bytes.

use std::collections::BTreeSet;

use super::{Account, Answer, Reason, Seen};
use crate::amounts::{Costs, Market, Side};
use crate::ledger::{Reader, Unreadable, Writer};
use crate::orders::{Expired, Kind, Life, Name, Order, Sold};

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
        to.list(&self.sold, |to, sold| {
            sold.of.write(to);
            to.int(sold.time);
            to.int(sold.claimed);
            to.int(sold.size);
        });
        for seen in [&self.by_hand, &self.by_strategy] {
            to.int(seen.last_row);
            to.int(seen.last_answer);
            to.int(seen.forgotten);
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
        let sold = from.list(|from| {
            Ok(Sold {
                of: Name::read(from)?,
                time: from.int()?,
                claimed: from.int()?,
                size: from.int()?,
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
            sold,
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
        let forgotten = from.int()?;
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
            forgotten,
            names,
        })
    }
}

/// The marks of an order in two bytes, since most of what a full account takes is its orders.
#[derive(Default)]
struct Marks {
    bits: u16,
    count: u32,
}

impl Marks {
    fn add(&mut self, is_set: bool) {
        self.bits |= u16::from(is_set) << self.count;
        self.count += 1;
    }

    /// The next one, in the order they were added.
    fn next(&mut self) -> bool {
        let is_set = self.bits & 1 == 1;
        self.bits >>= 1;
        is_set
    }
}

impl Order {
    /// The numbers it may lack.
    fn maybe(&self) -> [Option<i64>; 8] {
        let its = match self.life {
            Life::OneBar { bar, .. } => bar,
            Life::Until(_) => None,
        };
        [
            self.limit,
            self.stop,
            self.stop_loss,
            self.stop_id,
            self.take_profit,
            self.target_id,
            self.of,
            its,
        ]
    }

    fn write(&self, to: &mut Writer) {
        let (is_one_bar, last) = match self.life {
            Life::OneBar { placed, .. } => (true, placed),
            Life::Until(until) => (false, until),
        };
        let maybe = self.maybe();
        let mut marks = Marks::default();
        for is_set in [
            self.name.strategy,
            self.side == Side::Buy,
            self.reached,
            self.aside,
            self.kind == Kind::Target,
            is_one_bar,
        ]
        .into_iter()
        .chain(maybe.iter().map(Option::is_some))
        {
            marks.add(is_set);
        }
        to.put(marks.bits.to_le_bytes());
        let numbers = [
            self.name.time,
            self.name.id,
            self.age,
            self.size,
            self.asked,
            last,
            self.worst,
            self.after,
        ];
        for number in numbers.into_iter().chain(maybe.into_iter().flatten()) {
            to.int(number);
        }
        self.costs.write(to);
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        let mut marks = Marks {
            bits: from.take().map(u16::from_le_bytes)?,
            count: 0,
        };
        let [strategy, is_buy, reached, aside, is_target, is_one_bar] =
            std::array::from_fn(|_| marks.next());
        let mut numbers = [0; 8];
        for number in &mut numbers {
            *number = from.int()?;
        }
        let [time, id, age, size, asked, last, worst, after] = numbers;
        let mut maybe = [None; 8];
        for number in &mut maybe {
            if marks.next() {
                *number = Some(from.int()?);
            }
        }
        if marks.bits != 0 {
            return Err(Unreadable::Damaged);
        }
        let [
            limit,
            stop,
            stop_loss,
            stop_id,
            take_profit,
            target_id,
            of,
            its,
        ] = maybe;
        Ok(Self {
            name: Name { strategy, time, id },
            age,
            side: if is_buy { Side::Buy } else { Side::Sell },
            size,
            asked,
            limit,
            stop,
            reached,
            life: if is_one_bar {
                Life::OneBar {
                    placed: last,
                    bar: its,
                }
            } else {
                Life::Until(last)
            },
            stop_loss,
            stop_id,
            take_profit,
            target_id,
            worst,
            costs: Costs::read(from)?,
            after,
            // It is in the step that placed it only, and a save comes after that.
            fresh: false,
            aside,
            of,
            kind: if is_target { Kind::Target } else { Kind::Other },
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
pub(super) mod tests;
