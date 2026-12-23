//! Tests of the plugin pages: how the navigation groups them, the row that says whose values a
//! page changes, an object's views and the Quick panel's height.

use achart_core::{ChartId, NodeId, SeriesId, Setting, Settings};
use achart_desktop::{
    AddToChart, LayerTarget, LogicalSize, PaneChoice, Subject, TargetScope, Variant,
};
use achart_draw::input::NamedKey;
use achart_draw::theme::{Mode, Theme};
use achart_draw::{Point, Rect};
use achart_host::View;

use super::super::catalog::default_target;
use super::super::layout::{Layout, Shape};
use super::super::pages::{Scopes, nav_sections, scopes, views};
use super::super::search::Destination;
use super::super::views::ChromeMessage;
use super::super::{Action, Page, SettingsEnv, SettingsUi, SubjectOpen};
use super::interactions::named;
use super::{Fixture, SIZE, click, drawn_text, release, send};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::charts::{candles_of, your_defaults};
use crate::test_support::{line_wasm, moving_average_wasm};

/// A fixture whose chart shows BTC and has an average, with its node and the line that draws it.
fn with_average(name: &str) -> (Fixture, NodeId, SeriesId) {
    let mut fx = Fixture::new(name);
    fx.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    fx.host.load_series_plugin(&line_wasm()).unwrap();
    fx.host.set_chart_symbol(fx.chart, "BTC".into()).unwrap();
    let defaults = your_defaults(&fx.host, MOVING_AVERAGE);
    let add = AddToChart {
        plugin: MOVING_AVERAGE,
        inputs: &Settings::new().with("length", 50i64),
        chart: fx.chart,
        pane: PaneChoice::Price,
        series: LINE,
        your_defaults: defaults.as_your_defaults(),
    };
    let added = fx.app.windows.add_to_chart(&mut fx.host, &add).unwrap();
    (fx, added.node, added.series[0])
}

fn open_subject(subject: Subject) -> ChromeMessage {
    ChromeMessage::Open(Destination::Subject(subject))
}

fn open_plugin(plugin: &str) -> ChromeMessage {
    ChromeMessage::Open(Destination::Plugin(plugin.into()))
}

/// The candles of the fixture's chart.
fn candles(fx: &Fixture) -> Subject {
    let (series, _) = candles_of(fx.host.graph(), fx.chart).unwrap();
    Subject::Series(series)
}

fn defaults_of(plugin: &str, variant: Variant) -> LayerTarget {
    LayerTarget {
        plugin: plugin.into(),
        scope: TargetScope::Defaults,
        variant,
    }
}

fn page_of(subject: Subject, target: LayerTarget) -> Page {
    Page::Subject {
        subject,
        target,
        view: View::Full,
    }
}

fn own_page(fx: &Fixture, subject: Subject) -> Page {
    let stack = fx.host.settings_stack(subject).unwrap();
    page_of(subject, default_target(&stack, subject).unwrap())
}

fn scopes_of(fx: &Fixture, page: &Page) -> Scopes {
    scopes(&fx.host, fx.preferences(), Some(fx.chart), page).expect("a plugin's page")
}

/// Each heading of the navigation with its pages, the one on show in brackets.
fn navigation(fx: &Fixture, page: &Page) -> Vec<(Option<&'static str>, Vec<String>)> {
    let sections = nav_sections(&fx.host, Some(fx.chart), page, 0);
    let words = |section: &super::super::views::NavSection| {
        let items = section.items.iter().map(|item| {
            if item.active {
                format!("[{}]", item.label)
            } else {
                item.label.clone()
            }
        });
        items.collect()
    };
    sections
        .iter()
        .map(|section| (section.heading, words(section)))
        .collect()
}

#[test]
fn plugins_are_grouped_and_a_charts_averages_are_indented_under_theirs() {
    let (fx, average, line) = with_average("pages-nav");
    let pages = |page: &Page| navigation(&fx, page)[2..].to_vec();
    let plugin = Page::Plugin(MOVING_AVERAGE.into());
    let text = |words: &[&str]| {
        words
            .iter()
            .map(|&word| word.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pages(&plugin),
        [
            (Some("Chart"), text(&["Candles", "Line"])),
            (
                Some("Indicators"),
                text(&["[Moving average]", "\u{2003}EMA 50"])
            ),
            (Some("Sources"), text(&["Sample"])),
            (Some("Other"), Vec::new()),
        ]
    );
    let of_average = (
        Some("Indicators"),
        text(&["Moving average", "[\u{2003}EMA 50]"]),
    );
    for subject in [Subject::Node(average), Subject::Series(line)] {
        let shown = pages(&own_page(&fx, subject));
        assert_eq!(shown[1], of_average, "its line is the average's too");
        assert_eq!(shown[0].1, ["Candles", "Line"]);
    }
    let candles = pages(&own_page(&fx, candles(&fx)));
    assert_eq!(candles[0].1, ["[Candles]", "Line"], "one page for both");
    assert_eq!(candles[1].1, ["Moving average", "\u{2003}EMA 50"]);
}

#[test]
fn a_page_changes_this_chart_all_charts_or_a_rule_for_its_symbol() {
    let (fx, average, _) = with_average("pages-scopes");
    let candles = candles(&fx);
    let places = [
        ("This chart", open_subject(candles)),
        ("All charts", open_plugin(CANDLES)),
    ];
    let everywhere = scopes_of(&fx, &Page::Plugin(CANDLES.into()));
    assert_eq!((&everywhere.places[..], everywhere.shown), (&places[..], 1));
    let here = scopes_of(&fx, &own_page(&fx, candles));
    assert_eq!((&here.places[..], here.shown), (&places[..], 0));
    let btc = defaults_of(CANDLES, Variant::Symbol("BTC".into()));
    let change = ChromeMessage::ChangeFor {
        subject: candles,
        target: btc.clone(),
    };
    assert_eq!(everywhere.rules, [("BTC charts".to_owned(), change)]);
    assert_eq!((&everywhere.rule, &here.rule), (&None, &None));
    let rule = scopes_of(&fx, &page_of(candles, btc));
    assert_eq!((rule.shown, rule.rule.as_deref()), (2, Some("BTC charts")));

    // An indicator's own page is for every chart, since each average has its own.
    let averages = scopes_of(&fx, &Page::Plugin(MOVING_AVERAGE.into()));
    assert_eq!((averages.places, averages.rules), (Vec::new(), Vec::new()));
    let one = scopes_of(&fx, &own_page(&fx, Subject::Node(average)));
    assert_eq!(one.places[1].1, open_plugin(MOVING_AVERAGE));
    assert!(!one.has_more);
    for page in [Page::App, Page::Changed] {
        assert_eq!(scopes(&fx.host, fx.preferences(), None, &page), None);
    }
}

#[test]
fn reset_shows_only_for_a_layer_with_values_and_names_it() {
    let (mut fx, average, _) = with_average("pages-reset");
    let own = own_page(&fx, Subject::Node(average));
    let Page::Subject { target, .. } = own.clone() else {
        panic!("a subject's page");
    };
    let expected = Some(("EMA 50".to_owned(), target.clone()));
    assert_eq!(scopes_of(&fx, &own).reset, expected, "its length");
    let everywhere = Page::Plugin(MOVING_AVERAGE.into());
    assert_eq!(scopes_of(&fx, &everywhere).reset, None);

    fx.app.apply_settings_actions(
        &mut fx.host,
        fx.window,
        vec![Action::ResetLayer(target.clone())],
    );
    assert_eq!(scopes_of(&fx, &own).reset, None);
    let title = super::super::catalog::subject_title(&fx.host, Subject::Node(average));
    assert_eq!(title, "EMA 20", "the default length");
    let label = fx.host.graph().undo_label();
    assert_eq!(label, Some("Moving average reset"));

    // A default in the file counts, also where the workspace has no copy of it.
    let schema = super::super::catalog::plugin_schema(&fx.host, SAMPLE_SOURCE)
        .unwrap()
        .clone();
    let values = fx.preferences().plugin(SAMPLE_SOURCE, &schema);
    let values = values.with("history", 250i64);
    let preferences = fx.preferences_mut();
    preferences
        .set_plugin(SAMPLE_SOURCE, &schema, values)
        .unwrap();
    let sample = scopes_of(&fx, &Page::Plugin(SAMPLE_SOURCE.into()));
    let defaults = defaults_of(SAMPLE_SOURCE, Variant::All);
    assert_eq!(sample.reset, Some(("Sample".to_owned(), defaults.clone())));
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![Action::ResetLayer(defaults)]);
    let sample = scopes_of(&fx, &Page::Plugin(SAMPLE_SOURCE.into()));
    assert_eq!(sample.reset, None);
}

#[test]
fn a_reset_line_keeps_its_column_and_gets_a_colour_again() {
    let (mut fx, _, line) = with_average("pages-reset-line");
    let page = own_page(&fx, Subject::Series(line));
    let Page::Subject { target, .. } = page else {
        panic!("a subject's page");
    };
    let orange = Some(Setting::from("#ff8800"));
    fx.host.set_layer_value(&target, "color", orange).unwrap();
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![Action::ResetLayer(target)]);
    let resolved = fx.host.resolve_settings(Subject::Series(line)).unwrap();
    assert_eq!(resolved.settings.str("column").unwrap(), "ma");
    assert_ne!(resolved.settings.str("color").unwrap(), "#ff8800");
}

#[test]
fn an_averages_views_are_its_form_its_line_and_why() {
    let (fx, average, line) = with_average("pages-views");
    let (average, line) = (Subject::Node(average), Subject::Series(line));
    let expected = [
        ("Form".to_owned(), open_subject(average)),
        ("Line".to_owned(), open_subject(line)),
        ("Why this value?".to_owned(), ChromeMessage::SetWhy(true)),
    ];
    for (subject, why, shown) in [(average, false, 0), (line, false, 1), (average, true, 2)] {
        let found = views(&fx.host, Some(fx.chart), subject, why);
        assert_eq!(found, (expected.to_vec(), shown));
    }
    let (of_candles, shown) = views(&fx.host, Some(fx.chart), candles(&fx), false);
    let labels: Vec<_> = of_candles.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!((labels, shown), (vec!["Form", "Why this value?"], 0));
    let (elsewhere, _) = views(&fx.host, Some(ChartId(999)), average, false);
    assert_eq!(elsewhere.len(), 2, "another chart's lines aren't its");
}

/// The middle of the option `label` of the row of scopes that `ui` drew last.
fn scope_option(ui: &mut SettingsUi, env: SettingsEnv<'_>, label: &str) -> Point {
    let commands = ui.draw(env, SIZE);
    let scopes = Layout::compute(env.theme, SIZE, Shape::Full).scopes;
    let origin = crate::test_support::find_text_origin(&commands, label).expect("the option");
    assert!(origin.y > scopes.y && origin.y < scopes.y + scopes.height);
    Point::new(origin.x + 4.0, origin.y - 4.0)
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
    let menu = scope_option(&mut ui, env, "Symbol");
    drop(ui.input(env, &click(menu), SIZE));
    drop(ui.input(env, &release(menu), SIZE));
    let commands = ui.draw(env, SIZE);
    let rule = crate::test_support::find_text_origin(&commands, "BTC charts").expect("the rule");
    let rule = Point::new(rule.x + 4.0, rule.y - 4.0);
    drop(ui.input(env, &click(rule), SIZE));
    drop(ui.input(env, &release(rule), SIZE));
    let btc = defaults_of(CANDLES, Variant::Symbol("BTC".into()));
    assert_eq!(ui.page(), &page_of(candles, btc));
    drop(ui.draw(env, SIZE));
    assert_eq!(ui.scopes_list, None, "closed");
}

#[test]
fn a_value_typed_in_a_form_is_sent_when_another_page_opens() {
    let (fx, ..) = with_average("pages-typed");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let mut ui = SettingsUi::open_plugin(fx.window, Some(fx.chart), MOVING_AVERAGE);
    let commands = ui.draw(env, SIZE);
    let length = crate::test_support::find_text_origin(&commands, "20").expect("the length");
    let field = Point::new(length.x + 4.0, length.y - 4.0);
    drop(ui.input(env, &click(field), SIZE));
    drop(ui.input(env, &release(field), SIZE));
    drop(ui.draw(env, SIZE));
    let typed = achart_draw::input::TextEvent::Commit("1".into());
    assert!(ui.text(env, &typed).redraw);
    let side = Layout::compute(&theme, SIZE, Shape::Full).sidebar.unwrap();
    let changed = Point::new(side.x + 20.0, side.y + 50.0);
    let actions = ui.input(env, &click(changed), SIZE).actions;
    assert!(
        matches!(&actions[..], [Action::Edit { .. }]),
        "the length: {actions:?}"
    );
    assert_eq!(ui.page(), &Page::Changed);
}

#[test]
fn the_quick_panel_is_as_tall_as_its_form() {
    let (fx, average, _) = with_average("pages-quick");
    let theme = Theme::new(Mode::Dark);
    let env = fx.env(&theme);
    let subject = Subject::Node(average);
    let stack = fx.host.settings_stack(subject).unwrap();
    let open = SubjectOpen {
        window: fx.window,
        subject,
        target: default_target(&stack, subject).unwrap(),
        view: View::Primary,
    };
    let mut ui = SettingsUi::open_subject(open, Some(fx.chart));
    let text = drawn_text(&ui.draw(env, SIZE));
    for words in ["EMA 50", "This chart", "Length", "All settings"] {
        assert!(text.iter().any(|line| line == words), "{words}: {text:?}");
    }
    let Rect { y, height, .. } = ui.layout.dialog;
    assert!(
        height < 400.0,
        "three fields, not the window's {}",
        SIZE.height
    );
    let middle = y + height / 2.0;
    #[expect(clippy::cast_precision_loss, reason = "a window's height")]
    let window = SIZE.height as f32;
    assert!((middle - window / 2.0).abs() < 1.0, "centred");
    let form = ui.layout.form;
    assert!(form.height > 80.0, "room for them: {form:?}");
    let before = ui.layout;
    drop(ui.input(env, &named(NamedKey::Tab), SIZE));
    assert_eq!(ui.layout, before, "input goes by what was drawn");

    // It stays quick on All charts and back.
    let label = |ui: &mut SettingsUi, words: &str| {
        let commands = ui.draw(env, SIZE);
        let at = crate::test_support::find_text_origin(&commands, words).expect(words);
        let at = Point::new(at.x + 4.0, at.y - 4.0);
        drop(ui.input(env, &click(at), SIZE));
        drop(ui.input(env, &release(at), SIZE));
    };
    let shown = |ui: &SettingsUi| match ui.page() {
        Page::Subject { target, .. } => (ui.is_quick(), target.scope.clone()),
        page @ (Page::App | Page::Changed | Page::Plugin(_)) => {
            panic!("the average's page: {page:?}")
        }
    };
    label(&mut ui, "All charts");
    assert_eq!(shown(&ui), (true, TargetScope::Defaults));
    label(&mut ui, "This chart");
    assert_eq!(shown(&ui), (true, TargetScope::Node(average)));

    // A window too low for it all still holds the panel.
    let low = LogicalSize::new(1024, 160);
    drop(ui.draw(env, low));
    assert!(ui.layout.dialog.height <= 128.0);
    send(&mut ui, &fx.host, vec![ChromeMessage::ExpandFull]);
    drop(ui.draw(env, SIZE));
    assert!(ui.layout.nav.is_some());
}
