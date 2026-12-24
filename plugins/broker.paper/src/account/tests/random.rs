//! Random runs of orders and prices, with the whole account worked out a second time from its
//! fills after every step.

use std::collections::{BTreeMap, BTreeSet};

use super::{bar, limit, order, stop};
use crate::account::{Account, Answer, Reason, Step};
use crate::ledger::{Reader, Writer};
use crate::{Bar, Costs, Market, Name, Prices, Row, Time};

/// How many runs there are, each with its own seed, and how many steps each has.
const RUNS: u64 = 150;
const STEPS: usize = 200;
/// The price step and the size step of the runs' market, as parts of 1.
const PRICE_STEPS: f64 = 100.0;
const SIZE_STEPS: f64 = 1_000.0;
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
    /// The rows of each input so far, which may come again.
    sent: [Vec<Row>; 2],
}

impl Run {
    fn new(seed: u64) -> Self {
        Self {
            dice: Dice(seed + 1),
            shown: bar(0, [100.0; 4]),
            now: 0,
            resting: Vec::new(),
            sent: [Vec::new(), Vec::new()],
        }
    }

    fn step(&mut self) -> Step {
        self.now += 1;
        // A strategy decides on the bar before the one that arrives, or on that one.
        let before = self.shown.time;
        let prices = self.prices();
        let decided = if self.dice.one_in(2) {
            before
        } else {
            self.shown.time
        };
        let strategy = 0..self.dice.below(2);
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

    /// Sometimes an order that rests, and more often one that is set aside.
    fn pick(&mut self) -> Option<(Name, bool)> {
        let aside = self.resting.iter().find(|(_, aside)| *aside).copied();
        if aside.is_some() && self.dice.one_in(3) {
            return aside;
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
        if self.dice.one_in(4) {
            row.until = None;
        }
        row.time = time;
        row.id = Some(i64::try_from(self.dice.below(1 << 20)).unwrap());
        if let Some((other, aside)) = self.pick() {
            row.id = Some(other.id);
            row.strategy = other.strategy;
            if !aside && self.dice.one_in(2) {
                row.cancels = Some(other.time);
            } else if other.strategy == strategy {
                row.replaces = Some(other.time);
                if aside {
                    row.quantity = Some(-size);
                    row.stop_loss = None;
                }
            }
        }
        let sent = &mut self.sent[usize::from(strategy)];
        sent.push(row);
        if self.dice.one_in(12) {
            let again = self.dice.below(sent.len() as u64);
            return sent[usize::try_from(again).unwrap()];
        }
        row
    }
}

fn whole(amount: f64) -> i128 {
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

    let (mut coins, mut cash) = (reckoning.coins, reckoning.cash);
    for order in account.open_orders() {
        let size = whole(order.remaining.abs() * SIZE_STEPS);
        assert_eq!(order.closes, order.remaining < 0.0);
        assert!(size >= 10, "at least the smallest: {order:?}");
        if order.closes && !order.aside {
            coins -= size;
        }
        if let Some(limit) = order.limit.filter(|_| !order.closes) {
            cash -= size * whole(limit * PRICE_STEPS);
        }
    }
    assert!(coins >= 0, "more is on sale than is held");
    assert!(cash >= 0, "the buys claim more than there is");
    assert_eq!(whole(standing.free_position * SIZE_STEPS), coins);
    assert!(standing.free_cash >= 0.0);
    let sells_at_market = |order: &&crate::OpenOrder| order.closes && order.aside;
    if account.held == 0 {
        assert!(!account.open_orders().iter().any(|order| order.closes));
    }
    if account.open_orders().iter().find(sells_at_market).is_some() {
        assert!(
            account
                .resting
                .iter()
                .any(crate::orders::Order::sells_at_market)
        );
    }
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
    /// The newest bar so far and its closing price.
    newest: (Time, Option<f64>),
    /// The bar each order was placed in. It fills by the whole of a later one only.
    placed: BTreeMap<Name, Time>,
    ended: BTreeSet<Name>,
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
            placed: BTreeMap::new(),
            ended: BTreeSet::new(),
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
        let was_shown = self.shown;
        let had_price = before
            .1
            .is_some_and(|close| Some(close) == bar.and_then(|bar| bar.close));
        let is_new =
            bar.is_some_and(|bar| bar.time > before.0 || (bar.time == before.0 && !had_price));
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
            let resting = account.open_orders();
            assert!(resting.iter().all(|order| order.name != name), "{name:?}");
            return;
        }
        assert!(!self.ended.contains(&name), "it had ended: {answer:?}");
        if answer.remaining == 0.0 {
            self.ended.insert(name);
            return;
        }
        let is_row = |row: &&Row| row.time == name.time && row.id == Some(name.id);
        let by_strategy = name.strategy && step.strategy_rows.iter().any(|row| is_row(&row));
        let placed = match &step.prices {
            // It was placed before the prices came.
            Prices::Live(_) | Prices::None if by_strategy => before.max(name.time),
            Prices::Live(_) | Prices::None | Prices::Jump(_) => {
                let decided = if by_strategy { name.time } else { Time::MIN };
                self.newest.0.max(decided)
            }
        };
        self.placed.entry(name).or_insert(placed);
    }
}

/// `account` as it is after it was saved and read.
fn restarted(account: &Account) -> Account {
    let mut to = Writer::new();
    account.write(&mut to);
    let bytes = to.finish();
    let read = Account::read(&mut Reader::new(&bytes).unwrap()).unwrap();
    assert_eq!(read.open_orders(), account.open_orders());
    assert_eq!(read.standing(), account.standing());
    read
}

/// Starts `account` over with the cash it had first. The prices it saw stay seen, and its orders
/// have ended.
fn start_over(account: &mut Account, now: Time, (reckoning, watch): (&mut Reckoning, &mut Watch)) {
    let fresh = Account::new(account.market, account.costs, 1_000.0).unwrap();
    let resting = account.resting.len();
    let ended = account.start_over(now, fresh);
    assert_eq!(ended.len(), resting);
    for answer in ended {
        assert_eq!(answer.reason, Some(Reason::Reset));
        assert!(watch.ended.insert(answer.name));
    }
    *reckoning = Reckoning::new(reckoning.fee);
    check(account, reckoning);
}

#[test]
fn the_account_is_what_its_fills_make_it_after_every_step() {
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    let mut seen = [0_usize; 6];
    for seed in 0..RUNS {
        let fee = [0, 2_600, 333_333][usize::try_from(seed % 3).unwrap()];
        let slippage = if seed.is_multiple_of(2) { 0 } else { 1_500 };
        let costs = Costs::new(fee, slippage).unwrap();
        let mut account = Account::new(market, costs, 1_000.0).unwrap();
        let mut reckoning = Reckoning::new(fee);
        let mut run = Run::new(seed);
        let mut watch = Watch::new();
        let mut has_gap = true;
        for _ in 0..STEPS {
            let mut step = run.step();
            // Sometimes the app starts again before the step. What it goes on at is then a bar
            // after a gap.
            if run.dice.one_in(30) {
                account = restarted(&account);
                has_gap = true;
            }
            // Not in every run, since what takes many steps to come about is rare in those that do.
            // More often before a step without a price, whose orders go by the bar from before.
            let often = if step.prices == Prices::None { 4 } else { 40 };
            if seed / 6 % 3 == 0 && run.dice.one_in(often) {
                start_over(&mut account, step.now, (&mut reckoning, &mut watch));
            }
            let answers = account.step(&step);
            if has_gap && let Prices::Live(bars) = &step.prices {
                step.prices = Prices::Jump(bars[0]);
            }
            watch.in_gap = has_gap;
            has_gap &= step.prices == Prices::None;
            watch.check(&step, &answers, &account, slippage == 0);
            for answer in answers {
                reckoning.add(&answer);
                let happened = [
                    answer.price.is_some(),
                    answer.reason == Some(Reason::CutToCash),
                    answer.reason == Some(Reason::CutToFree),
                    answer.reason == Some(Reason::Replaced),
                    answer.reason == Some(Reason::Closed),
                    answer.reason == Some(Reason::Late),
                ];
                for (count, happened) in seen.iter_mut().zip(happened) {
                    *count += usize::from(happened);
                }
            }
            let open = account.open_orders();
            run.resting = open.iter().map(|order| (order.name, order.aside)).collect();
            check(&account, &reckoning);
        }
    }
    assert!(
        seen.iter().all(|&count| count > 20),
        "too few of a kind: {seen:?}"
    );
}
