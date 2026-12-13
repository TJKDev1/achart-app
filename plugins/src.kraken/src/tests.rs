//! The plugin's wasm build, run in the engine's test host: a fake network answers its requests
//! with the fixtures, and the tests report its WebSocket's events. Nothing reaches Kraken.

use achart_host_wasmtime::testing::catalog::{CatalogAnswer, CatalogRequest, Page, Problem};
use achart_host_wasmtime::testing::{
    HttpResponse, NodeLink, Permission, Reply, SentMessage, SocketEvents, SocketMessage,
    TestCatalog, TestHost, check_entry, plugin_catalog_in, plugin_node_in, read_settings_schema,
};
use achart_sdk::core::{
    ColumnSpec, ColumnType, ColumnValues, Graph, Node, NodeDescription, NodeId, Timestamp,
};
use achart_sdk::host::{ErrorKind, HostError};
use achart_sdk::settings_schema::{FieldKind, ToSchema};
use achart_sdk::{Settings, SettingsCodec};

use crate::bars::bars_schema;
use crate::kraken::{INTERVALS, Interval};
use crate::{INTERVAL_CHOICES, SETTINGS, kraken_source, market};

const FUEL: u64 = 100_000_000;
const ID: &str = "src.kraken";
const SECOND: i64 = 1_000_000_000;
/// When the tests' session starts: just after the fixtures' last bar opened.
const START: i64 = 1_794_603_600 * SECOND + 30 * SECOND;

const HISTORY_URL: &str = "https://api.kraken.com/0/public/OHLC?pair=BTC%2FUSD&interval=60";
const OHLC: &str = include_str!("fixtures/ohlc.json");
const UNKNOWN_PAIR: &str = include_str!("fixtures/ohlc_unknown_pair.json");
const SUBSCRIBED: &str = include_str!("fixtures/ws_subscribed.json");
const UPDATE: &str = include_str!("fixtures/ws_update.json");
const HEARTBEAT: &str = include_str!("fixtures/ws_heartbeat.json");
const STATUS: &str = include_str!("fixtures/ws_status.json");
const ASSET_PAIRS: &str = include_str!("fixtures/asset_pairs.json");
const ASSET_PAIRS_URL: &str = "https://api.kraken.com/0/public/AssetPairs";

fn wasm() -> Vec<u8> {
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

    fn socket_count(&self) -> usize {
        self.host.net.borrow_mut().sockets().len()
    }

    fn requests(&self) -> Vec<String> {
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
        let output = self.graph.output(self.node.output(0)).expect("an output");
        let ColumnValues::Timestamp(times) = &output.column("time").unwrap().values else {
            panic!("time is a timestamp column");
        };
        let ColumnValues::F64(closes) = &output.column("close").unwrap().values else {
            panic!("close is an f64 column");
        };
        times
            .iter()
            .map(|time| time.0 / SECOND)
            .zip(closes.iter().copied())
            .collect()
    }
}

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
        let settings = defaults().encode().unwrap();
        let catalog = plugin_catalog_in(&host, &wasm(), &settings, FUEL, 5).unwrap();
        Self {
            host,
            catalog,
            now: 0,
        }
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
    // Once when it was built, once for the first request and once for the second.
    assert_eq!(run.host.net.borrow().sent().len(), 3, "fetched again");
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
    assert_eq!(outputs, [bars_schema()]);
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
