use std::cell::Cell;
use std::rc::Rc;

use achart_host_wasmtime::testing::topics::{SymbolChange, TopicMessage};
use achart_host_wasmtime::testing::{TestHost, plugin_panel_in};
use achart_sdk::core::Licence;
use achart_sdk::core::{Context, Node as _, Rng, Timestamp};
use achart_sdk::draw::input::{
    Button, Input as Event, Key as KeyName, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction,
    PointerEvent,
};
use achart_sdk::draw::text::{Boundary, Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths};
use achart_sdk::draw::{Color, Command, Paint, Point, Rect};
use achart_sdk::panel::{AppData, Event as PanelEvent, Handled, View, Viewed};
use achart_sdk::{Panel, Settings, SettingsCodec as _};
use achart_ui::Rows as _;

use super::{
    EDIT_TOPIC, ID, KeyAction, Spoken, Watchlist, key_action, list_lengths, rows_that_fit,
};
use crate::draw::{ROW_HEIGHT_TOKEN, row_height};
use crate::rows::ROWS;

/// Fuel for each request and message, far more than any of them takes.
const FUEL: u64 = 1_000_000_000;

/// Measures every character as half the size wide, as a fixed-width font would.
pub(crate) struct HalfEm;

impl Measure for HalfEm {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        let width = run.size / 2.0;
        let mut x = 0.0;
        let mut boundaries = Vec::new();
        for (offset, _) in run.content.char_indices() {
            boundaries.push(Boundary { offset, x });
            x += width;
        }
        boundaries.push(Boundary {
            offset: run.content.len(),
            x,
        });
        Metrics {
            advance: x,
            ascent: run.size * 0.75,
            descent: run.size * 0.25,
            boundaries,
        }
    }
}

/// The app data of `rows`, a line each.
fn data(rows: &[&str]) -> AppData {
    AppData {
        name: ROWS.into(),
        data: rows.join("\n").into_bytes(),
    }
}

/// A point on row `index`.
fn on_row(index: u8) -> Point {
    let lengths = Lengths::base();
    let top = lengths.length(LengthToken::FocusWidth);
    Point::new(20.0, top + row_height(&lengths) * (f32::from(index) + 0.5))
}

const VIEW: View = View {
    width: 231.0,
    height: 400.0,
    step: 1,
    focused: true,
};

fn pointer(action: PointerAction, point: Point) -> PanelEvent {
    PanelEvent::Input(Event::Pointer(PointerEvent {
        action,
        point,
        modifiers: Modifiers::NONE,
    }))
}

fn key_event(name: NamedKey, state: KeyState, modifiers: Modifiers) -> KeyEvent {
    KeyEvent {
        key: KeyName::Named(name),
        unmodified: KeyName::Named(name),
        state,
        modifiers,
    }
}

fn key(name: NamedKey) -> PanelEvent {
    let event = key_event(name, KeyState::Pressed, Modifiers::NONE);
    PanelEvent::Input(Event::Key(event))
}

/// A native panel that shows `rows`.
fn native(rows: &[&str]) -> Watchlist {
    let mut panel = Watchlist::new();
    panel.app_data(&data(rows)).unwrap();
    let _first = view(&mut panel, &VIEW);
    panel
}

fn view(panel: &mut Watchlist, view: &View) -> Viewed {
    panel.view(view, &Lengths::base(), &HalfEm).unwrap()
}

fn send(panel: &mut Watchlist, event: &PanelEvent) -> Handled {
    let handled = panel.input(event, &Lengths::base(), &HalfEm).unwrap();
    let _viewed = view(panel, &VIEW);
    handled
}

/// A click of `button` at `point`.
fn click(panel: &mut Watchlist, button: Button, point: Point) {
    send(panel, &pointer(PointerAction::Moved, point));
    send(panel, &pointer(PointerAction::Pressed(button), point));
    send(panel, &pointer(PointerAction::Released(button), point));
}

/// The text of every command in `commands` with its colour and origin, inside clips too.
fn texts(commands: &[Command]) -> Vec<(String, Paint, Point)> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::Text {
                content,
                color,
                origin,
                ..
            } => vec![(content.clone(), *color, *origin)],
            Command::Clip { commands, .. } => texts(commands),
            Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Shadow { .. } => Vec::new(),
        })
        .collect()
}

fn words(commands: &[Command]) -> Vec<String> {
    texts(commands).into_iter().map(|(text, ..)| text).collect()
}

/// The top and left of each shape `commands` fill with `token`, inside clips too.
fn fills(commands: &[Command], token: ColorToken) -> Vec<Point> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::FillTriangles { color, triangles } if *color == token.into() => {
                let corners = triangles.iter().flatten();
                vec![
                    corners.fold(Point::new(f32::MAX, f32::MAX), |least, corner| {
                        Point::new(least.x.min(corner.x), least.y.min(corner.y))
                    }),
                ]
            }
            Command::Clip { commands, .. } => fills(commands, token),
            Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Text { .. }
            | Command::Shadow { .. } => Vec::new(),
        })
        .collect()
}

/// The row whose ground is filled with `token`, if one is.
fn filled_row(viewed: &Viewed, token: ColorToken) -> Option<u8> {
    let tops = fills(&viewed.commands, token);
    assert!(tops.len() <= 1, "one at most");
    let top = tops.first()?.y;
    let height = row_height(&Lengths::base());
    (0..20).find(|&row| {
        let middle = on_row(row).y;
        (middle - height / 2.0 - top).abs() < 1.0
    })
}

#[test]
fn each_row_shows_its_price_and_change_in_columns_and_a_dash_without_one() {
    let mut panel = native(&[
        "u\tUP\t101.5\t+1.50%",
        "\tNONE\t\t",
        "d\tDOWN\t1,900\t\u{2212}5.00%",
        "u\tOLD\t7\t+2.00%\tReconnecting",
    ]);
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(viewed.title, "Watchlist · 1 reconnecting");
    let drawn = texts(&viewed.commands);
    let find = |text: &str| {
        let found = drawn.iter().find(|(content, ..)| content == text);
        found.unwrap_or_else(|| panic!("{text} in {drawn:?}"))
    };
    let color = |text: &str| find(text).1;
    assert_eq!(color("101.5"), ColorToken::Text.into());
    assert_eq!(color("+1.50%"), ColorToken::UpText.into());
    assert_eq!(color("\u{2212}5.00%"), ColorToken::DownText.into());
    assert_eq!(color("\u{2013}"), ColorToken::TextMuted.into());
    assert_eq!(color("7"), ColorToken::TextMuted.into(), "an old price");
    assert_eq!(color("+2.00%"), ColorToken::TextMuted.into(), "its change");

    let half = Lengths::base().length(LengthToken::TextSm) / 2.0;
    let right = |text: &str| {
        let length = text.chars().count();
        find(text).2.x + half * f32::from(u16::try_from(length).unwrap())
    };
    let same = |one: f32, other: f32| (one - other).abs() < 0.001;
    assert!(same(right("+1.50%"), VIEW.width - 12.0), "12 from the edge");
    assert!(same(right("101.5"), right("1,900")), "in one column");
    assert!(same(right("101.5"), right("\u{2013}")));
    assert!(same(find("UP").2.x, 12.0));
}

#[test]
fn the_active_symbols_row_is_marked_and_the_pointer_lights_another() {
    let mut panel = native(&["\tA\t1\t", "a\tB\t2\t", "\tC\t3\t"]);
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(filled_row(&viewed, ColorToken::SelectedRow), Some(1));
    assert_eq!(filled_row(&viewed, ColorToken::SelectedRowMark), Some(1));
    let left = fills(&viewed.commands, ColorToken::SelectedRow)[0].x;
    assert!((left - 4.0).abs() < 0.001, "a small space in");
    assert_eq!(filled_row(&viewed, ColorToken::Hover), None);
    let two = texts(&viewed.commands)
        .into_iter()
        .find(|(text, ..)| text == "2");
    assert_eq!(two.unwrap().1, ColorToken::SelectedRowText.into());

    let moved = send(&mut panel, &pointer(PointerAction::Moved, on_row(2)));
    assert!(moved.redraw);
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(filled_row(&viewed, ColorToken::Hover), Some(2));
    send(&mut panel, &pointer(PointerAction::Moved, on_row(1)));
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(filled_row(&viewed, ColorToken::Hover), None, "selected");
    send(&mut panel, &pointer(PointerAction::Moved, on_row(0)));
    send(&mut panel, &pointer(PointerAction::Left, on_row(0)));
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(filled_row(&viewed, ColorToken::Hover), None, "it left");

    panel.app_data(&data(&["\tA\t1\t", "\tB\t2\t"])).unwrap();
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(filled_row(&viewed, ColorToken::SelectedRow), None);
}

#[test]
fn an_empty_list_offers_to_add_and_nothing_shows_before_the_app_says_so() {
    let mut panel = Watchlist::new();
    assert_eq!(words(&view(&mut panel, &VIEW).commands), [""; 0]);
    panel
        .app_data(&AppData {
            name: "news.1".into(),
            data: Vec::new(),
        })
        .unwrap();
    assert_eq!(words(&view(&mut panel, &VIEW).commands), [""; 0]);
    panel.app_data(&data(&[])).unwrap();
    assert_eq!(words(&view(&mut panel, &VIEW).commands), ["Add symbol"]);
    panel.app_data(&data(&["\tA\t1\t"])).unwrap();
    let words = words(&view(&mut panel, &VIEW).commands);
    assert!(!words.contains(&"Add symbol".to_owned()), "{words:?}");
}

#[test]
fn a_secondary_click_opens_the_menu_of_the_row_under_it() {
    let mut panel = native(&["a\tA\t1\t", "\tB\t2\t", "\tC\t3\t"]);
    click(&mut panel, Button::Secondary, on_row(2));
    assert_eq!(panel.menu_symbol.as_deref(), Some("C"));
    let popover = view(&mut panel, &VIEW).popover.expect("the menu is open");
    assert_eq!(
        words(&popover.commands),
        ["Add symbol", "Move up", "Move down", "Remove"]
    );
    let muted = |popover: &[Command], label: &str| {
        let found = texts(popover).into_iter().find(|(text, ..)| text == label);
        found.unwrap().1 == ColorToken::TextFaint.into()
    };
    assert!(muted(&popover.commands, "Move down"), "it's the last");
    let over_the_menu = pointer(PointerAction::Moved, on_row(1));
    send(&mut panel, &over_the_menu);
    let lit = filled_row(&view(&mut panel, &VIEW), ColorToken::Hover);
    assert_eq!(lit, Some(2), "the row it's for");
    assert!(!muted(&popover.commands, "Move up"));
    let below = Point::new(20.0, VIEW.height - 5.0);
    click(&mut panel, Button::Secondary, below);
    assert_eq!(panel.menu_symbol, None, "no row there");
    assert!(view(&mut panel, &VIEW).popover.is_none(), "so no menu");
    click(&mut panel, Button::Secondary, on_row(0));
    let popover = view(&mut panel, &VIEW).popover.unwrap();
    assert!(muted(&popover.commands, "Move up"), "it's the first");
    let elsewhere = View {
        focused: false,
        ..VIEW
    };
    let popover = view(&mut panel, &elsewhere).popover;
    assert!(popover.is_none(), "the user is in another panel");
}

#[test]
fn a_secondary_click_on_the_open_menu_keeps_the_row_it_is_for() {
    // Long enough to have a row under the whole menu.
    let mut panel = native(&[
        "\tA\t\t", "\tB\t\t", "\tC\t\t", "\tD\t\t", "\tE\t\t", "\tF\t\t",
    ]);
    let press = |panel: &mut Watchlist, point| {
        // Without a View between the events, as a quick user gives the host no time for one.
        let event = pointer(PointerAction::Pressed(Button::Secondary), point);
        panel.input(&event, &Lengths::base(), &HalfEm).unwrap()
    };
    press(&mut panel, on_row(0));
    let menu = panel.menu().expect("the menu is open");
    let item = Point::new(menu.x + menu.width / 2.0, menu.y + menu.height - 1.0);
    assert!(panel.symbol_at(item).is_some(), "over another row");
    assert!(press(&mut panel, item).used);
    assert_eq!(panel.menu_symbol.as_deref(), Some("A"));
    assert_eq!(panel.menu(), Some(menu), "and it stays where it was");

    let elsewhere = Point::new(200.0, on_row(3).y);
    press(&mut panel, elsewhere);
    assert_eq!((panel.menu(), panel.menu_symbol.as_deref()), (None, None));
    press(&mut panel, elsewhere);
    assert_eq!(panel.menu_symbol.as_deref(), Some("D"), "then that row's");
    assert!(panel.menu().is_some());
    send(&mut panel, &key(NamedKey::Escape));
    assert_eq!((panel.menu(), panel.menu_symbol.as_deref()), (None, None));
    send(&mut panel, &pointer(PointerAction::Moved, on_row(1)));
    press(&mut panel, on_row(0));
    let over_the_menu = pointer(PointerAction::Moved, item);
    send(&mut panel, &over_the_menu);
    send(&mut panel, &key(NamedKey::Escape));
    let left = send(&mut panel, &pointer(PointerAction::Left, item));
    assert!(left.redraw, "the row under the closed menu goes dark");
}

#[test]
fn the_arrows_move_the_keyboards_row_until_the_active_symbol_changes() {
    let mut panel = native(&["a\tA\t1\t", "\tB\t2\t", "\tC\t3\t"]);
    assert!(
        !send(&mut panel, &key(NamedKey::Enter)).used,
        "the list isn't focused"
    );
    click(&mut panel, Button::Primary, on_row(0));
    send(&mut panel, &key(NamedKey::ArrowDown));
    send(&mut panel, &key(NamedKey::ArrowDown));
    assert_eq!(panel.marked(), Some(2));
    panel
        .app_data(&data(&["a\tA\t9\t", "\tB\t2\t", "\tC\t3\t"]))
        .unwrap();
    assert_eq!(panel.marked(), Some(2), "a price doesn't");
    panel
        .app_data(&data(&["\tA\t9\t", "a\tB\t2\t", "\tC\t3\t"]))
        .unwrap();
    assert_eq!(panel.marked(), Some(1), "another chart does");
    send(&mut panel, &key(NamedKey::ArrowDown));
    assert!(send(&mut panel, &key(NamedKey::Enter)).used);
    assert_eq!(panel.marked(), Some(2), "it stays on the opened row");
    panel.app_data(&data(&["\tA\t9\t", "a\tB\t2\t"])).unwrap();
    assert_eq!(panel.marked(), Some(1), "the active one, once its row left");
}

#[test]
fn after_a_removal_the_keyboard_goes_to_the_next_row() {
    let mut panel = native(&["a\tA\t\t", "\tB\t\t", "\tC\t\t"]);
    click(&mut panel, Button::Primary, on_row(0));
    send(&mut panel, &key(NamedKey::ArrowDown));
    assert!(send(&mut panel, &key(NamedKey::Delete)).used);
    assert_eq!(panel.mark.as_deref(), Some("C"));
    assert!(send(&mut panel, &key(NamedKey::Backspace)).used);
    assert_eq!(panel.mark.as_deref(), Some("B"), "or the one before");

    let mut panel = native(&["\tA\t\t", "a\tB\t\t", "\tC\t\t"]);
    click(&mut panel, Button::Primary, on_row(1));
    assert!(send(&mut panel, &key(NamedKey::Delete)).used);
    panel.app_data(&data(&["\tA\t\t", "\tC\t\t"])).unwrap();
    assert_eq!(panel.marked(), Some(1), "C, though the active symbol left");
    panel
        .app_data(&data(&["\tA\t\t", "a\tB\t\t", "\tC\t\t"]))
        .unwrap();
    assert_eq!(
        panel.marked(),
        Some(1),
        "an undo brings B back, still active"
    );
    send(&mut panel, &key(NamedKey::ArrowDown));
    panel
        .app_data(&data(&["\tA\t\t", "\tB\t\t", "\tC\t\t"]))
        .unwrap();
    assert_eq!(panel.marked(), None, "the chart shows another symbol");
}

#[test]
fn alt_with_an_arrow_moves_the_row_and_a_held_delete_removes_one() {
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let action = |name, state, modifiers| key_action(&key_event(name, state, modifiers));
    let (pressed, held) = (KeyState::Pressed, KeyState::Repeated);
    assert_eq!(
        action(NamedKey::ArrowUp, pressed, alt),
        Some(KeyAction::MoveUp)
    );
    assert_eq!(
        action(NamedKey::ArrowDown, held, alt),
        Some(KeyAction::MoveDown)
    );
    assert_eq!(action(NamedKey::ArrowDown, pressed, Modifiers::NONE), None);
    assert_eq!(action(NamedKey::ArrowUp, pressed, Modifiers::NONE), None);
    assert_eq!(action(NamedKey::ArrowUp, KeyState::Released, alt), None);
    assert_eq!(action(NamedKey::Delete, held, Modifiers::NONE), None);
    assert_eq!(action(NamedKey::Enter, held, Modifiers::NONE), None);
    assert_eq!(
        action(NamedKey::Enter, pressed, Modifiers::NONE),
        Some(KeyAction::Open)
    );
}

/// The colours of the focus rings in `viewed`: a row's own, and the list's around it.
fn rings(viewed: &Viewed) -> (Option<u8>, usize) {
    let around = viewed.commands.iter().filter(|command| {
        matches!(command, Command::StrokeRects { stroke, .. }
            if stroke.color == ColorToken::Focus.into())
    });
    (filled_row(viewed, ColorToken::Focus), around.count())
}

#[test]
fn the_focus_ring_is_the_keyboards_row_and_the_charted_symbol_keeps_its_mark() {
    let mut panel = native(&["a\tA\t\t", "\tB\t\t", "\tC\t\t"]);
    click(&mut panel, Button::Primary, on_row(0));
    assert_eq!(rings(&view(&mut panel, &VIEW)), (None, 0), "after a click");
    let released = key_event(NamedKey::Enter, KeyState::Released, Modifiers::NONE);
    send(&mut panel, &PanelEvent::Input(Event::Key(released)));
    let after = rings(&view(&mut panel, &VIEW));
    assert_eq!(after, (None, 0), "a key let go");
    send(&mut panel, &key(NamedKey::ArrowDown));
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(rings(&viewed), (Some(1), 0), "after a key");
    for token in [ColorToken::SelectedRow, ColorToken::SelectedRowMark] {
        assert_eq!(filled_row(&viewed, token), Some(0), "{token:?}");
    }
    let elsewhere = View {
        focused: false,
        ..VIEW
    };
    let viewed = view(&mut panel, &elsewhere);
    assert_eq!(rings(&viewed), (None, 0), "the keyboard is elsewhere");
    send(&mut panel, &pointer(PointerAction::Moved, on_row(2)));
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(rings(&viewed), (Some(1), 0), "the pointer only passes");
    click(&mut panel, Button::Primary, on_row(2));
    assert_eq!(rings(&view(&mut panel, &VIEW)), (None, 0), "another click");
}

#[test]
fn the_list_has_the_ring_while_no_shown_row_can() {
    let mut panel = native(&["\tA\t\t", "\tB\t\t"]);
    panel.ui.set_focus(Some(super::LIST));
    panel.keyboard = true;
    let viewed = view(&mut panel, &VIEW);
    assert_eq!(rings(&viewed), (None, 1), "no row is marked");
    send(&mut panel, &key(NamedKey::ArrowDown));
    assert_eq!(rings(&view(&mut panel, &VIEW)), (Some(0), 0));
    send(&mut panel, &key(NamedKey::ArrowDown));
    let one_row = View {
        height: on_row(1).y,
        ..VIEW
    };
    let viewed = view(&mut panel, &one_row);
    assert_eq!(rings(&viewed), (None, 1), "the marked row is cut");
}

#[test]
fn a_price_is_whole_or_not_there_in_a_panel_of_any_width() {
    let rows = [
        ("BTC/USD", "1,234,567.8", "+1.00%"),
        ("DOGE/USD", "0.0501174", "+2.00%"),
        ("SHIB/USDT", "0.000003169", "\u{2212}0.50%"),
    ];
    let lines = rows.map(|(symbol, price, change)| format!("u\t{symbol}\t{price}\t{change}"));
    let mut panel = native(&lines.each_ref().map(String::as_str));
    let mut stages = Vec::new();
    for width in (40..=240_u8).rev() {
        let shape = View {
            width: f32::from(width),
            ..VIEW
        };
        let words = words(&view(&mut panel, &shape).commands);
        let shows = |text: &str| words.iter().any(|word| word == text);
        let is_whole = |word: &String| rows.iter().any(|(_, price, _)| word == price);
        let mut figures = words.iter().filter(|word| word.starts_with(['0', '1']));
        assert!(figures.all(is_whole), "at {width}: {words:?}");
        // The narrowest dock leaves a panel 155.
        if width >= 155 {
            assert!(rows.iter().all(|(_, price, _)| shows(price)), "at {width}");
        }
        let all = |texts: [bool; 3]| {
            assert!(texts.iter().all(|shown| *shown == texts[0]), "at {width}");
            texts[0]
        };
        let stage = (
            all(rows.map(|(symbol, ..)| shows(symbol))),
            all(rows.map(|(.., change)| shows(change))),
        );
        if stages.last() != Some(&stage) {
            stages.push(stage);
        }
    }
    let of_symbol_and_change = [(true, true), (false, true), (true, false), (false, false)];
    assert_eq!(stages, of_symbol_and_change);
}

#[test]
fn a_price_without_room_goes_and_a_long_name_is_cut_before_it() {
    let mut panel = native(&["\tLONGNAME/USD\t0.0501174\t"]);
    let mut at = |rest: f32| {
        // The price is 45 wide, and 24 of the panel's width isn't for texts.
        let width = 24.0 + 45.0 + rest;
        let (_, commands) = list_drawn_in(&mut panel, &View { width, ..VIEW }, &odd_sizes());
        words(&commands)
    };
    assert_eq!(at(7.0 + 60.0), ["0.0501174", "LONGNAME/USD"]);
    assert_eq!(at(7.0 + 59.0), ["0.0501174", "LONGNAME/\u{2026}"]);
    assert_eq!(at(7.0 + 50.0), ["0.0501174", "LONGNAME/\u{2026}"]);
    assert_eq!(at(7.0 + 25.0), ["0.0501174", "LONG\u{2026}"]);
    assert_eq!(at(0.0), ["0.0501174", ""], "the price comes first");
    assert_eq!(at(-1.0), ["LONGNAM\u{2026}"], "but never a part of it");
}

#[test]
fn as_many_whole_rows_show_as_fit() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    lengths.set_plugin_length(ROW_HEIGHT_TOKEN, 29.0);
    let lengths = list_lengths(&lengths);
    for (height, rows) in [(0.0, 1), (63.0, 1), (64.0, 2), (151.0, 5)] {
        assert_eq!(rows_that_fit(height, &lengths), rows, "{height} pixels");
    }
}

/// A theme whose lengths are all different, so a sum that uses the wrong one shows.
fn odd_sizes() -> Lengths {
    let mut lengths = Lengths::base();
    for (token, length) in [
        (LengthToken::FocusWidth, 3.0),
        (LengthToken::SmallSpace, 5.0),
        (LengthToken::MediumSpace, 7.0),
        (LengthToken::MediumRadius, 6.0),
        (LengthToken::SelectedRowMarkWidth, 4.0),
        (LengthToken::TextSm, 10.0),
    ] {
        lengths.set_length(token, length);
    }
    lengths.set_plugin_length(ROW_HEIGHT_TOKEN, 29.0);
    lengths
}

/// The rectangle around `points`.
fn bounds<'a>(points: impl IntoIterator<Item = &'a Point>) -> [f32; 4] {
    points.into_iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[left, top, right, foot], point| {
            [
                left.min(point.x),
                top.min(point.y),
                right.max(point.x),
                foot.max(point.y),
            ]
        },
    )
}

fn assert_near(found: &[f32], wanted: &[f32], what: &str) {
    let near = |(found, wanted): (&f32, &f32)| (found - wanted).abs() < 0.01;
    assert!(
        found.len() == wanted.len() && found.iter().zip(wanted).all(near),
        "{what}: {found:?} and not {wanted:?}"
    );
}

/// The triangles of each fill in `color`.
fn filled(commands: &[Command], color: ColorToken) -> Vec<&[[Point; 3]]> {
    let mut found = Vec::new();
    for command in commands {
        if let Command::FillTriangles {
            color: filled,
            triangles,
        } = command
            && *filled == color.into()
        {
            found.push(triangles.as_slice());
        }
    }
    found
}

/// What `panel` draws in its list, which is all it draws, and the list's place.
fn list_drawn(panel: &mut Watchlist, lengths: &Lengths) -> (Rect, Vec<Command>) {
    list_drawn_in(panel, &VIEW, lengths)
}

fn list_drawn_in(panel: &mut Watchlist, view: &View, lengths: &Lengths) -> (Rect, Vec<Command>) {
    let mut viewed = panel.view(view, lengths, &HalfEm).unwrap();
    match viewed.commands.pop() {
        Some(Command::Clip { rect, commands, .. }) if viewed.commands.is_empty() => {
            (rect, commands)
        }
        other => panic!("one clip and not {other:?} last"),
    }
}

/// A charted row and one without a price, with the pointer over the second, in [`odd_sizes`].
fn two_rows_in_odd_sizes() -> Watchlist {
    let mut panel = native(&["au\tUP\t101.5\t+1.50%", "\tNONE\t\t"]);
    panel.view(&VIEW, &odd_sizes(), &HalfEm).unwrap();
    panel.pointer = Some(Point::new(20.0, 40.0));
    panel
}

#[test]
fn grounds_and_marks_lie_where_the_themes_lengths_put_them() {
    let mut panel = two_rows_in_odd_sizes();
    let mut lengths = odd_sizes();
    let (rect, commands) = list_drawn(&mut panel, &lengths);
    // The list lies a focus ring's width inside the panel.
    let place = [rect.x, rect.y, rect.width];
    assert_near(&place, &[3.0, 3.0, 225.0], "the list");
    // A row's ground is the small space inside the panel, and as high as the row.
    for (token, wanted, middle) in [
        (ColorToken::SelectedRow, [5.0, 3.0, 226.0, 32.0], 17.5),
        (ColorToken::Hover, [5.0, 32.0, 226.0, 61.0], 46.5),
    ] {
        let found = filled(&commands, token);
        let [triangles] = found.as_slice() else {
            panic!("one {token:?}");
        };
        assert_near(&bounds(triangles.iter().flatten()), &wanted, "a ground");
        for [centre, ..] in *triangles {
            assert_near(&[centre.x, centre.y], &[115.5, middle], "its middle");
        }
    }
    let marks = filled(&commands, ColorToken::SelectedRowMark);
    assert_eq!(marks.len(), 1, "the hovered row has none");
    // The mark is its width at the corners' ends too, 6 further in.
    let mark = bounds(marks[0].iter().flatten());
    assert_near(&mark, &[5.0, 3.0, 15.0, 32.0], "the mark");

    lengths.set_length(LengthToken::SelectedRowMarkWidth, 0.0);
    let (_, commands) = list_drawn(&mut panel, &lengths);
    let marks = filled(&commands, ColorToken::SelectedRowMark);
    assert!(marks.is_empty(), "a theme without a mark");
}

#[test]
fn texts_and_rules_lie_where_the_themes_lengths_put_them() {
    let (_, commands) = list_drawn(&mut two_rows_in_odd_sizes(), &odd_sizes());
    // Each character is 5 wide, a line 10 high and its baseline 7.5 down. The column of the changes
    // is 58/12 of the text's size, and the medium space parts it from the prices.
    let price_end = 219.0 - 580.0 / 12.0 - 7.0;
    for (text, x, baseline) in [
        ("UP", 12.0, 20.0),
        ("NONE", 12.0, 49.0),
        ("+1.50%", 189.0, 20.0),
        ("101.5", price_end - 25.0, 20.0),
        ("\u{2013}", price_end - 5.0, 49.0),
    ] {
        let drawn = texts(&commands);
        let (.., at) = drawn.iter().find(|(content, ..)| content == text).unwrap();
        assert_near(&[at.x, at.y], &[x, baseline], text);
    }
    let mut rules = Vec::new();
    for command in &commands {
        if let Command::Segments { segments, .. } = command {
            let ends = segments.iter().flatten();
            rules.extend(ends.flat_map(|point| [point.x, point.y]));
        }
    }
    let feet = [5.0, 32.0, 226.0, 32.0, 5.0, 61.0, 226.0, 61.0];
    assert_near(&rules, &feet, "the rules");
}

/// Counts the measures, each of which is a call to the host in the plugin.
#[derive(Default)]
struct Counting {
    measures: Cell<usize>,
    generation: Cell<u64>,
}

impl Measure for Counting {
    fn measure(&self, run: &Run<'_>) -> Metrics {
        self.measures.set(self.measures.get() + 1);
        HalfEm.measure(run)
    }

    fn generation(&self) -> u64 {
        self.generation.get()
    }
}

#[test]
fn a_view_measures_only_the_texts_that_changed() {
    let mut panel = native(&["u\tA\t1\t+1.00%", "u\tB\t2\t+2.00%"]);
    let counting = Counting::default();
    let measures = |panel: &mut Watchlist| {
        counting.measures.set(0);
        panel.view(&VIEW, &Lengths::base(), &counting).unwrap();
        counting.measures.get()
    };
    counting.generation.set(1);
    assert!(measures(&mut panel) > 4, "the first View measures them all");
    assert_eq!(measures(&mut panel), 0, "the same texts again");
    let changed = data(&["u\tA\t3\t+3.00%", "u\tB\t2\t+2.00%"]);
    panel.app_data(&changed).unwrap();
    let new = measures(&mut panel);
    assert!((2..=3).contains(&new), "a price and its change: {new}");
    let back = data(&["u\tA\t1\t+1.00%", "u\tB\t2\t+2.00%"]);
    panel.app_data(&back).unwrap();
    assert!(measures(&mut panel) >= 2, "a text that left is forgotten");
    counting.generation.set(2);
    assert!(measures(&mut panel) > 4, "other fonts measure otherwise");
}

#[test]
fn a_list_longer_than_the_panel_keeps_its_place_as_prices_come() {
    let rows: Vec<String> = (0..40).map(|index| format!("\tS{index:02}\t1\t")).collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let mut panel = native(&rows);
    let shows = |panel: &mut Watchlist, symbol: &str| {
        words(&view(panel, &VIEW).commands).contains(&symbol.to_owned())
    };
    assert!(shows(&mut panel, "S00") && !shows(&mut panel, "S39"));
    click(&mut panel, Button::Primary, on_row(3));
    for _ in 0..40 {
        send(&mut panel, &key(NamedKey::ArrowDown));
    }
    assert!(!shows(&mut panel, "S00") && shows(&mut panel, "S39"));
    let priced: Vec<String> = rows.iter().map(|row| row.replace('1', "2")).collect();
    let priced: Vec<&str> = priced.iter().map(String::as_str).collect();
    panel.app_data(&data(&priced)).unwrap();
    assert!(shows(&mut panel, "S39"), "the list stays scrolled");
}

#[test]
fn a_symbol_that_joins_or_moves_scrolls_into_view() {
    let rows = |symbols: &[usize]| -> AppData {
        let rows: Vec<String> = symbols
            .iter()
            .map(|index| format!("\tS{index:02}\t1\t"))
            .collect();
        data(&rows.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let fit = rows_that_fit(VIEW.height, &list_lengths(&Lengths::base()));
    let foot = on_row(u8::try_from(fit - 1).unwrap()).y + row_height(&Lengths::base()) / 2.0;
    // The list also draws the row its foot would cut.
    let shows = |panel: &mut Watchlist, symbol: &str| {
        let drawn = texts(&view(panel, &VIEW).commands);
        let mut shown = drawn.iter().filter(|(.., at)| (0.0..foot).contains(&at.y));
        shown.any(|(text, ..)| text == symbol)
    };
    let list: Vec<usize> = (0..40).collect();
    let mut panel = Watchlist::new();
    panel.app_data(&rows(&list)).unwrap();
    assert!(shows(&mut panel, "S00"), "the first rows scroll nowhere");
    let longer: Vec<usize> = (0..41).collect();
    panel.app_data(&rows(&longer)).unwrap();
    assert!(
        shows(&mut panel, "S40") && !shows(&mut panel, "S00"),
        "added"
    );
    let mut front = longer.clone();
    front.insert(0, 50);
    panel.app_data(&rows(&front)).unwrap();
    assert!(
        shows(&mut panel, "S50"),
        "an undo that brings the first back"
    );

    // Down with Alt, past the last row that shows.
    let mut order = front;
    let foot_row = fit - 1;
    click(
        &mut panel,
        Button::Primary,
        on_row(u8::try_from(foot_row).unwrap()),
    );
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let down = key_event(NamedKey::ArrowDown, KeyState::Pressed, alt);
    let symbol = format!("S{:02}", order[foot_row]);
    for at in foot_row..foot_row + 3 {
        send(&mut panel, &PanelEvent::Input(Event::Key(down.clone())));
        order.swap(at, at + 1);
        panel.app_data(&rows(&order)).unwrap();
        assert!(shows(&mut panel, &symbol), "{symbol} at {}", at + 1);
    }
    assert!(!shows(&mut panel, "S50"), "it scrolled");

    // The move is over, so the next prices leave the list where the user takes it.
    for _ in 0..40 {
        send(&mut panel, &key(NamedKey::ArrowDown));
    }
    panel.app_data(&rows(&order)).unwrap();
    assert!(shows(&mut panel, "S40") && !shows(&mut panel, &symbol));
}

#[test]
fn the_title_names_the_period_all_changes_share() {
    let title = |rows: &[&str]| view(&mut native(rows), &VIEW).title;
    assert_eq!(title(&["uh\tA\t1\t+1.00%", "\tB\t\t"]), "Watchlist · 24h");
    assert_eq!(title(&["uh\tA\t1\t+1.00%", "u\tB\t1\t+1.00%"]), "Watchlist");
    assert_eq!(title(&["\tA\t1\t"]), "Watchlist", "no change");

    let narrow = View {
        width: 100.0,
        ..VIEW
    };
    let mut panel = native(&["uh\tBTC/USD\t96,631.9\t+1.00%"]);
    assert_eq!(view(&mut panel, &narrow).title, "Watchlist", "no room");
    assert_eq!(view(&mut panel, &VIEW).title, "Watchlist · 24h");
}

/// What `panel` draws `text` in at `width`, if it does, and its title.
fn ink_and_title(panel: &mut Watchlist, width: f32, text: &str) -> (Option<Paint>, String) {
    let viewed = view(panel, &View { width, ..VIEW });
    let drawn = texts(&viewed.commands);
    let ink = drawn.iter().find(|(content, ..)| content == text);
    (ink.map(|found| found.1), viewed.title)
}

#[test]
fn a_lost_connection_mutes_its_rows_and_shows_in_the_heading_at_any_width() {
    let mut panel = native(&[
        "auh\tBTC/USD\t96,631.9\t+1.00%\tReconnecting\t#4a5557",
        "uh\tFARTCOIN/USD\t0.06692\t+2.00%\tReconnecting\t",
        "\tNONE\t\t\t\t",
    ]);
    let charted = Some(Paint::Color(Color::rgb(0x4a, 0x55, 0x57)));
    let muted = Some(ColorToken::TextMuted.into());
    let (full, narrowest) = (231.0, 161.0);
    for (width, change) in [(full, muted), (narrowest, None)] {
        let mut ink = |text: &str| ink_and_title(&mut panel, width, text);
        let title = "Watchlist · Reconnecting".to_owned();
        assert_eq!(ink("96,631.9"), (charted, title), "in {width}");
        assert_eq!(ink("0.06692").0, muted, "in {width}");
        assert_eq!(ink("+1.00%").0, change.and(charted), "in {width}");
        assert_eq!(ink("+2.00%").0, change, "in {width}");
        assert_eq!(ink("Reconnecting").0, None, "not in the rows");

        let list = panel.last_view.as_ref().and_then(|last| last.list.as_ref());
        let spoken: Vec<&str> = list
            .unwrap()
            .children
            .iter()
            .map(|row| row.name.as_str())
            .collect();
        let rows = [
            "BTC/USD 96,631.9 +1.00% Reconnecting",
            "FARTCOIN/USD 0.06692 +2.00% Reconnecting",
            "NONE \u{2013}",
        ];
        assert_eq!(spoken, rows, "a screen reader hears it in {width}");
    }
}

#[test]
fn one_lost_source_of_two_leaves_the_others_rows_as_they_are() {
    let mut panel = native(&[
        "uh\tA/USD\t1.5\t+1.00%\tOffline\t",
        "uh\tB/USD\t2.5\t+2.00%\t\t",
        "dh\tC/USD\t3.5\t+3.00%\tOffline\t",
    ]);
    let mut ink = |text: &str| ink_and_title(&mut panel, 231.0, text);
    let (live, title) = ink("+2.00%");
    assert_eq!(live, Some(ColorToken::UpText.into()));
    assert_eq!(title, "Watchlist · 2 offline", "not the whole list");
    assert_eq!(ink("2.5").0, Some(ColorToken::Text.into()));
    for old in ["1.5", "+1.00%", "3.5", "+3.00%"] {
        assert_eq!(ink(old).0, Some(ColorToken::TextMuted.into()), "{old}");
    }
    assert_eq!(
        ink_and_title(&mut panel, 100.0, "").1,
        "Watchlist · 2 offline"
    );

    let mut both = native(&["\tA\t1\t\tOffline\t", "\tB\t2\t\tFailed\t"]);
    let title = view(&mut both, &VIEW).title;
    assert_eq!(title, "Watchlist · 1 offline", "each word for its own rows");
}

#[test]
fn an_input_asks_for_a_drawing_only_if_something_changed() {
    let mut panel = native(&["\tA\t\t", "\tB\t\t", "\tC\t\t"]);
    click(&mut panel, Button::Primary, on_row(1));
    assert!(send(&mut panel, &pointer(PointerAction::Moved, on_row(0))).redraw);
    let again = pointer(PointerAction::Moved, on_row(0));
    assert!(!send(&mut panel, &again).redraw, "the same row");
    // The host gives the panel the focus only after the press.
    let _unfocused = view(
        &mut panel,
        &View {
            focused: false,
            ..VIEW
        },
    );
    let press = pointer(PointerAction::Pressed(Button::Secondary), on_row(1));
    let opened = panel.input(&press, &Lengths::base(), &HalfEm).unwrap();
    assert!(opened.redraw && panel.menu().is_some());
    send(&mut panel, &key(NamedKey::Escape));
    send(&mut panel, &key(NamedKey::ArrowDown));
    assert!(
        send(&mut panel, &key(NamedKey::Delete)).redraw,
        "the ring moves"
    );
}

#[test]
fn a_screen_reader_hears_the_whole_row() {
    let panel = native(&["u\tA\t1.5\t+1.00%", "\tB\t\t"]);
    let spoken = Spoken(panel.listed());
    assert_eq!(spoken.row(0), "A 1.5 +1.00%");
    assert_eq!(spoken.row(1), "B \u{2013}");
    let old = native(&["u\tA\t1.5\t+1.00%\tReconnecting"]);
    assert_eq!(Spoken(old.listed()).row(0), "A 1.5 +1.00% Reconnecting");
    assert_eq!(spoken.row(2), "");
}

#[test]
fn the_wasm_panel_shows_the_apps_rows_and_tells_it_what_the_user_did() {
    let host = TestHost::default();
    let symbols = host.bus.listen(SymbolChange::TOPIC);
    let edits = host.bus.listen(EDIT_TOPIC);
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let settings = Settings::new().encode().unwrap();
    let mut panel = plugin_panel_in(&host, &wasm, &settings, FUEL, Rc::new(HalfEm)).unwrap();
    assert!(panel.node.inputs().is_empty() && panel.node.outputs().is_empty());
    let mut rng = Rng::new(1);
    let mut context = Context::new(Timestamp(0), &mut rng, true);
    assert_eq!(Watchlist::new().update(&mut context, &[]), Ok(Vec::new()));
    let rows = data(&["a\tBTC/USD\t96,631.9\t+1.92%", "\tETH/USD\t\t"]);
    panel.panel.app_data(rows, Licence::default()).unwrap();
    let viewed = panel.panel.view(VIEW).unwrap();
    assert_eq!(filled_row(&viewed, ColorToken::SelectedRow), Some(0));
    assert!(words(&viewed.commands).contains(&"96,631.9".to_owned()));

    for action in [
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        panel.panel.input(pointer(action, on_row(1))).unwrap();
        panel.panel.view(VIEW).unwrap();
    }
    for name in [NamedKey::ArrowDown, NamedKey::Enter] {
        panel.panel.input(key(name)).unwrap();
    }
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let down = key_event(NamedKey::ArrowDown, KeyState::Pressed, alt);
    panel
        .panel
        .input(PanelEvent::Input(Event::Key(down)))
        .unwrap();
    panel.panel.input(key(NamedKey::Delete)).unwrap();
    let _unreached = host.bus.deliver();
    let clicked: Vec<SymbolChange> = symbols
        .take()
        .iter()
        .map(|delivered| SymbolChange::decode(&delivered.message).unwrap())
        .collect();
    let change = SymbolChange {
        source: ID.into(),
        group: None,
        symbol: "ETH/USD".into(),
    };
    assert_eq!(clicked, [change.clone(), change], "a click, then Enter");
    let asked: Vec<String> = edits
        .take()
        .into_iter()
        .map(|edit| String::from_utf8(edit.message).unwrap())
        .collect();
    assert_eq!(asked, ["down ETH/USD", "remove ETH/USD"]);
}
