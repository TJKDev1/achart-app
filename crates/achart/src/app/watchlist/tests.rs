use std::path::Path;

use achart_core::{ChartId, Timestamp};
use achart_desktop::{Host, LogicalSize, MultiWindowApp as _, QuotesStatus, WindowKey};
use achart_draw::input::{Input, Modifiers, NamedKey, PointerAction, PointerEvent};
use achart_draw::{Command, Point};
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_view::LinkGroup;

use super::Edit;
use crate::app::tests::{app, app_with_shell, open_other, press, primary_key};
use crate::app::{AChart, SHOW_WATCHLIST, WATCHLIST_ADD, WATCHLIST_REMOVE};
use crate::bundled::{SAMPLE_SYMBOL, WATCHLIST, WATCHLIST_EDIT_TOPIC};
use crate::foot::Foot;
use crate::picker::draw::Surface;
use crate::test_support::{
    CATALOG_ID, app_without, catalog_wasm, empty_folder, find_text_origin, load_watchlist,
    named_key_press,
};
use crate::watchlist::tests::{entry, names};
use crate::watchlist::{self, Direction, is_panel};

const SIZE: LogicalSize<u32> = LogicalSize::new(1000, 700);

/// The nanoseconds of `count` milliseconds.
const fn millis(count: i64) -> i64 {
    count * 1_000_000
}

/// An app on a new workspace whose shell shows the watchlist, with the catalog test plugin, after the
/// pointer moved over its window.
fn watching(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app_with_shell(folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    load_watchlist(&mut host);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    let _first = draw(&mut app, &mut host, window);
    assert!(app.has_watchlist_on_screen(&host, window));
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

/// Runs a step at `now` as the event loop does, and says whether the windows draw again.
fn step(app: &mut AChart, host: &mut Host, now: i64) -> bool {
    app.before_step(host, Timestamp(now)).unwrap();
    host.step(Timestamp(now)).unwrap();
    app.delivered(host).unwrap()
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
    app.hear_watchlist(host)
}

/// Asks for each of `edits`, as the panel does, and says whether they draw the windows again.
fn ask(app: &mut AChart, host: &mut Host, edits: &[&str]) -> bool {
    for edit in edits {
        host.bus()
            .publish(WATCHLIST_EDIT_TOPIC, edit.as_bytes().to_vec())
            .unwrap();
    }
    host.deliver();
    app.hear_watchlist(host)
}

fn list(host: &mut Host, symbol: &str) {
    watchlist::add(host, CATALOG_ID, &entry(symbol)).unwrap();
}

/// The symbol and timeframe `chart` shows.
fn shown(host: &Host, chart: ChartId) -> (String, String) {
    let state = host.graph().chart(chart).unwrap();
    (state.symbol.clone(), state.timeframe.clone())
}

fn focus(app: &AChart, window: WindowKey) -> ChartId {
    app.windows.window(window).unwrap().focus().unwrap()
}

/// Whether the toast in `window` says `label`.
fn toast(app: &AChart, host: &Host, window: WindowKey, label: &str) -> bool {
    let foot = Foot {
        surface: Surface {
            theme: &app.theme,
            size: SIZE,
        },
        above: 0.0,
        measure: host.measurer(),
    };
    let drawn = app.toasts.draw(window, foot);
    find_text_origin(&drawn, label).is_some()
}

/// What `window` draws.
fn draw(app: &mut AChart, host: &mut Host, window: WindowKey) -> Vec<Command> {
    app.draw(host, window, SIZE).unwrap()
}

#[test]
fn the_shortcut_shows_and_hides_the_watchlist_and_the_menus_mark_it() {
    let folder = empty_folder("watchlist-shortcut");
    let (mut app, mut host, window) = watching(&folder);
    app.sync_toggles(&mut host);
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(true));
    let shortcut = primary_key("l", true);
    assert!(press(&mut app, &mut host, window, &shortcut), "draws again");
    let is_open = |app: &AChart, host: &Host| app.watchlist_in(host.graph(), window).is_some();
    assert!(!is_open(&app, &host));
    assert_eq!(host.graph().undo_label(), Some("Watchlist hidden"));
    app.sync_toggles(&mut host);
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(false));
    press(&mut app, &mut host, window, &shortcut);
    assert!(is_open(&app, &host));
    assert_eq!(host.graph().undo_label(), Some("Watchlist shown"));
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(!is_open(&app, &host), "showing it is a step");
}

#[test]
fn without_the_plugin_the_command_says_so() {
    let folder = empty_folder("watchlist-unavailable");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let revision = host.graph().revision();
    assert!(app.run_command(&mut host, window, SHOW_WATCHLIST));
    assert!(app.notices.shows(window));
    assert_eq!(host.graph().revision(), revision, "nothing changed");
}

#[test]
fn a_new_workspace_shows_an_empty_watchlist_beside_its_chart() {
    let folder = empty_folder("watchlist-new");
    let (mut app, mut host, window) = app_without(&folder, &[]);
    assert!(app.watchlist_in(host.graph(), window).is_some());
    assert!(!host.graph().can_undo(), "and nothing to undo");
    let _first = draw(&mut app, &mut host, window);
    step(&mut app, &mut host, 0);
    let drawn = draw(&mut app, &mut host, window);
    assert!(find_text_origin(&drawn, "Add symbol").is_some());
    assert!(find_text_origin(&drawn, "Watchlist").is_some());

    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    list(&mut host, "SYM012");
    step(&mut app, &mut host, millis(1));
    let drawn = draw(&mut app, &mut host, window);
    for text in ["SYM012", "112.5", "+1.35%"] {
        assert!(find_text_origin(&drawn, text).is_some(), "{text} is drawn");
    }

    let without = empty_folder("watchlist-removed");
    let (app, host, window) = app_without(&without, &[WATCHLIST]);
    assert!(app.watchlist_in(host.graph(), window).is_none());
}

#[test]
fn prices_reach_the_panel_only_while_it_is_open_and_make_no_step() {
    let folder = empty_folder("watchlist-prices");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM012");
    list(&mut host, "SYM008");
    let _walked = host.undo().unwrap();
    let revision = host.graph().revision();
    assert!(step(&mut app, &mut host, 0), "the first price draws");
    let panel = app.watchlist_in(host.graph(), window).unwrap();
    assert!(
        !crate::charts::sources(host.graph()).contains(&panel),
        "no step wakes the panel, which has no inputs either"
    );
    let status = |host: &Host| host.quotes_status(CATALOG_ID);
    assert!(matches!(status(&host), QuotesStatus::Running(Some(_))));
    assert!(!step(&mut app, &mut host, millis(1)), "once");
    assert_eq!(host.graph().revision(), revision, "no edit of the graph");
    assert!(host.graph().can_redo(), "so a redo stays in reach");
    let _walked = host.redo().unwrap();
    assert_eq!(names(&host), ["SYM012", "SYM008"]);
    assert!(step(&mut app, &mut host, millis(2)), "a new row");

    app.run_command(&mut host, window, SHOW_WATCHLIST);
    step(&mut app, &mut host, millis(3));
    assert_eq!(status(&host), QuotesStatus::Idle, "its connection closed");
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    let _shown = draw(&mut app, &mut host, window);
    assert!(
        step(&mut app, &mut host, millis(4)),
        "the new panel gets its rows"
    );
    assert!(matches!(status(&host), QuotesStatus::Running(Some(_))));
}

#[test]
fn prices_show_a_few_times_a_second_and_an_edit_at_once() {
    let folder = empty_folder("watchlist-rate");
    let (mut app, mut host, _) = watching(&folder);
    list(&mut host, "SYM012");
    assert!(step(&mut app, &mut host, 0));
    // The set changes in the step, so its new answers come after the rows of the edit.
    list(&mut host, "SYM014");
    let shown = |app: &AChart| (app.watchlist.shown_at.0, app.watchlist.has_new_prices);
    assert!(
        step(&mut app, &mut host, millis(300)),
        "a row and its price"
    );
    assert_eq!(shown(&app), (millis(300), false));
    app.watchlist.has_new_prices = true;
    step(&mut app, &mut host, millis(499));
    assert_eq!(shown(&app), (millis(300), true), "a price waits");
    step(&mut app, &mut host, millis(500));
    assert_eq!(shown(&app), (millis(500), false), "for the next set");
    list(&mut host, "SYM016");
    assert!(step(&mut app, &mut host, millis(501)), "a new row doesn't");
}

#[test]
fn a_panel_in_each_window_marks_that_windows_chart() {
    let folder = empty_folder("watchlist-windows");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM001");
    let other = open_other(&mut app, &mut host);
    let chart = focus(&app, other);
    host.set_chart_symbol(chart, "SYM001".into()).unwrap();
    app.run_command(&mut host, other, SHOW_WATCHLIST);
    step(&mut app, &mut host, 0);
    let marked = |app: &AChart, window: WindowKey| {
        let shown = app.watchlist.shown.as_ref().unwrap();
        let node = app.watchlist_in(host.graph(), window).unwrap();
        let mark = shown.panels.iter().find(|mark| mark.panel == node);
        mark.unwrap().active.clone()
    };
    assert_eq!(marked(&app, window), SAMPLE_SYMBOL);
    assert_eq!(marked(&app, other), "SYM001");
}

#[test]
fn a_clicked_row_opens_on_the_active_chart_in_the_charts_timeframe() {
    let folder = empty_folder("watchlist-click");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM001");
    list(&mut host, "SYM002");
    let chart = focus(&app, window);
    assert!(click(&mut app, &mut host, "SYM001"), "draws again");
    assert_eq!(
        shown(&host, chart),
        ("SYM001".into(), "1m".into()),
        "its first"
    );
    host.set_chart_timeframe(chart, "5m".into()).unwrap();
    click(&mut app, &mut host, "SYM002");
    assert_eq!(shown(&host, chart), ("SYM002".into(), "5m".into()), "kept");

    let revision = host.graph().revision();
    click(&mut app, &mut host, "SYM002");
    click(&mut app, &mut host, "SYM050");
    assert_eq!(
        host.graph().revision(),
        revision,
        "neither the symbol it shows nor one that isn't listed"
    );
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert_eq!(shown(&host, chart).0, "SYM001", "a click is one step");
}

#[test]
fn a_clicked_row_opens_on_the_charts_linked_to_the_active_one() {
    let folder = empty_folder("watchlist-linked");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM001");
    let sample = crate::workspace::sample_node(&host);
    let bars = app.bars.clone();
    let other = crate::charts::open_window(&mut host, &mut app.windows, &bars, sample).unwrap();
    let charts = [window, other].map(|key| {
        let chart = focus(&app, key);
        app.windows
            .set_link_group(&mut host, key, chart, Some(LinkGroup(1)))
            .unwrap();
        chart
    });
    point_at(&mut app, &mut host, window);
    click(&mut app, &mut host, "SYM001");
    for chart in charts {
        assert_eq!(shown(&host, chart).0, "SYM001", "{chart}");
    }
}

#[test]
fn only_the_watchlists_own_messages_for_the_active_chart_count() {
    let folder = empty_folder("watchlist-others");
    let (mut app, mut host, _) = watching(&folder);
    list(&mut host, "SYM001");
    let revision = host.graph().revision();
    publish_symbol(&mut app, &mut host, "another.panel", None, "SYM001");
    publish_symbol(&mut app, &mut host, WATCHLIST, Some(9), "SYM001");
    ask(&mut app, &mut host, &["removeSYM001", "sort SYM001"]);
    assert_eq!(host.graph().revision(), revision);
}

#[test]
fn adding_picks_an_entry_for_the_list_and_not_the_chart() {
    let folder = empty_folder("watchlist-add");
    let (mut app, mut host, window) = watching(&folder);
    let chart = focus(&app, window);
    let pick = |app: &mut AChart, host: &mut Host, now: i64| {
        assert!(app.picker.is_some(), "the picker opened");
        app.before_step(host, Timestamp(now)).unwrap();
        host.step(Timestamp(now)).unwrap();
        app.before_step(host, Timestamp(now + 1)).unwrap();
        press(app, host, window, &named_key_press(NamedKey::Enter));
    };
    assert!(ask(&mut app, &mut host, &["add"]), "draws again");
    pick(&mut app, &mut host, 0);
    assert!(app.picker.is_none(), "and closed");
    assert_eq!(names(&host), ["SYM000"]);
    assert_eq!(shown(&host, chart).0, SAMPLE_SYMBOL, "the chart stays");
    assert!(toast(&app, &host, window, "SYM000 added"), "with Undo");

    app.run_command(&mut host, window, WATCHLIST_ADD);
    pick(&mut app, &mut host, 10);
    let status = app.picker.as_ref().and_then(|picker| picker.view().status);
    assert_eq!(status.map(|shown| shown.label), Some("Already listed"));
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );

    app.open_picker(&mut host);
    pick(&mut app, &mut host, 20);
    assert_eq!(names(&host), ["SYM000"], "opened for the chart");
    assert_eq!(shown(&host, chart).0, "SYM000");
}

#[test]
fn a_symbol_leaves_and_moves_by_the_panels_wish_and_by_the_command() {
    let folder = empty_folder("watchlist-edit");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM001");
    list(&mut host, "SYM002");
    assert!(ask(&mut app, &mut host, &["up SYM002"]), "draws again");
    assert_eq!(names(&host), ["SYM002", "SYM001"]);
    assert!(
        !toast(&app, &host, window, "SYM002 moved"),
        "nothing to say"
    );
    let moves = ["down SYM002", "down SYM002"];
    assert!(ask(&mut app, &mut host, &moves), "the first one moved it");
    assert_eq!(names(&host), ["SYM001", "SYM002"]);
    assert!(!ask(&mut app, &mut host, &["down SYM002"]), "at the end");
    assert!(
        ask(&mut app, &mut host, &["up SYM002", "down SYM002"]),
        "two moves draw as well as one"
    );
    assert!(ask(&mut app, &mut host, &["remove SYM002"]));
    assert_eq!(names(&host), ["SYM001"]);
    assert!(toast(&app, &host, window, "SYM002 removed"), "with Undo");

    assert!(
        !app.run_command(&mut host, window, WATCHLIST_REMOVE),
        "the chart's symbol isn't listed"
    );
    click(&mut app, &mut host, "SYM001");
    assert!(app.run_command(&mut host, window, WATCHLIST_REMOVE));
    assert!(names(&host).is_empty());
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert_eq!(names(&host), ["SYM001"], "one step back");
}

#[test]
fn a_newer_apps_list_is_kept_and_the_start_says_so() {
    let folder = empty_folder("watchlist-newer");
    let (mut app, mut host, _) = app_without(&folder, &[]);
    assert!(!app.dialogs.is_open());
    host.set_app_state("achart-app.watchlist", 99, b"later".to_vec())
        .unwrap();
    app.save_leaving(&mut host).unwrap();
    drop((app, host));
    let (mut app, mut host, _) = app_without(&folder, &[]);
    assert!(app.dialogs.is_open(), "it says why the list is empty");
    app.save_leaving(&mut host).unwrap();
    let state = host.app_state("achart-app.watchlist").unwrap();
    assert_eq!((state.version, state.value), (99, &b"later"[..]));
}

#[test]
fn a_saved_workspace_opens_with_its_list_and_panel() {
    let folder = empty_folder("watchlist-saved-app");
    let (mut app, mut host, window) = app_without(&folder, &[]);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    list(&mut host, "SYM012");
    app.save_leaving(&mut host).unwrap();
    drop((app, host));
    let (app, host, again) = app_without(&folder, &[]);
    assert_eq!(again, window);
    assert_eq!(names(&host), ["SYM012"]);
    let panels = host.graph().descriptions();
    let count = panels
        .filter(|&(node, _)| is_panel(host.graph(), node))
        .count();
    assert_eq!(count, 1, "the one it had");
    assert!(app.watchlist_in(host.graph(), window).is_some());
}

#[test]
fn the_panels_wishes_read_as_edits() {
    let symbol = || "BTC/USD".to_owned();
    for (message, edit) in [
        ("add", Some(Edit::Add)),
        ("remove BTC/USD", Some(Edit::Remove(symbol()))),
        ("up BTC/USD", Some(Edit::Move(symbol(), Direction::Up))),
        ("down BTC/USD", Some(Edit::Move(symbol(), Direction::Down))),
        ("up A B", Some(Edit::Move("A B".into(), Direction::Up))),
        ("remove", None),
        ("sort BTC/USD", None),
    ] {
        assert_eq!(Edit::parse(message.as_bytes()), edit, "{message}");
    }
    assert_eq!(Edit::parse(&[0xff]), None);
}

#[test]
fn a_watchlist_the_shell_leaves_out_gets_no_prices_and_the_shortcut_shows_it() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-left-out"));
    list(&mut host, "SYM012");
    step(&mut app, &mut host, 0);
    let quoted = |host: &Host| matches!(host.quotes_status(CATALOG_ID), QuotesStatus::Running(_));
    assert!(quoted(&host));
    app.windows
        .shell_command(&mut host, window, "toggle-panels");
    let _hidden = draw(&mut app, &mut host, window);
    step(&mut app, &mut host, millis(250));
    assert!(!quoted(&host), "nobody sees them");
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(false));
    assert!(
        app.watchlist_in(host.graph(), window).is_some(),
        "it's open"
    );

    app.run_command(&mut host, window, SHOW_WATCHLIST);
    let _shown = draw(&mut app, &mut host, window);
    step(&mut app, &mut host, millis(500));
    assert!(quoted(&host));
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(true));
    assert_eq!(app.watchlists(host.graph()).len(), 1, "in place of the old");
    assert!(!app.notices.shows(window));
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(app.watchlist_in(host.graph(), window).is_none());
}

#[test]
fn a_window_with_no_room_for_the_watchlist_says_so_once() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-narrow"));
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    let narrow = LogicalSize::new(240, 700);
    app.draw(&mut host, window, narrow).unwrap();
    assert!(app.notices.shows(window));
    app.notices.close(window);
    app.draw(&mut host, window, narrow).unwrap();
    assert!(!app.notices.shows(window), "only after the command");
}

#[test]
fn prices_keep_coming_after_the_clock_went_back() {
    let folder = empty_folder("watchlist-clock");
    let (mut app, mut host, _) = watching(&folder);
    list(&mut host, "SYM012");
    step(&mut app, &mut host, millis(1_000));
    app.watchlist.has_new_prices = true;
    // What the engine steps at while the clock is behind the last step.
    step(&mut app, &mut host, millis(1_000) + 1);
    assert!(!app.watchlist.has_new_prices, "they reached the panel");
}

#[test]
fn without_a_chart_adding_and_a_click_say_so() {
    let folder = empty_folder("watchlist-no-chart");
    let (mut app, mut host, window) = watching(&folder);
    list(&mut host, "SYM001");
    let chart = focus(&app, window);
    app.windows.close_chart(&mut host, window, chart).unwrap();
    ask(&mut app, &mut host, &["add"]);
    assert!(app.notices.shows(window) && app.picker.is_none());
    app.notices.close(window);
    assert!(click(&mut app, &mut host, "SYM001"));
    assert!(app.notices.shows(window));
}

#[test]
fn another_workspace_shows_its_own_list() {
    let folder = empty_folder("watchlist-workspaces");
    let (mut app, mut host, window) = app_without(&folder, &[]);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    list(&mut host, "SYM012");
    let _first = draw(&mut app, &mut host, window);
    step(&mut app, &mut host, 0);
    assert_eq!(app.watchlist.list(&host).len(), 1);
    assert!(app.run_command(&mut host, window, crate::app::NEW_WORKSPACE));
    assert!(app.watchlist.list.is_none() && app.watchlist.shown.is_none());
}
