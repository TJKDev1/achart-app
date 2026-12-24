//! Tests of what presses and keys do on a plugin's page: in the row that says whose values it
//! changes, in the lists over its form, and where the focus goes.

use achart_desktop::{LogicalSize, Subject, Variant, WindowKey};
use achart_draw::input::{Input, NamedKey, PointerAction, PointerEvent, TextEvent};
use achart_draw::theme::{ColorToken, LengthToken, Lengths, Mode, Theme, ThemeFile};
use achart_draw::{Command, Paint, Point, Rect};
use achart_host::View;

use super::super::layout::{Layout, Shape, contains, filled};
use super::super::pages::views;
use super::super::search::Destination;
use super::super::views::{ChromeMessage, SCOPE_MENU};
use super::super::{Action, Focus, Page, Region, SettingsEnv, SettingsUi, SubjectOpen, in_window};
use super::interactions::{draws_ring, named};
use super::pages::{candles, defaults_of, own_page, page_of, with_average};
use super::{
    Fixture, SIZE, add_average, click, drawn_text, escape, near, plugin_defaults, release, send,
};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::test_support::{CATALOG_ID, catalog_wasm, find_text_origin};

/// The middle of the option `label` of the row of scopes that `ui` drew last.
fn scope_option(ui: &mut SettingsUi, env: SettingsEnv<'_>, label: &str) -> Point {
    let commands = ui.draw(env, SIZE);
    let scopes = Layout::compute(env.theme, SIZE, Shape::Full).scopes;
    let origin = find_text_origin(&commands, label).expect("the option");
    assert!(origin.y > scopes.y && origin.y < scopes.y + scopes.height);
    Point::new(origin.x + 4.0, origin.y - 4.0)
}

/// The middle of the button that opens the menu of rules, a chevron alone until one is chosen.
fn rules_button(ui: &mut SettingsUi, env: SettingsEnv<'_>, size: LogicalSize<u32>) -> Point {
    drop(ui.draw(env, size));
    let lengths = Lengths::from_theme(env.theme);
    let row = ui.build_scopes(env, &lengths).expect("the row of scopes");
    let measure = env.host.measurer();
    let button = ui.scopes_ui.rect_of(&row, SCOPE_MENU, &lengths, measure);
    let button = in_window(button.expect("the menu"), ui.layout.scopes);
    Point::new(
        button.x + button.width / 2.0,
        button.y + button.height / 2.0,
    )
}

#[test]
fn the_row_of_scopes_takes_presses_then_arrow_keys() {
    let (fx, ..) = with_average("pages-scopes-input");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let here = scope_option(&mut ui, env, "This chart");
    drop(ui.input(env, &click(here), SIZE));
    drop(ui.input(env, &release(here), SIZE));
    let candles = candles(&fx);
    assert_eq!(ui.page(), &own_page(&fx, candles));
    drop(ui.draw(env, SIZE));
    drop(ui.input(env, &named(NamedKey::ArrowRight), SIZE));
    assert_eq!(ui.page(), &Page::Plugin(CANDLES.into()));

    // The menu of rules opens over the form and takes the press there.
    let menu = rules_button(&mut ui, env, SIZE);
    drop(ui.input(env, &click(menu), SIZE));
    drop(ui.input(env, &release(menu), SIZE));
    let commands = ui.draw(env, SIZE);
    let last = drawn_text(&commands).pop();
    assert_eq!(
        last.as_deref(),
        Some("BTC 1h charts"),
        "after the form under it"
    );
    let rule = find_text_origin(&commands, "BTC charts").expect("the rule");
    let rule = Point::new(rule.x + 4.0, rule.y - 4.0);
    drop(ui.input(env, &click(rule), SIZE));
    drop(ui.input(env, &release(rule), SIZE));
    let btc = defaults_of(CANDLES, Variant::Symbol("BTC".into()));
    assert_eq!(ui.page(), &page_of(candles, btc));
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.scopes_list, None, "closed");
}

#[test]
fn arrow_keys_go_through_every_scope_in_order() {
    let (fx, ..) = with_average("pages-scopes-keys");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let candles = candles(&fx);
    let rule = |variant| page_of(candles, defaults_of(CANDLES, variant));
    let both = Variant::Both {
        symbol: "BTC".into(),
        timeframe: "1h".into(),
    };
    let rules = [
        (rule(Variant::Timeframe("1h".into())), "1h charts"),
        (rule(Variant::Symbol("BTC".into())), "BTC charts"),
        (rule(both), "BTC 1h charts"),
    ];
    let press = |ui: &mut SettingsUi, key| {
        drop(ui.draw(env, SIZE));
        drop(ui.input(env, &named(key), SIZE));
    };
    for (down, (chosen, label)) in rules.iter().enumerate() {
        let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
        press_text(&mut ui, env, "All charts", SIZE);
        press(&mut ui, NamedKey::Tab);
        press(&mut ui, NamedKey::Enter);
        for _ in 0..down {
            press(&mut ui, NamedKey::ArrowDown);
        }
        press(&mut ui, NamedKey::Enter);
        assert_eq!(ui.page(), chosen);
        // The row then has it as its last place.
        drop(ui.draw(env, SIZE));
        press_text(&mut ui, env, label, SIZE);
        for page in [&Page::Plugin(CANDLES.into()), &own_page(&fx, candles)] {
            press(&mut ui, NamedKey::ArrowLeft);
            assert_eq!(ui.page(), page, "from {label}");
        }
    }
}

/// The moving averages' page with a number being typed as their length.
fn typing_length(fx: &Fixture, env: SettingsEnv<'_>) -> SettingsUi {
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    let commands = ui.draw(env, SIZE);
    let length = find_text_origin(&commands, "20").expect("the length");
    let field = Point::new(length.x + 4.0, length.y - 4.0);
    drop(ui.input(env, &click(field), SIZE));
    drop(ui.input(env, &release(field), SIZE));
    drop(ui.draw(env, SIZE));
    let typed = TextEvent::Commit("1".into());
    assert!(ui.text(env, &typed).redraw);
    ui
}

#[test]
fn a_value_typed_in_a_form_is_sent_when_leaving_it() {
    let (fx, ..) = with_average("pages-typed");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = typing_length(&fx, env);
    let side = Layout::compute(&theme, SIZE, Shape::Full).sidebar.unwrap();
    let changed = Point::new(side.x + 20.0, side.y + 50.0);
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: changed,
        modifiers: achart_draw::input::Modifiers::default(),
    });
    assert_eq!(ui.input(env, &moved, SIZE).actions, [], "still typing");
    let actions = ui.input(env, &click(changed), SIZE).actions;
    assert!(
        matches!(&actions[..], [Action::Edit { .. }]),
        "the length: {actions:?}"
    );
    assert_eq!(ui.page(), &Page::Changed);

    let mut ui = typing_length(&fx, env);
    let outside = Point::new(1.0, 1.0);
    let actions = ui.input(env, &click(outside), SIZE).actions;
    assert!(
        matches!(&actions[..], [Action::Edit { .. }, Action::Close]),
        "the length, then closed: {actions:?}"
    );

    // The bar's title does nothing itself, but the field that was left is drawn again.
    let mut ui = typing_length(&fx, env);
    let bar = ui.layout.bar_content;
    let title = Point::new(bar.x + 2.0, bar.y + bar.height / 2.0);
    let outcome = ui.input(env, &click(title), SIZE);
    assert!(outcome.redraw);
    assert_eq!(outcome.actions.len(), 1);
}

/// Presses and releases at `point`, and returns the actions of the press.
fn press(
    ui: &mut SettingsUi,
    env: SettingsEnv<'_>,
    point: Point,
    size: LogicalSize<u32>,
) -> Vec<Action> {
    let actions = ui.input(env, &click(point), size).actions;
    drop(ui.input(env, &release(point), size));
    actions
}

/// Presses the text `label` in a window of `size`.
fn press_text(ui: &mut SettingsUi, env: SettingsEnv<'_>, label: &str, size: LogicalSize<u32>) {
    let at = find_text_origin(&ui.draw(env, size), label).expect(label);
    drop(press(ui, env, Point::new(at.x + 4.0, at.y - 4.0), size));
}

/// [`with_average`]'s fixture on 1h bars, which gives its candles three rules.
fn with_rules(name: &str) -> Fixture {
    let (mut fx, ..) = with_average(name);
    let hourly = fx.host.set_chart_timeframe(fx.chart, "1h".into());
    hourly.unwrap();
    fx
}

/// The page of the candles' own values with the menu of rules open, and the menu's place.
fn rules_open(fx: &Fixture, env: SettingsEnv<'_>, size: LogicalSize<u32>) -> (SettingsUi, Rect) {
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    ui.open_destination(&fx.host, Destination::Subject(candles(fx)));
    let button = rules_button(&mut ui, env, size);
    drop(press(&mut ui, env, button, size));
    drop(ui.draw(env, size));
    let list = ui.scopes_list.expect("the menu");
    (ui, list)
}

#[test]
fn a_press_on_a_rule_never_reaches_the_form_under_it() {
    let fx = with_rules("pages-rule-over-form");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let (_, list) = rules_open(&fx, env, SIZE);
    let mut fields = 0;
    // The fields under the row have gaps between them, so three lines of points.
    let steps = (1..14u8).flat_map(|step| [9.0, 16.0, 23.0].map(|up| (step, up)));
    for (step, up) in steps {
        // The list's own edge is no part of a row.
        let x = list.x + 10.0 + f32::from(step) * (list.width - 20.0) / 14.0;
        let point = Point::new(x, list.y + list.height - up);
        let (mut ui, _) = rules_open(&fx, env, SIZE);
        assert_eq!(press(&mut ui, env, point, SIZE), [], "at {point:?}");
        let shown = matches!(ui.page(), Page::Subject { target, .. }
            if matches!(target.variant, Variant::Both { .. }));
        assert!(shown, "the last rule's: {:?}", ui.page());
        drop(ui.draw(env, SIZE));
        assert!(ui.text_area().is_none(), "no field under it takes the keys");

        // Without the menu, some of them press a field.
        let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
        ui.open_destination(&fx.host, Destination::Subject(candles(&fx)));
        drop(ui.draw(env, SIZE));
        drop(press(&mut ui, env, point, SIZE));
        drop(ui.draw(env, SIZE));
        fields += usize::from(ui.text_area().is_some() || ui.popover.is_some());
    }
    assert!(fields > 0, "the menu is over a field");
}

#[test]
fn a_menu_of_rules_past_the_dialog_takes_its_press() {
    let fx = with_rules("pages-rules-low");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    // With no room under the row, the menu opens above it.
    let (ui, list) = rules_open(&fx, env, LogicalSize::new(1024, 180));
    assert!(list.y >= 0.0 && list.y + list.height <= ui.layout.scopes.y + 5.0);

    let low = LogicalSize::new(1024, 235);
    let (mut ui, list) = rules_open(&fx, env, low);
    assert!(list.y > ui.layout.scopes.y && list.y + list.height <= 235.0);
    let dialog = ui.layout.dialog;
    let on_list = (0..235u8)
        .map(|y| Point::new(list.x + list.width / 2.0, f32::from(y)))
        .filter(|&point| contains(list, point) && !contains(dialog, point));
    let past: Vec<_> = on_list.collect();
    assert!(!past.is_empty(), "{list:?} past {dialog:?}");
    for point in past {
        let actions = ui.input(env, &click(point), low).actions;
        assert_eq!(actions, [], "Settings stays open");
    }
    // Back on a page without the menu, the same press closes it.
    drop(ui.input(env, &named(NamedKey::Escape), low));
    ui.open_destination(&fx.host, Destination::App);
    drop(ui.draw(env, low));
    assert_eq!(ui.scopes_list, None);
}

#[test]
fn a_forms_dropdown_past_the_dialog_takes_its_press() {
    let (fx, ..) = with_average("pages-form-dropdown");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let size = LogicalSize::new(1024, 250);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), SAMPLE_SOURCE);
    press_text(&mut ui, env, "1 hour", size);
    drop(ui.draw(env, size));
    let list = ui.popover.expect("the intervals");
    let dialog = ui.layout.dialog;
    let point = (0..=255u8)
        .map(|y| Point::new(list.x + 10.0, f32::from(y)))
        .find(|&point| contains(list, point) && !contains(dialog, point))
        .unwrap_or_else(|| panic!("{list:?} past {dialog:?}"));
    assert_eq!(ui.region_at(env, point), Region::FormBody);
    let actions = press(&mut ui, env, point, size);
    assert!(!actions.contains(&Action::Close), "{actions:?}");
}

#[test]
fn why_and_back_keeps_whose_values_the_page_changes() {
    let (fx, average, _) = with_average("pages-why-back");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let average = Subject::Node(average);
    let btc = defaults_of(MOVING_AVERAGE, Variant::Symbol("BTC".into()));
    let rule = page_of(average, btc.clone());
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let change = ChromeMessage::ChangeFor {
        subject: average,
        target: btc,
    };
    send(&mut ui, &fx.host, vec![change, ChromeMessage::SetWhy(true)]);
    drop(ui.draw(env, SIZE));
    // The row stays over the table, and both take presses.
    let (row, table) = (ui.layout.scopes, ui.layout.table);
    let on_row = Point::new(row.x + 5.0, row.y + 10.0);
    assert_eq!(ui.region_at(env, on_row), Region::Scopes(row));
    let on_table = Point::new(table.x + 5.0, table.y + 5.0);
    assert_eq!(ui.region_at(env, on_table), Region::ViewBody(table));
    let (views, _) = views(&fx.host, Some(fx.chart), average, true);
    send(&mut ui, &fx.host, vec![views[0].1.clone()]);
    assert_eq!((ui.page(), ui.why), (&rule, false));
}

#[test]
fn every_page_of_settings_has_the_same_head_and_its_first_field_at_one_height() {
    let (mut fx, average, line) = with_average("pages-head");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let plugin = |id: &str| Destination::Plugin(id.to_owned());
    // Each page with its first field, and whose values it changes. The catalog has a heading first.
    let pages = [
        (Destination::App, "Light or dark", "App"),
        (plugin(CANDLES), "Up", "All charts"),
        (Destination::Subject(candles(&fx)), "Up", "This chart"),
        (plugin(CATALOG_ID), "", "All charts"),
        (plugin(LINE), "Colour", "All charts"),
        (plugin(MOVING_AVERAGE), "Type", "All charts"),
        (
            Destination::Subject(Subject::Node(average)),
            "Type",
            "This chart",
        ),
        (
            Destination::Subject(Subject::Series(line)),
            "Colour",
            "This chart",
        ),
    ];
    let mut heads = Vec::new();
    let mut fields = Vec::new();
    for (page, field, place) in pages {
        let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
        ui.open_destination(&fx.host, page.clone());
        let commands = ui.draw(env, SIZE);
        assert!(
            commands.contains(&ui.layout.scopes_rule(&theme)),
            "{page:?}"
        );
        // The navigation may say the same, and comes before the page.
        let at = |text: &str| {
            let mut parts = commands.chunks(1).rev();
            let origin = parts.find_map(|part| find_text_origin(part, text));
            origin.unwrap_or_else(|| panic!("{text} on {page:?}: {:?}", drawn_text(&commands)))
        };
        heads.push([at("Change for").x, at("Change for").y, at(place).y]);
        if !field.is_empty() {
            fields.push(at(field));
        }
    }
    let same_head = heads.iter().flatten().zip(heads[0].iter().cycle());
    assert!(
        same_head.into_iter().all(|(&a, &b)| near(a, b)),
        "{heads:?}"
    );
    // The main labels of a plugin are larger, in the middle of a row as tall.
    let same_field = |at: &Point| near(at.x, fields[0].x) && (at.y - fields[0].y).abs() < 1.0;
    assert!(fields.iter().all(same_field), "{fields:?}");
}

#[test]
fn a_page_leads_back_to_the_object_it_was_opened_from() {
    let (mut fx, first, _) = with_average("pages-back");
    let inputs = plugin_defaults(&fx);
    let second = add_average(&mut fx, &inputs);
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    let texts = drawn_text(&ui.draw(env, SIZE));
    assert!(!texts.iter().any(|text| text == "This chart"), "which one?");
    for average in [first, second] {
        let page = own_page(&fx, Subject::Node(average));
        ui.open_destination(&fx.host, Destination::Subject(Subject::Node(average)));
        press_text(&mut ui, env, "All charts", SIZE);
        // Also after a press on the same page in the navigation.
        let everywhere = Destination::Plugin(MOVING_AVERAGE.into());
        ui.open_destination(&fx.host, everywhere);
        assert_eq!(ui.page(), &Page::Plugin(MOVING_AVERAGE.into()));
        press_text(&mut ui, env, "This chart", SIZE);
        assert_eq!(ui.page(), &page);
    }
    // Another plugin's page isn't about it, and once that was open the averages' page isn't either.
    press_text(&mut ui, env, "All charts", SIZE);
    for plugin in [SAMPLE_SOURCE, MOVING_AVERAGE] {
        ui.open_destination(&fx.host, Destination::Plugin(plugin.into()));
        let texts = drawn_text(&ui.draw(env, SIZE));
        assert!(!texts.iter().any(|text| text == "This chart"), "{plugin}");
    }
}

#[test]
fn why_stays_on_show_from_place_to_place() {
    let (fx, average, _) = with_average("pages-why-place");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
    let average = Destination::Subject(Subject::Node(average));
    ui.open_destination(&fx.host, average.clone());
    press_text(&mut ui, env, "Why this value?", SIZE);
    let open = ChromeMessage::OpenWhy(Some("length".into()));
    send(&mut ui, &fx.host, vec![open]);
    press_text(&mut ui, env, "All charts", SIZE);
    assert_eq!(ui.page(), &Page::Plugin(MOVING_AVERAGE.into()));
    assert_eq!((ui.why, ui.why_open.as_deref()), (true, Some("length")));
    // The navigation opens a page on its form.
    ui.open_destination(&fx.host, average);
    assert_eq!((ui.why, &ui.why_open), (false, &None));
}

#[test]
fn the_menu_of_rules_opens_over_the_table_of_why() {
    let fx = with_rules("pages-why-rules");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    press_text(&mut ui, env, "Why this value?", SIZE);
    let button = rules_button(&mut ui, env, SIZE);
    drop(press(&mut ui, env, button, SIZE));
    let commands = ui.draw(env, SIZE);
    let last = |text: &str| {
        let has = |part: &[Command]| find_text_origin(part, text).is_some();
        commands.chunks(1).rposition(has).expect(text)
    };
    assert!(last("BTC charts") > last("Set by"), "over it");
    press_text(&mut ui, env, "BTC charts", SIZE);
    let btc = defaults_of(CANDLES, Variant::Symbol("BTC".into()));
    assert_eq!(ui.page(), &page_of(candles(&fx), btc));
    assert!(ui.why);
}

#[test]
fn more_settings_stay_shown_on_the_pages_of_one_plugin() {
    let (mut fx, ..) = with_average("pages-more-stays");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CATALOG_ID);
    let shows = |ui: &mut SettingsUi| find_text_origin(&ui.draw(env, SIZE), "Retries").is_some();
    assert!(!shows(&mut ui));
    ui.open_destination(&fx.host, Destination::Plugin(CATALOG_ID.into()));
    assert!(!shows(&mut ui), "not before they were");
    press_text(&mut ui, env, "More settings (1)", SIZE);
    assert!(shows(&mut ui));
    ui.open_destination(&fx.host, Destination::Plugin(CATALOG_ID.into()));
    assert!(shows(&mut ui), "the same plugin's");
    ui.open_destination(&fx.host, Destination::Plugin(CANDLES.into()));
    ui.open_destination(&fx.host, Destination::Plugin(CATALOG_ID.into()));
    assert!(!shows(&mut ui), "after another's");
    // Two pages about no plugin don't count as one.
    ui.screen.set_advanced(true);
    ui.open_destination(&fx.host, Destination::App);
    assert!(!ui.screen.advanced());
}

#[test]
fn more_settings_is_right_under_the_form_and_takes_presses_and_keys() {
    let mut fx = Fixture::new("pages-more-place");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CATALOG_ID);
    let commands = ui.draw(env, SIZE);
    let closed = ui.more_at.expect("the button");
    let last = find_text_origin(&commands, "More settings (1)").unwrap();
    assert!(contains(closed, Point::new(last.x, last.y - 4.0)));

    press_text(&mut ui, env, "More settings (1)", SIZE);
    let commands = ui.draw(env, SIZE);
    assert!(!draws_ring(&theme, &commands), "a press shows no ring");
    let open = ui.more_at.expect("the button");
    assert!(open.y > closed.y, "under the field it shows");
    assert!(find_text_origin(&commands, "Fewer settings").is_some());
    assert_eq!(ui.focus, Focus::More);
    drop(ui.input(env, &named(NamedKey::Space), SIZE));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)), "a key does");
    assert_eq!(ui.more_at, Some(closed));

    // In a low window the form scrolls, and the button keeps its room under it.
    let low = LogicalSize::new(1024, 240);
    drop(ui.draw(env, low));
    let (button, dialog) = (ui.more_at.unwrap(), ui.layout.dialog);
    assert!(button.y + button.height <= dialog.y + dialog.height);

    // A page without one leaves the keys to its form.
    ui.open_destination(&fx.host, Destination::Plugin(SAMPLE_SOURCE.into()));
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.more_at, None);
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.focus, Focus::Form);
}

#[test]
fn more_settings_starts_under_the_labels_and_keeps_its_room() {
    let mut fx = Fixture::new("pages-more-exact");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    // Sizes that no two sums or products share.
    let text =
        "space.small = 5\nspace.medium = 9\nwidth.focus = 3\nsize.icon = 17\nsize.control = 31\n";
    let theme = ThemeFile::parse("sizes", text).unwrap();
    let theme = theme.theme(Mode::Dark).unwrap();
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CATALOG_ID);
    drop(ui.draw(env, SIZE));
    let whole = ui.layout.form;
    let form = ui.form_area(env);
    assert_eq!(
        form,
        Rect {
            height: whole.height - 40.0,
            ..whole
        }
    );
    let height = ui.draw_form(env).unwrap().height;
    let expected = Rect {
        x: form.x + 10.0,
        y: form.y + height + 6.0,
        width: form.width - 10.0,
        height: 37.0,
    };
    let more = ui.more_at.unwrap();
    let pairs = [
        (more.x, expected.x),
        (more.y, expected.y),
        (more.width, expected.width),
        (more.height, expected.height),
    ];
    assert!(
        pairs.iter().all(|&(at, wanted)| near(at, wanted)),
        "{pairs:?}"
    );
}

#[test]
fn the_menu_of_rules_is_on_the_track_of_the_places() {
    let (fx, ..) = with_average("pages-track");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    let commands = ui.draw(env, SIZE);
    let middle = rules_button(&mut ui, env, SIZE);
    let is_track = |color: &Paint| *color == theme.color(ColorToken::Track).into();
    let ends: Vec<Rect> = commands
        .iter()
        .filter(
            |command| matches!(command, Command::FillTriangles { color, .. } if is_track(color)),
        )
        .filter_map(filled)
        .collect();
    let [end] = ends[..] else {
        panic!("one end of the track: {ends:?}");
    };
    assert!(contains(end, middle), "{end:?} under {middle:?}");
    // As tall as the switch, whose round corners it fills up.
    assert!(near(end.height, theme.length(LengthToken::ControlHeight)));
    let radius = theme.length(LengthToken::SmallRadius);
    let button = 2.0 * (middle.x - end.x - radius);
    assert!(near(end.width, button + radius), "{end:?}");
}

#[test]
fn the_row_shows_a_ring_for_keys_and_leaves_them_when_it_goes() {
    let (fx, average, _) = with_average("pages-row-keys");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    press_text(&mut ui, env, "All charts", SIZE);
    assert!(!draws_ring(&theme, &ui.draw(env, SIZE)));
    drop(ui.input(env, &named(NamedKey::ArrowLeft), SIZE));
    assert_eq!(ui.page(), &own_page(&fx, candles(&fx)));
    assert!(draws_ring(&theme, &ui.draw(env, SIZE)));

    ui.open_destination(&fx.host, Destination::Subject(Subject::Node(average)));
    press_text(&mut ui, env, "All charts", SIZE);
    assert_eq!(ui.page(), &Page::Plugin(MOVING_AVERAGE.into()));
    assert_eq!(ui.focus, Focus::Scopes);
    // Changed has no row, so the keys go to the navigation.
    send(&mut ui, &fx.host, vec![ChromeMessage::SelectChanged]);
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.focus, Focus::Sidebar);
}

#[test]
fn escape_closes_the_page_of_an_object_that_is_gone() {
    let (mut fx, average, _) = with_average("pages-gone");
    let subject = Subject::Node(average);
    let Page::Subject { target, .. } = own_page(&fx, subject) else {
        panic!("a subject's page");
    };
    let open = |view, window: WindowKey| SubjectOpen {
        window,
        subject,
        target: target.clone(),
        view,
    };
    let _walked = fx.host.undo().unwrap();
    assert!(fx.host.graph().description(average).is_none());
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    for view in [View::Primary, View::Full] {
        let mut ui = SettingsUi::open_subject(open(view, fx.window), Some(fx.chart));
        drop(ui.draw(env, SIZE));
        // Nor does its row take keys. The Quick panel has no navigation to take them.
        ui.focus = Focus::Scopes;
        let is_quick = view == View::Primary;
        let focus = if is_quick {
            Focus::Form
        } else {
            Focus::Sidebar
        };
        assert_eq!(ui.focused_part(env), focus);
        let actions = ui.input(env, &escape(), SIZE).actions;
        assert_eq!(actions, [Action::Close], "{view:?}");
    }
}

#[test]
fn what_triangles_fill_reaches_from_the_first_edge_to_the_last() {
    let triangles = vec![
        [
            Point::new(10.0, 20.0),
            Point::new(40.0, 20.0),
            Point::new(10.0, 90.0),
        ],
        [
            Point::new(40.0, 20.0),
            Point::new(40.0, 90.0),
            Point::new(10.0, 90.0),
        ],
    ];
    let around = filled(&Command::FillTriangles {
        color: Paint::Token(ColorToken::Up),
        triangles,
    });
    let expected = Rect {
        x: 10.0,
        y: 20.0,
        width: 30.0,
        height: 70.0,
    };
    assert_eq!(around, Some(expected));
}

#[test]
fn a_field_of_a_plugins_form_says_where_typed_text_goes() {
    let (fx, ..) = with_average("pages-form-text-area");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), CANDLES);
    drop(ui.draw(env, SIZE));
    assert!(ui.text_area().is_none(), "nothing has the focus yet");
    press_text(&mut ui, env, "0.70", SIZE);
    assert_eq!(ui.focus, Focus::Form);
    drop(ui.draw(env, SIZE));
    let area = ui.text_area().expect("the body width's");
    assert!(contains(
        ui.layout.form,
        Point::new(area.field.x, area.field.y)
    ));
}

/// The left and right end of each dividing line across in `commands`, which are `x` from the left.
fn dividers(theme: &Theme, commands: &[Command], x: f32) -> Vec<[f32; 2]> {
    let is_divider = |paint: Paint| {
        let token = ColorToken::Divider;
        paint == Paint::Token(token) || paint == Paint::Color(theme.color(token))
    };
    let mut ends = Vec::new();
    for command in commands {
        if let Command::Clip {
            offset, commands, ..
        } = command
        {
            ends.extend(dividers(theme, commands, x + offset.x));
        }
        if let Command::Segments { stroke, segments } = command
            && is_divider(stroke.color)
        {
            let across = segments.iter().filter(|[from, to]| near(from.y, to.y));
            ends.extend(across.map(|[from, to]| [x + from.x, x + to.x]));
        }
    }
    ends
}

#[test]
fn appearances_lines_have_the_same_ends() {
    let fx = Fixture::new("page-input-dividers");
    let size = LogicalSize::new(1440, 1000);
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::new(mode);
        let env = fx.env(&theme);
        let mut ui = SettingsUi::open_full(fx.window, Some(fx.chart));
        ui.open_destination(&fx.host, Destination::App);
        let commands = ui.draw(env, size);
        let mut lines = dividers(&theme, &commands, 0.0);
        lines.retain(|[left, _]| *left >= ui.layout.header.x);
        let [scopes, plugins] = lines[..] else {
            panic!("one under the scopes and one over Plugins: {lines:?}");
        };
        assert!(
            near(scopes[0], plugins[0]) && near(scopes[1], plugins[1]),
            "{lines:?}"
        );
    }
}
