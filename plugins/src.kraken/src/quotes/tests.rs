use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use achart_host::{
    Grants, HostServices, PluginQuotes, Runtime as _, read_manifest, read_settings_schema,
};
use achart_host_wasmtime::WasmtimePlugin;
use achart_host_wasmtime::testing::{
    CannedNet, SentMessage, SocketEvents, SocketMessage, TestHost, cached_runtime,
};
use achart_sdk::SettingsCodec as _;
use achart_sdk::core::{Licence, LicenceRule, Rng, Timestamp};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError, SocketEvent};
use achart_sdk::quotes::{EntryAnswer, Quote, QuoteAnswer, QuoteChange, QuoteSince};

use super::{EVENTS_PER_UPDATE, Feed, Heard, PAIRS_PER_MESSAGE, REFUSED_FOR};
use crate::backoff::{AFTER_CLOSE, FIRST_WAIT, HELD};
use crate::kraken::{TickerMessage, parse_ticker_message};
use crate::tests::FUEL;

/// Messages as Kraken's WebSocket sent them on 23 December 2026.
const SNAPSHOT: &str = include_str!("../fixtures/ws_ticker_snapshot.json");
const UPDATE: &str = include_str!("../fixtures/ws_ticker_update.json");
const UNTRADED: &str = include_str!("../fixtures/ws_ticker_untraded.json");
const SUBSCRIBED: &str = include_str!("../fixtures/ws_ticker_subscribed.json");
const UNSUPPORTED: &str = include_str!("../fixtures/ws_ticker_unsupported.json");
const HEARTBEAT: &str = include_str!("../fixtures/ws_heartbeat.json");

const SECOND: i64 = 1_000_000_000;
/// What Kraken closing the connection comes to.
const CLOSED: Heard = Heard::Ended {
    wait_at_least: AFTER_CLOSE,
};

fn seconds(seconds: i64) -> Timestamp {
    Timestamp(seconds * SECOND)
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|&id| id.to_owned()).collect()
}

fn text(text: &str) -> SocketEvent {
    SocketEvent::Text(text.into())
}

fn opened() -> SocketEvent {
    SocketEvent::Opened {
        protocol: String::new(),
    }
}

fn failed(kind: ErrorKind) -> Result<SocketEvent, HostError> {
    Err(HostError {
        kind,
        message: "connection reset".into(),
    })
}

/// A feed that wants `pairs` on a connection that opened at 0.
fn open_feed(pairs: &[&str]) -> Feed {
    let mut feed = Feed::default();
    feed.want(ids(pairs));
    assert_eq!(
        feed.requests(seconds(0)),
        Vec::<String>::new(),
        "not open yet"
    );
    assert_eq!(feed.hear(Ok(opened()), seconds(0)), Ok(Heard::Open));
    feed
}

fn quote(price: f64, decimals: u8, amount: f64) -> QuoteAnswer {
    QuoteAnswer::Quote(Quote {
        price,
        decimals,
        change: Some(QuoteChange {
            amount,
            since: QuoteSince::DayBefore,
        }),
        traded_at: None,
    })
}

#[test]
fn a_ticker_gives_the_price_its_decimals_and_the_change_since_a_day_before() {
    let mut feed = open_feed(&["BTC/USD", "ETH/USD"]);
    for message in [SNAPSHOT, UPDATE, HEARTBEAT] {
        assert_eq!(feed.hear(Ok(text(message)), seconds(1)), Ok(Heard::Open));
    }
    assert_eq!(
        feed.take_answers(),
        [
            EntryAnswer::new("BTC/USD", quote(46_969.3, 1, -245.8)),
            EntryAnswer::new("ETH/USD", quote(1_517.26, 2, -10.81)),
        ]
    );
    assert_eq!(feed.take_answers(), [], "each once");
}

#[test]
fn decimals_are_those_kraken_writes() {
    let decimals = |last: &str| {
        let message = format!(
            r#"{{"channel":"ticker","type":"update","data":[{{"symbol":"A/B","last":{last},"change":0.0}}]}}"#
        );
        let Ok(TickerMessage::Answers(answers)) = parse_ticker_message(&message) else {
            panic!("{last} reads");
        };
        let [(_, QuoteAnswer::Quote(quote))] = answers.as_slice() else {
            panic!("{last} is a price");
        };
        (quote.price, quote.decimals)
    };
    assert_eq!(
        decimals("49500.0"),
        (49_500.0, 1),
        "a zero at the end counts"
    );
    assert_eq!(decimals("0.000003170"), (0.000_003_17, 9));
    assert_eq!(decimals("7271438"), (7_271_438.0, 0));
    assert_eq!(decimals("3.17e-6"), (0.000_003_17, 8), "as few as it needs");
    assert_eq!(decimals("1.0000000000000000000"), (1.0, 18), "at most");
}

#[test]
fn a_pair_kraken_lacks_or_that_didnt_trade_gets_no_price() {
    let mut feed = open_feed(&["FOO/BAR", "OMG/EUR"]);
    feed.want(ids(&["FOO/BAR", "OMG/EUR", "not a pair", "btc/usd"]));
    for message in [UNSUPPORTED, UNTRADED] {
        assert_eq!(feed.hear(Ok(text(message)), seconds(1)), Ok(Heard::Open));
    }
    let untraded = QuoteAnswer::Refused {
        message: "no trade in 24 hours".into(),
    };
    assert_eq!(
        feed.take_answers(),
        [
            EntryAnswer::new("FOO/BAR", QuoteAnswer::Unknown),
            EntryAnswer::new("OMG/EUR", untraded),
            EntryAnswer::new("btc/usd", QuoteAnswer::Unknown),
            EntryAnswer::new("not a pair", QuoteAnswer::Unknown),
        ],
        "an id the catalog never gives is unknown without asking"
    );
    let asked = feed.requests(seconds(0)).join("");
    assert!(asked.contains("OMG/EUR") && !asked.contains("not a pair"));
}

#[test]
fn a_refused_pair_says_why_and_a_repeat_changes_nothing() {
    let answer = |error: &str| {
        let message =
            format!(r#"{{"error":"{error}","method":"subscribe","success":false,"symbol":"A/B"}}"#);
        parse_ticker_message(&message).unwrap()
    };
    for as_it_is in ["Already subscribed", "Subscription Not Found"] {
        assert_eq!(answer(as_it_is), TickerMessage::Other);
    }
    assert_eq!(
        answer("Market is closed"),
        TickerMessage::PairRefused {
            pair: "A/B".into(),
            message: "Market is closed".into(),
        }
    );
    let TickerMessage::PairRefused { message, .. } = answer(&"é".repeat(200)) else {
        panic!("a refusal");
    };
    assert_eq!(message.len(), 256, "as much as a report takes");
}

#[test]
fn a_refused_pair_is_asked_for_again_later_and_an_unknown_one_never() {
    let mut feed = open_feed(&["FOO/BAR", "SOL/USD"]);
    assert_eq!(feed.requests(seconds(0)).len(), 1);
    let closed =
        r#"{"error":"Market is closed","method":"subscribe","success":false,"symbol":"SOL/USD"}"#;
    for message in [UNSUPPORTED, closed] {
        assert_eq!(feed.hear(Ok(text(message)), seconds(1)), Ok(Heard::Open));
    }
    let refused = QuoteAnswer::Refused {
        message: "Market is closed".into(),
    };
    assert_eq!(
        feed.take_answers(),
        [
            EntryAnswer::new("FOO/BAR", QuoteAnswer::Unknown),
            EntryAnswer::new("SOL/USD", refused),
        ]
    );
    let again_at = SECOND + REFUSED_FOR;
    let none = Vec::<String>::new();
    assert_eq!(feed.requests(Timestamp(again_at - 1)), none, "not yet");
    let again = [r#"{"method":"subscribe","params":{"channel":"ticker","symbol":["SOL/USD"]}}"#];
    assert_eq!(feed.requests(Timestamp(again_at)), again);
    assert_eq!(feed.requests(Timestamp(again_at)), none, "once");

    feed.hear(Ok(text(closed)), seconds(100)).unwrap();
    feed.want(ids(&["FOO/BAR"]));
    assert_eq!(feed.requests(seconds(100)), none, "Kraken never took it");
    feed.want(ids(&["FOO/BAR", "SOL/USD"]));
    assert_eq!(
        feed.requests(seconds(100)),
        again,
        "back in the set, at once"
    );
}

#[test]
fn only_what_changed_in_the_set_is_asked_for() {
    let mut feed = open_feed(&["A/USD", "B/USD"]);
    assert_eq!(
        feed.requests(seconds(0)),
        [r#"{"method":"subscribe","params":{"channel":"ticker","symbol":["A/USD","B/USD"]}}"#]
    );
    assert_eq!(feed.requests(seconds(0)), Vec::<String>::new(), "once");
    feed.want(ids(&["B/USD", "C/USD"]));
    assert_eq!(
        feed.requests(seconds(0)),
        [
            r#"{"method":"unsubscribe","params":{"channel":"ticker","symbol":["A/USD"]}}"#,
            r#"{"method":"subscribe","params":{"channel":"ticker","symbol":["C/USD"]}}"#,
        ]
    );
}

#[test]
fn a_long_list_goes_in_several_messages() {
    let pairs: Vec<String> = (0..=PAIRS_PER_MESSAGE)
        .map(|index| format!("S{index:03}/USD"))
        .collect();
    let mut feed = open_feed(&[]);
    feed.want(pairs);
    let counts: Vec<usize> = feed
        .requests(seconds(0))
        .iter()
        .map(|message| message.matches("/USD").count())
        .collect();
    assert_eq!(counts, [PAIRS_PER_MESSAGE, 1]);
}

#[test]
fn a_lost_connection_waits_and_then_asks_for_the_whole_set() {
    let mut rng = Rng::new(1);
    let mut feed = open_feed(&["A/USD"]);
    let _asked = feed.requests(seconds(0));
    assert_eq!(feed.state(), ConnectionState::Connecting);
    assert_eq!(feed.hear(Ok(text(SUBSCRIBED)), seconds(1)), Ok(Heard::Open));
    assert_eq!(feed.state(), ConnectionState::Connected);

    let ended = feed.hear(failed(ErrorKind::Failed), seconds(2));
    assert_eq!(
        ended,
        Ok(Heard::Ended { wait_at_least: 0 }),
        "at the first wait"
    );
    feed.lost(seconds(2), &mut rng, 0);
    assert_eq!(feed.state(), ConnectionState::Reconnecting);
    assert!(!feed.backoff.ready(seconds(2)));
    assert!(feed.backoff.ready(Timestamp(2 * SECOND + FIRST_WAIT)));
    assert_eq!(feed.requests(seconds(0)), Vec::<String>::new(), "not open");
    assert_eq!(feed.hear(Ok(opened()), seconds(4)), Ok(Heard::Open));
    assert_eq!(feed.requests(seconds(0)).len(), 1, "the set again");

    let closed = SocketEvent::Closed {
        code: 1012,
        reason: "restart".into(),
    };
    assert_eq!(feed.hear(Ok(closed), seconds(5)), Ok(CLOSED));
}

#[test]
fn a_connection_that_held_starts_the_waits_over() {
    let waits_after = |held: i64| {
        let mut rng = Rng::new(1);
        let mut feed = open_feed(&["A/USD"]);
        for _ in 0..5 {
            feed.lost(seconds(0), &mut rng, 0);
        }
        feed.hear(Ok(text(SUBSCRIBED)), seconds(0)).unwrap();
        feed.settle_backoff(Timestamp(held));
        feed.lost(Timestamp(held), &mut rng, 0);
        feed.backoff.retry_at().unwrap().0 - held
    };
    assert!(waits_after(HELD - 1) > 8 * FIRST_WAIT, "one that flaps");
    assert!(waits_after(HELD) <= FIRST_WAIT);
}

#[test]
fn a_connection_without_a_heartbeat_counts_as_lost() {
    let mut feed = Feed::default();
    assert!(!feed.is_silent(seconds(1_000)), "there is none");
    feed.hear(Ok(text(HEARTBEAT)), seconds(10)).unwrap();
    assert!(!feed.is_silent(seconds(39)));
    assert!(feed.is_silent(seconds(40)));
}

#[test]
fn a_refused_request_ends_the_connection_and_a_missing_grant_ends_the_instance() {
    let mut feed = open_feed(&["A/USD"]);
    let refused = r#"{"error":"Exceeded msg rate","method":"subscribe","success":false}"#;
    assert_eq!(
        feed.hear(Ok(text(refused)), seconds(1)),
        Ok(CLOSED),
        "it names no pair, so none may have been taken"
    );
    assert_eq!(
        feed.hear(Ok(text("{")), seconds(1)),
        Ok(Heard::Open),
        "a bad message"
    );
    let denied = feed
        .hear(failed(ErrorKind::Denied), seconds(1))
        .unwrap_err();
    assert!(denied.message.contains("ws.kraken.com"), "{denied:?}");
}

/// The quotes instance of the plugin's wasm build, as the app opens it, on a network that reaches
/// no server.
struct Live {
    host: TestHost,
    quotes: PluginQuotes<WasmtimePlugin<HostServices>>,
}

impl Live {
    /// An instance asked for `pairs`, whose first update hasn't run.
    fn new(host: TestHost, pairs: &[&str]) -> Self {
        let wasm = crate::tests::wasm();
        let manifest = read_manifest(&wasm).unwrap();
        let schema = read_settings_schema(&wasm).unwrap().unwrap();
        let approved = host.approved.as_ref().unwrap_or(&manifest.permissions);
        let net = Rc::<RefCell<CannedNet>>::clone(&host.net);
        let services = HostServices::new(host.logs.clone(), Grants::new(&manifest, approved))
            .with_net(&manifest.id, net)
            .for_quotes();
        let link = services.link();
        let limits = achart_host::Limits {
            fuel: FUEL,
            memory_bytes: 64 << 20,
            deadline_ticks: None,
        };
        let runtime = cached_runtime().unwrap();
        let module = runtime.load(&wasm).unwrap();
        let instance = runtime.instantiate(&module, limits, services).unwrap();
        let settings = schema.defaults().encode().unwrap();
        let quotes = PluginQuotes::open(instance, &settings, FUEL, 1, link).unwrap();
        let mut live = Self { host, quotes };
        live.ask(pairs);
        live
    }

    fn ask(&mut self, pairs: &[&str]) {
        let pairs: BTreeSet<String> = ids(pairs).into_iter().collect();
        self.quotes.ask(&pairs).unwrap();
    }

    fn update(&mut self, now: i64) {
        self.quotes.update(seconds(now)).unwrap();
    }

    /// Reports on connection `index`, as the app's network does.
    fn report(&self, index: usize, report: impl FnOnce(&mut SocketEvents)) {
        let mut net = self.host.net.borrow_mut();
        report(net.sockets()[index].events.as_mut().expect("it is open"));
    }

    fn open(&self, index: usize) {
        self.report(index, |events| events.opened("").unwrap());
    }

    fn text(&self, index: usize, text: &str) {
        self.report(index, |events| {
            events.message(SocketMessage::Text(text)).unwrap();
        });
    }

    fn drop_connection(&self, index: usize) {
        let mut net = self.host.net.borrow_mut();
        let events = net.sockets()[index].events.take().expect("it is open");
        events.fail(HostError {
            kind: ErrorKind::Failed,
            message: "connection reset".into(),
        });
    }

    fn connections(&self) -> usize {
        self.host.net.borrow_mut().sockets().len()
    }

    /// What was sent on connection `index`.
    fn sent(&self, index: usize) -> Vec<String> {
        let mut net = self.host.net.borrow_mut();
        let sent = net.sockets()[index].sent.iter();
        sent.map(|message| match message {
            SentMessage::Text(text) => text.clone(),
            SentMessage::Binary(_) => panic!("Kraken takes text"),
        })
        .collect()
    }

    /// The price of `pair`, if there is one.
    fn price(&self, pair: &str) -> Option<f64> {
        match self.quotes.quoted(pair)?.answer {
            QuoteAnswer::Quote(quote) => Some(quote.price),
            QuoteAnswer::Unknown | QuoteAnswer::Refused { .. } => None,
        }
    }
}

/// A ticker of `pair` at `price`.
fn ticker_of(pair: &str, price: &str) -> String {
    format!(
        r#"{{"channel":"ticker","type":"update","data":[{{"symbol":"{pair}","last":{price},"change":1.0}}]}}"#
    )
}

#[test]
fn a_connection_opens_subscribes_quotes_drops_and_opens_again() {
    let mut live = Live::new(TestHost::default(), &["BTC/USD", "ETH/USD"]);
    let both =
        [r#"{"method":"subscribe","params":{"channel":"ticker","symbol":["BTC/USD","ETH/USD"]}}"#];
    live.update(0);
    assert_eq!(live.connections(), 1);
    assert_eq!(live.sent(0), Vec::<String>::new(), "not open yet");
    assert_eq!(live.quotes.connection(), Some(ConnectionState::Connecting));

    live.open(0);
    live.update(1);
    assert_eq!(live.sent(0), both, "both in one message");
    live.text(0, SNAPSHOT);
    live.update(2);
    assert_eq!(live.quotes.connection(), Some(ConnectionState::Connected));
    assert_eq!(live.price("BTC/USD"), Some(46_969.3));
    let licence = live.quotes.quoted("BTC/USD").unwrap().licence;
    let shown_only = Licence {
        export: LicenceRule::Allowed,
        redistribute: LicenceRule::Forbidden,
    };
    assert_eq!(licence, shown_only);
    live.update(3);
    assert_eq!((live.connections(), live.sent(0).len()), (1, 1), "once");

    live.drop_connection(0);
    live.update(4);
    assert_eq!(
        live.quotes.connection(),
        Some(ConnectionState::Reconnecting)
    );
    assert_eq!(live.connections(), 1, "it waits first");
    assert_eq!(live.price("BTC/USD"), Some(46_969.3), "the last one stays");
    live.update(6);
    assert_eq!(live.connections(), 2);
    live.open(1);
    live.update(7);
    assert_eq!(live.sent(1), both, "the whole set again");
    live.text(1, &ticker_of("BTC/USD", "50000.0"));
    live.update(8);
    assert_eq!(live.quotes.connection(), Some(ConnectionState::Connected));
    assert_eq!(live.price("BTC/USD"), Some(50_000.0));

    live.update(37);
    assert_eq!(live.quotes.connection(), Some(ConnectionState::Connected));
    live.update(38);
    assert_eq!(
        live.quotes.connection(),
        Some(ConnectionState::Reconnecting),
        "30 seconds without a heartbeat"
    );
}

#[test]
fn a_changed_set_keeps_the_connection() {
    let mut live = Live::new(TestHost::default(), &["BTC/USD", "ETH/USD"]);
    live.update(0);
    live.open(0);
    live.update(1);
    live.ask(&["ETH/USD", "SOL/USD"]);
    live.update(2);
    assert_eq!((live.connections(), live.sent(0).len()), (1, 3));
    assert!(live.sent(0)[1].contains("unsubscribe") && live.sent(0)[1].contains("BTC/USD"));
}

#[test]
fn a_backlog_is_read_over_several_updates() {
    let mut live = Live::new(TestHost::default(), &["BTC/USD"]);
    live.update(0);
    live.open(0);
    live.update(1);
    let size = u32::try_from(EVENTS_PER_UPDATE).unwrap();
    // `Live` runs the wasm build with `FUEL` for each update, and these messages are as long as
    // Kraken's, so reading all 1,500 in one update would run out of it.
    let ticker = |price: u32| {
        let priced = UPDATE.replace(r#""last":1517.26"#, &format!(r#""last":{price}.5"#));
        priced.replace("ETH/USD", "BTC/USD")
    };
    for price in 1..=3 * size {
        live.text(0, &ticker(price));
    }
    live.update(2);
    let read = |updates: u32| Some(f64::from(updates * size) + 0.5);
    assert_eq!(live.price("BTC/USD"), read(1), "500 of them");
    live.update(3);
    assert_eq!(live.price("BTC/USD"), read(2), "with nothing new to read");
    live.update(4);
    assert_eq!(live.price("BTC/USD"), read(3), "in the end all of it");
}

#[test]
fn without_its_grant_the_instance_ends_and_says_so() {
    let host = TestHost {
        approved: Some(Vec::new()),
        ..TestHost::default()
    };
    let mut live = Live::new(host, &["BTC/USD"]);
    let error = live.quotes.update(seconds(0)).unwrap_err();
    assert!(error.message.contains("ws.kraken.com"), "{error:?}");
}
