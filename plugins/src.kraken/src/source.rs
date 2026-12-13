//! The source's node: a pair's bars from Kraken's REST history and its WebSocket.
//!
//! On its first update the node asks the REST API for the pair's history and opens the
//! WebSocket. Once the socket opens, it subscribes to the pair's `ohlc` channel without a
//! snapshot, since the history covers that. From then on each message updates the bar that is
//! forming, as an update of the last row, and a bar of a new interval is appended once its
//! first trade comes.
//!
//! When the socket fails or Kraken closes it, the node connects again after a backoff
//! ([`Backoff`]), and once the new subscription is taken it asks the REST API for the bars
//! since its last one, which fills what it missed. A gap longer than the 720 bars Kraken keeps
//! can't be filled, so then the history replaces every bar. A REST request that fails is tried
//! again after its own backoff, and the node starts at most one request a second, which keeps
//! it within Kraken's public limit of about one a second per IP and pair.
//!
//! A pair Kraken doesn't list, or a host refusing the network, can't be fixed by trying again,
//! so the node then fails every update with the reason until its settings change.
//!
//! The node never blocks or reads a clock: it acts on what arrived and on [`Context::now`]. A
//! backoff that has passed takes effect at the node's next update, which the host runs when a
//! result arrives or the app wakes its sources.

use achart_sdk::core::{Change, Context, Input, Node, NodeError, Rng, Schema, Timestamp};
use achart_sdk::host::net::{self, Connection};
use achart_sdk::host::{ErrorKind, HostError, HttpResponse, LogLevel, SocketEvent, Token, log};

use crate::backoff::{AFTER_CLOSE, Backoff};
use crate::bars::{Bars, bars_schema};
use crate::kraken::{
    self, Bar, Interval, Message, Refusal, WS_URL, ohlc_url, parse_message, parse_ohlc,
    subscribe_message,
};

/// The least time between two REST requests of one node.
const REST_GAP: i64 = 1_000_000_000;
/// How late a bar may arrive and still count as live, on top of its interval: Kraken's delay,
/// the time between the app's steps, and a reconnect's first message.
const FEED_DELAY: i64 = 60_000_000_000;

/// The source of one pair's bars in one interval.
#[derive(Debug)]
pub(crate) struct KrakenSource {
    pair: String,
    interval: Interval,
    bars: Bars,
    history: History,
    socket: Option<Socket>,
    socket_backoff: Backoff,
    /// Whether a subscription was taken before, so the next one follows a gap.
    subscribed_before: bool,
    /// Why the node can't run, for good.
    fatal: Option<String>,
}

/// The REST history: whether the node wants it, and the request in flight.
#[derive(Debug, Default)]
struct History {
    wanted: bool,
    request: Option<Token<HttpResponse>>,
    backoff: Backoff,
    last_started: Option<Timestamp>,
}

#[derive(Debug)]
struct Socket {
    connection: Connection,
}

/// What the socket brought in one update.
#[derive(Debug, Default)]
struct FromSocket {
    bars: Vec<Bar>,
    subscribed: bool,
    /// The socket ended, and the wait before the next try is at least this.
    ended: Option<i64>,
    fatal: Option<String>,
}

impl KrakenSource {
    /// A source of `pair`, a [`kraken::pair_name`], in `interval`. It starts fetching at its
    /// first update.
    pub(crate) fn new(pair: String, interval: Interval) -> Self {
        Self {
            pair,
            interval,
            bars: Bars::default(),
            history: History {
                wanted: true,
                ..History::default()
            },
            socket: None,
            socket_backoff: Backoff::default(),
            subscribed_before: false,
            fatal: None,
        }
    }

    /// Takes the history's answer, if it came.
    fn read_history(&mut self, now: Timestamp, rng: &mut Rng) {
        let Some(answer) = self.history.request.as_mut().and_then(Token::take) else {
            return;
        };
        self.history.request = None;
        let bars = match answer {
            Ok(response) => parse_ohlc(response.status, &response.body),
            Err(error) => Err(Self::host_refusal(&error, kraken::REST_HOST)),
        };
        match bars {
            Ok(bars) => {
                self.history.wanted = false;
                self.history.backoff.succeeded();
                self.take_history(&bars);
            }
            Err(Refusal::Permanent(message)) => self.fatal = Some(message),
            Err(Refusal::Transient(message)) => {
                log(
                    LogLevel::Warn,
                    &format!("Kraken's history failed: {message}"),
                );
                self.history.backoff.failed(now, rng, 0);
            }
        }
    }

    /// Merges the history's bars, or replaces the bars with them if a gap lies between.
    fn take_history(&mut self, history: &[Bar]) {
        let first = history.iter().map(|bar| bar.time).min();
        let gap = match (self.bars.last_time(), first) {
            (Some(last), Some(first)) => first.0 > last.0.saturating_add(self.interval.nanos()),
            _ => false,
        };
        if gap {
            self.bars.replace(history);
        } else {
            self.bars.merge(history);
        }
    }

    /// Starts a history request if one is wanted and its backoff and the gap between requests
    /// allow. After a reconnect it asks for the bars from the interval before the last bar's.
    fn start_history(&mut self, now: Timestamp, rng: &mut Rng) {
        let history = &self.history;
        let spaced = history
            .last_started
            .is_none_or(|last| now.0 >= last.0.saturating_add(REST_GAP));
        if !history.wanted || history.request.is_some() || !spaced || !history.backoff.ready(now) {
            return;
        }
        let since = self
            .bars
            .last_time()
            .map(|last| Timestamp(last.0.saturating_sub(self.interval.nanos())));
        self.history.last_started = Some(now);
        match net::get(&ohlc_url(&self.pair, self.interval, since)) {
            Ok(token) => self.history.request = Some(token),
            Err(error) => match Self::host_refusal(&error, kraken::REST_HOST) {
                Refusal::Permanent(message) => self.fatal = Some(message),
                Refusal::Transient(_) => self.history.backoff.failed(now, rng, 0),
            },
        }
    }

    /// Reads every event the socket has, as the SDK asks. Events after the feed ended, such as
    /// messages that came before a failed send, still count: the node drops the connection
    /// after them.
    fn read_socket(&mut self) -> FromSocket {
        let mut from = FromSocket::default();
        let Some(socket) = &mut self.socket else {
            return from;
        };
        while let Some(event) = socket.connection.next_event() {
            match event {
                Ok(SocketEvent::Opened { .. }) => {
                    let subscribe = subscribe_message(&self.pair, self.interval);
                    if let Err(error) = socket.connection.send_text(&subscribe) {
                        log(
                            LogLevel::Warn,
                            &format!("couldn't subscribe: {}", error.message),
                        );
                        from.ended = Some(0);
                    }
                }
                Ok(SocketEvent::Text(text)) => {
                    read_message(&text, &self.pair, self.interval, &mut from);
                }
                Ok(SocketEvent::Binary(_) | SocketEvent::ServerEvent { .. }) => {}
                Ok(SocketEvent::Closed { code, reason }) => {
                    log(
                        LogLevel::Info,
                        &format!("Kraken closed the feed: {code} {reason}"),
                    );
                    from.ended = Some(AFTER_CLOSE);
                }
                Err(error) => {
                    if error.kind == ErrorKind::Denied {
                        from.fatal = Some(denied(&error, kraken::WS_HOST));
                    }
                    log(
                        LogLevel::Warn,
                        &format!("the feed failed: {}", error.message),
                    );
                    from.ended = Some(0);
                }
            }
        }
        from
    }

    /// Acts on what the socket brought.
    fn take_socket(&mut self, from: FromSocket, now: Timestamp, rng: &mut Rng) {
        self.bars.merge(&from.bars);
        if from.subscribed {
            self.socket_backoff.succeeded();
            // After a gap, the history fills what the feed missed.
            if self.subscribed_before {
                self.history.wanted = true;
            }
            self.subscribed_before = true;
        }
        if let Some(fatal) = from.fatal {
            self.fatal = Some(fatal);
        }
        if let Some(at_least) = from.ended {
            // Dropping the connection closes it.
            self.socket = None;
            self.socket_backoff.failed(now, rng, at_least);
        }
    }

    /// Opens the socket if it's closed and its backoff allows.
    fn connect(&mut self, now: Timestamp, rng: &mut Rng) {
        if self.socket.is_some() || !self.socket_backoff.ready(now) {
            return;
        }
        match net::connect(WS_URL, &[]) {
            Ok(connection) => self.socket = Some(Socket { connection }),
            Err(error) => match Self::host_refusal(&error, kraken::WS_HOST) {
                Refusal::Permanent(message) => self.fatal = Some(message),
                Refusal::Transient(_) => self.socket_backoff.failed(now, rng, 0),
            },
        }
    }

    /// What a host call's failure means: a refusal of the grant is for good, and anything else,
    /// such as no network, passes.
    fn host_refusal(error: &HostError, host: &str) -> Refusal {
        if error.kind == ErrorKind::Denied {
            Refusal::Permanent(denied(error, host))
        } else {
            Refusal::Transient(error.message.clone())
        }
    }
}

/// Reads one text message into `from`.
fn read_message(text: &str, pair: &str, interval: Interval, from: &mut FromSocket) {
    match parse_message(text, pair, interval) {
        Ok(Message::Bars(bars)) => from.bars.extend(bars),
        Ok(Message::Subscribed) => from.subscribed = true,
        Ok(Message::Refused(Refusal::Permanent(message))) => from.fatal = Some(message),
        Ok(Message::Refused(Refusal::Transient(message))) => {
            log(
                LogLevel::Warn,
                &format!("Kraken refused the feed: {message}"),
            );
            from.ended = Some(AFTER_CLOSE);
        }
        Ok(Message::Other) => {}
        // One bad message doesn't end a feed.
        Err(problem) => log(LogLevel::Warn, &problem),
    }
}

fn denied(error: &HostError, host: &str) -> String {
    format!("the network to {host} isn't granted: {}", error.message)
}

impl Node for KrakenSource {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![bars_schema()]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let now = context.now();
        if self.fatal.is_none() {
            self.read_history(now, context.rng());
            let from = self.read_socket();
            self.take_socket(from, now, context.rng());
        }
        if self.fatal.is_none() {
            self.connect(now, context.rng());
            self.start_history(now, context.rng());
        }
        if let Some(fatal) = &self.fatal {
            // Nothing more comes, so the connection and request go.
            self.socket = None;
            self.history.request = None;
            return Err(NodeError {
                message: fatal.clone(),
            });
        }
        // Kraken's OHLC answer holds its newest 720 bars, whatever `since` asks, so there are
        // no older rows to load: a request for them from `context.load_older()` is left alone.
        Ok(vec![self.bars.take_changes(context.starting_over())?])
    }

    /// The bars depend on Kraken, so a replay reads them from the journal.
    fn journaled(&self) -> bool {
        true
    }

    /// The forming bar is dated when its interval opened, so it is up to an interval old, plus
    /// the feed's delay.
    fn live_window(&self) -> u64 {
        self.interval
            .nanos()
            .saturating_add(FEED_DELAY)
            .unsigned_abs()
    }
}
