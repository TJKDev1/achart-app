//! How the panels write numbers. Every number shows as it is, since a wrong one costs money.

use achart_sdk::core::Precision;
use achart_sdk::view::{Clock, DateOrder, Locale, Notation, NumberFormat};

/// The true minus, as in the design.
const MINUS: char = '\u{2212}';

/// How the panels write numbers and times. The host doesn't tell a panel the user's own way yet.
#[must_use]
pub fn locale() -> Locale {
    Locale {
        minus_sign: MINUS,
        date_order: DateOrder::DayMonthYear,
        clock: Clock::TwentyFourHour,
        ..Locale::default()
    }
}

/// `value` rounded to so many `decimals`.
#[must_use]
pub fn number(value: f64, decimals: u8) -> String {
    let format = NumberFormat {
        precision: Precision::Decimals(decimals),
        unit: achart_sdk::core::Unit::None,
        notation: Notation::Standard,
        min_decimals: 0,
    };
    locale().number(Some(value), &format)
}

/// The fewest decimals that write `value` as it is.
#[must_use]
pub fn needed_decimals(value: f64) -> u8 {
    let text = exact(value, 0);
    let decimals = text
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());
    u8::try_from(decimals).unwrap_or(u8::MAX)
}

/// `value` as it is, with at least so many decimals. It is rounded only past the eighth, where
/// an `f64` has no more than what adding up left there, and never to 0.
#[must_use]
pub fn exact(value: f64, least: u8) -> String {
    let mut text = number(value, least.max(8));
    let point = text.find('.').unwrap_or(text.len());
    let shortest = if least == 0 {
        point
    } else {
        point + 1 + usize::from(least)
    };
    while text.len() > shortest && text.ends_with(['0', '.']) {
        text.pop();
    }
    let mut finer = 9..=u8::MAX;
    while is_zero(&text) && value != 0.0 {
        let Some(decimals) = finer.next() else {
            break;
        };
        text = number(value, decimals);
    }
    text
}

/// The sum of two sizes or amounts. An `f64` holds 15 digits, and what it has after them in a sum
/// isn't the sum's.
#[must_use]
pub fn add(one: f64, other: f64) -> f64 {
    let sum = one + other;
    let whole = format!("{:.0}", one.abs().max(other.abs()));
    let decimals = 15_usize.saturating_sub(whole.len());
    format!("{sum:.decimals$}").parse().unwrap_or(sum)
}

/// Whether `text` writes the number 0.
#[must_use]
pub fn is_zero(text: &str) -> bool {
    !text.contains(|digit: char| ('1'..='9').contains(&digit))
}

/// `value` in percent, with 2 decimals.
#[must_use]
pub fn percentage(value: f64) -> String {
    format!("{}%", number(value, 2))
}

/// `text`, which writes `value`, with a plus if that is above 0. A minus is in it already.
#[must_use]
pub fn with_sign(value: f64, text: String) -> String {
    if value.is_sign_positive() && !is_zero(&text) {
        format!("+{text}")
    } else {
        text
    }
}

/// An amount of `currency` without its sign.
#[must_use]
pub fn amount(value: f64, currency: &str) -> String {
    number(value, money_decimals(currency))
}

/// An amount of `currency`, as in `$1,908.00`, or `1,908.00 CHF` where there is no sign.
#[must_use]
pub fn money(value: f64, currency: &str) -> String {
    let size = amount(value.abs(), currency);
    let minus = if value.is_sign_negative() && !is_zero(&size) {
        MINUS.to_string()
    } else {
        String::new()
    };
    match money_sign(currency) {
        Some(sign) => format!("{minus}{sign}{size}"),
        None => format!("{minus}{size} {currency}"),
    }
}

/// The sign before an amount of `currency`.
fn money_sign(currency: &str) -> Option<char> {
    match currency {
        "USD" => Some('$'),
        "EUR" => Some('€'),
        "GBP" => Some('£'),
        "JPY" => Some('¥'),
        _ => None,
    }
}

/// How many decimals an amount of `currency` has. One that isn't money of a country or pegged to it is
/// a coin, whose amounts have 8.
fn money_decimals(currency: &str) -> u8 {
    match currency {
        "JPY" | "KRW" => 0,
        "USD" | "EUR" | "GBP" | "CHF" | "CAD" | "AUD" | "USDT" | "USDC" | "DAI" => 2,
        _ => 8,
    }
}
