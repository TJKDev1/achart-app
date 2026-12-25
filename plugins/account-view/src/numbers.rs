//! How the panels write numbers. Every number shows as it is, since a wrong one costs money.

use std::sync::LazyLock;

use achart_sdk::view::{Clock, DateOrder, Locale};

/// The true minus, as in the design.
const MINUS: char = '\u{2212}';
/// The most digits of which an `f64` holds every number.
const DIGITS: usize = 15;
/// The powers of ten that those have.
const POWERS: [f64; DIGITS + 1] = [
    1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];
/// The most decimals a market's prices and sizes have.
const MOST_DECIMALS: usize = 12;
/// More than any price or size: up to here an `f64` holds every whole number.
const MOST: f64 = 9_007_199_254_740_992.0;
/// The smallest part of a coin.
const LEAST: f64 = 1e-18;

/// How the panels write numbers and times. The host doesn't tell a panel the user's own way yet.
#[must_use]
pub fn locale() -> &'static Locale {
    // Making one costs as much as writing a number, and a history has thousands of them.
    static LOCALE: LazyLock<Locale> = LazyLock::new(|| Locale {
        minus_sign: MINUS,
        date_order: DateOrder::DayMonthYear,
        clock: Clock::TwentyFourHour,
        ..Locale::default()
    });
    &LOCALE
}

/// `value` as a broker or the app gives it, or `None` for one that no market has. What is less than any
/// coin's smallest part is 0.
#[must_use]
pub fn read(value: f64) -> Option<f64> {
    let size = value.abs();
    (size < MOST).then_some(if size < LEAST { 0.0 } else { value })
}

/// `value` rounded to so many `decimals`. It is what [`locale`] writes, which takes ten times as long
/// for a number with many digits, and a history has thousands of them.
#[must_use]
pub fn number(value: f64, decimals: u8) -> String {
    if !value.is_finite() {
        return locale().missing.clone();
    }
    let text = rounded(value.abs(), decimals);
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let mut written = String::new();
    if value.is_sign_negative() && !is_zero(&text) {
        written.push(MINUS);
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }
    if !part.is_empty() {
        written.push('.');
        written.push_str(part);
    }
    written
}

/// The digits of `size`, which isn't below 0, with so many `decimals`. A half goes up.
fn rounded(size: f64, decimals: u8) -> String {
    // The text of an `f64` is the shortest one that is that number.
    let mut text = size.to_string();
    let own = decimals_in(&text);
    let Some(missing) = decimals.checked_sub(own) else {
        // It ends at the digit after those if so many halvings write it.
        let twice = (0..=decimals).fold(size, |size, _| size * 2.0);
        let is_half = twice.fract() == 0.0;
        let size = if is_half { size.next_up() } else { size };
        return format!("{size:.0$}", usize::from(decimals));
    };
    if own == 0 {
        text.push('.');
    }
    text.extend((0..missing).map(|_| '0'));
    text
}

/// The fewest decimals that write `value` as it is, but for those that aren't
/// [sure](sure_decimals). One that would be 0 with those has as many as its first digit needs.
#[must_use]
pub fn needed_decimals(value: f64) -> u8 {
    let sure = sure_decimals(value);
    let power = POWERS.get(usize::from(sure)).copied().unwrap_or(1.0);
    // All that is sure of it, as a whole number.
    let whole = (value * power).round_ties_even();
    if whole == 0.0 {
        return first_decimal(value);
    }
    let powers = POWERS.iter().skip(1);
    let zeros = powers.take_while(|&power| (whole / power).fract() == 0.0);
    let zeros = u8::try_from(zeros.count()).unwrap_or(u8::MAX);
    sure.saturating_sub(zeros)
}

/// Which decimal is the first of `value` that isn't 0, or 0 if there is none that can be written.
fn first_decimal(value: f64) -> u8 {
    let text = format!("{value:e}");
    let place = text.split_once("e-").map(|(_, place)| place.parse());
    place.and_then(Result::ok).unwrap_or_default()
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
    let size = value.abs().round_ties_even();
    let more = POWERS.iter().skip(1).filter(|&&power| size >= power);
    // The first digit is there also in 0.
    let whole = 1 + more.count();
    let decimals = DIGITS.saturating_sub(whole).min(MOST_DECIMALS);
    u8::try_from(decimals).unwrap_or(u8::MAX)
}

/// `value` as it is, with at least so many decimals. It is rounded only past those that are
/// [sure](sure_decimals), and never to 0.
#[must_use]
pub fn exact(value: f64, least: u8) -> String {
    number(value, needed_decimals(value).max(least))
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
