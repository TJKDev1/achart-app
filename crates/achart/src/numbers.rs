//! Prices and changes as the app writes them in the palette and the watchlist, the way the charts
//! do: grouped thousands, a true minus sign and no minus on a zero.

use achart_core::{ColumnMeta, Precision, Unit};
use achart_view::{Locale, NumberFormat};

/// The minus sign, as wide as the plus.
const MINUS: char = '\u{2212}';
/// The decimals of a change in percent: `+2.14%`.
const PERCENT_DECIMALS: u8 = 2;
/// The most digits of which an `f64` holds every number.
const SURE_DIGITS: usize = 15;
/// The most decimals a market's prices and sizes have.
const MOST_DECIMALS: usize = 12;

/// Which way a price went, as far as its change shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trend {
    Up,
    Down,
    /// Not at all, or by less than a change's decimals show.
    Flat,
}

/// `value` with `decimals` decimals, such as `67,412.50`, or without a fixed number, with up to seven
/// digits that count: 1234567.25 is `1,234,567`.
pub(crate) fn price(value: f64, decimals: Option<u8>) -> String {
    let precision = decimals.map_or(Precision::Auto, Precision::Decimals);
    number(value, precision, Unit::None)
}

/// A change of `percent` with its sign, such as `+2.14%` or `−0.31%`, and its trend. One that rounds
/// to nothing is `0.00%`.
pub(crate) fn change(percent: f64) -> (String, Trend) {
    let precision = Precision::Decimals(PERCENT_DECIMALS);
    let text = number(percent, precision, Unit::Percent);
    if text == number(0.0, precision, Unit::Percent) {
        (text, Trend::Flat)
    } else if text.starts_with(MINUS) {
        (text, Trend::Down)
    } else {
        (format!("+{text}"), Trend::Up)
    }
}

/// `value` as it is, with at least so many decimals, or those of `step` if it has fewer. What adding up
/// left after the digits that an `f64` holds for sure doesn't show. The order ticket writes sizes the
/// same way.
pub(crate) fn exact(value: f64, least: usize, step: Option<f64>) -> String {
    let decimals = |value: f64| {
        let text = value.to_string();
        text.split_once('.')
            .map_or(0, |(_, decimals)| decimals.len())
    };
    let whole = format!("{:.0}", value.abs()).len();
    let sure = SURE_DIGITS.saturating_sub(whole);
    let most = step.map_or(sure, decimals).min(MOST_DECIMALS);
    let least = step.map_or(least, |step| decimals(step).min(least));
    let shown = decimals(value).clamp(least, most.max(least));
    let mut text = number(
        value,
        Precision::Decimals(u8::try_from(shown).unwrap_or(u8::MAX)),
        Unit::None,
    );
    let mut spare = shown - least;
    while spare > 0 && text.ends_with('0') {
        text.pop();
        spare -= 1;
    }
    text.trim_end_matches('.').to_owned()
}

fn number(value: f64, precision: Precision, unit: Unit) -> String {
    let locale = Locale {
        minus_sign: MINUS,
        ..Locale::default()
    };
    let format = NumberFormat::of(&ColumnMeta {
        precision,
        unit,
        ..ColumnMeta::default()
    });
    locale.number(Some(value), &format)
}

#[cfg(test)]
mod tests;
