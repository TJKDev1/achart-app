//! What the random runs know of the sales that rest: a second reading of the rules by which one may
//! end or get smaller, from the rows and the answers alone.
//!
//! A position never loses a stop except by a cancel, a fill, the stop's own `until`, or a sale of
//! the same input, or of the other one once that has nothing else left to give up.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use super::random::{SIZE_STEPS, claim_of, count_in, whole};
use crate::account::{Account, Answer, Reason, Step};
use crate::orders::Life;
use crate::{Name, Prices, Row, Time, UNTIL_CANCELLED};

/// The smallest order of the runs' market, in size steps.
const SMALLEST: i128 = 10;

/// The place of an order among those that one bar reaches: those by hand first, and of each input the
/// sales that end at once, then the others and the targets last. Those of one kind go as they came.
type Turn = (bool, u8, usize);
const AS_IT_CAME: u8 = 1;

/// See [`claim_of`].
type Claim = (bool, Time, i64);

/// A sale that rests.
#[derive(Clone, Copy, Debug)]
struct Sale {
    name: Name,
    /// Higher than that of any older one. One in the place of another has the age of that one.
    age: usize,
    /// Higher than that of any that came before it, whatever it replaced.
    came: usize,
    size: i128,
    /// What it has in common with the sales beside it, which would sell the same coins.
    claim: Claim,
    has_stop: bool,
    /// Whether it is a target, and not another order with a limit.
    is_target: bool,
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

    /// Whether a row of `step` cancels it. A strategy's can't once its time is over.
    fn is_cancelled_by(&self, step: &Step) -> bool {
        let row = row_of(step, |row| row.cancels, self.name);
        row.is_some_and(|row| step.hand_rows.contains(&row) || !self.is_over(step))
    }

    /// Whether it is a strategy's that lives for one bar. It leaves what an order by hand claims, and
    /// none of those is cut for it.
    fn goes_last(&self) -> bool {
        self.name.strategy && self.until.is_none()
    }

    /// When it trades among those that one bar reaches.
    fn turn(&self) -> Turn {
        let ends_at_once = self.until.is_none() || (self.is_market && !self.has_stop);
        let kind = match (ends_at_once, self.is_target) {
            (true, _) => 0,
            (false, false) => AS_IT_CAME,
            (false, true) => 2,
        };
        (self.name.strategy, kind, self.came)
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
    /// the time of the row that would move it had passed. How often one that had expired was
    /// replaced. And how often a sale made the one beside it smaller, a row moved the target beside
    /// its stop or made one there, and an order was smaller by what the one beside it had sold.
    pub(super) seen: [usize; 8],
    /// What each fill sold of a claim: when, as its rows are dated, how much that would have sold
    /// before, and how much it sold.
    sold: Vec<(Claim, Time, i128, i128)>,
}

impl Claims {
    /// The account started over, with only cash.
    pub(super) fn start_over(&mut self) {
        (self.held, self.sales) = (0, Vec::new());
        self.expired.clear();
        self.sold.clear();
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
        // What is left of the sales beside one that filled, which the next answers have to say.
        let mut beside = VecDeque::new();
        let mut last = Turn::default();
        for answer in answers {
            if let Some((name, left)) = beside.pop_front() {
                self.is_cut_beside(answer, name, left);
                continue;
            }
            let place = self.sales.iter().position(|sale| sale.name == answer.name);
            if answer.price.is_some() {
                last = self.follows(last, place, answer.name);
            }
            let Some(place) = place else {
                self.is_new(answer, (step, account), &mut replaced);
                seller = None;
                continue;
            };
            let sale = self.sales[place];
            if answer.price.is_some() {
                beside = self.sell(place, (step, answer));
                seller = Some(sale.name.strategy);
                continue;
            }
            if answer.reason.is_none() {
                self.is_moved(sale, answer, step);
                continue;
            }
            match answer.reason {
                Some(Reason::Cancelled) => assert!(sale.is_cancelled_by(step), "{sale:?}"),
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
        assert!(beside.is_empty(), "nothing said of {beside:?}");
        self.is_what_rests(account);
    }

    /// Checks that the order called `name`, the sale at `place` or a buy, filled after the one whose turn
    /// was `last`. Returns its own turn.
    fn follows(&self, last: Turn, place: Option<usize>, name: Name) -> Turn {
        let turn = match place {
            Some(place) => self.sales[place].turn(),
            // When a buy came isn't known here, so any place among those is right.
            None => (name.strategy, AS_IT_CAME, 0).max(last),
        };
        let kind = |turn: Turn| (turn.0, turn.1);
        assert!(place.is_some() || kind(last) <= (name.strategy, AS_IT_CAME));
        assert!(last <= turn, "{name:?} at {turn:?} after {last:?}");
        turn
    }

    /// Goes through an answer about none of the sales that rest.
    fn is_new(
        &mut self,
        answer: &Answer,
        (step, account): (&Step, &Account),
        replaced: &mut Option<Sale>,
    ) {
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
    }

    /// Checks that `answer` says what is left of the sale called `name`, once the one beside it sold.
    fn is_cut_beside(&mut self, answer: &Answer, name: Name, left: i128) {
        let place = self.sales.iter().position(|sale| sale.name == name);
        let place = place.expect("it rests");
        assert_eq!((answer.name, answer.price), (name, None));
        if left < SMALLEST {
            let ended = (Some(Reason::PartnerFilled), 0.0);
            assert_eq!((answer.reason, answer.remaining), ended);
            self.sales.remove(place);
        } else {
            assert_eq!(answer.reason, Some(Reason::CutToFree));
            assert_eq!(whole(answer.remaining * SIZE_STEPS), -left);
            self.sales[place].size = left;
            self.seen[4] += 1;
        }
    }

    /// Checks that a row moved a stop and asks for the target `sale` where `answer` says it rests.
    fn is_moved(&mut self, sale: Sale, answer: &Answer, step: &Step) {
        assert!(sale.is_target, "{answer:?}");
        assert_eq!(-whole(answer.remaining * SIZE_STEPS), sale.size);
        let moves = |row: &Row| row.stop.is_some() && row.take_profit == answer.limit;
        let mut rows = rows_of(step, sale.name.strategy).iter();
        assert!(rows.any(moves), "{answer:?}");
        self.seen[5] += 1;
    }

    /// What is left of an order for `size` on `claim` that was decided on at `time`, once what the
    /// sale beside it sold since then is off.
    fn left_since(&self, claim: Claim, time: Time, size: i128) -> i128 {
        let since = self
            .sold
            .iter()
            .filter(|&&(of, at, ..)| of == claim && at >= time);
        since.fold(size, |left, &(_, _, before, sold)| {
            let whole = before.max(left);
            left.min(whole - sold)
        })
    }

    /// Checks that no other sale could spare any coins for `sale` when it came to trade.
    fn had_nothing_left(&self, sale: Sale) {
        assert!(sale.name.strategy, "one by hand always has its coins");
        let others = self.sales.iter().filter(|other| other.claim != sale.claim);
        let kept = total(
            others.filter(|other| !other.name.strategy || (other.has_stop && other.is_market)),
        );
        assert!(self.held - kept < SMALLEST, "{sale:?} had coins left");
    }

    /// The sale at `place` filled. An expired one can't come back for another position. Returns the
    /// sales beside it that get smaller, with what is left of each.
    fn sell(&mut self, place: usize, (step, answer): (&Step, &Answer)) -> VecDeque<(Name, i128)> {
        let size = -whole(answer.quantity * SIZE_STEPS);
        self.held -= size;
        let sale = self.sales.remove(place);
        if self.held == 0 {
            self.expired.clear();
        }
        let on_it = self.sales.iter().filter(|other| other.claim == sale.claim);
        let largest = on_it.clone().map(|other| other.size).max();
        let before = size.max(largest.unwrap_or(0));
        let time = if sale.name.strategy {
            shown(step).expect("a price")
        } else {
            step.now
        };
        self.sold.push((sale.claim, time, before, size));
        let smaller = on_it.filter(|other| other.size > before - size);
        smaller.map(|other| (other.name, before - size)).collect()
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
                let asked = whole(row.quantity.unwrap_or(0.0) * SIZE_STEPS).abs();
                let is_left = self.left_since(sale.claim, row.time, asked) > 0;
                let is_before = sale.until.is_some_and(|until| row.time <= until);
                row.time == answer.name.time && is_before && is_left
            });
            named == answer.name && is_its
        });
        assert!(!could, "it could still be replaced: {answer:?}");
    }

    /// Notes the sale that `answer` says rests, as old as `replaced` if that is given.
    fn add(&mut self, answer: &Answer, (step, account): (&Step, &Account), replaced: Option<Sale>) {
        let is_market = answer.stop.is_none() && answer.limit.is_none();
        let claim = claim_of(answer.name, answer.of);
        let row = placed_by(answer, step);
        let is_limit = answer.stop.is_none() && answer.limit.is_some();
        let until = match row {
            // The stop of an order, or a target. That one lives as long as its stop.
            None => {
                let mut stops = self.sales.iter().filter(|sale| sale.has_stop);
                let own = stops.find(|stop| is_limit && stop.claim == claim);
                let mut rows = rows_of(step, answer.name.strategy).iter();
                let of_row = rows.any(|row| row.stop.is_some() && row.take_profit == answer.limit);
                self.seen[6] += usize::from(own.is_some() && of_row);
                own.map_or(Some(UNTIL_CANCELLED), |stop| stop.until)
            }
            Some(row) => {
                self.is_less_what_was_sold(answer, row, replaced);
                let of_stop = replaced.filter(|old| (old.has_stop || old.is_target) && !is_market);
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
            came: self.next_age,
            size: -whole(answer.remaining * SIZE_STEPS),
            claim,
            has_stop: answer.stop.is_some(),
            is_target: is_limit && replaced.map_or(row.is_none(), |old| old.is_target),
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

    /// Checks that the order of `row` in the place of `old` is no larger than what the sale beside
    /// that one left.
    fn is_less_what_was_sold(&mut self, answer: &Answer, row: Row, old: Option<Sale>) {
        let Some(old) = old else {
            return;
        };
        let asked = -whole(row.quantity.unwrap() * SIZE_STEPS);
        let left = self.left_since(old.claim, row.time, asked);
        assert!(-whole(answer.remaining * SIZE_STEPS) <= left, "{answer:?}");
        self.seen[7] += usize::from(left < asked);
    }

    /// Checks that a sale which waits for its price and is larger than the `old` one it replaces takes
    /// no coins that another counts on. A strategy's at the market counts on none that are left to
    /// one by hand.
    fn has_its_coins(&self, answer: &Answer, step: &Step, old: Option<Sale>) {
        let size = -whole(answer.remaining * SIZE_STEPS);
        let waits = answer.stop.is_some() || answer.limit.is_some();
        let own = claim_of(answer.name, answer.of);
        let beside = total(self.sales.iter().filter(|sale| sale.claim == own));
        if !waits || old.is_none_or(|old| size <= old.size.max(beside)) {
            return;
        }
        let others = self.sales.iter().filter(|sale| {
            let goes_later = sale.name.strategy && sale.is_market && !sale.has_stop;
            let may_be_over = sale.until.is_none() || sale.is_over(step);
            sale.claim != own && !may_be_over && (answer.name.strategy || !goes_later)
        });
        let claimed = total(others);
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
        let claimed = total(others.filter_map(|order| known(order.name)));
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
        // One that waits for the same price gives way only as a strategy's to one by hand. What it
        // sells isn't taken off those beside it before it does.
        let stays = |sale: &&Sale| sale.is_market && (seller || !sale.name.strategy);
        let kept = |claim: Claim| {
            let on_it = self.sales.iter().filter(|sale| sale.claim == claim);
            total(on_it.filter(stays))
        };
        let resting = self.sales.iter().filter(|sale| {
            let claims = sale.has_stop || !sale.is_market;
            claims && !stays(sale) && sale.size > kept(sale.claim)
        });
        let too_large = resting.filter(|sale| self.free_for(sale.claim) < sale.size);
        let first = too_large.min_by_key(|sale| {
            let on_it = self.sales.iter().filter(|other| other.claim == sale.claim);
            let has_stop = on_it.clone().any(|other| other.has_stop);
            let age = on_it.map(|other| other.age).min();
            (sale.name.strategy != seller, has_stop, Reverse(age))
        });
        assert_eq!(
            first.map(|first| first.claim),
            Some(sale.claim),
            "another goes first"
        );

        let free = self.free_for(sale.claim).max(kept(sale.claim));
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

    /// What is held for the sales on `claim`: all that no other claims.
    fn free_for(&self, claim: Claim) -> i128 {
        let (by_strategy, ..) = claim;
        let others = self.sales.iter().filter(|sale| {
            // One at the market from the start shares its coins with those set aside for it.
            let claims = sale.has_stop || !sale.is_market;
            sale.claim != claim && claims && (by_strategy || !sale.goes_last())
        });
        self.held - total(others)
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

/// The coins that `sales` count on, those on one claim on the same.
fn total<'a>(sales: impl Iterator<Item = &'a Sale>) -> i128 {
    let mut sizes = BTreeMap::new();
    for sale in sales {
        count_in(&mut sizes, sale.claim, sale.size);
    }
    sizes.into_values().sum()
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

/// The row of `step` that placed the order of `answer`, or `None` for a stop or a target that the
/// account made.
fn placed_by(answer: &Answer, step: &Step) -> Option<Row> {
    // A later one with the name is skipped, and one without a size is no order. One that asks for
    // something else came after the stop of an order that has the name.
    let mut rows = rows_of(step, answer.name.strategy).iter().copied();
    rows.find(|row| {
        let is_order = row.cancels.is_none() && row.quantity != Some(0.0);
        let is_named = row.time == answer.name.time && row.id == Some(answer.name.id);
        let is_like = row.stop == answer.stop && row.limit == answer.limit;
        is_order && is_named && row.quantity == answer.asked && is_like
    })
}

/// The row of `step` that names the order called `name` in the column `of`.
fn row_of(step: &Step, of: impl Fn(&Row) -> Option<Time>, name: Name) -> Option<Row> {
    let rows = step.strategy_rows.iter().chain(&step.hand_rows);
    rows.copied()
        .find(|row| of(row) == Some(name.time) && row.id == Some(name.id))
}
