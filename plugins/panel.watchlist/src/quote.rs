//! A row's price and its change over a day, worked out from the bars of its port.

use achart_sdk::core::{Column, ColumnValues, Dataset, Timestamp};

/// The bars' column a quote reads.
const CLOSE: &str = "close";
/// How far back the change looks: 24 hours from when the last bar opened, as the engine's price
/// readout does.
const DAY_NANOS: i64 = 24 * 60 * 60 * 1_000_000_000;
/// How many of the latest bars tell their interval: the shortest time between two of them, so a
/// gap in the data doesn't count.
const SAMPLED_BARS: usize = 10;
/// How late the bar after the last may come before the price counts as old, on top of its
/// interval: a source's delay, and a reconnect's first message.
const LATE_NANOS: i64 = 60 * 1_000_000_000;
/// How many of the latest closes decide the decimals of a price whose column names none, so the
/// price keeps its width while the last digit comes and goes.
const SAMPLED_CLOSES: usize = 50;
/// The most decimals such a price shows, which is as many as crypto exchanges quote.
const MAX_DECIMALS: usize = 10;
/// What stands for a price or a change there is none of.
pub(crate) const NONE: &str = "\u{2013}";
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
    /// The change from a day before in percent, such as `+1.92%`, or a dash without a close from
    /// then.
    pub(crate) change: String,
    pub(crate) trend: Trend,
    /// When a bar after the last one should have come, or `None` if one bar alone doesn't tell.
    pub(crate) due: Option<Timestamp>,
}

impl Quote {
    /// Whether the price stopped coming: the next bar is late at `now`. The feed may be down, or
    /// the market closed.
    pub(crate) fn is_old(&self, now: Timestamp) -> bool {
        self.due.is_some_and(|due| now > due)
    }
}

/// The quote of `bars`, or `None` without a close.
///
/// The change is from the last bar that opened 24 hours or more, and less than two days, before
/// the last one did, as in the engine's price readout. It compares closes, so the time between
/// them is a little under 24 hours for hourly bars and from 0 to 24 for daily ones, whose last
/// bar is still open. With no such bar, as after a gap or a weekend, there is no change.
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
        .map_or_else(no_change, |reference| change(price, reference));
    Some(Quote {
        price: grouped(price, decimals),
        change,
        trend,
        due: due_after(times),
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
    let opened = times.get(last)?.0;
    let end = times.partition_point(|time| time.0 <= opened.saturating_sub(DAY_NANOS));
    let reference = last_close(close, closes, end)?;
    let age = opened.saturating_sub(times.get(reference)?.0);
    (age < 2 * DAY_NANOS).then(|| closes.get(reference).copied())?
}

/// When a bar after the last of `times` is late: once the last one has closed, another interval
/// has passed, since a market can go one without a trade, and then [`LATE_NANOS`].
fn due_after(times: &[Timestamp]) -> Option<Timestamp> {
    let recent = times.get(times.len().saturating_sub(SAMPLED_BARS)..)?;
    let interval = recent
        .windows(2)
        .filter_map(|pair| match pair {
            [before, after] => Some(after.0.saturating_sub(before.0)),
            _ => None,
        })
        .filter(|&gap| gap > 0)
        .min()?;
    let last = recent.last()?.0;
    Some(Timestamp(
        last.saturating_add(interval.saturating_mul(2))
            .saturating_add(LATE_NANOS),
    ))
}

fn no_change() -> (String, Trend) {
    (NONE.to_owned(), Trend::Flat)
}

/// The change from `reference` to `price` in percent, with which way it went. A change that
/// rounds to nothing is flat, and one from 0 has no percentage.
fn change(price: f64, reference: f64) -> (String, Trend) {
    if reference == 0.0 {
        return no_change();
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
