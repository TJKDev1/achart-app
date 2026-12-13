use achart_sdk::catalog::{
    CatalogAnswer, CatalogRequest, MAX_PAGE_ENTRIES, Page, TimeUnit, Timeframe,
};

use achart_sdk::host::{ErrorKind, HostError};

use achart_sdk::core::Timestamp;

use super::{decode_cache, encode_cache, entry, page, send_again};
use crate::kraken::{INTERVALS, Pair, parse_asset_pairs};

const ASSET_PAIRS: &str = include_str!("../fixtures/asset_pairs.json");

fn pairs() -> Vec<Pair> {
    parse_asset_pairs(200, ASSET_PAIRS.as_bytes()).unwrap()
}

fn ask(pairs: &[Pair], query: &str, after: Option<&str>, limit: u32) -> Page {
    let request = CatalogRequest {
        query: query.into(),
        after: after.map(|cursor| cursor.as_bytes().to_vec()),
        limit,
    };
    let Ok(CatalogAnswer::Page(page)) = page(pairs, &request) else {
        panic!("{query:?} gives a page");
    };
    page.check_limit(&request).unwrap();
    page
}

fn ids(page: &Page) -> Vec<&str> {
    page.entries.iter().map(|entry| entry.id.as_str()).collect()
}

#[test]
fn an_empty_query_lists_every_pair_alphabetically_in_pages() {
    let pairs = pairs();
    let first = ask(&pairs, "", None, 3);
    assert_eq!(ids(&first), ["AIXBT/USD", "BTC/EUR", "BTC/USD"]);
    assert_eq!(first.next.as_deref(), Some(&b"3"[..]));
    let second = ask(&pairs, "", Some("3"), 3);
    assert_eq!(ids(&second), ["DOGE/USD", "ETH/BTC", "ETH/USD"]);
    let last = ask(&pairs, "", Some("6"), 3);
    assert_eq!(ids(&last), ["USDT/USD"]);
    assert_eq!(last.next, None, "the last page");
    let all = ask(&pairs, "", None, MAX_PAGE_ENTRIES);
    assert_eq!(all.entries.len(), 7);
    assert_eq!(all.next, None);
}

#[test]
fn a_search_finds_v1_and_v2_names_whatever_the_case_and_separator() {
    let pairs = pairs();
    for query in ["btcusd", "BTC/USD", "btc usd"] {
        assert_eq!(ids(&ask(&pairs, query, None, 50)), ["BTC/USD"], "{query:?}");
    }
    for query in ["XBTUSD", "xbt/usd"] {
        assert_eq!(
            ids(&ask(&pairs, query, None, 50)),
            ["BTC/USD", "AIXBT/USD"],
            "{query:?} by its v1 name, then the pair that holds it"
        );
    }
    assert_eq!(
        ids(&ask(&pairs, "doge", None, 50)),
        ["DOGE/USD"],
        "the v2 name"
    );
    assert_eq!(
        ids(&ask(&pairs, "xdg", None, 50)),
        ["DOGE/USD"],
        "the v1 name"
    );
    assert!(ids(&ask(&pairs, "nothing", None, 50)).is_empty());
}

#[test]
fn a_prefix_comes_first_then_the_rest() {
    let pairs = pairs();
    assert_eq!(
        ids(&ask(&pairs, "btc", None, 50)),
        ["BTC/EUR", "BTC/USD", "ETH/BTC"],
        "BTC first, then as the quote"
    );
    assert_eq!(ids(&ask(&pairs, "eth", None, 50)), ["ETH/BTC", "ETH/USD"],);
    assert_eq!(
        ids(&ask(&pairs, "xbt", None, 50)),
        ["BTC/EUR", "BTC/USD", "AIXBT/USD", "ETH/BTC"],
        "XBT starts BTC's v1 names; AIXBT and ETH/XBT hold it"
    );
    let page = ask(&pairs, "usd", None, 2);
    assert_eq!(ids(&page), ["USDT/USD", "AIXBT/USD"], "a prefix first");
    let rest = ask(
        &pairs,
        "usd",
        page.next
            .as_deref()
            .map(|next| std::str::from_utf8(next).unwrap()),
        50,
    );
    assert_eq!(
        ids(&rest),
        ["BTC/USD", "DOGE/USD", "ETH/USD"],
        "the order holds across pages"
    );
}

#[test]
fn a_foreign_cursor_is_refused() {
    let request = CatalogRequest {
        query: String::new(),
        after: Some(b"page two".to_vec()),
        limit: 5,
    };
    assert!(page(&pairs(), &request).is_err());
}

#[test]
fn an_entry_loads_its_pair_in_every_interval_the_default_first() {
    let pair = Pair {
        symbol: "BTC/USD".into(),
        v1: "XBT/USD".into(),
    };
    let entry = entry(&pair);
    assert_eq!(entry.id, "BTC/USD");
    assert_eq!(entry.title, "BTC/USD");
    assert_eq!(entry.detail, "Kraken spot");
    let timeframes: Vec<String> = entry
        .timeframes
        .iter()
        .map(Timeframe::chart_timeframe)
        .collect();
    assert_eq!(
        timeframes,
        ["1h", "1m", "5m", "15m", "30m", "4h", "1d", "1w", "15d"]
    );
    for timeframe in &entry.timeframes {
        assert_eq!(
            timeframe.settings.str("interval"),
            Ok(timeframe.chart_timeframe().as_str()),
            "a timeframe's chart name is its setting"
        );
    }
    assert_eq!(entry.timeframes.len(), INTERVALS.len());
    assert_eq!(entry.timeframes[7].unit, TimeUnit::Weeks);
    let settings = entry.node_settings(None).unwrap();
    assert_eq!(settings.str("pair"), Ok("BTC/USD"));
    assert_eq!(settings.str("interval"), Ok("1h"), "the default interval");
    let encoded = CatalogAnswer::Page(Page {
        entries: vec![entry],
        next: None,
    })
    .encode();
    assert!(encoded.is_ok(), "the entry fits the contract's limits");
}

#[test]
fn only_a_full_bus_sends_an_answer_again() {
    let error = |kind| HostError {
        kind,
        message: String::new(),
    };
    assert!(send_again(&error(ErrorKind::TooLarge)));
    for kind in [ErrorKind::Failed, ErrorKind::Denied, ErrorKind::Malformed] {
        assert!(!send_again(&error(kind)), "{kind:?}");
    }
}

#[test]
fn a_stored_list_reads_back_and_a_damaged_one_doesnt() {
    let pairs = pairs();
    let stored = encode_cache(Timestamp(42), &pairs);
    assert_eq!(
        decode_cache(stored.as_bytes()),
        Some((Timestamp(42), pairs.clone()))
    );
    assert!(stored.len() < 300, "a few bytes a pair: {}", stored.len());
    for damaged in [
        stored.replace("src.kraken pairs 1", "src.kraken pairs 2"),
        stored.replace(" 42\n", " soon\n"),
        stored.replace("BTC/USD XBT/USD", "BTCUSD XBT/USD"),
        stored.replace("BTC/USD XBT/USD", "BTC/USD"),
        String::new(),
    ] {
        assert_eq!(decode_cache(damaged.as_bytes()), None, "{damaged:?}");
    }
    assert_eq!(decode_cache(&[0xff, 0xfe]), None, "not UTF-8");
}
