//! Random runs of orders and prices, with the whole account worked out a second time from its
//! fills after every step.

use super::{bar, limit, order, stop};
use crate::account::{Account, Answer, Reason, Step};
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
    newest: Bar,
    now: Time,
    names: Vec<Name>,
}

impl Run {
    fn new(seed: u64) -> Self {
        Self {
            dice: Dice(seed + 1),
            newest: bar(0, [100.0; 4]),
            now: 0,
            names: Vec::new(),
        }
    }

    fn step(&mut self) -> Step {
        self.now += 1;
        // A strategy decides on the bar before the one that arrives.
        let decided = self.newest.time;
        let prices = self.prices();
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
        let gap = i64::try_from(self.dice.below(4)).unwrap();
        match self.dice.below(12) {
            0 => Prices::None,
            1 => {
                self.newest = bar(self.newest.time + gap, [100.0, 130.0, 70.0, close]);
                Prices::Jump(self.newest)
            }
            2..6 => {
                self.newest = bar(self.newest.time + 1, [close; 4]);
                Prices::Live(vec![self.newest])
            }
            _ => {
                let [high, low] = [self.newest.high, self.newest.low].map(Option::unwrap);
                self.newest.high = Some(high.max(close));
                self.newest.low = Some(low.min(close));
                self.newest.close = Some(close);
                Prices::Live(vec![self.newest])
            }
        }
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
            row.target = self.dice.one_in(6).then(|| self.dice.price(95, 30));
        }
        if self.dice.one_in(4) {
            row.until = None;
        }
        row.time = time;
        row.id = Some(i64::try_from(self.dice.below(1 << 20)).unwrap());
        let known = self.names.len().max(1);
        let other = self
            .names
            .get(usize::try_from(self.dice.below(known as u64)).unwrap());
        if let Some(other) = other.filter(|_| self.dice.0.is_multiple_of(3)) {
            row.id = Some(other.id);
            row.strategy = other.strategy;
            if self.dice.one_in(2) {
                row.cancels = Some(other.time);
            } else if other.strategy == strategy {
                row.replaces = Some(other.time);
            }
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
}

impl Reckoning {
    fn add(&mut self, fill: &Answer) {
        let Some(price) = fill.price else {
            assert_eq!((fill.quantity, fill.fee), (0.0, 0.0));
            return;
        };
        let coins = whole(fill.quantity * SIZE_STEPS);
        let value = coins * whole(price * PRICE_STEPS);
        let fee = (value.abs() * i128::from(self.fee)).div_euclid(1_000_000);
        let is_whole = (value.abs() * i128::from(self.fee)).rem_euclid(1_000_000) == 0;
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

/// Checks that a fill without slippage is at a price the newest bar has shown.
fn check_price(fill: &Answer, step: &Step) {
    let Some(price) = fill.price else {
        return;
    };
    let shown = match &step.prices {
        Prices::Live(bars) => bars[0],
        Prices::Jump(bar) => {
            // Only the price it came with.
            assert_eq!(Some(price), bar.close);
            *bar
        }
        Prices::None => panic!("a fill without a price"),
    };
    assert!(shown.low.unwrap() <= price && price <= shown.high.unwrap());
}

#[test]
fn the_account_is_what_its_fills_make_it_after_every_step() {
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    let mut seen = [0_usize; 5];
    for seed in 0..RUNS {
        let fee = [0, 2_600, 333_333][usize::try_from(seed % 3).unwrap()];
        let slippage = if seed.is_multiple_of(2) { 0 } else { 1_500 };
        let costs = Costs::new(fee, slippage).unwrap();
        let mut account = Account::new(market, costs, 1_000.0).unwrap();
        let mut reckoning = Reckoning {
            fee,
            cash: START,
            coins: 0,
        };
        let mut run = Run::new(seed);
        for _ in 0..STEPS {
            let step = run.step();
            for answer in account.step(&step) {
                reckoning.add(&answer);
                if slippage == 0 {
                    check_price(&answer, &step);
                }
                let happened = [
                    answer.price.is_some(),
                    answer.reason == Some(Reason::CutToCash),
                    answer.reason == Some(Reason::CutToFree),
                    answer.reason == Some(Reason::Replaced),
                    answer.reason == Some(Reason::Closed),
                ];
                for (count, happened) in seen.iter_mut().zip(happened) {
                    *count += usize::from(happened);
                }
            }
            run.names = account
                .open_orders()
                .iter()
                .map(|order| order.name)
                .collect();
            check(&account, &reckoning);
        }
    }
    assert!(
        seen.iter().all(|&count| count > 20),
        "too few of a kind: {seen:?}"
    );
}
