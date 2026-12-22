use std::path::Path;

use achart_core::{ChartId, HostEdit, Timestamp};
use achart_desktop::{Host, LogicalSize, MultiWindowApp as _, WindowKey};
use achart_draw::Point;
use achart_draw::input::{Input, Modifiers, NamedKey, PointerAction, PointerEvent};
use achart_host::manifest::Permission;
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_view::LinkGroup;

use crate::app::tests::{app, press, primary_key};
use crate::app::{AChart, SHOW_WATCHLIST, WATCHLIST_ADD, WATCHLIST_REMOVE};
use crate::bundled::{SAMPLE_SYMBOL, WATCHLIST, WATCHLIST_ACTIVE_TOPIC, WATCHLIST_EDIT_TOPIC};
use crate::picker::draw::Surface;
use crate::test_support::{
    CATALOG_ID, catalog_wasm, empty_folder, find_text_origin, finish_loads, load_watchlist,
    named_key_press, run_catalog,
};
use crate::toast::Walk;
use crate::watchlist::tests::entry;
use crate::watchlist::{self, needs_fit, panel_in, panels};

const SIZE: LogicalSize<u32> = LogicalSize::new(1000, 700);

/// An app on a new workspace that shows the watchlist, with the catalog test plugin, after the
/// pointer moved over its window.
fn watching(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    load_watchlist(&mut host);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(panel_in(&host, &app.windows, window).is_some());
    point_at(&mut app, &mut host, window);
    (app, host, window)
}

/// Moves the pointer in `window`, so the panel's messages come from it.
fn point_at(app: &mut AChart, host: &mut Host, window: WindowKey) {
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(5.0, 5.0),
        modifiers: Modifiers::NONE,
    });
    app.input(host, window, &moved, SIZE).unwrap();
}

/// Clicks the row of `symbol`, as the panel tells the app.
fn click(app: &mut AChart, host: &mut Host, symbol: &str) -> bool {
    publish_symbol(app, host, WATCHLIST, None, symbol)
}

fn publish_symbol(
    app: &mut AChart,
    host: &mut Host,
    source: &str,
    group: Option<u64>,
    symbol: &str,
) -> bool {
    let change = SymbolChange {
        source: source.into(),
        group,
        symbol: symbol.into(),
    };
    let message = change.encode().unwrap();
    host.bus().publish(SymbolChange::TOPIC, message).unwrap();
    host.deliver();
    app.delivered(host).unwrap()
}

/// Asks for `edit`, as the panel does.
fn ask(app: &mut AChart, host: &mut Host, edit: &str) -> bool {
    host.bus()
        .publish(WATCHLIST_EDIT_TOPIC, edit.as_bytes().to_vec())
        .unwrap();
    host.deliver();
    app.delivered(host).unwrap()
}

fn list(app: &mut AChart, host: &mut Host, symbol: &str) {
    watchlist::add(host, &mut app.windows, CATALOG_ID, &entry(symbol)).unwrap();
}

fn symbols(host: &Host) -> Vec<String> {
    watchlist::symbols(host.graph())
        .iter()
        .map(|one| one.symbol().to_owned())
        .collect()
}

/// How many sources of the catalog test plugin run.
fn sources(host: &Host) -> usize {
    host.graph()
        .descriptions()
        .filter(|(_, description)| description.kind == CATALOG_ID)
        .count()
}

/// The symbol and timeframe `chart` shows.
fn shown(host: &Host, chart: ChartId) -> (String, String) {
    let state = host.graph().chart(chart).unwrap();
    (state.symbol.clone(), state.timeframe.clone())
}

/// Whether the toast in `window` says `label`.
fn toast(app: &AChart, window: WindowKey, label: &str) -> bool {
    let surface = Surface {
        theme: &app.theme,
        size: SIZE,
    };
    let drawn = app.toasts.draw(window, surface, 0.0);
    find_text_origin(&drawn, label).is_some()
}

#[test]
fn the_shortcut_shows_and_hides_the_watchlist_and_the_menus_mark_it() {
    let folder = empty_folder("watchlist-shortcut");
    let (mut app, mut host, window) = watching(&folder);
    app.sync_toggles(&mut host);
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(true));
    let shortcut = primary_key("L", true);
    assert!(press(&mut app, &mut host, window, &shortcut), "draws again");
    assert!(panels(host.graph()).is_empty());
    app.sync_toggles(&mut host);
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(false));
    press(&mut app, &mut host, window, &shortcut);
    assert!(panel_in(&host, &app.windows, window).is_some());
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(panels(host.graph()).is_empty(), "showing it is a step");
}

#[test]
fn without_the_plugin_the_command_says_so() {
    let folder = empty_folder("watchlist-unavailable");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    assert!(app.run_command(&mut host, window, SHOW_WATCHLIST));
    assert!(app.notices.shows(window));
    assert!(
        watchlist::symbols(host.graph()).is_empty(),
        "nothing changed"
    );
}

#[test]
fn a_clicked_row_opens_on_the_active_chart_in_the_charts_timeframe() {
    let folder = empty_folder("watchlist-click");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    list(&mut app, &mut host, "SYM002");
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    assert!(click(&mut app, &mut host, "SYM001"), "draws again");
    assert_eq!(
        shown(&host, chart),
        ("SYM001".into(), "1m".into()),
        "its first"
    );
    host.set_chart_timeframe(chart, "5m".into()).unwrap();
    click(&mut app, &mut host, "SYM002");
    assert_eq!(shown(&host, chart), ("SYM002".into(), "5m".into()), "kept");
    assert_eq!(sources(&host), 3, "the chart has a source of its own");

    let revision = host.graph().revision();
    click(&mut app, &mut host, "SYM002");
    click(&mut app, &mut host, "SYM050");
    assert_eq!(
        host.graph().revision(),
        revision,
        "neither the symbol it shows nor one that isn't listed"
    );
    click(&mut app, &mut host, SAMPLE_SYMBOL);
    assert_eq!(shown(&host, chart), (SAMPLE_SYMBOL.into(), String::new()));
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert_eq!(shown(&host, chart).0, "SYM002", "a click is one step");
}

#[test]
fn a_clicked_row_opens_on_the_charts_linked_to_the_active_one() {
    let folder = empty_folder("watchlist-linked");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    let sample = crate::workspace::sample_node(&host).unwrap();
    let bars = app.bars.clone();
    let other = crate::charts::open_window(&mut host, &mut app.windows, &bars, sample).unwrap();
    let charts = [window, other].map(|key| {
        let chart = app.windows.window(key).unwrap().focus().unwrap();
        app.windows
            .set_link_group(&mut host, key, chart, Some(LinkGroup(1)))
            .unwrap();
        chart
    });
    point_at(&mut app, &mut host, window);
    for symbol in ["SYM001", SAMPLE_SYMBOL] {
        click(&mut app, &mut host, symbol);
        for chart in charts {
            assert_eq!(shown(&host, chart).0, symbol, "{chart}");
        }
    }
}

#[test]
fn only_the_watchlists_own_messages_for_the_active_chart_count() {
    let folder = empty_folder("watchlist-others");
    let (mut app, mut host, _) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    let revision = host.graph().revision();
    publish_symbol(&mut app, &mut host, "another.panel", None, "SYM001");
    publish_symbol(&mut app, &mut host, WATCHLIST, Some(9), "SYM001");
    ask(&mut app, &mut host, "removeSAMPLE");
    assert_eq!(host.graph().revision(), revision);
}

#[test]
fn add_symbol_picks_an_entry_for_the_list_and_not_the_chart() {
    let folder = empty_folder("watchlist-add");
    let (mut app, mut host, window) = watching(&folder);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    assert!(ask(&mut app, &mut host, "add"), "draws again");
    assert!(app.picker.is_some(), "the picker opened");
    app.before_step(&mut host, Timestamp(0)).unwrap();
    run_catalog(&mut host);
    app.before_step(&mut host, Timestamp(1)).unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(app.picker.is_none(), "and closed");
    assert_eq!(symbols(&host), [SAMPLE_SYMBOL, "SYM000"]);
    assert_eq!(shown(&host, chart).0, SAMPLE_SYMBOL, "the chart stays");
    assert!(toast(&app, window, "SYM000 added"), "with Undo");

    // The same entry again.
    app.run_command(&mut host, window, WATCHLIST_ADD);
    app.before_step(&mut host, Timestamp(2)).unwrap();
    run_catalog(&mut host);
    app.before_step(&mut host, Timestamp(3)).unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    let status = app.picker.as_ref().and_then(|picker| picker.view().status);
    assert_eq!(status.map(|shown| shown.label), Some("Already listed"));
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );

    // Opened for the chart, the picker leaves the list alone.
    app.open_picker(&mut host);
    assert!(!app.watchlist.adding);
}

#[test]
fn a_symbol_leaves_by_its_menu_or_by_the_command() {
    let folder = empty_folder("watchlist-remove");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    assert!(ask(&mut app, &mut host, "remove SYM001"), "draws again");
    assert_eq!(symbols(&host), [SAMPLE_SYMBOL]);
    assert!(toast(&app, window, "SYM001 removed"), "with Undo");
    assert!(app.run_command(&mut host, window, WATCHLIST_REMOVE));
    assert!(symbols(&host).is_empty(), "the active chart's symbol");
    assert!(
        !app.run_command(&mut host, window, WATCHLIST_REMOVE),
        "nothing left to remove"
    );
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert_eq!(symbols(&host), [SAMPLE_SYMBOL], "one step back");
}

#[test]
fn a_panel_the_shell_closes_or_opens_takes_its_sources_along_in_one_step() {
    let folder = empty_folder("watchlist-shell");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    app.settle_watchlist(&mut host);
    let panel = panel_in(&host, &app.windows, window).unwrap();
    app.windows.close_panel(&mut host, window, panel).unwrap();
    assert!(needs_fit(&host), "the shell knows nothing of the sources");
    assert!(app.settle_watchlist(&mut host), "draws again");
    assert_eq!(sources(&host), 0);
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(panel_in(&host, &app.windows, window).is_some());
    assert_eq!(sources(&host), 1, "one undo brings both back");
    assert!(!needs_fit(&host));

    app.run_command(&mut host, window, SHOW_WATCHLIST);
    app.windows
        .open_panel(&mut host, window, WATCHLIST, vec![0x80])
        .unwrap();
    app.settle_watchlist(&mut host);
    assert_eq!(sources(&host), 1, "opened by the shell");
    assert!(!needs_fit(&host));
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(panels(host.graph()).is_empty(), "one undo closes it");
    assert_eq!(sources(&host), 0);
}

#[test]
fn a_second_watchlist_in_a_window_goes_again() {
    let folder = empty_folder("watchlist-twice");
    let (mut app, mut host, window) = watching(&folder);
    app.settle_watchlist(&mut host);
    let first = panel_in(&host, &app.windows, window).unwrap();
    app.windows
        .open_panel(&mut host, window, WATCHLIST, vec![0x80])
        .unwrap();
    assert!(app.settle_watchlist(&mut host));
    assert_eq!(panels(host.graph()), [first]);
}

#[test]
fn sources_left_by_another_edit_stop_in_a_step_of_their_own() {
    let folder = empty_folder("watchlist-left");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    app.settle_watchlist(&mut host);
    // A step that did more than close the panel.
    let panel = panel_in(&host, &app.windows, window).unwrap();
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows.close_panel(&mut host, window, panel).unwrap();
    host.set_chart_symbol(chart, "OTHER".into()).unwrap();
    app.settle_watchlist(&mut host);
    assert_eq!(sources(&host), 0);
    assert_eq!(shown(&host, chart).0, "OTHER", "the other edit stays made");
    let revision = host.graph().revision();
    assert!(!app.settle_watchlist(&mut host), "nothing more to do");
    assert_eq!(host.graph().revision(), revision);
}

#[test]
fn the_panel_hears_the_active_symbol_when_it_changes() {
    let folder = empty_folder("watchlist-active");
    let (mut app, mut host, window) = watching(&folder);
    let heard = host.bus().listen(WATCHLIST_ACTIVE_TOPIC);
    let step = |app: &mut AChart, host: &mut Host, now| {
        app.before_step(host, Timestamp(now)).unwrap();
        host.deliver();
        heard
            .take()
            .into_iter()
            .map(|delivered| String::from_utf8(delivered.message).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(step(&mut app, &mut host, 0), [SAMPLE_SYMBOL]);
    assert!(step(&mut app, &mut host, 1).is_empty(), "once");
    list(&mut app, &mut host, "SYM001");
    assert_eq!(
        step(&mut app, &mut host, 2),
        [SAMPLE_SYMBOL],
        "the edit built the panel again"
    );
    click(&mut app, &mut host, "SYM001");
    assert_eq!(step(&mut app, &mut host, 3), ["SYM001"]);
    click(&mut app, &mut host, "SYM001");
    assert_eq!(
        step(&mut app, &mut host, 4),
        ["SYM001"],
        "a click marks the row, so it hears what the chart shows"
    );
    app.watchlist.forget();
    assert_eq!(step(&mut app, &mut host, 5), ["SYM001"], "after a switch");
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(step(&mut app, &mut host, 6).is_empty(), "no panel to tell");
}

/// Presses the undo shortcut in `window`, or the redo one.
fn walk(app: &mut AChart, host: &mut Host, window: WindowKey, walk: Walk) {
    press(app, host, window, &primary_key("z", walk == Walk::Redo));
    // Every input and every step settles the watchlist.
    point_at(app, host, window);
    app.before_step(host, Timestamp(i64::MAX / 2)).unwrap();
}

#[test]
fn undo_reaches_past_a_removed_source_and_redo_comes_back() {
    let folder = empty_folder("watchlist-unload");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    list(&mut app, &mut host, "SYM002");
    app.settle_watchlist(&mut host);
    let listed = [SAMPLE_SYMBOL, "SYM001", "SYM002"];

    host.unload_plugin(CATALOG_ID).unwrap();
    assert!(needs_fit(&host), "the rows lost their sources");
    point_at(&mut app, &mut host, window);
    assert!(!needs_fit(&host), "the next input mends it");
    assert_eq!(host.graph().undo_label(), Some(watchlist::SETTLED));

    walk(&mut app, &mut host, window, Walk::Undo);
    assert_eq!(symbols(&host), listed);
    assert_eq!(
        host.graph().undo_label(),
        Some("SYM002 added"),
        "the removal went back with its mending step"
    );
    walk(&mut app, &mut host, window, Walk::Undo);
    assert_eq!(symbols(&host), listed[..2], "and then the step before it");
    walk(&mut app, &mut host, window, Walk::Redo);
    assert_eq!(symbols(&host), listed);
    walk(&mut app, &mut host, window, Walk::Redo);
    assert_eq!(host.graph().undo_label(), Some(watchlist::SETTLED));
    assert!(!needs_fit(&host), "redone with the step that mended it");
    for _ in 0..4 {
        walk(&mut app, &mut host, window, Walk::Undo);
    }
    assert!(
        panels(host.graph()).is_empty(),
        "back to before it was shown"
    );
}

#[test]
fn a_source_installed_again_brings_its_rows_back() {
    let folder = empty_folder("watchlist-reinstall");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut app, &mut host, "SYM001");
    host.unload_plugin(CATALOG_ID).unwrap();
    app.settle_watchlist(&mut host);
    assert_eq!(sources(&host), 0);
    host.begin_load(catalog_wasm(), Vec::new()).unwrap();
    for loaded in finish_loads(&mut host, 1) {
        app.plugin_loaded(&mut host, loaded).unwrap();
    }
    assert_eq!(sources(&host), 1);
    assert!(!needs_fit(&host));
    walk(&mut app, &mut host, window, Walk::Undo);
    walk(&mut app, &mut host, window, Walk::Undo);
    assert_eq!(symbols(&host), [SAMPLE_SYMBOL], "older steps stay in reach");
}

#[test]
fn a_source_that_never_starts_is_tried_once_for_each_load() {
    let folder = empty_folder("watchlist-fragile");
    let (mut app, mut host, _) = watching(&folder);
    host.unload_plugin(CATALOG_ID).unwrap();
    host.load_plugin(&catalog_wasm(), &[Permission::Storage])
        .unwrap();
    let mut fragile = entry("FRAGILE");
    fragile.timeframes.clear();
    watchlist::add(&mut host, &mut app.windows, CATALOG_ID, &fragile).unwrap();
    app.refit_watchlist(&mut host);
    let revision = host.graph().revision();
    for step in 0..3 {
        app.before_step(&mut host, Timestamp(step)).unwrap();
        assert!(!app.settle_watchlist(&mut host));
    }
    assert_eq!(host.graph().revision(), revision, "no step tries it again");
}

#[test]
fn steps_that_bring_prices_wake_no_source() {
    let folder = empty_folder("watchlist-wake");
    let (mut app, mut host, _) = watching(&folder);
    let sample = crate::workspace::sample_node(&host).unwrap();
    let panel = panels(host.graph())[0];
    let mut woken = |at: i64| {
        app.before_step(&mut host, Timestamp(at * 1_000_000))
            .unwrap();
        host.step(Timestamp(at * 1_000_000)).unwrap();
        let journal = host.take_journal();
        let wakes = journal.steps.iter().flat_map(|step| &step.edits);
        let nodes: Vec<_> = wakes
            .filter_map(|edit| {
                let HostEdit::Wake { node } = edit else {
                    return None;
                };
                Some(*node)
            })
            .collect();
        (nodes.contains(&sample), nodes.contains(&panel))
    };
    // The second takes in the active symbol the first told the panel.
    let _settled = (woken(0), woken(1));
    assert_eq!(woken(10), (false, false), "a price came");
    assert!(!woken(199).0);
    assert_eq!(woken(200), (true, false), "a tick of the timer");
    assert!(!woken(399).0);
    assert!(woken(400).0);
    assert!(!woken(59_999).1);
    assert!(woken(60_000).1, "the panel looks at the time each minute");
}
