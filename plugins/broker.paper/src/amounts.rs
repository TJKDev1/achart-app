//! Prices, sizes and cash as whole numbers of steps.

use crate::ledger::{Reader, Unreadable, Writer};

/// The most steps a price or a size may have. An `f64` holds every whole number up to there.
pub(crate) const MAX_STEPS: i64 = 9_000_000_000_000_000;
/// The most decimals a price or a size may have.
const MAX_DECIMALS: u8 = 12;
/// The largest balance an account starts with.
const MAX_BALANCE: f64 = 1e12;
const MILLION: i128 = 1_000_000;

/// Which way an order trades.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Buy,
    Sell,
}

impl Side {
    /// `size` with the side's sign, as the orders and the fills write it.
    pub(crate) fn signed(self, size: f64) -> f64 {
        match self {
            Self::Buy => size,
            // Not `-size`, which gives -0.0 for 0.
            Self::Sell => 0.0 - size,
        }
    }
}

/// Which step an amount between two steps goes to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Round {
    Down,
    Up,
}

/// The one market an account trades: the decimals of its prices and sizes, and its smallest order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Market {
    price_decimals: u8,
    size_decimals: u8,
    smallest: i64,
    exits: u8,
}

/// The exits an order can have at most: a stop and a target.
const MOST_EXITS: u8 = 2;

impl Market {
    /// A market whose prices have `price_decimals` and whose sizes have `size_decimals`, at most 12
    /// each, with orders of at least `smallest`, or of one step if that isn't known. `None` if a
    /// number is out of range.
    #[must_use]
    pub fn new(price_decimals: u8, size_decimals: u8, smallest: Option<f64>) -> Option<Self> {
        if price_decimals > MAX_DECIMALS || size_decimals > MAX_DECIMALS {
            return None;
        }
        let smallest = match smallest {
            Some(size) => steps(size, size_decimals, Round::Up)?.max(1),
            None => 1,
        };
        Some(Self {
            price_decimals,
            size_decimals,
            smallest,
            exits: MOST_EXITS,
        })
    }

    /// The same market, but an order there carries at most `exits` of a stop and a target. A new one
    /// takes both.
    #[must_use]
    pub fn with_exits(self, exits: u8) -> Self {
        let exits = exits.min(MOST_EXITS);
        Self { exits, ..self }
    }

    pub(crate) fn write(self, to: &mut Writer) {
        to.put([self.price_decimals, self.size_decimals, self.exits]);
        to.int(self.smallest);
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        let [price_decimals, size_decimals, exits] = from.take()?;
        Ok(Self {
            price_decimals,
            size_decimals,
            smallest: from.int()?,
            exits,
        })
    }

    /// How many of a stop and a target an order may carry.
    pub(crate) fn exits(self) -> usize {
        self.exits.into()
    }

    /// The smallest order, in steps.
    pub(crate) fn smallest(self) -> i64 {
        self.smallest
    }

    /// The step of its prices and that of its sizes.
    pub(crate) fn steps(self) -> (f64, f64) {
        (self.price(1), self.size(1))
    }

    /// The steps of `price`, or `None` if it isn't a price: not a number, under one step or too
    /// large.
    pub(crate) fn price_steps(self, price: f64, round: Round) -> Option<i64> {
        steps(price, self.price_decimals, round).filter(|&steps| steps > 0)
    }

    /// The steps of `size`, rounded down, or `None` if it is below 0, too large or not a number.
    pub(crate) fn size_steps(self, size: f64) -> Option<i64> {
        steps(size, self.size_decimals, Round::Down)
    }

    pub(crate) fn price(self, steps: i64) -> f64 {
        float(steps.into()) / power(self.price_decimals)
    }

    pub(crate) fn size(self, steps: i64) -> f64 {
        float(steps.into()) / power(self.size_decimals)
    }

    pub(crate) fn cash(self, cash: i128) -> f64 {
        float(cash) / power(self.price_decimals + self.size_decimals)
    }

    /// The price of each of the coins that cost `paid` together.
    pub(crate) fn average(self, (paid, coins): (i128, i64)) -> f64 {
        // In two parts, so coins bought at one price give that price exactly.
        let coins = i128::from(coins);
        let steps = float(paid / coins) + float(paid % coins) / float(coins);
        steps / power(self.price_decimals)
    }

    /// The cash of a starting `balance`, or `None` if it is below 0, over 10^12 or not a number.
    pub(crate) fn balance(self, balance: f64) -> Option<i128> {
        if !(0.0..=MAX_BALANCE).contains(&balance) {
            return None;
        }
        // In two parts, so a whole balance stays exact.
        let scale = power(self.price_decimals + self.size_decimals);
        let part = whole((balance.fract() * scale).round());
        Some(whole(balance.trunc()) * whole(scale) + part)
    }
}

/// What a trade costs beyond its price, in millionths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Costs {
    fee: u32,
    slippage: u32,
}

impl Costs {
    /// A fee of `fee` millionths of what is traded, and prices worse by `slippage` millionths for an
    /// order that takes the price it finds. `None` if either is a million or more.
    #[must_use]
    pub fn new(fee: u32, slippage: u32) -> Option<Self> {
        let is_part = |millionths: u32| i128::from(millionths) < MILLION;
        (is_part(fee) && is_part(slippage)).then_some(Self { fee, slippage })
    }

    /// The fee and the slippage as shares of what is traded.
    pub(crate) fn shares(self) -> (f64, f64) {
        (f64::from(self.fee) / 1e6, f64::from(self.slippage) / 1e6)
    }

    pub(crate) fn write(self, to: &mut Writer) {
        to.put(self.fee.to_le_bytes());
        to.put(self.slippage.to_le_bytes());
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        Ok(Self {
            fee: from.take().map(u32::from_le_bytes)?,
            slippage: from.take().map(u32::from_le_bytes)?,
        })
    }

    /// The fee on a trade worth `value`, rounded up.
    pub(crate) fn fee_on(self, value: i128) -> i128 {
        // Under 10^38, as both factors of a value are at most `MAX_STEPS`.
        divide_up(value * i128::from(self.fee))
    }

    /// `price` made worse by the slippage, by at least one step if there is any.
    pub(crate) fn slipped(self, price: i64, side: Side) -> i64 {
        let slip = divide_up(i128::from(price) * i128::from(self.slippage));
        let slip = i64::try_from(slip).unwrap_or(MAX_STEPS);
        match side {
            Side::Buy => (price + slip).min(MAX_STEPS),
            Side::Sell => (price - slip).max(1),
        }
    }
}

/// What `size` steps at `price` steps are worth.
pub(crate) fn value(price: i64, size: i64) -> i128 {
    i128::from(price) * i128::from(size)
}

/// What is left of what `coins` cost once only `held` of them are, to the nearest step of cash.
pub(crate) fn part_of((paid, coins): (i128, i64), held: i64) -> i128 {
    if coins == held {
        return paid;
    }
    let (coins, held) = (i128::from(coins), i128::from(held));
    // In two parts, since the whole product may be too large.
    paid / coins * held + (paid % coins * held + coins / 2) / coins
}

/// A millionth of `amount`, rounded up.
fn divide_up(amount: i128) -> i128 {
    (amount + MILLION - 1) / MILLION
}

/// The steps of `amount` with this many `decimals`, or `None` if it is below 0, too large or not a
/// number.
///
/// A decimal number and its steps divided by a power of ten round to the same `f64`, so an amount
/// on a step is found exactly, however the source wrote it.
fn steps(amount: f64, decimals: u8, round: Round) -> Option<i64> {
    if !amount.is_finite() || amount < 0.0 {
        return None;
    }
    let scale = power(decimals);
    let near = (amount * scale).round();
    if near > float(MAX_STEPS.into()) {
        return None;
    }
    // The product is off by at most 1 at this size.
    let nearby = [-2.0, -1.0, 0.0, 1.0, 2.0].map(|off| near + off);
    let found = match round {
        Round::Down => nearby.into_iter().rfind(|step| step / scale <= amount),
        Round::Up => nearby.into_iter().find(|step| step / scale >= amount),
    }?;
    i64::try_from(whole(found)).ok()
}

/// Ten to the power of `decimals`.
pub(crate) fn power(decimals: u8) -> f64 {
    (0..decimals).fold(1.0, |power, _| power * 10.0)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "prices and sizes are at most MAX_STEPS, and cash is only shown"
)]
fn float(steps: i128) -> f64 {
    steps as f64
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the callers round first and keep to 10^24"
)]
fn whole(amount: f64) -> i128 {
    amount as i128
}

#[cfg(test)]
mod tests;
