use std::path::Path;

use achart_core::{Edge, LayerScope, NodeId, Settings, SettingsLayer, Walked};
use achart_desktop::{Dialogs, Host, WindowKey, Windows};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::saved::{LAYER, VERSION};
use super::{
    MAX_SYMBOLS, NotAdded, ROWS, add, close_window, fetches_unseen, hide, needs_fit, panel_in,
    panels, remove, settle, show, symbols, wires,
};
use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::charts;
use crate::in_use::Access;
use crate::test_support::{
    CATALOG_ID, bars, catalog_wasm, empty_folder, hand_empty_preferences, host_with_catalog,
    host_with_sample, load_watchlist, redo, undo,
};
use crate::workspace::{self, Location, sample_node};

pub(crate) fn timeframe(count: u32, unit: TimeUnit) -> Timeframe {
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
        symbols(self.host.graph())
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
        assert!(!needs_fit(&self.host), "the graph matches the list");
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
    assert_eq!(setup.add("SYM001"), Err(NotAdded::AlreadyListed));
    assert_eq!(
        add(
            &mut setup.host,
            &mut setup.windows,
            "another",
            &entry("SYM001")
        ),
        Err(NotAdded::AlreadyListed),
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
        Some("SYM019"),
        "in order"
    );
    assert_eq!(setup.add("SYM100"), Err(NotAdded::Full));
}

#[test]
fn sources_run_only_while_a_watchlist_is_open() {
    let mut setup = setup("watchlist-hide");
    let window = setup.window;
    setup.add("SYM001").unwrap();
    hide(&mut setup.host, &mut setup.windows, window).unwrap();
    assert!(setup.sources().is_empty(), "nothing fetches");
    assert!(panels(setup.host.graph()).is_empty());
    assert!(!needs_fit(&setup.host));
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
    after.host.load_plugin(&catalog_wasm(), &[]).unwrap();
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

/// Saves `setup` in `folder` and opens it again on `host`.
fn reopened(setup: Setup, folder: &Path, host: Host) -> Setup {
    let mut setup = setup;
    let saved = setup.windows.saved();
    setup.host.save_workspace(folder, &saved).unwrap();
    drop(setup);
    open(host, folder)
}

/// A host in `folder` without the catalog test plugin.
fn host_without_catalog(folder: &Path) -> Host {
    let mut host = host_with_sample(folder);
    load_watchlist(&mut host);
    host
}

#[test]
fn a_symbol_removed_while_its_plugin_is_gone_never_fetches_again() {
    let folder = empty_folder("watchlist-privacy");
    let mut host = host_with_catalog(&folder);
    load_watchlist(&mut host);
    let mut before = open(host, &folder);
    before.add("SYM001").unwrap();
    before.add("SYM002").unwrap();
    let kept = before.sources()[1];
    let mut after = reopened(before, &folder, host_without_catalog(&folder));
    assert_eq!(
        remove(&mut after.host, &mut after.windows, "SYM001"),
        Ok(true)
    );
    // Its node is still in the file, so another start mustn't bring it back either.
    let mut again = reopened(after, &folder, host_without_catalog(&folder));
    again.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    assert!(fetches_unseen(&again.host), "the engine started it");
    settle(&mut again.host, &mut again.windows);
    assert!(!fetches_unseen(&again.host));
    assert_eq!(again.sources(), [kept], "only the listed symbol's runs");
    assert_eq!(again.panel(again.window).0, "+SAMPLE\n+SYM002");
    let revision = again.host.graph().revision();
    settle(&mut again.host, &mut again.windows);
    assert_eq!(again.host.graph().revision(), revision, "all forgotten");
}

#[test]
fn a_watchlist_closed_while_a_plugin_is_gone_stays_quiet_when_it_returns() {
    let folder = empty_folder("watchlist-closed-gone");
    let mut host = host_with_catalog(&folder);
    load_watchlist(&mut host);
    let mut before = open(host, &folder);
    before.add("SYM001").unwrap();
    let mut after = reopened(before, &folder, host_without_catalog(&folder));
    let window = after.window;
    hide(&mut after.host, &mut after.windows, window).unwrap();
    after.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    assert!(fetches_unseen(&after.host));
    settle(&mut after.host, &mut after.windows);
    assert!(after.sources().is_empty());
    show(&mut after.host, &mut after.windows, window).unwrap();
    assert_eq!(after.panel(window).0, "+SAMPLE\n+SYM001", "and shows again");
    assert_eq!(after.sources().len(), 1);
}

/// Sets the field `name` of the list's layer, as another app might.
fn damage(setup: &mut Setup, version: u32, name: &str, value: i64) {
    let layer = setup.host.graph().layer(LAYER).unwrap();
    let values = Settings::decode(&layer.values).unwrap().with(name, value);
    let layer = SettingsLayer {
        scope: LayerScope::Workspace,
        version,
        values: values.encode().unwrap(),
    };
    let graph = setup.host.graph_mut();
    graph.set_layer(LAYER.to_vec(), layer).unwrap();
}

#[test]
fn a_symbol_that_doesnt_read_stops_and_stays_saved() {
    let mut setup = setup("watchlist-unread");
    setup.add("SYM001").unwrap();
    setup.add("SYM002").unwrap();
    damage(&mut setup, VERSION, "001.symbol", 7);
    assert!(fetches_unseen(&setup.host), "no row shows its price");
    settle(&mut setup.host, &mut setup.windows);
    assert_eq!(setup.panel(setup.window).0, "+SAMPLE\n+SYM002");
    assert_eq!(setup.sources().len(), 1);
    setup.add("SYM003").unwrap();
    let layer = setup.host.graph().layer(LAYER).unwrap();
    let values = Settings::decode(&layer.values).unwrap();
    assert_eq!(values.int("001.symbol"), Ok(7), "written back as it was");
    assert_eq!(values.str("001.id"), Ok("SYM001"));
}

#[test]
fn a_newer_apps_list_is_never_written_over() {
    let mut setup = setup("watchlist-newer");
    damage(&mut setup, VERSION + 1, "columns", 3);
    let kept = setup.host.graph().layer(LAYER).cloned();
    let window = setup.window;
    assert_eq!(setup.add("SYM001"), Err(NotAdded::Unreadable));
    assert_eq!(
        remove(&mut setup.host, &mut setup.windows, SAMPLE_SYMBOL),
        Err(NotAdded::Unreadable)
    );
    settle(&mut setup.host, &mut setup.windows);
    hide(&mut setup.host, &mut setup.windows, window).unwrap();
    show(&mut setup.host, &mut setup.windows, window).unwrap();
    assert_eq!(setup.host.graph().layer(LAYER), kept.as_ref());
    assert!(!needs_fit(&setup.host), "nothing to mend over and over");
}
