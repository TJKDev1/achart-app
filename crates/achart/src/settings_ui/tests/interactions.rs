use achart_core::Setting;
use achart_desktop::{
    FormEdit, LayerTarget, MODE_SETTING, ModeSetting, MultiWindowApp, ReservedChords,
    SHELL_SETTING, Subject, TargetScope, Variant,
};
use achart_draw::Point;
use achart_draw::input::{Input, Key, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent};
use achart_draw::theme::{Mode, Theme};
use achart_host::View;

use super::super::catalog::{default_target, stack_labels};
use super::super::layout::Layout;
use super::super::search::Destination;
use super::super::views::ChromeMessage;
use super::super::{
    Action, Change, EditTarget, Page, SettingsEnv, SettingsUi, SubjectOpen, colour_field_info,
};
use super::{
    Fixture, SIZE, click, drawn_text, escape, key_press, primary, redo_key, release, send, undo_key,
};
use crate::bundled::SAMPLE_SOURCE;

#[test]
fn quick_mode_expands_to_full_and_renders_subject_and_why_views() {
    let mut fx = Fixture::new("settings-ui-quick-full");
    let stack = fx.host.settings_stack(Subject::Node(fx.sample)).unwrap();
    let target = default_target(&stack, Subject::Node(fx.sample)).unwrap();
    assert_eq!(stack_labels(&stack).len(), stack.len());
    fx.host
        .set_layer_value(&target, "interval", Some(Setting::Str("1d".into())))
        .unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);

    let mut ui = SettingsUi::open_subject(
        SubjectOpen {
            window: fx.window,
            subject: Subject::Node(fx.sample),
            target,
            view: View::Primary,
        },
        Some(fx.chart),
    );
    assert!(ui.is_quick());
    let quick_text = drawn_text(&ui.draw(env, SIZE));
    assert!(quick_text.iter().any(|t| t == "All settings"));
    assert!(quick_text.iter().any(|t| t == "Sample"));
    assert!(quick_text.iter().any(|t| t == "1 day"));

    send(&mut ui, &fx.host, vec![ChromeMessage::ExpandFull]);
    assert!(!ui.is_quick());
    let full_text = drawn_text(&ui.draw(env, SIZE));
    assert!(full_text.iter().any(|t| t == "Why this value?"));
    assert!(
        full_text.iter().any(|t| t == "Reset"),
        "active node layer exposes Reset for its edited interval"
    );
    assert!(
        !full_text.iter().any(|t| t.starts_with('●')),
        "form renders before Why is toggled on"
    );
    assert!(full_text.iter().any(|t| t == "1 day"));

    send(&mut ui, &fx.host, vec![ChromeMessage::SetWhy(true)]);
    let why_text = drawn_text(&ui.draw(env, SIZE));
    assert!(why_text.iter().any(|t| t.starts_with('●')));

    // Navigating via Open(Destination::Subject) switches back to the Full subject page.
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Open(Destination::App)],
    );
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Open(Destination::Subject(Subject::Node(
            fx.sample,
        )))],
    );
    assert!(matches!(
        ui.page(),
        Page::Subject {
            subject,
            view: View::Full,
            ..
        } if *subject == Subject::Node(fx.sample)
    ));
}

#[test]
fn changed_and_search_views_render_empty_hits_and_nearest_suggestion() {
    let mut fx = Fixture::new("settings-ui-search-changed");
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));

    send(&mut ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    assert_eq!(ui.page(), &Page::Changed);
    let changed_text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    assert!(changed_text.iter().any(|t| t == "No changed settings"));
    assert!(!changed_text.iter().any(|t| t == "Reset chart"));

    // Once a chart setting exists, Reset chart appears in the Changed header.
    let node_target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    fx.host
        .set_layer_value(&node_target, "history", Some(Setting::Int(222)))
        .unwrap();
    let populated_changed = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    assert!(populated_changed.iter().any(|t| t == "Reset chart"));

    let env = fx.env(&theme);
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("mode".into())],
    );
    let search_text = drawn_text(&ui.draw(env, SIZE));
    assert!(search_text.iter().any(|t| t.contains("Mode")));

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("theem".into())],
    );
    let nearest_text = drawn_text(&ui.draw(env, SIZE));
    assert!(nearest_text.iter().any(|t| t == "No matches"));
    assert!(nearest_text.iter().any(|t| t == "Theme"));

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::UseNearest("Theme".into())],
    );
    let theme_hits = drawn_text(&ui.draw(env, SIZE));
    assert!(theme_hits.iter().any(|t| t.contains("Theme")));
}

#[test]
fn outside_padding_and_header_pointer_events_route_accurately() {
    let fx = Fixture::new("settings-pointer-frame");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let layout = Layout::compute(&theme, SIZE, false);

    // Hovering outside the dialog must not close Settings; primary click does.
    let moved_outside = Input::Pointer(PointerEvent {
        point: Point::new(1.0, 1.0),
        action: PointerAction::Moved,
        modifiers: Modifiers::default(),
    });
    assert!(ui.input(env, &moved_outside, SIZE).actions.is_empty());
    assert_eq!(
        ui.input(env, &click(Point::new(1.0, 1.0)), SIZE).actions,
        vec![Action::Close]
    );
    let pad = ui.input(
        env,
        &click(Point::new(layout.dialog.x + 2.0, layout.dialog.y + 2.0)),
        SIZE,
    );
    assert!(pad.used && pad.actions.is_empty());

    // Header Close button emits Close.
    let close_pt = Point::new(
        layout.header.x + layout.header.width - 12.0,
        layout.header.y + layout.header.height / 2.0,
    );
    let pressed_close = ui.input(env, &click(close_pt), SIZE);
    assert!(pressed_close.used && pressed_close.redraw);
    assert_eq!(
        ui.input(env, &release(close_pt), SIZE).actions,
        vec![Action::Close]
    );
}

/// Settings with `shellx` typed over nothing committed yet: the focused Shell field of Search.
fn typing_in_shell(fx: &Fixture, theme: &Theme) -> SettingsUi {
    let env = fx.env(theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("shell".into())],
    );
    drop(ui.draw(env, SIZE));
    let body = Layout::compute(theme, SIZE, false).body;
    let point = Point::new(body.x + 60.0, body.y + 40.0);
    drop(ui.input(env, &click(point), SIZE));
    drop(ui.input(env, &release(point), SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert!(ui.text(env, &TextEvent::Commit("x".into())).redraw);
    assert!(ui.draft.is_some(), "typed, not applied");
    ui
}

fn named(key: NamedKey) -> Input {
    key_press(Key::Named(key), Key::Named(key), Modifiers::default())
}

#[test]
fn escape_drops_typed_text_and_leaving_the_field_applies_it() {
    let fx = Fixture::new("settings-draft-leave");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);

    let mut ui = typing_in_shell(&fx, &theme);
    let outcome = ui.input(env, &escape(), SIZE);
    assert!(outcome.used && outcome.redraw && outcome.actions.is_empty());
    assert!(ui.draft.is_none(), "dropped");
    assert_eq!(ui.query, "shell", "the first Escape only drops the text");
    assert!(
        ui.input(env, &named(NamedKey::Tab), SIZE)
            .actions
            .is_empty()
    );

    let layout = Layout::compute(&theme, SIZE, false);
    let side = layout.sidebar.unwrap();
    let sidebar = click(Point::new(side.x + 20.0, side.y + 40.0));
    let outside = click(Point::new(1.0, 1.0));
    for (input, closes) in [
        (named(NamedKey::Tab), false),
        (sidebar, false),
        (outside, true),
    ] {
        let mut ui = typing_in_shell(&fx, &theme);
        let actions = ui.input(env, &input, SIZE).actions;
        assert!(
            matches!(&actions[0], Action::Edit {
                target: EditTarget::App { field },
                change: Change::Set(Setting::Str(shell)),
            } if field == "shell" && shell.contains('x')),
            "{actions:?}"
        );
        assert_eq!(actions[1..], [Action::Close][..usize::from(closes)]);
        assert!(ui.draft.is_none(), "applied once");
    }

    // Text back to what is saved applies nothing.
    let mut ui = typing_in_shell(&fx, &theme);
    let target = EditTarget::App {
        field: "custom-theme".into(),
    };
    ui.draft = Some((target, " ".into()));
    assert!(
        ui.input(env, &named(NamedKey::Tab), SIZE)
            .actions
            .is_empty()
    );
}

#[test]
fn moving_the_pointer_over_the_pane_leaves_typed_text_unapplied() {
    let fx = Fixture::new("settings-draft-hover");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = typing_in_shell(&fx, &theme);
    let typed = ui.draft.clone();
    let body = Layout::compute(&theme, SIZE, false).body;
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(body.x + 60.0, body.y + 60.0),
        modifiers: Modifiers::default(),
    });
    assert_eq!(ui.input(env, &moved, SIZE).actions, []);
    assert_eq!(ui.draft, typed, "still being typed");
}

/// Types into the focused Shell field of Search, which applies only once Enter is pressed.
fn check_text_applies_on_enter(ui: &mut SettingsUi, env: SettingsEnv<'_>) {
    let edited = ui.text(env, &TextEvent::Commit("x".into()));
    assert!(edited.redraw);
    assert!(edited.actions.is_empty(), "typing applies nothing");
    let enter = key_press(
        Key::Named(NamedKey::Enter),
        Key::Named(NamedKey::Enter),
        Modifiers::default(),
    );
    let committed = ui.input(env, &enter, SIZE).actions;
    let [
        Action::Edit {
            target: EditTarget::App { field },
            change: Change::Set(Setting::Str(shell)),
        },
    ] = &committed[..]
    else {
        panic!("Enter applies the text once: {committed:?}");
    };
    assert_eq!(field, "shell");
    assert!(shell.contains('x'), "with what was typed: {shell}");
}

#[test]
fn sidebar_search_pane_and_form_route_ime_and_keys() {
    let fx = Fixture::new("settings-pointer-ime");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let layout = Layout::compute(&theme, SIZE, false);
    let side = layout.sidebar.unwrap();

    // Clicking the sidebar Search field focuses it for IME text and incremental typing/backspace.
    let side_pt = Point::new(side.x + 20.0, side.y + 40.0);
    let side_press = ui.input(env, &click(side_pt), SIZE);
    assert!(side_press.used && side_press.redraw);
    drop(ui.input(env, &release(side_pt), SIZE));
    drop(ui.draw(env, SIZE));
    assert!(
        ui.text_area().is_some(),
        "search field reports IME text_area"
    );
    assert!(ui.text(env, &TextEvent::Commit("shel".into())).redraw);
    assert!(ui.text(env, &TextEvent::Commit("lx".into())).redraw);
    let backspace = key_press(
        Key::Named(NamedKey::Backspace),
        Key::Named(NamedKey::Backspace),
        Modifiers::default(),
    );
    assert!(ui.input(env, &backspace, SIZE).used);
    assert!(
        drawn_text(&ui.draw(env, SIZE))
            .iter()
            .any(|t| t.contains("Shell")),
        "incremental text and Backspace stayed routed to sidebar search"
    );

    // Clicking a live Search text field routes keyboard and IME input to the non-form body pane.
    let view_pt = Point::new(layout.body.x + 60.0, layout.body.y + 40.0);
    drop(ui.input(env, &click(view_pt), SIZE));
    drop(ui.input(env, &release(view_pt), SIZE));
    let tab = |mods| key_press(Key::Named(NamedKey::Tab), Key::Named(NamedKey::Tab), mods);
    drop(ui.input(env, &tab(Modifiers::default()), SIZE));
    drop(ui.draw(env, SIZE));
    assert!(
        ui.text_area().is_some(),
        "search hit control reports IME text_area"
    );
    check_text_applies_on_enter(&mut ui, env);

    // Shift+Tab from the App page background reaches Shell, the last control.
    send(&mut ui, &fx.host, vec![ChromeMessage::ClearSearch]);
    drop(ui.draw(env, SIZE));
    let body_pt = Point::new(
        layout.body.x + 120.0,
        layout.body.y + layout.body.height - 20.0,
    );
    drop(ui.input(env, &click(body_pt), SIZE));
    drop(ui.input(env, &release(body_pt), SIZE));
    drop(ui.input(env, &tab(Modifiers::SHIFT), SIZE));
    drop(ui.draw(env, SIZE));
    assert!(ui.text_area().is_some(), "form field reports IME text_area");
    assert!(ui.text(env, &TextEvent::Commit("a".into())).redraw);
}

#[test]
fn escape_clears_colour_picker_then_search_then_closes_and_ignores_non_escape() {
    let fx = Fixture::new("settings-escape-chain");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    send(
        &mut ui,
        &fx.host,
        vec![
            ChromeMessage::Search("mode".into()),
            ChromeMessage::PickSearchColour {
                target: EditTarget::Plugin {
                    plugin: "chart.candles".into(),
                    field: "up".into(),
                },
            },
        ],
    );

    let space = key_press(
        Key::Character(" ".into()),
        Key::Character(" ".into()),
        Modifiers::default(),
    );
    assert!(ui.input(env, &space, SIZE).actions.is_empty());

    // 1. Escape closes colour picker; search remains active.
    assert!(ui.input(env, &escape(), SIZE).actions.is_empty());
    assert!(
        drawn_text(&ui.draw(env, SIZE))
            .iter()
            .any(|t| t == "Search")
    );

    // 2. Escape clears search query; Settings stays open.
    assert!(ui.input(env, &escape(), SIZE).actions.is_empty());
    assert!(drawn_text(&ui.draw(env, SIZE)).iter().any(|t| t == "App"));

    // 3. Escape closes Settings.
    assert_eq!(ui.input(env, &escape(), SIZE).actions, vec![Action::Close]);
}

#[test]
fn search_and_reset_chrome_messages_emit_live_actions() {
    let fx = Fixture::new("settings-search-actions");
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let candles_up = EditTarget::Plugin {
        plugin: "chart.candles".into(),
        field: "up_body".into(),
    };
    let (label, default_colour) = colour_field_info(&fx.host, &candles_up);
    assert_eq!(
        (label.as_str(), default_colour.as_str()),
        ("Up body", "{color.candle-up-body}")
    );

    let edit = send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::EditSearch {
            target: EditTarget::App {
                field: MODE_SETTING.into(),
            },
            value: Setting::Str("dark".into()),
        }],
    );
    assert_eq!(
        edit.actions,
        vec![Action::Edit {
            target: EditTarget::App {
                field: MODE_SETTING.into(),
            },
            change: Change::Set(Setting::Str("dark".into())),
        }]
    );

    let resets = send(
        &mut ui,
        &fx.host,
        vec![
            ChromeMessage::Reset(candles_up.clone()),
            ChromeMessage::ResetChart(fx.chart),
            ChromeMessage::Close,
        ],
    );
    assert_eq!(
        resets.actions,
        vec![
            Action::Edit {
                target: candles_up,
                change: Change::Reset,
            },
            Action::ResetChart(fx.chart),
            Action::Close,
        ]
    );
}

#[test]
fn form_reset_and_colour_picker_pick_emit_actions() {
    let fx = Fixture::new("settings-colour-actions");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Open(Destination::Plugin(
            "chart.candles".into(),
        ))],
    );
    let mut form_out = super::Outcome::default();
    ui.apply_form_edits(
        &fx.host,
        vec![
            FormEdit::Reset { field: "up".into() },
            FormEdit::PickColour { field: "up".into() },
        ],
        &mut form_out,
    );
    assert!(matches!(
        form_out.actions.first(),
        Some(Action::Edit {
            change: Change::Reset,
            ..
        })
    ));
    assert!(
        drawn_text(&ui.draw(env, SIZE))
            .iter()
            .any(|t| t == "Default")
    );

    let picked = send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::PickColourValue("{color.up}".into())],
    );
    let expected = EditTarget::Plugin {
        plugin: "chart.candles".into(),
        field: "up".into(),
    };
    assert_eq!(
        picked.actions,
        vec![Action::Edit {
            target: expected,
            change: Change::Set(Setting::Str("{color.up}".into())),
        }]
    );
}

#[test]
fn cancel_colour_picker_returns_to_previous_page() {
    let fx = Fixture::new("settings-colour-cancel");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    send(
        &mut ui,
        &fx.host,
        vec![
            ChromeMessage::Open(Destination::Plugin("chart.candles".into())),
            ChromeMessage::PickSearchColour {
                target: EditTarget::App {
                    field: "theme".into(),
                },
            },
            ChromeMessage::CancelColour,
        ],
    );
    assert!(
        drawn_text(&ui.draw(env, SIZE))
            .iter()
            .any(|t| t == "Candles")
    );
}

#[test]
fn reserved_chord_and_keymap_command_open_full_settings() {
    let mut fx = Fixture::new("settings-chord");
    let comma = key_press(
        Key::Character(",".into()),
        Key::Character(",".into()),
        primary(),
    );
    assert!(fx.app.input(&mut fx.host, fx.window, &comma, SIZE).unwrap());
    assert!(fx.app.settings.is_some());
    assert!(!fx.app.settings.as_ref().unwrap().is_quick());

    // Without reserved chords, the keymap command path opens Settings too.
    fx.app.settings = None;
    fx.app
        .windows
        .set_reserved_chords(ReservedChords::default());
    assert!(fx.app.input(&mut fx.host, fx.window, &comma, SIZE).unwrap());
    assert!(fx.app.settings.is_some());
}

#[test]
fn node_settings_open_closes_picker_routes_text_and_respects_trust_precedence() {
    let mut fx = Fixture::new("settings-trust-prec");
    assert!(fx.app.open_picker(&mut fx.host));
    let target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    assert!(fx.app.open_settings_node(
        &mut fx.host,
        SubjectOpen {
            window: fx.window,
            subject: Subject::Node(fx.sample),
            target,
            view: View::Primary,
        },
    ));
    assert!(fx.app.picker.is_none(), "opening Settings closes picker");
    assert!(fx.app.settings.as_ref().unwrap().is_quick());
    let drawn = drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    assert!(drawn.iter().any(|t| t == "All settings"));

    // IME text goes through AChart::settings_text (false when unfocused, true on Search).
    fx.app.open_settings_full(&mut fx.host, fx.window);
    drop(fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    assert!(
        !fx.app
            .text(&mut fx.host, fx.window, TextEvent::Commit(String::new()))
            .unwrap()
    );
    let side = Layout::compute(&fx.app.theme, SIZE, false).sidebar.unwrap();
    let search_pt = Point::new(side.x + 20.0, side.y + 40.0);
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &click(search_pt), SIZE)
            .unwrap()
    );
    drop(
        fx.app
            .input(&mut fx.host, fx.window, &release(search_pt), SIZE),
    );
    drop(fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    assert!(fx.app.text_area(&fx.host, fx.window).is_some());
    assert!(
        fx.app
            .text(&mut fx.host, fx.window, TextEvent::Commit("mode".into()))
            .unwrap()
    );

    // Trust screens always sit above Settings (docs/SETTINGS.md §1).
    fx.app.trust.open_manager(&fx.host).unwrap();
    assert!(
        !fx.app
            .text(&mut fx.host, fx.window, TextEvent::Commit("x".into()))
            .unwrap()
    );
    assert_eq!(fx.app.cursor(fx.window), achart_desktop::Cursor::Arrow);
    assert_eq!(
        fx.app.text_area(&fx.host, fx.window),
        fx.app.trust.text_area(),
        "the manager's, not the settings'"
    );
}

#[test]
fn settings_input_redraws_on_toast_expiry_alone() {
    let mut fx = Fixture::new("settings-toast-expiry");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target: EditTarget::App {
                field: MODE_SETTING.into(),
            },
            change: Change::Set(Setting::Str("light".into())),
        }],
    );
    // Drain the initial toast change flag, then bump graph revision so follow() clears the toast.
    drop(fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap());
    let _ = fx.app.toasts.take_changed();
    let node_target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    fx.host
        .set_layer_value(&node_target, "history", Some(Setting::Int(222)))
        .unwrap();
    let layout = Layout::compute(&fx.app.theme, SIZE, false);
    let pad_click = click(Point::new(layout.dialog.x + 2.0, layout.dialog.y + 2.0));
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &pad_click, SIZE)
            .unwrap(),
        "stale toast dismissal alone must request redraw"
    );
}

fn edit_app(fx: &mut Fixture, field: &str, change: Change) {
    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target: EditTarget::App {
                field: field.into(),
            },
            change,
        }],
    );
}

#[test]
fn live_app_theme_edits_show_toasts_and_support_undo_redo() {
    let mut fx = Fixture::new("settings-live-app");
    fx.app.open_settings_full(&mut fx.host, fx.window);

    assert_eq!(fx.app.theme.mode(), Mode::Dark);
    edit_app(
        &mut fx,
        MODE_SETTING,
        Change::Set(Setting::Str("light".into())),
    );
    assert_eq!(fx.app.appearance.mode, ModeSetting::Light);
    assert_eq!(fx.app.theme.mode(), Mode::Light);
    assert!(
        drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
            .iter()
            .any(|t| t == "Updated Mode")
    );

    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &undo_key(), SIZE)
            .unwrap()
    );
    assert_eq!(fx.app.theme.mode(), Mode::Dark);
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &redo_key(), SIZE)
            .unwrap()
    );
    assert_eq!(fx.app.theme.mode(), Mode::Light);

    edit_app(&mut fx, MODE_SETTING, Change::Reset);
    assert_eq!(fx.app.appearance.mode, ModeSetting::System);
    assert!(
        drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
            .iter()
            .any(|t| t == "Reset Mode")
    );

    check_theme_choices(&mut fx);
    check_overlay_order(&mut fx);
    fx.app.close_requested(&mut fx.host, fx.window).unwrap();
    assert!(fx.app.settings.is_none());
}

fn check_theme_choices(fx: &mut Fixture) {
    use super::super::appearance::app_fields;
    use achart_desktop::THEME_SETTING;
    use achart_host::settings_schema::FieldKind;

    edit_app(fx, THEME_SETTING, Change::Set(Setting::Str("stone".into())));
    let (schema, values) = app_fields(fx.preferences());
    assert_eq!(values.str(THEME_SETTING).unwrap(), "stone");
    assert_eq!(values.str("custom-theme").unwrap(), "");
    let FieldKind::Choice { options, .. } = &schema.field(THEME_SETTING).unwrap().kind else {
        panic!("expected bundled themes");
    };
    assert_eq!(options.len(), 7);

    edit_app(
        fx,
        "custom-theme",
        Change::Set(Setting::Str(" dark-ocean ".into())),
    );
    let (schema, values) = app_fields(fx.preferences());
    assert_eq!(values.str("custom-theme").unwrap(), "dark-ocean");
    assert_eq!(fx.app.appearance.theme, "dark-ocean");
    let FieldKind::Choice { options, .. } = &schema.field(THEME_SETTING).unwrap().kind else {
        panic!("expected a custom theme choice");
    };
    assert!(
        options
            .iter()
            .any(|option| option.value == "dark-ocean" && option.label == "Custom")
    );
    edit_app(fx, "custom-theme", Change::Reset);
    assert_eq!(fx.app.appearance.theme, crate::bundled::DEFAULT_THEME);
}

fn check_overlay_order(fx: &mut Fixture) {
    use super::super::appearance::app_fields;
    use achart_desktop::{MAX_OVERLAYS, OVERLAYS_SETTING};

    edit_app(
        fx,
        OVERLAYS_SETTING,
        Change::Set(Setting::Str("custom  projector".into())),
    );
    edit_app(fx, "red-up", Change::Set(Setting::Bool(true)));
    // Repeating the same selection must not append a second copy.
    edit_app(fx, "red-up", Change::Set(Setting::Bool(true)));
    let (_, values) = app_fields(fx.preferences());
    assert_eq!(
        values.str(OVERLAYS_SETTING).unwrap(),
        "custom projector red-up"
    );
    assert_eq!(values.get("red-up"), Some(&Setting::Bool(true)));
    assert_eq!(values.get("clear-signal"), Some(&Setting::Bool(false)));
    edit_app(fx, "projector", Change::Reset);
    assert_eq!(fx.app.appearance.overlays, ["custom", "red-up"]);
    // A no-op text edit must leave the last real edit available to Undo.
    edit_app(
        fx,
        OVERLAYS_SETTING,
        Change::Set(Setting::Str("custom   red-up".into())),
    );
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &undo_key(), SIZE)
            .unwrap()
    );
    assert_eq!(
        fx.app.appearance.overlays,
        ["custom", "projector", "red-up"]
    );

    let full: Vec<_> = (0..MAX_OVERLAYS).map(|i| format!("file{i}")).collect();
    edit_app(
        fx,
        OVERLAYS_SETTING,
        Change::Set(Setting::Str(full.join(" "))),
    );
    edit_app(fx, "red-up", Change::Set(Setting::Bool(true)));
    assert_eq!(fx.app.appearance.overlays, full);
}

#[test]
fn live_shell_setting_swaps_and_supports_undo() {
    let mut fx = Fixture::new("settings-live-shell");
    fx.host
        .load_plugin(&crate::test_support::shell_wasm(), &[])
        .unwrap();
    crate::shell::start(&mut fx.host, &fx.app.theme, &fx.app.keymap);
    assert_eq!(fx.host.shell(), Some(crate::bundled::SHELL_DEFAULT));
    fx.app.open_settings_full(&mut fx.host, fx.window);

    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target: EditTarget::App {
                field: SHELL_SETTING.into(),
            },
            change: Change::Set(Setting::Str(String::new())),
        }],
    );
    assert_eq!(
        fx.host.shell(),
        None,
        "clearing shell swaps to plain window"
    );
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &undo_key(), SIZE)
            .unwrap()
    );
    assert_eq!(fx.host.shell(), Some(crate::bundled::SHELL_DEFAULT));
}

/// The sample source's `history` in your defaults, as `preferences.toml` holds it.
fn saved_history(fx: &Fixture) -> Option<i64> {
    let (_, schema) = fx
        .host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .unwrap();
    fx.preferences()
        .plugin(SAMPLE_SOURCE, schema)
        .int("history")
        .ok()
}

/// Edits `field` of `target` in Settings to `value`.
fn edit(fx: &mut Fixture, target: EditTarget, value: Setting) {
    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target,
            change: Change::Set(value),
        }],
    );
}

/// Presses `key` in Settings `times` times, each of which must draw again.
fn press_times(fx: &mut Fixture, key: &Input, times: usize) {
    for _ in 0..times {
        assert!(fx.app.input(&mut fx.host, fx.window, key, SIZE).unwrap());
    }
}

fn history_field() -> EditTarget {
    EditTarget::Plugin {
        plugin: SAMPLE_SOURCE.into(),
        field: "history".into(),
    }
}

#[test]
fn live_plugin_defaults_support_undo() {
    let mut fx = Fixture::new("settings-live-plugin");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    edit(&mut fx, history_field(), Setting::Int(250));
    assert_eq!(saved_history(&fx), Some(250));
    press_times(&mut fx, &undo_key(), 1);
    assert_eq!(saved_history(&fx), Some(500));
}

#[test]
fn a_defaults_edit_undoes_with_its_file_after_a_later_edit() {
    let mut fx = Fixture::new("settings-defaults-history");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let on_disk = |fx: &Fixture| std::fs::read_to_string(fx.preferences().path()).unwrap();
    edit(&mut fx, history_field(), Setting::Int(250));
    assert!(on_disk(&fx).contains("history = 250"), "{}", on_disk(&fx));
    // Both are steps of the graph's history, and the defaults step walks the file with it
    // (engine #615), so the later edit no longer hides it from Undo.
    let live_on_this_chart = EditTarget::Layer {
        target: LayerTarget {
            plugin: SAMPLE_SOURCE.into(),
            scope: TargetScope::Node(fx.sample),
            variant: Variant::All,
        },
        field: "live".into(),
    };
    edit(&mut fx, live_on_this_chart, Setting::Bool(false));
    press_times(&mut fx, &undo_key(), 2);
    assert_eq!(saved_history(&fx), Some(500));
    assert!(!on_disk(&fx).contains("history"), "{}", on_disk(&fx));
    press_times(&mut fx, &redo_key(), 2);
    assert_eq!(saved_history(&fx), Some(250));
    assert!(on_disk(&fx).contains("history = 250"), "{}", on_disk(&fx));
    assert!(
        drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
            .iter()
            .any(|t| t == "Redone"),
        "the Undo toast follows the walk"
    );
}

/// Whether the Undo toast `label` shows.
fn toast_shows(fx: &mut Fixture, label: &str) -> bool {
    drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
        .iter()
        .any(|t| t == label)
}

/// Sets the app's mode to light, an app setting edit that Undo walks outside the graph.
fn edit_mode_to_light(fx: &mut Fixture) {
    let mode = EditTarget::App {
        field: MODE_SETTING.into(),
    };
    edit(fx, mode, Setting::Str("light".into()));
    assert_eq!(fx.app.theme.mode(), Mode::Light);
}

#[test]
fn a_default_changed_after_an_app_setting_is_the_one_undo_takes_back() {
    let mut fx = Fixture::new("settings-defaults-changed");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    edit(&mut fx, history_field(), Setting::Int(250));
    edit_mode_to_light(&mut fx);
    edit(&mut fx, history_field(), Setting::Int(500));
    assert!(toast_shows(&mut fx, "Updated Initial bars"));
    press_times(&mut fx, &undo_key(), 1);
    assert_eq!(saved_history(&fx), Some(250), "Undo took back the default");
    assert_eq!(fx.app.theme.mode(), Mode::Light, "and left the mode");
}

#[test]
fn a_default_set_to_the_value_it_holds_leaves_undo_to_the_app_setting() {
    let mut fx = Fixture::new("settings-defaults-unchanged");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    edit(&mut fx, history_field(), Setting::Int(250));
    edit_mode_to_light(&mut fx);
    assert!(toast_shows(&mut fx, "Updated Mode"));
    edit(&mut fx, history_field(), Setting::Int(250));
    assert!(toast_shows(&mut fx, "Updated Mode"), "no Undo toast");
    assert!(!toast_shows(&mut fx, "Updated Initial bars"));
    press_times(&mut fx, &undo_key(), 1);
    assert_eq!(fx.app.theme.mode(), Mode::Dark, "Undo took back the mode");
    assert_eq!(saved_history(&fx), Some(250));
}

#[test]
fn a_chart_value_set_to_the_value_it_holds_leaves_undo_to_the_app_setting() {
    let mut fx = Fixture::new("settings-layer-unchanged");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let sample = fx.sample;
    let history_on_this_chart = || EditTarget::Layer {
        target: LayerTarget {
            plugin: SAMPLE_SOURCE.into(),
            scope: TargetScope::Node(sample),
            variant: Variant::All,
        },
        field: "history".into(),
    };
    edit(&mut fx, history_on_this_chart(), Setting::Int(222));
    edit_mode_to_light(&mut fx);
    edit(&mut fx, history_on_this_chart(), Setting::Int(222));
    assert!(toast_shows(&mut fx, "Updated Mode"), "no Undo toast");
    press_times(&mut fx, &undo_key(), 1);
    assert_eq!(fx.app.theme.mode(), Mode::Dark, "Undo took back the mode");
}

#[test]
fn live_layer_edits_and_reset_update_resolved_settings() {
    let mut fx = Fixture::new("settings-live-layer");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let node_target = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target: EditTarget::Layer {
                target: node_target.clone(),
                field: "history".into(),
            },
            change: Change::Set(Setting::Int(222)),
        }],
    );
    assert_eq!(
        fx.host
            .resolve_settings(Subject::Node(fx.sample))
            .unwrap()
            .settings
            .int("history")
            .ok(),
        Some(222)
    );
    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::Edit {
            target: EditTarget::Layer {
                target: node_target,
                field: "history".into(),
            },
            change: Change::Reset,
        }],
    );
    assert_eq!(
        fx.host
            .resolve_settings(Subject::Node(fx.sample))
            .unwrap()
            .settings
            .int("history")
            .ok(),
        Some(500)
    );
}
