//! What the app tells a panel of the broker's market, which no output of the broker says.
//!
//! The data named [`MARKET`] is UTF-8 text with a line for each thing, whose fields have a tab
//! between them. The first field says what it is:
//!
//! - `symbol`, then the market's symbol, its base currency and its quote currency. Without this line
//!   there is no broker;
//! - `since`, then a time in nanoseconds: that of the step in which the app connected this market of
//!   this account to the panel, as `before_step` has it. With several steps it is the last one's;
//! - `key-needed`, if the broker has no key yet, so nothing is known of its account;
//! - `unreadable`, if the broker can't read its saved account;
//! - `in-use`, if another window or another running copy of the app has it;
//! - `loading`, while the broker is still reading it, and then `long` once that takes longer than about
//!   half a second. A panel has no clock, so the app keeps the time;
//! - `connected`, if the source of the prices is;
//! - `offset`, then a time in seconds since 1970 and what the user's time zone adds to UTC from then
//!   on, in seconds. The first also holds before its time;
//! - `unknown`, then an order whose outcome nobody knows: its time in nanoseconds, its id, its size,
//!   below 0 for a sale, its limit and its stop, each empty without one, and `strategy` if a strategy
//!   placed it, and not the user. It is the broker's order of the same name, if that still lists it,
//!   also if what has no answer is a cancel or a change by hand of a strategy's order.
//!
//! A reader skips lines it doesn't know, and fields after those it does.
//!
//! The rows of an account and the names of it reach a panel on two ways, and either may come first. The
//! engine starts a node over when one of its inputs is connected anew, at once and with nothing in the
//! inputs that the new broker hasn't filled yet. So rows from a start before `since` are those of
//! another account or market, and after it some may still be missing. In both cases [`Broker::with`]
//! says that this one still loads. Without the line it does so for ever. The time of a step never goes
//! back while the app runs, also if the computer's clock is set back (engine `step_time`).

use achart_sdk::core::Timestamp;
use achart_sdk::panel::AppData;
use achart_sdk::view::{OffsetChange, ZoneOffsets};

use crate::books::{Books, Name, Order, Prices};

/// The name of the data, which ends in the version of its layout.
pub const MARKET: &str = "positions.market.1";

const NANOS_PER_SECOND: i64 = 1_000_000_000;

/// The market of the account's broker.
#[derive(Clone, Debug, PartialEq)]
pub struct Market {
    /// Its name, as in `BTC/USD`.
    pub symbol: String,
    /// The currency that is traded.
    pub base: String,
    /// The currency that pays for it.
    pub quote: String,
    /// From when on a panel's rows are those of this market of this account.
    pub since: Option<Timestamp>,
    /// Whether the price is a live one.
    pub is_connected: bool,
    /// The user's time zone.
    pub zone: ZoneOffsets,
    /// The orders whose outcome nobody knows.
    pub unknown: Vec<Order>,
}

/// Whether there is an account to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Broker {
    /// The app hasn't said yet, or the broker has only begun to read its account.
    #[default]
    Unknown,
    /// There is none.
    Missing,
    /// It has no key yet.
    KeyNeeded,
    /// Reading the account takes long enough to say so.
    Loading,
    /// The account can't be read.
    Unreadable,
    /// Another window or another running copy of the app has it.
    InUse,
    /// Its account is read.
    Ready(Market),
}

impl Broker {
    /// The same, or one that loads while `books` are those of another account or another market, or
    /// don't say yet what [the account needs](Books::are_told).
    #[must_use]
    pub fn with(&self, books: &Books) -> &Self {
        match self {
            Self::Ready(market) if books.are_told() && books.is_since(market.since) => self,
            Self::Ready(_) => &Self::Loading,
            Self::Unknown
            | Self::Missing
            | Self::KeyNeeded
            | Self::Loading
            | Self::Unreadable
            | Self::InUse => self,
        }
    }
}

/// The broker in `data`, or `None` if the data is for another panel.
///
/// # Errors
///
/// If the data isn't text, or its time zone can't be.
pub fn read(data: &AppData) -> Result<Option<Broker>, String> {
    if data.name != MARKET {
        return Ok(None);
    }
    let text = std::str::from_utf8(&data.data).map_err(|error| error.to_string())?;
    read_lines(text).map(Some)
}

/// The broker that the lines of `text` tell of, for a panel whose data says more than that.
///
/// # Errors
///
/// If the time zone in it can't be.
pub fn read_lines(text: &str) -> Result<Broker, String> {
    let mut names = None;
    let mut since = None;
    let mut is_connected = false;
    // Why nothing is known of the account.
    let mut nothing = None;
    let mut offsets = Vec::new();
    let mut unknown = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        match fields.next() {
            Some("symbol") => names = Some([(); 3].map(|()| fields.next().unwrap_or_default())),
            Some("since") => since = fields.next().and_then(|time| time.parse().ok()),
            Some("key-needed") => nothing = Some(Broker::KeyNeeded),
            Some("unreadable") => nothing = Some(Broker::Unreadable),
            Some("in-use") => nothing = Some(Broker::InUse),
            Some("loading") if fields.next() == Some("long") => nothing = Some(Broker::Loading),
            Some("loading") => nothing = Some(Broker::Unknown),
            Some("connected") => is_connected = true,
            Some("offset") => offsets.extend(read_offset(fields)),
            Some("unknown") => unknown.extend(read_unknown(fields)),
            _ => {}
        }
    }
    let Some([symbol, base, quote]) = names else {
        return Ok(Broker::Missing);
    };
    if let Some(nothing) = nothing {
        return Ok(nothing);
    }
    let first = offsets.first().map_or(0, |first| first.offset_seconds);
    let changes = offsets.into_iter().skip(1).collect();
    let zone = ZoneOffsets::new(first, changes).map_err(|error| error.to_string())?;
    Ok(Broker::Ready(Market {
        symbol: symbol.to_owned(),
        base: base.to_owned(),
        quote: quote.to_owned(),
        since: since.map(Timestamp),
        is_connected,
        zone,
        unknown,
    }))
}

fn read_offset<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<OffsetChange> {
    let seconds: i64 = fields.next()?.parse().ok()?;
    Some(OffsetChange {
        at: Timestamp(seconds.saturating_mul(NANOS_PER_SECOND)),
        offset_seconds: fields.next()?.parse().ok()?,
    })
}

fn read_unknown<'a>(mut fields: impl Iterator<Item = &'a str>) -> Option<Order> {
    let time = fields.next()?.parse().ok()?;
    let id = Some(fields.next()?.parse().ok()?);
    let mut number = || {
        let number: f64 = fields.next()?.parse().ok()?;
        number.is_finite().then_some(number)
    };
    let remaining = Some(number()?);
    let prices = Prices {
        limit: number(),
        stop: number(),
    };
    let name = Name {
        by_strategy: Some(fields.next() == Some("strategy")),
        time,
        id,
    };
    Some(Order {
        name,
        remaining,
        prices: Some(prices),
        ..Order::default()
    })
}
