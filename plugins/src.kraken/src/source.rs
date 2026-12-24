//! The source's node: a pair's bars from Kraken's REST history and its WebSocket.
//!
//! On its first update the node asks the REST API for the pair's history and opens the
//! WebSocket. Once the socket opens, it subscribes to the pair's `ohlc` channel without a
//! snapshot, since the history covers that. From then on each message updates the bar that is
//! forming, as an update of the last row, and a bar of a new interval is appended once its
//! first trade comes. The feed sends nothing for an interval without trades, where the REST
//! API has a flat bar at the last close with no volume, so the node adds those flat bars itself
//! when the next trade skips intervals.
//!
//! When the socket fails, Kraken closes it, or it goes 30 seconds without the heartbeat that Kraken
//! sends every second ([`LastHeard`]), the node notes its last bar and connects again after a backoff
//! ([`Backoff`]). Once the new subscription is taken it asks the REST API for
//! the bars since that last bar, which fills what it missed, even when the new feed has sent
//! bars by then. A gap longer than the 720 bars Kraken keeps can't be filled, so then the
//! history replaces the bars before the gap. The feed's bars are newer than any history, so a
//! history answer never overwrites a bar the feed has sent since it subscribed.
//!
//! Until the full history has loaded once, each request asks for all of it, whatever the feed has
//! sent by then.
//!
//! A REST request that fails is tried again after its own backoff, at least 5 seconds after
//! Kraken says the requests come too fast. The node starts at most one request a second, which
//! keeps it within Kraken's public limit of about one a second per IP and pair. The socket's
//! backoff starts over only once a subscription has held for a minute, so a feed that Kraken
//! takes and drops at once doesn't make the node reconnect every second.
//!
//! A second output, for a broker, names the market from the start and has its smallest order and the
//! steps of its prices and sizes, which one request after the history asks for (the `terms` module).
//!
//! A pair Kraken doesn't list, or a host refusing the network, can't be fixed by trying again,
//! so the node then fails every update with the reason until its settings change.
//!
//! The node never blocks or reads a clock: it acts on what arrived and on [`Context::now`]. A
//! backoff that has passed takes effect at the node's next update, which the host runs when a
//! result arrives or the app wakes its sources. Silence wakes nobody, so it is noticed only because
//! the app wakes every source of the graph at each step of its timer, drawn or not.

use achart_sdk::core::{Change, Context, Input, Node, NodeError, Rng, Schema, Timestamp};
use achart_sdk::host::net::{self, Connection};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError, HttpResponse, LogLevel, SocketEvent, Token, log};

use crate::backoff::{AFTER_CLOSE, AFTER_THROTTLE, Backoff, HELD};
use crate::bars::{Bars, bars_schema};
use crate::connection::{ConnectionReport, LastHeard};
use crate::kraken::{
    self, Bar, Interval, Message, Ohlc, Refusal, WS_URL, ohlc_url, parse_message, parse_ohlc,
    subscribe_message,
};
use crate::terms::{MarketTerms, market_schema};

/// The least time between two REST requests of one node.
const REST_GAP: i64 = 1_000_000_000;
/// The most flat bars the node adds for intervals without trades at once. A longer silence is
/// left as a gap rather than filled with thousands of rows.
const MAX_FLAT_BARS: i64 = 1_440;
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
    terms: MarketTerms,
    /// When the last REST request started, whatever it was for.
    asked_at: Option<Timestamp>,
    socket: Option<Socket>,
    socket_backoff: Backoff,
    /// When the current subscription was taken, until it has held for [`HELD`].
    subscribed_at: Option<Timestamp>,
    /// The newest bar's time when the feed last stopped or the node last missed bars, while the
    /// history that fills from it is still to come.
    resume_from: Option<Timestamp>,
    /// The newest bar the current subscription has sent, which a history answer is older than.
    feed_newest: Option<Timestamp>,
    /// Why the node can't run, for good.
    fatal: Option<String>,
    /// Whether the current socket's subscription was taken and still holds.
    subscribed: bool,
    /// Whether a connection was ever tried and ended, or refused, so the node is reconnecting
    /// while it waits out the backoff, rather than connecting for the first time.
    tried: bool,
    report: ConnectionReport,
}

/// The REST history: whether the node wants it, and the request in flight.
#[derive(Debug, Default)]
struct History {
    wanted: bool,
    /// Whether the full history has loaded once. Until then a request asks for all of it, even
    /// if the feed has sent bars to resume from.
    loaded: bool,
    request: Option<Token<HttpResponse>>,
    backoff: Backoff,
}

#[derive(Debug)]
struct Socket {
    connection: Connection,
    heard: LastHeard,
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
            terms: MarketTerms::new(pair.clone()),
            pair,
            interval,
            bars: Bars::default(),
            history: History {
                wanted: true,
                ..History::default()
            },
            asked_at: None,
            socket: None,
            socket_backoff: Backoff::default(),
            subscribed_at: None,
            resume_from: None,
            feed_newest: None,
            fatal: None,
            subscribed: false,
            tried: false,
            report: ConnectionReport::default(),
        }
    }

    /// How the node's connection to Kraken stands: in error once it can't run, connected while
    /// a subscription holds, connecting until its first try ends, and reconnecting after.
    pub(crate) const fn connection_state(&self) -> ConnectionState {
        if self.fatal.is_some() {
            ConnectionState::Error
        } else if self.subscribed {
            ConnectionState::Connected
        } else if self.tried {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Connecting
        }
    }

    /// Takes the history's answer, if it came.
    fn read_history(&mut self, now: Timestamp, rng: &mut Rng) {
        let Some(answer) = self.history.request.as_mut().and_then(Token::take) else {
            return;
        };
        self.history.request = None;
        let ohlc = match answer {
            Ok(response) => parse_ohlc(response.status, &response.body),
            Err(error) => Err(host_refusal(&error, kraken::REST_HOST)),
        };
        match ohlc {
            Ok(ohlc) => {
                self.history.wanted = false;
                self.history.loaded = true;
                self.history.backoff.succeeded();
                self.take_history(&ohlc);
            }
            Err(Refusal::Permanent(message)) => self.fatal = Some(message),
            Err(refusal) => {
                log(
                    LogLevel::Warn,
                    &format!("Kraken's history failed: {}", refusal.message()),
                );
                self.history.backoff.failed(now, rng, least_wait(&refusal));
            }
        }
    }

    /// Merges the history's bars older than the feed's newest. If a gap lies between the bar
    /// the node resumes from and the history, the history replaces the bars up to that one, and
    /// the feed's bars since stay. The history also says how many decimals the chart shows.
    fn take_history(&mut self, ohlc: &Ohlc) {
        self.bars.set_decimals(ohlc);
        let history: Vec<Bar> = ohlc
            .bars
            .iter()
            .filter(|bar| self.feed_newest.is_none_or(|newest| bar.time < newest))
            .copied()
            .collect();
        let anchor = self.resume_from.take().or_else(|| self.bars.last_time());
        let first = history.iter().map(|bar| bar.time).min();
        let gap = match (anchor, first) {
            (Some(anchor), Some(first)) => first.0 > anchor.0.saturating_add(self.interval.nanos()),
            _ => false,
        };
        match anchor {
            Some(anchor) if gap => {
                let since = self.bars.after(anchor);
                self.bars.replace(&history);
                self.bars.merge(&since);
            }
            _ => self.bars.merge(&history),
        }
    }

    /// Starts a history request if one is wanted and its backoff and the gap between requests
    /// allow. When it resumes a history that loaded, it asks for the bars from the interval
    /// before the one it resumes from, so that bar's last trades come too.
    fn start_history(&mut self, now: Timestamp, rng: &mut Rng) {
        let history = &self.history;
        let is_due = history.wanted && history.request.is_none() && history.backoff.ready(now);
        if !is_due || !self.may_ask(now) {
            return;
        }
        let since = self
            .resume_from
            .filter(|_| history.loaded)
            .map(|last| Timestamp(last.0.saturating_sub(self.interval.nanos())));
        self.asked_at = Some(now);
        match net::get(&ohlc_url(&self.pair, self.interval, since)) {
            Ok(token) => self.history.request = Some(token),
            Err(error) => match host_refusal(&error, kraken::REST_HOST) {
                Refusal::Permanent(message) => self.fatal = Some(message),
                refusal @ (Refusal::Transient(_) | Refusal::Throttled(_)) => {
                    self.history.backoff.failed(now, rng, least_wait(&refusal));
                }
            },
        }
    }

    /// Starts the request for the pair's terms if they aren't known, once the bars are there and
    /// Kraken takes requests for them.
    fn start_terms(&mut self, now: Timestamp, rng: &mut Rng) {
        let after_history = self.history.loaded && self.history.backoff.ready(now);
        if after_history && self.terms.is_due(now) && self.may_ask(now) {
            self.asked_at = Some(now);
            self.terms.ask(now, rng);
        }
    }

    /// Whether the last REST request started long enough before `now` for another.
    fn may_ask(&self, now: Timestamp) -> bool {
        self.asked_at
            .is_none_or(|last| now.0 >= last.0.saturating_add(REST_GAP))
    }

    /// Reads every event the socket has, as the SDK asks. Events after the feed ended, such as
    /// messages that came before a failed send, still count: the node drops the connection
    /// after them. A socket that has nothing to read and fell silent has ended too.
    fn read_socket(&mut self, now: Timestamp) -> FromSocket {
        let mut from = FromSocket::default();
        let Some(socket) = &mut self.socket else {
            return from;
        };
        while let Some(event) = socket.connection.next_event() {
            socket.heard.note(now);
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
        if socket.heard.is_silent(now) {
            log(LogLevel::Warn, "the feed went silent");
            from.ended = Some(0);
        }
        from
    }

    /// Acts on what the socket brought.
    fn take_socket(&mut self, from: FromSocket, now: Timestamp, rng: &mut Rng) {
        self.take_feed(&from.bars);
        if from.subscribed {
            self.subscribed = true;
            self.subscribed_at = Some(now);
            // Bars that stop before the interval open now may have missed trades since, as
            // after a reconnect, or when the history came long before the subscription.
            let current = Timestamp(now.0 - now.0.rem_euclid(self.interval.nanos()));
            if self.resume_from.is_some()
                || self.bars.last_time().is_some_and(|last| last < current)
            {
                self.resume_from = self.resume_from.or_else(|| self.bars.last_time());
                self.history.wanted = true;
            }
        }
        if let Some(fatal) = from.fatal {
            self.fatal = Some(fatal);
        }
        if let Some(at_least) = from.ended {
            // Dropping the connection closes it.
            self.socket = None;
            self.subscribed = false;
            self.tried = true;
            self.subscribed_at = None;
            self.feed_newest = None;
            self.resume_from = self.resume_from.or_else(|| self.bars.last_time());
            self.socket_backoff.failed(now, rng, at_least);
        }
        // A subscription that held long enough was no flapping feed: the next failure waits
        // the first wait again.
        if self
            .subscribed_at
            .is_some_and(|at| now.0 >= at.0.saturating_add(HELD))
        {
            self.socket_backoff.succeeded();
            self.subscribed_at = None;
        }
    }

    /// Merges the feed's bars, adding a flat bar for each interval without trades before a bar
    /// that skips ahead, unless a history to resume from is still to come and fills them.
    fn take_feed(&mut self, feed: &[Bar]) {
        let step = self.interval.nanos();
        let mut bars = Vec::with_capacity(feed.len());
        let mut last = self.bars.last();
        for &bar in feed {
            self.feed_newest = Some(
                self.feed_newest
                    .map_or(bar.time, |newest| newest.max(bar.time)),
            );
            if let Some(before) = last
                && self.resume_from.is_none()
            {
                bars.extend(flat_bars(before, bar.time, step));
            }
            if last.is_none_or(|before| bar.time >= before.time) {
                last = Some(bar);
            }
            bars.push(bar);
        }
        self.bars.merge(&bars);
    }

    /// Opens the socket if it's closed and its backoff allows.
    fn connect(&mut self, now: Timestamp, rng: &mut Rng) {
        if self.socket.is_some() || !self.socket_backoff.ready(now) {
            return;
        }
        match net::connect(WS_URL, &[]) {
            Ok(connection) => {
                let mut heard = LastHeard::default();
                heard.note(now);
                self.socket = Some(Socket { connection, heard });
            }
            Err(error) => match host_refusal(&error, kraken::WS_HOST) {
                Refusal::Permanent(message) => self.fatal = Some(message),
                refusal @ (Refusal::Transient(_) | Refusal::Throttled(_)) => {
                    self.tried = true;
                    self.socket_backoff.failed(now, rng, least_wait(&refusal));
                }
            },
        }
    }
}

/// What a host call's failure means: a refusal of the grant is for good, and anything else, such as
/// no network, passes.
pub(crate) fn host_refusal(error: &HostError, host: &str) -> Refusal {
    if error.kind == ErrorKind::Denied {
        Refusal::Permanent(denied(error, host))
    } else {
        Refusal::Transient(error.message.clone())
    }
}

/// Reads one text message into `from`.
fn read_message(text: &str, pair: &str, interval: Interval, from: &mut FromSocket) {
    match parse_message(text, pair, interval) {
        Ok(Message::Bars(bars)) => from.bars.extend(bars),
        Ok(Message::Subscribed) => from.subscribed = true,
        Ok(Message::Refused(Refusal::Permanent(message))) => from.fatal = Some(message),
        Ok(Message::Refused(refusal)) => {
            log(
                LogLevel::Warn,
                &format!("Kraken refused the feed: {}", refusal.message()),
            );
            from.ended = Some(AFTER_CLOSE);
        }
        Ok(Message::Other) => {}
        // One bad message doesn't end a feed.
        Err(problem) => log(LogLevel::Warn, &problem),
    }
}

/// The least wait before trying again after `refusal`.
pub(crate) fn least_wait(refusal: &Refusal) -> i64 {
    match refusal {
        Refusal::Throttled(_) => AFTER_THROTTLE,
        Refusal::Permanent(_) | Refusal::Transient(_) => 0,
    }
}

/// Flat bars at `before`'s close with no volume, one for each interval of `step` after it and
/// before `time`, as Kraken's history has for intervals without trades. None if `time` isn't
/// past the next interval, or if more than [`MAX_FLAT_BARS`] would be needed.
fn flat_bars(before: Bar, time: Timestamp, step: i64) -> Vec<Bar> {
    let missing = (time.0.saturating_sub(before.time.0) / step).saturating_sub(1);
    if !(1..=MAX_FLAT_BARS).contains(&missing) {
        return Vec::new();
    }
    (1..=missing)
        .map(|index| Bar {
            time: Timestamp(before.time.0.saturating_add(index * step)),
            open: before.close,
            high: before.close,
            low: before.close,
            close: before.close,
            volume: 0.0,
        })
        .collect()
}

pub(crate) fn denied(error: &HostError, host: &str) -> String {
    format!("the network to {host} isn't granted: {}", error.message)
}

impl Node for KrakenSource {
    fn inputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![bars_schema(), market_schema()]
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        _: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let now = context.now();
        if self.fatal.is_none() {
            self.read_history(now, context.rng());
            self.terms.read(now, context.rng());
            let from = self.read_socket(now);
            self.take_socket(from, now, context.rng());
        }
        if self.fatal.is_none() {
            self.connect(now, context.rng());
            self.start_history(now, context.rng());
            self.start_terms(now, context.rng());
        }
        self.report.tell(self.connection_state());
        if let Some(fatal) = &self.fatal {
            // Nothing more comes, so the connection and the requests go.
            self.socket = None;
            self.history.request = None;
            self.terms.stop();
            return Err(NodeError {
                message: fatal.clone(),
            });
        }
        // Kraken's OHLC answer holds its newest 720 bars, whatever `since` asks, so there are
        // no older rows to load: a request for them from `context.load_older()` is left alone.
        let starting_over = context.starting_over();
        Ok(vec![
            self.bars.take_changes(starting_over)?,
            self.terms.take_changes(starting_over, now)?,
        ])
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
