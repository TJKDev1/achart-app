//! Kraken's public market data API: the requests the plugin makes and what it reads from the
//! answers. Nothing here calls the host, so the tests feed it payloads written from Kraken's
//! documented formats.
//!
//! - REST OHLC, `https://api.kraken.com/0/public/OHLC?pair=BTC%2FUSD&interval=60`:
//!   `{"error":[],"result":{"BTC/USD":[[time,"open","high","low","close","vwap","volume",count],
//!   ...],"last":time}}`, prices as strings and the time in seconds. It holds the newest 720
//!   bars of the interval at most, the last of them still forming; `since` only drops the
//!   older ones. Every price is written with all of the pair's decimals (`"47942.0"`), and
//!   so is every volume (`"167.44154039"`), so the answer also says how many each has.
//! - REST `AssetPairs`: `{"error":[],"result":{"XXBTZUSD":{"wsname":"XBT/USD",...},...}}`. With
//!   `?pair=BTC%2FUSD` it has that pair alone, under the name it was asked by, with what Kraken
//!   takes in an order: `{"lot_decimals":8,"ordermin":"0.00006","costmin":"0.5","tick_size":"0.1",
//!   "pair_decimals":1,...}`.
//! - WebSocket v2, `wss://ws.kraken.com/v2`, channel `ohlc`: a subscribe acknowledgement, then
//!   `{"channel":"ohlc","type":"snapshot"|"update","data":[{"symbol":"BTC/USD","open":1.5,...,
//!   "interval_begin":"2026-12-13T19:59:00.000000000Z","interval":60}]}`, prices as numbers.
//!
//! - WebSocket v2, channel `ticker`: an acknowledgement for each symbol, then `{"channel":"ticker",
//!   "type":"snapshot"|"update","data":[{"symbol":"BTC/USD","last":46969.3,"change":-245.8,...}]}`,
//!   where `change` is since 24 hours before.
//!   A pair without a trade in those 24 hours has 0 for both.
//!
//! The REST API and WebSocket v2 both name pairs as `BTC/USD`. `AssetPairs`' `wsname` is the
//! older v1 name, `XBT/USD`, which [`v2_symbol`] turns into the v2 one.

use std::fmt::Write as _;

use achart_sdk::core::Timestamp;
use achart_sdk::quotes::{
    MAX_DECIMALS, MAX_MESSAGE_BYTES, Quote, QuoteAnswer, QuoteChange, QuoteSince,
};

use crate::json::{Json, Reader, quote};

/// The REST API's host.
pub(crate) const REST_HOST: &str = "api.kraken.com";
/// The WebSocket API's host.
pub(crate) const WS_HOST: &str = "ws.kraken.com";
/// The WebSocket v2 endpoint for public data.
pub(crate) const WS_URL: &str = "wss://ws.kraken.com/v2";
/// The list of every spot pair, with what the catalog reads from each.
pub(crate) const ASSET_PAIRS_URL: &str = "https://api.kraken.com/0/public/AssetPairs";

const NANOS_PER_SECOND: i64 = 1_000_000_000;

/// An interval Kraken serves bars in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interval {
    /// The value of the `interval` setting, such as `1h`.
    pub(crate) setting: &'static str,
    /// Its length in minutes, which both APIs take.
    pub(crate) minutes: u32,
}

impl Interval {
    /// Its length in nanoseconds.
    pub(crate) fn nanos(self) -> i64 {
        i64::from(self.minutes) * 60 * NANOS_PER_SECOND
    }

    /// The interval whose setting is `setting`.
    pub(crate) fn from_setting(setting: &str) -> Option<Self> {
        INTERVALS
            .iter()
            .copied()
            .find(|interval| interval.setting == setting)
    }
}

/// Every interval both APIs serve, shortest first.
pub(crate) const INTERVALS: [Interval; 9] = [
    Interval {
        setting: "1m",
        minutes: 1,
    },
    Interval {
        setting: "5m",
        minutes: 5,
    },
    Interval {
        setting: "15m",
        minutes: 15,
    },
    Interval {
        setting: "30m",
        minutes: 30,
    },
    Interval {
        setting: "1h",
        minutes: 60,
    },
    Interval {
        setting: "4h",
        minutes: 240,
    },
    Interval {
        setting: "1d",
        minutes: 1_440,
    },
    Interval {
        setting: "1w",
        minutes: 10_080,
    },
    Interval {
        setting: "15d",
        minutes: 21_600,
    },
];

/// The most bytes of a pair's name. Kraken's longest are about 14.
pub(crate) const MAX_PAIR_BYTES: usize = 32;

/// `text` as a pair's v2 name in upper case, such as `BTC/USD` from `btc/usd` or `xbt/usd`, or
/// `None` unless it is a base and a quote of `A-Z`, `0-9` and `.` joined by one `/`.
pub(crate) fn pair_name(text: &str) -> Option<String> {
    let pair = text.trim().to_ascii_uppercase();
    let (base, quote) = pair.split_once('/')?;
    let part = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'.')
    };
    if pair.len() <= MAX_PAIR_BYTES && part(base) && part(quote) {
        // Kraken's own pages and older tools use the v1 names, which the API refuses.
        v2_symbol(&pair)
    } else {
        None
    }
}

/// The OHLC request for `pair`, a [`pair_name`], in `interval`, with the bars after `since`
/// only, if given. The `/` is escaped, as a query value needs.
pub(crate) fn ohlc_url(pair: &str, interval: Interval, since: Option<Timestamp>) -> String {
    let pair = pair.replace('/', "%2F");
    let mut url = format!(
        "https://{REST_HOST}/0/public/OHLC?pair={pair}&interval={}",
        interval.minutes
    );
    if let Some(since) = since {
        // Writing to a String can't fail.
        let _written = write!(url, "&since={}", since.0.div_euclid(NANOS_PER_SECOND));
    }
    url
}

/// The `AssetPairs` request for `pair`, a [`pair_name`], alone.
pub(crate) fn terms_url(pair: &str) -> String {
    let pair = pair.replace('/', "%2F");
    format!("https://{REST_HOST}/0/public/AssetPairs?pair={pair}")
}

/// One bar, dated when its interval begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    pub(crate) time: Timestamp,
    pub(crate) open: f64,
    pub(crate) high: f64,
    pub(crate) low: f64,
    pub(crate) close: f64,
    /// In the base currency.
    pub(crate) volume: f64,
}

/// How many decimals Kraken writes a pair's numbers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Decimals {
    /// Of a price: `AssetPairs`' `pair_decimals`.
    pub(crate) price: u8,
    /// Of a volume: `AssetPairs`' `lot_decimals`.
    pub(crate) volume: u8,
}

/// What an OHLC answer holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ohlc {
    pub(crate) bars: Vec<Bar>,
    /// `None` if the answer has no bars, or writes its numbers other than as strings.
    pub(crate) decimals: Option<Decimals>,
}

/// Why Kraken's answer gave no bars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Asking again won't help, such as for a pair Kraken doesn't list.
    Permanent(String),
    /// Kraken is busy or down, or the answer was cut off: ask again later.
    Transient(String),
    /// Kraken says the requests come too fast: ask again, but not soon.
    Throttled(String),
}

impl Refusal {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Permanent(message) | Self::Transient(message) | Self::Throttled(message) => {
                message
            }
        }
    }
}

/// HTTP's status for too many requests.
const TOO_MANY_REQUESTS: u16 = 429;

/// The refusal an answer with HTTP status `status` and no usable body gives.
fn http_refusal(status: u16, message: String) -> Refusal {
    if status == TOO_MANY_REQUESTS {
        Refusal::Throttled(message)
    } else {
        Refusal::Transient(message)
    }
}

/// What Kraken's REST errors say about asking again. `EQuery` errors and invalid arguments are
/// about the request itself. A rate limit, a throttle or a temporary lockout passes, but only
/// with a longer wait. Anything else, such as `EService:Unavailable`, passes.
fn refusal_for(errors: &[&str]) -> Refusal {
    let message = errors.join("; ");
    let any = |prefixes: &[&str]| {
        errors
            .iter()
            .any(|error| prefixes.iter().any(|prefix| error.starts_with(prefix)))
    };
    if any(&["EQuery:", "EGeneral:Invalid arguments"]) {
        Refusal::Permanent(message)
    } else if any(&[
        "EAPI:Rate limit exceeded",
        "EService:Throttled",
        "EGeneral:Temporary lockout",
    ]) {
        Refusal::Throttled(message)
    } else {
        Refusal::Transient(message)
    }
}

/// The `result` of a REST answer with HTTP status `status`, or why there is none.
fn rest_result(status: u16, body: &[u8]) -> Result<Json, Refusal> {
    let text = std::str::from_utf8(body)
        .map_err(|_not_utf8| Refusal::Transient("Kraken's answer isn't UTF-8".into()))?;
    let Ok(document) = Json::parse(text) else {
        // A proxy's error page, or an answer cut off.
        return Err(http_refusal(
            status,
            format!("Kraken answered HTTP {status} with something other than JSON"),
        ));
    };
    let errors: Vec<&str> = document
        .get("error")
        .and_then(Json::items)
        .unwrap_or_default()
        .iter()
        .filter_map(Json::as_str)
        .collect();
    if !errors.is_empty() {
        return Err(refusal_for(&errors));
    }
    if !(200..300).contains(&status) {
        return Err(http_refusal(
            status,
            format!("Kraken answered HTTP {status}"),
        ));
    }
    document
        .get("result")
        .cloned()
        .ok_or_else(|| Refusal::Transient("Kraken's answer has no result".into()))
}

/// The bars of an OHLC answer, in Kraken's order, which is oldest first, and their decimals.
/// [`Bars`] puts each bar in its place whatever the order.
///
/// [`Bars`]: crate::bars::Bars
///
/// # Errors
///
/// What [`Refusal`] Kraken's errors or a malformed answer give.
pub(crate) fn parse_ohlc(status: u16, body: &[u8]) -> Result<Ohlc, Refusal> {
    let result = rest_result(status, body)?;
    let malformed = || Refusal::Transient("Kraken's OHLC answer is malformed".into());
    // The result holds the pair's bars under its name, and `last`.
    let rows = result
        .members()
        .unwrap_or_default()
        .iter()
        .find_map(|(name, value)| (name != "last").then_some(value))
        .and_then(Json::items)
        .ok_or_else(malformed)?;
    let bars = rows
        .iter()
        .map(|row| rest_bar(row).ok_or_else(malformed))
        .collect::<Result<_, _>>()?;
    Ok(Ohlc {
        bars,
        decimals: written_decimals(rows),
    })
}

/// The most decimals any close and any volume in `rows` is written with. Kraken pads all four
/// prices of a bar alike, so the close speaks for the others. It pads every bar alike too, and
/// taking the most keeps every digit if it ever stops.
fn written_decimals(rows: &[Json]) -> Option<Decimals> {
    let most = |column: usize| {
        rows.iter()
            .filter_map(|row| row.items()?.get(column)?.written_decimals())
            .max()
    };
    Some(Decimals {
        price: most(CLOSE)?,
        volume: most(VOLUME)?,
    })
}

/// Where a REST bar has its close and its volume, as [`rest_bar`] reads them.
const CLOSE: usize = 4;
const VOLUME: usize = 6;

/// `[time, open, high, low, close, vwap, volume, count]`, the time in seconds and the prices as
/// decimal strings.
fn rest_bar(row: &Json) -> Option<Bar> {
    let [time, open, high, low, close, _vwap, volume, _count] = row.items()? else {
        return None;
    };
    Some(Bar {
        time: Timestamp(time.as_i64()?.checked_mul(NANOS_PER_SECOND)?),
        open: open.as_decimal()?,
        high: high.as_decimal()?,
        low: low.as_decimal()?,
        close: close.as_decimal()?,
        volume: volume.as_decimal()?,
    })
}

/// The WebSocket message that subscribes to `pair`'s bars in `interval`. It asks for no
/// snapshot, since the OHLC request fetches the history.
pub(crate) fn subscribe_message(pair: &str, interval: Interval) -> String {
    format!(
        r#"{{"method":"subscribe","params":{{"channel":"ohlc","symbol":[{}],"interval":{},"snapshot":false}}}}"#,
        quote(pair),
        interval.minutes
    )
}

/// What a WebSocket message means to a source of `pair` in `interval`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Message {
    /// Bars of the pair and interval: the one forming, or one that closed.
    Bars(Vec<Bar>),
    /// Kraken took the subscription.
    Subscribed,
    /// Kraken refused the subscription.
    Refused(Refusal),
    /// Anything else, such as a heartbeat or the status channel.
    Other,
}

/// Reads one text message from the WebSocket.
///
/// # Errors
///
/// A message for the pair and interval that can't be read: not JSON, or a bar with a field
/// missing.
pub(crate) fn parse_message(text: &str, pair: &str, interval: Interval) -> Result<Message, String> {
    let message = Json::parse(text).map_err(|error| format!("a message isn't JSON: {error}"))?;
    if message.get("method").and_then(Json::as_str) == Some("subscribe") {
        return Ok(acknowledgement(&message, pair));
    }
    if message.get("channel").and_then(Json::as_str) != Some("ohlc") {
        return Ok(Message::Other);
    }
    let rows = message
        .get("data")
        .and_then(Json::items)
        .unwrap_or_default();
    let mut bars = Vec::new();
    for row in rows {
        let ours = row.get("symbol").and_then(Json::as_str) == Some(pair)
            && row.get("interval").and_then(Json::as_i64) == Some(i64::from(interval.minutes));
        if ours {
            bars.push(ws_bar(row).ok_or("a bar in an ohlc message is malformed")?);
        }
    }
    Ok(if bars.is_empty() {
        Message::Other
    } else {
        Message::Bars(bars)
    })
}

/// A subscribe acknowledgement. Kraken sends one per symbol, so one for another pair is none
/// of this source's business.
fn acknowledgement(message: &Json, pair: &str) -> Message {
    // A success names the symbol in its result, a refusal beside its error.
    let symbol = message
        .get("result")
        .and_then(|result| result.get("symbol"))
        .or_else(|| message.get("symbol"))
        .and_then(Json::as_str);
    if symbol.is_some_and(|symbol| symbol != pair) {
        return Message::Other;
    }
    if message.get("success").and_then(Json::as_bool) == Some(true) {
        return Message::Subscribed;
    }
    let error = message
        .get("error")
        .and_then(Json::as_str)
        .unwrap_or("Kraken refused the subscription");
    // "Currency pair not supported" can't change by asking again; anything else might.
    Message::Refused(if error.contains("not supported") {
        Refusal::Permanent(error.into())
    } else {
        Refusal::Transient(error.into())
    })
}

/// The WebSocket message that does `method`, `subscribe` or `unsubscribe`, for the tickers of
/// `pairs`.
pub(crate) fn ticker_message(method: &str, pairs: &[&String]) -> String {
    let pairs: Vec<String> = pairs.iter().map(|pair| quote(pair)).collect();
    format!(
        r#"{{"method":"{method}","params":{{"channel":"ticker","symbol":[{}]}}}}"#,
        pairs.join(",")
    )
}

/// What a WebSocket message means to the quotes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TickerMessage {
    /// What Kraken says about these pairs: their prices, or why there are none.
    Answers(Vec<(String, QuoteAnswer)>),
    /// Kraken took a pair's subscription.
    Subscribed,
    /// Kraken refused one pair, with its reason, which may pass.
    PairRefused { pair: String, message: String },
    /// Kraken refused a request as a whole, with its reason, such as for too many requests.
    Refused(String),
    /// Anything else, such as a heartbeat.
    Other,
}

/// Reads one text message from the WebSocket for the quotes.
///
/// # Errors
///
/// A message that isn't JSON, or a ticker with a field missing.
pub(crate) fn parse_ticker_message(text: &str) -> Result<TickerMessage, String> {
    let message = Json::parse(text).map_err(|error| format!("a message isn't JSON: {error}"))?;
    if message.get("method").is_some() {
        return Ok(ticker_acknowledgement(&message));
    }
    if message.get("channel").and_then(Json::as_str) != Some("ticker") {
        return Ok(TickerMessage::Other);
    }
    message
        .get("data")
        .and_then(Json::items)
        .unwrap_or_default()
        .iter()
        .map(|row| ticker(row).ok_or_else(|| "a ticker is malformed".to_owned()))
        .collect::<Result<_, _>>()
        .map(TickerMessage::Answers)
}

/// The answer to a request, which Kraken sends for each pair of it. A refused one names the pair it
/// is about.
fn ticker_acknowledgement(message: &Json) -> TickerMessage {
    if message.get("success").and_then(Json::as_bool) == Some(true) {
        return TickerMessage::Subscribed;
    }
    let mut error = message
        .get("error")
        .and_then(Json::as_str)
        .unwrap_or("no reason given")
        .to_owned();
    let Some(symbol) = message.get("symbol").and_then(Json::as_str) else {
        return TickerMessage::Refused(error);
    };
    let pair = symbol.to_owned();
    if error.contains("not supported") {
        TickerMessage::Answers(vec![(pair, QuoteAnswer::Unknown)])
    } else if ["Already subscribed", "Subscription Not Found"].contains(&error.as_str()) {
        // The pair is as the request to subscribe or unsubscribe wants it.
        TickerMessage::Other
    } else {
        error.truncate(error.floor_char_boundary(MAX_MESSAGE_BYTES));
        TickerMessage::PairRefused {
            pair,
            message: error,
        }
    }
}

/// The pair of a ticker and its quote.
fn ticker(row: &Json) -> Option<(String, QuoteAnswer)> {
    let symbol = row.get("symbol")?.as_str()?.to_owned();
    let last = row.get("last")?;
    let price = last.as_decimal()?;
    if price == 0.0 {
        let message = "no trade in 24 hours".to_owned();
        return Some((symbol, QuoteAnswer::Refused { message }));
    }
    let quote = Quote {
        price,
        decimals: number_decimals(last)?,
        change: row
            .get("change")
            .and_then(Json::as_decimal)
            .map(|amount| QuoteChange {
                amount,
                since: QuoteSince::DayBefore,
            }),
        // The ticker's `timestamp` is when it was sent, also without a trade.
        traded_at: None,
    };
    Some((symbol, QuoteAnswer::Quote(quote)))
}

/// How many decimals a number is written with, trailing zeros included: 1 for `49500.0`. Kraken's
/// ticker writes prices with all of a pair's decimals (the app's ADR 0006).
fn number_decimals(number: &Json) -> Option<u8> {
    let Json::Number(text) = number else {
        return None;
    };
    let plain;
    let text = if text.contains(['e', 'E']) {
        // Rust writes an `f64` without an exponent.
        plain = number.as_decimal()?.to_string();
        &plain
    } else {
        text
    };
    let decimals = text.split_once('.').map_or(0, |(_, after)| after.len());
    Some(u8::try_from(decimals).map_or(MAX_DECIMALS, |decimals| decimals.min(MAX_DECIMALS)))
}

fn ws_bar(row: &Json) -> Option<Bar> {
    let field = |name| row.get(name).and_then(Json::as_decimal);
    Some(Bar {
        time: rfc3339(row.get("interval_begin")?.as_str()?)?,
        open: field("open")?,
        high: field("high")?,
        low: field("low")?,
        close: field("close")?,
        volume: field("volume")?,
    })
}

/// A UTC time as Kraken writes it, `2026-12-13T19:59:00.000000000Z`, with any number of
/// fraction digits up to nine, or none.
pub(crate) fn rfc3339(text: &str) -> Option<Timestamp> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date_parts = date.splitn(3, '-');
    let year: i64 = number(date_parts.next()?, 4)?;
    let month: u32 = number(date_parts.next()?, 2)?;
    let day: u32 = number(date_parts.next()?, 2)?;
    let (clock, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut clock_parts = clock.splitn(3, ':');
    let hour: i64 = number(clock_parts.next()?, 2)?;
    let minute: i64 = number(clock_parts.next()?, 2)?;
    let second: i64 = number(clock_parts.next()?, 2)?;
    let valid = (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
        && fraction.len() <= 9
        && fraction.bytes().all(|byte| byte.is_ascii_digit());
    if !valid {
        return None;
    }
    let nanos: i64 = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<9}").parse().ok()?
    };
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    Some(Timestamp(
        seconds.checked_mul(NANOS_PER_SECOND)?.checked_add(nanos)?,
    ))
}

/// `text` as a number of exactly `digits` ASCII digits.
fn number<T: core::str::FromStr>(text: &str, digits: usize) -> Option<T> {
    (text.len() == digits && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to the date, by Howard Hinnant's `days_from_civil`.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// What Kraken takes in an order for a pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Terms {
    /// The smallest order, in the base currency: `ordermin`.
    pub(crate) min_size: f64,
    /// The smallest order's value, in the quote currency: `costmin`. A pair may have none.
    pub(crate) min_value: Option<f64>,
    /// The step of a size, from `lot_decimals`.
    pub(crate) size_step: f64,
    /// The step of a price: `tick_size`, or from `pair_decimals` for a pair that has no such field.
    pub(crate) price_step: f64,
}

/// The terms in an `AssetPairs` answer about `pair`, a [`pair_name`].
///
/// A broker's account keeps them for good, so an answer that is odd in any way gives none.
///
/// # Errors
///
/// What [`Refusal`] Kraken's errors give, a malformed answer or one about another pair.
pub(crate) fn parse_terms(status: u16, body: &[u8], pair: &str) -> Result<Terms, Refusal> {
    let result = rest_result(status, body)?;
    let odd = |what: &str| Refusal::Transient(format!("Kraken's answer about {pair} {what}"));
    let [(_key, about)] = result.members().unwrap_or_default() else {
        return Err(odd("isn't about one pair"));
    };
    let v1 = about.get("wsname").and_then(Json::as_str);
    if v1.and_then(pair_name).as_deref() != Some(pair) {
        return Err(odd(&format!("is about {v1:?}")));
    }
    terms(about).ok_or_else(|| odd("is malformed"))
}

fn terms(pair: &Json) -> Option<Terms> {
    let number = |name| {
        let number = pair.get(name)?.as_decimal()?;
        (number > 0.0).then_some(number)
    };
    let step = |decimals| decimal_step(pair.get(decimals)?.as_i64()?);
    Some(Terms {
        min_size: number("ordermin")?,
        min_value: number("costmin"),
        size_step: step("lot_decimals")?,
        price_step: match pair.get("tick_size") {
            Some(_) => number("tick_size")?,
            None => step("pair_decimals")?,
        },
    })
}

/// The `f64` nearest to the last of `decimals` decimals, 0.01 for 2. `None` past 18, which no pair has.
fn decimal_step(decimals: i64) -> Option<f64> {
    if !(0..=18).contains(&decimals) {
        return None;
    }
    // Powers of ten are exact up to 22, and a division rounds to the nearest.
    let powers = (0..decimals).fold(1.0, |power, _| power * 10.0);
    Some(1.0 / powers)
}

/// A spot pair the catalog lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    /// Its v2 name, such as `BTC/USD`, which the source takes.
    pub(crate) symbol: String,
    /// The v1 name `AssetPairs` gives, such as `XBT/USD`, which a search finds it by too.
    pub(crate) v1: String,
}

/// The spot pairs of an `AssetPairs` answer, sorted by v2 name, each once.
///
/// The answer is about 650 KiB, so this reads only each pair's `wsname` and passes over the
/// rest without keeping it ([`Reader`]).
///
/// # Errors
///
/// What [`Refusal`] Kraken's errors or a malformed answer give.
pub(crate) fn parse_asset_pairs(status: u16, body: &[u8]) -> Result<Vec<Pair>, Refusal> {
    let text = std::str::from_utf8(body)
        .map_err(|_not_utf8| Refusal::Transient("Kraken's answer isn't UTF-8".into()))?;
    let mut errors = Vec::new();
    let mut pairs = Vec::new();
    let mut reader = Reader::new(text);
    let read = reader
        .members(|reader, name| match name {
            "error" => {
                let value = reader.value()?;
                errors.extend(
                    value
                        .items()
                        .unwrap_or_default()
                        .iter()
                        .filter_map(Json::as_str)
                        .map(str::to_owned),
                );
                Ok(())
            }
            "result" => reader.members(|reader, _key| {
                let mut v1 = None;
                reader.members(|reader, field| {
                    if field == "wsname" {
                        v1 = reader.value()?.as_str().map(str::to_owned);
                        Ok(())
                    } else {
                        reader.skip()
                    }
                })?;
                pairs.extend(v1.and_then(|v1| {
                    let symbol = pair_name(&v2_symbol(&v1)?)?;
                    Some(Pair { symbol, v1 })
                }));
                Ok(())
            }),
            _ => reader.skip(),
        })
        .and_then(|()| reader.finish());
    if !errors.is_empty() {
        let errors: Vec<&str> = errors.iter().map(String::as_str).collect();
        return Err(refusal_for(&errors));
    }
    if read.is_err() {
        return Err(http_refusal(
            status,
            format!("Kraken answered HTTP {status} with something other than its pair list"),
        ));
    }
    if !(200..300).contains(&status) {
        return Err(http_refusal(
            status,
            format!("Kraken answered HTTP {status}"),
        ));
    }
    pairs.sort_unstable_by(|a, b| a.symbol.cmp(&b.symbol));
    pairs.dedup_by(|a, b| a.symbol == b.symbol);
    Ok(pairs)
}

/// The v2 name of a pair from its v1 name: WebSocket v2 says `BTC` for `XBT` and `DOGE` for
/// `XDG`, and keeps every other asset's name.
pub(crate) fn v2_symbol(v1: &str) -> Option<String> {
    let rename = |asset: &str| match asset {
        "XBT" => "BTC".to_owned(),
        "XDG" => "DOGE".to_owned(),
        other => other.to_owned(),
    };
    let (base, quote) = v1.split_once('/')?;
    Some(format!("{}/{}", rename(base), rename(quote)))
}

#[cfg(test)]
mod tests;
