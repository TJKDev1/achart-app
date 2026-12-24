//! How the panels write numbers. Every number shows as it is, since a wrong one costs money.

use achart_sdk::core::Precision;
use achart_sdk::view::{Clock, DateOrder, Locale, Notation, NumberFormat};

/// The true minus, as in the design.
const MINUS: char = '\u{2212}';
/// The most digits of which an `f64` holds every number.
const DIGITS: usize = 15;
/// The most decimals a market's prices and sizes have.
const MOST_DECIMALS: usize = 12;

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
    decimals_in(&exact(value, 0))
}

fn decimals_in(text: &str) -> u8 {
    let decimals = text.split_once('.');
    let decimals = decimals.map_or(0, |(_, decimals)| decimals.len());
    u8::try_from(decimals).unwrap_or(u8::MAX)
}

/// How many decimals of `value` are sure: an `f64` holds 15 digits, and what it has after them is
/// what adding up left there. No market has more than 12.
#[must_use]
pub fn sure_decimals(value: f64) -> u8 {
    let whole = format!("{:.0}", value.abs()).len();
    let decimals = DIGITS.saturating_sub(whole).min(MOST_DECIMALS);
    u8::try_from(decimals).unwrap_or(u8::MAX)
}

/// `value` as it is, with at least so many decimals. It is rounded only past those that are
/// [sure](sure_decimals), and never to 0.
#[must_use]
pub fn exact(value: f64, least: u8) -> String {
    // The text of an `f64` is the shortest one that is that number.
    let own = decimals_in(&value.to_string());
    let most = if own <= least {
        own
    } else {
        sure_decimals(value).max(least)
    };
    let text = with_decimals(value, least, most);
    if value == 0.0 || !is_zero(&text) {
        return text;
    }
    let mut finer = (most..=u8::MAX).map(|decimals| number(value, decimals));
    finer.find(|text| !is_zero(text)).unwrap_or(text)
}

/// `value` rounded to `most` decimals, without the zeros at its end past the first `least`.
#[must_use]
pub fn with_decimals(value: f64, least: u8, most: u8) -> String {
    let mut text = number(value, most.max(least));
    while decimals_in(&text) > least && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

/// The sum of two sizes or amounts, without what an `f64` has after its 15 digits.
#[must_use]
pub fn add(one: f64, other: f64) -> f64 {
    let sum = one + other;
    let whole = format!("{:.0}", one.abs().max(other.abs()));
    let decimals = DIGITS.saturating_sub(whole.len());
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

/// The sign before an amount of `currency`, if it has one.
#[must_use]
pub fn money_sign(currency: &str) -> Option<char> {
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
#[must_use]
pub fn money_decimals(currency: &str) -> u8 {
    match currency {
        "JPY" | "KRW" => 0,
        "USD" | "EUR" | "GBP" | "CHF" | "CAD" | "AUD" | "USDT" | "USDC" | "DAI" => 2,
        _ => 8,
    }
}
