//! What a sale leaves of the others, against trying every order in which they can be the newest.

use std::collections::BTreeMap;

use achart_plugin_account_view::books::{Books, Name, Order, Prices};

use super::against::Dice;
use super::made::data;
use super::{TERMS, holding, read};
use crate::{Kind, Resting, cuts};

/// An order that rests, with its size.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sale {
    id: i64,
    by_strategy: bool,
    kind: Resting,
    size: i64,
    /// The size of the target that shares its coins, or 0 without one.
    target: i64,
}

impl Sale {
    fn new(kind: Resting, size: i64) -> Self {
        Self {
            id: 1,
            by_strategy: false,
            kind,
            size,
            target: 0,
        }
    }

    fn claimed(&self) -> i64 {
        self.size.max(self.target)
    }

    /// The orders of it, where the last price is 100.
    fn orders(&self) -> Vec<Order> {
        let order = |kind, size, own_id: i64| {
            let (limit, stop) = if kind == Resting::Stop {
                (None, Some(50.0))
            } else {
                (Some(200.0), None)
            };
            Order {
                name: Name {
                    by_strategy: Some(self.by_strategy),
                    time: 1,
                    id: Some(self.id + (own_id << 32)),
                },
                remaining: Some(-float(size)),
                prices: Some(Prices { limit, stop }),
                of: (kind == Resting::Target || self.target > 0).then_some(1),
                ..Order::default()
            }
        };
        let own = order(self.kind, self.size, 1);
        let target = (self.target > 0).then(|| order(Resting::Target, self.target, 2));
        [own].into_iter().chain(target).collect()
    }
}

fn float(number: i64) -> f64 {
    number.to_string().parse().unwrap()
}

/// Every order that `sales` can stand in.
fn orders_of(sales: &[Sale]) -> Vec<Vec<Sale>> {
    let Some((first, rest)) = sales.split_first() else {
        return vec![Vec::new()];
    };
    let mut all = Vec::new();
    for order in orders_of(rest) {
        for at in 0..=order.len() {
            let mut order = order.clone();
            order.insert(at, *first);
            all.push(order);
        }
    }
    all
}

/// What is left of each of the sales, by its id, and of its target, once `excess` came off the `newest`
/// first, as the broker takes it.
fn after(newest: &[Sale], excess: i64, least: i64) -> BTreeMap<i64, (i64, i64)> {
    let mut sales = newest.to_vec();
    sales.sort_by_key(|sale| (sale.by_strategy, sale.kind == Resting::Stop));
    let mut excess = excess;
    let left = sales.iter().map(|sale| {
        let left = sale.claimed() - excess.max(0);
        excess -= sale.claimed();
        let left = if left < least { 0 } else { left };
        (sale.id, (sale.size.min(left), sale.target.min(left)))
    });
    left.collect()
}

/// How many of `sizes` are any, and what they are together.
fn count(sizes: impl Iterator<Item = i64>) -> (usize, i64) {
    sizes
        .filter(|&size| size > 0)
        .fold((0, 0), |(count, sum), size| (count + 1, sum + size))
}

/// The orders of one kind and one input that give way together. Those of a [`Resting::Target`] come
/// with a stop or without.
type Group = (bool, Resting, bool);

/// How many of `group` there are in `sales`, and what they cover, with what is `left` of each.
fn of_group(
    (by_strategy, kind, with_stop): Group,
    sales: &[Sale],
    left: impl Fn(&Sale) -> (i64, i64),
) -> (usize, i64) {
    let sales = sales.iter().filter(|sale| {
        let is_kind = if with_stop {
            sale.kind == Resting::Stop
        } else {
            sale.kind == kind
        };
        sale.by_strategy == by_strategy && is_kind
    });
    count(sales.map(|sale| {
        let (own, target) = left(sale);
        let is_targets = with_stop && kind == Resting::Target;
        if is_targets { target } else { own }
    }))
}

fn books(held: i64) -> Books {
    let mut account = holding(&format!("{held} 1 {held} 1 1"));
    account.terms = data(TERMS, &["1 0 0 0 1 - 1 1 1"]);
    account.bars = data("time close", &["1 100"]);
    read(&account)
}

/// Some sales by hand and of a strategy, each of `least` or more.
fn some_sales(dice: &mut Dice, least: i64) -> Vec<Sale> {
    let kinds = [Resting::Limit, Resting::Target, Resting::Stop];
    (0..=dice.below(6))
        .map(|id| {
            let size = least + dice.below(6);
            let kind = dice.one_of(&kinds);
            let has_target = kind == Resting::Stop && dice.below(5) > 0;
            let other = least + dice.below(9);
            let other = dice.one_of(&[size, other]);
            Sale {
                id,
                by_strategy: dice.below(4) == 0,
                kind,
                size,
                target: if has_target { other } else { 0 },
            }
        })
        .collect()
}

#[test]
fn only_what_is_true_for_every_order_of_them_is_named() {
    let mut seen = BTreeMap::new();
    for seed in 0..1_500 {
        let mut dice = Dice(seed);
        let least = 1 + dice.below(4);
        let sales = some_sales(&mut dice, least);
        let claimed: i64 = sales.iter().map(Sale::claimed).sum();
        let held = claimed + dice.below(5);
        let sold = 1 + dice.below(held.unsigned_abs());
        let excess = claimed - (held - sold);
        let orders: Vec<Order> = sales.iter().flat_map(Sale::orders).collect();
        let sale = (Kind::Market, float(sold));
        let said = cuts(sale, float(least), &books(held), &orders).unwrap();

        let ways = orders_of(&sales);
        let ways: Vec<_> = ways.iter().map(|way| after(way, excess, least)).collect();
        let mut named = Vec::new();
        for by_strategy in [false, true] {
            let stops =
                |sale: &&Sale| sale.kind == Resting::Stop && sale.by_strategy == by_strategy;
            let has_stops = sales.iter().any(|sale| stops(&sale));
            let are_pairs = has_stops
                && sales.iter().filter(stops).all(|sale| {
                    sale.target > 0 && ways.iter().all(|way| way[&sale.id].0 == way[&sale.id].1)
                });
            let mut kinds = vec![(Resting::Limit, false), (Resting::Target, false)];
            if are_pairs {
                kinds.push((Resting::StopAndTarget, true));
            } else {
                kinds.extend([(Resting::Stop, true), (Resting::Target, true)]);
            }
            for (kind, with_stop) in kinds {
                let group = (by_strategy, kind, with_stop);
                let before = of_group(group, &sales, |sale| (sale.size, sale.target));
                let left = ways.iter();
                let left = left.map(|way| of_group(group, &sales, |sale| way[&sale.id]));
                let (counts, sizes): (Vec<_>, Vec<_>) = left.unzip();
                let count = counts.iter().all(|&other| other == counts[0]);
                let size = sizes.iter().all(|&other| other == sizes[0]);
                let of_stops = ways.iter().any(|way| {
                    let own = sales.iter().filter(stops);
                    own.clone()
                        .any(|sale| way[&sale.id] != (sale.size, sale.target))
                });
                let changes = sizes.iter().any(|&size| size != before.1);
                if before.0 > 0 && (changes || (kind != Resting::Target && with_stop && of_stops)) {
                    let count = count.then_some(counts[0]);
                    let size = size.then_some(float(sizes[0]));
                    named.push((by_strategy, kind, before.0, count, size));
                    *seen
                        .entry((kind, count.is_some(), size.is_some()))
                        .or_insert(0) += 1;
                }
            }
        }
        let said = said
            .iter()
            .map(|cut| (cut.by_strategy, cut.kind, cut.before, cut.after, cut.size));
        assert_eq!(said.collect::<Vec<_>>(), named, "{seed}: {sales:?}");
    }
    assert_eq!(seen.len(), 16, "{seen:?}");
    assert!(seen.values().all(|&count| count > 2), "{seen:?}");
}

#[test]
fn nothing_is_named_where_two_sizes_are_one_number() {
    let stop = |size| Sale::new(Resting::Stop, size).orders();
    let most = 1_i64 << 52;
    let of = |held| cuts((Kind::Market, 1.0), 1.0, &books(held), &stop(held));
    assert!(of(most - 1).is_some());
    assert_eq!(of(most), None);
}

#[test]
fn a_size_between_two_steps_is_named_by_nobody() {
    let mut half = Sale::new(Resting::Stop, 9).orders();
    half[0].remaining = Some(-8.5);
    assert_eq!(cuts((Kind::Market, 5.0), 1.0, &books(9), &half), None);
}

#[test]
fn a_stop_is_named_with_its_target_only_if_that_is_sure() {
    // Nine are more than it tries.
    let named = |target: i64| {
        let pairs = (0..9).map(|id| Sale {
            id,
            target: if id == 0 { target } else { 5 },
            ..Sale::new(Resting::Stop, 5)
        });
        let orders: Vec<Order> = pairs.flat_map(|sale| sale.orders()).collect();
        let cuts = cuts((Kind::Market, 10.0), 1.0, &books(49), &orders).unwrap();
        let cuts = cuts.iter();
        cuts.map(|cut| (cut.kind, cut.before, cut.after, cut.size))
            .collect::<Vec<_>>()
    };
    assert_eq!(named(5), [(Resting::StopAndTarget, 9, None, None)]);
    let apart = [Resting::Stop, Resting::Target].map(|kind| (kind, 9, None, None));
    assert_eq!(named(4), apart);
}
