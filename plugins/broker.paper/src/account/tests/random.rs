//! Random runs of orders and prices, with the whole account worked out a second time from its
//! fills after every step.

use std::collections::{BTreeMap, BTreeSet};

use super::claims::Claims;
use super::{bar, limit, order, stop};
use crate::account::{Account, Answer, OWN_IDS, OpenOrder, Reason, Step};
use crate::amounts::Side;
use crate::orders::Order;
use crate::{Bar, Costs, Ledger, Market, Name, Prices, Row, Time, Title, UNTIL_CANCELLED};

/// How many runs there are, each with its own seed, and how many steps each has.
const RUNS: u64 = 150;
const STEPS: usize = 200;
/// The price step and the size step of the runs' market, as parts of 1.
const PRICE_STEPS: f64 = 100.0;
pub(super) const SIZE_STEPS: f64 = 1_000.0;
const START: i128 = 1_000 * 100 * 1_000;

/// Random numbers that are the same for the same seed (xorshift64*).
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) % end
    }

    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }

    /// A number from `low` up to `low + span`, in hundredths and as a source reads them.
    fn price(&mut self, low: u64, span: u64) -> f64 {
        f64::from(u32::try_from(low * 100 + self.below(span * 100)).unwrap()) / 100.0
    }
}

/// The feed and the user of one run.
struct Run {
    dice: Dice,
    /// The bar shown last. A jump may go back to an older one.
    shown: Bar,
    now: Time,
    /// The orders that rest, and whether each is set aside.
    resting: Vec<(Name, bool)>,
    /// The sales that rest beside another on their claim.
    paired: Vec<Name>,
    /// The sale that expired last, and the bar shown before that.
    expired: Option<(Name, Time)>,
    /// The sale that the one beside it made smaller last, and the last time of a row that was
    /// decided on before.
    cut: Option<(Name, Time)>,
    /// The rows of each input so far, which may come again.
    sent: [Vec<Row>; 2],
    /// The newest bar shown so far.
    newest: Time,
}

impl Run {
    fn new(seed: u64) -> Self {
        Self {
            dice: Dice(seed + 1),
            shown: bar(0, [100.0; 4]),
            now: 0,
            resting: Vec::new(),
            paired: Vec::new(),
            expired: None,
            cut: None,
            sent: [Vec::new(), Vec::new()],
            newest: 0,
        }
    }

    fn step(&mut self) -> Step {
        // About as fast as the bars, so an `until` can pass by either.
        self.now += i64::from(self.dice.one_in(3));
        // A strategy decides on the bar before the one that arrives, or on that one.
        let before = self.shown.time;
        let prices = self.prices();
        self.newest = self.newest.max(self.shown.time);
        let decided = match self.dice.below(16) {
            0..8 => before,
            // Or on one that hasn't come here yet, so its order waits.
            8 => self.shown.time + 2,
            _ => self.shown.time,
        };
        // It answers at once if a sale of its own cut the one beside that.
        let cut = self.cut.filter(|(name, _)| name.strategy);
        let decided = cut.map_or(decided, |(_, last)| last);
        let strategy = 0..self.dice.below(3);
        let by_hand = 0..self.dice.below(3);
        Step {
            now: self.now,
            strategy_reset: self.dice.one_in(40),
            strategy_rows: strategy.map(|_| self.row(decided, true)).collect(),
            prices,
            hand_rows: by_hand.map(|_| self.row(self.now, false)).collect(),
        }
    }

    fn prices(&mut self) -> Prices {
        let close = self.dice.price(80, 40);
        // Back by up to 3, or on.
        let gap = i64::try_from(self.dice.below(8)).unwrap() - 3;
        match self.dice.below(13) {
            0 => Prices::None,
            // The same bar without a closing price that is one.
            12 => Prices::Live(vec![Bar {
                close: Some(0.0),
                ..self.shown
            }]),
            1 => {
                self.shown = bar(self.shown.time + gap, [100.0, 130.0, 70.0, close]);
                Prices::Jump(self.shown)
            }
            2..6 => {
                self.shown = bar(self.shown.time + 1, [close; 4]);
                Prices::Live(vec![self.shown])
            }
            _ => {
                let [high, low] = [self.shown.high, self.shown.low].map(Option::unwrap);
                self.shown.high = Some(high.max(close));
                self.shown.low = Some(low.min(close));
                self.shown.close = Some(close);
                Prices::Live(vec![self.shown])
            }
        }
    }

    /// Sometimes an order that rests, and more often one that is set aside or beside another.
    fn pick(&mut self) -> Option<(Name, bool)> {
        let aside = self.resting.iter().find(|(_, aside)| *aside).copied();
        if aside.is_some() && self.dice.one_in(3) {
            return aside;
        }
        if !self.paired.is_empty() && self.dice.one_in(2) {
            let place = self.dice.below(self.paired.len() as u64);
            return Some((self.paired[usize::try_from(place).unwrap()], false));
        }
        let known = u64::try_from(self.resting.len().max(1)).unwrap();
        let place = usize::try_from(self.dice.below(known)).unwrap();
        self.resting
            .get(place)
            .copied()
            .filter(|_| self.dice.one_in(3))
    }

    fn row(&mut self, time: Time, strategy: bool) -> Row {
        let size = self.dice.price(0, 8);
        let quantity = if self.dice.one_in(2) { size } else { -size };
        let mut row = self.new_row(quantity, time);
        if let Some((other, aside)) = self.pick() {
            row.id = Some(other.id);
            row.strategy = other.strategy;
            let often = if self.paired.contains(&other) { 6 } else { 2 };
            if !aside && self.dice.one_in(often) {
                row.cancels = Some(other.time);
            } else if other.strategy == strategy {
                row.replaces = Some(other.time);
                if self.dice.one_in(2) {
                    row = self.instead_of_an_exit(row, size);
                }
                if aside {
                    row.quantity = Some(-size);
                    row.stop_loss = None;
                    row.take_profit = row.take_profit.filter(|_| row.stop.is_some());
                }
            }
        }
        row = self.late_row(row, size, strategy);
        let sent = &mut self.sent[usize::from(strategy)];
        sent.push(row);
        if self.dice.one_in(12) {
            let again = self.dice.below(sent.len() as u64);
            return sent[usize::try_from(again).unwrap()];
        }
        row
    }

    /// An order that replaces none.
    fn new_row(&mut self, quantity: f64, time: Time) -> Row {
        let mut row = match self.dice.below(4) {
            0 => order(quantity),
            1 => stop(quantity, self.dice.price(80, 40)),
            2 => Row {
                stop: Some(self.dice.price(80, 40)),
                ..limit(quantity, self.dice.price(80, 40))
            },
            _ => limit(quantity, self.dice.price(80, 40)),
        };
        if quantity > 0.0 {
            row.stop_loss = self.dice.one_in(3).then(|| self.dice.price(75, 30));
        }
        if quantity > 0.0 || row.stop.is_some() {
            row.take_profit = self.dice.one_in(3).then(|| self.dice.price(95, 40));
        }
        match self.dice.below(8) {
            0..2 => row.until = None,
            2 => {
                let later = i64::try_from(self.dice.below(8)).unwrap() - 2;
                row.until = Some(time.max(self.shown.time) + later);
            }
            _ => {}
        }
        row.time = time;
        row.id = Some(i64::try_from(self.dice.below(1 << 20)).unwrap());
        row
    }

    /// `row` as a stop, often with a target, which the two orders on one claim are most often moved by.
    fn instead_of_an_exit(&mut self, row: Row, size: f64) -> Row {
        let is_small = self.dice.one_in(2);
        let size = if is_small {
            self.dice.price(0, 2)
        } else {
            size
        };
        // Far enough apart that the two rest for a while.
        let target = Some(self.dice.price(110, 25));
        Row {
            take_profit: target.filter(|_| !self.dice.one_in(4)),
            limit: None,
            stop: Some(self.dice.price(80, 18)),
            quantity: Some(-size),
            stop_loss: None,
            until: Some(UNTIL_CANCELLED),
            ..row
        }
    }

    /// `row`, or one that comes after what it was decided on had changed.
    fn late_row(&mut self, mut row: Row, size: f64, strategy: bool) -> Row {
        // A row that was decided on before the end of the sale it replaces.
        if let Some((other, last)) = self.expired.filter(|(other, _)| other.strategy == strategy)
            && !self.dice.one_in(4)
        {
            row = Row {
                time: last,
                id: Some(other.id),
                quantity: Some(-size),
                stop_loss: None,
                take_profit: row.take_profit.filter(|_| row.stop.is_some()),
                cancels: self.dice.one_in(2).then_some(other.time),
                replaces: Some(other.time),
                strategy,
                ..row
            };
        }
        // One that asks for at least what the sale had before the one beside it sold.
        if let Some((other, last)) = self.cut.take_if(|(other, _)| other.strategy == strategy) {
            row = Row {
                time: last,
                id: Some(other.id),
                replaces: Some(other.time),
                ..stop(-self.dice.price(4, 8), self.dice.price(80, 18))
            };
        }
        row
    }
}

/// `amount`, which is on a step, as a whole number.
pub(super) fn whole(amount: f64) -> i128 {
    #[expect(clippy::cast_possible_truncation, reason = "rounded and small")]
    let whole = amount.round() as i128;
    assert!(
        (amount - amount.round()).abs() < 1e-6,
        "{amount} is on a step"
    );
    whole
}

/// Cash and coins worked out from the fills alone.
struct Reckoning {
    fee: u32,
    cash: i128,
    coins: i128,
    /// What a coin cost on average, in price steps.
    average: f64,
}

impl Reckoning {
    fn new(fee: u32) -> Self {
        Self {
            fee,
            cash: START,
            coins: 0,
            average: 0.0,
        }
    }

    fn add(&mut self, fill: &Answer) {
        let Some(price) = fill.price else {
            assert_eq!((fill.quantity, fill.fee), (0.0, 0.0));
            return;
        };
        let coins = whole(fill.quantity * SIZE_STEPS);
        let value = coins * whole(price * PRICE_STEPS);
        let fee = (value.abs() * i128::from(self.fee)).div_euclid(1_000_000);
        let is_whole = (value.abs() * i128::from(self.fee)).rem_euclid(1_000_000) == 0;
        if coins > 0 {
            #[expect(clippy::cast_precision_loss, reason = "small in these runs")]
            let [held, cost, all] =
                [self.coins, value, self.coins + coins].map(|whole| whole as f64);
            self.average = (self.average * held + cost) / all;
        }
        self.coins += coins;
        self.cash -= value + fee + i128::from(!is_whole);
    }
}

/// Checks `account` against `reckoning`, and its claims against its open orders.
fn check(account: &Account, reckoning: &Reckoning) {
    let standing = account.standing();
    let ages = account.resting.iter().map(|order| order.age);
    assert!(
        ages.is_sorted_by(|one, next| one < next),
        "each its own age"
    );
    assert_eq!(account.cash, reckoning.cash);
    assert_eq!(i128::from(account.held), reckoning.coins);
    assert_eq!(whole(standing.position * SIZE_STEPS), reckoning.coins);
    assert!(reckoning.cash >= 0 && reckoning.coins >= 0);
    assert_eq!(standing.average.is_some(), reckoning.coins > 0);
    if let Some(average) = standing.average {
        // Half a step of cash for each buy after a sale, over the coins held then.
        let off = (average * PRICE_STEPS - reckoning.average).abs();
        assert!(off < 0.5, "{average} and not {}", reckoning.average);
    }

    // A stop and what is beside it would sell the same coins.
    let (mut on_sale, mut live) = (BTreeMap::new(), BTreeMap::new());
    let mut cash = reckoning.cash;
    for order in account.open_orders() {
        let size = whole(order.remaining.abs() * SIZE_STEPS);
        assert_eq!(order.closes, order.remaining < 0.0);
        assert!(size >= 10, "at least the smallest: {order:?}");
        let claim = claim_of(order.name, order.of);
        if order.closes {
            count_in(&mut on_sale, claim, size);
        }
        if order.closes && !order.aside {
            let is_market = account
                .resting
                .iter()
                .any(|rests| rests.name == order.name && rests.is_market());
            // Only a strategy's sale that waits for a price or ends at once can claim what others do
            // too.
            if !(order.name.strategy && (is_market || order.until.is_none())) {
                count_in(&mut live, claim, size);
            }
        }
        if let Some(limit) = order.limit.filter(|_| !order.closes) {
            cash -= size * whole(limit * PRICE_STEPS);
        }
    }
    let [on_sale, live] = [on_sale, live].map(|sizes| sizes.into_values().sum::<i128>());
    assert!(live <= reckoning.coins, "more is on sale than is held");
    assert!(cash >= 0, "the buys claim more than there is");
    let free = (reckoning.coins - on_sale).max(0);
    assert_eq!(whole(standing.free_position * SIZE_STEPS), free);
    assert!(standing.free_cash >= 0.0);
    if account.held == 0 {
        assert!(!account.open_orders().iter().any(|order| order.closes));
    }
    is_aside_for_a_reason(account, reckoning.coins);
}

/// Checks that each order of `account` that is set aside lacks its coins.
fn is_aside_for_a_reason(account: &Account, held: i128) {
    for order in account.resting.iter().filter(|order| order.aside) {
        // It would be live if it had its coins beside those that are and the sales that wait. A
        // strategy's never holds back an order by hand.
        let own = claim_of(order.name, order.of);
        let mut needed = BTreeMap::new();
        for other in &account.resting {
            let of = claim_of(other.name, other.of);
            let is_for = other.sells_at_market() && (order.name.strategy || !other.name.strategy);
            let is_left = !order.name.strategy && other.sells_what_is_left();
            let is_claim = other.side == Side::Sell && !other.sells_at_market() && !other.aside;
            if (other.side == Side::Sell && of == own) || is_for || (is_claim && !is_left) {
                count_in(&mut needed, of, i128::from(other.size));
            }
        }
        let needed: i128 = needed.into_values().sum();
        assert!(needed > held, "for nothing: {order:?}");
    }
}

/// What the sales on one claim have in common: the input, the time of the order they came with, or
/// their own, and the lower half of the id.
pub(super) fn claim_of(name: Name, of: Option<Time>) -> (bool, Time, i64) {
    let id = name.id % (1 << 32);
    (name.strategy, of.unwrap_or(name.time), id)
}

/// Makes the claim `of` in `sizes` at least `size`.
pub(super) fn count_in<K: Ord>(sizes: &mut BTreeMap<K, i128>, of: K, size: i128) {
    let counted = sizes.entry(of).or_insert(0);
    *counted = size.max(*counted);
}

/// The bar an order for one bar counts from: the one shown, or a strategy's own if that is later.
fn counts_from(name: Name, shown: Time) -> Time {
    if name.strategy && name.time > shown {
        name.time
    } else {
        shown
    }
}

/// What each order may have seen, kept apart from the account.
struct Watch {
    /// The newest bar so far and its closing price, as far as the account can know them.
    newest: (Time, Option<f64>),
    /// The newest bar of all.
    newest_shown: Time,
    /// The bar each order was placed in. It fills by the whole of a later one only.
    placed: BTreeMap<Name, Time>,
    ended: BTreeSet<Name>,
    /// The orders that are set aside.
    aside: BTreeSet<Name>,
    /// The bar shown last.
    shown: Time,
    /// The last bar shown that counted. One that a jump without news went on at counts only once a
    /// price arrives in it.
    counted: Time,
    /// Whether the account was in a gap before this step, as at its start.
    in_gap: bool,
    /// The bar each order for one bar counts from, and how many new ones after that it has seen.
    bars: BTreeMap<Name, (Time, usize)>,
}

impl Watch {
    fn new() -> Self {
        Self {
            newest: (Time::MIN, None),
            newest_shown: Time::MIN,
            placed: BTreeMap::new(),
            ended: BTreeSet::new(),
            aside: BTreeSet::new(),
            shown: Time::MIN,
            counted: Time::MIN,
            in_gap: true,
            bars: BTreeMap::new(),
        }
    }

    /// Checks the answers of `step`. Without slippage, also that no fill is at a price from before
    /// its order.
    fn check(&mut self, step: &Step, answers: &[Answer], account: &Account, exact: bool) {
        let before = self.newest;
        let (bar, jumps) = match &step.prices {
            Prices::Live(bars) => (Some(bars[0]), false),
            Prices::Jump(bar) => (Some(*bar), true),
            Prices::None => (None, false),
        };
        if let Some(bar) = bar.filter(|bar| bar.time >= self.newest.0) {
            let close = bar.close.filter(|&close| close > 0.0);
            let had = before.1.filter(|_| bar.time == before.0);
            self.newest = (bar.time, close.or(had));
        }
        self.newest_shown = self.newest_shown.max(self.newest.0);
        let was_shown = self.shown;
        // Only a closing price can be news after a jump.
        let close = bar.and_then(|bar| bar.close).filter(|&close| close > 0.0);
        let is_later = bar.is_some_and(|bar| bar.time > before.0);
        let is_same = bar.is_some_and(|bar| bar.time == before.0);
        let is_new = close.is_some() && (is_later || (is_same && close != before.1));
        let is_new = self.count_bars(bar, jumps, is_new);
        if let Some(bar) = bar.filter(|_| jumps) {
            for placed in self.placed.values_mut() {
                *placed = bar.time.max(*placed);
            }
        }
        for answer in answers {
            let expired = answer.reason == Some(Reason::Expired);
            if let Some((_, bars)) = self.bars.get(&answer.name).filter(|_| expired) {
                assert!(*bars >= 1, "its bar never came: {answer:?}");
                assert!(*bars >= 2 || jumps, "its bar was on: {answer:?}");
            }
            if let Some(price) = answer.price.filter(|_| exact) {
                let bar = bar.expect("a price");
                let is_later = !jumps && bar.time > self.placed[&answer.name];
                if is_later {
                    let shown = bar.low.unwrap()..=bar.high.unwrap();
                    assert!(shown.contains(&price), "{price} in {bar:?}");
                } else {
                    assert_eq!(Some(price), bar.close, "{answer:?}");
                }
                let is_new = bar.time > before.0 || (bar.time == before.0 && bar.close != before.1);
                assert!(!jumps || is_new, "an old price: {answer:?}");
            }
            self.follow(answer, step, account, before.0);
        }
        self.start_counting(step, account, (was_shown, is_new));
        self.takes_back(step, account);
    }

    /// Notes that the user saw all bars before a row by hand that takes an order back.
    fn takes_back(&mut self, step: &Step, account: &Account) {
        let by_hand = step.prices == Prices::None && step.strategy_rows.is_empty();
        let resting = account.resting.iter();
        for order in resting.filter(|order| by_hand && !order.aside) {
            if self.aside.contains(&order.name)
                && let Some(placed) = self.placed.get_mut(&order.name)
            {
                *placed = self.newest_shown.max(*placed);
            }
        }
        let aside = account.resting.iter().filter(|order| order.aside);
        self.aside = aside.map(|order| order.name).collect();
    }

    /// Counts the bar of a step for each order for one bar.
    /// One that a jump goes on at counts only if it was never seen, or else with the next price in
    /// it. Returns whether it is a new one.
    fn count_bars(&mut self, bar: Option<Bar>, jumps: bool, was_never_seen: bool) -> bool {
        let Some(bar) = bar else {
            return false;
        };
        let has_news = if jumps {
            was_never_seen
        } else {
            bar.time > self.shown || bar.close.is_some_and(|close| close > 0.0)
        };
        let is_new = bar.time > self.counted && has_news;
        if is_new || bar.time < self.counted {
            self.counted = bar.time;
        }
        self.shown = bar.time;
        for (name, (from, bars)) in &mut self.bars {
            if jumps && *bars == 0 {
                *from = counts_from(*name, bar.time).min(*from);
            }
            if is_new && (bar.time > *from || *bars > 0) {
                *bars += 1;
            }
        }
        is_new
    }

    /// Checks that no order for one bar rests past the second new bar after its own, and starts to
    /// count for the ones that came with `step`.
    fn start_counting(
        &mut self,
        step: &Step,
        account: &Account,
        (was_shown, is_new): (Time, bool),
    ) {
        let open = account.open_orders().into_iter();
        for order in open.filter(|order| order.until.is_none()) {
            if let Some((_, bars)) = self.bars.get(&order.name) {
                assert!(*bars < 2, "it outlived its bar: {order:?}");
                continue;
            }
            // A strategy's was placed before the prices of the step came.
            let was_before = step.prices != Prices::None && order.name.strategy;
            let shown = if self.in_gap {
                // Its own bar is the first after the gap.
                if step.prices == Prices::None {
                    Time::MAX
                } else {
                    self.shown
                }
            } else if was_before {
                was_shown.min(self.shown)
            } else {
                self.shown
            };
            let from = counts_from(order.name, shown);
            let bars = usize::from(!self.in_gap && was_before && is_new && self.shown > from);
            self.bars.insert(order.name, (from, bars));
        }
    }

    /// Notes when an order was placed and that it ends once.
    fn follow(&mut self, answer: &Answer, step: &Step, account: &Account, before: Time) {
        let name = answer.name;
        if answer.reason == Some(Reason::Late) {
            // An order that fills later in the step can give its stop the name of a late row.
            let is_new_stop = |order: &Order| order.fresh && order.name.id >= OWN_IDS;
            let mut resting = account.resting.iter();
            let named = resting.find(|order| order.name == name);
            assert!(named.is_none_or(is_new_stop), "{named:?}");
            return;
        }
        assert!(!self.ended.contains(&name), "it had ended: {answer:?}");
        if answer.remaining == 0.0 {
            self.ended.insert(name);
            return;
        }
        if !name.strategy {
            // The user saw all bars that were shown. The stop of an order counts from the later of
            // its fill and that.
            let entry = Name {
                id: name.id % OWN_IDS,
                ..name
            };
            let placed = match self.placed.get(&entry) {
                Some(&placed) => placed.max(self.newest.0),
                None => self.newest_shown,
            };
            self.placed.entry(name).or_insert(placed);
            return;
        }
        // Its row, or that of the stop it was made beside.
        let row = step.strategy_rows.iter().find(|row| {
            let is_its = row.time == name.time && row.id == Some(name.id);
            let is_beside = row.id.is_some_and(|id| id % OWN_IDS == name.id % OWN_IDS)
                && row.quantity.is_some_and(|quantity| quantity < 0.0)
                && row
                    .take_profit
                    .is_some_and(|price| Some(price) == answer.limit);
            is_its || is_beside
        });
        let placed = match (&step.prices, row) {
            // It was placed before the prices came.
            (Prices::Live(_) | Prices::None, Some(row)) => before.max(row.time),
            (_, row) => self.newest.0.max(row.map_or(Time::MIN, |row| row.time)),
        };
        self.placed.entry(name).or_insert(placed);
    }
}

/// The account of one run and what the store has of it.
struct Book {
    ledger: Ledger,
    stored: Option<Vec<u8>>,
    fresh: Account,
}

impl Book {
    fn new(fresh: Account) -> Self {
        Self {
            ledger: Ledger::begin(Title::default(), Ok::<_, ()>(&[]), (0, fresh.clone())).unwrap(),
            stored: None,
            fresh,
        }
    }

    fn account(&self) -> &Account {
        self.ledger.account()
    }

    /// Does `step` and stores what it says needs that.
    fn step(&mut self, step: &Step) -> Vec<Answer> {
        self.ledger.step(step);
        self.save()
    }

    fn save(&mut self) -> Vec<Answer> {
        if self.ledger.needs_save() {
            self.store()
        } else {
            Vec::new()
        }
    }

    fn store(&mut self) -> Vec<Answer> {
        let save = self.ledger.save();
        self.stored = save.values.last().map(|(_, value)| value.clone());
        self.ledger.stored(save).answers
    }

    /// Goes on with what is in the store, as after a restart. Only prices may be missing there.
    fn restart(&mut self) {
        let read = Ledger::open("", "", Ok::<_, ()>(self.stored.as_deref())).unwrap();
        let begun = || Ledger::begin(Title::default(), Ok::<_, ()>(&[]), (0, self.fresh.clone()));
        let read = read.unwrap_or_else(|| begun().unwrap());
        assert_eq!(
            read.account().without_prices(),
            self.account().without_prices()
        );
        self.ledger = read;
    }

    /// Starts the account over with the cash it had first. The prices it saw stay seen, and its
    /// orders have ended.
    fn start_over(&mut self, now: Time, (reckoning, watch): (&mut Reckoning, &mut Watch)) {
        let resting = self.account().resting.len();
        self.ledger.start_over(now, (0, self.fresh.clone()));
        let ended = self.save();
        assert_eq!(ended.len(), resting);
        for answer in ended {
            assert_eq!(answer.reason, Some(Reason::Reset));
            assert!(watch.ended.insert(answer.name));
        }
        *reckoning = Reckoning::new(reckoning.fee);
        check(self.account(), reckoning);
    }
}

/// The names of the sales in `open` that share their claim with another one.
fn paired(open: &[OpenOrder]) -> Vec<Name> {
    let sales = || open.iter().filter(|order| order.closes);
    let claim = |order: &OpenOrder| claim_of(order.name, order.of);
    let is_beside = |order: &&OpenOrder| {
        let mut others = sales().filter(|other| other.name != order.name);
        others.any(|other| claim(other) == claim(order))
    };
    let paired = sales().filter(is_beside);
    paired.map(|order| order.name).collect()
}

/// The last sale that the one beside it made smaller in `step`, and the last time of a row that was
/// decided on before that.
fn cut_beside(step: &Step, answers: &[Answer]) -> Option<(Name, Time)> {
    let bar = match &step.prices {
        Prices::Live(bars) => bars[0].time,
        Prices::Jump(bar) => bar.time,
        Prices::None => return None,
    };
    let (mut sold, mut cut) = (None, None);
    for answer in answers.iter().filter(|answer| answer.closes) {
        let claim = Some(claim_of(answer.name, answer.of));
        if answer.price.is_some() {
            sold = claim;
        } else if answer.remaining < 0.0 && sold == claim {
            let time = if answer.name.strategy { bar } else { step.now };
            cut = Some((answer.name, time));
        }
    }
    cut
}

/// Counts `answer` among those it is one of, so that no kind is missing from the runs.
fn count(seen: &mut [usize; 7], answer: &Answer) {
    let kinds: [fn(&Answer) -> bool; 7] = [
        |answer| answer.price.is_some(),
        |answer| answer.reason == Some(Reason::CutToCash),
        |answer| answer.reason == Some(Reason::CutToFree),
        |answer| answer.reason == Some(Reason::Replaced),
        |answer| answer.reason == Some(Reason::Closed),
        |answer| answer.reason == Some(Reason::Late),
        |answer| answer.reason == Some(Reason::PartnerFilled),
    ];
    for (count, is_one) in seen.iter_mut().zip(kinds) {
        *count += usize::from(is_one(answer));
    }
}

/// The orders of `account` that wait for any price.
fn at_market(account: &Account) -> Vec<Name> {
    let waiting = account.resting.iter().filter(|order| order.is_market());
    waiting.map(|order| order.name).collect()
}

/// Starts the app again.
fn restart(run: &mut Run, book: &mut Book, watch: &mut Watch) {
    if run.dice.one_in(4) {
        // The account knows all prices, also those that alone need no save.
        book.store();
    } else {
        // Or it knows them up to the last save, but the clock is past the bars that were shown.
        run.now = run.now.max(run.newest);
    }
    book.restart();
    // The feed goes on near the newest one it knows, so the others come a second time.
    run.shown.time = book.account().newest_time().max(0);
    watch.newest = book.account().newest.unwrap_or((Time::MIN, None));
}

/// Checks that nothing the runs are there for came up only a few times.
fn are_enough(seen: &[usize], least: usize) {
    let all = seen.iter().all(|&count| count > least);
    assert!(all, "too few of a kind: {seen:?}");
}

#[test]
fn the_account_is_what_its_fills_make_it_after_every_step() {
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    let mut seen = [0_usize; 7];
    let mut of_stops = [0_usize; 8];
    for seed in 0..RUNS {
        let fee = [0, 2_600, 333_333][usize::try_from(seed % 3).unwrap()];
        let slippage = if seed.is_multiple_of(2) { 0 } else { 1_500 };
        let costs = Costs::new(fee, slippage).unwrap();
        let mut book = Book::new(Account::new(market, costs, 1_000.0).unwrap());
        let mut reckoning = Reckoning::new(fee);
        let mut run = Run::new(seed);
        let mut watch = Watch::new();
        let mut claims = Claims::default();
        let (mut has_gap, mut was_silent) = (true, false);
        for _ in 0..STEPS {
            let shown = run.shown.time;
            // Sometimes the app starts again before the step, and more often after one that had rows
            // and no answers. What it goes on at is then a bar after a gap.
            if run.dice.one_in(if was_silent { 2 } else { 20 }) {
                restart(&mut run, &mut book, &mut watch);
                has_gap = true;
            }
            let mut step = run.step();
            // Not in every run, since what takes many steps to come about is rare in those that do.
            // More often before a step without a price, whose orders go by the bar from before.
            let often = if step.prices == Prices::None { 4 } else { 40 };
            if seed / 6 % 3 == 0 && run.dice.one_in(often) {
                book.start_over(step.now, (&mut reckoning, &mut watch));
                claims.start_over();
            }
            let waiting = at_market(book.account());
            let answers = book.step(&step);
            was_silent = answers.is_empty() && step.strategy_rows.len() + step.hand_rows.len() > 0;
            let account = book.account();
            claims.check((&step, &answers), account, &waiting);
            if has_gap && let Prices::Live(bars) = &step.prices {
                step.prices = Prices::Jump(bars[0]);
            }
            watch.in_gap = has_gap;
            has_gap &= step.prices == Prices::None;
            watch.check(&step, &answers, account, slippage == 0);
            run.cut = cut_beside(&step, &answers).or(run.cut);
            for answer in answers {
                reckoning.add(&answer);
                count(&mut seen, &answer);
                if answer.closes && answer.reason == Some(Reason::Expired) {
                    run.expired = Some((answer.name, shown));
                }
            }
            let open = account.open_orders();
            run.resting = open.iter().map(|order| (order.name, order.aside)).collect();
            run.paired = paired(&open);
            check(account, &reckoning);
        }
        for (count, seen) in of_stops.iter_mut().zip(claims.seen) {
            *count += seen;
        }
    }
    are_enough(&of_stops, 10);
    are_enough(&seen, 20);
}
