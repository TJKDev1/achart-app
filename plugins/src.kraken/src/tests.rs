//! The plugin's wasm build, run in the engine's test host: a fake network answers its requests
//! with the fixtures, and the tests report its WebSocket's events. Nothing reaches Kraken.

use achart_host_wasmtime::testing::catalog::{CatalogAnswer, CatalogRequest, Page, Problem};
use achart_host_wasmtime::testing::{
    HttpResponse, NodeLink, Permission, Reply, SentMessage, SocketEvents, SocketMessage,
    TestCatalog, TestHost, check_entry, plugin_catalog_in, plugin_node_in, read_settings_schema,
};
use achart_sdk::core::{
    ColumnSpec, ColumnType, ColumnValues, Graph, Node, NodeDescription, NodeId, Precision,
    Timestamp,
};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError};
use achart_sdk::settings_schema::{FieldKind, ToSchema};
use achart_sdk::{Settings, SettingsCodec};

use crate::bars::bars_schema;
use crate::catalog::{CACHE_FOR, decode_cache};
use crate::kraken::{INTERVALS, Interval};
use crate::terms::market_schema;
use crate::{INTERVAL_CHOICES, SETTINGS, kraken_source, market};

/// Fuel for each request, as the app gives it.
pub(crate) const FUEL: u64 = 100_000_000;
const ID: &str = "src.kraken";
const SECOND: i64 = 1_000_000_000;
/// When the tests' session starts: just after the fixtures' last bar opened.
const START: i64 = 1_794_603_600 * SECOND + 30 * SECOND;

const HISTORY_URL: &str = "https://api.kraken.com/0/public/OHLC?pair=BTC%2FUSD&interval=60";
const OHLC: &str = include_str!("fixtures/ohlc.json");
const UNKNOWN_PAIR: &str = include_str!("fixtures/ohlc_unknown_pair.json");
const RATE_LIMITED: &str = include_str!("fixtures/ohlc_rate_limited.json");
const SUBSCRIBED: &str = include_str!("fixtures/ws_subscribed.json");
const UPDATE: &str = include_str!("fixtures/ws_update.json");
const HEARTBEAT: &str = include_str!("fixtures/ws_heartbeat.json");
const STATUS: &str = include_str!("fixtures/ws_status.json");
const ASSET_PAIRS: &str = include_str!("fixtures/asset_pairs.json");
const ASSET_PAIR: &str = include_str!("fixtures/asset_pair.json");
const TERMS_URL: &str = "https://api.kraken.com/0/public/AssetPairs?pair=BTC%2FUSD";
const ASSET_PAIRS_URL: &str = "https://api.kraken.com/0/public/AssetPairs";

mod silent;
mod terms;

pub(crate) fn wasm() -> Vec<u8> {
    achart_host_wasmtime::build_plugin!().unwrap()
}

fn defaults() -> Settings {
    SETTINGS.to_schema().defaults()
}

/// A response the fake network gives, which it takes as a result.
#[expect(
    clippy::unnecessary_wraps,
    reason = "CannedNet::respond takes a Result"
)]
fn ok(body: &str) -> Result<HttpResponse, HostError> {
    Ok(HttpResponse {
        status: 200,
        headers: Vec::new(),
        body: body.as_bytes().to_vec(),
    })
}

/// A source in a graph, stepped as the app steps it.
struct Run {
    host: TestHost,
    graph: Graph,
    node: NodeId,
    link: NodeLink,
    now: i64,
}

impl Run {
    fn new(host: TestHost, settings: &Settings) -> Self {
        let settings = settings.encode().unwrap();
        let (node, link) = plugin_node_in(&host, &wasm(), &settings, FUEL).unwrap();
        assert!(node.journaled(), "a source with net is journaled");
        let mut graph = Graph::with_seed(1);
        let description = NodeDescription {
            kind: ID.into(),
            settings,
            settings_version: 1,
        };
        let node = graph.add_node(node, description);
        Self {
            host,
            graph,
            node,
            link,
            now: START,
        }
    }

    /// Steps at `seconds` after the start, waking the node if its calls have results or if
    /// `wake`, as the app wakes its sources.
    fn step_at(&mut self, seconds: i64, wake: bool) -> Result<(), String> {
        self.step_ms(seconds * 1_000, wake)
    }

    /// [`step_at`](Self::step_at) to the millisecond.
    fn step_ms(&mut self, millis: i64, wake: bool) -> Result<(), String> {
        self.now = START + millis * 1_000_000;
        if wake || self.link.has_results() {
            self.graph.wake(self.node);
        }
        self.graph
            .step(Timestamp(self.now))
            .map_err(|errors| format!("{errors:?}"))
    }

    /// Steps until the node has nothing more waiting, at the same time.
    fn settle(&mut self, seconds: i64) {
        self.step_at(seconds, true).unwrap();
        for _ in 0..4 {
            if !self.link.has_results() {
                return;
            }
            self.step_at(seconds, false).unwrap();
        }
    }

    /// Reports on connection `index`, as the app's backend would.
    fn report(&self, index: usize, report: impl FnOnce(&mut SocketEvents)) {
        let mut net = self.host.net.borrow_mut();
        let events = net.sockets()[index]
            .events
            .as_mut()
            .expect("the connection is open");
        report(events);
    }

    fn text(&self, index: usize, text: &str) {
        self.report(index, |events| {
            events.message(SocketMessage::Text(text)).unwrap();
        });
    }

    /// Kraken's heartbeat on the newest connection, without which it counts as lost after 30 seconds.
    fn beat(&self) {
        self.text(self.socket_count() - 1, HEARTBEAT);
    }

    fn socket_count(&self) -> usize {
        self.host.net.borrow_mut().sockets().len()
    }

    /// The requests for bars.
    fn requests(&self) -> Vec<String> {
        let mut requests = self.all_requests();
        requests.retain(|url| url != TERMS_URL);
        requests
    }

    fn all_requests(&self) -> Vec<String> {
        self.host
            .net
            .borrow()
            .sent()
            .iter()
            .map(|(_, request)| request.url.to_string())
            .collect()
    }

    /// The bars' times in seconds and closes.
    fn closes(&self) -> Vec<(i64, f64)> {
        self.column("close")
    }

    /// The bars' times in seconds and the values of column `name`.
    fn column(&self, name: &str) -> Vec<(i64, f64)> {
        let output = self.graph.output(self.node.output(0)).expect("an output");
        let ColumnValues::Timestamp(times) = &output.column("time").unwrap().values else {
            panic!("time is a timestamp column");
        };
        let ColumnValues::F64(values) = &output.column(name).unwrap().values else {
            panic!("{name} is an f64 column");
        };
        times
            .iter()
            .map(|time| time.0 / SECOND)
            .zip(values.iter().copied())
            .collect()
    }

    /// The precision column `name` declares.
    fn precision(&self, name: &str) -> Precision {
        let output = self.graph.output(self.node.output(0)).expect("an output");
        output.column(name).unwrap().meta.precision
    }

    /// Breaks the newest connection, as a network failure does.
    fn break_feed(&self) {
        let mut net = self.host.net.borrow_mut();
        let socket = net.sockets().last_mut().expect("a connection");
        let events = socket.events.take().expect("the connection is open");
        events.fail(HostError {
            kind: ErrorKind::Failed,
            message: "connection reset".into(),
        });
    }

    /// Steps by 250 ms from `from_ms` until the node opens a new connection, and returns when.
    fn wait_for_connection(&mut self, from_ms: i64) -> i64 {
        let before = self.socket_count();
        let mut millis = from_ms;
        loop {
            self.step_ms(millis, true).unwrap();
            if self.socket_count() > before {
                return millis;
            }
            assert!(
                millis < from_ms + 120_000,
                "connected again within two minutes"
            );
            millis += 250;
        }
    }

    /// Opens the newest connection and takes the subscription, at `millis`.
    fn subscribe(&mut self, millis: i64) {
        let index = self.socket_count() - 1;
        self.report(index, |events| events.opened("").unwrap());
        self.step_ms(millis, false).unwrap();
        self.text(index, SUBSCRIBED);
    }
}

/// A feed message with one bar of BTC/USD in 1 hour that opens at `begin`.
fn feed_bar(begin: &str, close: f64) -> String {
    format!(
        r#"{{"channel":"ohlc","type":"update","timestamp":"{begin}","data":[{{"symbol":"BTC/USD","open":1.0,"high":{close},"low":1.0,"close":{close},"trades":3,"volume":2.5,"vwap":1.0,"interval_begin":"{begin}","interval":60,"timestamp":"{begin}"}}]}}"#
    )
}

/// Times of the fixtures' hour bars, in seconds: the history's last, and the two after it.
const NINE_PM: i64 = 1_794_603_600;
const TEN_PM: i64 = NINE_PM + 3_600;
const ELEVEN_PM: i64 = TEN_PM + 3_600;

/// A run whose history has come and whose feed is subscribed.
fn live_run() -> Run {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    run.report(0, |events| events.opened("").unwrap());
    run.settle(0);
    run.text(0, SUBSCRIBED);
    run.settle(0);
    run
}

#[test]
fn it_loads_the_history_then_follows_the_forming_bar() {
    let mut run = live_run();
    assert_eq!(run.requests(), [HISTORY_URL], "one history request");
    {
        let mut net = run.host.net.borrow_mut();
        let socket = &net.sockets()[0];
        assert_eq!(socket.request.url.to_string(), "wss://ws.kraken.com/v2");
        assert_eq!(
            socket.sent,
            [SentMessage::Text(
                r#"{"method":"subscribe","params":{"channel":"ohlc","symbol":["BTC/USD"],"interval":60,"snapshot":false}}"#
                    .into()
            )],
            "it subscribes once the socket opens"
        );
    }
    assert_eq!(
        run.closes(),
        [
            (1_794_596_400, 68_993.0),
            (1_794_600_000, 68_844.4),
            (1_794_603_600, 68_322.6)
        ]
    );

    // The forming bar trades; heartbeats and status change nothing.
    run.text(0, HEARTBEAT);
    run.text(0, STATUS);
    run.text(0, UPDATE);
    run.settle(1);
    assert_eq!(run.closes().last(), Some(&(1_794_603_600, 68_390.2)));
    assert_eq!(run.closes().len(), 3, "the last row updated in place");

    // The next hour's first trade.
    let next = UPDATE
        .replace(
            "2026-11-13T21:00:00.000000000Z",
            "2026-11-13T22:00:00.000000000Z",
        )
        .replace("68390.2", "68401.5");
    run.text(0, &next);
    run.settle(3_600);
    assert_eq!(run.closes().len(), 4, "a new bar appended");
    assert_eq!(run.closes().last(), Some(&(1_794_607_200, 68_401.5)));
    assert_eq!(run.requests().len(), 1, "the feed alone, no more requests");
}

/// The app names the step of a changed timeframe by taking it back and making it again, which starts
/// the source three times before it steps. Only the last one may ask Kraken for anything.
#[test]
fn a_source_replaced_before_its_first_step_sends_nothing() {
    let mut run = Run::new(TestHost::default(), &defaults());
    assert!(run.requests().is_empty(), "a start alone sends nothing");
    assert_eq!(run.socket_count(), 0, "and opens nothing");
    run = Run::new(run.host, &defaults());
    run.step_at(0, true).unwrap();
    assert_eq!(run.requests(), [HISTORY_URL], "one request for both");
    assert_eq!(run.socket_count(), 1, "and one connection");
}

#[test]
fn the_history_gives_the_columns_their_decimals() {
    let mut run = live_run();
    assert_eq!(run.requests(), [HISTORY_URL], "no request of their own");
    // From here an append with other metadata would fail the step.
    run.text(0, &feed_bar("2026-11-13T22:00:00.000000000Z", 47_942.0));
    run.settle(3_600);
    assert_eq!(run.closes().last(), Some(&(TEN_PM, 47_942.0)));
    for name in ["open", "high", "low", "close"] {
        assert_eq!(run.precision(name), Precision::Decimals(1), "{name}");
    }
    assert_eq!(
        run.precision("volume"),
        Precision::Decimals(1),
        "167.4 rather than 167.44154039"
    );
}

#[test]
fn bars_from_the_feed_get_their_decimals_once_the_history_comes() {
    // No response is set, so the first history request fails.
    let mut run = Run::new(TestHost::default(), &defaults());
    run.settle(0);
    run.subscribe(0);
    run.text(0, &feed_bar("2026-11-13T21:00:00.000000000Z", 47_942.0));
    run.settle(0);
    assert_eq!(run.closes(), [(NINE_PM, 47_942.0)]);
    assert_eq!(run.precision("close"), Precision::Auto);

    run.host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    run.settle(2);
    assert_eq!(run.closes().len(), 3);
    assert_eq!(run.closes().last(), Some(&(NINE_PM, 47_942.0)));
    assert_eq!(run.precision("close"), Precision::Decimals(1));
}

#[test]
fn it_reconnects_with_backoff_and_fills_the_gap() {
    let mut run = live_run();
    run.report(0, |events| {
        events.message(SocketMessage::Text(HEARTBEAT)).unwrap();
    });
    // The connection breaks.
    {
        let mut net = run.host.net.borrow_mut();
        let events = net.sockets()[0].events.take().unwrap();
        events.fail(HostError {
            kind: ErrorKind::Failed,
            message: "connection reset".into(),
        });
    }
    run.settle(10);
    assert_eq!(
        run.socket_count(),
        1,
        "no new connection within the backoff"
    );
    run.step_at(10, true).unwrap();
    assert_eq!(run.socket_count(), 1, "still waiting");
    run.step_at(12, true).unwrap();
    assert_eq!(
        run.socket_count(),
        2,
        "a new connection after the first wait"
    );

    // The gap fill asks for the bars from the interval before the last one.
    let since = format!("{HISTORY_URL}&since={}", 1_794_603_600 - 3_600);
    let filled = OHLC.replace(
        r#"[1794603600,"68844.4","68844.4","68012.1","68322.6","68237.8","195.78506258",8276]"#,
        r#"[1794603600,"68844.4","68844.4","68012.1","68300.0","68237.8","195.78506258",8276],
[1794607200,"68300.0","68500.0","68200.0","68450.0","68350.0","12.5",900]"#,
    );
    run.host.net.borrow_mut().respond(&since, ok(&filled));
    run.report(1, |events| events.opened("").unwrap());
    run.settle(12);
    run.text(1, SUBSCRIBED);
    run.settle(12);
    run.settle(14);
    assert_eq!(run.requests(), [HISTORY_URL.to_owned(), since]);
    assert_eq!(
        run.closes().get(2..),
        Some(&[(1_794_603_600, 68_300.0), (1_794_607_200, 68_450.0)][..]),
        "the missed bar corrected and the next added"
    );
}

#[test]
fn kraken_closing_the_feed_waits_five_seconds() {
    let mut run = live_run();
    {
        let mut net = run.host.net.borrow_mut();
        let events = net.sockets()[0].events.take().unwrap();
        events.closed(1001, "maintenance");
    }
    run.settle(1);
    for seconds in [2, 4, 5] {
        run.step_at(seconds, true).unwrap();
        assert_eq!(run.socket_count(), 1, "waiting at {seconds} s");
    }
    run.step_at(7, true).unwrap();
    assert_eq!(run.socket_count(), 2, "connected again after 5 s");
}

#[test]
fn a_failed_history_request_is_tried_again_later() {
    let host = TestHost::default();
    let mut run = Run::new(host, &defaults());
    // No response is set, so the request fails as an unreachable host does.
    run.settle(0);
    assert_eq!(run.requests().len(), 1);
    run.step_at(0, true).unwrap();
    assert_eq!(run.requests().len(), 1, "not again at once");
    run.host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    run.settle(2);
    assert_eq!(run.requests().len(), 2, "again after the backoff");
    assert_eq!(run.closes().len(), 3);
}

#[test]
fn a_feed_that_drops_before_the_history_loads_still_gets_all_of_it() {
    let mut run = Run::new(TestHost::default(), &defaults());
    // The first request fails, the feed sends a bar, and the feed drops before the next try.
    run.settle(0);
    run.report(0, |events| events.opened("").unwrap());
    run.step_ms(0, false).unwrap();
    run.text(0, SUBSCRIBED);
    run.text(0, &feed_bar("2026-11-13T22:00:00.000000000Z", 2.0));
    run.step_ms(50, false).unwrap();
    assert_eq!(run.closes(), [(TEN_PM, 2.0)]);
    run.break_feed();
    run.step_ms(100, false).unwrap();
    assert_eq!(run.requests(), [HISTORY_URL], "not tried again yet");

    run.host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    run.settle(3);
    assert_eq!(
        run.requests(),
        [HISTORY_URL; 2],
        "all of it, not since the bar"
    );
    let times: Vec<_> = run.closes().into_iter().map(|(time, _)| time).collect();
    let history = [NINE_PM - 7_200, NINE_PM - 3_600, NINE_PM];
    assert_eq!(times, [&history[..], &[TEN_PM]].concat());
}

#[test]
fn an_unknown_pair_fails_the_node_with_krakens_reason() {
    let host = TestHost::default();
    let url = "https://api.kraken.com/0/public/OHLC?pair=NOPE%2FUSD&interval=60";
    host.net.borrow_mut().respond(url, ok(UNKNOWN_PAIR));
    let mut run = Run::new(host, &defaults().with("pair", "nope/usd"));
    run.step_at(0, true).unwrap();
    let error = run.step_at(0, false).unwrap_err();
    assert!(error.contains("EQuery:Unknown asset pair"), "{error}");
    let error = run.step_at(60, true).unwrap_err();
    assert!(
        error.contains("EQuery:Unknown asset pair"),
        "still: {error}"
    );
    assert_eq!(run.requests().len(), 1, "it doesn't ask again");
}

#[test]
fn without_its_grant_the_node_says_so() {
    let host = TestHost {
        approved: Some(Vec::new()),
        ..TestHost::default()
    };
    let mut run = Run::new(host, &defaults());
    let error = run.step_at(0, true).unwrap_err();
    assert!(error.contains("isn't granted"), "{error}");
    assert!(run.requests().is_empty(), "nothing sent");
}

#[test]
fn it_asks_for_exactly_krakens_two_hosts() {
    let both = Permission::Net(vec!["api.kraken.com".into(), "ws.kraken.com".into()]);
    let host = TestHost {
        approved: Some(vec![both]),
        ..TestHost::default()
    };
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    assert_eq!(run.closes().len(), 3, "the two hosts are all it needs");
    assert_eq!(run.socket_count(), 1);

    // A grant of one host doesn't cover a request for two, so the node gets no network.
    let host = TestHost {
        approved: Some(vec![Permission::Net(vec!["api.kraken.com".into()])]),
        ..TestHost::default()
    };
    let mut run = Run::new(host, &defaults());
    assert!(run.step_at(0, true).is_err());
}

#[test]
fn the_module_declares_the_schema_its_code_reads() {
    let schema = read_settings_schema(&wasm()).unwrap();
    assert_eq!(schema, Some(SETTINGS.to_schema()));
    assert!(
        kraken_source(&defaults()).is_ok(),
        "the defaults build a source"
    );
    let (pair, interval) = market(&defaults()).unwrap();
    assert_eq!(pair, "BTC/USD");
    assert_eq!(interval.minutes, 60);
}

#[test]
fn the_host_and_the_node_refuse_bad_settings() {
    let wasm = wasm();
    let bad_interval = defaults().with("interval", "2h").encode().unwrap();
    let Err(refusal) = plugin_node_in(&TestHost::default(), &wasm, &bad_interval, FUEL) else {
        panic!("a bad interval was accepted");
    };
    assert!(refusal.message.contains("interval"), "{}", refusal.message);
    for pair in ["BTCUSD", "", "BTC/USD/EUR"] {
        let settings = defaults().with("pair", pair);
        let Err(message) = kraken_source(&settings) else {
            panic!("{pair:?} was accepted");
        };
        assert!(message.contains("pair"), "{message}");
    }
    assert!(kraken_source(&Settings::new()).is_err(), "missing settings");
}

/// The rules of the settings lint (#28) that this schema can show: inputs only, labels of 1 to
/// 3 words in sentence case, unique, and an interval choice for each interval Kraken serves.
#[test]
fn the_settings_pass_the_schema_rules() {
    let fields: Vec<_> = SETTINGS
        .groups
        .iter()
        .flat_map(|group| group.fields)
        .collect();
    let mut labels = Vec::new();
    for field in &fields {
        labels.push(field.label);
        if let FieldKind::Choice { options, .. } = field.kind {
            labels.extend(options.iter().map(|option| option.label));
        }
    }
    for label in &labels {
        let words = label.split_whitespace().count();
        assert!((1..=3).contains(&words), "{label:?} has 1 to 3 words");
        let mut rest = label.chars().skip(1);
        assert!(
            rest.all(|character| !character.is_uppercase()),
            "{label:?} is in sentence case"
        );
    }
    let names: Vec<&str> = fields.iter().map(|field| field.label).collect();
    assert_eq!(names, ["Pair", "Interval"], "unique, and only inputs");
    let values: Vec<&str> = INTERVAL_CHOICES.iter().map(|choice| choice.value).collect();
    let served: Vec<&str> = INTERVALS.iter().map(|interval| interval.setting).collect();
    assert_eq!(values, served, "a choice for each interval, in order");
    for value in values {
        assert!(Interval::from_setting(value).is_some(), "{value}");
    }
}

/// The catalog of the wasm build, with the fixtures' pairs.
struct CatalogRun {
    host: TestHost,
    catalog: TestCatalog,
    now: i64,
}

impl CatalogRun {
    fn new(host: TestHost) -> Self {
        Self::at(host, 0)
    }

    /// A catalog whose first update is just after `now`.
    fn at(host: TestHost, now: i64) -> Self {
        let settings = defaults().encode().unwrap();
        let catalog = plugin_catalog_in(&host, &wasm(), &settings, FUEL, 5).unwrap();
        Self { host, catalog, now }
    }

    /// When the stored list says it was fetched.
    fn stored_at(&self) -> Option<i64> {
        let storage = self.host.catalog_storage.borrow();
        let stored = storage.get(ID, "pairs")?;
        decode_cache(stored).map(|(at, _pairs)| at.0)
    }

    fn send(&self, request: &CatalogRequest) -> Reply {
        self.host
            .bus
            .call_catalog(ID, achart_sdk::catalog::SERVICE, request.encode().unwrap())
            .unwrap()
    }

    /// Delivers, updates the catalog while it has work, and delivers again, as the app's step
    /// does.
    fn step(&mut self) {
        let _unreached = self.host.bus.deliver();
        while self.catalog.has_work() {
            self.now += 1;
            self.catalog.update(Timestamp(self.now)).unwrap();
            let _unreached = self.host.bus.deliver();
        }
    }

    fn ask(&mut self, query: &str, after: Option<Vec<u8>>, limit: u32) -> CatalogAnswer {
        let request = CatalogRequest {
            query: query.into(),
            after,
            limit,
        };
        let reply = self.send(&request);
        self.step();
        let answer = reply.take().expect("an answer after the step").unwrap();
        let answer = CatalogAnswer::decode(&answer.message).unwrap();
        if let CatalogAnswer::Page(page) = &answer {
            page.check_limit(&request).unwrap();
        }
        answer
    }

    fn page(&mut self, query: &str, after: Option<Vec<u8>>, limit: u32) -> Page {
        let CatalogAnswer::Page(page) = self.ask(query, after, limit) else {
            panic!("{query:?} gives a page");
        };
        page
    }
}

fn ids(page: &Page) -> Vec<&str> {
    page.entries.iter().map(|entry| entry.id.as_str()).collect()
}

#[test]
fn the_catalog_pages_and_searches_krakens_pairs() {
    let host = TestHost::default();
    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut run = CatalogRun::new(host);
    let first = run.page("", None, 4);
    assert_eq!(ids(&first), ["AIXBT/USD", "BTC/EUR", "BTC/USD", "DOGE/USD"]);
    let rest = run.page("", first.next.clone(), 4);
    assert_eq!(ids(&rest), ["ETH/BTC", "ETH/USD", "USDT/USD"]);
    assert_eq!(rest.next, None);
    assert_eq!(ids(&run.page("btc usd", None, 10)), ["BTC/USD"]);
    assert_eq!(
        run.host.net.borrow().sent().len(),
        1,
        "the list is fetched once"
    );

    let schema = SETTINGS.to_schema();
    for entry in &first.entries {
        assert_eq!(check_entry(&schema, entry), Ok(()), "{}", entry.id);
    }
}

#[test]
fn a_catalog_without_its_grant_answers_denied() {
    let host = TestHost {
        approved: Some(Vec::new()),
        ..TestHost::default()
    };
    let mut run = CatalogRun::new(host);
    let CatalogAnswer::Problem { problem, message } = run.ask("", None, 10) else {
        panic!("a refused fetch is a problem");
    };
    assert_eq!(problem, Problem::Denied);
    assert!(message.contains("api.kraken.com"), "{message}");
}

#[test]
fn a_failed_list_answers_unavailable_and_the_next_request_tries_again() {
    let mut run = CatalogRun::new(TestHost::default());
    let CatalogAnswer::Problem { problem, .. } = run.ask("btc", None, 10) else {
        panic!("no list is a problem");
    };
    assert_eq!(problem, Problem::Unavailable);
    run.host
        .net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    assert_eq!(
        ids(&run.page("btc", None, 10)),
        ["BTC/EUR", "BTC/USD", "ETH/BTC"]
    );
    // Once when the store held no list, once for the second request.
    assert_eq!(run.host.net.borrow().sent().len(), 2, "fetched again");
}

/// Breaks the feed of `run` and connects again once the backoff allows, stepping by 50 ms.
/// Returns when, in milliseconds after the start.
fn reconnect(run: &mut Run, from_ms: i64) -> i64 {
    {
        let mut net = run.host.net.borrow_mut();
        let events = net.sockets()[0].events.take().unwrap();
        events.fail(HostError {
            kind: ErrorKind::Failed,
            message: "connection reset".into(),
        });
    }
    let mut millis = from_ms;
    while run.socket_count() < 2 {
        assert!(
            millis < from_ms + 2_000,
            "connected again within the first wait"
        );
        run.step_ms(millis, true).unwrap();
        millis += 50;
    }
    let at = millis - 50;
    run.report(1, |events| events.opened("").unwrap());
    run.step_ms(at, false).unwrap();
    run.text(1, SUBSCRIBED);
    run.step_ms(at, false).unwrap();
    at
}

#[test]
fn history_requests_are_a_second_apart() {
    let mut run = live_run();
    // The feed breaks at once, so the reconnect comes within a second of the first request.
    let at = reconnect(&mut run, 0);
    assert!(at < 1_000, "the first wait is under a second here: {at} ms");
    assert_eq!(
        run.requests().len(),
        1,
        "not within a second of the last request"
    );
    run.step_ms(1_000, true).unwrap();
    assert_eq!(
        run.requests().len(),
        2,
        "the gap fill a second after the first"
    );
}

#[test]
fn a_gap_the_history_cant_fill_replaces_the_bars() {
    let mut run = live_run();
    // Days later, Kraken's newest bars start well after the last one the node has.
    let since = format!("{HISTORY_URL}&since={}", 1_794_603_600 - 3_600);
    let later = r#"{"error":[],"result":{"BTC/USD":[
[1795000000,"1","2","0.5","1.5","1","10",5],
[1795003600,"1.5","2","1","1.8","1.6","11",6]],"last":1795000000}}"#;
    run.host.net.borrow_mut().respond(&since, ok(later));
    let at = reconnect(&mut run, 10_000);
    run.step_ms(at + 1_000, true).unwrap();
    run.step_ms(at + 1_000, false).unwrap();
    assert_eq!(
        run.closes(),
        [(1_795_000_000, 1.5), (1_795_003_600, 1.8)],
        "only the new bars"
    );
}

#[test]
fn history_that_starts_right_after_the_last_bar_joins_it() {
    let mut run = live_run();
    let since = format!("{HISTORY_URL}&since={}", 1_794_603_600 - 3_600);
    let next = r#"{"error":[],"result":{"BTC/USD":[
[1794607200,"1","2","0.5","1.5","1","10",5]],"last":1794607200}}"#;
    run.host.net.borrow_mut().respond(&since, ok(next));
    let at = reconnect(&mut run, 10_000);
    run.step_ms(at + 1_000, true).unwrap();
    run.step_ms(at + 1_000, false).unwrap();
    assert_eq!(run.closes().len(), 4, "the three bars and the next");
}

#[test]
fn the_node_is_a_journaled_source_of_bars() {
    let node = kraken_source(&defaults()).unwrap();
    assert!(node.inputs().is_empty());
    let outputs = node.outputs();
    assert_eq!(outputs, [bars_schema(), market_schema()]);
    let names: Vec<&str> = outputs[0]
        .columns
        .iter()
        .map(|column: &ColumnSpec| column.name.as_str())
        .collect();
    assert_eq!(names, ["time", "open", "high", "low", "close", "volume"]);
    assert_eq!(outputs[0].key, Some(ColumnType::Timestamp));
    assert!(
        node.journaled(),
        "a replay reads Kraken's bars from the journal"
    );
    assert_eq!(
        node.live_window(),
        3_660 * 1_000_000_000,
        "an hour's bar plus a minute of delay"
    );
}

#[test]
fn the_gap_fill_starts_from_the_last_bar_before_the_break() {
    let mut run = live_run();
    run.break_feed();
    let at = run.wait_for_connection(10_000);
    // The new feed's first bar comes with the subscription, before the fill is asked for.
    run.subscribe(at);
    run.text(1, &feed_bar("2026-11-13T23:00:00.000000000Z", 2.0));
    let since = format!("{HISTORY_URL}&since={}", NINE_PM - 3_600);
    let fill = format!(
        r#"{{"error":[],"result":{{"BTC/USD":[
[{NINE_PM},"68844.4","68844.4","68012.1","68300.0","68237.8","195.78506258",8276],
[{TEN_PM},"68300.0","68500.0","68200.0","68450.0","68350.0","12.5",900],
[{ELEVEN_PM},"68450.0","68460.0","68440.0","68455.0","68450.0","0.5",9]],"last":{TEN_PM}}}}}"#
    );
    run.host.net.borrow_mut().respond(&since, ok(&fill));
    run.step_ms(at, false).unwrap();
    assert_eq!(
        run.requests().last(),
        Some(&since),
        "from the bar before the break"
    );
    // Another feed bar arrives before the fill's answer is read.
    run.text(1, &feed_bar("2026-11-13T23:00:00.000000000Z", 2.5));
    run.settle(at / 1_000 + 1);
    assert_eq!(
        run.closes().get(2..),
        Some(&[(NINE_PM, 68_300.0), (TEN_PM, 68_450.0), (ELEVEN_PM, 2.5)][..]),
        "the missed bar filled, and the feed's newer bar kept"
    );
}

#[test]
fn a_gap_past_the_history_keeps_the_new_feeds_bars() {
    let mut run = live_run();
    run.break_feed();
    let at = run.wait_for_connection(10_000);
    run.subscribe(at);
    let later = 1_795_000_000;
    let newest = later + 7_200;
    run.text(1, &feed_bar("2026-11-18T13:06:40.000000000Z", 9.0));
    let since = format!("{HISTORY_URL}&since={}", NINE_PM - 3_600);
    let history = format!(
        r#"{{"error":[],"result":{{"BTC/USD":[
[{later},"1","2","0.5","1.5","1","10",5],
[{},"1.5","2","1","1.8","1.6","11",6],
[{newest},"1.8","2","1","1.9","1.6","11",6]],"last":{later}}}}}"#,
        later + 3_600
    );
    run.host.net.borrow_mut().respond(&since, ok(&history));
    run.step_ms(at, false).unwrap();
    assert_eq!(run.requests().last(), Some(&since));
    run.settle(at / 1_000 + 1);
    assert_eq!(
        run.closes(),
        [(later, 1.5), (later + 3_600, 1.8), (newest, 9.0)],
        "the bars before the gap go, the feed's bar stays"
    );
}

#[test]
fn history_never_overwrites_a_bar_the_feed_sent() {
    // The first history request fails, and the feed sends the forming bar before the second
    // history's answer is read.
    let mut run = Run::new(TestHost::default(), &defaults());
    run.settle(0);
    run.report(0, |events| events.opened("").unwrap());
    run.text(0, SUBSCRIBED);
    run.text(0, UPDATE);
    run.settle(0);
    run.host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    run.settle(2);
    assert_eq!(run.requests().len(), 2);
    assert_eq!(
        run.closes().last(),
        Some(&(NINE_PM, 68_390.2)),
        "the feed's close, not the history's 68322.6"
    );
    assert_eq!(run.closes().len(), 3);
}

#[test]
fn intervals_without_trades_get_flat_bars() {
    let mut run = live_run();
    run.text(0, &feed_bar("2026-11-13T23:00:00.000000000Z", 2.0));
    run.settle(1);
    assert_eq!(
        run.closes().get(2..),
        Some(&[(NINE_PM, 68_322.6), (TEN_PM, 68_322.6), (ELEVEN_PM, 2.0)][..]),
        "10 pm had no trades, so it stays at 9 pm's close"
    );
    assert_eq!(run.column("volume").get(3), Some(&(TEN_PM, 0.0)));
    assert_eq!(run.column("open").get(3), Some(&(TEN_PM, 68_322.6)));
    assert_eq!(run.column("high").get(3), Some(&(TEN_PM, 68_322.6)));
    assert_eq!(run.column("low").get(3), Some(&(TEN_PM, 68_322.6)));
}

#[test]
fn a_feed_that_drops_after_each_subscription_backs_off() {
    let mut run = live_run();
    let mut millis = 0;
    let mut waits = Vec::new();
    for _ in 0..5 {
        run.break_feed();
        let at = run.wait_for_connection(millis);
        waits.push(at - millis);
        run.subscribe(at);
        run.step_ms(at, false).unwrap();
        // Each subscription holds for 59 seconds, short of the minute that would count.
        millis = at + 59_000;
        run.beat();
        run.step_ms(millis, true).unwrap();
    }
    assert!(
        waits[4] >= 6_000,
        "the fifth wait still doubles, though each subscription was taken: {waits:?}"
    );

    // A subscription that holds for a minute starts the waits over.
    run.beat();
    run.step_ms(millis + 61_000, true).unwrap();
    run.break_feed();
    let at = run.wait_for_connection(millis + 61_000);
    assert!(
        at - (millis + 61_000) <= 1_000,
        "the first wait again: {} ms",
        at - millis - 61_000
    );
}

#[test]
fn a_throttled_history_waits_five_seconds() {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(RATE_LIMITED));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    assert_eq!(run.requests().len(), 1);
    run.host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    run.step_ms(4_900, true).unwrap();
    assert_eq!(run.requests().len(), 1, "not before five seconds");
    run.settle(5);
    assert_eq!(run.requests().len(), 2);
    assert_eq!(run.closes().len(), 3);
}

#[test]
fn a_v1_pair_name_loads_its_v2_pair() {
    let (pair, _interval) = market(&defaults().with("pair", "xbt/usd")).unwrap();
    assert_eq!(pair, "BTC/USD");
}

#[test]
fn the_catalog_stores_the_list_and_reads_it_next_time() {
    let host = TestHost::default();
    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut first = CatalogRun::new(host.clone());
    assert_eq!(first.page("", None, 50).entries.len(), 7);
    assert!(first.stored_at().is_some(), "stored when it was fetched");

    // The picker closes, and opens again 23 hours later: the stored list answers, with no
    // request.
    drop(first);
    let mut second = CatalogRun::at(host.clone(), 23 * 3_600 * SECOND);
    assert_eq!(
        ids(&second.page("btc", None, 10)),
        ["BTC/EUR", "BTC/USD", "ETH/BTC"]
    );
    assert_eq!(host.net.borrow().sent().len(), 1, "fetched once");
}

#[test]
fn a_list_older_than_a_day_answers_while_a_new_one_comes() {
    let host = TestHost::default();
    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut first = CatalogRun::new(host.clone());
    let _page = first.page("", None, 5);
    let stored = first.stored_at();
    drop(first);
    let down = HttpResponse {
        status: 503,
        headers: Vec::new(),
        body: b"down".to_vec(),
    };
    host.net.borrow_mut().respond(ASSET_PAIRS_URL, Ok(down));
    let mut stale = CatalogRun::at(host.clone(), CACHE_FOR + 10);
    assert_eq!(
        stale.page("", None, 50).entries.len(),
        7,
        "the old list still answers"
    );
    assert_eq!(
        host.net.borrow().sent().len(),
        2,
        "and a new one was asked for"
    );
    assert_eq!(
        stale.stored_at(),
        stored,
        "a failed fetch keeps the old copy"
    );
    drop(stale);

    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut refreshed = CatalogRun::at(host.clone(), CACHE_FOR + 100);
    let _page = refreshed.page("", None, 5);
    assert!(
        refreshed.stored_at().is_some_and(|at| at > CACHE_FOR + 100),
        "the new list is stored"
    );
}

#[test]
fn a_catalog_without_storage_fetches_each_time() {
    let host = TestHost {
        approved: Some(vec![Permission::Net(vec![
            "api.kraken.com".into(),
            "ws.kraken.com".into(),
        ])]),
        ..TestHost::default()
    };
    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut run = CatalogRun::new(host.clone());
    assert_eq!(run.page("", None, 50).entries.len(), 7);
    assert_eq!(run.stored_at(), None);
}

#[test]
fn a_list_exactly_a_day_old_is_fetched_again() {
    let host = TestHost::default();
    host.net
        .borrow_mut()
        .respond(ASSET_PAIRS_URL, ok(ASSET_PAIRS));
    let mut first = CatalogRun::new(host.clone());
    let _page = first.page("", None, 5);
    let stored = first.stored_at().unwrap();
    drop(first);
    // The catalog's first update comes a step after `at`, a day after the list was fetched.
    let mut later = CatalogRun::at(host.clone(), stored + CACHE_FOR - 1);
    let _page = later.page("", None, 5);
    assert_eq!(host.net.borrow().sent().len(), 2, "a day old is old");
}

#[test]
fn a_subscription_long_after_the_history_fills_what_came_between() {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    // The socket only opens two hours later, in the 11 pm interval.
    let since = format!("{HISTORY_URL}&since={}", NINE_PM - 3_600);
    run.host.net.borrow_mut().respond(&since, ok(OHLC));
    run.report(0, |events| events.opened("").unwrap());
    run.text(0, SUBSCRIBED);
    run.settle(7_200);
    assert_eq!(run.requests(), [HISTORY_URL.to_owned(), since]);
}

#[test]
fn flat_bars_follow_each_trade_in_one_update() {
    let mut run = live_run();
    // Two trades arrive together: 11 pm, then 2 am, with no trades at 10 pm, midnight or 1 am.
    run.text(0, &feed_bar("2026-11-13T23:00:00.000000000Z", 2.0));
    run.text(0, &feed_bar("2026-11-14T02:00:00.000000000Z", 3.0));
    run.settle(1);
    assert_eq!(
        run.closes().get(3..),
        Some(
            &[
                (TEN_PM, 68_322.6),
                (ELEVEN_PM, 2.0),
                (ELEVEN_PM + 3_600, 2.0),
                (ELEVEN_PM + 7_200, 2.0),
                (ELEVEN_PM + 10_800, 3.0)
            ][..]
        ),
        "each gap flat at the close before it"
    );
}

#[test]
fn the_node_reports_how_its_connection_stands_as_it_changes() {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    assert_eq!(
        run.link.connection(),
        None,
        "no report before the first update"
    );
    run.settle(0);
    assert_eq!(
        run.link.connection(),
        Some(ConnectionState::Connecting),
        "the history alone isn't a connection"
    );
    run.report(0, |events| events.opened("").unwrap());
    run.settle(0);
    assert_eq!(
        run.link.connection(),
        Some(ConnectionState::Connecting),
        "an open socket isn't connected until Kraken takes the subscription"
    );
    run.text(0, SUBSCRIBED);
    run.settle(0);
    assert_eq!(run.link.connection(), Some(ConnectionState::Connected));
    run.break_feed();
    run.settle(1);
    assert_eq!(run.link.connection(), Some(ConnectionState::Reconnecting));
    let millis = run.wait_for_connection(1_000);
    run.subscribe(millis);
    run.settle(millis / 1_000 + 1);
    assert_eq!(
        run.link.connection(),
        Some(ConnectionState::Connected),
        "connected again once the new subscription holds"
    );
}

#[test]
fn an_unknown_pair_reports_an_error() {
    let host = TestHost::default();
    let url = "https://api.kraken.com/0/public/OHLC?pair=NOPE%2FUSD&interval=60";
    host.net.borrow_mut().respond(url, ok(UNKNOWN_PAIR));
    let mut run = Run::new(host, &defaults().with("pair", "nope/usd"));
    run.step_at(0, true).unwrap();
    let _failed = run.step_at(0, false).unwrap_err();
    assert_eq!(run.link.connection(), Some(ConnectionState::Error));
}

#[test]
fn a_first_connection_that_fails_reports_reconnecting_while_it_waits() {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    assert_eq!(run.link.connection(), Some(ConnectionState::Connecting));
    let sent = run.requests().len();
    run.break_feed();
    run.settle(0);
    assert_eq!(
        run.link.connection(),
        Some(ConnectionState::Reconnecting),
        "the first try ended, so it waits to try again"
    );
    assert_eq!(run.requests().len(), sent, "reporting sends nothing");
    assert_eq!(
        run.socket_count(),
        1,
        "no new connection within the backoff"
    );
}
