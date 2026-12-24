//! Tests of the navigation: its search field, the shortcut to it and the dots.

use achart_core::Setting;
use achart_desktop::{LogicalSize, Platform, Subject, Variant};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, TextEvent};
use achart_draw::theme::{LengthToken, Lengths, Mode, Theme};
use achart_draw::{Command, Point};

use super::super::pages::mark_changed;
use super::super::search::Destination;
use super::super::sidebar::{find_keys, is_find, search_words};
use super::super::views::{ChromeMessage, SEARCH_FIELD};
use super::super::{Action, Change, EditTarget, Focus, SettingsUi, changed_entries, pages};
use super::interactions::{named, rings};
use super::pages::{candles, own_page, with_average};
use super::{Fixture, SIZE, click, drawn_text, key_press, near, primary, release};
use crate::bundled::{CANDLES, MOVING_AVERAGE};
use crate::test_support::find_text_origin;

/// A press of F with `modifiers`.
fn f_with(modifiers: Modifiers) -> Input {
    let f = Key::Character("f".into());
    key_press(f.clone(), f, modifiers)
}

#[test]
fn only_primary_and_f_find() {
    let command = Modifiers {
        meta: true,
        ..Modifiers::default()
    };
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    for (platform, held, other) in [
        (Platform::MacOs, command, control),
        (Platform::Windows, control, command),
        (Platform::Other, control, command),
    ] {
        assert!(is_find(&f_with(held), platform));
        let more = [
            other,
            Modifiers::default(),
            Modifiers {
                shift: true,
                ..held
            },
            Modifiers { alt: true, ..held },
            Modifiers {
                control: true,
                meta: true,
                ..held
            },
        ];
        for modifiers in more {
            assert!(!is_find(&f_with(modifiers), platform), "{modifiers:?}");
        }
        let g = Key::Character("g".into());
        assert!(!is_find(&key_press(g.clone(), g, held), platform));
        let f = Key::Character("f".into());
        let up = Input::Key(KeyEvent {
            key: f.clone(),
            unmodified: f,
            state: KeyState::Released,
            modifiers: held,
        });
        assert!(!is_find(&up, platform));
    }
    assert_eq!(find_keys(Platform::MacOs), ["\u{2318}", "F"]);
    assert_eq!(find_keys(Platform::Windows), ["Ctrl", "F"]);
}

#[test]
fn a_narrow_search_field_drops_its_keys_and_then_a_word() {
    let fx = Fixture::new("sidebar-words");
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    let at = |width: f32| {
        let sizes = (&lengths, fx.host.measurer());
        search_words(width, ["\u{2318}", "F"], sizes)
    };
    assert_eq!(at(204.0), ("Search settings", true));
    assert_eq!(at(170.0), ("Search settings", false));
    assert_eq!(at(122.0), ("Search", false));
    assert_eq!(at(0.0), ("Search", false));
}

#[test]
fn the_shortcut_goes_to_the_search_and_sends_what_was_typed() {
    let (fx, ..) = with_average("sidebar-find");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    drop(ui.draw(env, SIZE));
    // To the length, the first field that takes text.
    let mut to_length = (0..5).map(|_| {
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
        drop(ui.draw(env, SIZE));
        ui.text_area().is_some()
    });
    assert!(to_length.any(|is_there| is_there));
    drop(ui.text(env, &TextEvent::Commit("33".into())));
    let found = ui.input(env, &f_with(primary()), SIZE);
    assert!(found.used && found.redraw);
    let [Action::Edit { target, change }] = &found.actions[..] else {
        panic!("the length, once: {:?}", found.actions);
    };
    assert!(matches!(target, EditTarget::Plugin { field, .. } if field == "length"));
    assert_eq!(change, &Change::Set(Setting::Int(33)));
    assert_eq!(
        (ui.focus, ui.sidebar_ui.focus()),
        (Focus::Sidebar, Some(SEARCH_FIELD))
    );
    drop(ui.text(env, &TextEvent::Commit("hollow".into())));
    assert_eq!(ui.query, "hollow");

    // The Quick panel has no search, and leaves the key to others.
    let subject = Subject::Node(fx.sample);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let super::super::Page::Subject { target, .. } = own_page(&fx, subject) else {
        panic!("a subject's page");
    };
    ui.page = super::super::Page::Subject {
        subject,
        target,
        view: achart_host::View::Primary,
    };
    drop(ui.draw(env, SIZE));
    assert!(!ui.input(env, &f_with(primary()), SIZE).used);
}

#[test]
fn the_search_field_has_an_outline_its_ring_and_its_keys() {
    let fx = Fixture::new("sidebar-field");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let keys = find_keys(Platform::current());
    let has_keys = |commands: &[Command]| {
        let texts = drawn_text(commands);
        keys.iter().all(|key| texts.iter().any(|text| text == key))
    };
    let at_rest = ui.draw(env, SIZE);
    assert!(has_keys(&at_rest));
    let (side, nav) = (ui.layout.sidebar.unwrap(), ui.layout.nav.unwrap());
    drop(ui.input(env, &f_with(primary()), SIZE));
    let focused = ui.draw(env, SIZE);
    let [ring] = rings(&theme, &focused)[..] else {
        panic!("one ring");
    };
    // The ring's line has its middle half its width outside the field, which is a control tall and
    // about 12 px from the navigation's edges.
    let reach = theme.length(LengthToken::FocusWidth) / 2.0;
    let field = ring.height - 2.0 * reach;
    assert!(
        near(field, theme.length(LengthToken::ControlHeight)),
        "{ring:?}"
    );
    assert!(near(ring.y + reach - nav.y, 12.0), "{ring:?} in {nav:?}");
    assert!((ring.x + reach - nav.x - 12.0).abs() <= 2.0, "{ring:?}");
    let right = nav.x + nav.width - ring.x - ring.width + reach;
    assert!((right - 12.0).abs() <= 3.0 + reach, "{ring:?} in {side:?}");

    // The keys are in the middle of the field.
    let f = find_text_origin(&focused, "F").unwrap();
    let middle = ring.y + ring.height / 2.0;
    assert!((f.y - 4.0 - middle).abs() < 2.0, "{f:?} in {ring:?}");

    // Text takes the keys' place, and the button after it takes the text away again.
    drop(ui.text(env, &TextEvent::Commit("up".into())));
    let typed = ui.draw(env, SIZE);
    assert!(!has_keys(&typed));
    let [with_clear] = rings(&theme, &typed)[..] else {
        panic!("one ring");
    };
    assert_eq!(with_clear, ring, "round the button too");
    let clear = Point::new(ring.x + ring.width - 14.0, ring.y + ring.height / 2.0);
    drop(ui.input(env, &click(clear), SIZE));
    drop(ui.input(env, &release(clear), SIZE));
    assert_eq!(ui.query, "");
    assert_eq!(ui.sidebar_ui.focus(), Some(SEARCH_FIELD));
    assert!(has_keys(&ui.draw(env, SIZE)));
}

#[test]
fn the_search_fields_ring_goes_with_the_focus() {
    let fx = Fixture::new("sidebar-ring-goes");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &f_with(primary()), SIZE));
    assert_eq!(rings(&theme, &ui.draw(env, SIZE)).len(), 1);
    let title = ui.layout.header;
    let on_title = Point::new(title.x + 4.0, title.y + title.height / 2.0);
    drop(ui.input(env, &click(on_title), SIZE));
    assert_eq!(ui.focus, Focus::Header);
    assert_eq!(rings(&theme, &ui.draw(env, SIZE)), []);
}

#[test]
fn a_narrow_navigation_shows_no_keys() {
    let fx = Fixture::new("sidebar-narrow");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let texts = drawn_text(&ui.draw(env, LogicalSize::new(560, 668)));
    let [_, f] = find_keys(Platform::current());
    assert!(texts.iter().any(|text| text == "Search"), "{texts:?}");
    assert!(!texts.iter().any(|text| text == f), "{texts:?}");
}

#[test]
fn the_shortcut_waits_while_text_is_being_composed() {
    let fx = Fixture::new("sidebar-composing");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &f_with(primary()), SIZE));
    let composing = TextEvent::Preedit {
        text: "ni".into(),
        cursor: None,
    };
    drop(ui.text(env, &composing));
    assert!(ui.sidebar_ui.is_composing());
    drop(ui.input(env, &f_with(primary()), SIZE));
    assert!(ui.sidebar_ui.is_composing(), "it isn't thrown away");
}

#[test]
fn a_page_with_a_change_has_a_dot() {
    let (mut fx, average, line) = with_average("sidebar-dots");
    let dotted = |fx: &Fixture| -> Vec<String> {
        let chart = Some(fx.chart);
        let changed = changed_entries(&fx.host, fx.preferences(), chart);
        let page = super::super::Page::App;
        let mut sections = pages::nav_sections(&fx.host, chart, &page, 0);
        mark_changed(&fx.host, chart, &mut sections, &changed);
        let items = sections.into_iter().flat_map(|section| section.items);
        let changed = items.filter(|item| item.changed);
        changed.map(|item| item.label.trim().to_owned()).collect()
    };
    // Its length of 50 isn't the default.
    assert_eq!(dotted(&fx), ["EMA 50"]);
    let own = |fx: &Fixture, subject: Subject| {
        let super::super::Page::Subject { target, .. } = own_page(fx, subject) else {
            panic!("a subject's page");
        };
        target
    };
    let target = own(&fx, Subject::Node(average));
    fx.host.set_layer_value(&target, "length", None).unwrap();
    assert_eq!(dotted(&fx), Vec::<String>::new());

    // A line's is on the page of its average, and the candles' own on their plugin's.
    let target = own(&fx, Subject::Series(line));
    let dashed = Some(Setting::Str("dashed".into()));
    fx.host
        .set_layer_value(&target, "line_style", dashed)
        .unwrap();
    let target = own(&fx, candles(&fx));
    let hollow = Some(Setting::Bool(true));
    fx.host.set_layer_value(&target, "hollow", hollow).unwrap();
    let on = [("length", Some(Setting::Int(33)))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
        .unwrap();
    let found = dotted(&fx);
    assert_eq!(found[..2], ["Candles", "Moving average"], "{found:?}");
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn dots_make_way_for_the_counts_of_a_search() {
    let (fx, ..) = with_average("sidebar-dots-search");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let dots = |ui: &SettingsUi| {
        let sections = ui.nav_sections(env);
        let items = sections.iter().flat_map(|section| &section.items);
        items.filter(|item| item.changed).count()
    };
    assert_eq!(dots(&ui), 1);
    ui.query = "length".into();
    assert_eq!(dots(&ui), 0);
    let opens = |item: &super::super::views::NavItem| item.opens(&Destination::App);
    let sections = ui.nav_sections(env);
    let app = sections.iter().flat_map(|section| &section.items);
    assert_eq!(app.filter(|item| opens(item)).count(), 1);
    assert_eq!(
        sections[1].items[0].message,
        ChromeMessage::Open(Destination::App)
    );
    assert!(find_text_origin(&ui.draw(env, SIZE), "Clear").is_some());
}
