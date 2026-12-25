use std::borrow::Cow;
use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, plugin_panel_in};
use achart_sdk::core::{Licence, Node as _, Timestamp};
use achart_sdk::draw::input::{
    Button, Input as Event, Key as KeyName, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction,
    PointerEvent, TextEvent, TouchEvent, TouchPhase, WheelDelta, WheelEvent,
};
use achart_sdk::draw::semantic::{Node, Role, Sort};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Command, Paint, Point, Rect, Weight};
use achart_sdk::panel::{AppData, Cursor, Event as PanelEvent, Handled, View, Viewed};
use achart_sdk::{Panel as _, Settings, SettingsCodec as _};
use achart_ui::TableRows as _;

use super::{MOST_ROWS, Positions, Spoken, Tab, positions, rows_that_fit};
use half_em::HalfEm;
use made::{Account, FILLS, LIVE, ORDERS, STANDING, data, market, time};

#[path = "../../account-view/src/tests/broken.rs"]
mod broken;
mod costs;
#[path = "../../account-view/src/tests/full.rs"]
mod full;
#[path = "../../account-view/src/tests/half_em.rs"]
mod half_em;
mod looks;
#[path = "../../account-view/src/tests/made.rs"]
mod made;
mod numbers;
mod rows;
mod whatever;

/// The strip in a window as wide as the design's, with room for three rows and half of a fourth.
const VIEW: View = View {
    width: 1108.0,
    height: 161.0,
    step: 1,
    focused: true,
};

/// A panel on `tab` with `account` at a broker the app describes with `lines`.
fn panel(tab: Tab, account: &Account, lines: &[&str]) -> Positions {
    let mut panel = positions(&Settings::new()).unwrap();
    panel.app_data(&market(lines)).unwrap();
    account.give(&mut panel);
    panel.tab = tab;
    view(&mut panel, &VIEW);
    panel
}

fn view(panel: &mut Positions, view: &View) -> Viewed {
    panel.view(view, &Lengths::base(), &HalfEm).unwrap()
}

fn send(panel: &mut Positions, event: Event) -> Handled {
    let event = PanelEvent::Input(event);
    let handled = panel.input(&event, &Lengths::base(), &HalfEm).unwrap();
    view(panel, &VIEW);
    handled
}

fn pointer(action: PointerAction, x: f32, y: f32) -> Event {
    Event::Pointer(PointerEvent {
        action,
        point: Point::new(x, y),
        modifiers: Modifiers::NONE,
    })
}

fn click(panel: &mut Positions, x: f32, y: f32) -> Handled {
    send(panel, pointer(PointerAction::Moved, x, y));
    let pressed = send(
        panel,
        pointer(PointerAction::Pressed(Button::Primary), x, y),
    );
    send(
        panel,
        pointer(PointerAction::Released(Button::Primary), x, y),
    );
    pressed
}

fn key(panel: &mut Positions, name: NamedKey) -> Handled {
    key_in(panel, name, KeyState::Pressed)
}

fn key_in(panel: &mut Positions, name: NamedKey, state: KeyState) -> Handled {
    let key = KeyEvent {
        key: KeyName::Named(name),
        unmodified: KeyName::Named(name),
        state,
        modifiers: Modifiers::NONE,
    };
    send(panel, Event::Key(key))
}

/// A text on the panel.
#[derive(Clone, Debug)]
struct Drawn {
    text: String,
    at: Point,
    color: Paint,
    weight: Weight,
}

fn texts(commands: &[Command]) -> Vec<Drawn> {
    let mut drawn = Vec::new();
    for command in commands {
        if let Command::Text {
            content,
            color,
            origin,
            weight,
            ..
        } = command
        {
            drawn.push(Drawn {
                text: content.clone(),
                at: *origin,
                color: *color,
                weight: *weight,
            });
        } else if let Command::Clip { commands, .. } = command {
            drawn.extend(texts(commands));
        }
    }
    drawn
}

/// What the panel shows, a line for each row from the top, with bars between the texts from the left.
fn shown(panel: &mut Positions, size: &View) -> Vec<String> {
    let mut drawn = texts(&view(panel, size).commands);
    drawn.sort_by(|one, other| {
        let by_row = one.at.y.total_cmp(&other.at.y);
        by_row.then(one.at.x.total_cmp(&other.at.x))
    });
    let rows = drawn.chunk_by(|one, other| (one.at.y - other.at.y).abs() < 0.5);
    let rows = rows.map(|row| {
        let texts = row.iter().map(|drawn| drawn.text.as_str());
        texts.collect::<Vec<_>>().join(" | ")
    });
    rows.collect()
}

/// The rows of `tab` under its titles, in a panel with room for all of them.
fn rows_of(tab: Tab, account: &Account, lines: &[&str]) -> Vec<String> {
    let mut panel = panel(tab, account, lines);
    let tall = View {
        height: 1000.0,
        ..VIEW
    };
    shown(&mut panel, &tall).split_off(2)
}

/// The text `text` in the last View of `panel`.
fn find(panel: &mut Positions, text: &str) -> Drawn {
    let drawn = texts(&view(panel, &VIEW).commands);
    let found = drawn.iter().find(|drawn| drawn.text == text);
    found
        .unwrap_or_else(|| panic!("{text} in {drawn:?}"))
        .clone()
}

#[test]
fn the_tabs_change_the_table_and_count_what_is_at_work() {
    let mut panel = panel(Tab::Positions, &Account::paper(), &LIVE);
    let tabs = "Positions | 1 | Orders | 2 | Balances | History";
    let seen = shown(&mut panel, &VIEW);
    assert_eq!(seen[0], tabs);
    assert_eq!(
        seen[1],
        "Symbol | Size | Average | Last | Value | P/L | Stop | Target"
    );
    let click_on = |panel: &mut Positions, name: &str| {
        let at = find(panel, name).at;
        let handled = click(panel, at.x, at.y);
        assert!(handled.redraw && handled.used);
        shown(panel, &VIEW)[1].clone()
    };
    assert_eq!(
        click_on(&mut panel, "Orders"),
        "Symbol | Side | Type | Size | Filled | Price | From last | Value | P/L"
    );
    assert_eq!(
        click_on(&mut panel, "Balances"),
        "Asset | Total | In orders | Free | Value"
    );
    assert_eq!(
        click_on(&mut panel, "History"),
        "Time | Symbol | Side | Type | Size | Price | Value | Result"
    );
    key(&mut panel, NamedKey::ArrowLeft);
    assert_eq!(panel.tab, Tab::Balances, "the tabs have the keyboard");
    key(&mut panel, NamedKey::Home);
    assert_eq!(panel.tab, Tab::Positions);
    assert_eq!(view(&mut panel, &VIEW).title, "Positions");
}

#[test]
fn what_stands_in_place_of_a_table_says_why() {
    let mut panel = Positions::new();
    let nothing = shown(&mut panel, &VIEW);
    assert_eq!(nothing, ["Positions | Orders | Balances | History", ""]);
    let other = AppData {
        name: "news.1".into(),
        data: Vec::new(),
    };
    panel.app_data(&other).unwrap();
    assert_eq!(shown(&mut panel, &VIEW), nothing, "for another panel");

    let mut say = |lines: &[&str], account: &Account, tab| {
        panel.app_data(&market(lines)).unwrap();
        account.give(&mut panel);
        panel.tab = tab;
        panel.table = None;
        shown(&mut panel, &VIEW).split_off(1)
    };
    let (paper, empty) = (Account::paper(), Account::empty());
    assert_eq!(say(&[], &paper, Tab::Positions), ["No broker"]);
    let needs_key = [LIVE[0], "key-needed"];
    assert_eq!(say(&needs_key, &paper, Tab::Orders), ["Key needed"]);
    assert_eq!(say(&LIVE, &empty, Tab::Positions), ["No positions"]);
    assert_eq!(say(&LIVE, &empty, Tab::Orders), ["No orders"]);
    assert_eq!(say(&LIVE, &empty, Tab::History), ["No history"]);

    let note = find(&mut panel, "No history");
    // Ten letters 6 px wide, in the middle of what is under the tabs.
    assert_eq!(note.at, Point::new(554.0 - 30.0, 32.0 + 64.5 + 3.0));
    let (_, root) = panel.last_view.as_ref().unwrap();
    assert!(hears(root, "No history"));
}

/// Whether a screen reader finds `text` in `tree`.
fn hears(tree: &Node, text: &str) -> bool {
    tree.name == text || tree.children.iter().any(|child| hears(child, text))
}

#[test]
fn a_tab_counts_only_what_there_is() {
    let seen = |account: &Account| {
        let mut panel = panel(Tab::Positions, account, &LIVE);
        shown(&mut panel, &VIEW)
    };
    let mut account = Account::empty();
    let none = "Positions | Orders | Balances | History";
    assert_eq!(seen(&account), [none, "No positions"], "nothing is held");
    account.orders = data(ORDERS, &["9/13:02 1 0.1 0 95000 - - -"]);
    let one = "Positions | Orders | 1 | Balances | History";
    assert_eq!(seen(&account)[0], one);
    account.positions = data(STANDING, &["9/13:02 -0.1 95000 0 1 1"]);
    let both = "Positions | 1 | Orders | 1 | Balances | History";
    assert_eq!(seen(&account)[0], both);
}

#[test]
fn nothing_is_claimed_of_an_account_that_isnt_read_yet() {
    let tabs = "Positions | Orders | Balances | History";
    // What the engine gives for inputs without data.
    let nothing = Account::empty();
    let mut panel = Positions::new();
    for tab in Tab::ALL {
        for account in [&nothing, &Account::paper()] {
            let mut say = |line: &str| {
                panel.app_data(&market(&[LIVE[0], LIVE[1], line])).unwrap();
                account.give(&mut panel);
                panel.tab = tab;
                shown(&mut panel, &VIEW)
            };
            assert_eq!(say("loading"), [tabs, ""], "{tab:?}");
            assert_eq!(say("loading|long"), [tabs, "Loading"], "{tab:?}");
            assert_eq!(say("in-use"), [tabs, "Account in use"], "{tab:?}");
            assert_eq!(say("unreadable"), [tabs, "Account unreadable"], "{tab:?}");
        }
    }
    let note = find(&mut panel, "Account unreadable");
    assert_eq!(note.color, ColorToken::TextMuted.into());
    // Once it is read, it is all there.
    panel.app_data(&market(&LIVE)).unwrap();
    panel.tab = Tab::Positions;
    let row = shown(&mut panel, &VIEW)[2].clone();
    assert!(row.starts_with("BTC/USD | 0.2500 | 95,060.0"), "{row}");
}

#[test]
fn an_account_never_shows_the_rows_of_the_one_before_it() {
    let names = "Positions | Orders | Balances | History";
    let (old, new) = (Account::paper(), Account::empty());
    let at = |later: i64| Timestamp(time("9/13:03").0 + later);
    let since = format!("since|{}", at(500).0);
    let ether = ["symbol|ETH/USD|ETH|USD", "connected", &since];
    for tab in Tab::ALL {
        // The names first, and rows of the old one after them.
        let mut panel = panel(tab, &old, &LIVE);
        panel.app_data(&market(&ether)).unwrap();
        assert_eq!(shown(&mut panel, &VIEW), [names, "Loading"], "{tab:?}");
        old.give_at(at(499), &mut panel, true);
        old.give_at(at(501), &mut panel, false);
        assert_eq!(shown(&mut panel, &VIEW), [names, "Loading"], "{tab:?}");
        new.give_at(at(502), &mut panel, true);
        let named_first = shown(&mut panel, &VIEW);
        assert_eq!(named_first[0], names);
        assert_ne!(named_first[1], "Loading");

        // The rows first, as when the host hands the names over before a View.
        let mut panel = self::panel(tab, &old, &LIVE);
        new.give_at(at(500), &mut panel, true);
        panel.app_data(&market(&ether)).unwrap();
        assert_eq!(shown(&mut panel, &VIEW), named_first, "{tab:?}");
    }
}

/// What the panel shows on each tab.
fn every_tab(panel: &mut Positions) -> [Vec<String>; Tab::ALL.len()] {
    Tab::ALL.map(|tab| {
        panel.tab = tab;
        panel.table = None;
        shown(panel, &VIEW)
    })
}

#[test]
fn an_account_loads_until_its_broker_has_said_what_it_needs() {
    let loading = ["Positions | Orders | Balances | History", "Loading"];
    let whole = Account::paper();
    for tab in Tab::ALL {
        let mut panel = panel(tab, &Account::unsaid(), &LIVE);
        assert_eq!(shown(&mut panel, &VIEW), loading, "{tab:?}");
        // Without a View in between, so the panel itself notices when all of it is there.
        for (index, is_ready) in [(4, false), (3, false), (0, false), (1, true)] {
            whole.give_only(index, &mut panel);
            let is_loading = shown(&mut panel, &VIEW) == loading;
            assert_eq!(is_loading, !is_ready, "{tab:?} {index}");
        }
        whole.give_only(5, &mut panel);
        let seen = shown(&mut panel, &VIEW);
        assert_eq!(seen, shown(&mut self::panel(tab, &whole, &LIVE), &VIEW));
    }
    for index in 0..6 {
        let account = whole.without(index);
        let mut panel = panel(Tab::Positions, &account, &LIVE);
        let is_needed = [0, 1, 4].contains(&index);
        for seen in every_tab(&mut panel) {
            assert_eq!(seen == loading, is_needed, "{index} {seen:?}");
            let claims = ["No positions", "No orders", "No balances"];
            assert!(!claims.contains(&seen[1].as_str()), "{index} {seen:?}");
        }
    }
    let mut unread = Account::paper();
    unread.positions = data(STANDING, &["9/13:02 - 95060 - 7 7"]);
    let mut panel = panel(Tab::Balances, &unread, &LIVE);
    assert_eq!(shown(&mut panel, &VIEW), loading, "it can't be read");
}

#[test]
fn an_account_that_is_moved_away_leaves_nothing_behind() {
    let tabs = "Positions | Orders | Balances | History";
    let new = Account::empty();
    for tab in Tab::ALL {
        let mut panel = panel(tab, &Account::paper(), &LIVE);
        Account::unsaid().give(&mut panel);
        for seen in every_tab(&mut panel) {
            assert_eq!(seen, [tabs, "Loading"]);
        }
        panel.tab = tab;
        for index in 0..6 {
            new.give_only(index, &mut panel);
        }
        let fresh = every_tab(&mut self::panel(tab, &new, &LIVE));
        let seen = shown(&mut panel, &VIEW);
        assert_eq!(Some(&seen), fresh.iter().find(|one| **one == seen));
        assert_eq!(every_tab(&mut panel), fresh);
    }
}

#[test]
fn none_of_the_inputs_is_needed_to_start() {
    let panel = Positions::new();
    let ports = 0..panel.inputs().len();
    assert_eq!(
        ports.filter(|&port| panel.input_is_optional(port)).count(),
        6
    );
}

#[test]
fn data_that_cant_be_read_leaves_no_rows_on_show() {
    let names = "Positions | Orders | Balances | History";
    let mut panel = panel(Tab::Positions, &Account::paper(), &LIVE);
    let before = shown(&mut panel, &VIEW);
    let damaged = AppData {
        data: vec![0xff],
        ..market(&LIVE)
    };
    assert!(panel.app_data(&damaged).is_err());
    assert_eq!(shown(&mut panel, &VIEW), [names, "Account unreadable"]);
    panel.app_data(&market(&LIVE)).unwrap();
    assert_eq!(shown(&mut panel, &VIEW), before);
}

#[test]
fn a_change_shows_with_the_next_view() {
    let mut account = Account::paper();
    let mut panel = panel(Tab::Positions, &account, &LIVE);
    account.bars = data("time close volume", &["9/13:01 96000 2"]);
    account.give_bars(&mut panel);
    assert!(shown(&mut panel, &VIEW)[2].contains("96,000.0 | $24,000.00"));
    panel
        .app_data(&market(&["symbol|ETH/USD|ETH|USD"]))
        .unwrap();
    assert!(shown(&mut panel, &VIEW)[2].starts_with("ETH/USD"));
    account.positions = data(STANDING, &["9/13:05 0 - 0 1 1"]);
    account.give(&mut panel);
    assert_eq!(shown(&mut panel, &VIEW)[1], "No positions");

    panel.tab = Tab::History;
    panel.table = None;
    view(&mut panel, &VIEW);
    account.give_bars(&mut panel);
    assert!(panel.table.is_some(), "no price changes the history");
    account.give_nothing(&mut panel);
    assert!(panel.table.is_some());
}

#[test]
fn a_heading_sorts_by_its_column_up_then_down_then_not() {
    let mut account = Account::paper();
    account.orders = data(
        ORDERS,
        &[
            "9/13:02 1 -0.15 0 - 94400 yes -",
            "9/13:03 2 0.05 0 95800 - - -",
            "9/13:04 3 -0.1 0 - 94000 - -",
            "9/13:05 4 0.02 0 - - - -",
        ],
    );
    let mut panel = panel(Tab::Orders, &account, &LIVE);
    let prices = |panel: &mut Positions| {
        let tall = View {
            height: 400.0,
            ..VIEW
        };
        let rows = shown(panel, &tall).split_off(2);
        let prices = rows.iter().map(|row| row.split(" | ").nth(5).unwrap());
        prices.map(str::to_owned).collect::<Vec<_>>()
    };
    let own = ["94,400.0", "95,800.0", "94,000.0", "\u{2013}"];
    assert_eq!(prices(&mut panel), own);
    let heading = find(&mut panel, "Price");
    assert_eq!(heading.color, ColorToken::TextMuted.into());
    let handled = click(&mut panel, heading.at.x, heading.at.y);
    assert!(handled.used && handled.redraw);
    let up = ["94,000.0", "94,400.0", "95,800.0", "\u{2013}"];
    assert_eq!(prices(&mut panel), up);
    let sorted = find(&mut panel, "Price");
    assert_eq!(sorted.color, ColorToken::Text.into());
    assert_eq!(sorted.at, heading.at, "nothing moves");
    // The mark stands in the space before the title and points up.
    let mark = triangle(&view(&mut panel, &VIEW).commands).unwrap();
    assert!((heading.at.x - 4.0 - mark[1].x).abs() < 0.01);
    assert!((mark[1].x - mark[0].x - 5.5).abs() < 0.01);
    assert!((mark[2].y - 43.0 + 5.5 / 3.0).abs() < 0.01, "{mark:?}");
    assert!((mark[0].y - 43.0 - 5.5 / 3.0).abs() < 0.01, "{mark:?}");

    click(&mut panel, heading.at.x, heading.at.y);
    let down = ["95,800.0", "94,400.0", "94,000.0", "\u{2013}"];
    assert_eq!(prices(&mut panel), down, "what has no price stays last");
    let mark = triangle(&view(&mut panel, &VIEW).commands).unwrap();
    assert!((mark[2].y - 43.0 - 5.5 / 3.0).abs() < 0.01, "{mark:?}");
    assert!((mark[0].y - 43.0 + 5.5 / 3.0).abs() < 0.01, "{mark:?}");
    click(&mut panel, heading.at.x, heading.at.y);
    assert_eq!(prices(&mut panel), own);
    assert_eq!(triangle(&view(&mut panel, &VIEW).commands), None);

    // Another column starts from its least again, and a table keeps its own sorting.
    click(&mut panel, heading.at.x, heading.at.y);
    let symbol = find(&mut panel, "Symbol").at;
    click(&mut panel, symbol.x, symbol.y);
    let mark = triangle(&view(&mut panel, &VIEW).commands).unwrap();
    assert!((symbol.x + 33.0 + 4.0 - mark[0].x).abs() < 0.01, "{mark:?}");
    assert!(mark[2].y < mark[0].y);
    key(&mut panel, NamedKey::Enter);
    let mark = triangle(&view(&mut panel, &VIEW).commands).unwrap();
    assert!(mark[2].y > mark[0].y, "by the keyboard too");
    let history = find(&mut panel, "History").at;
    click(&mut panel, history.x, history.y);
    assert_eq!(triangle(&view(&mut panel, &VIEW).commands), None);
}

#[test]
fn a_heading_reaches_to_the_panels_edge_and_says_how_it_sorts() {
    let mut panel = panel(Tab::Orders, &Account::paper(), &LIVE);
    assert_eq!(headings_sorted(&panel), "");
    for sorted in ["P/L Ascending", "P/L Descending", ""] {
        click(&mut panel, 1107.0, 40.0);
        assert_eq!(headings_sorted(&panel), sorted);
    }
    click(&mut panel, 0.5, 40.0);
    assert_eq!(headings_sorted(&panel), "Symbol Ascending");

    let mut wide = Lengths::base();
    wide.set_length(LengthToken::FocusWidth, 3.0);
    let _drawn = panel.view(&VIEW, &wide, &HalfEm).unwrap();
    let press = pointer(PointerAction::Pressed(Button::Primary), 1107.5, 40.0);
    let press = PanelEvent::Input(press);
    let handled = panel.input(&press, &wide, &HalfEm).unwrap();
    assert!(handled.used, "with a wider ring too");
}

/// Turns the wheel over the rows, which moves them by `y`.
fn scroll(panel: &mut Positions, y: f32) -> Handled {
    let wheel = WheelEvent {
        point: Point::new(500.0, 70.0),
        delta: WheelDelta::Pixels { x: 0.0, y },
        modifiers: Modifiers::NONE,
    };
    send(panel, Event::Wheel(wheel))
}

/// An account with a fill in each of the `minutes` after ten.
fn filled(minutes: std::ops::Range<u8>) -> Account {
    let fill = |minute: u8| format!("8/10:{minute} 8 {minute} 0.{minute} 0 1 95000 - - - -");
    let fills: Vec<String> = minutes.map(fill).collect();
    let mut account = Account::paper();
    account.hand_fills = data(FILLS, &[]);
    account.fills = data(FILLS, &fills.iter().map(String::as_str).collect::<Vec<_>>());
    account
}

/// The time of the first row on show and how far down it is.
fn first_row(panel: &mut Positions) -> (String, f32) {
    let drawn = texts(&view(panel, &VIEW).commands);
    let mut times = drawn.iter().filter(|drawn| drawn.text.starts_with("8 Dec"));
    let time = times.next().unwrap();
    (time.text.replace("8 Dec ", ""), time.at.y)
}

#[test]
fn the_rows_on_show_stay_in_place_when_others_arrive() {
    let mut panel = panel(Tab::History, &filled(10..30), &LIVE);
    let give = |panel: &mut Positions, end: u8| filled(10..end).give_only(2, panel);
    let (first, top) = first_row(&mut panel);
    assert_eq!(first, "10:29");
    give(&mut panel, 31);
    assert_eq!(first_row(&mut panel), ("10:30".into(), top), "at the top");
    scroll(&mut panel, -0.5);
    give(&mut panel, 32);
    let seen = ("10:30".to_owned(), top - 0.5);
    assert_eq!(first_row(&mut panel), seen, "scrolled the least");
    scroll(&mut panel, -9.5);
    assert_eq!(first_row(&mut panel), ("10:30".into(), top - 10.0));
    scroll(&mut panel, -75.0);
    let seen = ("10:28".to_owned(), top - 25.0);
    assert_eq!(first_row(&mut panel), seen);
    give(&mut panel, 34);
    give(&mut panel, 39);
    assert_eq!(first_row(&mut panel), seen, "after two changes");
    give(&mut panel, 39);
    assert_eq!(first_row(&mut panel), seen);
    // The rows it began with are gone, so the next one is held.
    filled(10..28).give_only(2, &mut panel);
    assert_eq!(first_row(&mut panel), ("10:27".into(), top));
}

#[test]
fn a_table_the_user_asks_for_isnt_held() {
    let mut panel = panel(Tab::History, &filled(10..30), &LIVE);
    scroll(&mut panel, -45.0);
    let act = |panel: &mut Positions, title: &str| {
        let at = find(panel, title).at;
        filled(10..31).give_only(2, panel);
        assert!(!panel.held.is_empty());
        let press = PointerAction::Pressed(Button::Primary);
        let press = PanelEvent::Input(pointer(press, at.x, at.y));
        let handled = panel.input(&press, &Lengths::base(), &HalfEm).unwrap();
        assert!(handled.redraw && panel.held.is_empty());
        view(panel, &VIEW);
    };
    act(&mut panel, "Size");
    act(&mut panel, "Orders");
}

#[test]
fn the_ring_is_around_the_rows_once_half_of_its_row_is_away() {
    let mut panel = panel(Tab::Orders, &many_orders(), &LIVE);
    let scroll = |panel: &mut Positions, y| {
        scroll(panel, y);
        ring(panel).map(|ring| (ring.y, ring.height))
    };
    let around = Some((56.0, 105.0));
    for _ in 0..11 {
        key(&mut panel, NamedKey::Tab);
    }
    assert_eq!(scroll(&mut panel, -14.0), Some((42.0, 30.0)));
    assert_eq!(scroll(&mut panel, -1.0), around);
    // The fourth row shows only its upper half at the foot.
    for _ in 0..3 {
        key(&mut panel, NamedKey::ArrowDown);
    }
    assert_eq!(scroll(&mut panel, 29.0), Some((145.0, 30.0)));
    assert_eq!(scroll(&mut panel, 1.0), around);
}

#[test]
fn the_ring_stays_while_the_pointer_moves_and_goes_when_it_presses() {
    let mut panel = panel(Tab::Orders, &Account::paper(), &LIVE);
    key(&mut panel, NamedKey::Tab);
    send(&mut panel, pointer(PointerAction::Moved, 500.0, 60.0));
    assert!(ring(&mut panel).is_some());
    let tab = find(&mut panel, "Orders").at;
    let press = PointerAction::Pressed(Button::Primary);
    send(&mut panel, pointer(press, tab.x, tab.y));
    assert_eq!(ring(&mut panel), None);
}

/// The headings that a screen reader hears are sorted, and how.
fn headings_sorted(panel: &Positions) -> String {
    let (_, root) = panel.last_view.as_ref().unwrap();
    let table = crate::draw::find(root, Role::Table).unwrap();
    let headings = table.children[0].children.iter();
    let sorted = headings.filter(|heading| heading.states.sort != Sort::None);
    let sorted = sorted.map(|heading| format!("{} {:?}", heading.name, heading.states.sort));
    sorted.collect::<Vec<_>>().join(", ")
}

/// The single triangle `commands` fill, if they do.
fn triangle(commands: &[Command]) -> Option<[Point; 3]> {
    commands.iter().find_map(|command| {
        let Command::FillTriangles { triangles, .. } = command else {
            return None;
        };
        let [one] = triangles.as_slice() else {
            return None;
        };
        Some(*one)
    })
}

/// The rectangle around the first shape that `commands` fill with `token`.
fn shape(commands: &[Command], token: ColorToken) -> Option<Rect> {
    shapes(commands, token).first().copied()
}

/// The rectangles around the shapes that `commands` fill with `token`, inside clips too.
fn shapes(commands: &[Command], token: ColorToken) -> Vec<Rect> {
    let mut found = Vec::new();
    for command in commands {
        if let Command::FillTriangles { color, triangles } = command
            && *color == token.into()
        {
            let corners = || triangles.iter().flatten();
            let least = |of: fn(&Point) -> f32| corners().map(of).fold(f32::MAX, f32::min);
            let most = |of: fn(&Point) -> f32| corners().map(of).fold(f32::MIN, f32::max);
            let (x, y) = (least(|corner| corner.x), least(|corner| corner.y));
            found.push(Rect {
                x,
                y,
                width: most(|corner| corner.x) - x,
                height: most(|corner| corner.y) - y,
            });
        } else if let Command::FillRects { color, rects } = command
            && *color == token.into()
        {
            found.extend(rects);
        } else if let Command::Clip { commands, .. } = command {
            found.extend(shapes(commands, token));
        }
    }
    found
}

fn ring(panel: &mut Positions) -> Option<Rect> {
    shape(&view(panel, &VIEW).commands, ColorToken::Focus)
}

/// An account with ten orders, of 0.01 to 0.1.
fn many_orders() -> Account {
    let rows = (1..=10).map(|id| format!("9/13:02 {id} {} 0 95000 - - -", f64::from(id) / 100.0));
    let rows: Vec<String> = rows.collect();
    let mut account = Account::paper();
    account.orders = data(ORDERS, &rows.iter().map(String::as_str).collect::<Vec<_>>());
    account
}

#[test]
fn the_keyboard_goes_through_the_tabs_the_headings_and_the_rows() {
    let mut panel = panel(Tab::Orders, &many_orders(), &LIVE);
    assert_eq!(ring(&mut panel), None);
    key(&mut panel, NamedKey::Tab);
    let tab = ring(&mut panel).unwrap();
    assert!((tab.y - 4.0).abs() < 0.01 && (tab.height - 20.0).abs() < 8.01);
    let orders = find(&mut panel, "Orders").at;
    assert!((tab.x..tab.x + tab.width).contains(&orders.x), "{tab:?}");
    key(&mut panel, NamedKey::Tab);
    let heading = ring(&mut panel).unwrap();
    assert!(heading.x.abs() < 0.01 && (heading.y - 32.0).abs() < 0.01);
    assert!((heading.height - 24.0).abs() < 0.01, "{heading:?}");
    for _ in 0..9 {
        key(&mut panel, NamedKey::Tab);
    }
    let row = |index: f32| Rect {
        x: 0.0,
        y: 56.0 + 30.0 * index,
        width: 1108.0,
        height: 30.0,
    };
    assert_eq!(ring(&mut panel), Some(row(0.0)), "the first row");
    assert!(key(&mut panel, NamedKey::ArrowDown).used);
    assert_eq!(ring(&mut panel), Some(row(1.0)));
    key(&mut panel, NamedKey::End);
    assert_eq!(ring(&mut panel), Some(row(2.0)), "at the foot");
    assert!(shown(&mut panel, &VIEW)[4].contains("0.1000"));

    // It stays with its order when the table is sorted, and is around the rows when they scroll on.
    let size = find(&mut panel, "Size").at;
    let marked = panel.mark;
    click(&mut panel, size.x, size.y);
    assert_eq!(ring(&mut panel), None, "the user took the pointer");
    assert_eq!(panel.mark, marked);
    click(&mut panel, 500.0, 60.0);
    key_in(&mut panel, NamedKey::Shift, KeyState::Released);
    assert_eq!(ring(&mut panel), None, "a key let go of isn't one");
    key_in(&mut panel, NamedKey::ArrowDown, KeyState::Repeated);
    assert!(ring(&mut panel).is_some());
    key(&mut panel, NamedKey::Home);
    assert!(scroll(&mut panel, -90.0).redraw);
    let around = Rect {
        height: VIEW.height - 56.0,
        ..row(0.0)
    };
    assert_eq!(ring(&mut panel), Some(around));
    let elsewhere = View {
        focused: false,
        ..VIEW
    };
    let commands = view(&mut panel, &elsewhere).commands;
    assert_eq!(shape(&commands, ColorToken::Focus), None);
}

#[test]
fn the_pointer_lights_what_is_under_it() {
    let mut panel = panel(Tab::Orders, &many_orders(), &LIVE);
    let lit = |panel: &mut Positions| shape(&view(panel, &VIEW).commands, ColorToken::Hover);
    let over = |panel: &mut Positions, x, y| {
        let handled = send(panel, pointer(PointerAction::Moved, x, y));
        (handled.redraw, handled.cursor, lit(panel))
    };
    let row = |index: f32| Rect {
        x: 0.0,
        y: 56.0 + 30.0 * index,
        width: 1108.0,
        height: 30.0,
    };
    assert_eq!(lit(&mut panel), None);
    let first = over(&mut panel, 500.0, 56.5);
    assert_eq!(first, (true, Cursor::Arrow, Some(row(0.0))));
    let same = over(&mut panel, 510.0, 85.0);
    assert_eq!(same, (false, Cursor::Arrow, Some(row(0.0))));
    let half = over(&mut panel, 510.0, 150.0);
    assert_eq!(half, (true, Cursor::Arrow, Some(row(3.0))), "half a row");

    let heading = find(&mut panel, "Price").at;
    let (redraws, cursor, fill) = over(&mut panel, heading.x, 55.0);
    assert_eq!((redraws, cursor, fill), (true, Cursor::Hand, None));
    assert_eq!(find(&mut panel, "Price").color, ColorToken::Text.into());
    assert_eq!(find(&mut panel, "Size").color, ColorToken::TextMuted.into());

    let history = find(&mut panel, "History");
    assert_eq!(history.color, ColorToken::TextMuted.into());
    let (redraws, cursor, fill) = over(&mut panel, history.at.x, 10.0);
    assert!(redraws && cursor == Cursor::Hand);
    let fill = fill.unwrap();
    assert!((fill.x..fill.x + fill.width).contains(&history.at.x));
    assert_eq!(find(&mut panel, "History").color, ColorToken::Text.into());
    let orders = find(&mut panel, "Orders").at;
    assert_eq!(over(&mut panel, orders.x, 10.0).2, None, "it's chosen");

    // A row scrolled half away lies under the headings and the tabs too.
    scroll(&mut panel, -25.0);
    assert_eq!(over(&mut panel, 1000.0, 31.5).2, None);
    assert_eq!(
        over(&mut panel, heading.x, 40.0),
        (true, Cursor::Hand, None)
    );

    over(&mut panel, 500.0, 70.0);
    let left = send(&mut panel, pointer(PointerAction::Left, 500.0, 60.0));
    assert!(left.redraw && lit(&mut panel).is_none());
}

#[test]
fn a_finger_scrolls_the_rows_and_text_is_not_for_the_panel() {
    let mut panel = panel(Tab::Orders, &many_orders(), &LIVE);
    let touch = |phase, y| {
        Event::Touch(TouchEvent {
            phase,
            finger: 1,
            point: Point::new(500.0, y),
        })
    };
    send(&mut panel, touch(TouchPhase::Started, 140.0));
    send(&mut panel, touch(TouchPhase::Moved, 80.0));
    let first = shown(&mut panel, &VIEW)[2].clone();
    assert!(first.contains("| 0.0300 |"), "{first}");
    let text = PanelEvent::Text(TextEvent::Commit("a".into()));
    let handled = panel.input(&text, &Lengths::base(), &HalfEm).unwrap();
    assert_eq!(handled, Handled::default());
    let event = PanelEvent::Input(pointer(PointerAction::Moved, 5.0, 5.0));
    let early = Positions::new().input(&event, &Lengths::base(), &HalfEm);
    assert_eq!(early, Ok(Handled::default()), "before any View");
}

#[test]
fn a_screen_reader_hears_every_cell_whole() {
    let mut account = Account::paper();
    account.hand_fills = data(
        FILLS,
        &["7/16:28 7/16:28 1 0 0 - - 95000 - exchange EOrder:Insufficient_funds"],
    );
    let mut panel = panel(Tab::History, &account, &LIVE);
    let narrow = View {
        width: 330.0,
        ..VIEW
    };
    view(&mut panel, &narrow);
    let (_, root) = panel.last_view.as_ref().unwrap();
    let table = crate::draw::find(root, Role::Table).unwrap();
    assert_eq!(table.name, "History");
    let names = |node: &Node| {
        let names = node.children.iter().map(|node| node.name.clone());
        names.collect::<Vec<_>>().join(" ")
    };
    assert_eq!(
        names(&table.children[0]),
        "Time Symbol Side Size Price Result"
    );
    let cells = table.children[1].children.iter();
    let cells: Vec<&str> = cells.map(|cell| cell.value.as_str()).collect();
    assert_eq!(
        cells,
        [
            "7 Dec 16:28",
            "BTC/USD",
            "\u{2013}",
            "\u{2013}",
            "95,000.0",
            "Refused, EOrder:Insufficient funds"
        ]
    );
    let tabs = crate::draw::find(root, Role::RadioGroup).unwrap();
    assert_eq!(names(tabs), "Positions  1 Orders  2 Balances History");
    let spoken = Spoken {
        table: panel.table.as_ref().unwrap(),
        places: &[],
    };
    assert_eq!(spoken.len(), 1);
    // The widgets are drawn over, so they get nothing to measure.
    assert!(matches!(spoken.cell(0, 0), Cow::Borrowed("")));
}

#[test]
fn as_many_rows_are_on_show_as_fit() {
    let lengths = Lengths::base();
    let fit = |height: f32| rows_that_fit(height, &lengths);
    assert_eq!([0.0, 86.0, 115.9].map(fit), [1; 3]);
    assert_eq!([116.0, 145.9, 146.0].map(fit), [2, 2, 3]);
    assert_eq!(fit(f32::INFINITY), MOST_ROWS);
}

#[test]
fn the_wasm_panel_shows_the_account() {
    let host = TestHost::default();
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let settings = Settings::new().encode().unwrap();
    let fuel = 1_000_000_000;
    let mut wasm = plugin_panel_in(&host, &wasm, &settings, fuel, Rc::new(HalfEm)).unwrap();
    assert_eq!(wasm.node.inputs(), Positions::new().inputs());
    assert_eq!(wasm.node.outputs(), []);
    assert!((0..6).all(|port| wasm.node.input_is_optional(port)));
    let account = Account::paper();
    wasm.panel
        .app_data(market(&LIVE), Licence::default())
        .unwrap();
    account.give(&mut wasm.node);
    let viewed = wasm.panel.view(VIEW).unwrap();
    let mut native = panel(Tab::Positions, &account, &LIVE);
    assert_eq!(viewed.commands, view(&mut native, &VIEW).commands);
}
