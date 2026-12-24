//! Tests of the colour picker that a result of Search opens.

use achart_core::Setting;
use achart_desktop::{Host, Variant};
use achart_draw::input::{NamedKey, TextEvent};
use achart_draw::theme::{ColorToken, Mode, Theme};
use achart_draw::{Command, Point};

use super::super::views::ChromeMessage;
use super::super::{Action, Change, EditTarget, SettingsEnv, SettingsUi};
use super::interactions::{draws_ring, named};
use super::origin::{card_surface, tinted};
use super::{Fixture, SIZE, click, drawn_text, escape, release, send};
use crate::bundled::CANDLES;
use crate::test_support::find_text_origin;

/// Search with the results for the colour of rising bodies.
pub(super) fn searched(fx: &Fixture) -> SettingsUi {
    let mut ui = SettingsUi::open_full(fx.window, None);
    let query = ChromeMessage::Search("up body".into());
    drop(send(&mut ui, &fx.host, vec![query]));
    ui
}

/// Presses the colour of "Up body", which opens its picker.
pub(super) fn open(ui: &mut SettingsUi, env: SettingsEnv<'_>) {
    let commands = ui.draw(env, SIZE);
    let at = find_text_origin(&commands, "Up").expect("the colour's name");
    let at = Point::new(at.x + 4.0, at.y - 4.0);
    assert_eq!(ui.input(env, &click(at), SIZE).actions, []);
    assert_eq!(ui.input(env, &release(at), SIZE).actions, []);
    assert!(ui.colour_pick.is_some(), "open");
}

fn body() -> EditTarget {
    EditTarget::Plugin {
        plugin: CANDLES.into(),
        field: "up_body".into(),
    }
}

fn set_body(host: &mut Host, value: Option<&str>) {
    let edit = [("up_body", value.map(|value| Setting::Str(value.into())))];
    host.set_your_defaults(CANDLES, &Variant::All, &edit)
        .unwrap();
}

#[test]
fn the_picker_of_a_result_is_on_the_surface_of_menus() {
    let fx = Fixture::new("colour-pick-surface");
    for mode in [Mode::Dark, Mode::Light] {
        let theme = tinted(mode);
        let env = fx.env(&theme);
        let mut ui = searched(&fx);
        open(&mut ui, env);
        let menu = theme.color(ColorToken::Surface2);
        assert_eq!(card_surface(&ui.draw(env, SIZE), &theme), menu, "{mode:?}");
    }
}

#[test]
fn a_result_opens_the_picker_beside_its_colour_and_sets_what_is_picked() {
    let fx = Fixture::new("colour-pick");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = searched(&fx);
    let page = drawn_text(&ui.draw(env, SIZE)).len();
    let at = find_text_origin(&ui.draw(env, SIZE), "Up").unwrap();
    open(&mut ui, env);
    let commands = ui.draw(env, SIZE);
    assert_eq!(drawn_text(&commands[..commands.len() - 1]).len(), page);
    assert!(drawn_text(&commands).len() > page, "the picker is over it");
    let card = commands.iter().rev().find_map(|command| {
        let Command::Shadow { rect, .. } = command else {
            return None;
        };
        Some(*rect)
    });
    let card = card.expect("the picker's shadow");
    assert!(card.y > at.y && card.y < at.y + 40.0, "below: {card:?}");
    assert!((card.x - at.x).abs() < 60.0, "beside: {card:?}");

    // The default has the focus. The next colour is the theme's first.
    let moved = ui.input(env, &named(NamedKey::ArrowRight), SIZE);
    assert!(moved.redraw && moved.used);
    let picked = ui.input(env, &named(NamedKey::Enter), SIZE);
    assert_eq!(
        picked.actions,
        [Action::Edit {
            target: body(),
            change: Change::Set(Setting::Str("{color.series-1}".into())),
        }]
    );
    assert!(picked.redraw && ui.colour_pick.is_none(), "closed");
    assert_eq!(ui.query, "up body", "back to the results");
}

#[test]
fn escape_closes_the_picker_then_the_search_then_settings() {
    let fx = Fixture::new("colour-pick-escape");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = searched(&fx);
    open(&mut ui, env);
    let closed = ui.input(env, &escape(), SIZE);
    assert!(closed.redraw && closed.used);
    assert_eq!((closed.actions, ui.colour_pick.is_none()), (vec![], true));
    assert_eq!(ui.query, "up body");
    assert_eq!(ui.input(env, &escape(), SIZE).actions, []);
    assert_eq!(ui.query, "");
    assert_eq!(ui.input(env, &escape(), SIZE).actions, [Action::Close]);
}

#[test]
fn a_press_outside_closes_only_the_picker() {
    let fx = Fixture::new("colour-pick-outside");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = searched(&fx);
    open(&mut ui, env);
    drop(ui.draw(env, SIZE));
    let outside = click(Point::new(1.0, 1.0));
    assert_eq!(ui.input(env, &outside, SIZE).actions, []);
    assert!(ui.colour_pick.is_none());
}

#[test]
fn a_typed_colour_goes_to_the_picker() {
    let fx = Fixture::new("colour-pick-typed");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = searched(&fx);
    open(&mut ui, env);
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.text_area(), None, "a colour has the focus");
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    drop(ui.draw(env, SIZE));
    let field = ui.text_area().expect("the hex field").field;
    assert!(field.x > ui.layout.pane.x, "in the window: {field:?}");
    // What is typed takes the place of the colour there, which is selected.
    let typed = ui.text(env, &TextEvent::Commit("#123456".into()));
    assert!(typed.used && typed.redraw);
    let actions = ui.input(env, &named(NamedKey::Enter), SIZE).actions;
    let [Action::Edit { target, change }] = &actions[..] else {
        panic!("one edit: {actions:?}");
    };
    assert_eq!(target, &body());
    assert!(matches!(change, Change::Set(Setting::Str(value)) if value.contains("123456")));
}

#[test]
fn the_page_shows_no_focus_under_the_picker() {
    let fx = Fixture::new("colour-pick-ring");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = searched(&fx);
    open(&mut ui, env);
    let page = |ui: &mut SettingsUi| {
        let commands = ui.draw(env, SIZE);
        let end = commands
            .iter()
            .rposition(|command| matches!(command, Command::Shadow { .. }));
        commands[..end.unwrap()].to_vec()
    };
    assert!(!draws_ring(&theme, &page(&mut ui)));
}

#[test]
fn the_picker_goes_with_its_result_and_follows_its_value() {
    let mut fx = Fixture::new("colour-pick-follows");
    let theme = Theme::new(Mode::Dark);
    let mut ui = searched(&fx);
    open(&mut ui, fx.env(&theme));
    set_body(&mut fx.host, Some("#ff8800"));
    let text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    assert!(text.iter().any(|line| line == "#FF8800"), "{text:?}");
    assert!(ui.colour_pick.is_some());

    ui.query = "length".into();
    drop(ui.draw(fx.env(&theme), SIZE));
    assert!(ui.colour_pick.is_none());
}
