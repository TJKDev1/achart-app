//! What a buy costs at the worst, and the most that the cash pays for, in whole numbers.
//!
//! Prices and sizes are whole numbers of their steps here, and money is one of the last decimal that
//! a price step times a size step has. So nothing is a hair off, and all of the cash can be used
//! without one step more than it pays for. The broker rounds the fee and the slippage up, and so does
//! this.

use std::cmp::Ordering;

use crate::Step;
use crate::steps::{MOST, whole};

/// The fee and the slippage are counted in parts of this.
const PARTS: i128 = 1_000_000_000;
/// The most digits of which an `f64` holds every number.
const DIGITS: usize = 15;

/// The steps and the costs of a market.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Till {
    price: Step,
    size: Step,
    /// How many decimals money has here.
    places: usize,
    /// What one step of the price is worth for one of the size.
    grain: i128,
    /// In [`PARTS`] of 1.
    fee: i128,
    slippage: i128,
}

/// The digits that `text` writes with so many `places` behind the point, and the rest cut off: 0.25
/// with 3 is 250.
fn digits(text: &str, places: usize) -> Option<i128> {
    let (before, after) = text.split_once('.').unwrap_or((text, ""));
    let after = after.chars().chain(std::iter::repeat('0'));
    let after: String = after.take(places).collect();
    format!("{before}{after}").parse().ok()
}

/// How many decimals `text` writes.
fn places_in(text: &str) -> usize {
    text.split_once('.').map_or(0, |(_, after)| after.len())
}

/// A step as its digits, and how many of them stand behind its point.
fn split(step: Step) -> Option<(i128, usize)> {
    let text = step.size().to_string();
    let places = places_in(&text);
    Some((digits(&text, places)?, places))
}

/// `amount` times `share` in [`PARTS`], rounded up. In two parts, since the product may be too large.
fn part_of(amount: i128, share: i128) -> i128 {
    amount / PARTS * share + (amount % PARTS * share + PARTS - 1) / PARTS
}

impl Till {
    /// A market with these steps, `fee` and `slippage`, or `None` if one of those is no share.
    pub(crate) fn new((price, size): (Step, Step), fee: f64, slippage: f64) -> Option<Self> {
        let parts = |share: f64| whole(share.max(0.0) * 1e9);
        let (of_price, of_size) = (split(price)?, split(size)?);
        Some(Self {
            price,
            size,
            places: of_price.1 + of_size.1,
            grain: of_price.0 * of_size.0,
            fee: parts(fee)?,
            slippage: parts(slippage)?,
        })
    }

    /// The worst price of a buy at `price` in steps: with the slippage, a step at least if there is
    /// any, unless it `has_limit`.
    fn worst(&self, price: f64, has_limit: bool) -> Option<i128> {
        let price = self.price.count(price)?;
        let slippage = if has_limit { 0 } else { self.slippage };
        Some((price + part_of(price, slippage)).min(MOST))
    }

    /// What `size` steps are worth at `price` steps.
    fn value(&self, price: i128, size: i128) -> Option<i128> {
        price.checked_mul(size)?.checked_mul(self.grain)
    }

    /// What `size` steps cost at the price `worst`.
    fn cost(&self, worst: i128, size: i128) -> Option<i128> {
        let value = self.value(worst, size)?;
        value.checked_add(part_of(value, self.fee))
    }

    /// `cash` in the decimals that money has here, and never more than the broker has.
    ///
    /// The broker's own number with up to 15 digits is the one that the `f64` writes. One with more
    /// was rounded up to four times on its way here, each time by half of its last bit at most.
    fn cash(&self, cash: f64) -> Option<i128> {
        let written = digits(&cash.to_string(), self.places)?;
        if written.to_string().len() <= DIGITS {
            return Some(written);
        }
        let exact = digits(&format!("{cash:.100}"), self.places)?;
        Some(exact - exact / (1 << 51) - 1)
    }

    /// What `size` costs at the worst.
    pub(crate) fn worst_cost(&self, price: f64, has_limit: bool, size: f64) -> Option<f64> {
        let cost = self.cost(self.worst(price, has_limit)?, self.size.count(size)?)?;
        format!("{cost}e-{}", self.places).parse().ok()
    }

    /// Whether `cash` pays for `size` at the worst.
    pub(crate) fn pays(
        &self,
        price: f64,
        has_limit: bool,
        (size, cash): (f64, f64),
    ) -> Option<bool> {
        let cost = self.cost(self.worst(price, has_limit)?, self.size.count(size)?)?;
        Some(cost <= self.cash(cash)?)
    }

    /// The most coins that `cash` pays for at the worst, and at most so many `steps`.
    pub(crate) fn affordable(
        &self,
        price: f64,
        has_limit: bool,
        (cash, steps): (f64, i128),
    ) -> Option<f64> {
        let (worst, cash) = (self.worst(price, has_limit)?, self.cash(cash)?);
        let is_paid = |size: i128| {
            // As the broker reads what is sent.
            let size = self.size.count(self.size.of(size));
            let size = size.filter(|&size| size <= steps);
            let cost = size.and_then(|size| self.cost(worst, size));
            cost.is_some_and(|cost| cost <= cash)
        };
        // From the highest bit of a size down, so it takes the same few turns for any.
        let size = (0..i64::BITS).rev().fold(0, |size: i128, bit| {
            let more = size + (1 << bit);
            if is_paid(more) { more } else { size }
        });
        Some(self.size.of(size))
    }

    /// How the value of `size` coins at `price` compares with the amount `limit`.
    pub(crate) fn compare(&self, (price, size): (f64, f64), limit: f64) -> Option<Ordering> {
        let value = self.value(self.price.count(price)?, self.size.count(size)?)?;
        let limit = limit.to_string();
        // Both with all the decimals that either has.
        let places = places_in(&limit).max(self.places);
        let value = digits(&value.to_string(), places - self.places)?;
        Some(value.cmp(&digits(&limit, places)?))
    }
}
