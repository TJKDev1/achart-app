//! A row's price and its change over a day, worked out from the bars of its port.

use achart_sdk::core::{Column, ColumnValues, Dataset, Timestamp};

/// The bars' column a quote reads.
const CLOSE: &str = "close";
/// How far back the change looks: 24 hours, as the engine's price readout does.
const DAY_NANOS: i64 = 24 * 60 * 60 * 1_000_000_000;
/// How many of the latest closes decide the decimals of a price whose column names none, so the
/// price keeps its width while the last digit comes and goes.
const SAMPLED_CLOSES: usize = 50;
/// The most decimals such a price shows, which is as many as crypto exchanges quote.
const MAX_DECIMALS: usize = 10;
/// The minus sign, as wide as the plus.
const MINUS: char = '\u{2212}';

/// Which way a price went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trend {
    Up,
    Down,
    Flat,
}

/// A row's price and change, formatted when its bars arrive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Quote {
    /// The last close, such as `96,631.9`.
    pub(crate) price: String,
    /// The change from a day before in percent, such as `+1.92%`, or empty if the bars don't
    /// reach that far back.
    pub(crate) change: String,
    pub(crate) trend: Trend,
}

/// The quote of `bars`, or `None` without a close.
///
/// The change is from the last close at or before 24 hours before the last bar. For daily bars
/// that is the close of the day before, and after a weekend it is Friday's.
pub(crate) fn quote_of(bars: &Dataset) -> Option<Quote> {
    let close = bars.column(CLOSE)?;
    let ColumnValues::F64(closes) = &close.values else {
        return None;
    };
    let ColumnValues::Timestamp(times) = &bars.key()?.values else {
        return None;
    };
    let last = last_close(close, closes, closes.len())?;
    let price = *closes.get(last)?;
    let decimals = close
        .meta
        .precision
        .fixed_decimals()
        .map_or_else(|| sampled_decimals(closes), usize::from);
    let (change, trend) = day_before(close, closes, times, last)
        .map_or((String::new(), Trend::Flat), |reference| {
            change(price, reference)
        });
    Some(Quote {
        price: grouped(price, decimals),
        change,
        trend,
    })
}

/// The last row before `end` with a finite close.
fn last_close(close: &Column, closes: &[f64], end: usize) -> Option<usize> {
    (0..end)
        .rev()
        .find(|&row| close.is_valid(row) && closes.get(row).is_some_and(|value| value.is_finite()))
}

/// The close a day before row `last`.
fn day_before(close: &Column, closes: &[f64], times: &[Timestamp], last: usize) -> Option<f64> {
    let since = times.get(last)?.0.saturating_sub(DAY_NANOS);
    let end = times.partition_point(|time| time.0 <= since);
    closes.get(last_close(close, closes, end)?).copied()
}

/// The change from `reference` to `price` in percent, with which way it went. A change that
/// rounds to nothing is flat, and one from 0 has no percentage.
fn change(price: f64, reference: f64) -> (String, Trend) {
    if reference == 0.0 {
        return (String::new(), Trend::Flat);
    }
    let digits = format!("{:.2}", ((price / reference - 1.0) * 100.0).abs());
    if digits == "0.00" {
        (format!("{digits}%"), Trend::Flat)
    } else if price > reference {
        (format!("+{digits}%"), Trend::Up)
    } else {
        (format!("{MINUS}{digits}%"), Trend::Down)
    }
}

/// The decimals the latest closes need, at most [`MAX_DECIMALS`].
fn sampled_decimals(closes: &[f64]) -> usize {
    closes
        .iter()
        .rev()
        .take(SAMPLED_CLOSES)
        .filter(|close| close.is_finite())
        .map(|close| {
            let text = format!("{close}");
            text.split_once('.')
                .map_or(0, |(_, fraction)| fraction.len())
        })
        .max()
        .unwrap_or(0)
        .min(MAX_DECIMALS)
}

/// `price` with `decimals` decimals and its thousands grouped by commas.
fn grouped(price: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", price.abs());
    let (whole, fraction) = text
        .split_once('.')
        .map_or((text.as_str(), None), |(whole, fraction)| {
            (whole, Some(fraction))
        });
    let mut out = String::new();
    if price < 0.0 {
        out.push(MINUS);
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if let Some(fraction) = fraction {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

#[cfg(test)]
mod tests;
