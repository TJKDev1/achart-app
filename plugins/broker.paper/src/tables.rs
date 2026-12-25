//! The datasets at the node's ports, as rows of its account and back.

use achart_sdk::core::{
    Change, Column, ColumnValues, Dataset, Input, NodeError, StrValues, Timestamp, Validity,
};

use crate::amounts::power;
use crate::keeper::Sent;
use crate::{Answer, Bar, Costs, Market, Name, OpenOrder, Prices, Row, Standing, Time};

/// The decimals of a size, or of a price, that nobody said.
const UNKNOWN_DECIMALS: u8 = 8;
/// The most decimals an account counts with.
const MAX_DECIMALS: u8 = 12;

/// The rows appended by `changes`, and whether there was a reset. The rows of a reset are none of
/// them: they are a strategy's whole history, or what the host sent before the node started.
pub(crate) fn sent(changes: &[Change]) -> (bool, Vec<Row>) {
    let (mut is_reset, mut rows) = (false, Vec::new());
    for change in changes {
        match change {
            Change::Reset(_) => is_reset = true,
            Change::Append(new) => rows.extend((0..new.row_count()).map(|row| order(new, row))),
            // Neither a strategy nor the host changes an order that way.
            Change::UpdateLast(_) | Change::Revise { .. } => {}
        }
    }
    (is_reset, rows)
}

fn order(rows: &Dataset, row: usize) -> Row {
    let flag = |name| flag_at(rows, name, row).unwrap_or(false);
    Row {
        time: time_at(rows, "time", row).unwrap_or(Time::MIN),
        id: int_at(rows, "id", row),
        quantity: number_at(rows, "quantity", row),
        limit: number_at(rows, "limit", row),
        stop: number_at(rows, "stop", row),
        until: time_at(rows, "until", row),
        cancels: time_at(rows, "cancels", row),
        replaces: time_at(rows, "replaces", row),
        closes: flag("closes"),
        stop_loss: number_at(rows, "stop_loss", row),
        take_profit: number_at(rows, "take_profit", row),
        strategy: flag("strategy"),
        late: false,
    }
}

/// The bars as the node has seen them.
#[derive(Debug, Default)]
pub(crate) struct Bars {
    count: usize,
    /// None while the bars aren't known to be of the account's market.
    pub(crate) newest: Option<Bar>,
    /// Whether some went by that weren't.
    skipped: bool,
}

impl Bars {
    /// What `input` says of the prices since the last time. It is nothing unless they are `ours`, of the
    /// account's market. The first ones that are again come as after a gap.
    pub(crate) fn read(&mut self, input: &Input<'_>, ours: bool) -> Prices {
        let (mut live, mut jumps) = (Vec::new(), self.skipped);
        self.skipped = !ours;
        for change in input.changes {
            match change {
                Change::Reset(bars) => {
                    self.count = bars.row_count();
                    jumps = true;
                }
                Change::Append(bars) => {
                    self.count += bars.row_count();
                    live.extend((0..bars.row_count()).map(|row| bar(bars, row)));
                }
                Change::UpdateLast(last) => live.push(bar(last, 0)),
                Change::Revise { rows, with } => {
                    // Older bars that the chart asked for say nothing about the price now.
                    jumps |= rows.end >= self.count;
                    self.count = self.count.saturating_sub(rows.len()) + with.row_count();
                }
            }
        }
        let bars = input.dataset;
        let last = bars.row_count().checked_sub(1).filter(|_| ours);
        self.newest = last.map(|row| bar(bars, row));
        match self.newest {
            Some(newest) if jumps => Prices::Jump(newest),
            Some(_) if !live.is_empty() => Prices::Live(live),
            Some(_) | None => Prices::None,
        }
    }
}

fn bar(rows: &Dataset, row: usize) -> Bar {
    Bar {
        time: time_at(rows, "time", row).unwrap_or(Time::MIN),
        open: number_at(rows, "open", row),
        high: number_at(rows, "high", row),
        low: number_at(rows, "low", row),
        close: number_at(rows, "close", row),
    }
}

/// The market whose prices come, as far as its source says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Known {
    /// Its steps aren't known yet.
    Nothing,
    /// No account can count with them.
    Unusable,
    Market(Market),
}

impl Known {
    fn of(market: Option<Market>) -> Self {
        market.map_or(Self::Unusable, Self::Market)
    }
}

/// The market of `bars`, whose steps and smallest order the newest row of `terms` says. If the market
/// `has_terms`, nothing is known without that row: an account never begins with steps that are only
/// guessed then, since it keeps them.
pub(crate) fn market(bars: &Dataset, terms: &Dataset, has_terms: bool) -> Known {
    let of_bars = || {
        let precision = bars.column("close")?.meta.precision;
        let decimals = precision.fixed_decimals();
        (bars.row_count() > 0).then(|| decimals.unwrap_or(UNKNOWN_DECIMALS).min(MAX_DECIMALS))
    };
    let Some(row) = terms.row_count().checked_sub(1) else {
        return match of_bars().filter(|_| !has_terms) {
            Some(price) => Known::of(Market::new(price, UNKNOWN_DECIMALS, None)),
            None => Known::Nothing,
        };
    };
    // A source writes what it doesn't know as NaN too.
    let said = |name| number_at(terms, name, row).filter(|number| !number.is_nan());
    let Some(size) = said("size_step") else {
        return Known::Nothing;
    };
    let price = match said("price_step") {
        Some(step) => decimals_of(step),
        None => match of_bars() {
            Some(decimals) => Some(decimals),
            None => return Known::Nothing,
        },
    };
    let steps = price.zip(decimals_of(size));
    let market = steps.and_then(|(price, size)| Market::new(price, size, said("min_size")));
    // An older source doesn't say it, and this account can hold both.
    let exits = int_at(terms, "exits", row).and_then(|exits| u8::try_from(exits.max(0)).ok());
    Known::of(market.map(|market| exits.map_or(market, |exits| market.with_exits(exits))))
}

/// What the source calls its market, and the currency of its prices, if it says so.
pub(crate) fn named(terms: &Dataset) -> Option<(&str, &str)> {
    let row = terms.row_count().checked_sub(1)?;
    let text = |name| match &terms.column(name)?.values {
        ColumnValues::Str(texts) => texts.get(row),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::I64(_)
        | ColumnValues::Bool(_) => None,
    };
    Some((text("market")?, text("currency")?))
}

/// The fewest decimals that write `step`, or `None` if it isn't a step or takes too many.
fn decimals_of(step: f64) -> Option<u8> {
    // The engine's own count ends at 9 decimals, and the prices of some coins have more. What is no
    // step passes neither test below.
    let is_whole = |scaled: f64| (scaled - scaled.round()).abs() <= scaled * 1e-9;
    (0..=MAX_DECIMALS).find(|&decimals| {
        let scaled = step * power(decimals);
        scaled >= 0.5 && is_whole(scaled)
    })
}

/// A row of `fills` or `hand_fills`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fill {
    pub(crate) time: Time,
    pub(crate) name: Name,
    pub(crate) quantity: f64,
    pub(crate) price: Option<f64>,
    pub(crate) remaining: f64,
    pub(crate) asked: Option<f64>,
    pub(crate) fee: Option<f64>,
    pub(crate) limit: Option<f64>,
    pub(crate) stop: Option<f64>,
    pub(crate) closes: bool,
    pub(crate) of: Option<Time>,
    pub(crate) reason: Option<&'static str>,
}

impl From<&Answer> for Fill {
    fn from(answer: &Answer) -> Self {
        Self {
            time: answer.time,
            name: answer.name,
            quantity: answer.quantity,
            price: answer.price,
            remaining: answer.remaining,
            asked: answer.asked,
            // A row that fills nothing has no fee, not one of 0.
            fee: answer.price.map(|_| answer.fee),
            limit: answer.limit,
            stop: answer.stop,
            closes: answer.closes,
            of: answer.of,
            reason: answer.reason.map(crate::Reason::word),
        }
    }
}

impl Fill {
    /// The refusal at `time` of an order that no account saw, or `None` if the row is no order. If it
    /// was to replace the order `old`, that one says what it would have been.
    pub(crate) fn refusal(
        sent: &Sent,
        old: Option<&OpenOrder>,
        (time, reason): (Time, &'static str),
    ) -> Option<Self> {
        let row = &sent.row;
        let known = |number: Option<f64>| number.filter(|number| number.is_finite());
        row.quantity.filter(|&quantity| quantity != 0.0)?;
        let (closes, of) = row.refused(old.map(|old| (old.closes, old.of)));
        Some(Self {
            time,
            name: Name {
                strategy: sent.strategy,
                time: row.time,
                id: row.id?,
            },
            quantity: 0.0,
            price: None,
            remaining: 0.0,
            asked: known(row.quantity),
            fee: None,
            limit: known(row.limit),
            stop: known(row.stop),
            closes,
            of,
            reason: Some(reason),
        })
    }
}

/// What the node said about the orders of one input, oldest first.
#[derive(Debug, Default)]
pub(crate) struct Log {
    rows: Vec<Fill>,
    /// How many of them the output has, or `None` if it takes a reset to bring it up to date.
    told: Option<usize>,
}

impl Log {
    /// Adds `fill`, dated no earlier than the last one.
    pub(crate) fn push(&mut self, fill: Fill) {
        let last = self.rows.last().map_or(Time::MIN, |last| last.time);
        self.rows.push(Fill {
            time: fill.time.max(last),
            ..fill
        });
    }

    /// Puts what the saved account knows in its place among what was said since the node started.
    /// That is refusals, and what was told before the account had to be read again.
    pub(crate) fn add_history(&mut self, history: impl Iterator<Item = Fill>) {
        let is_told = |fill: &Fill| {
            // A row can have been dated later than the account did.
            let mut rows = self.rows.iter();
            rows.any(|row| {
                Fill {
                    time: fill.time,
                    ..*row
                } == *fill
            })
        };
        let new: Vec<_> = history.filter(|fill| !is_told(fill)).collect();
        self.rows.extend(new);
        self.rows.sort_by_key(|fill| fill.time);
        self.told = None;
    }

    /// The changes since the last time, or all of it as a reset if that is asked for.
    pub(crate) fn changes(&mut self, anew: bool) -> Result<Vec<Change>, NodeError> {
        let told = self.told.filter(|_| !anew);
        self.told = Some(self.rows.len());
        let new = self.rows.get(told.unwrap_or(0)..).unwrap_or_default();
        Ok(match told {
            None => vec![Change::Reset(fills(new)?)],
            Some(_) if new.is_empty() => Vec::new(),
            Some(_) => vec![Change::Append(fills(new)?)],
        })
    }

    /// Whether nothing was ever said.
    pub(crate) fn is_silent(&self) -> bool {
        self.rows.is_empty() && self.told.is_none()
    }
}

fn fills(rows: &[Fill]) -> Result<Dataset, NodeError> {
    let maybe = |name, read: fn(&Fill) -> Option<f64>| numbers(name, rows.iter().map(read));
    let sure = |name, read: fn(&Fill) -> f64| numbers(name, rows.iter().map(|row| Some(read(row))));
    dataset(vec![
        times("time", rows.iter().map(|row| Some(row.time))),
        times("order", rows.iter().map(|row| Some(row.name.time))),
        ints("id", rows.iter().map(|row| row.name.id)),
        sure("quantity", |row| row.quantity),
        maybe("price", |row| row.price),
        sure("remaining", |row| row.remaining),
        flags("live", rows.iter().map(|_| false)),
        maybe("asked", |row| row.asked),
        maybe("fee", |row| row.fee),
        maybe("limit", |row| row.limit),
        maybe("stop", |row| row.stop),
        flags("closes", rows.iter().map(|row| row.closes)),
        times("of", rows.iter().map(|row| row.of)),
        words("reason", rows.iter().map(|row| row.reason))?,
        words("message", rows.iter().map(|_| None))?,
    ])
}

/// The list of what rests, sorted as the engine asks: by time, then id, a strategy's before one by
/// hand.
pub(crate) fn open_orders(orders: &[OpenOrder]) -> Result<Dataset, NodeError> {
    let mut orders = orders.to_vec();
    orders.sort_by_key(|order| (order.name.time, order.name.id, !order.name.strategy));
    let maybe = |name, read: fn(&OpenOrder) -> Option<f64>| numbers(name, orders.iter().map(read));
    dataset(vec![
        times("time", orders.iter().map(|order| Some(order.name.time))),
        flags("strategy", orders.iter().map(|order| order.name.strategy)),
        ints("id", orders.iter().map(|order| order.name.id)),
        maybe("remaining", |order| Some(order.remaining)),
        // An order fills whole or ends.
        maybe("filled", |_| Some(0.0)),
        maybe("limit", |order| order.limit),
        maybe("stop", |order| order.stop),
        times("until", orders.iter().map(|order| order.until)),
        flags("closes", orders.iter().map(|order| order.closes)),
        maybe("stop_loss", |order| order.stop_loss),
        maybe("take_profit", |order| order.take_profit),
        times("of", orders.iter().map(|order| order.of)),
        // The broker holds them itself, and nothing happens to them while the app isn't running.
        flags("kept", orders.iter().map(|_| true)),
    ])
}

/// What the account held as `standing` says, at the closing price `close` of the bar at `time`.
pub(crate) fn position(
    standing: &Standing,
    time: Time,
    close: Option<f64>,
) -> Result<Dataset, NodeError> {
    let one = |name, value| numbers(name, [value].into_iter());
    dataset(vec![
        times("time", [Some(time)].into_iter()),
        one("position", Some(standing.position)),
        one("pnl", standing.pnl(close)),
        one("average", standing.average),
        one("free", Some(standing.free_position)),
        one("cash", Some(standing.cash)),
        one("free_cash", Some(standing.free_cash)),
    ])
}

/// What an order costs in `market` and what it may be, since the time `now`.
pub(crate) fn terms(market: Market, costs: Costs, now: Time) -> Result<Dataset, NodeError> {
    let one = |name, value| numbers(name, [value].into_iter());
    let (fee, slippage) = costs.shares();
    let (price_step, size_step) = market.steps();
    dataset(vec![
        times("time", [Some(now)].into_iter()),
        one("taker_fee", Some(fee)),
        one("maker_fee", Some(fee)),
        one("slippage", Some(slippage)),
        one("min_size", Some(market.size(market.smallest()))),
        one("min_value", None),
        one("size_step", Some(size_step)),
        one("price_step", Some(price_step)),
        ints("exits", i64::try_from(market.exits()).into_iter()),
    ])
}

fn dataset(columns: Vec<Column>) -> Result<Dataset, NodeError> {
    Dataset::new(columns, Some("time")).map_err(|problem| NodeError {
        message: format!("the rows make no dataset: {problem}"),
    })
}

/// A column of `values`, some of which may be missing.
fn column<T: Clone + Default>(
    name: &str,
    values: impl Iterator<Item = Option<T>>,
    of: fn(Vec<T>) -> ColumnValues,
) -> Column {
    let values: Vec<_> = values.collect();
    let valid = Validity::from_bools(values.iter().map(Option::is_some));
    let values = values.into_iter().map(Option::unwrap_or_default).collect();
    Column::with_validity(name, of(values), valid)
}

fn numbers(name: &str, values: impl Iterator<Item = Option<f64>>) -> Column {
    column(name, values, ColumnValues::F64)
}

fn times(name: &str, values: impl Iterator<Item = Option<Time>>) -> Column {
    let values: Vec<_> = values.collect();
    let valid = Validity::from_bools(values.iter().map(Option::is_some));
    let values = values.into_iter().map(|time| Timestamp(time.unwrap_or(0)));
    Column::with_validity(name, ColumnValues::Timestamp(values.collect()), valid)
}

fn ints(name: &str, values: impl Iterator<Item = i64>) -> Column {
    Column::new(name, ColumnValues::I64(values.collect()))
}

fn flags(name: &str, values: impl Iterator<Item = bool>) -> Column {
    Column::new(name, ColumnValues::Bool(values.collect()))
}

fn words(
    name: &str,
    values: impl Iterator<Item = Option<&'static str>>,
) -> Result<Column, NodeError> {
    let values: Vec<_> = values.collect();
    let valid = Validity::from_bools(values.iter().map(Option::is_some));
    let words = StrValues::from_strs(values.into_iter().map(Option::unwrap_or_default));
    let words = words.ok_or_else(|| NodeError {
        message: "too many words for a column".into(),
    })?;
    Ok(Column::with_validity(name, ColumnValues::Str(words), valid))
}

/// The value of the column `name` in `row`, if there is one.
fn value_at<'a, T: 'a + Copy>(
    rows: &'a Dataset,
    (name, row): (&str, usize),
    values: fn(&'a ColumnValues) -> Option<&'a [T]>,
) -> Option<T> {
    let column = rows.column(name).filter(|column| column.is_valid(row))?;
    values(&column.values)?.get(row).copied()
}

fn time_at(rows: &Dataset, name: &str, row: usize) -> Option<Time> {
    let time: Timestamp = value_at(rows, (name, row), |values| match values {
        ColumnValues::Timestamp(times) => Some(times),
        ColumnValues::F64(_)
        | ColumnValues::I64(_)
        | ColumnValues::Str(_)
        | ColumnValues::Bool(_) => None,
    })?;
    Some(time.0)
}

fn number_at(rows: &Dataset, name: &str, row: usize) -> Option<f64> {
    value_at(rows, (name, row), |values| match values {
        ColumnValues::F64(numbers) => Some(numbers),
        ColumnValues::Timestamp(_)
        | ColumnValues::I64(_)
        | ColumnValues::Str(_)
        | ColumnValues::Bool(_) => None,
    })
}

fn int_at(rows: &Dataset, name: &str, row: usize) -> Option<i64> {
    value_at(rows, (name, row), |values| match values {
        ColumnValues::I64(ints) => Some(ints),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::Str(_)
        | ColumnValues::Bool(_) => None,
    })
}

fn flag_at(rows: &Dataset, name: &str, row: usize) -> Option<bool> {
    value_at(rows, (name, row), |values| match values {
        ColumnValues::Bool(flags) => Some(flags),
        ColumnValues::Timestamp(_)
        | ColumnValues::F64(_)
        | ColumnValues::Str(_)
        | ColumnValues::I64(_) => None,
    })
}

#[cfg(test)]
mod tests;
