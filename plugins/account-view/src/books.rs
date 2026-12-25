//! What a panel knows of an account: the rows of a broker's outputs, read by name.
//!
//! The columns are engine ADR 0105's. The engine gives them as whole schemas and not one name at a time,
//! so the names are here again, and a test reads a row that has every column of those schemas. A broker
//! that doesn't know a value leaves its column out or its row empty, and the panel shows a dash there. So only the
//! columns an output is nothing without are asked for in [`inputs`].

use std::collections::BTreeMap;

use achart_sdk::core::{
    Change, Column, ColumnSpec, ColumnType, ColumnValues, Dataset, Input, Precision, Schema,
    Timestamp,
};

use crate::numbers::{self, needed_decimals};
use crate::reason;

/// The ids that the broker gives the stops and the targets it makes start here (engine ADR 0105).
const BROKERS_IDS: i64 = 1 << 32;
/// How much news the history keeps, the newest.
const HISTORY: usize = 500;
/// How much is kept of the exchange's own words, more than a panel has room for.
const LETTERS: usize = 200;

/// The names of the columns, in one place.
mod name {
    pub(super) const TIME: &str = "time";
    pub(super) const ID: &str = "id";
    /// The time of the order that news is about, which with its id names it.
    pub(super) const ORDER: &str = "order";
    /// Whether the order came from a strategy.
    pub(super) const STRATEGY: &str = "strategy";
    pub(super) const POSITION: &str = "position";
    pub(super) const AVERAGE: &str = "average";
    pub(super) const FREE: &str = "free";
    pub(super) const CASH: &str = "cash";
    pub(super) const FREE_CASH: &str = "free_cash";
    pub(super) const REMAINING: &str = "remaining";
    pub(super) const FILLED: &str = "filled";
    pub(super) const LIMIT: &str = "limit";
    pub(super) const STOP: &str = "stop";
    pub(super) const CLOSES: &str = "closes";
    /// The time of the order a stop or a target came with.
    pub(super) const OF: &str = "of";
    pub(super) const QUANTITY: &str = "quantity";
    /// The size the order was placed with, below 0 for a sale.
    pub(super) const ASKED: &str = "asked";
    pub(super) const PRICE: &str = "price";
    pub(super) const REASON: &str = "reason";
    pub(super) const MESSAGE: &str = "message";
    pub(super) const TAKER_FEE: &str = "taker_fee";
    pub(super) const MAKER_FEE: &str = "maker_fee";
    pub(super) const SLIPPAGE: &str = "slippage";
    pub(super) const MIN_SIZE: &str = "min_size";
    pub(super) const MIN_VALUE: &str = "min_value";
    pub(super) const EXITS: &str = "exits";
    pub(super) const SIZE_STEP: &str = "size_step";
    pub(super) const PRICE_STEP: &str = "price_step";
    pub(super) const CLOSE: &str = "close";
}

/// What the account holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Standing {
    /// The coins held, below 0 if the account owes them.
    pub position: f64,
    /// What each unit held cost on average, before fees.
    pub average: Option<f64>,
    /// The part of the position no resting order claims.
    pub free: Option<f64>,
    /// The money in the market's quote currency.
    pub cash: Option<f64>,
    /// The part of the cash no resting order claims.
    pub free_cash: Option<f64>,
}

/// An order's name: which input it came from, its time and its id.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Name {
    /// `None` if the broker doesn't say.
    pub by_strategy: Option<bool>,
    /// In nanoseconds since 1970.
    pub time: i64,
    /// `None` if the row lacks it, which then is no known order.
    pub id: Option<i64>,
}

impl Name {
    /// That of an order by hand.
    #[must_use]
    pub fn by_hand((time, id): (i64, i64)) -> Self {
        Self {
            by_strategy: Some(false),
            time,
            id: Some(id),
        }
    }

    /// Whether both name one order, as far as they say.
    #[must_use]
    pub fn is(self, other: Self) -> bool {
        let inputs = self.by_strategy.zip(other.by_strategy);
        self.time == other.time
            && self.id.is_some_and(|id| other.id == Some(id))
            && inputs.is_none_or(|(one, two)| one == two)
    }
}

/// The prices an order waits for, or none for a market order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prices {
    /// The worst price it takes.
    pub limit: Option<f64>,
    /// The price it starts at.
    pub stop: Option<f64>,
}

impl Prices {
    /// The price that comes first: a stop limit order waits for its stop.
    #[must_use]
    pub fn first(self) -> Option<f64> {
        self.stop.or(self.limit)
    }
}

/// An order that rests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Order {
    /// What tells it from any other.
    pub name: Name,
    /// The size that still rests, below 0 for a sale.
    pub remaining: Option<f64>,
    /// What has filled so far, with the order's sign.
    pub filled: Option<f64>,
    /// `None` if the broker doesn't say what its orders wait for.
    pub prices: Option<Prices>,
    /// Whether it can only make the position smaller.
    pub closes: bool,
    /// The time of the order it came with, as its stop or its target, which it shares with its partner.
    pub of: Option<i64>,
    /// Whether nobody knows what became of it, so that it can't be moved or cancelled.
    pub is_unknown: bool,
}

/// What became of an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It filled, and nothing of it rests.
    Filled,
    /// A part of it filled, and the rest rests.
    PartlyFilled,
    /// It ended without a fill after it had rested.
    Ended,
    /// It ended without a fill, and no row says that it rested before.
    EndedAtOnce,
    /// The row lacks what would say so.
    Untold,
}

/// News about one order: a fill, or its end.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    /// Which one it is of those that say the same, counted from the oldest that is kept.
    pub copy: u64,
    /// The time and the id of the order it is about, if the row has both.
    pub order: Option<(i64, i64)>,
    /// Whether the user placed the order, and not a strategy.
    pub by_hand: bool,
    /// Whether the broker made the order itself, as the stop or the target of another. It never
    /// refuses one of those.
    pub by_broker: bool,
    /// When it happened.
    pub time: Timestamp,
    /// What happened.
    pub outcome: Outcome,
    /// What filled, or what still rested of an order when it ended, below 0 for a sale.
    pub size: Option<f64>,
    /// The size the order was placed with, below 0 for a sale.
    pub asked: Option<f64>,
    /// What it filled at.
    pub price: Option<f64>,
    /// What rests after it.
    pub remaining: Option<f64>,
    /// `None` if the broker doesn't say what its orders wait for.
    pub prices: Option<Prices>,
    /// Why the order was refused or ended, as a word of the engine's.
    pub reason: Option<String>,
    /// Why the order was made smaller than what was asked for, now or while it rested.
    pub cut: Option<String>,
    /// The exchange's own words.
    pub message: Option<String>,
}

impl News {
    /// What tells it from other news, but for a copy: its input, its order, its time and what it says
    /// of it.
    #[must_use]
    pub fn identity(&self) -> u64 {
        let (time, id) = self.order.unwrap_or_default();
        let has = |value: Option<f64>| u64::from(value.is_some());
        let bits = |value: Option<f64>| value.unwrap_or_default().to_bits();
        mixed([
            u64::from(self.by_hand),
            u64::from(self.order.is_some()),
            time.cast_unsigned(),
            id.cast_unsigned(),
            self.time.0.cast_unsigned(),
            has(self.size),
            bits(self.size),
            has(self.remaining),
            bits(self.remaining),
            has(self.price),
            bits(self.price),
        ])
    }
}

/// A number that hardly ever comes from other `words`.
#[must_use]
pub fn mixed(words: impl IntoIterator<Item = u64>) -> u64 {
    // The multiplier of the 64-bit FNV hash. It carries only upwards, so each turn moves the top down.
    let mix = |all: u64, word: u64| (all ^ word).wrapping_mul(0x100_0000_01b3).rotate_left(29);
    words.into_iter().fold(0xcbf2_9ce4_8422_2325, mix)
}

/// What a broker's outputs say of its account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Books {
    /// `None` until a row says what the account holds.
    pub standing: Option<Standing>,
    /// Those that rest, in the broker's order.
    pub orders: Vec<Order>,
    /// Whether the broker says which orders rest, so that none is none.
    pub knows_orders: bool,
    /// The newest first.
    pub news: Vec<News>,
    /// Whether the broker says what became of the orders.
    pub knows_news: bool,
    /// The price of the last trade.
    pub last: Option<f64>,
    /// How the market writes its numbers.
    pub decimals: Decimals,
    /// What an order costs and may be.
    pub terms: Terms,
    /// Whether the broker says that.
    pub knows_terms: bool,
    /// The news of the strategy's orders and of those by hand.
    ledgers: [Ledger; 2],
    /// The time of the step in which the panel last started over, and so got all of this anew.
    started: Option<Timestamp>,
}

/// What an order costs and may be, as far as the broker says. Fees and slippage are shares, so 0.0026
/// is 0.26 %.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Terms {
    /// The fee of an order that takes a price it finds.
    pub taker_fee: Option<f64>,
    /// The fee of one that rests first.
    pub maker_fee: Option<f64>,
    /// How much worse than the price the broker counts a buy without a limit.
    pub slippage: Option<f64>,
    /// The smallest order, in units.
    pub min_size: Option<f64>,
    /// The smallest order, in the quote currency.
    pub min_value: Option<f64>,
    /// What sizes are multiples of.
    pub size_step: Option<f64>,
    /// What prices are multiples of.
    pub price_step: Option<f64>,
    /// How many of a stop and a target an order may carry.
    pub exits: Option<i64>,
}

/// How many decimals the market's steps have, where the broker says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Decimals {
    /// Those of the price step.
    pub price: Option<u8>,
    /// Those of the size step.
    pub size: Option<u8>,
    /// Those of the bars' prices, which a source may pick for a legend. So they never round a price.
    pub bars: Option<u8>,
}

/// What changed since the last step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// Nothing that shows.
    Nothing,
    /// The price or what the account holds, as with every trade.
    Standing,
    /// The history too.
    History,
}

/// The inputs, in the order of [`Books::read`].
#[must_use]
pub fn inputs() -> Vec<Schema> {
    use name::{CLOSE, ID, ORDER, POSITION, QUANTITY, REMAINING, TAKER_FEE, TIME};
    let schema = |columns: &[(&str, ColumnType)]| Schema {
        columns: columns
            .iter()
            .map(|&(name, column_type)| ColumnSpec::new(name, column_type))
            .collect(),
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    };
    let time = (TIME, ColumnType::Timestamp);
    let id = (ID, ColumnType::I64);
    let remaining = (REMAINING, ColumnType::F64);
    let fills = schema(&[
        time,
        (ORDER, ColumnType::Timestamp),
        id,
        (QUANTITY, ColumnType::F64),
        remaining,
    ]);
    vec![
        schema(&[time, (POSITION, ColumnType::F64)]),
        schema(&[time, id, remaining]),
        fills.clone(),
        fills,
        schema(&[time, (TAKER_FEE, ColumnType::F64)]),
        schema(&[time, (CLOSE, ColumnType::F64)]),
    ]
}

impl Books {
    /// The orders that rest, those of `unknown` first, whose outcome nobody knows. One of those that
    /// the broker still lists is one order, with the broker's numbers.
    #[must_use]
    pub fn orders_with(&self, unknown: &[Order]) -> Vec<Order> {
        let mut listed: Vec<Option<Order>> = self.orders.iter().copied().map(Some).collect();
        let mut orders = Vec::new();
        for one in unknown {
            let mut places = listed.iter_mut();
            let same = places.find(|place| place.is_some_and(|order| order.name.is(one.name)));
            let order = same.and_then(Option::take).unwrap_or(*one);
            orders.push(Order {
                is_unknown: true,
                ..order
            });
        }
        orders.extend(listed.into_iter().flatten());
        orders
    }

    /// Whether a row of the broker's is about the order `name`: one of those that rest, or one that says
    /// what became of it.
    #[must_use]
    pub fn mentions(&self, name: Name) -> bool {
        let rests = self.orders.iter().any(|order| order.name.is(name));
        rests
            || self.news.iter().any(|news| {
                news.order.is_some_and(|order| {
                    let of_news = Name {
                        by_strategy: Some(!news.by_hand),
                        ..Name::by_hand(order)
                    };
                    of_news.is(name)
                })
            })
    }

    /// Whether all of this came in the step at `since` or later. Without a time nobody knows.
    #[must_use]
    pub fn is_since(&self, since: Option<Timestamp>) -> bool {
        let started = self.started.zip(since);
        started.is_some_and(|(started, since)| started >= since)
    }

    /// Whether the broker has said what the account holds, which orders rest and what an order costs and
    /// may be. Without one of these a panel would show an account that isn't so, or send an order that
    /// it can't check. The history and the price may be missing.
    #[must_use]
    pub fn are_told(&self) -> bool {
        self.standing.is_some() && self.knows_orders && self.knows_terms
    }

    /// Takes in what changed in the `inputs`, or all of them when the panel starts over, which `start`
    /// has the time of the step for.
    pub fn read(&mut self, inputs: &[Input<'_>], start: Option<Timestamp>) -> Changed {
        let starting_over = start.is_some();
        self.started = start.or(self.started);
        let [positions, orders, fills, hand_fills, terms, bars] = inputs else {
            return Changed::Nothing;
        };
        let is_new = |input: &Input<'_>| starting_over || !input.changes.is_empty();
        if is_new(positions) {
            self.standing = read_standing(positions.dataset);
        }
        if is_new(orders) {
            self.knows_orders = orders.dataset.column(name::REMAINING).is_some();
            let rows = 0..orders.dataset.row_count();
            let rows = rows.filter_map(|row| read_order(Row(orders.dataset, row)));
            self.orders = rows.collect();
        }
        let has_news = is_new(fills) || is_new(hand_fills);
        if has_news {
            let told = [fills, hand_fills].map(|input| input.dataset.column(name::QUANTITY));
            self.knows_news = told.iter().any(Option::is_some);
            let [strategy, hand] = &mut self.ledgers;
            strategy.read(fills, starting_over, false);
            hand.read(hand_fills, starting_over, true);
            self.news = newest(&strategy.news, &hand.news);
        }
        if is_new(bars) {
            self.last = last_row(bars.dataset).and_then(|row| row.f64(name::CLOSE));
        }
        let before = self.decimals;
        if inputs.iter().any(is_new) {
            let terms = last_row(terms.dataset).map(read_terms);
            self.knows_terms = terms.is_some();
            self.terms = terms.unwrap_or_default();
            self.decimals = read_decimals(inputs, &self.terms);
        }
        if has_news || self.decimals != before {
            Changed::History
        } else if inputs.iter().any(is_new) {
            Changed::Standing
        } else {
            Changed::Nothing
        }
    }
}

/// The market's decimals: those of the steps the broker gives, or else of its own columns.
fn read_decimals(inputs: &[Input<'_>], terms: &Terms) -> Decimals {
    use name::{AVERAGE, CLOSE, LIMIT, POSITION, PRICE, QUANTITY, REMAINING, STOP};
    let [positions, orders, fills, hand_fills, _, bars] = inputs else {
        return Decimals::default();
    };
    let of = |input: &Input<'_>, name: &str| {
        let precision = input.dataset.column(name)?.meta.precision;
        // The engine counts the decimals of a step only up to the ninth.
        if let Precision::Step(step) = precision {
            Some(needed_decimals(step))
        } else {
            precision.fixed_decimals()
        }
    };
    let prices = [
        (positions, AVERAGE),
        (orders, LIMIT),
        (orders, STOP),
        (fills, PRICE),
        (hand_fills, PRICE),
    ];
    let sizes = [
        (positions, POSITION),
        (orders, REMAINING),
        (fills, QUANTITY),
        (hand_fills, QUANTITY),
    ];
    let columns = |columns: &[(&Input<'_>, &str)]| {
        let mut columns = columns.iter();
        columns.find_map(|(input, name)| of(input, name))
    };
    Decimals {
        price: terms
            .price_step
            .map(needed_decimals)
            .or_else(|| columns(&prices)),
        size: terms
            .size_step
            .map(needed_decimals)
            .or_else(|| columns(&sizes)),
        bars: of(bars, CLOSE),
    }
}

fn read_terms(row: Row<'_>) -> Terms {
    let least = |name: &str| row.f64(name).filter(|&value| value >= 0.0);
    let step = |name: &str| row.f64(name).filter(|&value| value > 0.0);
    Terms {
        taker_fee: row.f64(name::TAKER_FEE),
        maker_fee: row.f64(name::MAKER_FEE),
        slippage: least(name::SLIPPAGE),
        min_size: least(name::MIN_SIZE),
        min_value: least(name::MIN_VALUE),
        size_step: step(name::SIZE_STEP),
        price_step: step(name::PRICE_STEP),
        exits: row.i64(name::EXITS),
    }
}

fn read_standing(dataset: &Dataset) -> Option<Standing> {
    let row = last_row(dataset)?;
    Some(Standing {
        position: row.f64(name::POSITION)?,
        average: row.f64(name::AVERAGE),
        free: row.f64(name::FREE),
        cash: row.f64(name::CASH),
        free_cash: row.f64(name::FREE_CASH),
    })
}

/// The order that `row` is about, unless it has none left. One whose row lacks
/// something is there all the same.
fn read_order(row: Row<'_>) -> Option<Order> {
    let remaining = row.f64(name::REMAINING);
    if remaining == Some(0.0) {
        return None;
    }
    Some(Order {
        name: Name {
            by_strategy: row.bool(name::STRATEGY),
            time: row.time(name::TIME)?.0,
            id: row.i64(name::ID),
        },
        remaining,
        filled: row.f64(name::FILLED),
        prices: row.prices(),
        closes: row.bool(name::CLOSES) == Some(true),
        of: row.time(name::OF).map(|time| time.0),
        is_unknown: false,
    })
}

/// The newest of the news of two ledgers, the newest first and of those at one time the later row.
fn newest(one: &[News], other: &[News]) -> Vec<News> {
    let mut news: Vec<&News> = one.iter().chain(other).collect();
    news.reverse();
    news.sort_by_key(|one| std::cmp::Reverse(one.time));
    news.truncate(HISTORY);
    let mut news: Vec<News> = news.into_iter().cloned().collect();
    // A broker that lacks a column may give two rows that look the same, and are two.
    let mut same = BTreeMap::new();
    for one in news.iter_mut().rev() {
        let copies = same.entry(one.identity()).or_default();
        one.copy = *copies;
        *copies += 1;
    }
    news
}

/// What one input of fills has said so far. It reads each row once, since an order's end only makes
/// sense with what rested before, however long ago.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ledger {
    /// The orders that rest, by their time and id.
    resting: BTreeMap<(i64, i64), Rest>,
    /// The oldest first.
    news: Vec<News>,
}

/// What rests of an order.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rest {
    /// With the order's sign.
    size: f64,
    asked: Option<f64>,
    cut: Option<String>,
}

impl Ledger {
    /// Reads the rows that joined `input`, or all of them if others changed too.
    fn read(&mut self, input: &Input<'_>, starting_over: bool, by_hand: bool) {
        let joined = input.changes.iter().map(|change| match change {
            Change::Append(rows) => Some(rows.row_count()),
            Change::Reset(_) | Change::UpdateLast(_) | Change::Revise { .. } => None,
        });
        let joined: Option<usize> = if starting_over { None } else { joined.sum() };
        let count = input.dataset.row_count();
        let first = if let Some(joined) = joined {
            count.saturating_sub(joined)
        } else {
            *self = Self::default();
            0
        };
        let columns = Columns::of(input.dataset);
        for row in first..count {
            self.add(&columns, row, by_hand);
            if self.news.len() >= 2 * HISTORY {
                self.news.drain(..HISTORY);
            }
        }
    }

    /// Takes in one row. One that only says that an order rests is no news.
    fn add(&mut self, columns: &Columns<'_>, row: usize, by_hand: bool) {
        let Some(time) = time_in(columns.time, row) else {
            return;
        };
        let order = time_in(columns.order, row).map(|time| time.0);
        let order = order.zip(i64_in(columns.id, row));
        // The id alone doesn't tell: one that takes the place of such a stop keeps it, and can be
        // refused. It has a time of its own.
        let of = time_in(columns.of, row).map(|time| time.0);
        let by_broker = order.is_some_and(|(time, id)| id >= BROKERS_IDS && of == Some(time));
        let before = order.and_then(|order| self.resting.remove(&order));
        let quantity = f64_in(columns.quantity, row);
        let remaining = f64_in(columns.remaining, row);
        let word = text_in(columns.reason, row);
        let (now_cut, reason) = match word {
            Some(word) if reason::is_cut(word) => (Some(word.to_owned()), None),
            word => (None, word),
        };
        let earlier = before.clone().unwrap_or_default();
        let cut = now_cut.or(earlier.cut);
        let asked = f64_in(columns.asked, row).filter(|&size| size != 0.0);
        let asked = asked.or(earlier.asked);
        let rests = remaining.filter(|&size| size != 0.0);
        if let Some((order, size)) = order.zip(rests) {
            let cut = cut.clone();
            self.resting.insert(order, Rest { size, asked, cut });
        }
        let has_filled = quantity.map(|size| size != 0.0);
        let outcome = match (has_filled, remaining, rests) {
            (Some(false), _, Some(_)) => return,
            (Some(true), Some(_), None) => Outcome::Filled,
            (Some(true), _, Some(_)) => Outcome::PartlyFilled,
            (Some(false), Some(_), None) if before.is_some() => Outcome::Ended,
            (Some(false), Some(_), None) => Outcome::EndedAtOnce,
            _ => Outcome::Untold,
        };
        let filled = quantity.filter(|&size| size != 0.0);
        self.news.push(News {
            copy: 0,
            order,
            by_hand,
            by_broker,
            time,
            outcome,
            size: filled.or(before.map(|before| before.size)),
            asked,
            price: f64_in(columns.price, row),
            remaining,
            prices: prices_in(columns.limit, columns.stop, row),
            reason: reason.map(str::to_owned),
            cut,
            message: text_in(columns.message, row).map(|text| up_to(text, LETTERS).to_owned()),
        });
    }
}

fn last_row(dataset: &Dataset) -> Option<Row<'_>> {
    let row = dataset.row_count().checked_sub(1)?;
    Some(Row(dataset, row))
}

/// The columns of a broker's fills. Each is looked for once, and not in every row.
struct Columns<'a> {
    time: Option<&'a Column>,
    order: Option<&'a Column>,
    id: Option<&'a Column>,
    of: Option<&'a Column>,
    quantity: Option<&'a Column>,
    remaining: Option<&'a Column>,
    asked: Option<&'a Column>,
    price: Option<&'a Column>,
    limit: Option<&'a Column>,
    stop: Option<&'a Column>,
    reason: Option<&'a Column>,
    message: Option<&'a Column>,
}

impl<'a> Columns<'a> {
    fn of(fills: &'a Dataset) -> Self {
        Self {
            time: fills.column(name::TIME),
            order: fills.column(name::ORDER),
            id: fills.column(name::ID),
            of: fills.column(name::OF),
            quantity: fills.column(name::QUANTITY),
            remaining: fills.column(name::REMAINING),
            asked: fills.column(name::ASKED),
            price: fills.column(name::PRICE),
            limit: fills.column(name::LIMIT),
            stop: fills.column(name::STOP),
            reason: fills.column(name::REASON),
            message: fills.column(name::MESSAGE),
        }
    }
}

/// One row of a dataset. A column that isn't there reads as one without a value.
#[derive(Clone, Copy)]
struct Row<'a>(&'a Dataset, usize);

impl Row<'_> {
    fn f64(&self, name: &str) -> Option<f64> {
        f64_in(self.0.column(name), self.1)
    }

    fn i64(&self, name: &str) -> Option<i64> {
        i64_in(self.0.column(name), self.1)
    }

    fn time(&self, name: &str) -> Option<Timestamp> {
        time_in(self.0.column(name), self.1)
    }

    fn bool(&self, name: &str) -> Option<bool> {
        let ColumnValues::Bool(values) = values_in(self.0.column(name), self.1)? else {
            return None;
        };
        values.get(self.1).copied()
    }

    fn prices(&self) -> Option<Prices> {
        let [limit, stop] = [name::LIMIT, name::STOP].map(|name| self.0.column(name));
        prices_in(limit, stop, self.1)
    }
}

/// The values of `column` if it has one at `row`.
fn values_in(column: Option<&Column>, row: usize) -> Option<&ColumnValues> {
    let column = column.filter(|column| column.is_valid(row))?;
    Some(&column.values)
}

fn f64_in(column: Option<&Column>, row: usize) -> Option<f64> {
    let ColumnValues::F64(values) = values_in(column, row)? else {
        return None;
    };
    values.get(row).copied().and_then(numbers::read)
}

fn i64_in(column: Option<&Column>, row: usize) -> Option<i64> {
    let ColumnValues::I64(values) = values_in(column, row)? else {
        return None;
    };
    values.get(row).copied()
}

fn time_in(column: Option<&Column>, row: usize) -> Option<Timestamp> {
    let ColumnValues::Timestamp(values) = values_in(column, row)? else {
        return None;
    };
    values.get(row).copied()
}

/// A text that isn't empty.
fn text_in(column: Option<&Column>, row: usize) -> Option<&str> {
    let ColumnValues::Str(values) = values_in(column, row)? else {
        return None;
    };
    values.get(row).filter(|text| !text.is_empty())
}

/// The first of `text`, up to so many `letters`.
fn up_to(text: &str, letters: usize) -> &str {
    if text.len() <= letters {
        return text;
    }
    let end = text.char_indices().nth(letters).map(|(end, _)| end);
    end.and_then(|end| text.get(..end)).unwrap_or(text)
}

/// The prices of an order, or `None` if the row doesn't tell them both: without one, a stop could pass
/// for a market order.
fn prices_in(limit: Option<&Column>, stop: Option<&Column>, row: usize) -> Option<Prices> {
    Some(Prices {
        limit: price_in(limit, row)?,
        stop: price_in(stop, row)?,
    })
}

/// The price in `column`, where an empty cell says that there is none. `None` if there is no such column
/// or its value can't be read.
#[expect(
    clippy::option_option,
    reason = "that there is no price isn't that nobody knows it"
)]
fn price_in(column: Option<&Column>, row: usize) -> Option<Option<f64>> {
    let is_empty = !column?.is_valid(row);
    let price = f64_in(column, row);
    (is_empty || price.is_some()).then_some(price)
}
