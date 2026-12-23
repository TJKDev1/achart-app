//! Tests of the card a changed value's dot opens.

use achart_core::Setting;
use achart_desktop::{Host, LayerTarget, MultiWindowApp, PresetId, Subject, TargetScope, Variant};
use achart_draw::input::{NamedKey, TextEvent};
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme, ThemeFile};
use achart_draw::{Color, Command, Paint, Point, Rect};

use super::super::layout::contains;
use super::super::pages::rules_on;
use super::super::search::Destination;
use super::super::views::{ChromeMessage, first_action};
use super::super::{Action, Change, EditTarget, Focus, Move, SettingsEnv, SettingsUi};
use super::interactions::{draws_ring, named};
use super::pages::{candles, defaults_of, with_average};
use super::{Fixture, SIZE, click, drawn_text, escape, near, release, send};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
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
            "Reset",
            "Use on all charts",
            "Only BTC charts"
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
            "Reset",
            "Only BTC charts"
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
    ui.origin = Some(super::super::OriginCard::new(
        field.into(),
        ui.layout.pane,
        false,
    ));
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

#[test]
fn a_chart_value_moves_only_where_it_still_applies_here() {
    let (mut fx, node, _) = with_average("origin-between");
    fx.host.set_chart_timeframe(fx.chart, "1h".into()).unwrap();
    let theme = Theme::new(Mode::Dark);
    let mut ui = average_page(&fx, node);
    let everything = ["Use on all charts", "Only BTC charts", "Only BTC 1h charts"];
    let offered = moves(&mut ui, fx.env(&theme), "length");
    assert_eq!(labels(&offered), everything);
    // The rule's own value would cover one set for all charts.
    let nine = [("length", Some(Setting::Int(9)))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, &btc(), &nine)
        .unwrap();
    let offered = moves(&mut ui, fx.env(&theme), "length");
    assert_eq!(labels(&offered), everything[1..]);
}

#[test]
fn a_rule_reaches_only_what_belongs_to_a_chart() {
    let (mut fx, _, line) = with_average("origin-rules");
    let on = |fx: &Fixture, plugin: &str| rules_on(&fx.host, Some(fx.chart), plugin);
    for plugin in [CANDLES, LINE, MOVING_AVERAGE] {
        assert_eq!(on(&fx, plugin), [btc()], "{plugin}");
    }
    assert_eq!(on(&fx, SAMPLE_SOURCE), [], "every chart may read it");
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
    assert_eq!(moves(&mut ui, fx.env(&theme), "color").len(), 2);

    fx.host.set_chart_symbol(fx.chart, String::new()).unwrap();
    assert_eq!(on(&fx, CANDLES), []);
}

#[test]
fn a_move_that_fails_changes_nothing() {
    let (mut fx, node, _) = with_average("origin-fails");
    // A preset's copy can't be edited, so the value can't be taken from there.
    let preset = PresetId::User("Night".into());
    let from = LayerTarget {
        scope: TargetScope::Preset(node, Box::new(preset)),
        ..own_layer(node)
    };
    let to_defaults = |from: LayerTarget, field: &str| {
        Action::Move(Move {
            from,
            to: Variant::All,
            field: field.into(),
            value: Setting::Int(50),
        })
    };
    let everywhere = defaults_of(MOVING_AVERAGE, Variant::All);
    let own = own_layer(node);
    for action in [to_defaults(from, "length"), to_defaults(own, "no-such")] {
        fx.app
            .apply_settings_actions(&mut fx.host, fx.window, vec![action]);
        assert_eq!(held(&fx.host, &everywhere, "length"), None);
        assert!(!file(&fx).contains("no-such") && !file(&fx).contains("length"));
        assert!(!toast_shows(&mut fx, "Now on all charts"));
    }
}

/// The rectangle of the card drawn last in `commands`, from its shadow, and the line across it.
fn card_and_line(commands: &[Command]) -> (Rect, [Point; 2]) {
    let shadow = commands.iter().rev().find_map(|command| {
        let Command::Shadow { rect, .. } = command else {
            return None;
        };
        Some(*rect)
    });
    let Some(Command::Segments { segments, .. }) = commands.last() else {
        panic!("the line comes last");
    };
    (shadow.expect("a card"), segments[0])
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
    // Between the values and the actions, nearer to those.
    let baseline = |text: &str| find_text_origin(&commands, text).unwrap().y;
    let (above, below) = (baseline("20 bars"), baseline("Use on all charts"));
    assert!(above < line[0].y && line[0].y < baseline("Reset"));
    assert!(line[0].y - above > 8.0 && baseline("Reset") < below);

    // Under the setting's name, with its whole row in sight.
    let name = find_text_origin(&commands, "Length").unwrap();
    assert!((card.x - name.x).abs() < 1.0, "{card:?} under {name:?}");
    let row = theme.length(LengthToken::ControlHeight) / 2.0;
    let gap = card.y - pressed.y;
    assert!(gap > row && gap < 2.0 * row + 8.0, "{gap}");
}

#[test]
fn a_presets_value_has_no_actions_and_no_line() {
    let origin = super::super::Origin {
        set: "Set by preset \"Fast\"".into(),
        values: Vec::new(),
        reset: None,
        moves: Vec::new(),
    };
    assert_eq!(first_action(&origin), None);
    let to = Move {
        from: defaults_of(CANDLES, Variant::All),
        to: btc(),
        field: "hollow".into(),
        value: Setting::Bool(true),
    };
    let moved = super::super::Origin {
        moves: vec![to],
        ..origin
    };
    assert!(first_action(&moved).is_some());
}
