use achart_core::{Setting, Settings};
use achart_desktop::Host;
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, TimeUnit, Timeframe};

use super::{STATE, VERSION, read, write};
use crate::test_support::{empty_folder, empty_host};
use crate::watchlist::tests::entry;
use crate::watchlist::{ListedSymbol, NotEdited};

fn host() -> Host {
    empty_host(&empty_folder("watchlist-saved"))
}

fn list(entries: &[Entry]) -> Vec<ListedSymbol> {
    let listed = |entry| ListedSymbol::new("src.kraken", entry).unwrap();
    entries.iter().map(listed).collect()
}

/// The settings the workspace holds.
fn kept(host: &Host) -> Settings {
    Settings::decode(host.app_state(STATE).unwrap().value).unwrap()
}

/// A host whose workspace holds `values`.
fn holding(values: &Settings) -> Host {
    let mut host = host();
    host.set_app_state(STATE, VERSION, values.encode().unwrap())
        .unwrap();
    host
}

#[test]
fn a_list_reads_back_in_order_and_keeps_timeframes_once() {
    let mut host = host();
    assert_eq!(read(&host), Ok(Vec::new()), "none yet");
    let mut daily = entry("C");
    daily.timeframes.truncate(1);
    let mut none = entry("D");
    none.timeframes.clear();
    let wanted = list(&[entry("B"), entry("A"), daily, none]);
    write(&mut host, &wanted).unwrap();
    assert_eq!(read(&host), Ok(wanted));
    let kept = kept(&host);
    assert_eq!(kept.str("0001.symbol"), Ok("A"), "in plain fields");
    assert_eq!(kept.str("0000.timeframes"), Ok("0"));
    assert_eq!(
        kept.str("0001.timeframes"),
        Ok("0"),
        "the same as the first's"
    );
    assert_eq!(kept.str("0002.timeframes"), Ok("1"));
    assert_eq!(kept.get("0003.timeframes"), None);
    assert_eq!(kept.get("timeframes.0.01.count"), Some(&Setting::Int(5)));
    assert_eq!(kept.get("timeframes.1.01.count"), None);
}

#[test]
fn the_timeframes_of_symbols_that_left_go() {
    let mut host = host();
    let mut other = entry("B");
    other.timeframes.truncate(1);
    write(&mut host, &list(&[entry("A"), other])).unwrap();
    let mut left = read(&host).unwrap();
    left.remove(0);
    write(&mut host, &left).unwrap();
    let kept = kept(&host);
    assert_eq!(kept.str("0000.timeframes"), Ok("0"));
    assert_eq!(kept.get("timeframes.0.01.count"), None, "B has one");
    assert!(
        kept.iter()
            .all(|(name, _)| !name.starts_with("timeframes.1"))
    );
}

#[test]
fn a_list_reads_whole_or_not_at_all() {
    let mut first = host();
    write(&mut first, &list(&["A", "B"].map(entry))).unwrap();
    let whole = kept(&first);
    assert!(read(&holding(&whole)).is_ok());
    for (what, values) in [
        (
            "a symbol of another kind",
            whole.clone().with("0001.symbol", 7_i64),
        ),
        ("a symbol twice", whole.clone().with("0001.symbol", "A")),
        (
            "a title of another kind",
            whole.clone().with("0001.title", 7_i64),
        ),
        (
            "a place without its symbol",
            whole.clone().with("0002.id", "C"),
        ),
        ("a gap", {
            let last = whole.iter().filter(|(name, _)| !name.starts_with("0000"));
            last.fold(Settings::new(), |settings, (name, value)| {
                settings.with(name, value.clone())
            })
        }),
        (
            "no such timeframes",
            whole.clone().with("0001.timeframes", "4"),
        ),
        (
            "timeframes of another kind",
            whole.clone().with("0001.timeframes", 0_i64),
        ),
        (
            "a unit nobody knows",
            whole.clone().with("timeframes.0.00.unit", "fortnights"),
        ),
        ("a field nobody knows", whole.clone().with("0001.note", "x")),
        ("a setting nobody knows", whole.with("sort", "price")),
    ] {
        assert_eq!(
            read(&holding(&values)),
            Err(NotEdited::Unreadable),
            "{what}"
        );
    }
}

#[test]
fn a_newer_list_is_never_written_over() {
    let mut host = host();
    let newer = Settings::new().with("0000.symbol", "A").encode().unwrap();
    host.set_app_state(STATE, VERSION + 1, newer.clone())
        .unwrap();
    assert_eq!(read(&host), Err(NotEdited::Unreadable));
    assert_eq!(
        write(&mut host, &list(&[entry("B")])),
        Err(NotEdited::Unreadable)
    );
    let state = host.app_state(STATE).unwrap();
    assert_eq!((state.version, state.value), (VERSION + 1, &newer[..]));
}

#[test]
fn a_damaged_list_doesnt_read() {
    let mut host = host();
    host.set_app_state(STATE, VERSION, b"not settings".to_vec())
        .unwrap();
    assert_eq!(read(&host), Err(NotEdited::Unreadable));
}

/// An entry as Kraken's catalog gives one, with its nine intervals.
fn kraken_entry(index: usize) -> Entry {
    let timeframe = |count| Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("interval", format!("{count}m")),
    };
    let symbol = format!("SYMBOL{index}/USD");
    Entry {
        settings: Settings::new().with("pair", symbol.as_str()),
        timeframes: (1..=9).map(timeframe).collect(),
        ..entry(&symbol)
    }
}

#[test]
fn hundreds_of_symbols_fit_and_too_many_are_refused_whole() {
    let mut host = host();
    let entries: Vec<Entry> = (0..400).map(kraken_entry).collect();
    write(&mut host, &list(&entries)).unwrap();
    assert_eq!(read(&host).unwrap().len(), 400);
    let more: Vec<Entry> = (0..4_000).map(kraken_entry).collect();
    assert_eq!(write(&mut host, &list(&more)), Err(NotEdited::Full));
    assert_eq!(read(&host).unwrap().len(), 400, "as it was");
}
