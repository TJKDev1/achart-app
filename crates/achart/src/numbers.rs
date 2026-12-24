//! Prices and changes as the app writes them in the palette and the watchlist, the way the charts
//! do: grouped thousands, a true minus sign and no minus on a zero.

use achart_core::{ColumnMeta, Precision, Unit};
use achart_view::{Locale, NumberFormat};

/// The minus sign, as wide as the plus.
const MINUS: char = '\u{2212}';
/// The decimals of a change in percent: `+2.14%`.
const PERCENT_DECIMALS: u8 = 2;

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
