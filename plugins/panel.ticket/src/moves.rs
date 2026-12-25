//! How far a key moves a number, and where an order's price and its exits start.

use achart_plugin_account_view::numbers::read;
use achart_sdk::core::{ColumnValues, Dataset};

use crate::{Kind, Side, Step};

/// How many bars the average range is of.
const BARS: usize = 14;
/// The share of a price that one press of an arrow key moves it by, about.
const PRICE_MOVE: f64 = 1e-4;
/// The worth that one press moves a size by, about.
const SIZE_MOVE: f64 = 1_000.0;

/// The round number nearest to `value` by their ratio: 1, 2 or 5 and zeros.
fn round(value: f64) -> f64 {
    let powers = -12..=12;
    let numbers = powers.flat_map(|power| [1, 2, 5].map(|first| format!("{first}e{power}")));
    let numbers = numbers.filter_map(|number| number.parse().ok());
    let ratio = |number: &f64| (value / number).max(number / value);
    let nearest = numbers.min_by(|one, other| ratio(one).total_cmp(&ratio(other)));
    nearest.unwrap_or(value)
}

/// How far one press moves a price of about `price` in a market with the price step `step`.
#[must_use]
pub fn price_move(price: f64, step: Step) -> f64 {
    step.up(round(price * PRICE_MOVE)).max(step.size())
}

/// How far one press moves a size in a market with the price `price` and the size step `step`.
#[must_use]
pub fn size_move(price: f64, step: Step) -> f64 {
    step.up(round(SIZE_MOVE / price)).max(step.size())
}

/// The average range of the last 14 of `bars`, from their lows to their highs, or `None` with fewer.
#[must_use]
pub fn average_range(bars: &Dataset) -> Option<f64> {
    let last = bars.row_count().checked_sub(BARS)?..bars.row_count();
    let price = |name: &str, row: usize| {
        let column = bars.column(name)?;
        let ColumnValues::F64(values) = &column.values else {
            return None;
        };
        let price = values.get(row).copied();
        price.filter(|_| column.is_valid(row)).and_then(read)
    };
    let mut ranges = Vec::new();
    for row in last {
        ranges.push(price("high", row)? - price("low", row)?);
    }
    let count: f64 = ranges.iter().map(|_| 1.0).sum();
    Some(ranges.iter().sum::<f64>() / count)
}

/// The price a limit or a stop starts with: half of a bar's average `range` from the `last` one, on
/// the side where it rests.
#[must_use]
pub fn starting_price(kind: Kind, side: Side, last: f64, range: f64, step: Step) -> Option<f64> {
    let above = (kind == Kind::Stop) == (side == Side::Buy);
    let away = if above { 0.5 } else { -0.5 };
    near(last, away * range, step)
}

/// The price that a buy's stop starts with, one average `range` under its `entry`, or that of its
/// target, two above it.
#[must_use]
pub fn starting_exit(is_stop: bool, entry: f64, range: f64, step: Step) -> Option<f64> {
    let away = if is_stop { -1.0 } else { 2.0 };
    near(entry, away * range, step)
}

/// A round price about `away` from `from`, and at least a step.
fn near(from: f64, away: f64, step: Step) -> Option<f64> {
    let by = price_move(from, step);
    let moves = (from + away) / by;
    let price = moves.round() * by;
    let is_apart = away != 0.0 && price.total_cmp(&from) == away.total_cmp(&0.0);
    (is_apart && price > 0.0).then(|| step.nearest(price))
}
