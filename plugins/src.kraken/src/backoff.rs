//! When to try a connection or a request again after it failed.
//!
//! The wait doubles from one second after each failure in a row, up to a minute, and a random
//! share of up to a quarter comes off it, so many charts that lost Kraken together don't come
//! back in step. Kraken's WebSocket guide asks for at most about 150 connection attempts per IP
//! in 10 minutes, and for 5 seconds between attempts after maintenance. A source makes at most
//! 20 attempts in its first 10 minutes of failing, and waits at least 5 seconds after Kraken
//! closes the connection itself.
//!
//! The source reads the wall clock only through [`Context::now`](achart_sdk::core::Context),
//! and the jitter from the graph's random numbers, so a backoff never blocks: the source tries
//! again at its first update at or after the time this gives.

use achart_sdk::core::{Rng, Timestamp};

const SECOND: i64 = 1_000_000_000;
/// The wait after the first failure.
pub(crate) const FIRST_WAIT: i64 = SECOND;
/// The longest wait.
pub(crate) const MAX_WAIT: i64 = 60 * SECOND;
/// The shortest wait after Kraken closed the connection, as after maintenance.
pub(crate) const AFTER_CLOSE: i64 = 5 * SECOND;
/// The shortest wait after Kraken said the requests come too fast.
pub(crate) const AFTER_THROTTLE: i64 = 5 * SECOND;
/// How long a subscription must hold before the next failure counts as a first one again.
/// Kraken can take a subscription and drop the connection at once, over and over; resetting
/// the wait at each subscription would then try about once a second, past the 150 attempts in
/// 10 minutes that Cloudflare bans an IP for.
pub(crate) const HELD: i64 = 60 * SECOND;

/// The longest a new source waits before its first connection. Many can start in one step, as
/// when a workspace opens or the watchlist shows, and this spreads their connections out.
pub(crate) const MAX_START_WAIT: i64 = 2 * SECOND;

/// Failures in a row, and when to try again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Backoff {
    failures: u32,
    retry_at: Option<Timestamp>,
}

impl Backoff {
    /// Waits a random share of [`MAX_START_WAIT`] from `now` before the first try.
    pub(crate) fn starts(&mut self, now: Timestamp, rng: &mut Rng) {
        let wait = i64::try_from(rng.next_u64() % (MAX_START_WAIT.unsigned_abs() + 1)).unwrap_or(0);
        self.retry_at = Some(Timestamp(now.0.saturating_add(wait)));
    }

    /// Whether a try may start at `now`.
    pub(crate) fn ready(&self, now: Timestamp) -> bool {
        self.retry_at.is_none_or(|at| now >= at)
    }

    /// Notes a failure at `now`: the next try waits the doubled wait less a random share of up
    /// to a quarter of it, and at least `at_least`.
    pub(crate) fn failed(&mut self, now: Timestamp, rng: &mut Rng, at_least: i64) {
        let wait = wait(self.failures);
        // The first wait is a second, so a quarter of any wait is at least 250 ms, never 0.
        let off = i64::try_from(rng.next_u64() % (wait / 4).unsigned_abs()).unwrap_or(0);
        let wait = (wait - off).max(at_least);
        self.retry_at = Some(Timestamp(now.0.saturating_add(wait)));
        self.failures = self.failures.saturating_add(1);
    }

    /// Notes a success: the next failure waits the first wait again.
    pub(crate) fn succeeded(&mut self) {
        *self = Self::default();
    }

    /// When the next try may start, if a failure set one.
    #[cfg(test)]
    pub(crate) fn retry_at(&self) -> Option<Timestamp> {
        self.retry_at
    }
}

/// The wait after `failures` failures before this one: one second, doubled each time, at most
/// a minute.
pub(crate) fn wait(failures: u32) -> i64 {
    1_i64
        .checked_shl(failures)
        .and_then(|factor| FIRST_WAIT.checked_mul(factor))
        .map_or(MAX_WAIT, |wait| wait.min(MAX_WAIT))
}

#[cfg(test)]
mod tests;
