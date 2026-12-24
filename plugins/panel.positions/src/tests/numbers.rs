//! Every number on the panel against the one it comes from, read back from the drawn text, on many
//! made-up accounts of markets with different steps.

use achart_sdk::core::{ColumnMeta, Dataset, Precision};

use super::made::{Account, FILLS, LIVE, ORDERS, STANDING, TERMS, data};
use super::rows_of;
use crate::table::Tab;

const FEE: f64 = 0.004;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u64) -> i64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963);
        i64::try_from((self.0 >> 33) % end).unwrap()
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[usize::try_from(self.below(of.len() as u64)).unwrap()]
    }
}

/// A number of steps of `10^-decimals`, which writes itself without rounding.
#[derive(Clone, Copy, Debug)]
struct Exact {
    steps: i64,
    decimals: u32,
}

impl Exact {
    fn text(self) -> String {
        let one = 10_u64.pow(self.decimals);
        let steps = self.steps.unsigned_abs();
        let sign = if self.steps < 0 { "-" } else { "" };
        let after = steps % one;
        let width = usize::try_from(self.decimals).unwrap();
        if width == 0 {
            format!("{sign}{steps}")
        } else {
            format!("{sign}{}.{after:0width$}", steps / one)
        }
    }

    fn value(self) -> f64 {
        self.text().parse().unwrap()
    }

    fn with(self, steps: i64) -> Self {
        Self { steps, ..self }
    }
}

/// What a cell says, without the signs of money, of percent and of thousands.
fn plain(cell: &str) -> String {
    let cell = cell.replace('\u{2212}', "-");
    cell.replace([',', '$', '%', '+'], "")
}

/// Whether two texts write one number, with as many zeros behind it as they like.
fn is_same(cell: &str, source: Exact) -> bool {
    let least = |text: &str| {
        let text = if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.')
        } else {
            text
        };
        text.to_owned()
    };
    least(&plain(cell)) == least(&source.text())
}

/// The decimals that all `sizes` of a tab have by the rule: what the longest needs, but at least
/// `least`.
fn decimals_of(sizes: impl IntoIterator<Item = Exact>, least: usize) -> usize {
    let needed = sizes.into_iter().map(|size| {
        let text = size.text();
        let decimals = text.split_once('.').map_or("", |(_, decimals)| decimals);
        decimals.trim_end_matches('0').len()
    });
    needed.fold(least, usize::max)
}

/// Whether `cell` has so many `decimals`.
fn has_decimals(cell: &str, decimals: usize) -> bool {
    let written = cell.split_once('.').map_or(0, |(_, written)| written.len());
    written == decimals
}

/// Whether `cell` is `value` rounded to its second decimal, with the right sign.
fn is_near(cell: &str, value: f64) -> bool {
    let shown: f64 = plain(cell).parse().unwrap();
    let has_sign = shown == 0.0 || (shown > 0.0) == (value > 0.0);
    has_sign && (shown - value).abs() <= 0.005 + value.abs() * 1e-9
}

/// A market with its steps, and an account in it.
struct Case {
    dice: Dice,
    size: Exact,
    price: Exact,
    last: Exact,
    /// The fewest decimals of a size: 4, or the step's if the broker says that it has fewer.
    least: usize,
    account: Account,
}

impl Case {
    fn new(seed: u64) -> Self {
        let mut dice = Dice(seed);
        for _ in 0..4 {
            dice.below(2);
        }
        let zero = |decimals| Exact { steps: 0, decimals };
        let (size, price) = (
            zero(dice.one_of(&[0, 1, 4, 8])),
            zero(dice.one_of(&[0, 1, 2, 5])),
        );
        let last = price.with(1 + dice.below(9_000_000));
        let mut account = Account::empty();
        let bars = data(
            "time close volume",
            &[&format!("9/13:00 {} 2", last.text())],
        );
        // What the source's legend shows of a price and of a volume mustn't matter.
        account.bars = legend(&bars, dice.one_of(&[0, 1, 8]));
        let steps = [size.with(1).text(), price.with(1).text()].join(" ");
        let has_steps = dice.below(3) != 0;
        let steps = if has_steps { steps } else { "- -".to_owned() };
        account.terms = data(TERMS, &[&format!("1 {FEE} {steps}")]);
        Self {
            dice,
            size,
            price,
            last,
            least: if has_steps {
                usize::try_from(size.decimals.min(4)).unwrap()
            } else {
                4
            },
            account,
        }
    }

    fn some_size(&mut self) -> Exact {
        self.size.with(1 + self.dice.below(5_000_000_000))
    }

    fn some_price(&mut self) -> Exact {
        self.price.with(1 + self.dice.below(9_000_000))
    }

    fn signed(&mut self, size: Exact) -> Exact {
        size.with(size.steps * self.dice.one_of(&[1, -1]))
    }
}

fn legend(bars: &Dataset, decimals: u8) -> Dataset {
    let columns = bars.columns().iter().cloned().map(|column| {
        let precision = if column.name == "time" {
            Precision::Auto
        } else {
            Precision::Decimals(decimals)
        };
        column.with_meta(ColumnMeta {
            precision,
            ..ColumnMeta::default()
        })
    });
    Dataset::new(columns.collect(), Some("time")).unwrap()
}

/// The cells of `tab`, row by row.
fn cells(tab: Tab, account: &Account) -> Vec<Vec<String>> {
    let rows = rows_of(tab, account, &LIVE);
    let cells = rows
        .iter()
        .map(|row| row.split(" | ").map(str::to_owned).collect());
    cells.collect()
}

#[test]
fn a_positions_and_a_balances_numbers_are_the_accounts() {
    for seed in 0..200 {
        let mut case = Case::new(seed);
        let whole = case.some_size();
        let position = case.signed(whole);
        let average = case.some_price();
        let free =
            position.with(case.dice.below(position.steps.unsigned_abs()) * position.steps.signum());
        let funds = Exact {
            steps: case.dice.below(9_000_000),
            decimals: 2,
        };
        let free_funds = funds.with(case.dice.below(funds.steps.unsigned_abs() + 1));
        let row = [position, average, free, funds, free_funds]
            .map(Exact::text)
            .join(" ");
        case.account.positions = data(STANDING, &[&format!("9/13:00 {row}")]);

        let row = &cells(Tab::Positions, &case.account)[0];
        let (size, last, cost) = (position.value(), case.last.value(), average.value());
        assert!(is_same(&row[1], position), "size {seed}: {row:?}");
        assert!(is_same(&row[2], average), "average {seed}: {row:?}");
        assert!(is_same(&row[3], case.last), "last {seed}: {row:?}");
        assert!(is_near(&row[4], last * size), "value {seed}: {row:?}");
        assert!(
            is_near(&row[5], last * size - cost * size),
            "gain {seed}: {row:?}"
        );
        let share = (last - cost) / cost * 100.0 * size.signum();
        assert!(is_near(&row[6], share), "percent {seed}: {row:?}");

        let decimals = decimals_of([position], case.least);
        assert!(has_decimals(&row[1], decimals), "size {seed}: {row:?}");

        let rows = cells(Tab::Balances, &case.account);
        let held = funds.with(funds.steps - free_funds.steps);
        assert!(
            is_same(&rows[0][1], funds) && is_same(&rows[0][3], free_funds),
            "{rows:?}"
        );
        assert!(
            is_same(&rows[0][2], held) && is_same(&rows[0][4], funds),
            "{rows:?}"
        );
        let claimed = position.with(position.steps - free.steps);
        assert!(
            is_same(&rows[1][1], position) && is_same(&rows[1][3], free),
            "{seed} {rows:?}"
        );
        assert!(is_same(&rows[1][2], claimed), "in orders {seed}: {rows:?}");
        let decimals = decimals_of([position, claimed, free], case.least);
        let is_level = |cell: &String| has_decimals(cell, decimals);
        assert!(rows[1][1..4].iter().all(is_level), "{seed}: {rows:?}");
        assert!(is_near(&rows[1][4], last * size), "{seed} {rows:?}");
    }
}

#[test]
fn an_orders_numbers_are_the_brokers() {
    for seed in 0..200 {
        let mut case = Case::new(seed);
        let held = case.some_size();
        let position = case.signed(held);
        let average = case.some_price();
        let row = format!("9/13:00 {} {} 0 1 1", position.text(), average.text());
        case.account.positions = data(STANDING, &[&row]);
        let orders: Vec<_> = (0..4)
            .map(|_| {
                let left = case.some_size();
                let left = case.signed(left);
                let filled = left.with(case.dice.below(9_000) * left.steps.signum());
                (left, filled, case.some_price(), case.dice.below(2) == 0)
            })
            .collect();
        let rows = orders
            .iter()
            .enumerate()
            .map(|(id, (left, filled, price, stops))| {
                let price = price.text();
                let prices = if *stops {
                    format!("- {price}")
                } else {
                    format!("{price} -")
                };
                format!(
                    "9/13:00 {id} {} {} {prices} - -",
                    left.text(),
                    filled.text()
                )
            });
        let rows: Vec<String> = rows.collect();
        case.account.orders = data(ORDERS, &rows.iter().map(String::as_str).collect::<Vec<_>>());

        let rows = cells(Tab::Orders, &case.account);
        assert_eq!(rows.len(), orders.len());
        let sizes = orders.iter().flat_map(|(left, filled, ..)| {
            let whole = left.with(left.steps + filled.steps);
            [whole, *filled]
        });
        let decimals = decimals_of(sizes, case.least);
        let is_level =
            |row: &Vec<String>| has_decimals(&row[3], decimals) && has_decimals(&row[4], decimals);
        assert!(rows.iter().all(is_level), "{seed}: {rows:?} {decimals}");
        let of = (position, average, case.last);
        for (row, order) in rows.iter().zip(orders) {
            check_order(row, order, of);
        }
    }
}

/// Checks the `row` of an order with what is left of it, what filled, its price and whether it is a
/// stop, against the position, what that cost on average and the last price.
fn check_order(
    row: &[String],
    (left, filled, price, stops): (Exact, Exact, Exact, bool),
    (position, average, last): (Exact, Exact, Exact),
) {
    let sells = left.steps < 0;
    assert_eq!(row[1], if sells { "Sell" } else { "Buy" }, "{row:?}");
    assert_eq!(row[2], if stops { "Stop" } else { "Limit" }, "{row:?}");
    let whole = left.with((left.steps + filled.steps).abs());
    assert!(is_same(&row[3], whole), "size {row:?} {whole:?}");
    assert!(
        is_same(&row[4], filled.with(filled.steps.abs())),
        "filled {row:?}"
    );
    assert!(is_same(&row[5], price), "price {row:?}");
    let (at, last) = (price.value(), last.value());
    assert!(
        is_near(&row[6], (at - last) / last * 100.0),
        "from last {row:?}"
    );
    let size = left.value().abs();
    assert!(is_near(&row[7], at * size), "value {row:?}");
    // What it brings: the sale less its fee, less the buy with its own.
    let cost = average.value();
    let (sold, bought) = if sells { (at, cost) } else { (cost, at) };
    let gain = sold * size * (1.0 - FEE) - bought * size * (1.0 + FEE);
    if (position.steps < 0) == sells {
        assert_eq!(row[8], "", "it closes nothing: {row:?}");
    } else {
        assert!(is_near(&row[8], gain), "gain {row:?} {gain}");
    }
}

#[test]
fn the_historys_numbers_are_those_of_each_order() {
    for seed in 0..30 {
        let mut case = Case::new(seed);
        // More than the history keeps in some.
        let count = case.dice.one_of(&[3, 30, 700]);
        let mut rows = Vec::new();
        let mut expected = Vec::new();
        for id in 0..count {
            let asked = case.size.with(3 + case.dice.below(1_000_000));
            let asked = case.signed(asked);
            let part = asked.with(asked.steps / 3);
            let left = asked.with(asked.steps - part.steps);
            let price = case.some_price();
            let time = format!("8/{:02}:{:02}", id / 60, id % 60);
            let mut say = |filled: Exact, left: Exact, end: &str| {
                let [filled, left] = [filled, left].map(Exact::text);
                let price = price.text();
                rows.push(format!(
                    "{time} 8/00:00 {id} {filled} {left} {} {price} {price} - {end} -",
                    asked.text()
                ));
            };
            let none = asked.with(0);
            say(none, asked, "-");
            say(part, left, "-");
            let ends = case.dice.below(2) == 0;
            if ends {
                say(none, none, "cancelled");
            } else {
                say(left, none, "-");
            }
            expected.push((part, price, "Partly filled"));
            expected.push((left, price, if ends { "Cancelled" } else { "Filled" }));
        }
        case.account.fills = data(FILLS, &rows.iter().map(String::as_str).collect::<Vec<_>>());
        expected.reverse();
        expected.truncate(1_000);

        let rows = cells(Tab::History, &case.account);
        // The table is on show as far as the view is high.
        assert!(rows.len() >= expected.len().min(30), "{}", rows.len());
        for (row, (size, price, result)) in rows.iter().zip(expected) {
            assert_eq!(
                row[2],
                if size.steps < 0 { "Sell" } else { "Buy" },
                "{seed}"
            );
            assert!(
                is_same(&row[4], size.with(size.steps.abs())),
                "{seed}: {row:?} {size:?}"
            );
            assert!(is_same(&row[5], price), "{seed}: {row:?}");
            let value = size.value().abs() * price.value();
            assert!(is_near(&row[6], value), "{seed}: {row:?}");
            assert_eq!(row[7], result, "{seed}");
        }
    }
}
