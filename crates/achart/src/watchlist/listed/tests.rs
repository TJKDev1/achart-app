use achart_core::Setting;
use achart_host::catalog::{Entry, EntryKind};

use super::{ListedSymbol, UNITS, read_timeframes, timeframe_fields, unit_name, unit_named};
use crate::test_support::CATALOG_ID;
use crate::watchlist::tests::entry;

#[test]
fn a_symbol_reads_back_from_its_fields() {
    let mut full = entry("BTC/USD");
    full.settings = full
        .settings
        .with("live", true)
        .with("tick", 0.25)
        .with("depth", 7_i64);
    let one = ListedSymbol::new("src.kraken", &full).unwrap();
    let fields = one.to_fields();
    assert_eq!(fields.get("symbol"), Some(&Setting::Str("BTC/USD".into())));
    assert!(
        !fields.contains_key("id") && !fields.contains_key("title"),
        "they're the symbol: {fields:?}"
    );
    let frames = full.timeframes.clone();
    assert_eq!(
        ListedSymbol::from_fields(&fields, frames.clone()),
        Some(one.clone())
    );

    full.id = "XXBTZUSD".into();
    full.title = "Bitcoin".into();
    let other = ListedSymbol::new("src.kraken", &full).unwrap();
    let fields = other.to_fields();
    assert_eq!(fields.get("id"), Some(&Setting::Str("XXBTZUSD".into())));
    assert_eq!(ListedSymbol::from_fields(&fields, frames), Some(other));
}

#[test]
fn timeframes_read_back_from_their_fields() {
    let frames = entry("A").timeframes;
    let fields = timeframe_fields(&frames);
    assert_eq!(fields.get("01.count"), Some(&Setting::Int(5)));
    assert_eq!(fields.get("01.unit"), Some(&Setting::Str("minutes".into())));
    assert_eq!(read_timeframes(&fields), Some(frames));
    let int = Setting::Int;
    let text = |text: &str| Setting::Str(text.into());
    for (name, value) in [
        ("00.count", Some(int(0))),
        ("00.count", Some(int(-1))),
        ("00.count", Some(text("1"))),
        ("00.unit", None),
        ("00.unit", Some(text("fortnights"))),
    ] {
        let mut damaged = fields.clone();
        damaged.remove(name);
        damaged.extend(value.clone().map(|value| (name.to_owned(), value)));
        assert_eq!(read_timeframes(&damaged), None, "{name}: {value:?}");
    }
}

#[test]
fn a_symbol_with_a_field_that_makes_no_sense_doesnt_read() {
    let fields = ListedSymbol::new("src.kraken", &entry("A"))
        .unwrap()
        .to_fields();
    let int = Setting::Int;
    let text = |text: &str| Setting::Str(text.into());
    for (name, value) in [
        ("plugin", None),
        ("symbol", None),
        ("symbol", Some(int(3))),
        ("symbol", Some(text(""))),
        ("symbol", Some(text("A\tB"))),
    ] {
        let mut damaged = fields.clone();
        damaged.remove(name);
        damaged.extend(value.clone().map(|value| (name.to_owned(), value)));
        assert_eq!(
            ListedSymbol::from_fields(&damaged, Vec::new()),
            None,
            "{name}: {value:?}"
        );
    }
}

#[test]
fn every_unit_reads_back_from_its_name() {
    for unit in UNITS {
        assert_eq!(unit_named(unit_name(unit)), Some(unit));
    }
    assert_eq!(unit_named(""), None);
}

#[test]
fn an_entry_that_cant_be_a_row_is_no_symbol() {
    let of = |kind| ListedSymbol::new(CATALOG_ID, &Entry { kind, ..entry("A") });
    assert_eq!(of(EntryKind::File), None);
    assert_eq!(of(EntryKind::Metric), None);
    for symbol in ["A\nB", "A\tB", ""] {
        assert_eq!(
            of(EntryKind::Symbol(symbol.into())),
            None,
            "{symbol:?} would break its line"
        );
    }
    let spaced = of(EntryKind::Symbol("A B".into())).expect("a space is fine");
    let wanted = Entry {
        kind: EntryKind::Symbol("A B".into()),
        detail: String::new(),
        ..entry("A")
    };
    assert_eq!(spaced.entry(), wanted, "all but the picker's second line");
}
