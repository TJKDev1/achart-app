//! The quotes: many pairs' last prices and 24-hour changes over one WebSocket, for the app's
//! watchlist (engine ADR 0102).
//!
//! The host runs [`KrakenQuotes`] outside the graph while the app shows entries of the catalog, and
//! gives it the whole set each time it changes. It subscribes to the `ticker` channel for each pair
//! in the set and unsubscribes from those that left it. Kraken answers each pair by itself, sends
//! its price at once, and again whenever it trades.
//!
//! [`Feed`] decides what to send and what to report and calls no host, so the tests run it without a
//! network. When the connection ends, or goes 30 seconds without the heartbeat Kraken sends every
//! second, it connects again after a backoff ([`Backoff`]) and subscribes to the whole set.
//! Until then the host keeps the last prices, and the connection's state says they're old.
//!
//! A pair Kraken doesn't have stays unknown. One it refuses for another reason, such as a market
//! under maintenance, is asked for again a minute later.

use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::Settings;
use achart_sdk::core::{
    Change, Context, Input, Licence, LicenceRule, Node, NodeError, Rng, Schema, Timestamp,
};
use achart_sdk::host::net::{self, Connection};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError, LogLevel, SocketEvent, log};
use achart_sdk::quotes::{self, EntryAnswer, QuoteAnswer, QuotedEntries};

use crate::backoff::{AFTER_CLOSE, Backoff, HELD};
use crate::connection::ConnectionReport;
use crate::kraken::{
    TickerMessage, WS_HOST, WS_URL, pair_name, parse_ticker_message, ticker_message,
};
use crate::source::denied;

/// What Kraken's terms allow with the prices: the user's own display, and no passing on.
const LICENCE: Licence = Licence {
    export: LicenceRule::Allowed,
    redistribute: LicenceRule::Forbidden,
};
/// How long the connection may bring nothing before it counts as lost, as after the computer slept.
const SILENT_FOR: i64 = 30_000_000_000;
/// How many pairs one message asks for.
const PAIRS_PER_MESSAGE: usize = 100;
/// How long after Kraken refused a pair it is asked for again.
const REFUSED_FOR: i64 = 60_000_000_000;
/// How many events one update reads. Thousands can wait after the computer was busy, and reading
/// them all would use up the fuel of an update, which ends the instance. The host updates the
/// instance at least once a second, so the rest follows soon.
const EVENTS_PER_UPDATE: usize = 500;

/// The node that quotes the catalog's entries.
#[derive(Debug)]
pub(crate) struct KrakenQuotes {
    /// The entries the app shows. `None` natively, where there's no host.
    entries: Option<QuotedEntries>,
    connection: Option<Connection>,
    feed: Feed,
    report: ConnectionReport,
}

/// The quotes instance. It quotes any pair whatever the settings, so it reads none.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's quotes functions return a Result"
)]
pub(crate) fn kraken_quotes(_settings: &Settings) -> Result<KrakenQuotes, String> {
    Ok(KrakenQuotes {
        entries: quotes::entries().ok(),
        connection: None,
        feed: Feed::default(),
        report: ConnectionReport::default(),
    })
}

impl KrakenQuotes {
    /// Reads what the connection brought, and drops it if it ended or fell silent.
    fn read(&mut self, now: Timestamp, rng: &mut Rng) -> Result<(), NodeError> {
        for _ in 0..EVENTS_PER_UPDATE {
            let Some(connection) = &mut self.connection else {
                return Ok(());
            };
            match connection.next_event() {
                Some(event) => {
                    if let Heard::Ended { wait_at_least } = self.feed.hear(event, now)? {
                        self.lose(now, rng, wait_at_least);
                    }
                }
                None if self.feed.is_silent(now) => self.lose(now, rng, 0),
                None => return Ok(()),
            }
        }
        Ok(())
    }

    /// Connects if there's no connection and the backoff allows.
    fn connect(&mut self, now: Timestamp, rng: &mut Rng) -> Result<(), NodeError> {
        if self.connection.is_some() || !self.feed.backoff.ready(now) {
            return Ok(());
        }
        match net::connect(WS_URL, &[]) {
            Ok(connection) => {
                self.connection = Some(connection);
                self.feed.heard_at = Some(now);
            }
            Err(error) => {
                refuse_if_denied(&error)?;
                self.lose(now, rng, 0);
            }
        }
        Ok(())
    }

    /// Asks Kraken for the pairs that came into the set, and to stop those that left it.
    fn send(&mut self, now: Timestamp, rng: &mut Rng) {
        let Some(connection) = &mut self.connection else {
            return;
        };
        for message in self.feed.requests(now) {
            if let Err(error) = connection.send_text(&message) {
                log(
                    LogLevel::Warn,
                    &format!("couldn't subscribe: {}", error.message),
                );
                self.lose(now, rng, 0);
                return;
            }
        }
    }

    /// Drops the connection, which closes it, and waits at least `wait_at_least` before the next.
    fn lose(&mut self, now: Timestamp, rng: &mut Rng, wait_at_least: i64) {
        self.connection = None;
        self.feed.lost(now, rng, wait_at_least);
    }
}

impl Node for KrakenQuotes {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let now = context.now();
        if let Some(ids) = self.entries.as_mut().and_then(QuotedEntries::newest) {
            self.feed.want(ids.map_err(node_error)?);
        }
        self.read(now, context.rng())?;
        self.connect(now, context.rng())?;
        self.send(now, context.rng());
        self.feed.settle_backoff(now);
        self.report.tell(self.feed.state());
        let answers = self.feed.take_answers();
        if !answers.is_empty() {
            quotes::report(LICENCE, &answers).map_err(node_error)?;
        }
        Ok(Vec::new())
    }
}

/// What an event did to the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// It goes on.
    Open,
    /// It ended, and the next one waits at least this many nanoseconds.
    Ended { wait_at_least: i64 },
}

/// What the quotes want, asked for and heard, without the connection itself.
#[derive(Debug, Default)]
pub(crate) struct Feed {
    /// The pairs of the newest set.
    wanted: BTreeSet<String>,
    /// The pairs asked for on this connection.
    asked: BTreeSet<String>,
    /// The pairs Kraken refused on this connection, and when to ask for each again.
    refused_until: BTreeMap<String, Timestamp>,
    /// Whether the connection has opened, so it takes messages.
    is_open: bool,
    /// When Kraken first answered on this connection.
    answered_at: Option<Timestamp>,
    /// When the connection started or last brought something.
    heard_at: Option<Timestamp>,
    /// Whether a connection ended before, so the next is a reconnect.
    was_lost: bool,
    backoff: Backoff,
    /// The answers to report, the latest for each entry.
    answers: BTreeMap<String, QuoteAnswer>,
}

impl Feed {
    /// Makes `ids` the set. An id that can't name a pair is answered as unknown.
    pub(crate) fn want(&mut self, ids: Vec<String>) {
        self.wanted.clear();
        for id in ids {
            if pair_name(&id).as_ref() == Some(&id) {
                self.wanted.insert(id);
            } else {
                self.answers.insert(id, QuoteAnswer::Unknown);
            }
        }
        // One that comes back into the set is asked for at once.
        let wanted = &self.wanted;
        self.refused_until.retain(|pair, _| wanted.contains(pair));
    }

    /// Takes one event of the connection.
    ///
    /// # Errors
    ///
    /// If the network isn't granted, which trying again can't change.
    pub(crate) fn hear(
        &mut self,
        event: Result<SocketEvent, HostError>,
        now: Timestamp,
    ) -> Result<Heard, NodeError> {
        self.heard_at = Some(now);
        match event {
            Ok(SocketEvent::Opened { .. }) => self.is_open = true,
            Ok(SocketEvent::Text(text)) => return Ok(self.read_message(&text, now)),
            Ok(SocketEvent::Binary(_) | SocketEvent::ServerEvent { .. }) => {}
            Ok(SocketEvent::Closed { code, reason }) => {
                log(
                    LogLevel::Info,
                    &format!("Kraken closed the quotes: {code} {reason}"),
                );
                return Ok(Heard::Ended {
                    wait_at_least: AFTER_CLOSE,
                });
            }
            Err(error) => {
                refuse_if_denied(&error)?;
                log(
                    LogLevel::Warn,
                    &format!("the quotes failed: {}", error.message),
                );
                return Ok(Heard::Ended { wait_at_least: 0 });
            }
        }
        Ok(Heard::Open)
    }

    /// Reads one text message. A refusal that names no pair ends the connection, since none of the
    /// request's pairs may have been taken.
    fn read_message(&mut self, text: &str, now: Timestamp) -> Heard {
        match parse_ticker_message(text) {
            Ok(TickerMessage::Answers(answers)) => {
                self.answered_at.get_or_insert(now);
                self.answers.extend(answers);
            }
            Ok(TickerMessage::Subscribed) => {
                self.answered_at.get_or_insert(now);
            }
            Ok(TickerMessage::PairRefused { pair, message }) => {
                self.answered_at.get_or_insert(now);
                if self.asked.remove(&pair) {
                    let again_at = Timestamp(now.0.saturating_add(REFUSED_FOR));
                    self.refused_until.insert(pair.clone(), again_at);
                }
                self.answers.insert(pair, QuoteAnswer::Refused { message });
            }
            Ok(TickerMessage::Refused(message)) => {
                log(
                    LogLevel::Warn,
                    &format!("Kraken refused the quotes: {message}"),
                );
                return Heard::Ended {
                    wait_at_least: AFTER_CLOSE,
                };
            }
            Ok(TickerMessage::Other) => {}
            // One bad message doesn't end a feed.
            Err(problem) => log(LogLevel::Warn, &problem),
        }
        Heard::Open
    }

    /// The messages that bring what Kraken sends up to the set at `now`, once the connection is
    /// open.
    pub(crate) fn requests(&mut self, now: Timestamp) -> Vec<String> {
        if !self.is_open {
            return Vec::new();
        }
        self.refused_until.retain(|_, until| now < *until);
        let left: Vec<&String> = self.asked.difference(&self.wanted).collect();
        let came: Vec<&String> = self
            .wanted
            .difference(&self.asked)
            .filter(|&pair| !self.refused_until.contains_key(pair))
            .collect();
        let messages = [("unsubscribe", left), ("subscribe", came)]
            .iter()
            .flat_map(|(method, pairs)| {
                pairs
                    .chunks(PAIRS_PER_MESSAGE)
                    .map(|pairs| ticker_message(method, pairs))
            })
            .collect();
        self.asked = self
            .wanted
            .iter()
            .filter(|&pair| !self.refused_until.contains_key(pair))
            .cloned()
            .collect();
        messages
    }

    /// Whether the connection brought nothing for [`SILENT_FOR`].
    pub(crate) fn is_silent(&self, now: Timestamp) -> bool {
        self.heard_at
            .is_some_and(|heard| now.0.saturating_sub(heard.0) >= SILENT_FOR)
    }

    /// Notes that the connection ended at `now`, so the next asks for the whole set again.
    pub(crate) fn lost(&mut self, now: Timestamp, rng: &mut Rng, wait_at_least: i64) {
        self.is_open = false;
        self.asked.clear();
        self.refused_until.clear();
        self.answered_at = None;
        self.was_lost = true;
        self.backoff.failed(now, rng, wait_at_least);
    }

    /// Starts the backoff over once the connection has held for [`HELD`].
    pub(crate) fn settle_backoff(&mut self, now: Timestamp) {
        let held = |since: Timestamp| now.0.saturating_sub(since.0) >= HELD;
        if self.answered_at.is_some_and(held) {
            self.backoff.succeeded();
        }
    }

    /// How the connection stands.
    pub(crate) fn state(&self) -> ConnectionState {
        if self.answered_at.is_some() {
            ConnectionState::Connected
        } else if self.was_lost {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        }
    }

    /// The answers that came since the last call, by entry.
    pub(crate) fn take_answers(&mut self) -> Vec<EntryAnswer> {
        std::mem::take(&mut self.answers)
            .into_iter()
            .map(|(id, answer)| EntryAnswer { id, answer })
            .collect()
    }
}

/// Fails if `error` says that the network isn't granted, which trying again can't change.
fn refuse_if_denied(error: &HostError) -> Result<(), NodeError> {
    if error.kind == ErrorKind::Denied {
        return Err(NodeError {
            message: denied(error, WS_HOST),
        });
    }
    Ok(())
}

fn node_error(error: HostError) -> NodeError {
    NodeError {
        message: error.message,
    }
}

#[cfg(test)]
mod tests;
