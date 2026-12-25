//! Broken rows and names in a random order, for the tests of the panels that show an account, and what is
//! good among them.

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnValues, Context, Dataset, Input, Node, NodeError, Precision,
    Rng, StrValues, Timestamp, Validity,
};

/// The cash of each account, so that a number says whose it is.
const CASH: [f64; 2] = [11_111.25, 22_222.5];
/// How a panel writes that.
pub(crate) const MARKS: [&str; 2] = ["11,111.25", "22,222.50"];
/// A time in 2025, in nanoseconds.
const TIME: i64 = 1_765_285_320_000_000_000;
const MINUTE: i64 = 60_000_000_000;
/// More rows than the history keeps, and than it reads before it forgets some.
const MANY: usize = 2_100;

/// The columns of each output, by the first letter of their types.
const COLUMNS: [&str; 6] = [
    "time:t position:f average:f free:f cash:f free_cash:f",
    "time:t id:i remaining:f filled:f limit:f stop:f closes:b of:t strategy:b",
    "time:t order:t id:i quantity:f remaining:f asked:f price:f limit:f stop:f of:t reason:s \
     message:s",
    "time:t order:t id:i quantity:f remaining:f asked:f price:f limit:f stop:f of:t reason:s \
     message:s",
    "time:t taker_fee:f maker_fee:f slippage:f min_size:f min_value:f size_step:f price_step:f \
     exits:i",
    "time:t close:f volume:f high:f low:f",
];
const NUMBERS: [f64; 20] = [
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::MAX,
    f64::MIN,
    f64::MIN_POSITIVE,
    5e-324,
    -0.0,
    0.0,
    1.0,
    -1.0,
    0.1,
    0.25,
    -0.05,
    1e-9,
    1e17,
    1.1e37,
    -1.1e37,
    1e300,
    95_000.0,
];
const WHOLE: [i64; 8] = [i64::MIN, -1, 0, 1, 2, 2, 1 << 32, i64::MAX];
const TIMES: [i64; 7] = [i64::MIN, -1, 0, TIME, TIME, TIME + MINUTE, i64::MAX];
const TEXTS: [&str; 9] = [
    "",
    "no-cash",
    "cancelled",
    "expired",
    "exchange",
    "cut",
    "a\tb\nc\0d",
    "\u{202e}\u{1f980}\u{301}",
    "EOrder:Insufficient_funds",
];
/// Names that say too little to go by, or that can't be read.
const BAD_NAMES: [&[u8]; 12] = [
    b"",
    &[0xff, 0xfe],
    b"\t\t\t\n\n\t",
    b"account\tone\npaper\nsymbol\tONE/USD\tONE\tUSD\nconnected",
    b"account\tone\npaper\nsymbol\tONE/USD\tONE\tUSD\nsince\tsoon",
    b"account\tone\npaper\nsymbol\tONE/USD\tONE\tUSD\nsince\t99999999999999999999",
    b"account\tone\npaper\nsince\t0\nconnected",
    b"account\tone\npaper\nsince\t0\nsymbol\tONE/USD\tONE\tUSD\nloading",
    b"account\tone\npaper\nsince\t0\nsymbol\tONE/USD\tONE\tUSD\nloading\tlong",
    b"account\tone\npaper\nsince\t0\nsymbol\tONE/USD\tONE\tUSD\nunreadable",
    b"account\tone\npaper\nsince\t0\nsymbol\tONE/USD\tONE\tUSD\nin-use",
    b"account\tone\npaper\nsince\t0\nsymbol\tONE/USD\tONE\tUSD\nkey-needed",
];
/// Lines that say more than a panel can use, beside names that are good.
const ODD_LINES: [&str; 12] = [
    "",
    "offset\t0\t99999999",
    "offset\t0\t0\noffset\t9\t0\noffset\t1\t0",
    "offset\t0\t3600",
    "offset\t-9223372036854775808\t0\noffset\t9223372036854775807\t-86399",
    "offset\tx\ty",
    "unknown\t0\t1\tNaN\t1\t1",
    "unknown\t-9223372036854775808\t-9223372036854775808\t1e308\t1e308\t-1e308",
    "unknown\t9223372036854775807\t9223372036854775807\t-5e-324\t\t0",
    "unknown\t1765285320000000000\t1\t0.05\t95000\t\tstrategy",
    "unknown",
    "what\tis\tthis",
];

/// Something that a panel is given.
#[derive(Clone, Debug)]
pub(crate) enum Given {
    /// A step at this time, in which it may start over.
    Rows {
        now: Timestamp,
        starting_over: bool,
        changes: [Vec<Change>; 6],
    },
    /// What the app says of the account and the market.
    Names(Vec<u8>),
}

/// The names of an account that the app says it is connected to, and since when.
#[derive(Clone, Copy, Debug)]
struct Named {
    account: usize,
    since: i64,
}

/// Two accounts, one of which a panel is connected to.
#[derive(Debug)]
pub(crate) struct Broken {
    rng: Rng,
    now: i64,
    connected: Named,
    /// Whose rows the panel has, and since when.
    rows: Named,
    sets: [Dataset; 6],
    /// What the app said last, if a panel can go by it.
    named: Option<Named>,
}

impl Broken {
    /// What it gives first has to be [`first`](Self::first).
    pub(crate) fn new(seed: u64) -> Self {
        let first = Named {
            account: 0,
            since: 0,
        };
        Self {
            rng: Rng::new(seed),
            now: TIME,
            connected: first,
            rows: first,
            sets: [(); 6].map(|()| nothing()),
            named: None,
        }
    }

    pub(crate) fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.rng.next_u64() >> 33).unwrap() % end
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    /// The rows that the panel has.
    pub(crate) fn sets(&self) -> &[Dataset; 6] {
        &self.sets
    }

    /// Whose rows the panel has.
    pub(crate) fn account(&self) -> usize {
        self.rows.account
    }

    /// Whether the rows and the names are those of one account, with what it holds, what rests and the
    /// terms. It reads the rows for itself.
    pub(crate) fn is_good(&self) -> bool {
        let [positions, orders, _, _, terms, _] = &self.sets;
        // No market has as much as 2^53 of a coin.
        let holds = positions.column("position").is_some_and(|column| {
            let ColumnValues::F64(values) = &column.values else {
                return false;
            };
            let last = values.len().checked_sub(1);
            last.is_some_and(|last| {
                column.is_valid(last) && values[last].abs() < 9_007_199_254_740_992.0
            })
        });
        let rests = orders.column("remaining").is_some();
        let is_own = self.named.is_some_and(|named| {
            named.account == self.rows.account && self.rows.since >= named.since
        });
        is_own && holds && rests && terms.row_count() > 0
    }

    /// Whether the panel could read the last names.
    pub(crate) fn heard(&mut self, was_read: bool) {
        self.named = self.named.filter(|_| was_read);
    }

    /// The first account.
    pub(crate) fn first(&mut self) -> Vec<Given> {
        vec![self.start(), self.names()]
    }

    /// The panel starts over on the account it is connected to.
    fn start(&mut self) -> Given {
        self.now += 1 + i64::try_from(self.below(1_000)).unwrap();
        self.rows = Named {
            since: self.now,
            ..self.connected
        };
        // As while the broker has said nothing yet, or once it said all.
        let has_all = self.below(3) > 0;
        let changes = std::array::from_fn(|index| {
            self.sets[index] = if has_all {
                self.rows_of(index)
            } else {
                nothing()
            };
            vec![Change::Reset(self.sets[index].clone())]
        });
        Given::Rows {
            now: Timestamp(self.now),
            starting_over: true,
            changes,
        }
    }

    /// The good names of the account that the panel is connected to.
    fn names(&mut self) -> Given {
        self.named = Some(self.connected);
        let Named { account, since } = self.connected;
        let name = ["ONE", "TWO"][account];
        let odd = self.one_of(&ODD_LINES);
        let odd = if self.below(3) > 0 { "" } else { odd };
        let text = format!(
            "account\t{name}\npaper\nsymbol\t{name}/USD\t{name}\tUSD\nsince\t{since}\nconnected\n{odd}"
        );
        Given::Names(text.into_bytes())
    }

    /// What the panel gets next. The app says the names before it draws a panel whose account changed.
    pub(crate) fn next(&mut self) -> Vec<Given> {
        match self.below(20) {
            0..=2 => {
                self.connected = Named {
                    account: 1 - self.connected.account,
                    since: self.now + 1,
                };
                if self.below(2) == 0 {
                    vec![self.names()]
                } else {
                    vec![self.start(), self.names()]
                }
            }
            3..=5 => self.first(),
            6 => {
                self.named = None;
                let names = self.one_of(&BAD_NAMES);
                vec![Given::Names(names.to_vec())]
            }
            7..=9 => vec![self.names()],
            _ => vec![self.change()],
        }
    }

    /// Some rows change, of the account whose rows the panel has.
    fn change(&mut self) -> Given {
        self.now += i64::try_from(self.below(3)).unwrap();
        let changes = std::array::from_fn(|index| {
            let count = [0, 0, 1, 1, 2][self.below(5)];
            let changes = (0..count).map(|_| self.change_of(index));
            changes.collect()
        });
        Given::Rows {
            now: Timestamp(self.now),
            starting_over: false,
            changes,
        }
    }

    fn change_of(&mut self, index: usize) -> Change {
        let rows = self.sets[index].row_count();
        let change = match self.below(5) {
            0 | 1 => None,
            2 => {
                let count = self.below(3);
                Some(Change::Append(self.more(index, count)))
            }
            3 => Some(Change::UpdateLast(self.more(index, 1))),
            _ => {
                let first = self.below(rows + 1);
                let count = self.below(3);
                Some(Change::Revise {
                    rows: first..rows,
                    with: self.more(index, count),
                })
            }
        };
        // The engine refuses a change that doesn't fit before it reaches a panel.
        let fits = change.filter(|change| change.apply(&mut self.sets[index]).is_ok());
        fits.unwrap_or_else(|| {
            self.sets[index] = self.rows_of(index);
            Change::Reset(self.sets[index].clone())
        })
    }

    /// `count` more rows with the columns that the output at `index` has.
    fn more(&mut self, index: usize, count: usize) -> Dataset {
        let last = self.sets[index].key().and_then(|key| {
            let ColumnValues::Timestamp(times) = &key.values else {
                return None;
            };
            times.last().copied()
        });
        let key = self.sets[index].key().map(|key| key.name.clone());
        let columns = self.sets[index].columns().to_vec();
        let columns = columns.into_iter().map(|column| {
            let kind = kind_of(&column.values);
            let is_key = Some(&column.name) == key.as_ref();
            let values = if is_key {
                let last = last.map_or(TIME, |last| last.0);
                let later = |row: usize| last.saturating_add(i64::try_from(row).unwrap());
                ColumnValues::Timestamp((0..count).map(|row| Timestamp(later(row))).collect())
            } else {
                self.values(kind, &column.name, count, true)
            };
            let validity = self.validity(count, !is_key);
            Column::with_validity(column.name, values, validity).with_meta(column.meta)
        });
        Dataset::new(columns.collect(), key.as_deref()).unwrap()
    }

    /// New rows for the output at `index`: whole ones, broken ones, or nothing at all.
    fn rows_of(&mut self, index: usize) -> Dataset {
        let is_broken = match self.below(12) {
            0..=7 => false,
            8..=10 => true,
            _ => return nothing(),
        };
        let count = match (index, self.below(200)) {
            (0 | 4, _) if !is_broken => 1,
            (2 | 3, 0) => MANY,
            (_, 1..20) => 0,
            (5, _) => 15,
            (_, more) => 1 + more % 4,
        };
        let mut times = Vec::new();
        for row in 0..count {
            let time = TIME + i64::try_from(row / 2).unwrap() * MINUTE;
            let odd = self.one_of(&TIMES);
            let is_odd = is_broken && self.below(3) == 0;
            times.push(Timestamp(if is_odd { odd } else { time }));
        }
        times.sort();
        let mut columns = Vec::new();
        for column in COLUMNS[index].split_whitespace() {
            let (name, kind) = column.split_once(':').unwrap();
            let odd_kind = self.one_of(&["t", "f", "i", "b", "s"]);
            if is_broken && self.below(10) == 0 {
                continue;
            }
            let is_time = name == "time";
            let kind = if is_broken && self.below(10) == 0 {
                odd_kind
            } else {
                kind
            };
            let values = if is_time {
                ColumnValues::Timestamp(times.clone())
            } else {
                self.values(kind, name, count, is_broken)
            };
            let validity = self.validity(count, is_broken && !is_time);
            let mut column = Column::with_validity(name, values, validity);
            if is_broken && kind == "f" && !is_time {
                let odd = [
                    Precision::Decimals(255),
                    Precision::Step(5e-324),
                    Precision::Step(1e300),
                    Precision::Auto,
                ];
                let precision = self.one_of(&odd);
                column = column.with_meta(ColumnMeta {
                    precision,
                    ..ColumnMeta::default()
                });
            }
            columns.push(column);
        }
        if is_broken && self.below(4) == 0 {
            columns.push(Column::new("more", self.values("f", "more", count, true)));
        }
        let has_time = columns.iter().any(|column| column.name == "time");
        Dataset::new(columns, has_time.then_some("time")).unwrap()
    }

    /// Which of `count` values there are.
    fn validity(&mut self, count: usize, may_lack: bool) -> Validity {
        let lacks = may_lack && self.below(3) == 0;
        let has = (0..count).map(|_| !lacks || self.below(3) > 0);
        Validity::from_bools(has.collect::<Vec<_>>())
    }

    fn values(&mut self, kind: &str, name: &str, count: usize, is_broken: bool) -> ColumnValues {
        let is_odd = is_broken && self.below(3) == 0;
        match kind {
            "f" => {
                let values = (0..count).map(|_| {
                    let odd = self.one_of(&NUMBERS);
                    if is_odd { odd } else { self.number(name) }
                });
                ColumnValues::F64(values.collect())
            }
            "i" => {
                let ids = (0..count).map(|row| {
                    let odd = self.one_of(&WHOLE);
                    let id = i64::try_from(row % 5).unwrap();
                    if is_odd { odd } else { id + 1 }
                });
                ColumnValues::I64(ids.collect())
            }
            "t" => {
                let times = (0..count).map(|_| {
                    let odd = self.one_of(&TIMES);
                    Timestamp(if is_odd { odd } else { TIME })
                });
                ColumnValues::Timestamp(times.collect())
            }
            "b" => ColumnValues::Bool((0..count).map(|_| self.below(2) == 0).collect()),
            _ => {
                let texts: Vec<&str> = (0..count).map(|_| self.one_of(&TEXTS)).collect();
                ColumnValues::Str(StrValues::from_strs(texts).unwrap())
            }
        }
    }

    /// A number that the column `name` can have.
    fn number(&mut self, name: &str) -> f64 {
        match name {
            "position" => 0.25,
            "free" | "asked" | "price_step" => 0.1,
            "cash" | "free_cash" => CASH[self.rows.account],
            "remaining" => self.one_of(&[-0.05, -0.1, 0.05, 0.0]),
            "quantity" => self.one_of(&[0.05, -0.05, 0.0]),
            "filled" | "slippage" | "volume" => 0.0,
            "taker_fee" | "maker_fee" => 0.004,
            "min_size" | "size_step" => 0.0001,
            "min_value" => 1.0,
            "high" => 96_000.0,
            "low" => 94_000.0,
            _ => 95_000.0,
        }
    }
}

/// What an input reads before the broker has said anything.
fn nothing() -> Dataset {
    Dataset::new(Vec::new(), None).unwrap()
}

fn kind_of(values: &ColumnValues) -> &'static str {
    match values {
        ColumnValues::F64(_) => "f",
        ColumnValues::I64(_) => "i",
        ColumnValues::Timestamp(_) => "t",
        ColumnValues::Bool(_) => "b",
        ColumnValues::Str(_) => "s",
    }
}

/// Hands `node` a step at `now` with these `changes`, after which its inputs are `sets`.
pub(crate) fn hand(
    node: &mut dyn Node,
    sets: &[Dataset; 6],
    (now, starting_over): (Timestamp, bool),
    changes: &[Vec<Change>; 6],
) -> Result<(), NodeError> {
    let inputs = sets.iter().zip(changes);
    let inputs = inputs.map(|(dataset, changes)| Input { dataset, changes });
    let inputs: Vec<Input<'_>> = inputs.collect();
    let mut rng = Rng::new(1);
    let mut context = Context::new(now, &mut rng, starting_over);
    let outputs = node.update(&mut context, &inputs)?;
    assert_eq!(outputs, Vec::<Vec<Change>>::new());
    Ok(())
}
