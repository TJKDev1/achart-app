//! Whether a broker gets live prices, and since when it doesn't (#199, "While no price comes").
//!
//! It is about the broker's own source and not the chart's, whose connection is another one. An order
//! at the market that is sent while no price comes waits, and fills at the first price afterwards,
//! which can be far from what the user saw.
//!
//! # What counts as a new price
//!
//! A source says that it is connected before it asks for its history, so the first bars after that may
//! be old ones. Nothing in them says so. So a price is new only if the last bar changed, and the first
//! such change after the source connected never counts. With a source whose history has nothing new,
//! that takes one trade longer than it has to. It never calls a price live that isn't. A source that
//! says itself when its prices are live could do better (#235).

use achart_core::{ColumnValues, Dataset, Timestamp};

const SECOND: i64 = 1_000_000_000;
/// How long a market may be without a new price that still counts as a live one. A quiet market isn't a
/// lost connection, which the source notices by itself. But nobody has seen the price that an order
/// would wait for.
const QUIET_FOR: i64 = 15 * 60 * SECOND;

/// The last bar of a source: its time and its numbers, as their bits, so one that isn't known is the
/// same each time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LastBar([u64; 6]);

impl LastBar {
    /// The one of `bars`, if there is any.
    pub(crate) fn of(bars: &Dataset) -> Option<Self> {
        let row = bars.row_count().checked_sub(1)?;
        let bits = |name| match &bars.column(name)?.values {
            ColumnValues::Timestamp(times) => times.get(row).map(|time| time.0.cast_unsigned()),
            ColumnValues::F64(numbers) => numbers.get(row).map(|number| number.to_bits()),
            ColumnValues::I64(_) | ColumnValues::Bool(_) | ColumnValues::Str(_) => None,
        };
        let names = ["time", "open", "high", "low", "close", "volume"];
        Some(Self(names.map(|name| bits(name).unwrap_or_default())))
    }
}

/// The prices of one source, as the app saw them come. `B` is its last bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LivePrice<B> {
    bar: Option<B>,
    is_connected: bool,
    /// Whether the next change of the bar may only be the source's history.
    awaits_history: bool,
    /// When a price came last.
    last: Option<Timestamp>,
    /// Whether one came since the source last connected.
    is_since_connected: bool,
}

impl<B> Default for LivePrice<B> {
    fn default() -> Self {
        Self {
            bar: None,
            is_connected: false,
            awaits_history: true,
            last: None,
            is_since_connected: false,
        }
    }
}

impl<B: PartialEq> LivePrice<B> {
    /// Notes that `bar` was the source's last at `now`, or that it has none, and whether it says that it
    /// is connected. One that says nothing, or whose plugin stopped, isn't.
    pub(crate) fn see(&mut self, bar: Option<B>, is_connected: bool, now: Timestamp) {
        if bar.is_none() || is_connected != self.is_connected {
            self.awaits_history = true;
            self.is_since_connected = false;
        }
        self.is_connected = is_connected;
        let has_changed = bar.is_some() && bar != self.bar;
        self.bar = bar;
        if has_changed && !std::mem::take(&mut self.awaits_history) {
            self.last = Some(now);
            self.is_since_connected = is_connected;
        }
    }

    /// Whether the last price counts as a live one at `now`.
    pub(crate) fn is_live(&self, now: Timestamp) -> bool {
        let is_recent = self.last.is_some_and(|last| since(last, now) < QUIET_FOR);
        self.is_since_connected && is_recent
    }

    /// How old the last price is at `now`, in words, or nothing before the first.
    pub(crate) fn age(&self, now: Timestamp) -> String {
        self.last.map_or_else(String::new, |last| {
            let seconds = since(last, now) / SECOND;
            let (minutes, hours, days) = (seconds / 60, seconds / 3_600, seconds / 86_400);
            match (days, hours) {
                (0, 0) => format!("Last {minutes}:{:02} ago", seconds % 60),
                (0, _) => format!("Last {hours} h ago"),
                _ => format!("Last {days} d ago"),
            }
        })
    }
}

/// The time from `last` to `now`, or none if the clock was set back since.
fn since(last: Timestamp, now: Timestamp) -> i64 {
    now.0.saturating_sub(last.0).max(0)
}

#[cfg(test)]
mod tests {
    use achart_core::Column;

    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp(1_000 * SECOND + seconds * SECOND)
    }

    /// The last bar of rows with these closes, an hour apart.
    fn last_bar(closes: &[f64], volume: f64) -> Option<LastBar> {
        let times = (0..).map(|hour| Timestamp(hour * 3_600 * SECOND));
        let times = times.take(closes.len()).collect();
        let mut columns = vec![Column::new("time", ColumnValues::Timestamp(times))];
        columns.extend(["open", "high", "low", "close", "volume"].map(|name| {
            let numbers = match name {
                "close" => closes.to_vec(),
                "volume" => vec![volume; closes.len()],
                _ => vec![1.0; closes.len()],
            };
            Column::new(name, ColumnValues::F64(numbers))
        }));
        LastBar::of(&Dataset::new(columns, Some("time")).unwrap())
    }

    #[test]
    fn only_the_last_bar_tells_of_a_new_price() {
        assert_eq!(last_bar(&[], 1.0), None);
        let bar = last_bar(&[1.0, 2.0], 5.0);
        assert!(bar.is_some());
        assert_eq!(bar, last_bar(&[3.0, 2.0], 5.0), "an older one changed");
        for other in [
            last_bar(&[1.0, 2.5], 5.0),
            last_bar(&[1.0, 2.0], 6.0),
            last_bar(&[1.0, 2.0, 2.0], 5.0),
        ] {
            assert_ne!(bar, other);
        }
        // Some sources don't know the volume.
        let unknown = last_bar(&[1.0], f64::NAN);
        assert_eq!(unknown, last_bar(&[1.0], f64::NAN));
    }

    /// A source with the bar 1 as its history and 2 as its first price, which is live.
    fn live() -> LivePrice<i32> {
        let mut price = LivePrice::default();
        price.see(None, true, at(-2));
        price.see(Some(1), true, at(-1));
        assert!(!price.is_live(at(-1)), "it may be the history");
        price.see(Some(2), true, at(0));
        assert!(price.is_live(at(0)));
        price
    }

    #[test]
    fn a_price_is_live_from_the_second_change_on_since_the_source_connected() {
        let mut price = live();
        // The same bar is no new price, and a price stays live without one for a while.
        price.see(Some(2), true, at(60));
        assert!(price.is_live(at(60)));

        price.see(Some(2), false, at(61));
        assert!(!price.is_live(at(61)), "the connection is lost");
        price.see(Some(2), true, at(90));
        assert!(!price.is_live(at(90)), "back, and no price yet");
        price.see(Some(3), true, at(95));
        assert!(!price.is_live(at(95)), "what it missed");
        assert_eq!(price.age(at(95)), "Last 1:35 ago");
        price.see(Some(4), true, at(130));
        assert!(price.is_live(at(130)));
    }

    #[test]
    fn a_source_that_comes_back_with_its_history_at_once_has_no_live_price_yet() {
        let mut price = live();
        price.see(Some(2), false, at(1));
        price.see(Some(3), true, at(2));
        assert!(!price.is_live(at(2)));
        price.see(Some(4), true, at(3));
        assert!(price.is_live(at(3)));
        // Nor one that starts over, whose bars are gone for a step.
        price.see(None, true, at(4));
        assert!(!price.is_live(at(4)));
        price.see(Some(4), true, at(5));
        assert!(!price.is_live(at(5)));
        price.see(Some(5), true, at(6));
        assert!(price.is_live(at(6)));
    }

    #[test]
    fn a_price_from_a_source_that_says_nothing_of_its_connection_is_not_live() {
        let mut price = LivePrice::default();
        price.see(Some(1), false, at(0));
        assert_eq!(price.age(at(0)), "", "it may be from long ago");
        price.see(Some(2), false, at(1));
        assert!(!price.is_live(at(1)));
        assert_eq!(price.age(at(1)), "Last 0:00 ago");
        // It says so later, and starts to count then.
        price.see(Some(3), true, at(2));
        assert!(!price.is_live(at(2)));
        price.see(Some(4), true, at(3));
        assert!(price.is_live(at(3)));
    }

    #[test]
    fn a_market_may_be_quiet_for_less_than_15_minutes() {
        let mut price = live();
        for (minutes, is_live) in [(14, true), (15, false), (16, false)] {
            price.see(Some(2), true, at(minutes * 60));
            assert_eq!(price.is_live(at(minutes * 60)), is_live, "{minutes}");
        }
        assert!(price.is_live(at(15 * 60 - 1)));
        // The next trade is news, without a new connection.
        price.see(Some(3), true, at(20 * 60));
        assert!(price.is_live(at(20 * 60)));
        // The clock was set back.
        assert!(price.is_live(at(0)));
    }

    #[test]
    fn the_age_of_a_price_is_said_in_a_few_words() {
        assert_eq!(LivePrice::<i32>::default().age(at(0)), "");
        let price = live();
        for (seconds, words) in [
            (-5, "Last 0:00 ago"),
            (42, "Last 0:42 ago"),
            (754, "Last 12:34 ago"),
            (3_599, "Last 59:59 ago"),
            (3_600, "Last 1 h ago"),
            (86_399, "Last 23 h ago"),
            (86_400, "Last 1 d ago"),
            (200_000, "Last 2 d ago"),
        ] {
            assert_eq!(price.age(at(seconds)), words);
        }
    }
}
