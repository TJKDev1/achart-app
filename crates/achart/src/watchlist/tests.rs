use achart_core::Settings;
use achart_desktop::Host;
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::saved::{STATE, VERSION};
use super::{Direction, NotEdited, add, is_readable, remove, shift, symbols};
use crate::test_support::{CATALOG_ID, SECOND_CATALOG_ID, empty_folder, host_with_catalog};

fn timeframe(count: u32) -> Timeframe {
    Timeframe {
        count,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("minutes", i64::from(count)),
    }
}

/// An entry of the catalog test plugin, in 1 and 5 minutes.
pub(crate) fn entry(symbol: &str) -> Entry {
    Entry {
        id: symbol.into(),
        title: symbol.into(),
        detail: "Test exchange".into(),
        kind: EntryKind::Symbol(symbol.into()),
        settings: Settings::new().with("symbol", symbol),
        timeframes: vec![timeframe(1), timeframe(5)],
    }
}

fn host_listing(list: &[&str]) -> Host {
    let mut host = host_with_catalog(&empty_folder("watchlist"));
    for symbol in list {
        add(&mut host, CATALOG_ID, &entry(symbol)).unwrap();
    }
    host
}

pub(crate) fn names(host: &Host) -> Vec<String> {
    let list = symbols(host);
    list.into_iter().map(|one| one.symbol).collect()
}

#[test]
fn a_symbol_joins_the_end_once_and_each_edit_is_a_named_step() {
    let mut host = host_listing(&["SYM001", "SYM002"]);
    assert_eq!(names(&host), ["SYM001", "SYM002"]);
    assert_eq!(symbols(&host)[1].quoted_as().plugin, CATALOG_ID);
    assert_eq!(host.graph().undo_label(), Some("SYM002 added"));
    let revision = host.graph().revision();
    for (plugin, entry, why) in [
        (CATALOG_ID, entry("SYM001"), NotEdited::AlreadyListed),
        (SECOND_CATALOG_ID, entry("SYM001"), NotEdited::AlreadyListed),
        (
            CATALOG_ID,
            Entry {
                kind: EntryKind::File,
                ..entry("a.csv")
            },
            NotEdited::NotASymbol,
        ),
    ] {
        assert_eq!(add(&mut host, plugin, &entry), Err(why));
    }
    assert_eq!(remove(&mut host, "SYM003"), Ok(false));
    assert_eq!(host.graph().revision(), revision, "none of them a step");

    assert_eq!(remove(&mut host, "SYM001"), Ok(true));
    assert_eq!(names(&host), ["SYM002"]);
    assert_eq!(host.graph().undo_label(), Some("SYM001 removed"));
    let _walked = host.undo().unwrap();
    assert_eq!(names(&host), ["SYM001", "SYM002"], "back in its place");
    let _walked = host.undo().unwrap();
    assert_eq!(names(&host), ["SYM001"]);
    let _walked = host.redo().unwrap();
    assert_eq!(names(&host), ["SYM001", "SYM002"]);
}

#[test]
fn a_symbol_moves_a_place_at_a_time_and_stops_at_the_ends() {
    let mut host = host_listing(&["A", "B", "C"]);
    assert_eq!(shift(&mut host, "C", Direction::Up), Ok(true));
    assert_eq!(names(&host), ["A", "C", "B"]);
    assert_eq!(host.graph().undo_label(), Some("C moved"));
    assert_eq!(shift(&mut host, "A", Direction::Down), Ok(true));
    assert_eq!(names(&host), ["C", "A", "B"]);
    let revision = host.graph().revision();
    assert_eq!(shift(&mut host, "C", Direction::Up), Ok(false));
    assert_eq!(shift(&mut host, "B", Direction::Down), Ok(false));
    assert_eq!(shift(&mut host, "D", Direction::Down), Ok(false));
    assert_eq!(host.graph().revision(), revision);
    let _walked = host.undo().unwrap();
    assert_eq!(names(&host), ["A", "C", "B"], "one step each");
}

#[test]
fn a_damaged_list_shows_nothing_and_stays() {
    let mut host = host_listing(&["A", "B"]);
    let state = host.app_state(STATE).unwrap().value.to_vec();
    let damaged = Settings::decode(&state).unwrap().with("0001.symbol", 1_i64);
    let damaged = damaged.encode().unwrap();
    host.set_app_state(STATE, VERSION, damaged.clone()).unwrap();
    assert!(!is_readable(&host) && names(&host).is_empty());
    let unreadable = Err(NotEdited::Unreadable);
    assert_eq!(shift(&mut host, "A", Direction::Down), unreadable);
    assert_eq!(remove(&mut host, "A"), unreadable);
    assert_eq!(host.app_state(STATE).unwrap().value, damaged);
}

#[test]
fn a_newer_apps_list_shows_nothing_and_stays() {
    let mut host = host_listing(&["A"]);
    assert!(is_readable(&host));
    let state = host.app_state(STATE).unwrap().value.to_vec();
    host.set_app_state(STATE, VERSION + 1, state.clone())
        .unwrap();
    assert!(!is_readable(&host) && names(&host).is_empty());
    let unreadable = Err(NotEdited::Unreadable);
    assert_eq!(
        add(&mut host, CATALOG_ID, &entry("B")),
        Err(NotEdited::Unreadable)
    );
    assert_eq!(remove(&mut host, "A"), unreadable);
    assert_eq!(shift(&mut host, "A", Direction::Up), unreadable);
    assert_eq!(host.app_state(STATE).unwrap().value, state);
}

#[test]
fn each_reason_is_a_few_words() {
    for reason in [
        NotEdited::NotASymbol,
        NotEdited::AlreadyListed,
        NotEdited::Full,
        NotEdited::Unreadable,
    ] {
        let words = reason.label().split_whitespace().count();
        assert!((1..=3).contains(&words), "{reason:?}");
    }
}
