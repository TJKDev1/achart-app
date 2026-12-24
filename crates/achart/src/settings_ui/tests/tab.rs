//! Tests of Tab and Shift+Tab through the parts of the dialog.

use achart_core::Setting;
use achart_desktop::{Cursor, LogicalSize, MultiWindowApp as _, Subject, Variant};
use achart_draw::input::{
    Input, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent, TouchEvent,
    TouchPhase,
};
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme};
use achart_draw::{Command, Length, Paint, Point, Rect};
use achart_host::View;
use achart_host::settings_schema::ToSchema as _;

use super::super::catalog::{default_target, plugin_schema};
use super::super::layout::contains;
use super::super::search::Destination;
use super::super::tab::direction;
use super::super::views::{
    CHANGED_FILTER, ChromeMessage, REMOVE_BUTTON, RESET_CHART_BUTTON, RESET_PAGE, SCOPE_SWITCH,
    SEARCH_FIELD, VIEW_SWITCH,
};
use super::super::{Action, Change, EditTarget, Focus, Page, SettingsEnv, SettingsUi, SubjectOpen};
use super::interactions::{draws_ring, named, rings};
use super::pages::{candles, with_average};
use super::{
    Fixture, SIZE, add_average, click, drawn_text, key_press, near, plugin_defaults, release, send,
};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::test_support::{
    CATALOG_ID, COLUMN_FIRST_ID, ONE_NUMBER_ID, catalog_wasm, column_first_wasm, find_text_origin,
    one_number_wasm,
};

fn shift_tab() -> Input {
    let tab = achart_draw::input::Key::Named(NamedKey::Tab);
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    key_press(tab.clone(), tab, shift)
}

/// Where the part with the focus is.
fn part_with_focus(ui: &SettingsUi, env: SettingsEnv<'_>) -> Rect {
    let layout = ui.layout;
    match ui.focus {
        Focus::Bar => layout.bar_content,
        Focus::Sidebar => layout.sidebar.expect("the navigation"),
        Focus::Header => layout.header,
        Focus::Scopes => layout.scopes,
        Focus::Form => ui.form_area(env),
        Focus::Pane => ui.pane_area(),
        Focus::More => ui.more_at.expect("More settings"),
    }
}

/// The parts that `presses` of `input` go through, each once however many widgets it stops at,
/// and how many stops each has. After each the dialog draws one ring, in the part with the focus and
/// round another widget than before.
fn parts_of(
    ui: &mut SettingsUi,
    env: SettingsEnv<'_>,
    input: &Input,
    presses: usize,
) -> Vec<(Focus, usize)> {
    let mut parts: Vec<(Focus, usize)> = Vec::new();
    let mut last = None;
    for _ in 0..presses {
        let outcome = ui.input(env, input, SIZE);
        assert!(outcome.used && outcome.redraw);
        assert_eq!(outcome.actions, []);
        let drawn = rings(env.theme, &ui.draw(env, SIZE));
        let [ring] = drawn[..] else {
            panic!("one ring in {:?}: {drawn:?}", ui.focus);
        };
        // A field as wide as its part has its ring round the outside.
        let reach = env.theme.length(LengthToken::FocusWidth);
        let part = part_with_focus(ui, env);
        let part = Rect {
            x: part.x - reach,
            y: part.y - reach,
            width: part.width + 2.0 * reach,
            height: part.height + 2.0 * reach,
        };
        let ends = Point::new(ring.x + ring.width, ring.y + ring.height);
        let is_inside = contains(part, Point::new(ring.x, ring.y)) && contains(part, ends);
        assert!(is_inside, "{ring:?} in {:?}, {part:?}", ui.focus);
        assert_ne!(Some(ring), last, "it stays in {:?}", ui.focus);
        last = Some(ring);
        match parts.last_mut() {
            Some((part, stops)) if *part == ui.focus => *stops += 1,
            _ => parts.push((ui.focus, 1)),
        }
    }
    parts
}

#[test]
fn tab_goes_through_every_part_and_round_both_ways() {
    let mut fx = Fixture::new("tab-round");
    fx.host.set_chart_symbol(fx.chart, "BTC".into()).unwrap();
    let on = [("hollow", Some(Setting::Bool(true)))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(candles(&fx)));
    ui.focus = Focus::Header;
    drop(ui.draw(env, SIZE));
    // The views; the places and the menu of rules; two colours, a dot, a switch and a number; the
    // button under them; Close; the search field and a list under each heading.
    let round = [
        (Focus::Header, 1),
        (Focus::Scopes, 2),
        (Focus::Form, 5),
        (Focus::More, 1),
        (Focus::Bar, 1),
        (Focus::Sidebar, 5),
    ];
    let presses = round.iter().map(|(_, stops)| stops).sum::<usize>();
    let forward = parts_of(&mut ui, env, &named(NamedKey::Tab), presses);
    assert_eq!(forward, round);
    let again = parts_of(&mut ui, env, &named(NamedKey::Tab), presses);
    assert_eq!(again, round, "the same the second time");

    let mut back = round;
    back.reverse();
    // From the last stop of the navigation, which is where the way back starts.
    back[0].1 -= 1;
    let backward = parts_of(&mut ui, env, &shift_tab(), presses - 1);
    assert_eq!(backward, back);
    let once_more = parts_of(&mut ui, env, &shift_tab(), 1);
    assert_eq!(once_more, [(Focus::Sidebar, 1)], "round again");
}

#[test]
fn tab_skips_a_part_with_nothing_to_focus() {
    let (mut fx, average, _) = with_average("tab-skips");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let parts = |ui: &mut SettingsUi, presses: usize| -> Vec<Focus> {
        ui.focus = Focus::Bar;
        drop(ui.draw(env, SIZE));
        let parts = parts_of(ui, env, &named(NamedKey::Tab), presses);
        let mut order: Vec<_> = parts.into_iter().map(|(part, _)| part).collect();
        order.dedup();
        order.truncate(5);
        order
    };
    // Only one place to change on a source's page, so its row has no control, and no More settings.
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), SAMPLE_SOURCE);
    assert!(!ui.parts(env).contains(&Focus::Scopes));
    let order = parts(&mut ui, 24);
    assert_eq!(
        order,
        [
            Focus::Bar,
            Focus::Sidebar,
            Focus::Header,
            Focus::Form,
            Focus::Bar
        ]
    );
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CATALOG_ID);
    let order = parts(&mut ui, 24);
    assert_eq!(order[2..5], [Focus::Header, Focus::Form, Focus::More]);

    // The Quick panel has no navigation.
    let stack = fx.host.settings_stack(Subject::Node(average)).unwrap();
    let open = SubjectOpen {
        window: fx.window,
        subject: Subject::Node(average),
        target: default_target(&stack, Subject::Node(average)).unwrap(),
        view: View::Primary,
    };
    let mut ui = SettingsUi::open_subject(open, Some(fx.chart));
    let order = parts(&mut ui, 24);
    assert_eq!(
        order[..4],
        [Focus::Bar, Focus::Scopes, Focus::Form, Focus::Bar]
    );
}

#[test]
fn tab_goes_from_the_search_to_its_results() {
    let fx = Fixture::new("tab-search");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("body width".into())],
    ));
    ui.focus = Focus::Sidebar;
    drop(ui.draw(env, SIZE));
    // The search with its button, six lists; each result's page and number.
    let parts = parts_of(&mut ui, env, &named(NamedKey::Tab), 13);
    assert_eq!(parts[1..3], [(Focus::Pane, 4), (Focus::Bar, 1)]);
}

#[test]
fn leaving_a_form_with_tab_sends_what_was_typed() {
    let (fx, ..) = with_average("tab-typed");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    drop(ui.draw(env, SIZE));
    // To the length, the first field that takes text, and back to the first of the form.
    let stops = (1..5).find(|_| {
        assert_eq!(ui.input(env, &named(NamedKey::Tab), SIZE).actions, []);
        drop(ui.draw(env, SIZE));
        ui.text_area().is_some()
    });
    assert!(ui.text(env, &TextEvent::Commit("33".into())).used);
    drop(ui.draw(env, SIZE));
    let back = |ui: &mut SettingsUi| ui.input(env, &shift_tab(), SIZE).actions;
    let actions: Vec<_> = (0..stops.expect("the length"))
        .flat_map(|_| back(&mut ui))
        .collect();
    let [Action::Edit { change, .. }] = &actions[..] else {
        panic!("the length, once: {actions:?}");
    };
    assert_eq!(change, &Change::Set(Setting::Int(33)));
    assert_eq!(ui.focus, Focus::Scopes, "before the form");
    let commands = ui.draw(env, SIZE);
    assert!(drawn_text(&commands).iter().any(|text| text == "20"));
}

#[test]
fn keys_and_text_go_to_the_part_with_the_focus() {
    let (fx, ..) = with_average("tab-keys");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    ui.focus = Focus::Sidebar;
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    drop(ui.draw(env, SIZE));
    // Back from the search field to Close, where typing doesn't search.
    drop(ui.input(env, &shift_tab(), SIZE));
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.focus, Focus::Bar);
    drop(ui.text(env, &TextEvent::Commit("x".into())));
    assert_eq!(ui.query, "");
    let closed = ui.input(env, &named(NamedKey::Enter), SIZE);
    assert_eq!(closed.actions, [Action::Close]);

    // A page opened from a result keeps the keys on the page.
    ui.focus = Focus::Pane;
    ui.open_destination(&fx.host, Destination::Plugin(LINE.into()));
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.focus, Focus::Form);
    ui.open_destination(&fx.host, Destination::App);
    assert_eq!(ui.page(), &Page::App);
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.focus, Focus::Pane);
}

#[test]
fn only_a_plain_tab_moves_the_focus() {
    assert_eq!(direction(&named(NamedKey::Tab)), Some(false));
    assert_eq!(direction(&shift_tab()), Some(true));
    assert_eq!(direction(&named(NamedKey::Enter)), None);
    let tab = achart_draw::input::Key::Named(NamedKey::Tab);
    for modifiers in [Modifiers::CONTROL, Modifiers::ALT, Modifiers::META] {
        assert_eq!(
            direction(&key_press(tab.clone(), tab.clone(), modifiers)),
            None
        );
    }
    let Input::Key(mut event) = named(NamedKey::Tab) else {
        panic!("a key");
    };
    event.state = KeyState::Repeated;
    assert_eq!(direction(&Input::Key(event.clone())), Some(false));
    event.state = KeyState::Released;
    assert_eq!(direction(&Input::Key(event)), None);
}

#[test]
fn a_form_is_left_only_past_its_end() {
    let mut fx = Fixture::new("tab-form");
    let on = [("hollow", Some(Setting::Bool(true)))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    // In the low window the form scrolls to what has the focus.
    for size in [SIZE, LogicalSize::new(1024, 260)] {
        for (key, next) in [
            (named(NamedKey::Tab), Focus::More),
            (shift_tab(), Focus::Scopes),
        ] {
            let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
            drop(ui.draw(env, size));
            // The pointer rests on a field, which draws it another way.
            let form = ui.form_area(env);
            let rests = Input::Pointer(PointerEvent {
                action: PointerAction::Moved,
                point: Point::new(form.x + 240.0, form.y + 10.0),
                modifiers: Modifiers::default(),
            });
            let mut stops = 0;
            loop {
                drop(ui.input(env, &rests, size));
                drop(ui.input(env, &key, size));
                drop(ui.draw(env, size));
                if ui.focus != Focus::Form {
                    break;
                }
                stops += 1;
                assert!(stops < 9, "it goes round in the form");
            }
            assert_eq!((stops, ui.focus), (5, next), "{size:?}");
        }
    }
}

#[test]
fn tab_stays_in_an_open_picker_and_closes_a_list() {
    let fx = Fixture::new("tab-lists");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let press = |ui: &mut SettingsUi, key: &Input| {
        drop(ui.input(env, key, SIZE));
        drop(ui.draw(env, SIZE));
    };
    let tab = named(NamedKey::Tab);
    drop(ui.draw(env, SIZE));
    press(&mut ui, &tab);
    press(&mut ui, &named(NamedKey::Enter));
    assert!(ui.popover.is_some(), "the first colour's picker");
    for _ in 0..12 {
        press(&mut ui, &tab);
        assert!(ui.popover.is_some() && ui.focus == Focus::Form);
    }

    // An open list in the middle of a form closes, and the next field has the focus.
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), SAMPLE_SOURCE);
    drop(ui.draw(env, SIZE));
    let mut opened = 0;
    for _ in 0..12 {
        press(&mut ui, &tab);
        if ui.focus != Focus::Form {
            break;
        }
        press(&mut ui, &named(NamedKey::ArrowDown));
        if ui.popover.is_some() {
            opened += 1;
            press(&mut ui, &tab);
            assert_eq!(ui.popover, None);
            assert_eq!(ui.focus, Focus::Form, "not past the end");
            press(&mut ui, &shift_tab());
        }
    }
    assert!(opened > 0, "the interval's list");
}

#[test]
fn a_press_in_the_bar_or_the_header_shows_no_ring() {
    let fx = Fixture::new("tab-press");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(candles(&fx)));
    drop(ui.draw(env, SIZE));
    let (bar, header) = (ui.layout.bar_content, ui.layout.header);
    let end_of = |part: Rect| Point::new(part.x + part.width - 14.0, part.y + part.height / 2.0);
    // Held down, so Close doesn't close yet.
    for (part, focus) in [(bar, Focus::Bar), (header, Focus::Header)] {
        drop(ui.input(env, &click(end_of(part)), SIZE));
        assert_eq!(ui.focus, focus);
        let commands = ui.draw(env, SIZE);
        assert!(!draws_ring(&theme, &commands), "{focus:?}");
        // Any key shows it.
        drop(ui.input(env, &named(NamedKey::Shift), SIZE));
        assert!(draws_ring(&theme, &ui.draw(env, SIZE)), "{focus:?}");
        ui.focus = Focus::Form;
        assert!(
            !draws_ring(&theme, &ui.draw(env, SIZE)),
            "only with the focus"
        );
    }
}

#[test]
fn tab_leaves_a_form_with_one_field_and_sends_what_was_typed() {
    let mut fx = Fixture::new("tab-lone");
    fx.host.load_plugin(&one_number_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    for (key, next) in [
        (named(NamedKey::Tab), Focus::Bar),
        (shift_tab(), Focus::Header),
    ] {
        let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), ONE_NUMBER_ID);
        drop(ui.draw(env, SIZE));
        assert_eq!(ui.focus, Focus::Form);
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
        drop(ui.draw(env, SIZE));
        assert!(ui.text_area().is_some(), "the number has the focus");
        assert!(ui.text(env, &TextEvent::Commit("21".into())).used);
        drop(ui.draw(env, SIZE));
        let outcome = ui.input(env, &key, SIZE);
        let [Action::Edit { change, .. }] = &outcome.actions[..] else {
            panic!("the number, once: {:?}", outcome.actions);
        };
        assert_eq!(change, &Change::Set(Setting::Int(21)));
        assert_eq!(ui.focus, next);
        // With nothing typed Tab passes it too.
        ui.focus = Focus::Form;
        drop(ui.draw(env, SIZE));
        let stops = (0..3).find(|_| {
            drop(ui.input(env, &key, SIZE));
            drop(ui.draw(env, SIZE));
            ui.focus != Focus::Form
        });
        assert!(stops.is_some());
    }
}

/// Text being composed with an input method.
fn composing(text: &str) -> TextEvent {
    TextEvent::Preedit {
        text: text.into(),
        cursor: None,
    }
}

#[test]
fn tab_leaves_text_being_composed_alone() {
    let mut fx = Fixture::new("tab-composing");
    fx.host.load_plugin(&one_number_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    // In the search field, which Tab and Shift+Tab would leave for a list and for Close.
    for key in [named(NamedKey::Tab), shift_tab()] {
        let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
        ui.focus = Focus::Sidebar;
        drop(ui.draw(env, SIZE));
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
        drop(ui.text(env, &composing("\u{304b}")));
        assert!(ui.sidebar_ui.is_composing());
        assert!(ui.input(env, &key, SIZE).used);
        assert!(ui.sidebar_ui.is_composing() && ui.focus == Focus::Sidebar);
        drop(ui.text(env, &TextEvent::Commit("\u{304b}".into())));
        assert_eq!(ui.query, "\u{304b}");
        drop(ui.draw(env, SIZE));
        drop(ui.input(env, &key, SIZE));
        drop(ui.draw(env, SIZE));
        assert!(ui.sidebar_ui.focus() != Some(SEARCH_FIELD) || ui.focus != Focus::Sidebar);
    }
    // In the one field of a form.
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), ONE_NUMBER_ID);
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    drop(ui.draw(env, SIZE));
    drop(ui.text(env, &composing("2")));
    let outcome = ui.input(env, &named(NamedKey::Tab), SIZE);
    assert!(outcome.used && outcome.actions.is_empty());
    assert_eq!(ui.focus, Focus::Form);
    drop(ui.text(env, &TextEvent::Commit("21".into())));
    let outcome = ui.input(env, &named(NamedKey::Tab), SIZE);
    assert_eq!((outcome.actions.len(), ui.focus), (1, Focus::Bar));
}

/// How a composition in a form ends without the form getting any text of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ends {
    PressInNavigation,
    PressOnField,
    TapOnField,
    OtherPage,
    InputMethodGivesUp,
    WindowLosesKeyboard,
}

/// Ends the composition in the form of `ui`, the sample's page, as `how` says.
fn end_composition(ui: &mut SettingsUi, env: SettingsEnv<'_>, how: Ends) {
    // The start of a page's name in the navigation, or the switch at the right of its field's.
    let beside = |ui: &mut SettingsUi, text: &str, right: f32| {
        let at = find_text_origin(&ui.draw(env, SIZE), text).expect(text);
        Point::new(at.x + right, at.y - 4.0)
    };
    let live_bars = 214.0;
    match how {
        Ends::PressInNavigation | Ends::PressOnField => {
            let at = if how == Ends::PressOnField {
                beside(ui, "Live bars", live_bars)
            } else {
                beside(ui, "Candles", 4.0)
            };
            drop(ui.input(env, &click(at), SIZE));
            drop(ui.input(env, &release(at), SIZE));
        }
        Ends::TapOnField => {
            let point = beside(ui, "Live bars", live_bars);
            for phase in [TouchPhase::Started, TouchPhase::Ended] {
                let tap = TouchEvent {
                    finger: 1,
                    phase,
                    point,
                };
                drop(ui.input(env, &Input::Touch(tap), SIZE));
            }
        }
        Ends::OtherPage => {
            ui.open_destination(env.host, Destination::Plugin(CANDLES.into()));
        }
        Ends::InputMethodGivesUp => drop(ui.text(env, &composing(""))),
        Ends::WindowLosesKeyboard => drop(ui.text(env, &TextEvent::FocusLost)),
    }
}

#[test]
fn tab_moves_on_once_a_composition_in_the_form_ended_without_a_word() {
    let fx = Fixture::new("tab-composition-ends");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let tab = named(NamedKey::Tab);
    let mut stuck = vec![
        Ends::PressInNavigation,
        Ends::PressOnField,
        Ends::TapOnField,
        Ends::OtherPage,
        Ends::InputMethodGivesUp,
        Ends::WindowLosesKeyboard,
    ];
    stuck.retain(|&how| {
        let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), SAMPLE_SOURCE);
        drop(ui.draw(env, SIZE));
        let found = (0..8).any(|_| {
            drop(ui.input(env, &tab, SIZE));
            drop(ui.draw(env, SIZE));
            ui.text_area().is_some()
        });
        assert!(found && ui.focus == Focus::Form, "a number of the form");
        drop(ui.text(env, &composing("2")));
        end_composition(&mut ui, env, how);
        ui.focus = Focus::Form;
        let before = rings(&theme, &ui.draw(env, SIZE));
        drop(ui.input(env, &tab, SIZE));
        before == rings(&theme, &ui.draw(env, SIZE))
    });
    assert_eq!(stuck, []);
}

#[test]
fn tab_from_an_open_list_at_the_forms_end_goes_on_past_the_form() {
    let (fx, ..) = with_average("tab-last-list");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    let press = |ui: &mut SettingsUi, key: &Input| {
        drop(ui.input(env, key, SIZE));
        drop(ui.draw(env, SIZE));
    };
    drop(ui.draw(env, SIZE));
    // The type, the length and the source.
    for _ in 0..3 {
        press(&mut ui, &named(NamedKey::Tab));
    }
    press(&mut ui, &named(NamedKey::Enter));
    assert!(ui.popover.is_some(), "the source's list");
    press(&mut ui, &named(NamedKey::Tab));
    assert_eq!((ui.popover, ui.focus), (None, Focus::Bar), "on to Close");
}

#[test]
fn a_reset_by_key_leaves_the_focus_beside_it() {
    let mut fx = Fixture::new("tab-reset");
    let on = [("hollow", Some(Setting::Bool(true)))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let key = |fx: &mut Fixture, key: NamedKey| {
        assert!(
            fx.app
                .input(&mut fx.host, fx.window, &named(key), SIZE)
                .unwrap()
        );
        fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap()
    };
    fx.app.settings.as_mut().unwrap().focus = Focus::Header;
    // The views, the places, the menu of rules, and Reset.
    for _ in 0..4 {
        key(&mut fx, NamedKey::Tab);
    }
    let focused = |fx: &Fixture| {
        let ui = fx.app.settings.as_ref().unwrap();
        (ui.focus, ui.scopes_ui.focus())
    };
    assert_eq!(focused(&fx), (Focus::Scopes, Some(RESET_PAGE)));
    let commands = key(&mut fx, NamedKey::Enter);
    let texts = drawn_text(&commands);
    assert!(
        !texts.iter().any(|text| text == "Reset Candles"),
        "it reset"
    );
    assert_eq!(focused(&fx), (Focus::Scopes, Some(SCOPE_SWITCH)));
    assert_eq!(rings(&fx.app.theme, &commands).len(), 1);
}

/// The colour and the size of the text `text` in `commands`, the one drawn over the others.
pub(super) fn look_of(commands: &[Command], text: &str) -> Option<(Paint, Length)> {
    commands.iter().rev().find_map(|command| {
        if let Command::Clip { commands, .. } = command {
            look_of(commands, text)
        } else if let Command::Text {
            content,
            color,
            size,
            ..
        } = command
        {
            (content == text).then_some((*color, *size))
        } else {
            None
        }
    })
}

fn color_of(commands: &[Command], text: &str) -> Option<Paint> {
    look_of(commands, text).map(|(color, _)| color)
}

#[test]
fn only_the_head_of_a_page_with_views_has_small_buttons() {
    let (fx, average, _) = with_average("tab-small-buttons");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(average)));
    let of_average = ui.draw(env, SIZE);
    drop(send(&mut ui, &fx.host, vec![ChromeMessage::SelectChanged]));
    let changed = ui.draw(env, SIZE);
    let size = |commands: &[Command], text: &str| look_of(commands, text).unwrap().1;
    assert_ne!(size(&of_average, "Remove"), size(&of_average, "Form"));
    assert_eq!(size(&changed, "Reset chart"), size(&changed, "All charts"));
}

/// Gives `input` to the app's open dialog, and returns the frame after it.
fn give(fx: &mut Fixture, input: &Input) -> Vec<Command> {
    drop(fx.app.input(&mut fx.host, fx.window, input, SIZE));
    fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap()
}

/// The app's own mode and whether your defaults draw rising candles hollow.
fn mode_and_hollow(fx: &Fixture) -> [Option<Setting>; 2] {
    let app = fx.preferences().app(&crate::SETTINGS.to_schema());
    let schema = plugin_schema(&fx.host, CANDLES).unwrap();
    let candles = fx.preferences().plugin(CANDLES, schema);
    [app.get("mode").cloned(), candles.get("hollow").cloned()]
}

#[test]
fn a_reset_by_key_in_a_dots_card_leaves_the_focus_on_the_setting() {
    let mut fx = Fixture::new("tab-card-reset");
    let on = [("hollow", Some(Setting::Bool(true)))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    let light = Action::Edit {
        target: EditTarget::App {
            field: "mode".into(),
        },
        change: Change::Set(Setting::Str("light".into())),
    };
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![light]);
    let (tab, enter) = (named(NamedKey::Tab), named(NamedKey::Enter));
    // Each page with the key that changes the setting's control: a switch and a row of options.
    for (page, focus, key) in [
        (
            Destination::Plugin(CANDLES.into()),
            Focus::Form,
            NamedKey::Space,
        ),
        (Destination::App, Focus::Pane, NamedKey::ArrowRight),
    ] {
        fx.app.open_settings_full(&mut fx.host, fx.window);
        let ui = fx.app.settings.as_mut().unwrap();
        ui.open_destination(&fx.host, page);
        ui.focus = focus;
        // No other stop is as small as the dot.
        let dot = (0..8).find(|_| {
            let drawn = give(&mut fx, &tab);
            let ring = rings(&fx.app.theme, &drawn).pop();
            ring.is_some_and(|ring| ring.width < 20.0)
        });
        assert!(dot.is_some(), "{focus:?}");
        // It opens its card, whose Reset has the focus. Escape leaves the focus on the dot.
        let has_card = |drawn: &[Command]| drawn_text(drawn).iter().any(|text| text == "Default");
        assert!(has_card(&give(&mut fx, &enter)), "{focus:?}");
        let closed = give(&mut fx, &named(NamedKey::Escape));
        assert!(!has_card(&closed), "{focus:?}");
        assert!(rings(&fx.app.theme, &closed)[0].width < 20.0, "{focus:?}");
        assert!(has_card(&give(&mut fx, &enter)), "{focus:?}");
        let set = mode_and_hollow(&fx);
        let reset = give(&mut fx, &enter);
        assert!(!has_card(&reset), "{focus:?}");
        assert_eq!(rings(&fx.app.theme, &reset).len(), 1, "{focus:?}");
        let before = mode_and_hollow(&fx);
        assert_ne!(before, set, "{focus:?}: it reset");
        // The next key is the control's.
        give(&mut fx, &named(key));
        assert_ne!(mode_and_hollow(&fx), before, "{focus:?}");
    }
}

#[test]
fn a_press_on_reset_in_a_dots_card_brings_up_no_ring() {
    let mut fx = Fixture::new("tab-card-press");
    let on = [("hollow", Some(Setting::Bool(true)))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let press = |fx: &mut Fixture, point: Point| {
        give(fx, &click(point));
        give(fx, &release(point))
    };
    let page = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let label = find_text_origin(&page, "Hollow up candles").unwrap();
    let card = press(&mut fx, Point::new(label.x - 10.0, label.y - 4.0));
    let at = find_text_origin(&card, "Reset").unwrap();
    let reset = press(&mut fx, Point::new(at.x + 4.0, at.y - 4.0));
    assert_eq!(
        mode_and_hollow(&fx)[1],
        Some(Setting::Bool(false)),
        "it reset"
    );
    assert_eq!(rings(&fx.app.theme, &reset), []);
}

#[test]
fn done_leaves_the_focus_in_the_results() {
    let mut fx = Fixture::new("tab-done");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let ui = fx.app.settings.as_mut().unwrap();
    // The symbol, then the minutes.
    send(ui, &fx.host, vec![ChromeMessage::Search("market".into())]);
    ui.focus = Focus::Header;
    let area = |fx: &Fixture| fx.app.settings.as_ref().unwrap().text_area();
    let on_symbol = (0..6).any(|_| {
        give(&mut fx, &named(NamedKey::Tab));
        area(&fx).is_some()
    });
    assert!(on_symbol);
    let symbol = area(&fx).unwrap().field;
    let text = |fx: &mut Fixture, text: &str| {
        let event = TextEvent::Commit(text.into());
        drop(fx.app.text(&mut fx.host, fx.window, event));
        fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap()
    };
    let has_done = |commands: &[Command]| drawn_text(commands).iter().any(|text| text == "Done");
    assert!(has_done(&text(&mut fx, "X")));

    // Leaving the field sends the text, and Done goes with it, so Tab goes on to the minutes.
    let next = give(&mut fx, &named(NamedKey::Tab));
    assert!(!has_done(&next), "it was sent");
    assert_eq!(rings(&fx.app.theme, &next).len(), 1);
    assert_eq!(fx.app.settings.as_ref().unwrap().focus, Focus::Pane);
    assert!(area(&fx).unwrap().field.y > symbol.y, "the next result's");
    give(&mut fx, &shift_tab());
    assert!(near(area(&fx).unwrap().field.y, symbol.y), "and back");

    // A press on Done leaves the focus in its field.
    let typed = text(&mut fx, "Y");
    let done = find_text_origin(&typed, "Done").unwrap();
    let done = Point::new(done.x + 4.0, done.y - 4.0);
    give(&mut fx, &click(done));
    let sent = give(&mut fx, &release(done));
    assert!(!has_done(&sent));
    assert!(near(area(&fx).unwrap().field.y, symbol.y));
}

#[test]
fn a_refused_value_doesnt_keep_the_focus_in_the_form() {
    let mut fx = Fixture::new("tab-refused");
    fx.host.load_plugin(&column_first_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    // In the low window the form scrolls to what has the focus.
    for size in [SIZE, LogicalSize::new(1024, 250)] {
        let mut ui = SettingsUi::open_plugin(fx.window, None, COLUMN_FIRST_ID);
        drop(ui.draw(env, size));
        drop(ui.input(env, &named(NamedKey::Tab), size));
        drop(ui.draw(env, size));
        for _ in 0.."close".len() {
            drop(ui.input(env, &named(NamedKey::Backspace), size));
        }
        drop(ui.draw(env, size));
        let outcome = ui.input(env, &shift_tab(), size);
        assert_eq!(outcome.actions, [], "no column is no value");
        let drawn = drawn_text(&ui.draw(env, size));
        assert_eq!(ui.focus, Focus::Header, "{size:?}: {drawn:?}");
    }
}

#[test]
fn tab_leaves_the_pointer_as_it_was() {
    let (fx, ..) = with_average("tab-cursor");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    let commands = ui.draw(env, SIZE);
    let length = find_text_origin(&commands, "20").unwrap();
    let rests = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(length.x + 2.0, length.y - 4.0),
        modifiers: Modifiers::default(),
    });
    drop(ui.input(env, &rests, SIZE));
    assert_eq!(ui.cursor(), Cursor::Text);
    for key in [named(NamedKey::Tab), named(NamedKey::Tab), shift_tab()] {
        drop(ui.input(env, &key, SIZE));
        drop(ui.draw(env, SIZE));
        assert_eq!(ui.cursor(), Cursor::Text);
    }
}

#[test]
fn a_reset_by_key_goes_on_to_the_page_when_its_row_is_only_words() {
    let (mut fx, ..) = with_average("tab-reset-words");
    let inputs = plugin_defaults(&fx);
    add_average(&mut fx, &inputs);
    let on = [("length", Some(Setting::Int(33)))];
    let input = |fx: &mut Fixture, input: &Input| {
        drop(fx.app.input(&mut fx.host, fx.window, input, SIZE));
        drop(fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    };
    let page = |fx: &mut Fixture| {
        fx.host
            .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
            .unwrap();
        fx.app
            .open_settings_plugin(&mut fx.host, fx.window, MOVING_AVERAGE);
        let ui = fx.app.settings.as_mut().unwrap();
        ui.focus = Focus::Header;
    };
    // With two averages the row has no places, so Reset comes right after the views.
    page(&mut fx);
    for _ in 0..2 {
        input(&mut fx, &named(NamedKey::Tab));
    }
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(
        (ui.focus, ui.scopes_ui.focus()),
        (Focus::Scopes, Some(RESET_PAGE))
    );
    input(&mut fx, &named(NamedKey::Enter));
    assert!(
        !drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
            .iter()
            .any(|text| text.starts_with("Reset"))
    );
    // The type, the first field, has the focus and its ring, and takes the next key.
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.focus, Focus::Form);
    let drawn = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    assert_eq!(rings(&fx.app.theme, &drawn).len(), 1);
    input(&mut fx, &named(NamedKey::ArrowLeft));
    let schema = plugin_schema(&fx.host, MOVING_AVERAGE).unwrap();
    let values = fx.preferences().plugin(MOVING_AVERAGE, schema);
    assert_eq!(values.str("type").unwrap(), "sma");

    // After a press on it, no ring comes up that nobody asked for.
    page(&mut fx);
    let drawn = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let at = find_text_origin(&drawn, "Reset Moving average").unwrap();
    let at = Point::new(at.x + 4.0, at.y - 4.0);
    input(&mut fx, &click(at));
    input(&mut fx, &release(at));
    assert_eq!(fx.app.settings.as_ref().unwrap().focus, Focus::Form);
    let drawn = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    assert_eq!(rings(&fx.app.theme, &drawn), []);
}

#[test]
fn a_part_shows_no_hover_once_the_pointer_is_on_another() {
    let (fx, average, _) = with_average("tab-hover-left");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(average)));
    let at_rest = ui.draw(env, SIZE);
    let dialog = ui.layout.dialog;
    let corner = Point::new(
        dialog.x + dialog.width - 2.0,
        dialog.y + dialog.height - 2.0,
    );
    let mut hover = |point: Point| {
        let moved = Input::Pointer(PointerEvent {
            action: PointerAction::Moved,
            point,
            modifiers: Modifiers::default(),
        });
        drop(ui.input(env, &moved, SIZE));
        ui.draw(env, SIZE)
    };
    for text in ["Remove", "All charts", "Candles", "SMA"] {
        let at = find_text_origin(&at_rest, text).unwrap();
        let hovered = hover(Point::new(at.x + 4.0, at.y - 4.0));
        assert_ne!(hovered, at_rest, "{text} says the pointer is on it");
        assert_eq!(hover(corner), at_rest, "{text} doesn't any more");
    }
}

#[test]
fn remove_is_quiet_until_the_pointer_or_the_focus_is_on_it() {
    let (mut fx, average, _) = with_average("tab-remove");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let page = Destination::Subject(Subject::Node(average));
    let settings = fx.app.settings.as_mut().unwrap();
    settings.open_destination(&fx.host, page);
    settings.focus = Focus::Bar;
    let input = |fx: &mut Fixture, input: &Input| {
        drop(fx.app.input(&mut fx.host, fx.window, input, SIZE));
        fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap()
    };
    let at_rest = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let [muted, text] = [ColorToken::TextMuted, ColorToken::Text]
        .map(|token| Some(Paint::Color(fx.app.theme.color(token))));
    assert_eq!(color_of(&at_rest, "Remove"), muted);
    let at = find_text_origin(&at_rest, "Remove").unwrap();
    let moved = |point| {
        Input::Pointer(PointerEvent {
            action: PointerAction::Moved,
            point,
            modifiers: Modifiers::default(),
        })
    };
    let hovered = input(&mut fx, &moved(Point::new(at.x + 4.0, at.y - 4.0)));
    assert_eq!(color_of(&hovered, "Remove"), text);
    let place = find_text_origin(&hovered, "Remove");
    assert_eq!(place, Some(at), "its place never changes");
    let away = input(&mut fx, &moved(Point::new(at.x - 60.0, at.y)));
    assert_eq!(color_of(&away, "Remove"), muted);

    let mut focused = away;
    for _ in 0..12 {
        let ui = fx.app.settings.as_ref().unwrap();
        if ui.focus == Focus::Header {
            break;
        }
        focused = input(&mut fx, &named(NamedKey::Tab));
    }
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.header_ui.focus(), Some(REMOVE_BUTTON));
    assert_eq!(color_of(&focused, "Remove"), text);

    // A press let go beside it leaves the focus there, which the pointer doesn't show.
    let beside = Point::new(at.x - 60.0, at.y);
    drop(input(&mut fx, &click(Point::new(at.x + 4.0, at.y - 4.0))));
    drop(input(&mut fx, &moved(beside)));
    let let_go = input(&mut fx, &release(beside));
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.header_ui.focus(), Some(REMOVE_BUTTON));
    assert_eq!(color_of(&let_go, "Remove"), muted);

    // The next page doesn't have it, so the next key goes to that page's views.
    drop(input(&mut fx, &named(NamedKey::Enter)));
    assert!(fx.host.graph().description(average).is_none());
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.page(), &Page::Plugin(MOVING_AVERAGE.into()));
    let first = input(&mut fx, &named(NamedKey::Tab));
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.focus, Focus::Header);
    assert_eq!(ui.header_ui.focus(), Some(VIEW_SWITCH));
    assert_eq!(rings(&fx.app.theme, &first).len(), 1);
}

/// Presses the button or the dot at `point` of the app's open dialog, and returns the frame after.
fn press(fx: &mut Fixture, point: Point) -> Vec<Command> {
    give(fx, &click(point));
    give(fx, &release(point))
}

/// How the user gets to a dot's card and to its Reset.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Key,
    Pointer,
}

/// Opens the card of the changed `label` on the page on show and resets it there.
fn reset_in_card(fx: &mut Fixture, label: &str, by: By) -> Vec<Command> {
    let page = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let at = find_text_origin(&page, label).unwrap();
    let card = press(fx, Point::new(at.x - 10.0, at.y - 4.0));
    if by == By::Pointer {
        let at = find_text_origin(&card, "Reset").unwrap();
        return press(fx, Point::new(at.x + 4.0, at.y - 4.0));
    }
    // Opened by a press, nothing in the card has the focus yet.
    give(fx, &named(NamedKey::Tab));
    give(fx, &named(NamedKey::Enter))
}

#[test]
fn what_is_typed_after_a_reset_takes_the_place_of_the_whole_value() {
    for by in [By::Key, By::Pointer] {
        let (mut fx, ..) = with_average("tab-reset-type");
        let on = [("length", Some(Setting::Int(5)))];
        fx.host
            .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
            .unwrap();
        fx.app
            .open_settings_plugin(&mut fx.host, fx.window, MOVING_AVERAGE);
        let length = |fx: &Fixture| {
            let schema = plugin_schema(&fx.host, MOVING_AVERAGE).unwrap();
            let values = fx.preferences().plugin(MOVING_AVERAGE, schema);
            values.int("length").unwrap()
        };
        assert_eq!(length(&fx), 5);
        reset_in_card(&mut fx, "Length", by);
        assert_eq!(length(&fx), 20, "{by:?}");
        let typed = TextEvent::Commit("7".into());
        drop(fx.app.text(&mut fx.host, fx.window, typed));
        let drawn = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
        assert_eq!(rings(&fx.app.theme, &drawn).len(), 1, "it shows where");
        give(&mut fx, &named(NamedKey::Enter));
        assert_eq!(length(&fx), 7, "{by:?}");
    }
}

#[test]
fn a_press_on_reset_leaves_the_focus_on_the_setting() {
    let pages = [
        (
            Destination::Plugin(CANDLES.into()),
            "Hollow up candles",
            NamedKey::Space,
            1,
        ),
        (Destination::App, "Light or dark", NamedKey::ArrowRight, 0),
    ];
    for (page, label, key, which) in pages {
        let rings_after = |next: NamedKey, by| {
            let mut fx = Fixture::new("tab-press-goes-on");
            let on = [("hollow", Some(Setting::Bool(true)))];
            fx.host
                .set_your_defaults(CANDLES, &Variant::All, &on)
                .unwrap();
            let light = Action::Edit {
                target: EditTarget::App {
                    field: "mode".into(),
                },
                change: Change::Set(Setting::Str("light".into())),
            };
            fx.app
                .apply_settings_actions(&mut fx.host, fx.window, vec![light]);
            fx.app.open_settings_full(&mut fx.host, fx.window);
            let ui = fx.app.settings.as_mut().unwrap();
            ui.open_destination(&fx.host, page.clone());
            let reset = reset_in_card(&mut fx, label, by);
            assert_eq!(
                rings(&fx.app.theme, &reset).len(),
                usize::from(by == By::Key)
            );
            let before = mode_and_hollow(&fx)[which].clone();
            let drawn = give(&mut fx, &named(next));
            let changed = mode_and_hollow(&fx)[which] != before;
            (rings(&fx.app.theme, &drawn), changed)
        };
        // Tab goes on from the setting, and another key is its control's, as after a key.
        let goes_on = rings_after(NamedKey::Tab, By::Pointer);
        assert_eq!(goes_on, rings_after(NamedKey::Tab, By::Key), "{label}");
        assert_eq!(goes_on.0.len(), 1);
        assert!(rings_after(key, By::Pointer).1, "{label}");
    }
}

#[test]
fn tab_from_a_typed_field_goes_where_it_would_from_an_untouched_one() {
    // The only result, and the first of two.
    for query in ["symbol", "market"] {
        let after = |types: bool| {
            let mut fx = Fixture::new("tab-typed-last");
            fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
            fx.app.open_settings_full(&mut fx.host, fx.window);
            let ui = fx.app.settings.as_mut().unwrap();
            send(ui, &fx.host, vec![ChromeMessage::Search(query.into())]);
            ui.focus = Focus::Header;
            let in_field = (0..6).any(|_| {
                give(&mut fx, &named(NamedKey::Tab));
                fx.app.settings.as_ref().unwrap().text_area().is_some()
            });
            assert!(in_field);
            if types {
                let typed = TextEvent::Commit("X".into());
                drop(fx.app.text(&mut fx.host, fx.window, typed));
                drop(fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
            }
            let drawn = give(&mut fx, &named(NamedKey::Tab));
            let ui = fx.app.settings.as_ref().unwrap();
            (ui.focus, rings(&fx.app.theme, &drawn))
        };
        assert_eq!(after(true), after(false), "{query}");
    }
}

#[test]
fn all_settings_by_key_goes_to_the_first_setting_of_the_page() {
    let mut fx = Fixture::new("tab-all-settings");
    // A page with a form, and Appearance, which has none.
    for (query, focus) in [("hollow", Focus::Form), ("projector", Focus::Pane)] {
        fx.app.open_settings_full(&mut fx.host, fx.window);
        let ui = fx.app.settings.as_mut().unwrap();
        send(ui, &fx.host, vec![ChromeMessage::Search(query.into())]);
        ui.focus = Focus::Header;
        // The first stop in the results.
        let in_results = (0..3).any(|_| {
            give(&mut fx, &named(NamedKey::Tab));
            fx.app.settings.as_ref().unwrap().focus == Focus::Pane
        });
        assert!(in_results, "{query}");
        let opened = give(&mut fx, &named(NamedKey::Enter));
        let ui = fx.app.settings.as_ref().unwrap();
        assert_eq!((ui.query.as_str(), ui.focus), ("", focus), "{query}");
        assert_eq!(rings(&fx.app.theme, &opened).len(), 1, "{query}");
    }
}

/// The app's dialog on Changed with four settings of Candles, and the focus on the page.
fn on_changed(name: &str) -> Fixture {
    let mut fx = Fixture::new(name);
    let colour = |hex: &str| Some(Setting::Str(hex.into()));
    let on = [
        ("hollow", Some(Setting::Bool(true))),
        ("up_body", colour("#123456")),
        ("down_body", colour("#654321")),
        ("up_wick", colour("#abcdef")),
    ];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let ui = fx.app.settings.as_mut().unwrap();
    send(ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    ui.focus = Focus::Pane;
    fx
}

/// How many settings Changed lists.
fn left(fx: &Fixture) -> usize {
    super::super::changed_entries(&fx.host, fx.preferences(), Some(fx.chart)).total()
}

#[test]
fn a_reset_by_key_on_changed_goes_on_to_the_next_one() {
    let mut fx = on_changed("tab-changed-reset");
    let ring = |fx: &Fixture, drawn: &[Command]| {
        let [ring] = rings(&fx.app.theme, drawn)[..] else {
            panic!("one ring");
        };
        ring
    };
    give(&mut fx, &named(NamedKey::Tab));
    let drawn = give(&mut fx, &named(NamedKey::Tab));
    let second = ring(&fx, &drawn);
    // The next one takes its place, until it was the last.
    for now in [3, 2] {
        let drawn = give(&mut fx, &named(NamedKey::Enter));
        assert_eq!((left(&fx), ring(&fx, &drawn)), (now, second));
    }
    let drawn = give(&mut fx, &named(NamedKey::Enter));
    assert_eq!(left(&fx), 1);
    assert!(ring(&fx, &drawn).y < second.y, "the one before");
    // With none left, the header's first widget has the focus.
    let drawn = give(&mut fx, &named(NamedKey::Enter));
    assert_eq!(left(&fx), 0);
    ring(&fx, &drawn);
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(
        (ui.focus, ui.header_ui.focus()),
        (Focus::Header, Some(CHANGED_FILTER))
    );
}

#[test]
fn keys_faster_than_the_window_draws_find_the_focus_too() {
    // Two Resets, the first of the last row, which nothing takes the place of.
    let mut fx = on_changed("tab-fast-resets");
    for _ in 0..4 {
        give(&mut fx, &named(NamedKey::Tab));
    }
    for _ in 0..2 {
        drop(
            fx.app
                .input(&mut fx.host, fx.window, &named(NamedKey::Enter), SIZE),
        );
    }
    assert_eq!(left(&fx), 2);

    // A Reset in a card, and a number.
    let (mut fx, ..) = with_average("tab-fast-number");
    let on = [("length", Some(Setting::Int(5)))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
        .unwrap();
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, MOVING_AVERAGE);
    let page = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let at = find_text_origin(&page, "Length").unwrap();
    press(&mut fx, Point::new(at.x - 10.0, at.y - 4.0));
    give(&mut fx, &named(NamedKey::Tab));
    drop(
        fx.app
            .input(&mut fx.host, fx.window, &named(NamedKey::Enter), SIZE),
    );
    let typed = TextEvent::Commit("7".into());
    drop(fx.app.text(&mut fx.host, fx.window, typed));
    give(&mut fx, &named(NamedKey::Enter));
    let schema = plugin_schema(&fx.host, MOVING_AVERAGE).unwrap();
    let values = fx.preferences().plugin(MOVING_AVERAGE, schema);
    assert_eq!(values.int("length").unwrap(), 7);
}

#[test]
fn a_press_on_a_reset_whose_place_nothing_takes_brings_up_no_ring() {
    let mut fx = on_changed("tab-changed-press-last");
    let mut last = None;
    for _ in 0..4 {
        let drawn = give(&mut fx, &named(NamedKey::Tab));
        last = rings(&fx.app.theme, &drawn).pop();
    }
    let last = last.unwrap();
    let middle = Point::new(last.x + last.width / 2.0, last.y + last.height / 2.0);
    let drawn = press(&mut fx, middle);
    assert_eq!(left(&fx), 3);
    assert_eq!(rings(&fx.app.theme, &drawn), []);
    // The one above has the focus all the same.
    give(&mut fx, &named(NamedKey::Enter));
    assert_eq!(left(&fx), 2);
}

#[test]
fn a_press_on_the_last_reset_on_changed_brings_up_no_ring() {
    let mut fx = on_changed("tab-changed-press");
    let mut drawn = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    for now in (0..4).rev() {
        // The first row's, after the header's "Reset chart".
        let mut parts = drawn.chunks(1).rev();
        let at = parts.find_map(|part| find_text_origin(part, "Reset"));
        let at = at.unwrap();
        drawn = press(&mut fx, Point::new(at.x + 4.0, at.y - 4.0));
        assert_eq!(left(&fx), now);
    }
    assert_eq!(rings(&fx.app.theme, &drawn), []);
    assert_eq!(fx.app.settings.as_ref().unwrap().focus, Focus::Header);
}

#[test]
fn the_nearest_search_is_in_the_field() {
    let fx = Fixture::new("tab-nearest");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("hollwo".into())],
    ));
    let drawn = ui.draw(env, SIZE);
    let button = find_text_origin(&drawn, "No settings match").expect("no results");
    let button = Point::new(button.x + 40.0, button.y + 28.0);
    drop(ui.input(env, &click(button), SIZE));
    drop(ui.input(env, &release(button), SIZE));
    assert!(!ui.query.is_empty() && ui.query != "hollwo", "{}", ui.query);
    // The button is gone with its page, and the focus doesn't go on to look for another one.
    drop(ui.draw(env, SIZE));
    assert_eq!(
        (ui.focus, ui.sidebar_ui.focus()),
        (Focus::Sidebar, Some(SEARCH_FIELD))
    );
}

#[test]
fn a_step_of_the_focus_leaves_the_pointer_as_it_was() {
    let fx = Fixture::new("tab-step-cursor");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    drop(ui.draw(env, SIZE));
    ui.cursor = Cursor::Text;
    ui.step_on(env);
    ui.select_text(env);
    assert_eq!(ui.cursor(), Cursor::Text);
}

/// The app's dialog on "Why this value?" of Candles, whose hollow candles your defaults set, with
/// that row open and the focus on the page.
fn on_why(name: &str) -> Fixture {
    let mut fx = Fixture::new(name);
    let on = [
        ("hollow", Some(Setting::Bool(true))),
        ("up_body", Some(Setting::Str("#123456".into()))),
    ];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let ui = fx.app.settings.as_mut().unwrap();
    let shows = vec![
        ChromeMessage::SetWhy(true),
        ChromeMessage::OpenWhy(Some("hollow".into())),
    ];
    send(ui, &fx.host, shows);
    ui.focus = Focus::Pane;
    fx
}

/// Presses Tab until the ring is round a widget at the height of `label`, and returns its ring.
fn to_row(fx: &mut Fixture, label: &str) -> Rect {
    let page = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    let at = find_text_origin(&page, label).unwrap();
    for _ in 0..20 {
        let drawn = give(fx, &named(NamedKey::Tab));
        let ring = rings(&fx.app.theme, &drawn).pop().unwrap();
        if ring.y < at.y && at.y < ring.y + ring.height {
            return ring;
        }
    }
    panic!("nothing to focus beside {label}");
}

#[test]
fn a_reset_by_key_in_why_goes_to_the_nearest_widget() {
    let mut fx = on_why("tab-why-reset");
    let reset = to_row(&mut fx, "Hollow up candles");
    let drawn = give(&mut fx, &named(NamedKey::Enter));
    assert_eq!(mode_and_hollow(&fx)[1], Some(Setting::Bool(false)));
    // The one other row that opens.
    let [ring] = rings(&fx.app.theme, &drawn)[..] else {
        panic!("one ring");
    };
    assert_ne!(ring, reset);
    give(&mut fx, &named(NamedKey::Enter));
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.why_open.as_deref(), Some("up_body"));
}

#[test]
fn a_row_of_why_opens_and_closes_under_the_focus() {
    let mut fx = on_why("tab-why-row");
    let reset = to_row(&mut fx, "Hollow up candles");
    let toggle = to_row(&mut fx, "Hollow up candles");
    assert!(toggle.x > reset.x);
    for open in [None, Some("hollow"), None] {
        let drawn = give(&mut fx, &named(NamedKey::Enter));
        let ui = fx.app.settings.as_ref().unwrap();
        assert_eq!(ui.why_open.as_deref(), open);
        assert_eq!(rings(&fx.app.theme, &drawn), [toggle]);
    }
}

#[test]
fn a_reset_by_key_at_the_end_of_a_group_goes_on_down() {
    let (mut fx, ..) = with_average("tab-changed-groups");
    let on = [
        ("hollow", Some(Setting::Bool(true))),
        ("up_body", Some(Setting::Str("#123456".into()))),
    ];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    for (field, value) in [
        ("length", Setting::Int(33)),
        ("source", Setting::from("high")),
    ] {
        fx.host
            .set_your_defaults(MOVING_AVERAGE, &Variant::All, &[(field, Some(value))])
            .unwrap();
    }
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let ui = fx.app.settings.as_mut().unwrap();
    send(ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    ui.focus = Focus::Pane;
    let last = to_row(&mut fx, "Up body");
    let before = left(&fx);
    let drawn = give(&mut fx, &named(NamedKey::Enter));
    assert_eq!(left(&fx), before - 1);
    let [ring] = rings(&fx.app.theme, &drawn)[..] else {
        panic!("one ring");
    };
    // The first of all that are at its height or lower.
    let mut all = Vec::new();
    for _ in 0..60 {
        let drawn = give(&mut fx, &named(NamedKey::Tab));
        if fx.app.settings.as_ref().unwrap().focus == Focus::Pane {
            all.extend(rings(&fx.app.theme, &drawn));
        }
    }
    let below = all.iter().filter(|ring| ring.y >= last.y);
    let heights: Vec<f32> = below.map(|ring| ring.y).collect();
    assert!(heights.len() > 1, "{all:?}");
    assert!(heights.iter().all(|&height| ring.y <= height));
    assert!(ring.y >= last.y);
}

/// A tap of a finger at `point`.
fn tap(fx: &mut Fixture, point: Point) -> Vec<Command> {
    let mut drawn = Vec::new();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        let touch = TouchEvent {
            finger: 1,
            phase,
            point,
        };
        drawn = give(fx, &Input::Touch(touch));
    }
    drawn
}

#[test]
fn a_tap_after_a_reset_by_a_press_does_what_a_press_does() {
    let lists = |by_touch: bool| {
        let (mut fx, ..) = with_average("tab-tap-after-reset");
        let on = [("length", Some(Setting::Int(5)))];
        fx.host
            .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
            .unwrap();
        fx.app
            .open_settings_plugin(&mut fx.host, fx.window, MOVING_AVERAGE);
        let page = reset_in_card(&mut fx, "Length", By::Pointer);
        let at = find_text_origin(&page, "Close").unwrap();
        let at = Point::new(at.x + 4.0, at.y - 4.0);
        let drawn = if by_touch {
            tap(&mut fx, at)
        } else {
            press(&mut fx, at)
        };
        drawn_text(&drawn).iter().any(|text| text == "High")
    };
    assert!(lists(false), "a press opens the list");
    assert!(lists(true));
}

/// The dialog in a window `height` tall, on a page of Candles with every colour of a candle set.
fn with_colours(name: &str, shows: Vec<ChromeMessage>) -> Fixture {
    let mut fx = Fixture::new(name);
    let fields = [
        "up_body",
        "up_border",
        "up_wick",
        "down_body",
        "down_border",
        "down_wick",
    ];
    let on = fields.map(|field| (field, Some(Setting::Str("#123456".into()))));
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let ui = fx.app.settings.as_mut().unwrap();
    send(ui, &fx.host, shows);
    ui.focus = Focus::Pane;
    fx
}

/// Tab until the ring is beside `label`, which may have to scroll there, then Enter. Returns the
/// labels beside the ring before and after, in a window of `size`.
fn reset_beside(
    fx: &mut Fixture,
    label: &str,
    labels: &[&'static str],
    size: LogicalSize<u32>,
) -> Option<&'static str> {
    let enter = |fx: &mut Fixture, key: NamedKey| {
        drop(fx.app.input(&mut fx.host, fx.window, &named(key), size));
        let drawn = fx.app.draw(&mut fx.host, fx.window, size).unwrap();
        let ring = rings(&fx.app.theme, &drawn).pop()?;
        let is_beside = |label: &&&'static str| {
            let mut parts = drawn.chunks(1).rev();
            let at = parts.find_map(|part| find_text_origin(part, label));
            at.is_some_and(|at| ring.y < at.y && at.y < ring.y + ring.height)
        };
        labels.iter().find(is_beside).copied()
    };
    let found = (0..40).any(|_| enter(fx, NamedKey::Tab) == Some(label));
    assert!(found, "{label}");
    enter(fx, NamedKey::Enter)
}

#[test]
fn the_nearest_widget_is_the_next_one_on_a_page_that_scrolled() {
    let labels = [
        "Up body",
        "Up border",
        "Up wick",
        "Down body",
        "Down border",
        "Down wick",
    ];
    let shows = vec![
        ChromeMessage::SetWhy(true),
        ChromeMessage::OpenWhy(Some("up_wick".into())),
    ];
    let mut fx = with_colours("tab-scrolled-why", shows);
    let size = LogicalSize::new(1024, 420);
    let after = reset_beside(&mut fx, "Up wick", &labels, size);
    assert_eq!(after, Some("Down body"));

    let mut fx = with_colours("tab-scrolled-changed", vec![ChromeMessage::SelectChanged]);
    let size = LogicalSize::new(1024, 340);
    let after = reset_beside(&mut fx, "Down wick", &labels, size);
    assert_eq!(after, Some("Down border"));
}

#[test]
fn reset_chart_by_key_leaves_the_focus_in_the_header() {
    let (mut fx, ..) = with_average("tab-reset-chart");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let ui = fx.app.settings.as_mut().unwrap();
    send(ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    ui.focus = Focus::Header;
    give(&mut fx, &named(NamedKey::Tab));
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(ui.header_ui.focus(), Some(RESET_CHART_BUTTON));
    let drawn = give(&mut fx, &named(NamedKey::Enter));
    assert!(!drawn_text(&drawn).iter().any(|text| text == "Reset chart"));
    let ui = fx.app.settings.as_ref().unwrap();
    assert_eq!(
        (ui.focus, ui.header_ui.focus()),
        (Focus::Header, Some(CHANGED_FILTER))
    );
    assert_eq!(rings(&fx.app.theme, &drawn).len(), 1);
}
