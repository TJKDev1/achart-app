use achart_core::{NodeId, Setting, Settings};
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::{Listed, UNITS, feed_of, unit_name, unit_named};
use crate::test_support::CATALOG_ID;
use crate::watchlist::tests::{entry, timeframe};

#[test]
fn a_symbol_reads_back_from_its_fields() {
    let mut full = entry("BTC/USD");
    full.settings = full
        .settings
        .with("live", true)
        .with("tick", 0.25)
        .with("depth", 7_i64);
    let mut one = Listed::new("src.kraken", &full).unwrap();
    let fields = one.to_fields();
    assert_eq!(fields.get("symbol"), Some(&Setting::Str("BTC/USD".into())));
    assert_eq!(fields.get("frame.01.count"), Some(&Setting::Int(5)));
    assert_eq!(
        fields.get("frame.01.unit"),
        Some(&Setting::Str("minutes".into()))
    );
    assert!(!fields.contains_key("feed"), "no source yet");
    assert_eq!(Listed::from_fields(&fields), Some(one.clone()));
    one.feed = Some(NodeId::from_index(12));
    assert_eq!(Listed::from_fields(&one.to_fields()), Some(one));
}

#[test]
fn a_symbol_with_a_field_that_makes_no_sense_doesnt_read() {
    let fields = Listed::new("src.kraken", &entry("A")).unwrap().to_fields();
    let int = Setting::Int;
    let text = |text: &str| Setting::Str(text.into());
    for (name, value) in [
        ("plugin", None),
        ("symbol", None),
        ("symbol", Some(int(3))),
        ("symbol", Some(text(""))),
        ("id", None),
        ("title", None),
        ("frame.00.count", Some(int(0))),
        ("frame.00.count", Some(int(-1))),
        ("frame.00.count", Some(text("1"))),
        ("frame.00.unit", None),
        ("frame.00.unit", Some(text("fortnights"))),
    ] {
        let mut damaged = fields.clone();
        damaged.remove(name);
        damaged.extend(value.clone().map(|value| (name.to_owned(), value)));
        assert_eq!(Listed::from_fields(&damaged), None, "{name}: {value:?}");
    }
}

#[test]
fn the_source_of_a_symbol_that_doesnt_read_is_still_known() {
    let mut one = Listed::new("src.kraken", &entry("A")).unwrap();
    assert_eq!(feed_of(&one.to_fields()), None);
    one.feed = Some(NodeId::from_index(4));
    let mut fields = one.to_fields();
    fields.remove("symbol");
    let feed = Some((NodeId::from_index(4), "src.kraken"));
    assert_eq!(feed_of(&fields), feed);
    fields.insert("feed".into(), Setting::Int(-1));
    assert_eq!(feed_of(&fields), None);
}

#[test]
fn every_unit_reads_back_from_its_name() {
    for unit in UNITS {
        assert_eq!(unit_named(unit_name(unit)), Some(unit));
    }
    assert_eq!(unit_named(""), None);
}

#[test]
fn prices_come_in_hours_or_days_or_the_first_timeframe_offered() {
    let frames = |frames: Vec<Timeframe>| {
        let entry = Entry {
            timeframes: frames,
            ..entry("A")
        };
        Listed::new(CATALOG_ID, &entry).unwrap().timeframe()
    };
    let (minute, four) = (
        timeframe(1, TimeUnit::Minutes),
        timeframe(4, TimeUnit::Hours),
    );
    let (hour, day) = (timeframe(1, TimeUnit::Hours), timeframe(1, TimeUnit::Days));
    let all = vec![minute.clone(), day.clone(), four.clone(), hour];
    assert_eq!(frames(all), Some(3), "one hour");
    let days = vec![minute.clone(), four.clone(), day];
    assert_eq!(frames(days), Some(2), "a day");
    assert_eq!(frames(vec![minute, four]), None, "the first");
}

#[test]
fn an_entry_that_cant_be_a_row_is_no_symbol() {
    let of = |kind| Listed::new(CATALOG_ID, &Entry { kind, ..entry("A") });
    assert_eq!(of(EntryKind::File), None);
    assert_eq!(of(EntryKind::Metric), None);
    let two_lines = EntryKind::Symbol("A\n+B".into());
    assert_eq!(of(two_lines), None, "it would be two rows");
    let spaced = of(EntryKind::Symbol("A B".into()));
    assert!(spaced.is_some(), "a space is fine");
    assert_eq!(
        spaced.unwrap().entry.settings,
        Settings::new().with("symbol", "A")
    );
}
