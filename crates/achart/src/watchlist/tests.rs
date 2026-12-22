use std::path::Path;

use achart_core::{Edge, LayerScope, NodeId, Settings, SettingsLayer, Walked};
use achart_desktop::{Dialogs, Host, WindowKey, Windows};
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};
use achart_host::{MAX_LAYER_BYTES, SettingsCodec as _};

use super::{
    LAYER, Listed, MAX_SYMBOLS, NotAdded, ROWS, add, close_window, fits_a_layer, from_hex, hide,
    is_loose, listed, open_sample, panel_in, panels, remove, settle, show, to_hex, wires,
};
use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::charts::{self, source_of};
use crate::in_use::Access;
use crate::test_support::{
    CATALOG_ID, bars, empty_folder, hand_empty_preferences, host_with_catalog, host_with_sample,
    load_watchlist, redo, undo,
};
use crate::workspace::{self, Location, sample_node};

fn timeframe(count: u32, unit: TimeUnit) -> Timeframe {
    Timeframe {
        count,
        unit,
        settings: Settings::new().with("minutes", i64::from(count)),
    }
}

/// An entry of the catalog test plugin.
pub(crate) fn entry(symbol: &str) -> Entry {
    Entry {
        id: symbol.into(),
        title: symbol.into(),
        detail: "Test exchange".into(),
        kind: EntryKind::Symbol(symbol.into()),
        settings: Settings::new().with("symbol", symbol),
        timeframes: vec![
            timeframe(1, TimeUnit::Minutes),
            timeframe(5, TimeUnit::Minutes),
        ],
    }
}

struct Setup {
    host: Host,
    windows: Windows,
    window: WindowKey,
}

/// Opens the workspace in `folder` on `host`, as the app does.
fn open(mut host: Host, folder: &Path) -> Setup {
    hand_empty_preferences(&mut host, folder);
    let started = workspace::open(&mut host, folder, Access::Free, Location::Named).unwrap();
    let (windows, _) =
        crate::open_windows(&mut host, &started, &bars(), &mut Dialogs::new()).unwrap();
    let window = windows.keys()[0];
    Setup {
        host,
        windows,
        window,
    }
}

/// A new workspace with the catalog test plugin and the watchlist, which it opens.
fn setup(name: &str) -> Setup {
    let folder = empty_folder(name);
    let mut host = host_with_catalog(&folder);
    load_watchlist(&mut host);
    open(host, &folder)
}

impl Setup {
    fn add(&mut self, symbol: &str) -> Result<(), NotAdded> {
        add(
            &mut self.host,
            &mut self.windows,
            CATALOG_ID,
            &entry(symbol),
        )
    }

    fn undo(&mut self) {
        undo(&mut self.host, &mut self.windows);
    }

    fn symbols(&self) -> Vec<String> {
        listed(self.host.graph())
            .iter()
            .map(|one| one.symbol().to_owned())
            .collect()
    }

    /// The nodes of the catalog test plugin.
    fn sources(&self) -> Vec<NodeId> {
        nodes_of(&self.host, CATALOG_ID)
    }

    /// The rows of the panel in `window` and the nodes that feed its ports.
    fn panel(&self, window: WindowKey) -> (String, Vec<NodeId>) {
        let panel = panel_in(&self.host, &self.windows, window).expect("a watchlist is open");
        let description = self.host.graph().description(panel).unwrap();
        let settings = Settings::decode(&description.settings).unwrap();
        let wires = wires(self.host.graph(), panel);
        assert!(
            wires.iter().all(|wire| wire.edge == Edge::Feedback),
            "no source holds up the others"
        );
        assert!(!is_loose(&self.host), "the graph matches the list");
        (
            settings.str(ROWS).unwrap().to_owned(),
            wires.iter().map(|wire| wire.from.node).collect(),
        )
    }
}

fn nodes_of(host: &Host, kind: &str) -> Vec<NodeId> {
    host.graph()
        .descriptions()
        .filter(|(_, description)| description.kind == kind)
        .map(|(node, _)| node)
        .collect()
}

#[test]
fn a_symbol_reads_back_from_its_text() {
    let mut one = Listed::new("src.kraken", &entry("BTC/USD")).unwrap();
    assert_eq!(Listed::decode(&one.encode().unwrap()), Some(one.clone()));
    one.feed = Some(NodeId::from_index(12));
    let text = one.encode().unwrap();
    assert!(text.starts_with("12\tsrc.kraken\t"), "{text}");
    assert_eq!(Listed::decode(&text), Some(one));
    for damaged in [
        "",
        "-",
        "-\tsrc.kraken",
        "-\tsrc.kraken\tzz",
        "-\tsrc.kraken\t00",
    ] {
        assert_eq!(Listed::decode(damaged), None, "{damaged:?}");
    }
}

#[test]
fn hex_reads_back_and_refuses_anything_else() {
    assert_eq!(to_hex(&[0, 10, 255]), "000aff");
    assert_eq!(from_hex("000aff"), Some(vec![0, 10, 255]));
    assert_eq!(from_hex(""), Some(Vec::new()));
    for damaged in ["0", "0g", "0\u{e9}"] {
        assert_eq!(from_hex(damaged), None, "{damaged:?}");
    }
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
    assert_eq!(
        frames(vec![minute.clone(), four.clone(), day]),
        Some(2),
        "a day"
    );
    assert_eq!(frames(vec![minute, four]), None, "the first");
}

#[test]
fn an_entry_that_cant_be_a_row_is_no_symbol() {
    let of = |kind| Listed::new(CATALOG_ID, &Entry { kind, ..entry("A") });
    assert_eq!(of(EntryKind::File), None);
    assert_eq!(of(EntryKind::Metric), None);
    assert_eq!(
        of(EntryKind::Symbol("A\n+B".into())),
        None,
        "it would be two rows"
    );
    assert!(
        of(EntryKind::Symbol("A B".into())).is_some(),
        "a space is fine"
    );
}

#[test]
fn a_new_workspace_lists_its_charts_symbol_and_has_nothing_to_undo() {
    let mut setup = setup("watchlist-new");
    let sample = sample_node(&setup.host).unwrap();
    assert_eq!(setup.symbols(), [SAMPLE_SYMBOL]);
    assert_eq!(setup.panel(setup.window), ("+SAMPLE".into(), vec![sample]));
    assert_eq!(
        nodes_of(&setup.host, SAMPLE_SOURCE),
        [sample],
        "the chart's own source brings the price"
    );
    assert_eq!(setup.host.undo().unwrap(), Walked::Nothing);
}

#[test]
fn without_the_plugin_a_new_workspace_opens_with_no_watchlist() {
    let folder = empty_folder("watchlist-no-plugin");
    let setup = open(host_with_sample(&folder), &folder);
    assert!(panels(setup.host.graph()).is_empty());
    assert!(
        setup.host.graph().layer(LAYER).is_none(),
        "and keeps no list"
    );
}

#[test]
fn an_add_and_a_remove_are_one_undo_step_each() {
    let mut setup = setup("watchlist-steps");
    let sample = sample_node(&setup.host).unwrap();
    setup.add("SYM001").unwrap();
    assert_eq!(setup.host.graph().undo_label(), Some("SYM001 added"));
    setup.add("SYM002").unwrap();
    let sources = setup.sources();
    let all = (
        "+SAMPLE\n+SYM001\n+SYM002".to_owned(),
        vec![sample, sources[0], sources[1]],
    );
    assert_eq!(setup.panel(setup.window), all);
    let settings = &setup.host.graph().description(sources[1]).unwrap().settings;
    let settings = Settings::decode(settings).unwrap();
    assert_eq!(
        settings.str("symbol"),
        Ok("SYM002"),
        "the entry's own settings"
    );

    assert_eq!(
        remove(&mut setup.host, &mut setup.windows, "SYM001"),
        Ok(true)
    );
    assert_eq!(setup.host.graph().undo_label(), Some("SYM001 removed"));
    assert_eq!(
        setup.panel(setup.window),
        ("+SAMPLE\n+SYM002".into(), vec![sample, sources[1]]),
        "the other source keeps running"
    );
    assert_eq!(setup.sources(), [sources[1]], "and the removed one stopped");

    setup.undo();
    assert_eq!(setup.panel(setup.window), all, "one step back");
    setup.undo();
    setup.undo();
    assert_eq!(setup.symbols(), [SAMPLE_SYMBOL]);
    assert!(setup.sources().is_empty(), "no source without its row");
    redo(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.symbols(), [SAMPLE_SYMBOL, "SYM001"]);
    assert_eq!(setup.sources().len(), 1);
}

#[test]
fn an_add_that_cant_be_made_changes_nothing() {
    let mut setup = setup("watchlist-refused");
    setup.add("SYM001").unwrap();
    let revision = setup.host.graph().revision();
    assert_eq!(setup.add("SYM001"), Err(NotAdded::Listed));
    assert_eq!(
        add(
            &mut setup.host,
            &mut setup.windows,
            "another",
            &entry("SYM001")
        ),
        Err(NotAdded::Listed),
        "from another source too, since a row is named by its symbol"
    );
    let file = Entry {
        kind: EntryKind::File,
        ..entry("SYM002")
    };
    let added = add(&mut setup.host, &mut setup.windows, CATALOG_ID, &file);
    assert_eq!(added, Err(NotAdded::NotASymbol));
    assert_eq!(
        remove(&mut setup.host, &mut setup.windows, "SYM009"),
        Ok(false)
    );
    assert_eq!(setup.host.graph().revision(), revision);
}

#[test]
fn a_full_list_takes_no_more() {
    let mut setup = setup("watchlist-full");
    // Closed, so the test starts no sources.
    hide(&mut setup.host, &mut setup.windows, setup.window).unwrap();
    for index in 1..MAX_SYMBOLS {
        setup.add(&format!("SYM{index:03}")).unwrap();
    }
    assert_eq!(setup.symbols().len(), MAX_SYMBOLS);
    assert_eq!(
        setup.symbols().last().map(String::as_str),
        Some("SYM049"),
        "in order"
    );
    assert_eq!(setup.add("SYM100"), Err(NotAdded::Full));
}

#[test]
fn a_list_too_large_for_the_graphs_layer_is_full() {
    assert!(
        fits_a_layer(MAX_LAYER_BYTES),
        "the largest the engine reads"
    );
    assert!(!fits_a_layer(MAX_LAYER_BYTES + 1), "one byte more");
    let mut setup = setup("watchlist-large");
    hide(&mut setup.host, &mut setup.windows, setup.window).unwrap();
    let mut refused = None;
    for index in 0..MAX_SYMBOLS {
        let wide = Entry {
            detail: "x".repeat(900),
            ..entry(&format!("SYM{index:03}"))
        };
        if let Err(error) = add(&mut setup.host, &mut setup.windows, CATALOG_ID, &wide) {
            refused = Some((index, error));
            break;
        }
    }
    let (count, error) = refused.expect("50 entries of 1 KiB don't fit");
    assert_eq!(error, NotAdded::Full);
    assert_eq!(setup.symbols().len(), count + 1, "those before it stay");
}

#[test]
fn sources_run_only_while_a_watchlist_is_open() {
    let mut setup = setup("watchlist-hide");
    let window = setup.window;
    setup.add("SYM001").unwrap();
    hide(&mut setup.host, &mut setup.windows, window).unwrap();
    assert!(setup.sources().is_empty(), "nothing fetches");
    assert!(panels(setup.host.graph()).is_empty());
    assert!(!is_loose(&setup.host));
    setup.add("SYM002").unwrap();
    assert!(
        setup.sources().is_empty(),
        "nor for a symbol added meanwhile"
    );

    show(&mut setup.host, &mut setup.windows, window).unwrap();
    assert_eq!(
        setup.symbols(),
        [SAMPLE_SYMBOL, "SYM001", "SYM002"],
        "the list stayed"
    );
    assert_eq!(setup.panel(window).0, "+SAMPLE\n+SYM001\n+SYM002");
    assert_eq!(setup.sources().len(), 2);
    setup.undo();
    assert!(
        setup.sources().is_empty(),
        "one undo hides it and stops them"
    );
    let revision = setup.host.graph().revision();
    hide(&mut setup.host, &mut setup.windows, window).unwrap();
    assert_eq!(setup.host.graph().revision(), revision, "nothing to hide");
}

#[test]
fn windows_share_the_sources_until_the_last_watchlist_closes() {
    let mut setup = setup("watchlist-two-windows");
    let first = setup.window;
    setup.add("SYM001").unwrap();
    let sample = sample_node(&setup.host).unwrap();
    let second = charts::open_window(&mut setup.host, &mut setup.windows, &bars(), sample).unwrap();
    show(&mut setup.host, &mut setup.windows, second).unwrap();
    assert_eq!(setup.panel(first), setup.panel(second));
    assert_eq!(setup.sources().len(), 1, "one source for both");

    close_window(&mut setup.host, &mut setup.windows, first);
    assert_eq!(setup.windows.keys(), [second]);
    assert_eq!(setup.sources().len(), 1, "the other window still shows it");
    let third = charts::open_window(&mut setup.host, &mut setup.windows, &bars(), sample).unwrap();
    close_window(&mut setup.host, &mut setup.windows, second);
    assert_eq!(setup.windows.keys(), [third]);
    assert!(setup.sources().is_empty(), "the last one closed");
    setup.undo();
    assert_eq!(setup.sources().len(), 1, "in the window's own step");
    assert_eq!(setup.panel(second).0, "+SAMPLE\n+SYM001");
}

#[test]
fn a_saved_watchlist_opens_as_it_was() {
    let folder = empty_folder("watchlist-saved");
    let host = || {
        let mut host = host_with_catalog(&folder);
        load_watchlist(&mut host);
        host
    };
    let mut before = open(host(), &folder);
    before.add("SYM001").unwrap();
    let panel = before.panel(before.window);
    let saved = before.windows.saved();
    before.host.save_workspace(&folder, &saved).unwrap();
    drop(before);

    let mut after = open(host(), &folder);
    assert_eq!(after.panel(after.window), panel);
    after.undo();
    assert_eq!(after.symbols(), [SAMPLE_SYMBOL], "with its undo history");
    drop(after);

    let mut hidden = open(host(), &folder);
    let window = hidden.window;
    hide(&mut hidden.host, &mut hidden.windows, window).unwrap();
    let saved = hidden.windows.saved();
    hidden.host.save_workspace(&folder, &saved).unwrap();
    drop(hidden);
    let after = open(host(), &folder);
    assert!(
        panels(after.host.graph()).is_empty(),
        "a hidden one stays hidden"
    );
    assert_eq!(
        after.symbols(),
        [SAMPLE_SYMBOL, "SYM001"],
        "and keeps its list"
    );
}

#[test]
fn a_symbol_whose_plugin_is_gone_keeps_its_row_and_the_others_their_prices() {
    let folder = empty_folder("watchlist-source-gone");
    let mut host = host_with_catalog(&folder);
    load_watchlist(&mut host);
    let mut before = open(host, &folder);
    before.add("SYM001").unwrap();
    let sources = before.sources();
    let saved = before.windows.saved();
    before.host.save_workspace(&folder, &saved).unwrap();
    drop(before);

    let mut host = host_with_sample(&folder);
    load_watchlist(&mut host);
    let mut after = open(host, &folder);
    let sample = sample_node(&after.host).unwrap();
    assert_eq!(
        after.panel(after.window),
        ("+SAMPLE\n-SYM001".into(), vec![sample])
    );

    // The engine puts the source back once its plugin loads.
    after
        .host
        .load_plugin(&crate::test_support::catalog_wasm(), &[])
        .unwrap();
    assert!(is_loose(&after.host), "its row could have a price again");
    settle(&mut after.host, &mut after.windows);
    assert_eq!(after.sources(), sources, "the same source");
    assert_eq!(after.panel(after.window).0, "+SAMPLE\n+SYM001");
}

#[test]
fn a_workspace_whose_watchlist_plugin_is_gone_opens_and_fetches_nothing() {
    let folder = empty_folder("watchlist-plugin-gone");
    let mut host = host_with_catalog(&folder);
    load_watchlist(&mut host);
    let mut before = open(host, &folder);
    before.add("SYM001").unwrap();
    let saved = before.windows.saved();
    before.host.save_workspace(&folder, &saved).unwrap();
    drop(before);

    let mut after = open(host_with_catalog(&folder), &folder);
    assert_eq!(after.windows.keys().len(), 1, "the chart's window opened");
    assert!(after.sources().is_empty());
    assert_eq!(
        after.symbols(),
        [SAMPLE_SYMBOL, "SYM001"],
        "the list is safe"
    );
    let window = after.window;
    assert!(show(&mut after.host, &mut after.windows, window).is_err());
    assert!(after.sources().is_empty(), "and a failed show starts none");
}

#[test]
fn a_damaged_list_reads_as_what_it_still_holds() {
    let mut setup = setup("watchlist-damaged");
    let good = Listed::new(CATALOG_ID, &entry("SYM001"))
        .unwrap()
        .encode()
        .unwrap();
    let mut read = |values: Vec<u8>| {
        let layer = SettingsLayer {
            scope: LayerScope::Workspace,
            version: 1,
            values,
        };
        setup
            .host
            .graph_mut()
            .set_layer(LAYER.to_vec(), layer)
            .unwrap();
        setup.symbols()
    };
    assert!(read(b"not settings".to_vec()).is_empty());
    let values = Settings::new()
        .with("000", 7_i64)
        .with("001", "junk")
        .with("002", good.as_str())
        .with("003", good.as_str());
    assert_eq!(read(values.encode().unwrap()), ["SYM001"], "once");
}

#[test]
fn the_samples_row_puts_the_chart_back_on_the_sample() {
    let mut setup = setup("watchlist-sample");
    let window = setup.window;
    let chart = setup.windows.shown_charts(window)[0];
    let picked = charts::Picked {
        plugin: CATALOG_ID.into(),
        entry: entry("SYM001"),
        timeframe: Some(1),
        window,
        chart,
    };
    let none = std::collections::BTreeMap::new();
    charts::open(&mut setup.host, &mut setup.windows, &bars(), &picked, &none).unwrap();
    assert!(source_of(setup.host.graph(), chart).is_some());
    open_sample(
        &mut setup.host,
        &mut setup.windows,
        &bars(),
        (window, chart),
    )
    .unwrap();
    let graph = setup.host.graph();
    let state = graph.chart(chart).unwrap();
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        (SAMPLE_SYMBOL, "")
    );
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    assert_eq!(Some(candles.inputs[0].node), sample_node(&setup.host));
    assert!(setup.sources().is_empty(), "the chart's source stopped");
    setup.undo();
    assert_eq!(
        setup.host.graph().chart(chart).unwrap().symbol,
        "SYM001",
        "one step"
    );
}
