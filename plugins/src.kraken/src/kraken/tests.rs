use achart_sdk::core::Timestamp;

use super::{
    Bar, Decimals, INTERVALS, Interval, MAX_PAIR_BYTES, Message, Pair, Refusal, Terms,
    decimal_step, ohlc_url, pair_name, parse_asset_pairs, parse_message, parse_ohlc, parse_terms,
    rfc3339, subscribe_message, terms_url, v2_symbol,
};

const OHLC: &str = include_str!("../fixtures/ohlc.json");
const UNKNOWN_PAIR: &str = include_str!("../fixtures/ohlc_unknown_pair.json");
const RATE_LIMITED: &str = include_str!("../fixtures/ohlc_rate_limited.json");
const SUBSCRIBED: &str = include_str!("../fixtures/ws_subscribed.json");
const REFUSED: &str = include_str!("../fixtures/ws_refused.json");
const UPDATE: &str = include_str!("../fixtures/ws_update.json");
const HEARTBEAT: &str = include_str!("../fixtures/ws_heartbeat.json");
const STATUS: &str = include_str!("../fixtures/ws_status.json");
const ASSET_PAIRS: &str = include_str!("../fixtures/asset_pairs.json");

fn hour() -> Interval {
    Interval::from_setting("1h").unwrap()
}

fn seconds(seconds: i64) -> Timestamp {
    Timestamp(seconds * 1_000_000_000)
}

#[test]
fn the_ohlc_answer_gives_bars_dated_when_they_open() {
    let bars = parse_ohlc(200, OHLC.as_bytes()).unwrap().bars;
    assert_eq!(bars.len(), 3);
    assert_eq!(
        bars[0],
        Bar {
            time: seconds(1_794_596_400),
            open: 68_925.4,
            high: 69_058.1,
            low: 68_809.2,
            close: 68_993.0,
            volume: 67.558_539_36,
        },
        "the volume, not the vwap, and the time in nanoseconds"
    );
    assert_eq!(bars[2].time, seconds(1_794_603_600), "oldest first");
}

#[test]
fn the_ohlc_answer_says_how_many_decimals_the_pair_has() {
    let decimals = |rows: &str| {
        let answer = format!(r#"{{"error":[],"result":{{"A/B":[{rows}],"last":1}}}}"#);
        parse_ohlc(200, answer.as_bytes()).unwrap().decimals
    };
    let written = |price, volume| Some(Decimals { price, volume });
    let cases = [
        (
            "trailing zeros count, and the vwap doesn't",
            r#"[1,"47942.0","47942.0","47942.0","47942.0","47942.123","2.00000000",1]"#,
            written(1, 8),
        ),
        (
            "whole prices",
            r#"[1,"7271438","7271438","7271438","7271438","7271438","0.05568",1]"#,
            written(0, 5),
        ),
        (
            "the most of any bar",
            r#"[1,"1","1","1","1.25","1","1.5",1],[2,"1","1","1","1.5","1","1.125",1]"#,
            written(2, 3),
        ),
        ("no bars", "", None),
        ("numbers don't tell", "[1,1.5,1.5,1.5,1.5,1.5,1.5,1]", None),
    ];
    for (case, rows, expected) in cases {
        assert_eq!(decimals(rows), expected, "{case}");
    }
}

#[test]
fn kraken_errors_say_whether_to_ask_again() {
    assert_eq!(
        parse_ohlc(200, UNKNOWN_PAIR.as_bytes()),
        Err(Refusal::Permanent("EQuery:Unknown asset pair".into()))
    );
    assert_eq!(
        parse_ohlc(200, RATE_LIMITED.as_bytes()),
        Err(Refusal::Throttled("EAPI:Rate limit exceeded".into()))
    );
    assert!(
        matches!(
            parse_ohlc(502, b"<html>Bad gateway</html>"),
            Err(Refusal::Transient(_))
        ),
        "a proxy's error page"
    );
    assert!(
        matches!(
            parse_ohlc(503, br#"{"error":[],"result":{}}"#),
            Err(Refusal::Transient(_))
        ),
        "an HTTP error with JSON"
    );
    let cut_off = OHLC.get(..OHLC.len() / 2).unwrap();
    assert!(
        matches!(
            parse_ohlc(200, cut_off.as_bytes()),
            Err(Refusal::Transient(_))
        ),
        "an answer cut off"
    );
    let short_row = r#"{"error":[],"result":{"BTC/USD":[[1,"1","1","1","1","1"]],"last":1}}"#;
    assert!(matches!(
        parse_ohlc(200, short_row.as_bytes()),
        Err(Refusal::Transient(_))
    ));
    let bad_price = r#"{"error":[],"result":{"BTC/USD":[[1,"x","1","1","1","1","1",1]],"last":1}}"#;
    assert!(matches!(
        parse_ohlc(200, bad_price.as_bytes()),
        Err(Refusal::Transient(_))
    ));
}

#[test]
fn the_ohlc_url_escapes_the_pair_and_asks_since_in_seconds() {
    assert_eq!(
        ohlc_url("BTC/USD", hour(), None),
        "https://api.kraken.com/0/public/OHLC?pair=BTC%2FUSD&interval=60"
    );
    assert_eq!(
        ohlc_url(
            "ETH/BTC",
            Interval::from_setting("15d").unwrap(),
            Some(seconds(1_794_600_000))
        ),
        "https://api.kraken.com/0/public/OHLC?pair=ETH%2FBTC&interval=21600&since=1794600000"
    );
}

#[test]
fn a_pair_is_a_base_and_a_quote_in_upper_case() {
    assert_eq!(pair_name("btc/usd").as_deref(), Some("BTC/USD"));
    assert_eq!(pair_name(" ETH/BTC ").as_deref(), Some("ETH/BTC"));
    assert_eq!(pair_name("ETH2.S/ETH").as_deref(), Some("ETH2.S/ETH"));
    let long = format!("{}/USD", "A".repeat(MAX_PAIR_BYTES));
    for refused in [
        "BTCUSD",
        "BTC/",
        "/USD",
        "BTC/USD/EUR",
        "BTC USD",
        "BTC/US$",
        "",
        &long,
    ] {
        assert_eq!(pair_name(refused), None, "{refused:?}");
    }
}

#[test]
fn every_interval_is_one_kraken_serves() {
    let minutes: Vec<u32> = INTERVALS.iter().map(|interval| interval.minutes).collect();
    assert_eq!(minutes, [1, 5, 15, 30, 60, 240, 1_440, 10_080, 21_600]);
    assert_eq!(hour().nanos(), 3_600_000_000_000);
    assert_eq!(Interval::from_setting("2h"), None);
}

#[test]
fn the_subscription_asks_for_the_pairs_bars_without_a_snapshot() {
    assert_eq!(
        subscribe_message("BTC/USD", hour()),
        r#"{"method":"subscribe","params":{"channel":"ohlc","symbol":["BTC/USD"],"interval":60,"snapshot":false}}"#
    );
}

#[test]
fn an_update_gives_the_forming_bar() {
    let Ok(Message::Bars(bars)) = parse_message(UPDATE, "BTC/USD", hour()) else {
        panic!("an update holds a bar");
    };
    assert_eq!(
        bars,
        [Bar {
            time: seconds(1_794_603_600),
            open: 68_322.6,
            high: 68_400.0,
            low: 68_300.1,
            close: 68_390.2,
            volume: 2.099_321_98,
        }],
        "dated by interval_begin, not the deprecated timestamp"
    );
    assert_eq!(
        parse_message(UPDATE, "ETH/USD", hour()),
        Ok(Message::Other),
        "another pair's bars"
    );
    assert_eq!(
        parse_message(UPDATE, "BTC/USD", Interval::from_setting("1m").unwrap()),
        Ok(Message::Other),
        "another interval's bars"
    );
}

#[test]
fn acknowledgements_heartbeats_and_status() {
    assert_eq!(
        parse_message(SUBSCRIBED, "BTC/USD", hour()),
        Ok(Message::Subscribed)
    );
    assert_eq!(
        parse_message(SUBSCRIBED, "ETH/USD", hour()),
        Ok(Message::Other),
        "another pair's acknowledgement"
    );
    assert_eq!(
        parse_message(REFUSED, "NOPE/USD", hour()),
        Ok(Message::Refused(Refusal::Permanent(
            "Currency pair not supported NOPE/USD".into()
        )))
    );
    let busy = r#"{"error":"Exchange is busy","method":"subscribe","success":false}"#;
    assert!(matches!(
        parse_message(busy, "BTC/USD", hour()),
        Ok(Message::Refused(Refusal::Transient(_)))
    ));
    assert_eq!(
        parse_message(HEARTBEAT, "BTC/USD", hour()),
        Ok(Message::Other)
    );
    assert_eq!(parse_message(STATUS, "BTC/USD", hour()), Ok(Message::Other));
    assert!(parse_message("{", "BTC/USD", hour()).is_err(), "not JSON");
    let broken = UPDATE.replace("\"close\":68390.2,", "");
    assert!(
        parse_message(&broken, "BTC/USD", hour()).is_err(),
        "a bar of ours with a field missing"
    );
}

#[test]
fn rfc3339_reads_kraken_times() {
    assert_eq!(
        rfc3339("2026-11-13T21:00:00.000000000Z"),
        Some(seconds(1_794_603_600))
    );
    assert_eq!(rfc3339("1970-01-01T00:00:00Z"), Some(Timestamp(0)));
    assert_eq!(
        rfc3339("2000-02-29T12:30:15.5Z"),
        Some(Timestamp(951_827_415_500_000_000))
    );
    assert_eq!(rfc3339("1969-12-31T23:59:59Z"), Some(seconds(-1)));
    assert!(rfc3339("2024-02-29T00:00:00Z").is_some(), "a leap year");
    assert!(
        rfc3339("2026-03-31T00:00:00Z").is_some(),
        "March has 31 days"
    );
    for refused in [
        "2026-11-13T21:00:00",
        "2026-13-01T00:00:00Z",
        "2026-02-29T00:00:00Z",
        "2026-11-13T24:00:00Z",
        "2026-11-13T21:60:00Z",
        "2026-11-13T21:00:60Z",
        "2026-04-31T00:00:00Z",
        "1900-02-29T00:00:00Z",
        "2026-1-13T00:00:00Z",
        "2026-11-13T21:00:00.0000000001Z",
        "2026-11-13 21:00:00Z",
        "26-11-13T21:00:00Z",
    ] {
        assert_eq!(rfc3339(refused), None, "{refused:?}");
    }
}

#[test]
fn asset_pairs_gives_v2_names_sorted() {
    let pairs = parse_asset_pairs(200, ASSET_PAIRS.as_bytes()).unwrap();
    let symbols: Vec<&str> = pairs.iter().map(|pair| pair.symbol.as_str()).collect();
    assert_eq!(
        symbols,
        [
            "AIXBT/USD",
            "BTC/EUR",
            "BTC/USD",
            "DOGE/USD",
            "ETH/BTC",
            "ETH/USD",
            "USDT/USD"
        ],
        "XBT and XDG renamed, AIXBT kept"
    );
    assert_eq!(
        pairs[2],
        Pair {
            symbol: "BTC/USD".into(),
            v1: "XBT/USD".into()
        }
    );
    assert_eq!(
        parse_asset_pairs(200, RATE_LIMITED.as_bytes()),
        Err(Refusal::Throttled("EAPI:Rate limit exceeded".into()))
    );
}

#[test]
fn v2_symbols_rename_only_whole_assets() {
    assert_eq!(v2_symbol("XBT/USD").as_deref(), Some("BTC/USD"));
    assert_eq!(v2_symbol("ETH/XBT").as_deref(), Some("ETH/BTC"));
    assert_eq!(v2_symbol("XDG/EUR").as_deref(), Some("DOGE/EUR"));
    assert_eq!(v2_symbol("AIXBT/USD").as_deref(), Some("AIXBT/USD"));
    assert_eq!(v2_symbol("XBTUSD"), None);
}

#[test]
fn a_refusal_carries_krakens_message() {
    assert_eq!(Refusal::Permanent("gone".into()).message(), "gone");
    assert_eq!(Refusal::Transient("busy".into()).message(), "busy");
}

#[test]
fn throttling_is_its_own_refusal() {
    let answer = |errors: &str| format!(r#"{{"error":[{errors}]}}"#);
    for throttled in [
        r#""EService:Throttled: 1794600000""#,
        r#""EGeneral:Temporary lockout""#,
    ] {
        assert!(
            matches!(
                parse_ohlc(200, answer(throttled).as_bytes()),
                Err(Refusal::Throttled(_))
            ),
            "{throttled}"
        );
    }
    assert!(matches!(
        parse_ohlc(200, answer(r#""EService:Unavailable""#).as_bytes()),
        Err(Refusal::Transient(_))
    ));
    assert!(
        matches!(
            parse_ohlc(429, b"Too many requests"),
            Err(Refusal::Throttled(_))
        ),
        "HTTP 429 without JSON"
    );
    assert!(
        matches!(
            parse_ohlc(429, br#"{"error":[],"result":{}}"#),
            Err(Refusal::Throttled(_))
        ),
        "HTTP 429 with JSON"
    );
    assert!(matches!(
        parse_asset_pairs(429, b"slow down"),
        Err(Refusal::Throttled(_))
    ));
    assert_eq!(Refusal::Throttled("slow".into()).message(), "slow");
}

#[test]
fn a_typed_v1_name_becomes_the_v2_name() {
    assert_eq!(pair_name("XBT/USD").as_deref(), Some("BTC/USD"));
    assert_eq!(pair_name("xdg/eur").as_deref(), Some("DOGE/EUR"));
    assert_eq!(pair_name("AIXBT/USD").as_deref(), Some("AIXBT/USD"));
}

/// An answer about one pair whose fields are its name and `fields`.
fn pair_with(fields: &str) -> String {
    format!(r#"{{"error":[],"result":{{"BTC/USD":{{"wsname":"XBT/USD",{fields}}}}}}}"#)
}

#[test]
fn the_terms_of_a_pair_are_read_from_its_own_answer() {
    assert_eq!(
        terms_url("BTC/USD"),
        "https://api.kraken.com/0/public/AssetPairs?pair=BTC%2FUSD"
    );
    let btc = Terms {
        min_size: 0.00006,
        min_value: Some(0.5),
        size_step: 0.000_000_01,
        price_step: 0.1,
    };
    let answer = include_bytes!("../fixtures/asset_pair.json");
    assert_eq!(parse_terms(200, answer, "BTC/USD"), Ok(btc));

    // A tick of its own can be coarser than the decimals, and a pair may have none.
    let read = |fields: &str| parse_terms(200, pair_with(fields).as_bytes(), "BTC/USD").ok();
    let rest = r#""ordermin":"0.00006","lot_decimals":8,"pair_decimals":2"#;
    let without = Terms {
        min_value: None,
        price_step: 0.01,
        ..btc
    };
    assert_eq!(read(rest), Some(without));
    assert_eq!(
        read(&format!(r#"{rest},"tick_size":"0.25""#)),
        Some(Terms {
            price_step: 0.25,
            ..without
        })
    );
    // One that is there but can't be a step is a wrong answer, which the decimals don't mend.
    for wrong in ["null", r#""0""#, r#""-1""#, r#""x""#] {
        assert_eq!(
            read(&format!(r#"{rest},"tick_size":{wrong}"#)),
            None,
            "{wrong}"
        );
    }
}

/// An account keeps the steps it began with, so those of another pair would stay wrong for ever.
#[test]
fn the_terms_of_another_pair_are_refused() {
    let answer = include_bytes!("../fixtures/asset_pair.json");
    let rest = r#""ordermin":"1","lot_decimals":8,"tick_size":"0.1""#;
    let one = |name: &str| format!(r#""{name}":{{"wsname":"{name}",{rest}}}"#);
    let of = |pairs: &str| format!(r#"{{"error":[],"result":{{{pairs}}}}}"#).into_bytes();
    let nameless = pair_with(rest).replace("wsname", "altname");
    for (answer, pair) in [
        (answer.to_vec(), "ETH/USD"),
        (answer.to_vec(), "BTC/EUR"),
        (nameless.into_bytes(), "BTC/USD"),
        (of(&[one("ETH/USD"), one("XBT/USD")].join(",")), "ETH/USD"),
    ] {
        let read = parse_terms(200, &answer, pair);
        assert!(
            matches!(read, Err(Refusal::Transient(_))),
            "{pair}: {read:?}"
        );
    }
    assert!(parse_terms(200, &of(&one("ETH/USD")), "ETH/USD").is_ok());
}

#[test]
fn terms_that_miss_a_part_are_refused_and_can_be_asked_again() {
    for fields in [
        r#""lot_decimals":8,"tick_size":"0.1""#,
        r#""ordermin":"0","lot_decimals":8,"tick_size":"0.1""#,
        r#""ordermin":"1","tick_size":"0.1""#,
        r#""ordermin":"1","lot_decimals":19,"tick_size":"0.1""#,
        r#""ordermin":"1","lot_decimals":-1,"tick_size":"0.1""#,
        // A loop up to there would hold up the app for seconds.
        r#""ordermin":"1","lot_decimals":9000000000000000000,"tick_size":"0.1""#,
        r#""ordermin":"1","lot_decimals":8"#,
    ] {
        let read = parse_terms(200, pair_with(fields).as_bytes(), "BTC/USD");
        assert!(
            matches!(read, Err(Refusal::Transient(_))),
            "{fields}: {read:?}"
        );
    }
    for (body, status) in [(r#"{"error":[],"result":{}}"#, 200), ("down", 520)] {
        let read = parse_terms(status, body.as_bytes(), "BTC/USD");
        assert!(matches!(read, Err(Refusal::Transient(_))), "{body}");
    }
    let limited = include_bytes!("../fixtures/ohlc_rate_limited.json");
    assert!(matches!(
        parse_terms(200, limited, "BTC/USD"),
        Err(Refusal::Throttled(_))
    ));
}

#[test]
fn a_step_is_the_nearest_number_to_its_decimals() {
    assert_eq!(decimal_step(0), Some(1.0));
    assert_eq!(decimal_step(5), Some(0.000_01));
    assert_eq!(decimal_step(8), Some(0.000_000_01));
    assert_eq!(decimal_step(18), Some(1e-18));
    assert_eq!(decimal_step(19), None);
    assert_eq!(decimal_step(-1), None);
    assert_eq!(decimal_step(i64::MAX), None);
}
