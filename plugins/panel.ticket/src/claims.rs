//! What sales that rest claim, what a new one can sell, and what it leaves of them (engine ADR 0105).

use achart_plugin_account_view::books::{Books, Order};

use crate::{Kind, Step};

/// The ids an order's stop and target take from its own are multiples of this apart.
const OWN_IDS: i64 = 1 << 32;
/// Of how many orders [`cuts`] tries which can be the newest. That takes twice as long for each more.
const MOST_TRIED: usize = 8;
/// From so many steps on two sizes can be the same `f64`.
const SURE: i128 = 1 << 52;

/// What kind of sale rests, as the line in the ticket names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resting {
    /// A sale with a limit that came with no order.
    Limit,
    /// A target.
    Target,
    /// A stop.
    Stop,
    /// A stop and the target that shares its coins, both left with the same size.
    StopAndTarget,
}

/// What a sale leaves of the orders of one kind and one input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// Their kind.
    pub kind: Resting,
    /// Whether a strategy placed them.
    pub by_strategy: bool,
    /// How many there are now. [`Resting::StopAndTarget`] counts the two as one.
    pub before: usize,
    /// How many there are then, or `None` if that may depend on which is the newest, which the broker
    /// doesn't say.
    pub after: Option<usize>,
    /// What they cover together then, or `None` if that may depend on it too. For
    /// [`Resting::StopAndTarget`] it is what the stops cover, which the targets do too.
    pub size: Option<f64>,
}

/// The coins that one order, or a stop with its target, has for itself. Two that share them have as
/// many as the larger needs.
#[derive(Clone, Debug)]
struct Claim {
    orders: Vec<Order>,
    size: f64,
}

impl Claim {
    /// The claims of the sales in `orders`, or `None` if one of them doesn't say its size.
    fn all(orders: &[Order]) -> Option<Vec<Self>> {
        let mut claims: Vec<Self> = Vec::new();
        for &order in orders {
            let size = -order.remaining?;
            if size <= 0.0 {
                continue;
            }
            let partner = claims.iter_mut().find(|claim| claim.has_partner_of(&order));
            if let Some(claim) = partner {
                claim.size = claim.size.max(size);
                claim.orders.push(order);
            } else {
                claims.push(Self {
                    orders: vec![order],
                    size,
                });
            }
        }
        Some(claims)
    }

    /// Whether `order` is the stop or the target that shares this claim: it came with the same order.
    fn has_partner_of(&self, order: &Order) -> bool {
        let origin = |order: &Order| {
            let id = order.name.id?.rem_euclid(OWN_IDS);
            Some((order.name.by_strategy, order.of?, id))
        };
        let same = origin(order);
        same.is_some() && self.orders.iter().any(|other| origin(other) == same)
    }

    /// Whether a strategy placed it. Without a word from the broker, the user did.
    fn is_strategys(&self) -> bool {
        self.orders
            .iter()
            .any(|order| order.name.by_strategy == Some(true))
    }

    /// Whether nobody knows what became of one of its orders, so that it may have filled.
    fn is_unknown(&self) -> bool {
        self.orders.iter().any(|order| order.is_unknown)
    }

    /// Whether it is a sale at the market that waits for a price.
    fn is_at_market(&self) -> bool {
        self.orders.iter().any(|order| {
            let prices = order.prices;
            prices.is_some_and(|prices| prices.first().is_none())
        })
    }

    /// Whether one of its orders sells at the next price, as far as the `last` one says, whatever
    /// that is: a sale at the market, or a stop that the price has passed.
    fn takes_any_price(&self, last: Option<f64>) -> bool {
        self.orders.iter().any(|order| {
            let prices = order.prices.filter(|prices| prices.limit.is_none());
            prices.is_some_and(|prices| is_reached(prices.stop, last))
        })
    }

    /// Whether one of its orders may sell at the next price: one that [takes any](Self::takes_any_price),
    /// or whose limit the `last` price allows. With a stop too, the price may have reached that before,
    /// and the broker doesn't say so.
    fn may_sell_now(&self, last: Option<f64>) -> bool {
        self.orders.iter().any(|order| {
            let prices = order.prices.unwrap_or_default();
            prices.limit.map_or_else(
                || is_reached(prices.stop, last),
                |limit| last.is_none_or(|last| last >= limit),
            )
        })
    }

    /// Whether the broker doesn't say what one of its orders waits for.
    fn is_untold(&self) -> bool {
        self.orders.iter().any(|order| order.prices.is_none())
    }

    /// What its stop covers, and what its limit or target does, in steps.
    fn covers(&self, step: Step) -> Option<Covers> {
        let mut covers = Covers { stop: 0, other: 0 };
        for order in &self.orders {
            let size = step.count(-order.remaining?)?;
            if has_stop(order) {
                covers.stop = covers.stop.max(size);
            } else {
                covers.other = covers.other.max(size);
            }
        }
        Some(covers)
    }

    fn kind(&self) -> Resting {
        if self.orders.iter().any(has_stop) {
            Resting::Stop
        } else if self.orders.iter().any(|order| order.of.is_some()) {
            Resting::Target
        } else {
            Resting::Limit
        }
    }
}

/// Whether the `last` price is at `stop` or past it, or may be since it isn't known. Without a stop
/// there is nothing to reach.
fn is_reached(stop: Option<f64>, last: Option<f64>) -> bool {
    stop.zip(last).is_none_or(|(stop, last)| last <= stop)
}

fn has_stop(order: &Order) -> bool {
    let prices = order.prices;
    prices.is_some_and(|prices| prices.stop.is_some())
}

/// What a claim's stop covers, and what its limit or target does, in steps. One it doesn't have
/// covers nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Covers {
    stop: i128,
    other: i128,
}

impl Covers {
    /// How much they claim: the two share their coins.
    fn claimed(self) -> i128 {
        self.stop.max(self.other)
    }

    /// Those that are left of a claim of so many steps.
    fn within(self, claimed: i128) -> Self {
        Self {
            stop: self.stop.min(claimed),
            other: self.other.min(claimed),
        }
    }
}

/// The most coins a sale by hand of `kind` can sell while `orders` rest, or `None` if the broker
/// doesn't say enough to tell.
///
/// One at the market can sell everything held, but for what others by hand are about to sell: one at
/// the market too, and a stop that the price has passed. The others give way to it, and [`cuts`]
/// says what is left of them. A limit or a stop can't sell what other sales claim. A strategy's sale
/// at the market that waits goes after either. One whose outcome nobody knows gives way to none, since
/// it may have filled.
#[must_use]
pub fn sellable(kind: Kind, books: &Books, orders: &[Order]) -> Option<f64> {
    let held = books.standing?.position.max(0.0);
    if !books.knows_orders {
        return None;
    }
    let step = Step::new(books.terms.size_step).at(held);
    let mut free = step.count(step.down(held))?;
    for claim in Claim::all(orders)? {
        let gives_way = if kind == Kind::Market {
            // One by hand whose prices can't be read may sell at the market too.
            if claim.is_untold() && !claim.is_strategys() {
                return None;
            }
            claim.is_strategys() || !claim.takes_any_price(books.last)
        } else {
            claim.is_strategys() && claim.is_at_market()
        };
        if claim.is_unknown() || !gives_way {
            free -= step.count(step.up(claim.size))?;
        }
    }
    Some(step.of(free.max(0)))
}

/// What a sale by hand of `sold` coins leaves of the `orders` it makes smaller, in the order in which
/// they give way. One left with less than `least` ends. It is empty if all stay as they are, and
/// `None` if sales rest, or may, and nobody can tell: the broker doesn't say enough, or one of them
/// is about to sell too, or may have filled already.
///
/// Only one at the market makes others smaller. The user's own go first, and of each input a stop goes
/// after the others. Of those the newest goes first. The broker doesn't say which that is: the stop
/// of an order has its order's time, however late that filled.
#[must_use]
pub fn cuts(
    (kind, sold): (Kind, f64),
    least: f64,
    books: &Books,
    orders: &[Order],
) -> Option<Vec<Cut>> {
    let claims = Claim::all(orders).filter(|_| books.knows_orders)?;
    if claims.is_empty() {
        return Some(Vec::new());
    }
    let is_unsure = |claim: &Claim| {
        // One whose prices can't be read may be anything.
        claim.is_untold()
            || if kind == Kind::Market {
                claim.may_sell_now(books.last)
            } else {
                claim.is_strategys() && claim.is_at_market()
            }
    };
    let held = books.standing?.position;
    if claims.iter().any(is_unsure) {
        return None;
    }
    if kind != Kind::Market {
        return Some(Vec::new());
    }
    let step = Step::new(books.terms.size_step).at(held);
    let least = step.count(step.up(least))?;
    let held = step.count(held).filter(|&held| held < SURE)?;
    let claims = claims
        .iter()
        .map(|claim| Some((claim, claim.covers(step)?)));
    let claims: Vec<(&Claim, Covers)> = claims.collect::<Option<_>>()?;
    let claimed = |claims: &[(&Claim, Covers)]| -> i128 {
        claims.iter().map(|(_, covers)| covers.claimed()).sum()
    };
    let mut excess = claimed(&claims) - (held - step.count(sold)?);
    let mut cuts = Vec::new();
    for (by_strategy, are_stops) in [(false, false), (false, true), (true, false), (true, true)] {
        if excess <= 0 {
            break;
        }
        let next = claims.iter().copied().filter(|(claim, _)| {
            claim.is_strategys() == by_strategy && (claim.kind() == Resting::Stop) == are_stops
        });
        let next: Vec<_> = next.collect();
        let left = left(&next, excess, least);
        cuts.extend(left.into_iter().map(|(kind, before, after, size)| Cut {
            kind,
            by_strategy,
            before,
            after,
            size: size.map(|size| step.of(size)),
        }));
        excess -= claimed(&next);
    }
    let are_sure = cuts.is_empty() || !claims.iter().any(|(claim, _)| claim.is_unknown());
    are_sure.then_some(cuts)
}

/// A kind, how many of it there are, and how many are left with how many steps. Each of these two is
/// `None` if it isn't the same whichever is the newest.
type Left = (Resting, usize, Option<usize>, Option<i128>);

/// What is left of `claims`, which give way together, once `excess` came off them.
///
/// A stop and its target are named as one only if they are left with the same whichever is the newest.
/// If not, the stops are named by themselves, and the targets if they change.
fn left(claims: &[(&Claim, Covers)], excess: i128, least: i128) -> Vec<Left> {
    let before: Vec<Covers> = claims.iter().map(|(_, covers)| *covers).collect();
    let ways = ways(&before, excess, least);
    let is_alike = |covers: &Covers| covers.stop == covers.other;
    let has_both = |covers: &Covers| covers.stop.min(covers.other) > 0;
    let are_pairs = before.iter().all(has_both)
        && ways.as_ref().map_or_else(
            || before.iter().all(is_alike),
            |ways| ways.iter().flatten().all(is_alike),
        );
    let of_kind = |kind: Resting| {
        // Nothing for a claim that has none of the kind.
        let sizes = |all: &[Covers]| -> Vec<i128> {
            let all = claims.iter().zip(all);
            let all = all.map(|((claim, _), covers)| match kind {
                Resting::Stop | Resting::StopAndTarget => covers.stop,
                Resting::Limit if claim.kind() != Resting::Limit => 0,
                Resting::Target if claim.kind() == Resting::Limit => 0,
                Resting::Limit | Resting::Target => covers.other,
            });
            all.filter(|&size| size > 0).collect()
        };
        let before = sizes(&before);
        let ways: Option<Vec<Vec<i128>>> = ways
            .as_ref()
            .map(|ways| ways.iter().map(|way| sizes(way)).collect());
        let changes = ways
            .as_ref()
            .is_none_or(|ways| ways.iter().any(|way| *way != before));
        let is_named = !before.is_empty() && (changes || kind != Resting::Target);
        is_named.then(|| {
            let ways = ways.unwrap_or_default();
            let count = same(ways.iter().map(Vec::len));
            let size = same(ways.iter().map(|way| way.iter().sum()));
            (kind, before.len(), count, size)
        })
    };
    let kinds: &[Resting] = if are_pairs {
        &[Resting::StopAndTarget]
    } else {
        &[Resting::Limit, Resting::Stop, Resting::Target]
    };
    kinds.iter().filter_map(|&kind| of_kind(kind)).collect()
}

/// The one that all of `found` are, if they are one.
fn same<T: PartialEq>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.all(|other| other == first).then_some(first)
}

/// What may be left of `claims` once `excess` came off them, for each that can be the newest, or
/// `None` if they are too many to try.
fn ways(claims: &[Covers], excess: i128, least: i128) -> Option<Vec<Vec<Covers>>> {
    let all: i128 = claims.iter().map(|covers| covers.claimed()).sum();
    if excess >= all {
        return Some(vec![claims.iter().map(|covers| covers.within(0)).collect()]);
    }
    if claims.len() > MOST_TRIED {
        return None;
    }
    // Those that end and the one after them, which is made smaller, say what is left. Which of those
    // that end is newer makes no difference.
    let mut found = Vec::new();
    for ended in 0..1_u32 << claims.len() {
        // The bit of a claim says whether it ended.
        let stays = |index: usize| (ended >> index).is_multiple_of(2);
        let gone = claims
            .iter()
            .enumerate()
            .filter(|(index, _)| !stays(*index));
        let gone: i128 = gone.map(|(_, covers)| covers.claimed()).sum();
        for (cut, covers) in claims.iter().enumerate() {
            let rest = covers.claimed() - (excess - gone);
            if !stays(cut) || gone >= excess || rest < 0 {
                continue;
            }
            let rest = if rest < least { 0 } else { rest };
            let left = claims.iter().enumerate().map(|(index, covers)| {
                if index == cut {
                    covers.within(rest)
                } else if stays(index) {
                    *covers
                } else {
                    covers.within(0)
                }
            });
            found.push(left.collect());
        }
    }
    Some(found)
}
