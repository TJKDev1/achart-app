//! Tests of the navigation: its search field, the shortcut to it and the dots.

use achart_core::Setting;
use achart_desktop::{LogicalSize, Platform, Subject, Variant};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, TextEvent};
use achart_draw::theme::{ColorToken, LengthToken, Lengths, Mode, Theme, ThemeFile};
use achart_draw::{Command, Point, Rect};

use super::super::layout::round_line;
use super::super::pages::mark_changed;
use super::super::sidebar::{find_keys, is_find, search_words, width_of};
use super::super::views::{CLEAR_FIELD, SEARCH_FIELD};
use super::super::{Action, Change, EditTarget, Focus, Page, SettingsUi, changed_entries, pages};
use super::interactions::{named, rings};
use super::pages::{add_drawn, add_price_line, candles, copy_of, own_page, with_average};
use super::{Fixture, SIZE, click, drawn_text, escape, key_press, near, primary, release};
use crate::bundled::{CANDLES, MOVING_AVERAGE};
use crate::charts::candles_of;
use crate::test_support::{OTHER_AVERAGE_ID, find_text_origin, line_wasm, other_average_wasm};

/// A press of F with `modifiers`.
pub(super) fn f_with(modifiers: Modifiers) -> Input {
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
fn a_key_with_a_long_name_needs_room_for_its_cap() {
    let fx = Fixture::new("sidebar-long-key");
    let lengths = Lengths::from_theme(&Theme::new(Mode::Dark));
    let sizes = (&lengths, fx.host.measurer());
    let fits = |first, width: f32| search_words(width, [first, "F"], sizes).1;
    // The cap of F is as wide as a line is high, and that of Ctrl as its name with `small` at both
    // ends.
    let name = width_of("Ctrl", LengthToken::TextXs, sizes);
    let small = lengths.length(LengthToken::SmallSpace);
    let line = 1.5 * lengths.length(LengthToken::TextMd);
    let wider = name + 2.0 * small - line;
    assert!(wider > 4.0, "{name}");
    let mut widths = (0..400_u16).map(|step| 150.0 + f32::from(step) / 4.0);
    let least = widths.find(|&width| fits("F", width)).unwrap();
    assert!(!fits("Ctrl", least + wider - 0.5));
    assert!(fits("Ctrl", least + wider + 0.25));
}

#[test]
fn the_search_field_says_the_longest_words_it_has_room_for() {
    let fx = Fixture::new("sidebar-room");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let lengths = Lengths::from_theme(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.input(env, &f_with(primary()), SIZE));
    let mut said = Vec::new();
    for width in (480..800).step_by(8) {
        let drawn = ui.draw(env, LogicalSize::new(width, 700));
        let [ring] = rings(&theme, &drawn)[..] else {
            panic!("one ring at {width}");
        };
        // The ring's line has its middle half its width outside the field.
        let field = ring.width - theme.length(LengthToken::FocusWidth);
        let keys = find_keys(Platform::current());
        let (words, _) = search_words(field, keys, (&lengths, fx.host.measurer()));
        let texts = drawn_text(&drawn);
        assert!(texts.iter().any(|text| text == words), "{words} at {width}");
        said.push(words);
    }
    said.dedup();
    assert_eq!(said, ["Search", "Search settings"]);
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
    let Page::Subject { target, .. } = own_page(&fx, subject) else {
        panic!("a subject's page");
    };
    ui.page = Page::Subject {
        subject,
        target,
        view: achart_host::View::Primary,
    };
    drop(ui.draw(env, SIZE));
    assert!(!ui.input(env, &f_with(primary()), SIZE).used);
}

#[test]
fn the_shortcut_selects_what_is_already_searched_for() {
    let fx = Fixture::new("sidebar-find-again");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    for query in ["up", "body"] {
        assert_eq!(ui.input(env, &f_with(primary()), SIZE).actions, []);
        drop(ui.text(env, &TextEvent::Commit(query.into())));
        assert_eq!(ui.query, query);
        drop(ui.draw(env, SIZE));
    }
    // Also from a result.
    ui.focus = Focus::Pane;
    drop(ui.input(env, &f_with(primary()), SIZE));
    drop(ui.text(env, &TextEvent::Commit("wick".into())));
    assert_eq!(ui.query, "wick");
}

#[test]
fn the_rings_corners_are_rounder_than_the_fields() {
    // Two lengths whose sum, difference and product all differ.
    let text = "radius.small = 4\nwidth.focus = 2\n";
    let file = ThemeFile::parse("rounder", text).unwrap();
    let theme = file.theme(Mode::Dark).unwrap();
    let field = Rect {
        x: 50.0,
        y: 20.0,
        width: 100.0,
        height: 28.0,
    };
    // The outline is a thin line inside the field's edge, and the ring one round it. A corner's
    // radius is from where the line leaves the left side to where it reaches the top.
    let lines = [
        (LengthToken::ThinLineWidth, 0.0, 4.0),
        (LengthToken::FocusWidth, 2.0, 6.0),
    ];
    for (width, reach, expected) in lines {
        let line = round_line(&theme, (ColorToken::Focus, width), field, reach);
        let Command::Polyline { points, .. } = line else {
            panic!("a line: {line:?}");
        };
        let middle = reach - theme.length(width) / 2.0;
        let (left, top) = (field.x - middle, field.y - middle);
        let least = |values: Vec<f32>| values.into_iter().fold(f32::INFINITY, f32::min);
        let on_top = points.iter().filter(|point| near(point.y, top));
        let on_left = points.iter().filter(|point| near(point.x, left));
        let across = least(on_top.map(|point| point.x).collect()) - left;
        let down = least(on_left.map(|point| point.y).collect()) - top;
        assert!(near(across, expected), "{across} for a reach of {reach}");
        assert!(near(down, expected), "{down} for a reach of {reach}");
    }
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

/// The pages of the navigation with a dot. Those of an object are indented.
fn dotted(fx: &Fixture) -> Vec<String> {
    let chart = Some(fx.chart);
    let changed = changed_entries(&fx.host, fx.preferences(), chart);
    let mut sections = pages::nav_sections(&fx.host, chart, &Page::App, 0);
    mark_changed(&fx.host, chart, &mut sections, &changed);
    let items = sections.into_iter().flat_map(|section| section.items);
    let changed = items.filter(|item| item.changed);
    changed
        .map(|item| item.label.replace('\u{2003}', "> "))
        .collect()
}

/// The names of the groups in Changed.
fn groups(fx: &Fixture) -> Vec<String> {
    let changed = changed_entries(&fx.host, fx.preferences(), Some(fx.chart));
    changed.0.into_iter().map(|group| group.name).collect()
}

/// Sets `subject`'s own value of `field`, or takes it away.
fn set_own(fx: &mut Fixture, subject: Subject, field: &str, value: Option<Setting>) {
    let Page::Subject { target, .. } = own_page(fx, subject) else {
        panic!("a subject's page");
    };
    fx.host.set_layer_value(&target, field, value).unwrap();
}

fn dashed() -> Setting {
    Setting::Str("dashed".into())
}

#[test]
fn an_object_named_as_its_plugin_has_its_dot_on_its_own_row() {
    let mut fx = Fixture::new("sidebar-dots-named");
    fx.host.load_plugin(&other_average_wasm(), &[]).unwrap();
    fx.host.load_series_plugin(&line_wasm()).unwrap();
    let (first, line) = add_drawn(&mut fx, OTHER_AVERAGE_ID);
    set_own(&mut fx, Subject::Node(first), "length", None);
    assert_eq!(dotted(&fx), Vec::<String>::new());

    // The line's is on the page of what it draws, and none is on Line.
    set_own(&mut fx, Subject::Series(line), "line_style", Some(dashed()));
    assert_eq!(dotted(&fx), ["> Other"]);
    set_own(&mut fx, Subject::Series(line), "line_style", None);

    // One of two, then both, which Changed keeps apart.
    let (second, _) = add_drawn(&mut fx, OTHER_AVERAGE_ID);
    assert_eq!(dotted(&fx), ["> Other"], "only the second's length");
    assert_eq!(groups(&fx), ["Other"]);
    let longer = Some(Setting::Int(80));
    set_own(&mut fx, Subject::Node(first), "length", longer);
    assert_eq!(dotted(&fx), ["> Other", "> Other"]);
    assert_eq!(groups(&fx), ["Other", "Other"]);

    // Your defaults are on the plugin's own row.
    set_own(&mut fx, Subject::Node(first), "length", None);
    set_own(&mut fx, Subject::Node(second), "length", None);
    let on = [("length", Some(Setting::Int(33)))];
    fx.host
        .set_your_defaults(OTHER_AVERAGE_ID, &Variant::All, &on)
        .unwrap();
    assert_eq!(dotted(&fx), ["Other"]);
}

#[test]
fn an_averages_line_is_apart_from_a_line_of_prices() {
    let (mut fx, average, line) = with_average("sidebar-dots-prices");
    set_own(&mut fx, Subject::Node(average), "length", None);
    let prices = add_price_line(&mut fx, line);
    for subject in [Subject::Series(line), prices] {
        set_own(&mut fx, subject, "line_style", Some(dashed()));
    }
    assert_eq!(dotted(&fx), ["Line", "> EMA 20"]);
    assert_eq!(groups(&fx), ["EMA 20 line", "Line"]);
}

#[test]
fn escape_on_a_result_goes_back_to_the_field() {
    let fx = Fixture::new("sidebar-escape-result");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.input(env, &f_with(primary()), SIZE));
    drop(ui.text(env, &TextEvent::Commit("hollow".into())));
    let mut to_result = (0..20).map(|_| {
        drop(ui.draw(env, SIZE));
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
        ui.focus == Focus::Pane && ui.pane_ui.focus().is_some()
    });
    assert!(to_result.any(|is_there| is_there));
    assert_eq!(ui.input(env, &escape(), SIZE).actions, []);
    assert_eq!(rings(&theme, &ui.draw(env, SIZE)).len(), 1);
    assert_eq!(
        (ui.focus, ui.sidebar_ui.focus()),
        (Focus::Sidebar, Some(SEARCH_FIELD))
    );
}

#[test]
fn escape_leaves_the_focus_on_a_page_of_the_navigation() {
    let fx = Fixture::new("sidebar-escape-page");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.input(env, &f_with(primary()), SIZE));
    drop(ui.text(env, &TextEvent::Commit("up".into())));
    for _ in 0..2 {
        drop(ui.draw(env, SIZE));
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    }
    let on_a_page = ui.sidebar_ui.focus();
    assert!(
        on_a_page.is_some() && on_a_page != Some(CLEAR_FIELD) && on_a_page != Some(SEARCH_FIELD)
    );
    drop(ui.input(env, &escape(), SIZE));
    assert_eq!((ui.query.as_str(), ui.sidebar_ui.focus()), ("", on_a_page));
}

#[test]
fn the_second_candles_have_a_dot_of_their_own() {
    let mut fx = Fixture::new("sidebar-dots-candles");
    let (first, _) = candles_of(fx.host.graph(), fx.chart).unwrap();
    let hollow = || Some(Setting::Bool(true));
    set_own(&mut fx, Subject::Series(first), "hollow", hollow());
    let on = [("up_body", Some(Setting::Str("#123456".into())))];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &on)
        .unwrap();
    // The page of the only candles is also their plugin's.
    assert_eq!((dotted(&fx), groups(&fx)), one("Candles"));

    let second = copy_of(&mut fx, first);
    set_own(&mut fx, Subject::Series(first), "hollow", None);
    set_own(&mut fx, Subject::Series(second), "hollow", hollow());
    assert_eq!(dotted(&fx), ["Candles", "> Candles"]);
    assert_eq!(groups(&fx), ["Candles", "Candles"]);
}

/// One page with a dot and one group in Changed, both called `name`.
fn one(name: &str) -> (Vec<String>, Vec<String>) {
    (vec![name.to_owned()], vec![name.to_owned()])
}

#[test]
fn escape_on_the_clear_button_goes_back_to_the_field() {
    let fx = Fixture::new("sidebar-escape-clear");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.input(env, &f_with(primary()), SIZE));
    drop(ui.text(env, &TextEvent::Commit("up".into())));
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.sidebar_ui.focus(), Some(CLEAR_FIELD));
    assert_eq!(ui.input(env, &escape(), SIZE).actions, []);
    assert_eq!(ui.query, "");
    assert_eq!(rings(&theme, &ui.draw(env, SIZE)).len(), 1);
    assert_eq!(
        (ui.focus, ui.sidebar_ui.focus()),
        (Focus::Sidebar, Some(SEARCH_FIELD))
    );
    drop(ui.text(env, &TextEvent::Commit("hollow".into())));
    assert_eq!(ui.query, "hollow");
}

#[test]
fn a_page_with_a_change_has_a_dot() {
    let (mut fx, average, line) = with_average("sidebar-dots");
    // Its length of 50 isn't the default.
    assert_eq!(dotted(&fx), ["> EMA 50"]);
    set_own(&mut fx, Subject::Node(average), "length", None);
    assert_eq!(dotted(&fx), Vec::<String>::new());

    // A line's is on the page of its average, and the candles' own on their plugin's.
    set_own(&mut fx, Subject::Series(line), "line_style", Some(dashed()));
    let on_candles = candles(&fx);
    set_own(&mut fx, on_candles, "hollow", Some(Setting::Bool(true)));
    let on = [("length", Some(Setting::Int(33)))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
        .unwrap();
    let found = dotted(&fx);
    assert_eq!(found[..2], ["Candles", "Moving average"], "{found:?}");
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn only_the_field_clears_a_search() {
    let (fx, ..) = with_average("sidebar-one-clear");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.query = "length".into();
    let commands = ui.draw(env, SIZE);
    assert!(find_text_origin(&commands, "2 results").is_some());
    assert!(find_text_origin(&commands, "Clear").is_none());
}
