use achart_core::Setting;
use achart_desktop::{
    FormEdit, LayerTarget, LogicalSize, MODE_SETTING, ModeSetting, MultiWindowApp, ReservedChords,
    SHELL_SETTING, Subject, THEME_SETTING, TargetScope, Variant,
};
use achart_draw::input::{Input, Key, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent};
use achart_draw::theme::{LengthToken, Lengths, Mode, Theme};
use achart_draw::{Command, Length, Point, Rect};
use achart_host::View;
use achart_host::settings_schema::FieldKind;

use super::super::appearance::{app_fields, shown_fields};
use super::super::catalog::{ChangedIn, default_target, plugin_schema, stack_labels};
use super::super::layout::{Layout, Shape, contains};
use super::super::search::{Destination, search_fields};
use super::super::views::ChromeMessage;
use super::super::{
    Action, Change, EditTarget, Page, Region, SettingsEnv, SettingsUi, SubjectOpen,
    colour_field_info, nav_height, nav_ui, search_title,
};
use super::{
    Fixture, SIZE, click, drawn_text, escape, key_press, near, primary, redo_key, release, send,
    undo_key,
};
use crate::bundled::{MOVING_AVERAGE, SAMPLE_SOURCE, SHELL_DEFAULT};
use crate::test_support::{find_text_origin, moving_average_wasm};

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
    assert!(!quick_text.iter().any(|t| t == "Why this value?"));

    send(&mut ui, &fx.host, vec![ChromeMessage::ExpandFull]);
    assert!(!ui.is_quick());
    let full_text = drawn_text(&ui.draw(env, SIZE));
    assert!(full_text.iter().any(|t| t == "Why this value?"));
    assert!(
        full_text.iter().any(|t| t == "Reset"),
        "active node layer exposes Reset for its edited interval"
    );
    assert!(
        !full_text.iter().any(|t| t == "Set by"),
        "form renders before Why is toggled on"
    );
    assert!(full_text.iter().any(|t| t == "1 day"));

    send(&mut ui, &fx.host, vec![ChromeMessage::SetWhy(true)]);
    let why_text = drawn_text(&ui.draw(env, SIZE));
    assert!(why_text.iter().any(|t| t == "Set by"));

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
    assert!(search_text.iter().any(|t| t.contains("Light or dark")));

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("theem".into())],
    );
    let nearest_text = drawn_text(&ui.draw(env, SIZE));
    assert!(nearest_text.iter().any(|t| t == "No settings match"));
    assert!(nearest_text.iter().any(|t| t == "Search “Theme”"));

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::UseNearest("Theme".into())],
    );
    let theme_hits = drawn_text(&ui.draw(env, SIZE));
    assert!(theme_hits.iter().any(|t| t.contains("Theme")));
}

#[test]
fn changed_shows_what_its_filter_says_and_why_opens_one_row() {
    let mut fx = Fixture::new("settings-changed-filter");
    let theme = Theme::new(Mode::Dark);
    edit_app(
        &mut fx,
        MODE_SETTING,
        Change::Set(Setting::Str("dark".into())),
    );
    let node = LayerTarget {
        plugin: SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(fx.sample),
        variant: Variant::All,
    };
    fx.host
        .set_layer_value(&node, "history", Some(Setting::Int(222)))
        .unwrap();
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    send(&mut ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    let mut shown = |only| {
        send(&mut ui, &fx.host, vec![ChromeMessage::FilterChanged(only)]);
        let text = drawn_text(&ui.draw(env, SIZE));
        ["Light or dark", "222 bars"].map(|words| text.iter().any(|line| line == words))
    };
    assert_eq!(shown(None), [true, true]);
    assert_eq!(shown(Some(ChangedIn::ThisChart)), [false, true]);
    assert_eq!(shown(Some(ChangedIn::AllCharts)), [false, false]);

    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(fx.sample)));
    send(&mut ui, &fx.host, vec![ChromeMessage::SetWhy(true)]);
    let covered = |ui: &mut SettingsUi| {
        let text = drawn_text(&ui.draw(env, SIZE));
        assert!(text.iter().any(|line| line == "222 bars"));
        text.iter().any(|line| line == "500 bars")
    };
    assert!(!covered(&mut ui));
    let open = ChromeMessage::OpenWhy(Some("history".into()));
    send(&mut ui, &fx.host, vec![open]);
    assert!(covered(&mut ui), "the default it covers");
    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(fx.sample)));
    send(&mut ui, &fx.host, vec![ChromeMessage::SetWhy(true)]);
    assert!(!covered(&mut ui), "closed on a page opened afresh");
}

#[test]
fn outside_padding_and_header_pointer_events_route_accurately() {
    let fx = Fixture::new("settings-pointer-frame");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let layout = Layout::compute(&theme, SIZE, Shape::Full);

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

    // The bar's Close button emits Close.
    let bar = layout.bar_content;
    let close_pt = Point::new(bar.x + bar.width - 12.0, bar.y + bar.height / 2.0);
    let pressed_close = ui.input(env, &click(close_pt), SIZE);
    assert!(pressed_close.used && pressed_close.redraw);
    assert_eq!(
        ui.input(env, &release(close_pt), SIZE).actions,
        vec![Action::Close]
    );
}

/// Whether `commands`, or those they clip, stroke in the focus ring's width, in pixels as a
/// region's commands are once drawn.
pub(super) fn draws_ring(theme: &Theme, commands: &[Command]) -> bool {
    let ring = Length::Pixels(theme.length(LengthToken::FocusWidth));
    commands.iter().any(|command| {
        if let Command::Clip { commands, .. } = command {
            return draws_ring(theme, commands);
        }
        matches!(
            command,
            Command::StrokeRects { stroke, .. } | Command::Polyline { stroke, .. }
                if stroke.width == ring
        )
    })
}

#[test]
fn a_page_shows_its_focus_ring_for_keys_and_not_for_presses() {
    let fx = Fixture::new("settings-nav-ring");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let side = Layout::compute(&theme, SIZE, Shape::Full).sidebar.unwrap();
    let page = Point::new(side.x + 20.0, side.y + 50.0);
    drop(ui.input(env, &click(page), SIZE));
    drop(ui.input(env, &release(page), SIZE));
    assert_eq!(ui.page(), &Page::Changed);
    assert!(!draws_ring(&theme, &ui.draw(env, SIZE)));

    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)), "the next group's");
    drop(ui.input(env, &named(NamedKey::ArrowDown), SIZE));
    assert_eq!(ui.page(), &Page::App, "a key opens it");

    // The search field has a caret to show, however it got the focus.
    let search = Point::new(side.x + 20.0, side.y + 14.0);
    drop(ui.input(env, &click(search), SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)));
}

#[test]
fn a_page_title_sits_at_one_height_with_and_without_controls_beside_it() {
    let fx = Fixture::new("settings-title-height");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let header = Layout::compute(&theme, SIZE, Shape::Full).header;
    let mut title_y = |destination, title: &str| {
        ui.open_destination(&fx.host, destination);
        let commands = ui.draw(env, SIZE);
        let clip = commands.iter().find_map(|command| {
            let Command::Clip {
                offset, commands, ..
            } = command
            else {
                return None;
            };
            let is_header =
                near(offset.x, header.x) && drawn_text(commands).contains(&title.into());
            is_header.then_some((offset.y, commands))
        });
        let (top, commands) = clip.expect("the header");
        let origin = commands.iter().find_map(|command| {
            let Command::Text { origin, .. } = command else {
                return None;
            };
            Some(origin.y)
        });
        top + origin.unwrap()
    };
    let alone = title_y(Destination::App, "Appearance");
    let beside = title_y(Destination::Subject(Subject::Node(fx.sample)), "Sample");
    assert!((alone - beside).abs() < 1.0, "{alone} and {beside}");
}

/// Opens the Theme menu in a window of `size`, and returns where its last row is.
fn last_theme_row(ui: &mut SettingsUi, env: SettingsEnv<'_>, size: LogicalSize<u32>) -> Point {
    drop(ui.draw(env, size));
    let pane = Layout::compute(env.theme, size, Shape::Full).pane;
    let theme = Point::new(pane.x + 140.0, pane.y + 60.0);
    drop(ui.input(env, &click(theme), size));
    drop(ui.input(env, &release(theme), size));
    drop(ui.draw(env, size));
    let menu = ui.popover.expect("the Theme menu");
    Point::new(menu.x + 10.0, menu.y + menu.height - 5.0)
}

#[test]
fn a_menu_that_reaches_past_the_dialog_still_takes_the_press() {
    let fx = Fixture::new("settings-menu-overflow");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let size = LogicalSize::new(640, 300);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let last = last_theme_row(&mut ui, env, size);
    let layout = Layout::compute(&theme, size, Shape::Full);
    assert!(
        !contains(layout.pane, last),
        "{last:?} in {:?}",
        layout.pane
    );
    assert_eq!(ui.region_at(env, last), Region::ViewBody(layout.pane));
    let picked = Action::Edit {
        target: EditTarget::App {
            field: THEME_SETTING.into(),
        },
        change: Change::Set(Setting::Str("terminal".into())),
    };
    assert_eq!(ui.input(env, &click(last), size).actions, [picked]);
    drop(ui.draw(env, size));
    assert_eq!(ui.popover, None, "closed");
}

#[test]
fn only_a_chart_objects_page_offers_why() {
    let fx = Fixture::new("settings-why-offered");
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let mut offers = |destination| {
        ui.open_destination(&fx.host, destination);
        let text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
        text.iter().any(|line| line == "Why this value?")
    };
    assert!(offers(Destination::Subject(Subject::Node(fx.sample))));
    assert!(!offers(Destination::Plugin(SAMPLE_SOURCE.into())));
    assert!(!offers(Destination::App));
}

#[test]
fn the_quick_panels_colour_picker_names_the_colour() {
    let fx = Fixture::new("settings-quick-colour");
    let theme = Theme::new(Mode::Dark);
    let subject = Subject::Node(fx.sample);
    let stack = fx.host.settings_stack(subject).unwrap();
    let open = SubjectOpen {
        window: fx.window,
        subject,
        target: default_target(&stack, subject).unwrap(),
        view: View::Primary,
    };
    let mut ui = SettingsUi::open_subject(open, Some(fx.chart));
    let target = EditTarget::Plugin {
        plugin: "chart.candles".into(),
        field: "up_body".into(),
    };
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::PickSearchColour { target }],
    );
    let text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    assert!(text.iter().any(|line| line == "Up body"), "{text:?}");
}

#[test]
fn a_shell_installed_while_settings_is_open_becomes_a_choice() {
    let mut fx = Fixture::new("settings-new-shell");
    fx.app.open_settings_full(&mut fx.host, fx.window);
    let before = fx.app.app_choices.clone();
    let shell = crate::test_support::shell_wasm();
    fx.host.load_plugin(&shell, &[]).unwrap();
    fx.app.rebuild_keymap(&mut fx.host);
    assert_ne!(fx.app.app_choices, before);
}

/// How many times the preferences file sets the candles' rising body to orange, for every chart
/// or in a rule.
fn saved_bodies(fx: &Fixture) -> usize {
    let text = std::fs::read_to_string(fx.preferences().path()).unwrap_or_default();
    text.matches("up_body = \"#ff8800\"").count()
}

#[test]
fn your_defaults_and_rules_reset_in_the_preferences_too() {
    let mut fx = Fixture::new("settings-defaults-file");
    fx.host.set_chart_symbol(fx.chart, "BTC".into()).unwrap();
    let btc = Variant::Symbol("BTC".into());
    let edit_body = |fx: &mut Fixture, variant: &Variant, change| {
        let target = EditTarget::Layer {
            target: LayerTarget {
                plugin: "chart.candles".into(),
                scope: TargetScope::Defaults,
                variant: variant.clone(),
            },
            field: "up_body".into(),
        };
        let window = fx.window;
        let edit = Action::Edit { target, change };
        fx.app
            .apply_settings_actions(&mut fx.host, window, vec![edit]);
    };
    for (before, variant) in [&Variant::All, &btc].into_iter().enumerate() {
        let orange = Change::Set(Setting::Str("#ff8800".into()));
        edit_body(&mut fx, variant, orange.clone());
        assert_eq!(saved_bodies(&fx), before + 1);
        edit_body(&mut fx, variant, Change::Reset);
        assert_eq!(saved_bodies(&fx), before);
        edit_body(&mut fx, variant, orange);
    }
    let reset = vec![Action::ResetChart(fx.chart)];
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, reset);
    assert_eq!(
        saved_bodies(&fx),
        1,
        "the rule went, and your default stays"
    );
    let everywhere = plugin_schema(&fx.host, "chart.candles").unwrap();
    let values = fx.preferences().plugin("chart.candles", everywhere);
    assert_eq!(values.str("up_body").unwrap(), "#ff8800");
}

#[test]
fn a_press_in_a_form_goes_to_the_form() {
    let fx = Fixture::new("settings-form-region");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let layout = Layout::compute(&theme, SIZE, Shape::Full);
    let inside = Point::new(layout.pane.x + 5.0, layout.pane.y + 5.0);
    let beside = Point::new(layout.form.x - 5.0, layout.form.y + 5.0);
    assert_eq!(ui.region_at(env, inside), Region::ViewBody(layout.pane));
    ui.open_destination(
        &fx.host,
        Destination::Plugin(crate::bundled::CANDLES.into()),
    );
    assert_eq!(ui.region_at(env, inside), Region::Scopes(layout.scopes));
    let inside = Point::new(layout.form.x + 5.0, layout.form.y + 5.0);
    assert_eq!(ui.region_at(env, inside), Region::FormBody);
    assert_eq!(ui.region_at(env, beside), Region::FormBody, "nobody else's");
    let outside = Point::new(1.0, 1.0);
    assert_eq!(ui.region_at(env, outside), Region::DialogPadding);
}

#[test]
fn a_colour_picked_from_search_is_titled_by_its_setting() {
    let fx = Fixture::new("settings-colour-title");
    let theme = Theme::new(Mode::Dark);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(fx.sample)));
    let target = EditTarget::Plugin {
        plugin: "chart.candles".into(),
        field: "up_body".into(),
    };
    let messages = vec![
        ChromeMessage::Search("up body".into()),
        ChromeMessage::PickSearchColour { target },
    ];
    send(&mut ui, &fx.host, messages);
    let text = drawn_text(&ui.draw(fx.env(&theme), SIZE));
    assert_eq!(text.iter().filter(|line| *line == "Up body").count(), 1);
    assert!(
        text.iter().all(|line| line != "Why this value?"),
        "{text:?}"
    );
}

#[test]
fn the_ring_stays_while_the_pointer_moves_and_goes_on_a_press() {
    let fx = Fixture::new("settings-ring-pointer");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    drop(ui.draw(env, SIZE));
    let side = Layout::compute(&theme, SIZE, Shape::Full).sidebar.unwrap();
    let page = Point::new(side.x + 20.0, side.y + 50.0);
    drop(ui.input(env, &click(page), SIZE));
    drop(ui.input(env, &named(NamedKey::ArrowDown), SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)));
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: page,
        modifiers: Modifiers::default(),
    });
    drop(ui.input(env, &moved, SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)));
    drop(ui.input(env, &click(page), SIZE));
    assert!(!draws_ring(&theme, &ui.draw(env, SIZE)));
}

#[test]
fn the_navigation_marks_only_the_page_on_show_and_counts_changes() {
    let mut fx = Fixture::new("settings-nav-active");
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let theme = Theme::new(Mode::Dark);
    let active = |ui: &SettingsUi, fx: &Fixture| {
        let sections = ui.nav_sections(fx.env(&theme));
        let items = sections.into_iter().flat_map(|section| section.items);
        items
            .filter(|item| item.active)
            .map(|item| item.message)
            .collect::<Vec<_>>()
    };
    let subject = Destination::Subject(Subject::Node(fx.sample));
    let sample = Destination::Plugin(SAMPLE_SOURCE.into());
    let candles = Destination::Plugin("chart.candles".into());
    let pages = [
        (Destination::App, Destination::App),
        (subject, sample),
        (candles.clone(), candles),
    ];
    for (page, entry) in pages {
        ui.open_destination(&fx.host, page);
        assert_eq!(active(&ui, &fx), [ChromeMessage::Open(entry)]);
    }
    send(&mut ui, &fx.host, vec![ChromeMessage::Search("up".into())]);
    assert_eq!(active(&ui, &fx), [], "a search is on no page");
    send(&mut ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    assert_eq!(active(&ui, &fx), [ChromeMessage::SelectChanged]);

    let count = |fx: &Fixture| ui.nav_sections(fx.env(&theme))[0].items[0].count;
    assert_eq!(count(&fx), None);
    edit_app(
        &mut fx,
        MODE_SETTING,
        Change::Set(Setting::Str("dark".into())),
    );
    assert_eq!(count(&fx), Some(1));
}

#[test]
fn a_search_counts_its_results_on_each_page() {
    let mut fx = Fixture::new("settings-nav-results");
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let theme = Theme::new(Mode::Dark);
    edit_app(
        &mut fx,
        MODE_SETTING,
        Change::Set(Setting::Str("dark".into())),
    );
    let counts = |ui: &SettingsUi| {
        let sections = ui.nav_sections(fx.env(&theme));
        let items = sections.into_iter().flat_map(|section| section.items);
        items
            .filter_map(|item| Some((item.label, item.count?)))
            .collect::<Vec<_>>()
    };
    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("candles".into())],
    );
    let found = search_fields(fx.env(&theme), Some(fx.chart), "candles").hits;
    // The chart's candles share the plugin's page. Changed has no number of its own here.
    let on_candles = found
        .iter()
        .filter(|hit| hit.page_name == "Candles")
        .count();
    assert!(counts(&ui).contains(&("Candles".to_owned(), on_candles)));
    let total: usize = counts(&ui).iter().map(|(_, count)| count).sum();
    assert_eq!(total, found.len(), "every result is on a page");

    send(
        &mut ui,
        &fx.host,
        vec![ChromeMessage::Search("zzzz".into())],
    );
    assert_eq!(counts(&ui), []);
}

#[test]
fn a_search_keeps_each_pages_results_together() {
    let fx = Fixture::new("settings-results-by-page");
    let theme = Theme::new(Mode::Dark);
    // "Up body" is a better match than "Down border", on the chart's page and the plugin's.
    for query in ["up", "body", "colour", "o"] {
        let found = search_fields(fx.env(&theme), Some(fx.chart), query).hits;
        let mut pages: Vec<_> = found.iter().map(|hit| &hit.destination).collect();
        pages.dedup();
        let distinct: std::collections::BTreeSet<_> = pages.iter().collect();
        assert!(distinct.len() > 1, "{query}");
        assert_eq!(pages.len(), distinct.len(), "{query}");
    }
}

#[test]
fn the_title_of_a_search_is_the_query_and_a_long_one_is_cut() {
    assert_eq!(search_title(" up "), "\u{201c}up\u{201d}");
    let fits = "é".repeat(32);
    assert_eq!(search_title(&fits), format!("\u{201c}{fits}\u{201d}"));
    let long = "é".repeat(33);
    assert_eq!(
        search_title(&long),
        format!("\u{201c}{fits}\u{2026}\u{201d}")
    );
}

#[test]
fn a_press_on_clear_ends_the_search() {
    let fx = Fixture::new("settings-clear-search");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    send(&mut ui, &fx.host, vec![ChromeMessage::Search("up".into())]);
    let at = find_text_origin(&ui.draw(env, SIZE), "Clear").unwrap();
    drop(ui.input(env, &click(at), SIZE));
    assert!(ui.input(env, &release(at), SIZE).redraw);
    let text = drawn_text(&ui.draw(env, SIZE));
    assert!(!text.contains(&"Clear".to_owned()), "{text:?}");
}

#[test]
fn navigation_rows_are_a_control_tall_and_fill_what_the_search_field_leaves() {
    let side = Rect {
        x: 0.0,
        y: 0.0,
        width: 216.0,
        height: 500.0,
    };
    let mut lengths = Lengths::base();
    // 500, less a 28 px field, an 8 px gap and two 2 px rings.
    assert!(near(nav_height(side, &lengths), 460.0));
    // A line of 1.5 times 30, with 4 px above and below, is taller than a control.
    lengths.set_length(LengthToken::TextMd, 30.0);
    assert!(near(nav_height(side, &lengths), 435.0));
    // Two rings of 3 px take 2 px more.
    lengths.set_length(LengthToken::FocusWidth, 3.0);
    assert!(near(nav_height(side, &lengths), 433.0));
    let short = Rect {
        height: 20.0,
        ..side
    };
    assert!(near(nav_height(short, &lengths), 0.0));
    assert_eq!(
        nav_ui().roles().row_height,
        Some(LengthToken::ControlHeight)
    );
}

/// A fixture with moving averages, whose Source is typed while no chart says which columns it has.
fn typing_fixture(name: &str) -> Fixture {
    let mut fx = Fixture::new(name);
    fx.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    fx
}

/// Settings with `x` typed into the Source field of Search, and not applied yet.
fn typing_in_source(fx: &Fixture, theme: &Theme) -> SettingsUi {
    let env = fx.env(theme);
    let mut ui = SettingsUi::open_full(fx.window, None);
    let query = ChromeMessage::Search("source".into());
    send(&mut ui, &fx.host, vec![query]);
    drop(ui.draw(env, SIZE));
    let body = Layout::compute(theme, SIZE, Shape::Full).pane;
    let point = Point::new(body.x + 60.0, body.y + 40.0);
    drop(ui.input(env, &click(point), SIZE));
    drop(ui.input(env, &release(point), SIZE));
    // Past the button that opens the setting's page.
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert!(ui.text(env, &TextEvent::Commit("x".into())).redraw);
    assert!(ui.draft.is_some(), "typed, not applied");
    ui
}

/// Whether `action` sets the averages' Source to a text with the typed `x`.
fn sets_source(action: &Action) -> bool {
    matches!(action, Action::Edit {
        target: EditTarget::Plugin { plugin, field },
        change: Change::Set(Setting::Str(source)),
    } if plugin == MOVING_AVERAGE && field == "source" && source.contains('x'))
}

pub(super) fn named(key: NamedKey) -> Input {
    key_press(Key::Named(key), Key::Named(key), Modifiers::default())
}

#[test]
fn escape_drops_typed_text_and_leaving_the_field_applies_it() {
    let fx = typing_fixture("settings-draft-leave");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);

    let mut ui = typing_in_source(&fx, &theme);
    let outcome = ui.input(env, &escape(), SIZE);
    assert!(outcome.used && outcome.redraw && outcome.actions.is_empty());
    assert!(ui.draft.is_none(), "dropped");
    assert_eq!(ui.query, "source", "the first Escape only drops the text");
    assert!(
        ui.input(env, &named(NamedKey::Tab), SIZE)
            .actions
            .is_empty()
    );

    let layout = Layout::compute(&theme, SIZE, Shape::Full);
    let side = layout.sidebar.unwrap();
    let search = click(Point::new(side.x + 20.0, side.y + 14.0));
    // The first page under the search field, which opens on the press.
    let page = click(Point::new(side.x + 20.0, side.y + 50.0));
    let outside = click(Point::new(1.0, 1.0));
    for (input, closes) in [
        (named(NamedKey::Tab), false),
        (search, false),
        (page, false),
        (outside, true),
    ] {
        let mut ui = typing_in_source(&fx, &theme);
        let actions = ui.input(env, &input, SIZE).actions;
        assert!(sets_source(&actions[0]), "{actions:?}");
        assert_eq!(actions[1..], [Action::Close][..usize::from(closes)]);
        assert!(ui.draft.is_none(), "applied once");
    }
}

#[test]
fn moving_the_pointer_over_the_pane_leaves_typed_text_unapplied() {
    let fx = typing_fixture("settings-draft-hover");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = typing_in_source(&fx, &theme);
    let typed = ui.draft.clone();
    let body = Layout::compute(&theme, SIZE, Shape::Full).pane;
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(body.x + 60.0, body.y + 60.0),
        modifiers: Modifiers::default(),
    });
    assert_eq!(ui.input(env, &moved, SIZE).actions, []);
    assert_eq!(ui.draft, typed, "still being typed");
}

/// Types into the focused Source field of Search, which applies only once Enter is pressed.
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
    assert_eq!(committed.len(), 1, "applied once: {committed:?}");
    assert!(sets_source(&committed[0]), "{committed:?}");
}

#[test]
fn sidebar_search_pane_and_form_route_ime_and_keys() {
    let fx = typing_fixture("settings-pointer-ime");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, None);
    drop(ui.draw(env, SIZE));
    let layout = Layout::compute(&theme, SIZE, Shape::Full);
    let side = layout.sidebar.unwrap();

    // Clicking the sidebar Search field focuses it for IME text and incremental typing/backspace.
    let side_pt = Point::new(side.x + 20.0, side.y + 14.0);
    let side_press = ui.input(env, &click(side_pt), SIZE);
    assert!(side_press.used && side_press.redraw);
    drop(ui.input(env, &release(side_pt), SIZE));
    drop(ui.draw(env, SIZE));
    assert!(
        ui.text_area().is_some(),
        "search field reports IME text_area"
    );
    assert!(ui.text(env, &TextEvent::Commit("sour".into())).redraw);
    assert!(ui.text(env, &TextEvent::Commit("cex".into())).redraw);
    assert!(ui.input(env, &named(NamedKey::Backspace), SIZE).used);
    assert!(
        drawn_text(&ui.draw(env, SIZE))
            .iter()
            .any(|t| t.contains("Source")),
        "incremental text and Backspace stayed routed to sidebar search"
    );

    // Clicking a live Search text field routes keyboard and IME input to the non-form body pane.
    let view_pt = Point::new(layout.pane.x + 60.0, layout.pane.y + 40.0);
    drop(ui.input(env, &click(view_pt), SIZE));
    drop(ui.input(env, &release(view_pt), SIZE));
    let tab = |mods| key_press(Key::Named(NamedKey::Tab), Key::Named(NamedKey::Tab), mods);
    // Past the button that opens the setting's page.
    drop(ui.input(env, &tab(Modifiers::default()), SIZE));
    drop(ui.input(env, &tab(Modifiers::default()), SIZE));
    drop(ui.draw(env, SIZE));
    assert!(
        ui.text_area().is_some(),
        "search hit control reports IME text_area"
    );
    check_text_applies_on_enter(&mut ui, env);

    // Shift+Tab from the Appearance page's background reaches Confirm removals, the last control,
    // and then Projector.
    send(&mut ui, &fx.host, vec![ChromeMessage::ClearSearch]);
    drop(ui.draw(env, SIZE));
    let body_pt = Point::new(
        layout.pane.x + 120.0,
        layout.pane.y + layout.pane.height - 20.0,
    );
    drop(ui.input(env, &click(body_pt), SIZE));
    drop(ui.input(env, &release(body_pt), SIZE));
    drop(ui.input(env, &tab(Modifiers::SHIFT), SIZE));
    drop(ui.input(env, &tab(Modifiers::SHIFT), SIZE));
    let toggled = Action::Edit {
        target: EditTarget::App {
            field: "projector".into(),
        },
        change: Change::Set(Setting::Bool(true)),
    };
    assert_eq!(
        ui.input(env, &named(NamedKey::Space), SIZE).actions,
        [toggled]
    );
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
            .any(|t| t == "“mode”")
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
        vec![ChromeMessage::set(
            EditTarget::App {
                field: MODE_SETTING.into(),
            },
            Setting::Str("dark".into()),
        )],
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
            ChromeMessage::reset(candles_up.clone()),
            ChromeMessage::Act(Action::ResetChart(fx.chart)),
            ChromeMessage::Act(Action::Close),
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
    let side = Layout::compute(&fx.app.theme, SIZE, Shape::Full)
        .sidebar
        .unwrap();
    let search_pt = Point::new(side.x + 20.0, side.y + 14.0);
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
    let layout = Layout::compute(&fx.app.theme, SIZE, Shape::Full);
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
            .any(|t| t == "Light mode")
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
    edit_app(&mut fx, "red-up", Change::Set(Setting::Bool(true)));
    assert!(toast_shows(&mut fx, "Red up on"));
    edit_app(&mut fx, "red-up", Change::Reset);
    edit_app(
        &mut fx,
        MODE_SETTING,
        Change::Set(Setting::Str("light".into())),
    );
    edit_app(&mut fx, MODE_SETTING, Change::Reset);
    assert!(
        drawn_text(&fx.app.draw(&mut fx.host, fx.window, SIZE).unwrap())
            .iter()
            .any(|t| t == "Reset Light or dark")
    );

    check_theme_choices(&mut fx);
    check_overlay_order(&mut fx);
    fx.app.close_requested(&mut fx.host, fx.window).unwrap();
    assert!(fx.app.settings.is_none());
}

fn check_theme_choices(fx: &mut Fixture) {
    edit_app(fx, THEME_SETTING, Change::Set(Setting::Str("stone".into())));
    assert_eq!(theme_names(fx).len(), 7, "the bundled themes");

    // A theme whose file is gone stays the choice it is.
    let gone = Change::Set(Setting::Str("dark-ocean".into()));
    edit_app(fx, THEME_SETTING, gone);
    assert_eq!(fx.app.appearance.theme, "dark-ocean");
    assert_eq!(theme_names(fx).last().unwrap(), "Dark ocean");
    edit_app(fx, THEME_SETTING, Change::Reset);
    assert_eq!(fx.app.appearance.theme, crate::bundled::DEFAULT_THEME);

    // The user's own files are choices once Settings opens, less the overlays and broken files.
    let folder = fx.app.theme_files.themes.clone();
    std::fs::create_dir_all(&folder).unwrap();
    let files = [
        ("my-paper", "version = 1\nbase = \"default\"\n"),
        ("quiet-grid", "version = 1\n"),
        ("broken", "version = "),
    ];
    for (name, text) in files {
        std::fs::write(folder.join(name).with_extension("toml"), text).unwrap();
    }
    fx.app.open_settings_full(&mut fx.host, fx.window);
    assert_eq!(theme_names(fx)[7..], ["My paper"]);
}

/// The names the Theme setting offers.
fn theme_names(fx: &Fixture) -> Vec<String> {
    let (schema, _) = app_fields(fx.preferences(), &fx.app.app_choices);
    let FieldKind::Choice { options, .. } = &schema.field(THEME_SETTING).unwrap().kind else {
        panic!("expected a choice of themes");
    };
    options.iter().map(|option| option.label.clone()).collect()
}

fn check_overlay_order(fx: &mut Fixture) {
    use achart_desktop::{MAX_OVERLAYS, OVERLAYS_SETTING};

    edit_app(
        fx,
        OVERLAYS_SETTING,
        Change::Set(Setting::Str("custom  projector".into())),
    );
    edit_app(fx, "red-up", Change::Set(Setting::Bool(true)));
    // Repeating the same selection must not append a second copy.
    edit_app(fx, "red-up", Change::Set(Setting::Bool(true)));
    let (_, values) = app_fields(fx.preferences(), &fx.app.app_choices);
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
    assert_eq!(fx.host.shell(), Some(SHELL_DEFAULT));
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
    let (schema, values) = app_fields(fx.preferences(), &fx.app.app_choices);
    let schema = shown_fields(schema, &values);
    let FieldKind::Choice { options, .. } = &schema.field(SHELL_SETTING).unwrap().kind else {
        panic!("expected a choice of shells");
    };
    let names: Vec<_> = options.iter().map(|option| option.label.as_str()).collect();
    assert_eq!(names, ["Workstation", "None"]);
    assert!(
        fx.app
            .input(&mut fx.host, fx.window, &undo_key(), SIZE)
            .unwrap()
    );
    assert_eq!(fx.host.shell(), Some(SHELL_DEFAULT));
    let (schema, values) = app_fields(fx.preferences(), &fx.app.app_choices);
    assert!(schema.field(SHELL_SETTING).is_some(), "the palette has it");
    let shown = shown_fields(schema, &values);
    assert!(
        shown.field(SHELL_SETTING).is_none(),
        "with nothing to choose"
    );
    assert!(shown.field(achart_desktop::OVERLAYS_SETTING).is_none());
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
    assert!(toast_shows(&mut fx, "Initial bars 500 bars"));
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
    assert!(toast_shows(&mut fx, "Light mode"));
    edit(&mut fx, history_field(), Setting::Int(250));
    assert!(toast_shows(&mut fx, "Light mode"), "no Undo toast");
    assert!(!toast_shows(&mut fx, "Initial bars 250 bars"));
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
    assert!(toast_shows(&mut fx, "Light mode"), "no Undo toast");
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
