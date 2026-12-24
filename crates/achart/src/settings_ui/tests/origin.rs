//! Tests of the card a changed value's dot opens.

use achart_core::{Setting, Settings};
use achart_desktop::{Host, LayerTarget, MultiWindowApp, PresetId, Subject, TargetScope, Variant};
use achart_draw::input::{NamedKey, TextEvent};
use achart_draw::theme::{ColorToken, LengthToken, Lengths, Mode, Theme, ThemeFile};
use achart_draw::{Color, Command, Length, Paint, Point, Rect};
use achart_host::View;

use super::super::layout::contains;
use super::super::origin::{Origin, OriginCard};
use super::super::pages::rules_on;
use super::super::search::Destination;
use super::super::views::ChromeMessage;
use super::super::{
    Action, Change, EditTarget, Focus, Move, Page, SettingsEnv, SettingsUi, SubjectOpen,
};
use super::colour_pick::{open as open_colour, searched};
use super::interactions::{draws_ring, named};
use super::pages::{candles, defaults_of, page_of, with_average};
use super::sidebar::f_with;
use super::tab::look_of;
use super::{
    Fixture, SIZE, add_average, click, drawn_text, escape, near, plugin_defaults, primary, release,
    send,
};
use crate::bundled::{CANDLES, KRAKEN_SOURCE, LINE, MOVING_AVERAGE, SAMPLE_SOURCE, SHELL_DEFAULT};
use crate::test_support::{find_text_origin, kraken_wasm, shell_wasm};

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

/// What casts the shadow that `command` draws, if it draws one. The shadow of a list comes in
/// pieces, each in a clip, that leave out the control it opened from.
pub(super) fn shadow_of(command: &Command) -> Option<Rect> {
    if let Command::Shadow { rect, .. } = command {
        return Some(*rect);
    }
    let Command::Clip { commands, .. } = command else {
        return None;
    };
    let [Command::Shadow { rect, .. }] = &commands[..] else {
        return None;
    };
    Some(*rect)
}

/// The colour under the card drawn last in `commands`, as a window draws it in `theme`.
pub(super) fn card_surface(commands: &[Command], theme: &Theme) -> Color {
    let is_shadow = |command: &Command| shadow_of(command).is_some();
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
            "Reset",
            "Use on all charts",
            "Only BTC charts",
            "Only BTC 1h charts"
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
fn a_changed_setting_of_the_app_has_the_dot_and_the_card_too() {
    let mut fx = Fixture::new("origin-app");
    let edit = Action::Edit {
        target: EditTarget::App {
            field: "mode".into(),
        },
        change: Change::Set(Setting::Str("light".into())),
    };
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![edit]);
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let card = open(&mut ui, env, "Light or dark");
    assert_eq!(
        card,
        [
            "Set for App",
            "Value",
            "Light",
            "Default",
            "System",
            "Reset"
        ]
    );
    let commands = ui.draw(env, SIZE);
    let at = find_text_origin(&commands, "Reset").unwrap();
    let actions = press(&mut ui, env, Point::new(at.x + 4.0, at.y - 4.0));
    let reset = Action::Edit {
        target: EditTarget::App {
            field: "mode".into(),
        },
        change: Change::Reset,
    };
    assert_eq!(actions, [reset]);

    // By key it starts on Reset, as a form's does.
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    drop(ui.input(env, &named(NamedKey::Enter), SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)));
    let enter = ui.input(env, &named(NamedKey::Enter), SIZE).actions;
    assert_eq!(enter.len(), 1, "{enter:?}");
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
            "Reset",
            "Only BTC charts",
            "Only BTC 1h charts"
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

    // From the first of the form's widgets.
    ui.screen = achart_desktop::SettingsScreen::new();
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
fn the_shortcut_to_the_search_closes_a_card_and_a_picker() {
    let mut fx = Fixture::new("origin-find");
    set_for_all(&mut fx.host, CANDLES, "hollow", Setting::Bool(true));
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let open_page = || SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let goes_to_search = |ui: &mut SettingsUi| {
        let found = ui.input(env, &f_with(primary()), SIZE);
        assert!(found.used && found.redraw);
        assert_eq!(found.actions, []);
        drop(ui.draw(env, SIZE));
        assert!(ui.origin.is_none() && ui.colour_pick.is_none());
        assert_eq!(ui.popover, None);
        drop(ui.text(env, &TextEvent::Commit("x".into())));
        assert!(ui.query.contains('x'), "{}", ui.query);
    };

    let mut ui = open_page();
    drop(open(&mut ui, env, "Hollow up candles"));
    assert!(ui.origin.is_some());
    goes_to_search(&mut ui);

    let mut ui = open_page();
    let label = dot(&mut ui, env, "Up");
    let field = Point::new(ui.form_area(env).x + 240.0, label.y);
    assert_eq!(press(&mut ui, env, field), []);
    drop(ui.draw(env, SIZE));
    assert!(ui.popover.is_some());
    goes_to_search(&mut ui);

    let mut ui = searched(&fx);
    open_colour(&mut ui, env);
    goes_to_search(&mut ui);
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

fn btc() -> Variant {
    Variant::Symbol("BTC".into())
}

fn btc_1h() -> Variant {
    Variant::Both {
        symbol: "BTC".into(),
        timeframe: "1h".into(),
    }
}

/// The card's actions that move the value of `field` on the page `ui` shows.
fn moves(ui: &mut SettingsUi, env: SettingsEnv<'_>, field: &str) -> Vec<Move> {
    ui.origin = Some(OriginCard::new(field.into(), ui.layout.pane, false));
    let origin = ui.origin_of_card(env).expect("a changed value");
    ui.origin = None;
    origin.moves
}

fn labels(moves: &[Move]) -> Vec<String> {
    moves.iter().map(Move::label).collect()
}

/// The value the layer `target` holds for `field`.
fn held(host: &Host, target: &LayerTarget, field: &str) -> Option<Setting> {
    let values = host.settings_layer(target).unwrap();
    let Some(achart_host::LayerValues::Applied(values)) = values else {
        return None;
    };
    values.get(field).cloned()
}

/// The preferences file as it is on disk.
fn file(fx: &Fixture) -> String {
    std::fs::read_to_string(fx.preferences().path()).unwrap_or_default()
}

fn toast_shows(fx: &mut Fixture, label: &str) -> bool {
    let commands = fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap();
    drawn_text(&commands).iter().any(|text| text == label)
}

fn own_layer(node: achart_core::NodeId) -> LayerTarget {
    LayerTarget {
        plugin: MOVING_AVERAGE.into(),
        scope: TargetScope::Node(node),
        variant: Variant::All,
    }
}

#[test]
fn use_on_all_charts_moves_a_value_to_your_defaults_in_one_step() {
    let (mut fx, node, _) = with_average("origin-everywhere");
    let theme = Theme::new(Mode::Dark);
    let mut ui = average_page(&fx, node);
    drop(open(&mut ui, fx.env(&theme), "Length"));
    let shown = ui.draw(fx.env(&theme), SIZE);
    let at = find_text_origin(&shown, "Use on all charts").unwrap();
    let actions = press(&mut ui, fx.env(&theme), Point::new(at.x + 4.0, at.y - 4.0));
    assert!(matches!(&actions[..], [Action::Move(_)]), "{actions:?}");
    assert!(ui.origin.is_none(), "closed");

    let (own, everywhere) = (own_layer(node), defaults_of(MOVING_AVERAGE, Variant::All));
    let fifty = Some(Setting::Int(50));
    let places = |fx: &Fixture| [&own, &everywhere].map(|at| held(&fx.host, at, "length"));
    assert_eq!(places(&fx), [fifty.clone(), None]);
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, actions);
    assert_eq!(places(&fx), [None, fifty.clone()]);
    assert!(file(&fx).contains("length = 50"), "{}", file(&fx));
    assert_eq!(fx.host.graph().undo_label(), Some("Length 50 bars"));
    assert!(toast_shows(&mut fx, "Now on all charts"));
    assert!(toast_shows(&mut fx, "Undo"));

    drop(fx.host.undo_with_preferences().unwrap());
    assert_eq!(places(&fx), [fifty, None], "one step back");
    assert!(!file(&fx).contains("length"), "{}", file(&fx));
}

#[test]
fn a_value_for_all_charts_narrows_to_the_charts_symbol_and_timeframe() {
    let (mut fx, ..) = with_average("origin-narrow");
    fx.host.set_chart_timeframe(fx.chart, "1h".into()).unwrap();
    set_for_all(&mut fx.host, CANDLES, "hollow", Setting::Bool(true));
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let offered = moves(&mut ui, fx.env(&theme), "hollow");
    assert_eq!(labels(&offered), ["Only BTC charts", "Only BTC 1h charts"]);

    let narrow = Action::Move(offered[1].clone());
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![narrow]);
    let everywhere = defaults_of(CANDLES, Variant::All);
    assert_eq!(held(&fx.host, &everywhere, "hollow"), None);
    let on = Some(Setting::Bool(true));
    let rule = defaults_of(CANDLES, btc_1h());
    assert_eq!(held(&fx.host, &rule, "hollow"), on);
    assert_eq!(file(&fx).matches("hollow = true").count(), 1);
    assert!(toast_shows(&mut fx, "Now only BTC 1h charts"));

    // It is as narrow as the card makes it.
    ui.open_destination(&fx.host, Destination::Subject(candles(&fx)));
    let said = open(&mut ui, fx.env(&theme), "Hollow up candles");
    assert_eq!(said.first().unwrap(), "Set for BTC 1h charts");
    assert_eq!(said.last().unwrap(), "Reset");
}

/// Sets the length of averages in the rule `variant`.
fn rule(fx: &mut Fixture, variant: &Variant, length: Option<i64>) {
    let edit = [("length", length.map(Setting::Int))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, variant, &edit)
        .unwrap();
}

#[test]
fn a_value_moves_only_where_it_changes_nothing_else() {
    let (mut fx, node, _) = with_average("origin-between");
    fx.host.set_chart_timeframe(fx.chart, "1h".into()).unwrap();
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    let theme = Theme::new(Mode::Dark);
    let (all, btc_charts, both) = ("Use on all charts", "Only BTC charts", "Only BTC 1h charts");
    let hourly = Variant::Timeframe("1h".into());
    let four_hours = Variant::Timeframe("4h".into());
    // The rule that holds 9, then where the average's own 50 and the 100 for all charts may go.
    let cases: [(Option<Variant>, &[&str], &[&str]); 5] = [
        (None, &[all, btc_charts, both], &[btc_charts, both]),
        // It would cover a 50 for all charts here, and lose its 9 to another for BTC.
        (Some(btc()), &[both], &[]),
        (Some(btc_1h()), &[], &[]),
        // One for BTC would take this chart, or its 4h charts, from the timeframe's rule.
        (Some(hourly), &[both], &[]),
        (Some(four_hours), &[all, both], &[both]),
    ];
    for (held, own, everywhere) in cases {
        if let Some(variant) = &held {
            rule(&mut fx, variant, Some(9));
        }
        let mut ui = average_page(&fx, node);
        assert_eq!(
            labels(&moves(&mut ui, fx.env(&theme), "length")),
            own,
            "{held:?}"
        );
        // The average's own page says the same of the value for all charts.
        let change = ChromeMessage::ChangeFor {
            subject: Subject::Node(node),
            target: defaults_of(MOVING_AVERAGE, Variant::All),
        };
        send(&mut ui, &fx.host, vec![change]);
        let mut defaults = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
        for ui in [&mut ui, &mut defaults] {
            let offered = moves(ui, fx.env(&theme), "length");
            assert_eq!(labels(&offered), everywhere, "{held:?} on {:?}", ui.page());
        }
        if let Some(variant) = &held {
            rule(&mut fx, variant, None);
        }
    }
}

/// Sets the length in this workspace's copy of your defaults for `variant`, or empties it, and leaves
/// the preferences file as another workspace saved it.
fn in_copy(fx: &mut Fixture, variant: Variant, length: Option<i64>) {
    let values = length.map_or_else(Settings::new, |length| {
        Settings::new().with("length", length)
    });
    let copy = defaults_of(MOVING_AVERAGE, variant);
    fx.host.set_settings_layer(&copy, &values).unwrap();
}

#[test]
fn a_value_moves_only_where_it_replaces_nothing_another_workspace_saved() {
    let (mut fx, node, _) = with_average("origin-other-workspace");
    fx.host.set_chart_timeframe(fx.chart, "1h".into()).unwrap();
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    let theme = Theme::new(Mode::Dark);
    // Where the average's own 50, and the 100 for all charts on its page, may go.
    let offered = |fx: &Fixture| {
        let mut ui = average_page(fx, node);
        let own = labels(&moves(&mut ui, fx.env(&theme), "length"));
        let change = ChromeMessage::ChangeFor {
            subject: Subject::Node(node),
            target: defaults_of(MOVING_AVERAGE, Variant::All),
        };
        send(&mut ui, &fx.host, vec![change]);
        (own, labels(&moves(&mut ui, fx.env(&theme), "length")))
    };
    let (all, btc_charts, both) = ("Use on all charts", "Only BTC charts", "Only BTC 1h charts");
    let nowhere: [&str; 0] = [];
    assert_eq!(offered(&fx).1, [btc_charts, both]);

    // Rules only the file has.
    rule(&mut fx, &btc(), Some(9));
    in_copy(&mut fx, btc(), None);
    let (own, everywhere) = offered(&fx);
    assert_eq!((own, everywhere), (vec![all.into(), both.into()], vec![]));
    rule(&mut fx, &btc(), None);
    rule(&mut fx, &btc_1h(), Some(9));
    in_copy(&mut fx, btc_1h(), None);
    let (own, everywhere) = offered(&fx);
    assert_eq!(own, [all, btc_charts]);
    assert_eq!(everywhere, [btc_charts]);
    rule(&mut fx, &btc_1h(), None);
    let hourly = Variant::Timeframe("1h".into());
    rule(&mut fx, &hourly, Some(9));
    in_copy(&mut fx, hourly.clone(), None);
    let (own, everywhere) = offered(&fx);
    assert_eq!(own, [all, both]);
    assert_eq!(everywhere, nowhere);
    rule(&mut fx, &hourly, None);
    // One only the copy has, for the timeframe of this chart.
    in_copy(&mut fx, hourly.clone(), Some(9));
    let (own, everywhere) = offered(&fx);
    assert_eq!(own, [both]);
    assert_eq!(everywhere, nowhere);
    in_copy(&mut fx, hourly, None);
    // Another default for all charts, which narrowing this one would take out of the file.
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(120));
    in_copy(&mut fx, Variant::All, Some(100));
    let (own, everywhere) = offered(&fx);
    assert_eq!(own, [all, btc_charts, both]);
    assert_eq!(everywhere, nowhere);
    // The plugin's page shows the file's 120, and a move would take the copy's 100 out unseen.
    let mut page = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    assert_eq!(labels(&moves(&mut page, fx.env(&theme), "length")), nowhere);
}

/// Moves your default `value` of `field` for all charts to BTC charts.
fn to_btc(plugin: &str, field: &str, value: Setting) -> Action {
    Action::Move(Move {
        from: defaults_of(plugin, Variant::All),
        to: btc(),
        field: field.into(),
        value,
    })
}

#[test]
fn a_page_follows_its_value_to_a_rule_on_the_object_it_was_opened_from() {
    let (mut fx, node, _) = with_average("origin-follow-from");
    let inputs = plugin_defaults(&fx);
    let second = add_average(&mut fx, &inputs);
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    fx.app.open_settings_full(&mut fx.host, fx.window);
    for average in [second, node] {
        let settings = fx.app.settings.as_mut().unwrap();
        settings.open_destination(&fx.host, Destination::Subject(Subject::Node(average)));
        settings.open_destination(&fx.host, Destination::Plugin(MOVING_AVERAGE.into()));
        let narrow = to_btc(MOVING_AVERAGE, "length", Setting::Int(100));
        fx.app
            .apply_settings_actions(&mut fx.host, fx.window, vec![narrow]);
        let expected = page_of(Subject::Node(average), defaults_of(MOVING_AVERAGE, btc()));
        assert_eq!(fx.app.settings.as_ref().unwrap().page(), &expected);
        drop(fx.host.undo_with_preferences().unwrap());
    }

    // Opened from no object's page, it goes to the first average, and not to the candles before it.
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, MOVING_AVERAGE);
    let narrow = to_btc(MOVING_AVERAGE, "length", Setting::Int(100));
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![narrow]);
    let first = page_of(Subject::Node(node), defaults_of(MOVING_AVERAGE, btc()));
    assert_eq!(fx.app.settings.as_ref().unwrap().page(), &first);
}

#[test]
fn a_page_for_all_charts_follows_its_value_to_a_rule() {
    let (mut fx, node, _) = with_average("origin-follow");
    set_for_all(&mut fx.host, CANDLES, "hollow", Setting::Bool(true));
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let narrow = to_btc(CANDLES, "hollow", Setting::Bool(true));
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![narrow]);
    let page = |fx: &Fixture| fx.app.settings.as_ref().unwrap().page().clone();
    let expected = page_of(candles(&fx), defaults_of(CANDLES, btc()));
    assert_eq!(page(&fx), expected, "where the value is now");

    // So does an object's page for all charts, in the Quick panel too.
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(100));
    for view in [View::Primary, View::Full] {
        let average = Subject::Node(node);
        fx.app.open_settings_node(
            &mut fx.host,
            SubjectOpen {
                window: fx.window,
                subject: average,
                target: defaults_of(MOVING_AVERAGE, Variant::All),
                view,
            },
        );
        let narrow = to_btc(MOVING_AVERAGE, "length", Setting::Int(100));
        fx.app
            .apply_settings_actions(&mut fx.host, fx.window, vec![narrow]);
        let expected = Page::Subject {
            subject: average,
            target: defaults_of(MOVING_AVERAGE, btc()),
            view,
        };
        assert_eq!(page(&fx), expected);
        drop(fx.host.undo_with_preferences().unwrap());
    }

    // Another plugin's page has nothing to follow.
    fx.app
        .open_settings_plugin(&mut fx.host, fx.window, CANDLES);
    let elsewhere = to_btc(MOVING_AVERAGE, "length", Setting::Int(100));
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![elsewhere]);
    assert_eq!(page(&fx), Page::Plugin(CANDLES.into()));

    // A value of this chart leaves the page as it is: it shows the value it now inherits.
    let settings = fx.app.settings.as_mut().unwrap();
    settings.open_destination(&fx.host, Destination::Subject(Subject::Node(node)));
    let before = page(&fx);
    let own = Action::Move(Move {
        from: own_layer(node),
        to: btc(),
        field: "length".into(),
        value: Setting::Int(50),
    });
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![own]);
    assert_eq!(page(&fx), before);
}

#[test]
fn a_rule_reaches_only_what_belongs_to_a_chart() {
    let (mut fx, _, line) = with_average("origin-rules");
    let on = |fx: &Fixture, plugin: &str| rules_on(&fx.host, Some(fx.chart), plugin);
    for plugin in [CANDLES, LINE, MOVING_AVERAGE] {
        assert_eq!(on(&fx, plugin), [btc(), btc_1h()], "{plugin}");
    }
    assert_eq!(on(&fx, SAMPLE_SOURCE), [], "every chart may read it");
    // Two that aren't on the chart: a source, and a plugin that isn't drawn on charts.
    fx.host.load_plugin(&kraken_wasm(), &[]).unwrap();
    fx.host.load_plugin(&shell_wasm(), &[]).unwrap();
    for plugin in [KRAKEN_SOURCE, SHELL_DEFAULT] {
        assert_eq!(on(&fx, plugin), [], "{plugin}");
    }
    assert_eq!(rules_on(&fx.host, None, CANDLES), []);

    let own = LayerTarget {
        plugin: LINE.into(),
        scope: TargetScope::Series(line),
        variant: Variant::All,
    };
    let red = Some(Setting::Str("#ff0000".into()));
    fx.host.set_layer_value(&own, "color", red).unwrap();
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(Subject::Series(line)));
    assert_eq!(
        moves(&mut ui, fx.env(&theme), "column"),
        [],
        "its average's"
    );
    assert_eq!(moves(&mut ui, fx.env(&theme), "color").len(), 3);

    fx.host.set_chart_symbol(fx.chart, String::new()).unwrap();
    assert_eq!(on(&fx, CANDLES), []);
}

/// Moves the average's length to your defaults for `to`, from the layer `from`.
fn move_length(fx: &mut Fixture, from: LayerTarget, to: Variant) {
    let moved = Action::Move(Move {
        from,
        to,
        field: "length".into(),
        value: Setting::Int(50),
    });
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![moved]);
}

/// What a failed move must leave as it was: the steps to undo and redo, what the earlier step did
/// to the chart, and the length in the average's own layer and in your defaults.
fn around_a_move(
    fx: &Fixture,
    node: achart_core::NodeId,
) -> impl PartialEq + std::fmt::Debug + use<> {
    let graph = fx.host.graph();
    let everywhere = defaults_of(MOVING_AVERAGE, Variant::All);
    (
        graph.undo_label().map(str::to_owned),
        graph.redo_label().map(str::to_owned),
        symbol(fx),
        held(&fx.host, &own_layer(node), "length"),
        held(&fx.host, &everywhere, "length"),
    )
}

/// The chart's symbol.
fn symbol(fx: &Fixture) -> String {
    fx.host.graph().chart(fx.chart).unwrap().symbol.clone()
}

/// Changes the chart's symbol in a step that isn't the move's, and again in one that is undone.
/// Neither is in the preferences file, so nothing but the history holds them.
fn earlier_steps(fx: &mut Fixture) {
    for (label, symbol) in [("Earlier", "ETH"), ("Undone", "SOL")] {
        fx.host.graph_mut().begin_group_with_label(label);
        fx.host.set_chart_symbol(fx.chart, symbol.into()).unwrap();
        fx.host.graph_mut().end_group();
    }
    drop(fx.host.undo_with_preferences().unwrap());
    assert_eq!(symbol(fx), "ETH");
    assert_eq!(fx.host.graph().undo_label(), Some("Earlier"));
    assert_eq!(fx.host.graph().redo_label(), Some("Undone"));
}

/// Asserts that the [`earlier_steps`] are still there to redo and to undo.
fn assert_earlier_steps_walk(fx: &mut Fixture) {
    drop(fx.host.redo_with_preferences().unwrap());
    assert_eq!(symbol(fx), "SOL");
    drop(fx.host.undo_with_preferences().unwrap());
    drop(fx.host.undo_with_preferences().unwrap());
    assert_eq!(symbol(fx), "BTC");
}

#[test]
fn a_move_that_cant_write_the_file_leaves_earlier_steps_alone() {
    let (mut fx, node, _) = with_average("origin-unwritable");
    earlier_steps(&mut fx);
    let before = around_a_move(&fx, node);
    let broken = "this isn't = = TOML";
    std::fs::write(fx.preferences().path(), broken).unwrap();
    move_length(&mut fx, own_layer(node), Variant::All);
    assert_eq!(around_a_move(&fx, node), before);
    assert_eq!(file(&fx), broken);
    assert!(!toast_shows(&mut fx, "Now on all charts"));
    assert_earlier_steps_walk(&mut fx);
}

#[test]
fn a_move_that_fails_halfway_is_taken_back_whole() {
    let (mut fx, node, _) = with_average("origin-halfway");
    // Another workspace saved 120, and 9 for BTC, since this one took its copy.
    set_for_all(&mut fx.host, MOVING_AVERAGE, "length", Setting::Int(120));
    in_copy(&mut fx, Variant::All, Some(100));
    rule(&mut fx, &btc(), Some(9));
    in_copy(&mut fx, btc(), None);
    earlier_steps(&mut fx);
    let (before, saved) = (around_a_move(&fx, node), file(&fx));
    // A preset's copy can't be edited, so the value can't be taken from there.
    let preset = PresetId::User("Night".into());
    let from = LayerTarget {
        scope: TargetScope::Preset(node, Box::new(preset)),
        ..own_layer(node)
    };
    for to in [Variant::All, btc()] {
        move_length(&mut fx, from.clone(), to);
        assert_eq!(around_a_move(&fx, node), before);
        assert_eq!(file(&fx), saved, "the 120 and the 9 it had");
    }
    assert!(!toast_shows(&mut fx, "Now on all charts"));
    assert_earlier_steps_walk(&mut fx);
}

#[test]
fn a_failed_move_leaves_an_app_setting_the_step_to_undo() {
    let (mut fx, node, _) = with_average("origin-app-undo");
    fx.host.set_chart_symbol(fx.chart, "ETH".into()).unwrap();
    let mode = EditTarget::App {
        field: achart_desktop::MODE_SETTING.into(),
    };
    let edit = Action::Edit {
        target: mode,
        change: Change::Set(Setting::Str("light".into())),
    };
    fx.app.open_settings_full(&mut fx.host, fx.window);
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![edit]);
    assert_eq!(fx.app.theme.mode(), Mode::Light);
    let whole = file(&fx);
    std::fs::write(fx.preferences().path(), "= broken").unwrap();
    move_length(&mut fx, own_layer(node), Variant::All);
    assert_eq!(symbol(&fx), "ETH", "the step before it stays");
    std::fs::write(fx.preferences().path(), whole).unwrap();
    let undo = super::undo_key();
    for (mode, expected) in [(Mode::Dark, "ETH"), (Mode::Dark, "BTC")] {
        assert!(fx.app.input(&mut fx.host, fx.window, &undo, SIZE).unwrap());
        assert_eq!(
            (fx.app.theme.mode(), symbol(&fx).as_str()),
            (mode, expected)
        );
    }
}

#[test]
fn a_move_of_a_setting_the_plugin_lacks_does_nothing() {
    let (mut fx, node, _) = with_average("origin-unknown");
    let revision = fx.host.graph().revision();
    let unknown = Action::Move(Move {
        from: own_layer(node),
        to: Variant::All,
        field: "no-such".into(),
        value: Setting::Int(50),
    });
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![unknown]);
    assert_eq!(fx.host.graph().revision(), revision);
    assert!(!file(&fx).contains("no-such"));
}

/// The rectangle of the card drawn last in `commands`, from its shadow, and the line across it.
fn card_and_line(commands: &[Command]) -> (Rect, [Point; 2]) {
    let is_shadow = |command: &Command| matches!(command, Command::Shadow { .. });
    let at = commands.iter().rposition(is_shadow).expect("a card");
    let Command::Shadow { rect, .. } = commands[at] else {
        panic!("a shadow");
    };
    let line = commands[at..].iter().find_map(|command| {
        let Command::Segments { segments, .. } = command else {
            return None;
        };
        Some(segments[0])
    });
    (rect, line.expect("a line"))
}

#[test]
fn a_card_is_as_wide_as_designed_with_a_line_from_edge_to_edge() {
    let (fx, node, _) = with_average("origin-look");
    let file = ThemeFile::parse("sizes", "space.medium = 8\nspace.large = 16\n").unwrap();
    let theme = file.theme(Mode::Dark).unwrap();
    let env = fx.env(&theme);
    let mut ui = average_page(&fx, node);
    let pressed = dot(&mut ui, env, "Length");
    drop(open(&mut ui, env, "Length"));
    let commands = ui.draw(env, SIZE);
    let (card, line) = card_and_line(&commands);
    let text = theme.length(LengthToken::TextMd);
    let wide = (17.85 * text).round() + 8.0 + 24.0;
    assert!((card.width - wide).abs() < 0.1, "{card:?}");
    let [from, to] = line;
    assert!(near(from.x, card.x) && near(to.x, card.x + card.width));
    assert!(near(from.y, to.y));
    // The value is small, beside its label in the same size but muted.
    let small = theme.length(LengthToken::TextSm);
    assert!(small < text);
    for (text, token) in [
        ("20 bars", ColorToken::Text),
        ("Default", ColorToken::TextMuted),
    ] {
        let (color, size) = look_of(&commands, text).expect(text);
        assert_eq!(color, Paint::Raised(token, Theme::RAISED_STEP), "{text}");
        assert_eq!(size, Length::Pixels(small), "{text}");
    }
    // Between the values and the actions, nearer to those.
    let baseline = |text: &str| find_text_origin(&commands, text).unwrap().y;
    let (above, below) = (baseline("20 bars"), baseline("Use on all charts"));
    assert!(above < line[0].y && line[0].y < baseline("Reset"));
    assert!(line[0].y - above > 8.0 && baseline("Reset") < below);
    // Clear of the first action's fill, which is as tall as a control round its label.
    let row = theme.length(LengthToken::ControlHeight) / 2.0;
    let top = baseline("Reset") - 0.35 * text - row;
    assert!(line[0].y < top - 2.0, "{line:?} over a fill at {top}");

    // Under the setting's name, with its whole row in sight.
    let name = find_text_origin(&commands, "Length").unwrap();
    assert!((card.x - name.x).abs() < 1.0, "{card:?} under {name:?}");
    let gap = card.y - pressed.y;
    assert!(gap > row && gap < 2.0 * row + 8.0, "{gap}");
}

#[test]
fn a_presets_value_has_no_actions_and_no_line() {
    let fx = Fixture::new("origin-preset");
    let theme = Theme::new(Mode::Dark);
    let lengths = Lengths::from_theme(&theme);
    let mut preset = Origin {
        set: "Set by preset \"Fast\"".into(),
        values: Vec::new(),
        reset: None,
        moves: Vec::new(),
    };
    let draw = |origin: &Origin| {
        let room = Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0,
        };
        let mut card = OriginCard::new("hollow".into(), room, true);
        let commands = card.draw(origin, room, (&lengths, fx.host.measurer()));
        (commands, card.card.ui().focus())
    };
    let has_line = |commands: &[Command]| {
        let mut commands = commands.iter();
        commands.any(|command| matches!(command, Command::Segments { .. }))
    };
    let (commands, focus) = draw(&preset);
    assert_eq!(drawn_text(&commands), ["Set by preset \"Fast\""]);
    assert!(!has_line(&commands) && focus.is_none());

    preset.moves.push(Move {
        from: defaults_of(CANDLES, Variant::All),
        to: btc(),
        field: "hollow".into(),
        value: Setting::Bool(true),
    });
    let (commands, focus) = draw(&preset);
    assert!(has_line(&commands) && focus.is_some());
}
