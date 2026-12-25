//! Made-up accounts, written as rows of text.

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnValues, Context, Dataset, Input, Node, Precision, Rng,
    StrValues, Timestamp, Validity,
};
use achart_sdk::panel::AppData;

use achart_plugin_account_view::market::MARKET;

const MINUTE: i64 = 60_000_000_000;

/// The time `text` writes, a day of December 2025 with or without a time, as in `9/13:02`.
pub(crate) fn time(text: &str) -> Timestamp {
    let (day, clock) = text.split_once('/').unwrap_or((text, "00:00"));
    let (hour, minute) = clock.split_once(':').unwrap();
    let minutes = hour.parse::<i64>().unwrap() * 60 + minute.parse::<i64>().unwrap();
    let day = Timestamp::from_date(2025, 12, day.parse().unwrap()).unwrap();
    Timestamp(day.0 + minutes * MINUTE)
}

/// A dataset with the columns `names`, parted by spaces, and `rows` with a field for each. A `-` is a
/// field without a value, and a `_` in a text is a space.
pub(crate) fn data(names: &str, rows: &[&str]) -> Dataset {
    let fields: Vec<Vec<&str>> = rows
        .iter()
        .map(|row| row.split_whitespace().collect())
        .collect();
    let columns = names.split_whitespace().enumerate().map(|(index, name)| {
        let cells = fields.iter().map(|row| *row.get(index).unwrap());
        column(name, &cells.collect::<Vec<_>>())
    });
    Dataset::new(columns.collect(), Some("time")).unwrap()
}

fn column(name: &str, cells: &[&str]) -> Column {
    let has = |cell: &&str| *cell != "-";
    let given = cells.iter().copied();
    let values = match name {
        "time" | "order" | "of" | "until" => ColumnValues::Timestamp(
            given
                .map(|cell| time(if cell == "-" { "1" } else { cell }))
                .collect(),
        ),
        "id" | "exits" => {
            ColumnValues::I64(given.map(|cell| cell.parse().unwrap_or_default()).collect())
        }
        "strategy" | "closes" => ColumnValues::Bool(given.map(|cell| cell == "yes").collect()),
        "reason" | "message" => {
            let texts: Vec<String> = given.map(|cell| cell.replace('_', " ")).collect();
            ColumnValues::Str(StrValues::from_strs(texts.iter().map(String::as_str)).unwrap())
        }
        _ => {
            let number = |cell: &str| {
                if cell == "-" {
                    0.0
                } else {
                    cell.parse().unwrap()
                }
            };
            ColumnValues::F64(given.map(number).collect())
        }
    };
    let decimals = match name {
        // A source picks these for a legend, so they say nothing of the market's sizes.
        "close" | "volume" => Precision::Decimals(1),
        _ => Precision::Auto,
    };
    let validity = Validity::from_bools(cells.iter().map(has));
    Column::with_validity(name, values, validity).with_meta(ColumnMeta {
        precision: decimals,
        ..ColumnMeta::default()
    })
}

pub(crate) const STANDING: &str = "time position average free cash free_cash";
pub(crate) const ORDERS: &str = "time id remaining filled limit stop closes of";
pub(crate) const TERMS: &str = "time taker_fee size_step price_step";
pub(crate) const FILLS: &str =
    "time order id quantity remaining asked price limit stop reason message";

/// What a broker's outputs hold, in the order of the panel's inputs.
#[derive(Clone, Debug)]
pub(crate) struct Account {
    pub(crate) positions: Dataset,
    pub(crate) orders: Dataset,
    pub(crate) fills: Dataset,
    pub(crate) hand_fills: Dataset,
    pub(crate) terms: Dataset,
    pub(crate) bars: Dataset,
}

impl Account {
    /// One that never traded.
    pub(crate) fn empty() -> Self {
        Self {
            positions: data(STANDING, &["9/13:00 0 - 0 50000 50000"]),
            orders: data(ORDERS, &[]),
            fills: data(FILLS, &[]),
            hand_fills: data(FILLS, &[]),
            terms: data(TERMS, &["1 0.004 0.0001 0.1"]),
            bars: data(
                "time close volume",
                &["9/12:00 95000 1", "9/13:00 96631.9 2"],
            ),
        }
    }

    /// The design's paper account.
    pub(crate) fn paper() -> Self {
        Self {
            positions: data(STANDING, &["9/13:02 0.25 95060 0.1 36342.18 31540.21"]),
            orders: data(
                ORDERS,
                &[
                    "9/13:02 1 -0.15 0 - 94400 yes -",
                    "9/13:02 2 0.05 0 95800 - - -",
                ],
            ),
            hand_fills: data(
                FILLS,
                &[
                    "7/16:28 7/16:28 1 0 0 0.25 - - - no-cash -",
                    "8/09:15 8/09:15 1 -0.25 0 -0.25 94512.3 - - - -",
                    "8/20:40 8/20:40 1 0 0.25 0.25 - 93650 - - -",
                    "8/21:40 8/20:40 1 0 0 0.25 - 93650 - cancelled -",
                    "9/13:02 9/12:58 1 0.25 0 0.25 95060 95060 - - -",
                ],
            ),
            ..Self::empty()
        }
    }

    /// What a node gets of a broker that hasn't said anything yet.
    pub(crate) fn unsaid() -> Self {
        (0..6).fold(Self::empty(), |account, index| account.without(index))
    }

    /// The same, but for the output at `index`, which has nothing yet.
    pub(crate) fn without(&self, index: usize) -> Self {
        let mut account = self.clone();
        let sets = [
            &mut account.positions,
            &mut account.orders,
            &mut account.fills,
            &mut account.hand_fills,
            &mut account.terms,
            &mut account.bars,
        ];
        *sets.into_iter().nth(index).unwrap() = Dataset::new(Vec::new(), None).unwrap();
        account
    }

    /// Hands all of it to `node`, as after a start.
    pub(crate) fn give(&self, node: &mut dyn Node) {
        self.give_at(time("9/13:02"), node, true);
    }

    /// Hands all of it to `node` in the step at `now`.
    pub(crate) fn give_at(&self, now: Timestamp, node: &mut dyn Node, starting_over: bool) {
        self.step_with(node, (now, starting_over), &self.changes(|_| true));
    }

    /// Hands `node` only its bars, as after a trade.
    pub(crate) fn give_bars(&self, node: &mut dyn Node) {
        self.give_only(5, node);
    }

    /// Hands `node` only what goes to its input at `index`.
    pub(crate) fn give_only(&self, index: usize, node: &mut dyn Node) {
        self.step(node, |input| input == index);
    }

    /// Hands `node` the `rows` that joined its input at `index`, of which this has all.
    pub(crate) fn join(&self, index: usize, rows: Dataset, node: &mut dyn Node) {
        let mut changes = [const { Vec::new() }; 6];
        changes[index] = vec![Change::Append(rows)];
        self.step_with(node, (time("9/13:02"), false), &changes);
    }

    /// A step in which nothing changed.
    pub(crate) fn give_nothing(&self, node: &mut dyn Node) {
        self.step(node, |_| false);
    }

    fn step(&self, node: &mut dyn Node, is_new: impl Fn(usize) -> bool) {
        self.step_with(node, (time("9/13:02"), false), &self.changes(is_new));
    }

    /// The inputs that are new as a whole.
    fn changes(&self, is_new: impl Fn(usize) -> bool) -> [Vec<Change>; 6] {
        let mut index = 0..;
        self.sets().map(|dataset| {
            let is_new = index.next().is_some_and(&is_new);
            let reset = is_new.then(|| Change::Reset(dataset.clone()));
            reset.into_iter().collect()
        })
    }

    fn sets(&self) -> [&Dataset; 6] {
        [
            &self.positions,
            &self.orders,
            &self.fills,
            &self.hand_fills,
            &self.terms,
            &self.bars,
        ]
    }

    /// The step at this time with these `changes` of the inputs, in which `node` may start over.
    fn step_with(
        &self,
        node: &mut dyn Node,
        (now, starting_over): (Timestamp, bool),
        changes: &[Vec<Change>; 6],
    ) {
        let sets = self.sets();
        let inputs = sets.into_iter().zip(changes);
        let inputs: Vec<Input<'_>> = inputs
            .map(|(dataset, changes)| Input { dataset, changes })
            .collect();
        let mut rng = Rng::new(1);
        let mut context = Context::new(now, &mut rng, starting_over);
        assert_eq!(node.update(&mut context, &inputs), Ok(Vec::new()));
    }
}

/// The app's data with `lines`, each of whose fields are parted by `|`. All rows are of this market
/// unless a line says since when.
pub(crate) fn market(lines: &[&str]) -> AppData {
    let lines = [&["since|0"], lines].concat();
    AppData {
        name: MARKET.into(),
        data: lines.join("\n").replace('|', "\t").into_bytes(),
    }
}

/// The lines of a broker whose price is live.
pub(crate) const LIVE: [&str; 2] = ["symbol|BTC/USD|BTC|USD", "connected"];
