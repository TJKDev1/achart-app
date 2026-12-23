mod interactions;
mod views_tests;

use std::collections::BTreeSet;
use std::fs;

use achart_core::{ChartId, NodeId, SeriesId, Setting, Settings};
use achart_desktop::{
    AddToChart, Host, LayerTarget, LogicalSize, MODE_SETTING, MultiWindowApp, PaneChoice,
    Preferences, Subject, TargetScope, Variant, WindowKey,
};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TouchEvent, TouchPhase, WheelDelta, WheelEvent,
};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Mode, Theme, WeightToken};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke};
use achart_host::settings_schema::{Choice, Field, FieldKind, Importance, Preset, ToSchema};

use super::catalog::{
    changed_entries, chart_reset_plan, chart_subjects, default_target, display_name,
    format_setting, humanize_id, input_schema, non_default_settings, preset_label, scope_label,
    why_entries,
};
use super::layout::{
    Layout, MAX_FULL_HEIGHT, MAX_FULL_WIDTH, MAX_PAGE_WIDTH, MAX_QUICK_WIDTH, area_of,
    clipped_frame, contains, frame_commands, inset, local_input, to_cursor, translate_commands,
    translate_text_area,
};
use super::search::{Destination, levenshtein, nearest_term, search_fields};
use super::undo::{PrefSnapshot, PrefUndo, write_app_setting};
use super::views::{ChromeMessage, PALETTE_SWATCHES};
use super::{Action, EditTarget, Outcome, SettingsEnv, SettingsUi};
use crate::app::AChart;
use crate::bundled::{LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::charts::your_defaults;
use crate::picker::{PICKER_STATE, PINNED};
use crate::test_support::{empty_folder, line_wasm, moving_average_wasm};
use crate::toast::Walk;
use crate::workspace;

const SIZE: LogicalSize<u32> = LogicalSize::new(1024, 720);

/// Shared test fixture wrapping a fresh [`AChart`] workspace and its primary handles.
struct Fixture {
    app: AChart,
    host: Host,
    window: WindowKey,
    chart: ChartId,
    sample: NodeId,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let folder = empty_folder(name);
        let (mut app, mut host) = AChart::new_for_test(&folder);
        app.windows
            .set_reserved_chords(crate::shell::reserved_chords());
        app.rebuild_keymap(&mut host);
        let window = app.windows.keys()[0];
        let chart = app.windows.window(window).unwrap().focus().unwrap();
        let sample = workspace::sample_node(&host).unwrap();
        Self {
            app,
            host,
            window,
            chart,
            sample,
        }
    }

    fn env<'a>(&'a self, theme: &'a Theme) -> SettingsEnv<'a> {
        SettingsEnv {
            host: &self.host,
            preferences: self.preferences(),
            theme,
            choices: &self.app.app_choices,
        }
    }

    /// The preferences the host holds.
    fn preferences(&self) -> &Preferences {
        self.host.preferences().unwrap()
    }

    /// The preferences the host holds, to change.
    fn preferences_mut(&mut self) -> &mut Preferences {
        self.host.preferences_mut().unwrap()
    }
}

fn primary() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    }
}

fn key_press(key: Key, unmodified: Key, modifiers: Modifiers) -> Input {
    Input::Key(KeyEvent {
        key,
        unmodified,
        modifiers,
        state: KeyState::Pressed,
    })
}

fn escape() -> Input {
    key_press(
        Key::Named(NamedKey::Escape),
        Key::Named(NamedKey::Escape),
        Modifiers::default(),
    )
}

fn undo_key() -> Input {
    key_press(
        Key::Character("z".into()),
        Key::Character("z".into()),
        primary(),
    )
}

fn redo_key() -> Input {
    key_press(
        Key::Character("Z".into()),
        Key::Character("z".into()),
        Modifiers {
            shift: true,
            ..primary()
        },
    )
}

fn click(point: Point) -> Input {
    Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point,
        modifiers: Modifiers::default(),
    })
}

fn release(point: Point) -> Input {
    Input::Pointer(PointerEvent {
        action: PointerAction::Released(Button::Primary),
        point,
        modifiers: Modifiers::default(),
    })
}

fn send(ui: &mut SettingsUi, host: &Host, messages: Vec<ChromeMessage>) -> Outcome {
    let mut outcome = Outcome::default();
    ui.apply_chrome_messages(host, messages, &mut outcome);
    outcome
}

/// Collects every drawn text string recursively (descending into `Command::Clip`).
fn drawn_text(commands: &[Command]) -> Vec<String> {
    let mut out = Vec::new();
    for command in commands {
        match command {
            Command::Text { content, .. } => out.push(content.clone()),
            Command::Clip { commands, .. } => out.extend(drawn_text(commands)),
            Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => {}
        }
    }
    out
}

fn field(name: &str, label: &str, kind: FieldKind) -> Field {
    Field {
        name: name.into(),
        label: label.into(),
        kind,
        importance: Importance::Primary,
        help: String::new(),
        when: None,
        local: false,
        aliases: Vec::new(),
        keywords: Vec::new(),
    }
}

#[test]
fn picker_pinned_and_unknown_app_keys_never_appear_in_changed_search_or_form() {
    let folder = empty_folder("settings-no-pinned");
    let prefs_path = folder.join("preferences.toml");
    // Write an unknown `[app]` key and a real setting directly to disk.
    fs::write(
        &prefs_path,
        "version = 1\n\n[app]\nmode = \"light\"\nsecret_internal = \"raw.plugin.id\"\n",
    )
    .unwrap();
    let mut fx = Fixture::new("settings-no-pinned-ws");
    fx.host
        .set_preferences(Preferences::open(&prefs_path).unwrap());
    fx.preferences_mut()
        .set_app_value(&PICKER_STATE.to_schema(), PINNED, "src.kraken src.sample")
        .unwrap();

    let changed = changed_entries(&fx.host, fx.preferences(), Some(fx.chart));
    assert_eq!(changed.app.len(), 1, "only declared Settings keys show");
    assert_eq!(changed.app[0].field_label, "Light or dark");
    assert_eq!(changed.app[0].value_text, "Light");

    let theme = Theme::new(Mode::Dark);
    for query in ["pin", "picker", "pinned", "secret", "kraken"] {
        let found = search_fields(fx.env(&theme), Some(fx.chart), query);
        assert!(
            found
                .hits
                .iter()
                .all(|hit| hit.destination != Destination::App),
            "query {query:?} leaked internal [app] key: {:?}",
            found.hits
        );
    }

    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    for heading in ["Appearance", "Adjustments"] {
        assert!(
            text.iter().any(|line| line == heading),
            "App form missing {heading} heading: {text:?}"
        );
    }
    assert!(
        text.iter()
            .all(|line| !line.contains("picker") && !line.contains("secret")),
        "App form leaked internal key: {text:?}"
    );
}

#[test]
fn display_name_humanizes_ids_and_prefers_manifest_display_name() {
    let fx = Fixture::new("settings-names");
    assert_eq!(humanize_id("chart.candles"), "Candles");
    assert_eq!(humanize_id("src.sample"), "Sample");
    assert_eq!(humanize_id("ind.moving_avg-fast"), "Moving avg fast");
    assert_eq!(display_name(&fx.host, SAMPLE_SOURCE), "Sample");
    assert_eq!(display_name(&fx.host, "chart.candles"), "Candles");
    let presets =
        [("slow", "Slow feed"), ("fast", "Fast feed"), ("plain", " ")].map(|(name, label)| {
            Preset {
                name: name.into(),
                label: label.into(),
                values: Settings::default(),
            }
        });
    assert_eq!(preset_label("fast", &presets), r#"Preset "Fast feed""#);
    assert_eq!(preset_label("plain", &presets), r#"Preset "plain""#);
    assert_eq!(preset_label("other", &presets), r#"Preset "other""#);
    assert_eq!(preset_label("", &[]), "Preset");
    let target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Preset(
            fx.sample,
            Box::new(achart_desktop::PresetId::User("Night".into())),
        ),
        variant: Variant::All,
    };
    assert_eq!(scope_label(&target, false), r#"Preset "Night""#);
}

#[test]
fn scope_labels_match_settings_doc_and_avoid_engine_jargon() {
    let win = achart_core::WindowId(1);
    let chart = ChartId(1);
    let sample = NodeId::from_index(0);
    let sym = |s: &str| Variant::Symbol(s.into());
    let tf = |s: &str| Variant::Timeframe(s.into());
    let both = |s: &str, t: &str| Variant::Both {
        symbol: s.into(),
        timeframe: t.into(),
    };
    // Tuple: (scope, variant, has_chart_layer_in_stack, expected_label).
    let cases = [
        (TargetScope::Defaults, Variant::All, false, "All charts"),
        (TargetScope::Defaults, sym("BTC"), false, "BTC charts"),
        (TargetScope::Defaults, tf("1h"), false, "1h charts"),
        (
            TargetScope::Defaults,
            both("BTC", "1h"),
            false,
            "BTC 1h charts",
        ),
        (TargetScope::Workspace, Variant::All, false, "Workspace"),
        (
            TargetScope::Window(win),
            sym("ETH"),
            false,
            "This window, ETH",
        ),
        (TargetScope::Chart(chart), tf("5m"), true, "This chart, 5m"),
        (TargetScope::Node(sample), Variant::All, true, "This item"),
        (
            TargetScope::Node(sample),
            both("BTC", "15m"),
            false,
            "This chart, BTC 15m",
        ),
    ];
    let forbidden = [
        "layer", "scope", "target", "override", "variant", "node", "schema",
    ];
    for (scope, variant, has_chart, expected) in cases {
        let target = LayerTarget {
            plugin: SAMPLE_SOURCE.into(),
            scope: scope.clone(),
            variant: variant.clone(),
        };
        let label = scope_label(&target, has_chart);
        assert_eq!(
            label, expected,
            "{scope:?} {variant:?} has_chart={has_chart}"
        );
        let lower = label.to_ascii_lowercase();
        for jargon in forbidden {
            assert!(!lower.contains(jargon), "{label:?} contains {jargon:?}");
        }
    }
}

#[test]
fn search_finds_app_chart_and_plugin_fields_and_suggests_nearest_term() {
    let fx = Fixture::new("settings-search");
    let theme = Theme::new(Mode::Dark);
    assert!(
        search_fields(fx.env(&theme), Some(fx.chart), "   ")
            .hits
            .is_empty()
    );

    let mode = search_fields(fx.env(&theme), Some(fx.chart), "mode");
    assert!(mode.hits.iter().any(|hit| {
        hit.destination == Destination::App
            && hit.field.label == "Light or dark"
            && hit.edit_target
                == EditTarget::App {
                    field: MODE_SETTING.into(),
                }
    }));

    let candles = search_fields(fx.env(&theme), Some(fx.chart), "candles");
    assert!(
        candles
            .hits
            .iter()
            .any(|hit| matches!(hit.destination, Destination::Subject(_)))
    );
    assert!(
        candles
            .hits
            .iter()
            .any(|hit| hit.destination == Destination::Plugin("chart.candles".into()))
    );

    let typo = search_fields(fx.env(&theme), Some(fx.chart), "theem");
    assert!(typo.hits.is_empty());
    assert_eq!(typo.nearest.as_deref(), Some("Theme"));

    let nonsense = search_fields(fx.env(&theme), Some(fx.chart), "zzzzzzzzzzzz");
    assert!(nonsense.hits.is_empty());
    assert_eq!(nonsense.nearest, None);

    assert_eq!(levenshtein("abcd", "wxyz"), 4);
    assert_eq!(levenshtein("a", "abcd"), 3);
    assert_eq!(levenshtein("abcd", "a"), 3);
    let terms = BTreeSet::from(["Appearance".to_owned()]);
    assert_eq!(
        nearest_term("appearxxxx", &terms).as_deref(),
        Some("Appearance"),
        "10-char query allows up to 10/2 = 5 edits, catching distance 4"
    );
}

#[test]
fn default_target_prefers_matching_subject_all_variant_over_siblings_and_variants() {
    let n1 = NodeId::from_index(1);
    let n2 = NodeId::from_index(2);
    let s1 = SeriesId(1);
    let s2 = SeriesId(2);
    let node_all = layer_target(SAMPLE_SOURCE, TargetScope::Node(n1), Variant::All);
    let node_stack = vec![
        layer_target(SAMPLE_SOURCE, TargetScope::Defaults, Variant::All),
        layer_target(
            SAMPLE_SOURCE,
            TargetScope::Node(n1),
            Variant::Symbol("BTC".into()),
        ),
        node_all.clone(),
        layer_target(SAMPLE_SOURCE, TargetScope::Node(n2), Variant::All),
    ];
    assert_eq!(
        default_target(&node_stack, Subject::Node(n1)),
        Some(node_all)
    );

    let series_all = layer_target("chart.candles", TargetScope::Series(s1), Variant::All);
    let series_stack = vec![
        layer_target(
            "chart.candles",
            TargetScope::Series(s1),
            Variant::Symbol("BTC".into()),
        ),
        series_all.clone(),
        layer_target("chart.candles", TargetScope::Series(s2), Variant::All),
    ];
    assert_eq!(
        default_target(&series_stack, Subject::Series(s1)),
        Some(series_all)
    );
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn layer_target(plugin: &str, scope: TargetScope, variant: Variant) -> LayerTarget {
    LayerTarget {
        plugin: plugin.into(),
        scope,
        variant,
    }
}

#[test]
fn changed_view_lists_both_winning_and_overridden_layers_plus_app_and_all_charts() {
    let mut fx = Fixture::new("settings-changed-overridden");
    assert_eq!(
        changed_entries(&fx.host, fx.preferences(), Some(fx.chart)).total(),
        0
    );
    assert!(
        chart_subjects(&fx.host, fx.chart)
            .iter()
            .any(|s| s.subject == Subject::Node(fx.sample))
    );
    assert!(
        chart_subjects(&fx.host, ChartId(999)).is_empty(),
        "subjects for another chart never leak into this chart"
    );

    fx.preferences_mut()
        .set_app_value(&crate::SETTINGS.to_schema(), MODE_SETTING, "light")
        .unwrap();
    let schema = fx
        .host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .unwrap()
        .1
        .clone();
    let updated = fx
        .preferences()
        .plugin(SAMPLE_SOURCE, &schema)
        .with("history", 250i64);
    fx.preferences_mut()
        .set_plugin(SAMPLE_SOURCE, &schema, updated)
        .unwrap();

    // Set `history` on BOTH Defaults and Node layers so one overrides the other.
    let defaults = layer_target(SAMPLE_SOURCE, TargetScope::Defaults, Variant::All);
    let node = layer_target(SAMPLE_SOURCE, TargetScope::Node(fx.sample), Variant::All);
    fx.host
        .set_layer_value(&defaults, "history", Some(Setting::Int(80)))
        .unwrap();
    fx.host
        .set_layer_value(&node, "history", Some(Setting::Int(200)))
        .unwrap();

    let changed = changed_entries(&fx.host, fx.preferences(), Some(fx.chart));
    assert_eq!((changed.app.len(), changed.all_charts.len()), (1, 1));
    assert_eq!((changed.this_chart.len(), changed.total()), (2, 4));
    let has_row = |val: &str, note: Option<&str>, target: &LayerTarget| {
        changed.this_chart.iter().any(|row| {
            row.value_text == val
                && row.scope_note.as_deref() == note
                && row.reset
                    == EditTarget::Layer {
                        target: target.clone(),
                        field: "history".into(),
                    }
        })
    };
    assert!(has_row("200 bars", None, &node));
    assert!(has_row("80 bars", Some("All charts"), &defaults));
}

#[test]
fn reset_chart_clears_node_and_symbol_defaults_in_one_undo_step_and_names_shared_rules() {
    let mut fx = Fixture::new("settings-reset-chart-rules");
    fx.host.set_chart_symbol(fx.chart, "BTC".into()).unwrap();
    let candles_id = fx
        .host
        .graph()
        .series_in_order()
        .find(|(_, series)| series.kind == "chart.candles")
        .unwrap()
        .0;
    let all_defaults = layer_target("chart.candles", TargetScope::Defaults, Variant::All);
    let chart_layer = layer_target("chart.candles", TargetScope::Chart(fx.chart), Variant::All);
    let btc_rule = layer_target(
        "chart.candles",
        TargetScope::Defaults,
        Variant::Symbol("BTC".into()),
    );
    let series_layer = layer_target(
        "chart.candles",
        TargetScope::Series(candles_id),
        Variant::All,
    );
    let color = |tok: &str| Some(Setting::Str(tok.into()));
    for (target, field_name, tok) in [
        (&all_defaults, "up_body", "{color.series-3}"),
        (&chart_layer, "up_body", "{color.series-4}"),
        (&btc_rule, "up_body", "{color.series-1}"),
        (&series_layer, "down_body", "{color.series-2}"),
    ] {
        fx.host
            .set_layer_value(target, field_name, color(tok))
            .unwrap();
    }

    let plan = chart_reset_plan(&fx.host, fx.chart);
    assert!(!plan.targets.contains(&all_defaults));
    assert!(plan.targets.contains(&chart_layer));
    assert!(plan.targets.contains(&btc_rule) && plan.targets.contains(&series_layer));
    assert_eq!(plan.shared_rules, vec!["BTC charts"]);

    fx.app.open_settings_full(&mut fx.host, fx.window);
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![Action::ResetChart(fx.chart)]);
    assert!(fx.host.settings_layer(&btc_rule).unwrap().is_none());
    assert!(fx.host.settings_layer(&series_layer).unwrap().is_none());

    let drawn = drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    assert!(
        drawn
            .iter()
            .any(|t| t.contains("Chart reset · also BTC charts"))
    );

    // One undo restores BOTH layers at once and keeps Settings open in the same window.
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &undo_key(), SIZE)
            .unwrap()
    );
    assert!(fx.app.settings.is_some());
    assert!(fx.host.settings_layer(&btc_rule).unwrap().is_some());
    assert!(fx.host.settings_layer(&series_layer).unwrap().is_some());
}

#[test]
fn why_view_lists_setters_topmost_first_with_winner_and_default() {
    let mut fx = Fixture::new("settings-why");
    let defaults_target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Defaults,
        variant: Variant::All,
    };
    let node_target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    fx.host
        .set_layer_value(&defaults_target, "history", Some(Setting::Int(80)))
        .unwrap();
    fx.host
        .set_layer_value(&node_target, "history", Some(Setting::Int(200)))
        .unwrap();

    let why = why_entries(&fx.host, Subject::Node(fx.sample));
    let history = why
        .iter()
        .find(|entry| entry.resolved_value == "200 bars")
        .expect("history entry");
    assert_eq!(history.sources.len(), 3);
    assert!(history.sources[0].winner);
    assert_eq!(history.sources[0].value_text, "200 bars");
    assert!(!history.sources[1].winner);
    assert_eq!(history.sources[1].label, "All charts");
    assert_eq!(history.sources[1].value_text, "80 bars");
    assert!(!history.sources[2].winner);
    assert_eq!(history.sources[2].label, "Default");
    assert_eq!(history.sources[2].value_text, "500 bars");
}

#[test]
fn non_default_settings_filters_defaults_only() {
    let schema = crate::SETTINGS.to_schema();
    let defaults = schema.defaults();
    assert_eq!(non_default_settings(&schema, &defaults).iter().count(), 0);
    let kept = non_default_settings(&schema, &defaults.with(MODE_SETTING, "light"));
    assert_eq!(kept.iter().count(), 1);
    assert_eq!(kept.str(MODE_SETTING).ok(), Some("light"));
}

fn int_field(name: &str, unit: &str) -> Field {
    field(
        name,
        "Count",
        FieldKind::Int {
            default: 14,
            min: 1,
            max: 100,
            step: 1,
            unit: unit.into(),
            slider: None,
        },
    )
}

#[test]
fn format_setting_covers_every_field_kind_and_unit() {
    let bool_f = field("live", "Live", FieldKind::Bool { default: true });
    let int_u = int_field("len", "bars");
    let int_bare = int_field("n", "");
    let f64_u = field(
        "w",
        "Width",
        FieldKind::F64 {
            default: 1.5,
            min: 0.5,
            max: 5.0,
            step: 0.5,
            unit: "px".into(),
            slider: None,
        },
    );
    let choice_f = field(
        "m",
        "Mode",
        FieldKind::Choice {
            default: "dark".into(),
            options: vec![Choice {
                value: "dark".into(),
                label: "Dark".into(),
            }],
        },
    );
    let text_f = field(
        "t",
        "Title",
        FieldKind::Text {
            default: String::new(),
        },
    );
    let cases = [
        ("bool on", &bool_f, Setting::Bool(true), "On"),
        ("bool off", &bool_f, Setting::Bool(false), "Off"),
        ("int with unit", &int_u, Setting::Int(20), "20 bars"),
        ("int unitless", &int_bare, Setting::Int(4), "4"),
        ("f64 with unit", &f64_u, Setting::F64(2.5), "2.5 px"),
        (
            "choice known",
            &choice_f,
            Setting::Str("dark".into()),
            "Dark",
        ),
        ("choice fallback", &choice_f, Setting::Str("x".into()), "x"),
        ("empty text", &text_f, Setting::Str(String::new()), "None"),
        ("plain text", &text_f, Setting::Str("abc".into()), "abc"),
        ("generic int", &text_f, Setting::Int(7), "7"),
        ("generic f64", &text_f, Setting::F64(1.25), "1.25"),
    ];
    for (case, spec, value, expected) in cases {
        assert_eq!(format_setting(spec, &value), expected, "{case}");
    }
}

/// A window's size, whether the panel is Quick, and the dialog's size and navigation's width.
struct LayoutCase {
    window: (u16, u16),
    quick: bool,
    dialog: (f32, f32),
    nav: Option<f32>,
}

fn assert_layout_case(theme: &Theme, case: &LayoutCase) {
    let small = theme.length(LengthToken::SmallSpace);
    let pad = theme.length(LengthToken::MediumSpace);
    let margin = theme.length(LengthToken::LargeSpace);
    let control = theme.length(LengthToken::ControlHeight);
    let ring = theme.length(LengthToken::FocusWidth);
    let (window, (width, height)) = (case.window, case.dialog);
    let size = LogicalSize::new(window.0.into(), window.1.into());
    let layout = Layout::compute(theme, size, case.quick);
    let same = |rect: Rect, expected: [f32; 4]| {
        let found = [rect.x, rect.y, rect.width, rect.height];
        let near = found.iter().zip(expected).all(|(&a, b)| near(a, b));
        assert!(near, "{window:?}: {found:?} isn't {expected:?}");
    };
    let (x, y) = (
        (f32::from(window.0) - width) / 2.0,
        (f32::from(window.1) - height) / 2.0,
    );
    same(layout.dialog, [x, y, width, height]);
    let bar = control + 2.0 * small;
    same(layout.bar, [x, y, width, bar]);
    same(
        layout.bar_content,
        [
            x + margin,
            y + small - ring,
            width - margin - small,
            control + 2.0 * ring,
        ],
    );
    let Some(nav_w) = case.nav else {
        same(layout.body, [x, y + bar, width, height - bar]);
        assert_eq!(
            (layout.nav, layout.sidebar, layout.header),
            (None, None, None)
        );
        return;
    };
    let nav = [x, y + bar, nav_w, height - bar];
    same(layout.nav.unwrap(), nav);
    let padded = [
        nav[0] + pad,
        nav[1] + pad,
        nav_w - 2.0 * pad,
        nav[3] - 2.0 * pad,
    ];
    same(layout.sidebar.unwrap(), padded);
    // 32 px beside a page that has the room, and 16 px in a narrow window.
    let room = width - nav_w;
    let side = if room > MAX_PAGE_WIDTH { 32.0 } else { 16.0 };
    let page_w = (room - 2.0 * side).min(MAX_PAGE_WIDTH);
    let (page_x, header_y) = (x + nav_w + side, y + bar + margin);
    same(
        layout.header.unwrap(),
        [page_x, header_y - ring, page_w, control + 2.0 * ring],
    );
    let body_y = header_y + control + pad;
    same(
        layout.body,
        [page_x, body_y, page_w, y + height - pad - body_y],
    );
}

#[test]
fn the_dialog_fits_its_window_up_to_its_largest_size() {
    let theme = Theme::new(Mode::Dark);
    let cases = [
        ((1400, 900), (MAX_FULL_WIDTH, MAX_FULL_HEIGHT), 232.0),
        ((732, 600), (700.0, 568.0), 196.0),
        ((500, 400), (468.0, 368.0), 150.0),
        ((332, 300), (300.0, 268.0), 135.0),
    ];
    for (window, dialog, nav) in cases {
        let case = LayoutCase {
            window,
            quick: false,
            dialog,
            nav: Some(nav),
        };
        assert_layout_case(&theme, &case);
    }
    let quick = LayoutCase {
        window: (1400, 900),
        quick: true,
        dialog: (MAX_QUICK_WIDTH, 868.0),
        nav: None,
    };
    assert_layout_case(&theme, &quick);
}

#[test]
fn a_window_too_small_for_the_dialog_gives_no_negative_size() {
    let theme = Theme::new(Mode::Dark);
    for quick in [false, true] {
        let layout = Layout::compute(&theme, LogicalSize::new(20, 20), quick);
        let rects = [layout.sidebar, layout.nav, layout.header, Some(layout.body)];
        let rects = rects.into_iter().flatten();
        for rect in rects.chain([layout.dialog, layout.bar, layout.bar_content]) {
            assert!(rect.width >= 0.0 && rect.height >= 0.0, "{rect:?}");
        }
    }
}

/// The rectangle around everything `command` fills.
fn filled_bounds(command: &Command) -> (Paint, [f32; 4]) {
    let Command::FillTriangles { color, triangles } = command else {
        panic!("expected a surface, got {command:?}");
    };
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for point in triangles.iter().flatten() {
        bounds[0] = bounds[0].min(point.x);
        bounds[1] = bounds[1].min(point.y);
        bounds[2] = bounds[2].max(point.x);
        bounds[3] = bounds[3].max(point.y);
    }
    (*color, bounds)
}

/// Whether `command` fills `point`.
fn fills(command: &Command, point: Point) -> bool {
    let Command::FillTriangles { triangles, .. } = command else {
        return false;
    };
    triangles.iter().any(|[a, b, c]| {
        let side =
            |p: &Point, q: &Point| (q.x - p.x) * (point.y - p.y) - (q.y - p.y) * (point.x - p.x);
        let sides = [side(a, b), side(b, c), side(c, a)];
        sides.iter().all(|&side| side > 0.0) || sides.iter().all(|&side| side < 0.0)
    })
}

#[test]
fn the_dialogs_surfaces_round_only_the_dialogs_own_corners() {
    let theme = Theme::new(Mode::Dark);
    let layout = Layout::compute(&theme, LogicalSize::new(1400, 900), false);
    let commands = frame_commands(layout);
    let [
        _,
        _,
        page,
        bar,
        nav,
        lines,
        Command::Polyline { points, .. },
    ] = &commands[..]
    else {
        panic!("expected a scrim, a shadow, three surfaces, lines and an outline: {commands:?}");
    };
    let surfaces = [
        (page, ColorToken::Background, layout.dialog, [true; 4]),
        (
            bar,
            ColorToken::Chrome,
            layout.bar,
            [true, true, false, false],
        ),
        (
            nav,
            ColorToken::Surface1,
            layout.nav.unwrap(),
            [false, false, false, true],
        ),
    ];
    for (command, color, rect, rounded) in surfaces {
        let (paint, bounds) = filled_bounds(command);
        assert_eq!(paint, Paint::Token(color));
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
        for (found, expected) in bounds.into_iter().zip([rect.x, rect.y, right, bottom]) {
            assert!(near(found, expected), "{color:?}: {bounds:?}");
        }
        let inside = |x: f32, y: f32| fills(command, Point::new(x, y));
        // Just inside each corner, off the diagonal the fill's triangles meet on.
        let corners = [
            inside(rect.x + 0.4, rect.y + 0.5),
            inside(right - 0.4, rect.y + 0.5),
            inside(right - 0.4, bottom - 0.5),
            inside(rect.x + 0.4, bottom - 0.5),
        ];
        assert_eq!(corners.map(|filled| !filled), rounded, "{color:?}");
    }
    let Command::Segments { segments, .. } = lines else {
        panic!("expected lines: {lines:?}");
    };
    let nav = layout.nav.unwrap();
    let (foot, right) = (layout.bar.y + layout.bar.height, nav.x + nav.width);
    let expected = [
        [
            layout.dialog.x,
            foot,
            layout.dialog.x + layout.dialog.width,
            foot,
        ],
        [right, foot, right, layout.dialog.y + layout.dialog.height],
    ];
    assert_eq!(segments.len(), expected.len());
    for ([from, to], line) in segments.iter().zip(expected) {
        for (found, wanted) in [from.x, from.y, to.x, to.y].into_iter().zip(line) {
            assert!(near(found, wanted), "{segments:?}");
        }
    }
    assert_eq!(points.first(), points.last(), "the outline closes");

    let quick = Layout::compute(&theme, LogicalSize::new(1400, 900), true);
    assert_eq!(
        frame_commands(quick).len(),
        commands.len() - 1,
        "no navigation"
    );
}

#[test]
fn a_selected_page_is_filled_with_a_step_above_the_navigation() {
    let fx = Fixture::new("settings-nav-fill");
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let commands = ui.draw(fx.env(&theme), SIZE);
    let selected = Paint::Token(ColorToken::SelectedRow);
    let above = theme.paint(selected, 1);
    assert_ne!(above, theme.paint(selected, 0), "relative to its surface");
    let filled = commands.iter().any(|command| {
        let Command::Clip { commands, .. } = command else {
            return false;
        };
        holds_fill(commands, Paint::Color(above))
    });
    assert!(filled, "{commands:?}");
}

/// Whether `commands`, or those they clip, fill rectangles with `paint`.
fn holds_fill(commands: &[Command], paint: Paint) -> bool {
    commands.iter().any(|command| match command {
        Command::FillRects { color, .. } => *color == paint,
        Command::Clip { commands, .. } => holds_fill(commands, paint),
        _ => false,
    })
}

#[test]
fn geometry_helpers_inset_clip_and_bounds_are_exact() {
    let rect = Rect {
        x: 10.0,
        y: 20.0,
        width: 100.0,
        height: 50.0,
    };
    let shrunk = inset(rect, 8.0);
    assert!((shrunk.x - 18.0).abs() < 1e-6);
    assert!((shrunk.y - 28.0).abs() < 1e-6);
    assert!((shrunk.width - 84.0).abs() < 1e-6);
    assert!((shrunk.height - 34.0).abs() < 1e-6);
    let area = area_of(shrunk, true);
    assert!((area.width - 84.0).abs() < 1e-6 && (area.height - 34.0).abs() < 1e-6 && area.focused);
    assert!(contains(rect, Point::new(10.0, 20.0)));
    assert!(
        !contains(rect, Point::new(110.0, 20.0)),
        "right edge is exclusive"
    );
    assert!(
        !contains(rect, Point::new(10.0, 70.0)),
        "bottom edge is exclusive"
    );
    let clipped = clipped_frame(&Theme::new(Mode::Dark), 0, rect, Vec::new(), None);
    assert_eq!(clipped.len(), 1);
}

fn sample_commands(rect: Rect, p: Point) -> Vec<Command> {
    let stroke = Stroke {
        color: Paint::Token(ColorToken::Border),
        width: Length::Token(LengthToken::ThinLineWidth),
        dash: Dash::SOLID,
    };
    vec![
        Command::FillRects {
            color: Paint::Token(ColorToken::Surface1),
            rects: vec![rect],
        },
        Command::FillTriangles {
            color: Paint::Token(ColorToken::Accent),
            triangles: vec![[p, Point::new(3.0, 4.0), Point::new(5.0, 6.0)]],
        },
        Command::Segments {
            stroke,
            segments: vec![[p, Point::new(3.0, 4.0)]],
        },
        Command::Polyline {
            stroke,
            points: vec![p],
        },
        Command::StrokeRects {
            stroke,
            rects: vec![rect],
        },
        Command::Text {
            origin: p,
            content: "Hi".into(),
            size: Length::Token(LengthToken::TextMd),
            color: Paint::Token(ColorToken::Text),
            font: FontToken::Ui.into(),
            weight: WeightToken::Text.into(),
        },
        Command::Clip {
            offset: p,
            rect,
            commands: Vec::new(),
        },
    ]
}

#[test]
fn translate_commands_shifts_every_variant_accurately() {
    let rect = Rect {
        x: 1.0,
        y: 2.0,
        width: 10.0,
        height: 20.0,
    };
    let shifted = translate_commands(sample_commands(rect, Point::new(1.0, 2.0)), 10.0, 20.0);
    let moved = Point::new(11.0, 22.0);
    assert!(
        matches!(&shifted[0], Command::FillRects { rects, .. } if near(rects[0].x, 11.0) && near(rects[0].y, 22.0))
    );
    assert!(
        matches!(&shifted[1], Command::FillTriangles { triangles, .. } if triangles[0][0] == moved)
    );
    assert!(matches!(&shifted[2], Command::Segments { segments, .. } if segments[0][0] == moved));
    assert!(matches!(&shifted[3], Command::Polyline { points, .. } if points[0] == moved));
    assert!(
        matches!(&shifted[4], Command::StrokeRects { rects, .. } if near(rects[0].x, 11.0) && near(rects[0].y, 22.0))
    );
    assert!(matches!(&shifted[5], Command::Text { origin, .. } if *origin == moved));
    assert!(
        matches!(&shifted[6], Command::Clip { offset, rect: r, .. } if *offset == moved && near(r.x, 1.0))
    );
}

#[test]
fn input_cursor_text_area_and_palette_swatches_are_consistent() {
    let rect = Rect {
        x: 1.0,
        y: 2.0,
        width: 10.0,
        height: 20.0,
    };
    let area = translate_text_area(
        achart_desktop::TextArea {
            field: rect,
            caret: rect,
        },
        5.0,
        6.0,
    );
    assert!((area.field.x - 6.0).abs() < 1e-6 && (area.caret.y - 8.0).abs() < 1e-6);

    let pointer = local_input(&click(Point::new(30.0, 40.0)), 10.0, 15.0);
    assert!(matches!(pointer, Input::Pointer(e) if e.point == Point::new(20.0, 25.0)));
    let wheel = local_input(
        &Input::Wheel(WheelEvent {
            point: Point::new(30.0, 40.0),
            delta: WheelDelta::Lines { x: 0.0, y: 1.0 },
            modifiers: Modifiers::default(),
        }),
        10.0,
        15.0,
    );
    assert!(matches!(wheel, Input::Wheel(e) if e.point == Point::new(20.0, 25.0)));
    let touch = local_input(
        &Input::Touch(TouchEvent {
            finger: 1,
            phase: TouchPhase::Started,
            point: Point::new(30.0, 40.0),
        }),
        10.0,
        15.0,
    );
    assert!(matches!(touch, Input::Touch(e) if e.point == Point::new(20.0, 25.0)));

    let cursors = [
        (achart_ui::Cursor::Arrow, achart_desktop::Cursor::Arrow),
        (achart_ui::Cursor::Hand, achart_desktop::Cursor::Hand),
        (achart_ui::Cursor::Text, achart_desktop::Cursor::Text),
        (
            achart_ui::Cursor::ResizeLeftRight,
            achart_desktop::Cursor::ResizeLeftRight,
        ),
    ];
    for (ui_cursor, expected) in cursors {
        assert_eq!(to_cursor(ui_cursor), expected);
    }

    for (label, token, setting) in PALETTE_SWATCHES {
        assert_eq!(
            Paint::from_setting(setting),
            Some(Paint::Token(token)),
            "swatch {label} setting {setting:?} must parse to {token:?}"
        );
    }
}

#[test]
fn pref_undo_tracks_revision_and_removes_default_key_from_disk() {
    use achart_desktop::{OVERLAYS_SETTING, THEME_SETTING};

    let mut fx = Fixture::new("settings-pref-undo");
    let mut pref_undo = PrefUndo::new(
        PrefSnapshot {
            field: MODE_SETTING.into(),
            before: Setting::Str("system".into()),
            after: Setting::Str("dark".into()),
        },
        10,
    );
    assert!(pref_undo.applies_to(Walk::Undo, 10));
    assert!(!pref_undo.applies_to(Walk::Redo, 10));
    assert!(!pref_undo.applies_to(Walk::Undo, 11));

    write_app_setting(
        fx.preferences_mut(),
        MODE_SETTING,
        &Setting::Str("dark".into()),
    )
    .unwrap();
    let on_disk = fs::read_to_string(fx.preferences().path()).unwrap();
    assert!(on_disk.contains("mode = \"dark\""), "{on_disk}");

    assert_eq!(
        pref_undo.apply(fx.preferences_mut(), Walk::Undo).unwrap(),
        MODE_SETTING
    );
    assert!(pref_undo.applies_to(Walk::Redo, 10));
    let after_reset = fs::read_to_string(fx.preferences().path()).unwrap();
    assert!(
        !after_reset.contains("mode ="),
        "restoring default must drop mode from preferences.toml: {after_reset}"
    );

    // The first edit of a legacy theme must keep its implicit overlay while
    // replacing its implicit light mode with the explicit System choice.
    let schema = crate::SETTINGS.to_schema();
    fx.preferences_mut()
        .set_app_value(&schema, THEME_SETTING, Setting::Str("color-blind".into()))
        .unwrap();
    write_app_setting(
        fx.preferences_mut(),
        MODE_SETTING,
        &Setting::Str("system".into()),
    )
    .unwrap();
    let saved = Preferences::open(fx.preferences().path())
        .unwrap()
        .app(&schema);
    assert_eq!(
        saved.str(THEME_SETTING).unwrap(),
        crate::bundled::DEFAULT_THEME
    );
    assert_eq!(saved.str(OVERLAYS_SETTING).unwrap(), "color-blind");
    assert_eq!(saved.str(MODE_SETTING).unwrap(), "system");
}

#[test]
fn a_column_setting_names_the_columns_of_the_node_that_feeds_it() {
    let mut fx = Fixture::new("settings-input-schema");
    fx.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    fx.host.load_series_plugin(&line_wasm()).unwrap();
    let mut add = |source: &str| {
        let defaults = your_defaults(&fx.host, MOVING_AVERAGE);
        let add = AddToChart {
            plugin: MOVING_AVERAGE,
            inputs: &Settings::new().with("source", source),
            chart: fx.chart,
            pane: PaneChoice::Price,
            series: LINE,
            your_defaults: defaults.as_your_defaults(),
        };
        fx.app
            .windows
            .add_to_chart(&mut fx.host, &add)
            .unwrap()
            .node
    };
    let (first, second) = (add("close"), add("ma"));
    let graph = fx.host.graph_mut();
    let _before = graph.disconnect(second.input(0));
    graph.connect(first.output(0), second.input(0)).unwrap();
    let names = |node| {
        let schema = input_schema(&fx.host, Subject::Node(node)).unwrap();
        let names = schema.columns.iter().map(|column| column.name.as_str());
        names.collect::<Vec<_>>()
    };
    assert!(names(first).contains(&"close"));
    assert_eq!(names(second), ["time", "ma"]);
}
