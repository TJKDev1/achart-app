//! What the random runs know of the sales that rest: a second reading of the rules by which one may
//! end or get smaller, from the rows and the answers alone.
//!
//! A position never loses a stop except by a cancel, a fill, the stop's own `until`, or a sale of
//! the same input, or of the other one once that has nothing else left to give up.

use std::cmp::Reverse;

use super::random::{SIZE_STEPS, whole};
use crate::account::{Account, Answer, Reason, Step};
use crate::orders::Life;
use crate::{Name, Prices, Row, Time, UNTIL_CANCELLED};

/// The smallest order of the runs' market, in size steps.
const SMALLEST: i128 = 10;

/// A sale that rests.
#[derive(Clone, Copy, Debug)]
struct Sale {
    name: Name,
    /// Higher than that of any older one. One in the place of another has the age of that one.
    age: usize,
    size: i128,
    has_stop: bool,
    /// Whether it sells at the next price, as a stop does that was reached. Such a one gives way to
    /// no other.
    is_market: bool,
    until: Option<Time>,
}

impl Sale {
    /// Whether the bar of `step` is after its `until`. It claims nothing then.
    fn is_over(&self, step: &Step) -> bool {
        shown(step).is_some_and(|bar| self.until.is_some_and(|until| bar > until))
    }

    /// Whether it is a strategy's that lives for one bar. It leaves what an order by hand claims, and
    /// none of those is cut for it.
    fn goes_last(&self) -> bool {
        self.name.strategy && self.until.is_none()
    }

    /// Whether it ended for lack of coins since it was its turn to trade, and not since the last
    /// answer said that another `sold`.
    fn came_to_trade(&self, sold: bool) -> bool {
        (self.is_market && !(sold && self.has_stop)) || (self.goes_last() && !sold)
    }
}

/// The sales that rest, and what was seen of them.
#[derive(Default)]
pub(super) struct Claims {
    held: i128,
    /// By their age.
    sales: Vec<Sale>,
    /// Those that expired and may still be replaced, with the bar that ended each.
    expired: Vec<(Sale, Time)>,
    /// The age of the next one.
    next_age: usize,
    /// How often a stop was cut or ended by a sale, was moved without an `until`, and stayed since
    /// the time of the row that would move it had passed. And how often one that had expired was
    /// replaced.
    pub(super) seen: [usize; 4],
}

impl Claims {
    /// The account started over, with only cash.
    pub(super) fn start_over(&mut self) {
        (self.held, self.sales) = (0, Vec::new());
        self.expired.clear();
    }

    /// Goes through the `answers` to `step`, and checks that `account` says the same afterwards.
    /// `at_market` has the sales that waited for any price before it.
    pub(super) fn check(
        &mut self,
        (step, answers): (&Step, &[Answer]),
        account: &Account,
        at_market: &[Name],
    ) {
        for sale in &mut self.sales {
            sale.is_market |= at_market.contains(&sale.name);
        }
        // The input whose sale filled last, while the others are cut for it.
        let mut seller = None;
        let mut replaced = None;
        hand_goes_first(answers);
        for answer in answers {
            let place = self.sales.iter().position(|sale| sale.name == answer.name);
            let Some(place) = place else {
                if answer.quantity > 0.0 {
                    self.held += whole(answer.quantity * SIZE_STEPS);
                }
                if answer.closes && answer.remaining != 0.0 {
                    let old = replaced.take();
                    let old = old.or_else(|| self.comes_back(answer, step));
                    self.add(answer, (step, account), old);
                }
                self.is_gone(answer, step);
                self.by_hand_gets(answer, (step, account));
                self.stays(answer, step);
                seller = None;
                continue;
            };
            let sale = self.sales[place];
            if answer.price.is_some() {
                self.sell(place, answer);
                seller = Some(sale.name.strategy);
                continue;
            }
            match answer.reason {
                Some(Reason::Cancelled) => {
                    let row = row_of(step, |row| row.cancels, sale.name);
                    let is_by_hand = row.is_some_and(|row| step.hand_rows.contains(&row));
                    assert!(row.is_some() && (is_by_hand || !sale.is_over(step)));
                }
                Some(Reason::Replaced) => {
                    assert!(row_of(step, |row| row.replaces, sale.name).is_some());
                    replaced = Some(sale);
                }
                Some(Reason::Expired) => {
                    let bar = shown(step).expect("a bar ends it");
                    assert!(sale.until.is_none_or(|until| bar > until), "{sale:?}");
                    self.expired.push((sale, bar));
                }
                Some(Reason::Closed) => assert_eq!(self.held, 0, "{sale:?}"),
                Some(Reason::NothingFree) if sale.came_to_trade(seller.is_some()) => {
                    self.had_nothing_left(sale);
                }
                Some(Reason::NothingFree | Reason::CutToFree) => {
                    self.is_cut(place, answer, seller.expect("a sale"));
                    continue;
                }
                other => panic!("{sale:?} ended by {other:?}"),
            }
            self.sales.remove(place);
            seller = None;
        }
        self.is_what_rests(account);
    }

    /// Checks that no other sale could spare any coins for `sale` when it came to trade.
    fn had_nothing_left(&self, sale: Sale) {
        assert!(sale.name.strategy, "one by hand always has its coins");
        let others = self.sales.iter().filter(|other| other.name != sale.name);
        let kept =
            others.filter(|other| !other.name.strategy || (other.has_stop && other.is_market));
        let kept: i128 = kept.map(|other| other.size).sum();
        assert!(self.held - kept < SMALLEST, "{sale:?} had coins left");
    }

    /// The sale at `place` filled. An expired one can't come back for another position.
    fn sell(&mut self, place: usize, answer: &Answer) {
        self.held += whole(answer.quantity * SIZE_STEPS);
        self.sales.remove(place);
        if self.held == 0 {
            self.expired.clear();
        }
    }

    /// The expired sale that the one of `answer` replaces, if it does.
    fn comes_back(&mut self, answer: &Answer, step: &Step) -> Option<Sale> {
        let row = placed_by(answer, step)?;
        let old = Name {
            time: row.replaces?,
            id: row.id?,
            ..answer.name
        };
        let place = self
            .expired
            .iter()
            .position(|(sale, _)| sale.name == old)
            .expect("only an expired one is replaced after its end");
        let (sale, ended_in) = self.expired.remove(place);
        assert!(row.time < ended_in, "{row:?} is from after {sale:?}");
        // The clock of the user goes on during the last bar.
        assert!(
            !sale.name.strategy || sale.until.is_none_or(|until| row.time <= until),
            "{sale:?}"
        );
        self.seen[3] += 1;
        Some(sale)
    }

    /// Checks that no row was refused as too late for a sale that it could still replace.
    fn is_gone(&self, answer: &Answer, step: &Step) {
        if answer.reason != Some(Reason::Gone) {
            return;
        }
        let could = self.expired.iter().any(|&(sale, _)| {
            let named = Name {
                time: answer.name.time,
                ..sale.name
            };
            let row = row_of(step, |row| row.replaces, sale.name);
            let is_its = row.is_some_and(|row| {
                row.time == answer.name.time && sale.until.is_some_and(|until| row.time <= until)
            });
            named == answer.name && is_its
        });
        assert!(!could, "it could still be replaced: {answer:?}");
    }

    /// Notes the sale that `answer` says rests, as old as `replaced` if that is given.
    fn add(&mut self, answer: &Answer, (step, account): (&Step, &Account), replaced: Option<Sale>) {
        let is_market = answer.stop.is_none() && answer.limit.is_none();
        let until = match placed_by(answer, step) {
            // The stop of an order.
            None => Some(UNTIL_CANCELLED),
            Some(row) => {
                let of_stop = replaced.filter(|old| old.has_stop && !is_market);
                let kept = of_stop.and_then(|old| old.until);
                self.seen[1] += usize::from(row.until.is_none() && kept.is_some());
                row.until.or(kept)
            }
        };
        self.has_its_coins(answer, step, replaced);
        self.next_age += 1;
        let age = replaced.map_or(self.next_age, |old| old.age);
        let place = self.sales.partition_point(|sale| sale.age < age);
        let sale = Sale {
            name: answer.name,
            age,
            size: -whole(answer.remaining * SIZE_STEPS),
            has_stop: answer.stop.is_some(),
            // The price can be past the stop of an order when that fills.
            is_market: is_market
                || account
                    .resting
                    .iter()
                    .any(|order| order.name == answer.name && order.is_market()),
            until,
        };
        self.sales.insert(place, sale);
    }

    /// Checks that a sale which waits for its price and is larger than the `old` one it replaces takes
    /// no coins that another counts on. A strategy's at the market counts on none that are left to
    /// one by hand.
    fn has_its_coins(&self, answer: &Answer, step: &Step, old: Option<Sale>) {
        let size = -whole(answer.remaining * SIZE_STEPS);
        let waits = answer.stop.is_some() || answer.limit.is_some();
        if !waits || old.is_none_or(|old| size <= old.size) {
            return;
        }
        let others = self.sales.iter().filter(|sale| {
            let goes_later = sale.name.strategy && sale.is_market && !sale.has_stop;
            let may_be_over = sale.until.is_none() || sale.is_over(step);
            !may_be_over && (answer.name.strategy || !goes_later)
        });
        let claimed: i128 = others.map(|sale| sale.size).sum();
        assert!(size + claimed <= self.held, "{claimed} beside {answer:?}");
    }

    /// Checks that a new sale by hand gets all that no other order may claim before it: not a
    /// strategy's sale that waits or ends at once, nor what gives way to one at the market.
    fn by_hand_gets(&self, answer: &Answer, (step, account): (&Step, &Account)) {
        let is_cut = matches!(answer.reason, Some(Reason::CutToFree | Reason::NothingFree));
        // Another row could have ended an order that claimed some.
        if step.hand_rows.len() > 1 {
            return;
        }
        let is_new = placed_by(answer, step).is_some_and(|row| row.replaces.is_none());
        if answer.name.strategy || !answer.closes || !is_cut || !is_new {
            return;
        }
        let at_market = answer.stop.is_none() && answer.limit.is_none();
        let others = account.resting.iter().filter(|order| {
            let goes_first = !order.name.strategy && order.is_market();
            let ends_at_once = matches!(order.life, Life::OneBar { .. });
            let claims = !order.name.strategy || !(order.sells_at_market() || ends_at_once);
            order.name != answer.name && if at_market { goes_first } else { claims }
        });
        let known = |name| self.sales.iter().find(|sale| sale.name == name);
        let claimed: i128 = others
            .filter_map(|order| Some(known(order.name)?.size))
            .sum();
        let free = self.held - claimed;
        let got = -whole(answer.remaining * SIZE_STEPS);
        assert!(
            got == free || (got == 0 && free < SMALLEST),
            "{free} for {answer:?}"
        );
    }

    /// Counts a refused row that would have moved a stop. That it still rests is checked at the end.
    fn stays(&mut self, answer: &Answer, step: &Step) {
        let is_late = answer.reason == Some(Reason::Late);
        let mut stops = self.sales.iter().filter(|sale| sale.has_stop);
        let moves = |sale: &Sale| {
            row_of(step, |row| row.replaces, sale.name)
                .is_some_and(|row| row.time == answer.name.time)
        };
        self.seen[2] += usize::from(is_late && stops.any(moves));
    }

    /// The sale at `place` ends or gets smaller, since an order of the `seller` input sold coins.
    fn is_cut(&mut self, place: usize, answer: &Answer, seller: bool) {
        let sale = self.sales[place];
        assert!(!seller || sale.name.strategy, "a strategy cut one by hand");
        let resting = || {
            let sales = self.sales.iter().enumerate();
            // One that waits for a price gives way only as a strategy's stop to one by hand.
            sales.filter(|&(place, sale)| {
                let gives_way = !sale.is_market || (!seller && sale.name.strategy && sale.has_stop);
                gives_way && self.free_for(place) < sale.size
            })
        };
        let first = resting().min_by_key(|(place, sale)| {
            (sale.name.strategy != seller, sale.has_stop, Reverse(*place))
        });
        assert_eq!(
            first.map(|(place, _)| place),
            Some(place),
            "another goes first"
        );

        let free = self.free_for(place);
        let left = -whole(answer.remaining * SIZE_STEPS);
        self.seen[0] += usize::from(sale.has_stop);
        if left == 0 {
            assert!(free < SMALLEST, "{sale:?} had {free} left");
            self.sales.remove(place);
        } else {
            assert!(
                left == free && left < sale.size,
                "{sale:?} got {left} of {free}"
            );
            self.sales[place].size = left;
        }
    }

    /// What is held for the sale at `place`: all that no other claims.
    fn free_for(&self, place: usize) -> i128 {
        let by_strategy = self.sales[place].name.strategy;
        let others = self.sales.iter().enumerate().filter(|&(other, sale)| {
            // One at the market from the start shares its coins with those set aside for it.
            let claims = sale.has_stop || !sale.is_market;
            other != place && claims && (by_strategy || !sale.goes_last())
        });
        self.held - others.map(|(_, sale)| sale.size).sum::<i128>()
    }

    /// Checks that `account` has the same sales with the same lifetimes, so none went without an
    /// answer.
    fn is_what_rests(&self, account: &Account) {
        let open = account
            .open_orders()
            .into_iter()
            .filter(|order| order.closes);
        let open: Vec<_> = open
            .map(|order| {
                (
                    order.name,
                    -whole(order.remaining * SIZE_STEPS),
                    order.stop.is_some(),
                    order.until,
                )
            })
            .collect();
        let known: Vec<_> = self
            .sales
            .iter()
            .map(|sale| (sale.name, sale.size, sale.has_stop, sale.until))
            .collect();
        assert_eq!(open, known);
    }
}

/// Checks that at the one price of a step no order of a strategy filled before one by hand.
fn hand_goes_first(answers: &[Answer]) {
    let fills = answers.iter().filter(|answer| answer.price.is_some());
    let is_first = fills.is_sorted_by_key(|fill| fill.name.strategy);
    assert!(is_first, "{answers:?}");
}

/// The time of the bar that `step` shows.
fn shown(step: &Step) -> Option<Time> {
    match &step.prices {
        Prices::None => None,
        Prices::Jump(bar) => Some(bar.time),
        Prices::Live(bars) => Some(bars[0].time),
    }
}

fn rows_of(step: &Step, strategy: bool) -> &[Row] {
    if strategy {
        &step.strategy_rows
    } else {
        &step.hand_rows
    }
}

/// The row of `step` that placed the order of `answer`, or `None` for the stop of an order.
fn placed_by(answer: &Answer, step: &Step) -> Option<Row> {
    // A later one with the name is skipped, and one without a size is no order. One that asks for
    // something else came after the stop of an order that has the name.
    let mut rows = rows_of(step, answer.name.strategy).iter().copied();
    rows.find(|row| {
        let is_order = row.cancels.is_none() && row.quantity != Some(0.0);
        let is_named = row.time == answer.name.time && row.id == Some(answer.name.id);
        is_order && is_named && row.quantity == answer.asked && row.stop == answer.stop
    })
}

/// The row of `step` that names the order called `name` in the column `of`.
fn row_of(step: &Step, of: impl Fn(&Row) -> Option<Time>, name: Name) -> Option<Row> {
    let rows = step.strategy_rows.iter().chain(&step.hand_rows);
    rows.copied()
        .find(|row| of(row) == Some(name.time) && row.id == Some(name.id))
}
