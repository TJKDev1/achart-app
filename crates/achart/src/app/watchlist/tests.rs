use std::path::Path;

use achart_core::{ChartId, Settings, Timestamp};
use achart_desktop::{Host, LogicalSize, MultiWindowApp as _, QuotesStatus, WindowKey};
use achart_draw::input::{Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent};
use achart_draw::theme::LengthToken;
use achart_draw::{Command, Point};
use achart_host::SettingsCodec as _;
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_view::LinkGroup;

use super::Edit;
use crate::app::tests::{app, app_with_shell, open_other, press, primary_key};
use crate::app::{AChart, DARK_MODE, SHOW_WATCHLIST, WATCHLIST_ADD, WATCHLIST_REMOVE};
use crate::bundled::{SAMPLE_SYMBOL, WATCHLIST, WATCHLIST_EDIT_TOPIC};
use crate::foot::Foot;
use crate::picker::draw::Surface;
use crate::test_support::{
    CATALOG_ID, PANEL_ID, app_without, catalog_wasm, empty_folder, find_text_origin,
    load_watchlist, named_key_press, panel_wasm,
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
    assert!(!step(&mut app, &mut host, millis(1)), "the same rows again");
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

/// The catalog's entry whose price is 100 and the number of the source's updates, one a second.
const TICKING: &str = "SYM010";

/// Whether `window` draws `text`.
fn reads(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    let drawn = draw(app, host, window);
    find_text_origin(&drawn, text).is_some()
}

/// Shows `symbol` on the active chart of `window`, which gives the panel its rows at once.
fn mark(app: &AChart, host: &mut Host, window: WindowKey, symbol: &str) {
    let chart = focus(app, window);
    host.set_chart_symbol(chart, symbol.into()).unwrap();
}

/// An app after its step at a second, which brought the price 102.0 only 100 ms after the panel got
/// its rows with 101.0.
fn ticking(folder: &str) -> (AChart, Host, WindowKey) {
    let (mut app, mut host, window) = watching(&empty_folder(folder));
    list(&mut host, TICKING);
    step(&mut app, &mut host, 0);
    mark(&app, &mut host, window, "SYM001");
    step(&mut app, &mut host, millis(900));
    step(&mut app, &mut host, millis(1_000));
    assert!(reads(&mut app, &mut host, window, "101.0"));
    (app, host, window)
}

#[test]
fn a_new_price_waits_200_ms_after_the_last_rows_and_an_edit_does_not() {
    let (mut app, mut host, window) = ticking("watchlist-rate");
    assert!(!step(&mut app, &mut host, millis(1_099)), "it waits");
    assert!(reads(&mut app, &mut host, window, "101.0"));
    assert!(step(&mut app, &mut host, millis(1_100)), "and shows");
    assert!(reads(&mut app, &mut host, window, "102.0"));

    mark(&app, &mut host, window, TICKING);
    step(&mut app, &mut host, millis(1_950));
    assert!(!step(&mut app, &mut host, millis(2_000)), "it waits again");
    mark(&app, &mut host, window, "SYM001");
    assert!(step(&mut app, &mut host, millis(2_001)), "an edit doesn't");
    assert!(
        reads(&mut app, &mut host, window, "103.0"),
        "and it takes the price along"
    );
}

/// Whether the prices of `app`'s watchlist come in, after a step at `now`.
fn is_quoted(app: &mut AChart, host: &mut Host, now: i64) -> bool {
    step(app, host, now);
    matches!(host.quotes_status(CATALOG_ID), QuotesStatus::Running(_))
}

#[test]
fn prices_stop_behind_another_panel_and_the_shortcut_brings_the_watchlist_forward() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-behind"));
    list(&mut host, "SYM012");
    assert!(is_quoted(&mut app, &mut host, 0));
    host.load_plugin(&panel_wasm(), &[]).unwrap();
    let settings = Settings::new().encode().unwrap();
    app.windows
        .open_panel(&mut host, window, PANEL_ID, settings)
        .unwrap();
    draw(&mut app, &mut host, window);
    assert!(!app.has_watchlist_on_screen(&host, window));
    assert!(!is_quoted(&mut app, &mut host, millis(250)), "behind it");

    let revision = host.graph().revision();
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    draw(&mut app, &mut host, window);
    assert!(is_quoted(&mut app, &mut host, millis(500)), "in front");
    assert_eq!(host.graph().revision(), revision, "and no step to undo");
}

#[test]
fn prices_stop_in_a_window_too_narrow_for_the_watchlist() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-no-room"));
    list(&mut host, "SYM012");
    assert!(is_quoted(&mut app, &mut host, 0));
    app.draw(&mut host, window, NARROW).unwrap();
    assert!(!is_quoted(&mut app, &mut host, millis(250)));
    draw(&mut app, &mut host, window);
    assert!(is_quoted(&mut app, &mut host, millis(500)), "wide again");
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
fn the_shortcut_shows_the_watchlist_of_a_hidden_dock_without_a_step() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-left-out"));
    list(&mut host, "SYM012");
    assert!(is_quoted(&mut app, &mut host, 0));
    let panel = app.watchlist_in(host.graph(), window);
    app.windows
        .shell_command(&mut host, window, "toggle-panels");
    draw(&mut app, &mut host, window);
    assert!(!is_quoted(&mut app, &mut host, millis(250)), "hidden");
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(false));

    let revision = host.graph().revision();
    assert!(app.run_command(&mut host, window, SHOW_WATCHLIST));
    draw(&mut app, &mut host, window);
    assert!(
        is_quoted(&mut app, &mut host, millis(500)),
        "the dock shows the watchlist"
    );
    assert_eq!(host.command_state(None, SHOW_WATCHLIST), Some(true));
    assert_eq!(
        app.watchlist_in(host.graph(), window),
        panel,
        "no second panel"
    );
    assert!(!app.notices.shows(window));
    assert_eq!(host.graph().revision(), revision);
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(names(&host).is_empty(), "Undo reaches the edit before it");

    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(app.watchlist_in(host.graph(), window).is_none());
}

/// The size of a window with no room for the dock.
const NARROW: LogicalSize<u32> = LogicalSize::new(240, 700);

#[test]
fn in_a_window_too_narrow_the_command_says_so_and_changes_nothing() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-narrow"));
    for is_open in [true, false] {
        assert_eq!(app.watchlist_in(host.graph(), window).is_some(), is_open);
        list(&mut host, "SYM001");
        let _walked = host.undo().unwrap();
        app.draw(&mut host, window, NARROW).unwrap();
        let revision = host.graph().revision();
        assert!(app.run_command(&mut host, window, SHOW_WATCHLIST));
        assert!(app.notices.shows(window), "open: {is_open}");
        app.notices.close(window);
        assert_eq!(host.graph().revision(), revision, "open: {is_open}");
        assert!(host.graph().can_redo(), "open: {is_open}");

        draw(&mut app, &mut host, window);
        app.run_command(&mut host, window, SHOW_WATCHLIST);
        assert!(!app.notices.shows(window), "it has the room again");
    }
}

/// Presses and lets go of the primary button at `point`.
fn press_at(
    app: &mut AChart,
    host: &mut Host,
    (window, size): (WindowKey, LogicalSize<u32>),
    point: Point,
) {
    for action in [
        PointerAction::Moved,
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        let pointer = Input::Pointer(PointerEvent {
            action,
            point,
            modifiers: Modifiers::NONE,
        });
        app.input(host, window, &pointer, size).unwrap();
    }
}

#[test]
fn the_bars_buttons_take_their_clicks_beside_the_hosts_mark_for_a_hidden_watchlist() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-mark"));
    let length = |app: &AChart, token| app.theme.length(token);
    let small = length(&app, LengthToken::SmallSpace);
    let control = length(&app, LengthToken::ControlHeight);
    app.windows
        .shell_command(&mut host, window, "toggle-panels");
    for width in [1440, 900, 560] {
        let size = LogicalSize::new(width, 700);
        let on = (window, size);
        let drawn = app.draw(&mut host, window, size).unwrap();
        let title = find_text_origin(&drawn, "Watchlist").expect("the host's mark");
        // The mark's edge, `space.small`, its dot as wide, and `space.small` before the title.
        let mark = title.x - 3.0 * small;
        let settings = Point::new(mark - small - control / 2.0, title.y);
        let mode = Point::new(settings.x - control - small, title.y);
        let layout = find_text_origin(&drawn, "Layout").unwrap();

        let was_dark = host.command_state(None, DARK_MODE);
        press_at(&mut app, &mut host, on, mode);
        app.sync_toggles(&mut host);
        assert_ne!(host.command_state(None, DARK_MODE), was_dark, "{width}");

        press_at(&mut app, &mut host, on, Point::new(layout.x + 1.0, title.y));
        let drawn = app.draw(&mut host, window, size).unwrap();
        assert!(find_text_origin(&drawn, "Split right").is_some(), "{width}");
        app.input(&mut host, window, &named_key_press(NamedKey::Escape), size)
            .unwrap();

        press_at(&mut app, &mut host, on, settings);
        assert!(app.settings.is_some(), "{width}");
        app.input(&mut host, window, &named_key_press(NamedKey::Escape), size)
            .unwrap();
        assert!(app.settings.is_none(), "{width}");
    }
}

#[test]
fn in_a_window_too_narrow_layouts_watchlist_says_so_too() {
    let (mut app, mut host, window) = watching(&empty_folder("watchlist-layout"));
    let size = LogicalSize::new(400, 700);
    for is_open in [true, false] {
        assert_eq!(app.watchlist_in(host.graph(), window).is_some(), is_open);
        list(&mut host, "SYM001");
        let _walked = host.undo().unwrap();
        let revision = host.graph().revision();

        for item in ["Layout", "Watchlist"] {
            let drawn = app.draw(&mut host, window, size).unwrap();
            // The host draws its mark for the hidden panel last, so the first "Watchlist" is the menu's.
            let at = find_text_origin(&drawn, item).unwrap_or_else(|| panic!("{item} is drawn"));
            press_at(
                &mut app,
                &mut host,
                (window, size),
                Point::new(at.x + 1.0, at.y - 2.0),
            );
        }
        assert!(app.notices.shows(window), "open: {is_open}");
        app.notices.close(window);
        assert_eq!(app.watchlist_in(host.graph(), window).is_some(), is_open);
        assert_eq!(host.graph().revision(), revision, "open: {is_open}");
        assert!(host.graph().can_redo(), "open: {is_open}");

        draw(&mut app, &mut host, window);
        app.run_command(&mut host, window, SHOW_WATCHLIST);
    }
}

#[test]
fn a_shell_that_leaves_the_watchlist_out_makes_it_unavailable() {
    let (mut app, mut host) = app(&empty_folder("watchlist-no-shell"));
    load_watchlist(&mut host);
    let window = app.windows.keys()[0];
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(
        app.watchlist_in(host.graph(), window).is_some(),
        "another shell may show it"
    );
    assert_eq!(host.graph().undo_label(), Some("Watchlist shown"));
    assert!(!app.notices.shows(window));

    draw(&mut app, &mut host, window);
    let revision = host.graph().revision();
    assert!(app.run_command(&mut host, window, SHOW_WATCHLIST));
    assert!(app.notices.shows(window));
    assert_eq!(host.graph().revision(), revision, "it stays open");
}

#[test]
fn prices_keep_coming_after_the_clock_went_back() {
    // The network wakes steps between two of the timer, each a nanosecond after the one before.
    for (woken, shows) in [(0, true), (3, true), (998, true), (999, false)] {
        let (mut app, mut host, window) = ticking(&format!("watchlist-clock-{woken}"));
        for step in 1..=woken {
            host.step(Timestamp(millis(1_000) + step)).unwrap();
            assert!(!app.delivered(&mut host).unwrap(), "it waits");
        }
        step(&mut app, &mut host, millis(1_000) + woken + 1);
        let shown = reads(&mut app, &mut host, window, "102.0");
        assert_eq!(shown, shows, "after {woken} steps the network woke");
    }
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
