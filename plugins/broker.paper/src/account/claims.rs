//! What the sales that rest count on. A stop and the target beside it would sell the same coins, so
//! the two are one claim (engine ADR 0105). It is as large as the larger of them.

use std::collections::BTreeMap;

use super::{Doing, Reason};
use crate::amounts::Side;
use crate::orders::{Name, Order, Sold};

/// A claim that gives way to a sale at the market, or the part of it that does.
#[derive(Clone, Debug)]
pub(super) struct Claim {
    /// The order that its sales came with, as [`Order::claim`] says.
    pub(super) of: Name,
    /// The size of the largest sale that gives way.
    pub(super) size: i64,
    /// That of the largest one beside it that doesn't, since it waits for the same price.
    pub(super) kept: i64,
    has_stop: bool,
    /// That of the oldest sale on it.
    age: i64,
}

/// The coins that the sales among `orders` count on together.
pub(super) fn claimed<'a>(orders: impl Iterator<Item = &'a Order>) -> i64 {
    let mut claims = BTreeMap::new();
    for order in orders.filter(|order| order.side == Side::Sell) {
        let size = claims.entry(order.claim()).or_insert(0);
        *size = order.size.max(*size);
    }
    claims.into_values().sum()
}

impl Doing<'_> {
    /// The claims that give way to a sale at the market from the input `strategy` names, in that
    /// order (engine ADR 0105): first those of the same input, since what it sells is most likely
    /// its own. Of each input one with a stop goes after the others, so what is left keeps it, and
    /// the newest goes first.
    ///
    /// One whose sales would give up nothing isn't among them.
    pub(super) fn claims_to_cut(&self, strategy: bool) -> Vec<Claim> {
        let mut claims = BTreeMap::new();
        let sales = self.account.alive(self.at);
        for order in sales.filter(|order| order.side == Side::Sell) {
            let of = order.claim();
            let claim = claims.entry(of).or_insert(Claim {
                of,
                size: 0,
                kept: 0,
                has_stop: false,
                age: order.age,
            });
            claim.has_stop |= order.is_stop();
            claim.age = order.age.min(claim.age);
            if order.gives_way(strategy) {
                claim.size = order.size.max(claim.size);
            } else if order.is_before_a_sale(strategy) {
                claim.kept = order.size.max(claim.kept);
            }
        }
        let claims = claims.into_values();
        let mut claims: Vec<_> = claims.filter(|claim| claim.size > claim.kept).collect();
        claims.sort_by_key(|claim| (claim.of.strategy != strategy, claim.has_stop, -claim.age));
        claims
    }

    /// The names of the sales on the claim `of` whose time isn't over and that are `meant`.
    pub(super) fn sales_on(&self, of: Name, meant: impl Fn(&Order) -> bool) -> Vec<Name> {
        let alive = self.account.alive(self.at);
        let on_it = alive.filter(|order| order.is_on(of) && meant(order));
        on_it.map(|order| order.name).collect()
    }

    /// Takes the `size` that `sale` sold off the sales beside it, which count on the same coins. Also
    /// off one whose time is over, as a row can still replace it.
    pub(super) fn sold_beside(&mut self, sale: &Order, size: i64) {
        let of = sale.claim();
        let claimed = claimed(self.account.alive(self.at).filter(|order| order.is_on(of)));
        // A strategy dates its rows by the bar, and the user by the clock.
        let time = if of.strategy { self.at } else { self.now };
        let sold = Sold {
            of,
            time,
            claimed,
            size,
        };
        let expired = self.account.expired.iter_mut();
        let expired = expired.map(|expired| &mut expired.order);
        let mut is_beside = self.account.resting.iter().any(|other| other.is_on(of));
        for order in expired.filter(|order| order.is_on(of)) {
            order.size = sold.left_of(order.size);
            is_beside = true;
        }
        if is_beside {
            self.account.sold.push(sold);
        }
        for name in self.sales_on(of, |_| true) {
            self.cut(name, claimed - size, Reason::PartnerFilled);
        }
    }
}
