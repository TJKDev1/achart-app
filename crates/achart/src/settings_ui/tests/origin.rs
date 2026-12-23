//! Tests of the card a changed value's dot opens.

use achart_core::Setting;
use achart_desktop::{Host, Subject, TargetScope, Variant};
use achart_draw::input::{NamedKey, TextEvent};
use achart_draw::theme::{ColorToken, Mode, Theme, ThemeFile};
use achart_draw::{Color, Command, Paint, Point};

use super::super::layout::contains;
use super::super::search::Destination;
use super::super::views::ChromeMessage;
use super::super::{Action, Change, EditTarget, Focus, SettingsEnv, SettingsUi};
use super::interactions::{draws_ring, named};
use super::pages::{candles, defaults_of, with_average};
use super::{Fixture, SIZE, click, drawn_text, escape, release, send};
use crate::bundled::{CANDLES, MOVING_AVERAGE};
use crate::test_support::find_text_origin;

/// Where the dot of the field `label` is, before its label.
fn dot(ui: &mut SettingsUi, env: SettingsEnv<'_>, label: &str) -> Point {
    let at = find_text_origin(&ui.draw(env, SIZE), label).expect(label);
    let form = ui.form_area(env);
    Point::new(form.x + 8.0, at.y - 5.0)
}

/// Presses and releases at `point`, and returns what the two did.
fn press(ui: &mut SettingsUi, env: SettingsEnv<'_>, point: Point) -> Vec<Action> {
    let mut actions = ui.input(env, &click(point), SIZE).actions;
    actions.extend(ui.input(env, &release(point), SIZE).actions);
    actions
}

/// The card's text once the dot of `label` was pressed: what is drawn after the page.
fn open(ui: &mut SettingsUi, env: SettingsEnv<'_>, label: &str) -> Vec<String> {
    let before = drawn_text(&ui.draw(env, SIZE)).len();
    let point = dot(ui, env, label);
    assert_eq!(press(ui, env, point), []);
    drawn_text(&ui.draw(env, SIZE)).split_off(before)
}

/// The base theme on a grey canvas, so that no two surfaces are the same white in light mode.
pub(super) fn tinted(mode: Mode) -> Theme {
    let text = "[light]\nknob.canvas = \"#e8eeee\"\n[dark]\nknob.canvas = \"#101818\"\n";
    let file = ThemeFile::parse("tinted", text).unwrap();
    file.theme(mode).unwrap()
}

/// The colour under the card drawn last in `commands`, as a window draws it in `theme`.
pub(super) fn card_surface(commands: &[Command], theme: &Theme) -> Color {
    let is_shadow = |command: &Command| matches!(command, Command::Shadow { .. });
    let shadow = commands.iter().rposition(is_shadow).expect("a card");
    let (Command::FillTriangles { color, .. } | Command::FillRects { color, .. }) =
        &commands[shadow + 1]
    else {
        panic!("a card's surface follows its shadow: {commands:?}");
    };
    theme.paint(*color, Theme::BACKGROUND_STEP)
}

fn average_page(fx: &Fixture, node: achart_core::NodeId) -> SettingsUi {
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(node)));
    ui
}

fn set_for_all(host: &mut Host, plugin: &str, field: &str, value: Setting) {
    let edit = [(field, Some(value))];
    host.set_your_defaults(plugin, &Variant::All, &edit)
        .unwrap();
}

#[test]
fn a_dot_says_where_its_value_was_set_and_resets_it() {
    let (fx, node, _) = with_average("origin-node");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    let said = open(&mut ui, env, "Length");
    assert_eq!(
        said,
        [
            "Set on this chart",
            "Value",
            "50 bars",
            "Default",
            "20 bars",
            "Reset"
        ]
    );
    let reset = find_text_origin(&ui.draw(env, SIZE), "Reset").unwrap();
    let actions = press(&mut ui, env, Point::new(reset.x + 4.0, reset.y - 4.0));
    let [Action::Edit { target, change }] = &actions[..] else {
        panic!("one edit: {actions:?}");
    };
    assert_eq!(change, &Change::Reset);
    assert!(
        matches!(target, EditTarget::Layer { target, field }
            if target.scope == TargetScope::Node(node) && field == "length"),
        "{target:?}"
    );
    assert!(ui.origin.is_none(), "closed");
}

#[test]
fn a_value_set_for_all_charts_resets_on_its_page() {
    let mut fx = Fixture::new("origin-defaults");
    let red = Setting::Str("#ff0000".into());
    set_for_all(&mut fx.host, CANDLES, "up", red);
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let said = open(&mut ui, env, "Up");
    assert_eq!(said.first().unwrap(), "Set for all charts");
    let origin = ui.origin_of_card(env).unwrap();
    let paints: Vec<_> = origin.values.iter().map(|value| &value.paint).collect();
    assert_eq!(paints.first().unwrap(), &&Paint::from_setting("#ff0000"));
    assert!(paints.iter().all(|paint| paint.is_some()), "{paints:?}");
    let expected = EditTarget::Plugin {
        plugin: CANDLES.into(),
        field: "up".into(),
    };
    assert_eq!(origin.reset, Some(expected));
}

#[test]
fn a_card_names_the_value_under_its_own() {
    let (mut fx, node, _) = with_average("origin-covered");
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    let said = open(&mut ui, env, "Length");
    assert_eq!(
        said.get(1..7).unwrap(),
        [
            "Value",
            "50 bars",
            "All charts",
            "100 bars",
            "Default",
            "20 bars"
        ]
    );
}

#[test]
fn a_page_shows_where_a_value_it_only_inherits_was_set() {
    let mut fx = Fixture::new("origin-inherited");
    let red = Setting::Str("#ff0000".into());
    set_for_all(&mut fx.host, CANDLES, "up", red);
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(candles(&fx)));
    let said = open(&mut ui, env, "Up");
    assert_eq!(said.first().unwrap(), "Set for all charts");
    let origin = ui.origin_of_card(env).unwrap();
    assert_eq!(origin.values.len(), 2, "{origin:?}");
    let expected = EditTarget::Layer {
        target: defaults_of(CANDLES, Variant::All),
        field: "up".into(),
    };
    assert_eq!(origin.reset, Some(expected));
}

#[test]
fn a_value_another_covers_has_a_card_of_its_own() {
    let (mut fx, node, _) = with_average("origin-under");
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    let change = ChromeMessage::ChangeFor {
        subject: Subject::Node(node),
        target: defaults_of(MOVING_AVERAGE, Variant::All),
    };
    drop(send(&mut ui, &fx.host, vec![change]));
    let said = open(&mut ui, env, "Length");
    assert_eq!(
        said,
        [
            "Set for all charts",
            "Value",
            "100 bars",
            "Default",
            "20 bars",
            "Reset"
        ],
        "not the average's own 50"
    );
}

#[test]
fn escape_and_a_press_outside_close_only_the_card() {
    let (fx, node, _) = with_average("origin-close");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    for input in [escape(), click(Point::new(1.0, 1.0))] {
        drop(open(&mut ui, env, "Length"));
        let typed = ui.text(env, &TextEvent::Commit("1".into()));
        assert!(typed.used && typed.actions.is_empty());
        assert!(ui.origin.is_some());
        let outcome = ui.input(env, &input, SIZE);
        assert!(outcome.redraw && outcome.used);
        assert_eq!(outcome.actions, [], "Settings stays open");
        assert!(ui.origin.is_none());
    }
}

#[test]
fn a_card_opened_by_key_starts_on_reset() {
    let (fx, node, _) = with_average("origin-key");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    let commands = |ui: &mut SettingsUi| -> Vec<Command> { ui.draw(env, SIZE) };
    drop(open(&mut ui, env, "Length"));
    let pressed = commands(&mut ui);
    let card = pressed.len() - 1;
    assert!(!draws_ring(&theme, &pressed[card..]), "a press has no ring");
    drop(ui.input(env, &escape(), SIZE));

    ui.focus = Focus::Form;
    for _ in 0..8 {
        drop(ui.input(env, &named(NamedKey::Tab), SIZE));
        drop(ui.input(env, &named(NamedKey::Space), SIZE));
        if ui.origin.is_some() {
            break;
        }
    }
    drop(commands(&mut ui));
    let actions = ui.input(env, &named(NamedKey::Enter), SIZE).actions;
    assert!(
        matches!(
            &actions[..],
            [Action::Edit {
                change: Change::Reset,
                ..
            }]
        ),
        "{actions:?}"
    );
}

#[test]
fn a_card_closes_once_its_value_is_gone() {
    let mut fx = Fixture::new("origin-gone");
    let red = Setting::Str("#ff0000".into());
    set_for_all(&mut fx.host, CANDLES, "up", red);
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    drop(open(&mut ui, fx.env(&theme), "Up"));
    assert!(ui.origin.is_some());
    let none = [("up", None)];
    fx.host
        .set_your_defaults(CANDLES, &Variant::All, &none)
        .unwrap();
    drop(ui.draw(fx.env(&theme), SIZE));
    assert!(ui.origin.is_none());
}

#[test]
fn a_press_beside_the_colour_picker_closes_only_the_picker() {
    let fx = Fixture::new("origin-picker");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let label = dot(&mut ui, env, "Up");
    let form = ui.form_area(env);
    let field = Point::new(form.x + 240.0, label.y);
    assert_eq!(press(&mut ui, env, field), []);
    drop(ui.draw(env, SIZE));
    let picker = ui.popover.expect("the picker");
    let outside = Point::new(1.0, 1.0);
    assert!(!contains(picker, outside));
    assert_eq!(press(&mut ui, env, outside), [], "Settings stays open");
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.popover, None);
}

#[test]
fn a_dots_card_and_a_colours_picker_are_on_the_surface_of_menus() {
    let mut fx = Fixture::new("origin-surface");
    set_for_all(&mut fx.host, CANDLES, "hollow", Setting::Bool(true));
    for mode in [Mode::Dark, Mode::Light] {
        let theme = tinted(mode);
        let env = fx.env(&theme);
        let page = || SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
        let menu = theme.color(ColorToken::Surface2);

        let mut ui = page();
        drop(open(&mut ui, env, "Hollow up candles"));
        assert_eq!(card_surface(&ui.draw(env, SIZE), &theme), menu, "{mode:?}");

        let mut ui = page();
        let label = dot(&mut ui, env, "Up");
        let field = Point::new(ui.form_area(env).x + 240.0, label.y);
        assert_eq!(press(&mut ui, env, field), []);
        assert_eq!(card_surface(&ui.draw(env, SIZE), &theme), menu, "{mode:?}");
    }
}
