//! Whether a broker gets live prices, and since when it doesn't (#199, "While no price comes").
//!
//! It is about the broker's own source and not the chart's, whose connection is another one. An order
//! at the market that is sent while no price comes waits, and fills at the first price afterwards,
//! which can be far from what the user saw.

use achart_core::Timestamp;

const SECOND: i64 = 1_000_000_000;
/// How long a market may be without a new price that still counts as a live one. A quiet market isn't a
/// lost connection, which the source notices by itself. But nobody has seen the price that an order
/// would wait for.
const QUIET_FOR: i64 = 15 * 60 * SECOND;

/// The prices of one source, as the app saw them come. `V` tells one state of its bars from another.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LivePrice<V> {
    bars: Option<V>,
    /// When a price came last.
    last: Option<Timestamp>,
    /// Whether one came since the source last connected.
    is_since_connected: bool,
}

impl<V> Default for LivePrice<V> {
    fn default() -> Self {
        Self {
            bars: None,
            last: None,
            is_since_connected: false,
        }
    }
}

impl<V: PartialEq> LivePrice<V> {
    /// Notes that the source had `bars` at `now`, or none yet, and whether it says that it is
    /// connected. One that says nothing, or whose plugin stopped, isn't.
    pub(crate) fn see(&mut self, bars: Option<V>, is_connected: bool, now: Timestamp) {
        let is_new = bars.is_some() && bars != self.bars;
        if is_new {
            self.last = Some(now);
        }
        self.bars = bars;
        self.is_since_connected = is_connected && (is_new || self.is_since_connected);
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
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp(1_000 * SECOND + seconds * SECOND)
    }

    #[test]
    fn a_price_is_live_once_one_came_since_the_source_connected() {
        let mut price = LivePrice::default();
        assert!(!price.is_live(at(0)));
        // Connected without a price, as after the start.
        price.see(None, true, at(0));
        assert!(!price.is_live(at(0)));
        price.see(Some(1), true, at(1));
        assert!(price.is_live(at(1)));
        // The same bars are no new price, and a price stays live without one for a while.
        price.see(Some(1), true, at(60));
        assert!(price.is_live(at(60)));

        price.see(Some(1), false, at(61));
        assert!(!price.is_live(at(61)), "the connection is lost");
        price.see(Some(1), true, at(90));
        assert!(!price.is_live(at(90)), "back, and no price yet");
        price.see(Some(2), true, at(130));
        assert!(price.is_live(at(130)));
    }

    #[test]
    fn a_price_from_a_source_that_says_nothing_of_its_connection_is_not_live() {
        let mut price = LivePrice::default();
        price.see(Some(1), false, at(0));
        assert!(!price.is_live(at(0)));
        assert_eq!(price.age(at(0)), "Last 0:00 ago");
        // It says so later, and the next price counts.
        price.see(Some(1), true, at(1));
        assert!(!price.is_live(at(1)));
        price.see(Some(2), true, at(2));
        assert!(price.is_live(at(2)));
    }

    #[test]
    fn a_market_may_be_quiet_for_less_than_15_minutes() {
        let mut price = LivePrice::default();
        price.see(Some(1), true, at(0));
        for (minutes, is_live) in [(14, true), (15, false), (16, false)] {
            price.see(Some(1), true, at(minutes * 60));
            assert_eq!(price.is_live(at(minutes * 60)), is_live, "{minutes}");
        }
        assert!(price.is_live(at(15 * 60 - 1)));
        // The next trade is news, without a new connection.
        price.see(Some(2), true, at(20 * 60));
        assert!(price.is_live(at(20 * 60)));
        // The clock was set back.
        assert!(price.is_live(at(0)));
    }

    #[test]
    fn the_age_of_a_price_is_said_in_a_few_words() {
        let mut price = LivePrice::default();
        assert_eq!(price.age(at(0)), "");
        price.see(Some(1), true, at(0));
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
