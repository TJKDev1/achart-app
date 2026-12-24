//! Tests of the plugin pages: how the navigation groups them, the row that says whose values a
//! page changes, an object's views and the Quick panel's height.

use achart_core::{ChartId, NodeId, SeriesId, Setting, Settings};
use achart_desktop::{
    AddToChart, LayerTarget, LogicalSize, PaneChoice, Subject, TargetScope, Variant,
};
use achart_draw::input::NamedKey;
use achart_draw::theme::{Mode, Theme};
use achart_draw::{Point, Rect};
use achart_host::{SettingsCodec as _, View};

use super::super::catalog::{
    changed_entries, default_target, display_name, plugin_schema, why_entries,
};
use super::super::pages::{
    Scopes, advanced_fields, nav_sections, plugin_views, scopes, views, why_on,
};
use super::super::search::{Destination, search_fields};
use super::super::views::ChromeMessage;
use super::super::{Action, EditTarget, Page, SettingsUi, SubjectOpen};
use super::interactions::named;
use super::{Fixture, SIZE, click, drawn_text, release, send};
use crate::bundled::{CANDLES, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::charts::{candles_of, your_defaults};
use crate::test_support::{CATALOG_ID, catalog_wasm, kraken_wasm, line_wasm, moving_average_wasm};

/// A fixture whose chart shows BTC and has an average, with its node and the line that draws it.
pub(super) fn with_average(name: &str) -> (Fixture, NodeId, SeriesId) {
    let mut fx = Fixture::new(name);
    fx.host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    fx.host.load_series_plugin(&line_wasm()).unwrap();
    fx.host.set_chart_symbol(fx.chart, "BTC".into()).unwrap();
    let (node, line) = add_drawn(&mut fx, MOVING_AVERAGE);
    (fx, node, line)
}

/// Adds an average of 50 bars by `plugin` to the fixture's chart, with the line that draws it.
pub(super) fn add_drawn(fx: &mut Fixture, plugin: &str) -> (NodeId, SeriesId) {
    let defaults = your_defaults(&fx.host, plugin);
    let add = AddToChart {
        plugin,
        inputs: &Settings::new().with("length", 50i64),
        chart: fx.chart,
        pane: PaneChoice::Price,
        series: LINE,
        your_defaults: defaults.as_your_defaults(),
    };
    let added = fx.app.windows.add_to_chart(&mut fx.host, &add).unwrap();
    (added.node, added.series[0])
}

fn open_subject(subject: Subject) -> ChromeMessage {
    ChromeMessage::Open(Destination::Subject(subject))
}

/// What the row of scopes sends for `destination`.
fn open_place(destination: Destination) -> ChromeMessage {
    ChromeMessage::OpenPlace(destination)
}

/// The candles of the fixture's chart.
pub(super) fn candles(fx: &Fixture) -> Subject {
    let (series, _) = candles_of(fx.host.graph(), fx.chart).unwrap();
    Subject::Series(series)
}

pub(super) fn defaults_of(plugin: &str, variant: Variant) -> LayerTarget {
    LayerTarget {
        plugin: plugin.into(),
        scope: TargetScope::Defaults,
        variant,
    }
}

pub(super) fn page_of(subject: Subject, target: LayerTarget) -> Page {
    Page::Subject {
        subject,
        target,
        view: View::Full,
    }
}

pub(super) fn own_page(fx: &Fixture, subject: Subject) -> Page {
    let stack = fx.host.settings_stack(subject).unwrap();
    page_of(subject, default_target(&stack, subject).unwrap())
}

fn scopes_of(fx: &Fixture, page: &Page) -> Scopes {
    scopes(&fx.host, fx.preferences(), Some(fx.chart), (page, None)).expect("a plugin's page")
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
        ("This chart", open_place(Destination::Subject(candles))),
        (
            "All charts",
            open_place(Destination::Plugin(CANDLES.into())),
        ),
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
    let rules: Vec<&str> = everywhere.rules.iter().map(|(name, _)| &**name).collect();
    assert_eq!(rules, ["1h charts", "BTC charts", "BTC 1h charts"]);
    assert_eq!(everywhere.rules[1].1, change);
    assert_eq!((&everywhere.rule, &here.rule), (&None, &None));
    let rule = scopes_of(&fx, &page_of(candles, btc));
    assert_eq!((rule.shown, rule.rule.as_deref()), (2, Some("BTC charts")));

    // An indicator's page for every chart leads to the only average.
    let averages = Page::Plugin(MOVING_AVERAGE.into());
    let everywhere = scopes_of(&fx, &averages);
    let one = scopes_of(&fx, &own_page(&fx, Subject::Node(average)));
    assert_eq!((everywhere.shown, one.shown), (1, 0));
    assert_eq!(everywhere.places, one.places);
    let page = Destination::Plugin(MOVING_AVERAGE.into());
    assert_eq!(one.places[1].1, open_place(page));

    let of = |page: &Page| scopes(&fx.host, fx.preferences(), None, (page, None));
    assert_eq!(of(&Page::Changed), None);
    for (page, place) in [(Page::App, "App"), (averages, "All charts")] {
        let only = of(&page).expect("a row");
        assert_eq!((only.places, only.place), (Vec::new(), place));
    }
}

#[test]
fn a_plugins_page_says_where_your_defaults_come_from() {
    let (mut fx, ..) = with_average("pages-why-defaults");
    let page = Page::Plugin(MOVING_AVERAGE.into());
    let why = |fx: &Fixture, page: &Page| {
        why_on(&fx.host, fx.preferences(), Some(fx.chart), page)
            .into_iter()
            .map(|entry| (entry.label, entry.winner.value, entry.winner.place))
            .collect::<Vec<_>>()
    };
    let words = |row: [&str; 3]| {
        let [label, value, place] = row.map(str::to_owned);
        (label, value, place)
    };
    let unset = ["Type", "Length", "Source"]
        .into_iter()
        .zip(["EMA", "20 bars", "Close"]);
    let unset: Vec<_> = unset
        .map(|(label, value)| words([label, value, "Default"]))
        .collect();
    assert_eq!(why(&fx, &page), unset);

    let on = [("length", Some(Setting::Int(33)))];
    fx.host
        .set_your_defaults(MOVING_AVERAGE, &Variant::All, &on)
        .unwrap();
    assert_eq!(
        why(&fx, &page)[1],
        words(["Length", "33 bars", "All charts"])
    );
    let entries = why_on(&fx.host, fx.preferences(), Some(fx.chart), &page);
    let covered: Vec<_> = entries[1].covered.iter().map(|one| &*one.value).collect();
    assert_eq!(covered, ["20 bars"]);
    let target = EditTarget::Plugin {
        plugin: MOVING_AVERAGE.into(),
        field: "length".into(),
    };
    assert_eq!(entries[1].winner.reset, Some(target));

    // The candles' page is also the page of the chart's own, so it says what they are.
    let candles = candles(&fx);
    let Page::Subject { target, .. } = own_page(&fx, candles) else {
        panic!("a subject's page");
    };
    let hollow = Some(Setting::Bool(true));
    fx.host.set_layer_value(&target, "hollow", hollow).unwrap();
    let of_candles = why(&fx, &Page::Plugin(CANDLES.into()));
    assert_eq!(of_candles, why(&fx, &own_page(&fx, candles)));
    assert!(of_candles.iter().any(|(_, _, place)| place == "This item"));
    assert_eq!(why(&fx, &Page::App), []);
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
    assert_eq!(label, Some("EMA 50 reset"));

    // A default in the file counts, also where the workspace has no copy of it.
    let schema = plugin_schema(&fx.host, SAMPLE_SOURCE).unwrap().clone();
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
    let page = page_of(Subject::Series(line), target.clone());
    assert_eq!(scopes_of(&fx, &page).reset, None, "all given by the app");
    let orange = Some(Setting::from("#ff8800"));
    fx.host.set_layer_value(&target, "color", orange).unwrap();
    let expected = Some(("Line".to_owned(), target.clone()));
    assert_eq!(scopes_of(&fx, &page).reset, expected);
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![Action::ResetLayer(target)]);
    assert_eq!(scopes_of(&fx, &page).reset, None);
    let resolved = fx.host.resolve_settings(Subject::Series(line)).unwrap();
    assert_eq!(resolved.settings.str("column").unwrap(), "ma");
    assert_ne!(resolved.settings.str("color").unwrap(), "#ff8800");
}

#[test]
fn an_averages_views_are_its_form_its_line_and_why() {
    let (fx, average, line) = with_average("pages-views");
    let (average, line) = (Subject::Node(average), Subject::Series(line));
    // Its own form is still under "Why this value?", whatever the page changes.
    let stay = ChromeMessage::SetWhy(false);
    for (subject, why, shown, form, of_line) in [
        (average, false, 0, stay.clone(), open_subject(line)),
        (line, false, 1, open_subject(average), stay.clone()),
        (average, true, 2, stay.clone(), open_subject(line)),
        (line, true, 2, open_subject(average), stay.clone()),
    ] {
        let expected = vec![
            ("Form".to_owned(), form),
            ("Line".to_owned(), of_line),
            ("Why this value?".to_owned(), ChromeMessage::SetWhy(true)),
        ];
        let found = views(&fx.host, Some(fx.chart), subject, why);
        assert_eq!(found, (expected, shown));
    }
    let (of_candles, shown) = views(&fx.host, Some(fx.chart), candles(&fx), false);
    let labels: Vec<_> = of_candles.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!((labels, shown), (vec!["Form", "Why this value?"], 0));
    let (of_plugin, shown) = plugin_views(true);
    assert_eq!((&of_plugin, shown), (&of_candles, 1));
    assert_eq!(plugin_views(false), (of_plugin, 0));
    let (elsewhere, _) = views(&fx.host, Some(ChartId(999)), average, false);
    assert_eq!(elsewhere.len(), 2, "another chart's lines aren't its");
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
        "its fields, not the window's {}",
        SIZE.height
    );
    let middle = y + height / 2.0;
    #[expect(clippy::cast_precision_loss, reason = "a window's height")]
    let window = SIZE.height as f32;
    assert!((middle - window / 2.0).abs() < 1.0, "centred");
    let form = ui.layout.form;
    assert!(form.height > 60.0, "room for them: {form:?}");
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

/// Another series like `series` on the fixture's chart.
pub(super) fn copy_of(fx: &mut Fixture, series: SeriesId) -> SeriesId {
    let copy = fx.host.graph().series(series).unwrap().clone();
    fx.host.graph_mut().add_series(copy).unwrap()
}

#[test]
fn two_candles_on_one_chart_have_a_page_each() {
    let (mut fx, ..) = with_average("pages-two-candles");
    let (first, _) = candles_of(fx.host.graph(), fx.chart).unwrap();
    let second = copy_of(&mut fx, first);
    let shown = navigation(&fx, &own_page(&fx, Subject::Series(second)));
    let chart = ["Candles", "\u{2003}Candles", "[\u{2003}Candles]", "Line"];
    assert_eq!(shown[2].1, chart);
    let everywhere = scopes_of(&fx, &Page::Plugin(CANDLES.into()));
    assert_eq!(everywhere.places, [], "neither is the one on this chart");
}

#[test]
fn two_lines_of_one_average_go_by_their_columns() {
    let (mut fx, average, line) = with_average("pages-two-lines");
    let second = copy_of(&mut fx, line);
    let Page::Subject { target, .. } = own_page(&fx, Subject::Series(second)) else {
        panic!("a subject's page");
    };
    let other = Some(Setting::from("upper"));
    fx.host.set_layer_value(&target, "column", other).unwrap();
    let page = own_page(&fx, Subject::Series(second));
    assert_eq!(
        scopes_of(&fx, &page).reset,
        None,
        "a reset keeps its column"
    );
    let (views, _) = views(&fx.host, Some(fx.chart), Subject::Node(average), false);
    let labels: Vec<_> = views.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["Form", "Ma", "Upper", "Why this value?"]);
}

/// Adds a line of the prices the candles show, as `line` is otherwise.
pub(super) fn add_price_line(fx: &mut Fixture, line: SeriesId) -> Subject {
    let (candles, _) = candles_of(fx.host.graph(), fx.chart).unwrap();
    let graph = fx.host.graph_mut();
    let mut prices = graph.series(line).unwrap().clone();
    prices.inputs = graph.series(candles).unwrap().inputs.clone();
    Subject::Series(graph.add_series(prices).unwrap())
}

#[test]
fn a_line_of_prices_can_reset_its_column() {
    let (mut fx, _, line) = with_average("pages-price-line");
    let prices = add_price_line(&mut fx, line);
    let Page::Subject { target, .. } = own_page(&fx, prices) else {
        panic!("a subject's page");
    };
    fx.host.set_layer_value(&target, "color", None).unwrap();
    fx.host
        .set_layer_value(&target, "line_style", None)
        .unwrap();
    let high = Some(Setting::from("high"));
    fx.host.set_layer_value(&target, "column", high).unwrap();
    let expected = Some(("Line".to_owned(), target.clone()));
    assert_eq!(scopes_of(&fx, &page_of(prices, target)).reset, expected);
}

#[test]
fn a_source_no_chart_owns_has_values_of_its_own_and_not_this_charts() {
    let (mut fx, average, _) = with_average("pages-shared-source");
    let sample = Subject::Node(fx.sample);
    let everywhere = Page::Plugin(SAMPLE_SOURCE.into());
    let own = own_page(&fx, sample);
    let places = [
        ("This source", open_place(Destination::Subject(sample))),
        (
            "All charts",
            open_place(Destination::Plugin(SAMPLE_SOURCE.into())),
        ),
    ];
    assert_eq!(scopes_of(&fx, &everywhere).places, [], "it has none");
    assert_eq!(scopes_of(&fx, &own).places, places);

    // Its own value wins over the page's, so the page leads to it.
    let Page::Subject { target, .. } = own else {
        panic!("a subject's page");
    };
    let bars = Some(Setting::Int(250));
    fx.host.set_layer_value(&target, "history", bars).unwrap();
    let scopes = scopes_of(&fx, &everywhere);
    assert_eq!((&scopes.places[..], scopes.shown), (&places[..], 1));
    let theme = Theme::new(Mode::Dark);
    let found = search_fields(fx.env(&theme), Some(fx.chart), "initial bars");
    let pages: Vec<_> = found
        .hits
        .iter()
        .map(|hit| (hit.page_name.as_str(), hit.place))
        .collect();
    assert!(pages.contains(&("Sample", "This source")), "{pages:?}");
    let changed = changed_entries(&fx.host, fx.preferences(), Some(fx.chart));
    let rows = changed.0.iter().flat_map(|group| &group.rows);
    let places: Vec<_> = rows
        .filter(|row| row.value == "250 bars")
        .map(|row| &row.place)
        .collect();
    assert_eq!(places, ["This source"]);
    let why = why_entries(&fx.host, sample);
    assert!(why.iter().any(|entry| entry.winner.place == "This source"));
    let why = why_entries(&fx.host, Subject::Node(average));
    let places: Vec<_> = why
        .iter()
        .map(|entry| entry.winner.place.as_str())
        .collect();
    assert_eq!(
        places,
        ["Default", "This item", "Default"],
        "beside its chart"
    );
}

#[test]
fn a_source_is_one_before_any_chart_uses_it() {
    let mut fx = Fixture::new("pages-kraken");
    fx.host.load_plugin(&kraken_wasm(), &[]).unwrap();
    // Someone else's, which only its catalog tells from an indicator.
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let sections = navigation(&fx, &Page::App);
    let (heading, sources) = &sections[4];
    assert_eq!(*heading, Some("Sources"));
    let catalog = display_name(&fx.host, CATALOG_ID);
    for source in ["Kraken", catalog.as_str()] {
        assert!(
            sources.contains(&source.to_owned()),
            "{source}: {sections:?}"
        );
    }
}

#[test]
fn an_object_without_values_has_no_reset_for_your_defaults() {
    let (mut fx, ..) = with_average("pages-reset-own");
    let schema = plugin_schema(&fx.host, CANDLES).unwrap().clone();
    let values = fx.preferences().plugin(CANDLES, &schema);
    let values = values.with("up_body", "#ff8800");
    let preferences = fx.preferences_mut();
    preferences.set_plugin(CANDLES, &schema, values).unwrap();
    let everywhere = scopes_of(&fx, &Page::Plugin(CANDLES.into()));
    assert!(everywhere.reset.is_some());
    let candles = candles(&fx);
    assert_eq!(scopes_of(&fx, &own_page(&fx, candles)).reset, None);
    let btc = defaults_of(CANDLES, Variant::Symbol("BTC".into()));
    assert_eq!(scopes_of(&fx, &page_of(candles, btc)).reset, None);
}

#[test]
fn a_reset_line_gets_a_colour_no_other_line_has() {
    let (mut fx, _, first) = with_average("pages-reset-second");
    let second = super::add_average(&mut fx, &Settings::new().with("length", 100i64));
    let graph = fx.host.graph();
    let (second, _) = graph
        .series_in_order()
        .find(|(_, series)| series.inputs.iter().any(|port| port.node == second))
        .unwrap();
    let Page::Subject { target, .. } = own_page(&fx, Subject::Series(second)) else {
        panic!("a subject's page");
    };
    let page = page_of(Subject::Series(second), target.clone());
    let orange = Some(Setting::from("#ff8800"));
    fx.host.set_layer_value(&target, "color", orange).unwrap();
    fx.app
        .apply_settings_actions(&mut fx.host, fx.window, vec![Action::ResetLayer(target)]);
    assert_eq!(
        scopes_of(&fx, &page).reset,
        None,
        "the app chose its colour"
    );
    let colour = |line| {
        let resolved = fx.host.resolve_settings(Subject::Series(line)).unwrap();
        resolved.settings.str("color").unwrap().to_owned()
    };
    assert_ne!(colour(second), "#ff8800");
    assert_ne!(colour(second), colour(first));
}

#[test]
fn only_the_full_page_has_more_settings() {
    let mut fx = Fixture::new("pages-more");
    fx.host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let schema = plugin_schema(&fx.host, CATALOG_ID).unwrap();
    let settings = schema.defaults().encode().unwrap();
    let defaults = your_defaults(&fx.host, CATALOG_ID);
    let defaults = defaults.as_your_defaults();
    let node = fx.host.add_node(CATALOG_ID, settings, defaults).unwrap();
    let full = own_page(&fx, Subject::Node(node));
    assert_eq!(advanced_fields(&fx.host, &full), 1);
    let Page::Subject {
        subject, target, ..
    } = full
    else {
        panic!("a subject's page");
    };
    let quick = Page::Subject {
        subject,
        target,
        view: View::Primary,
    };
    assert_eq!(advanced_fields(&fx.host, &quick), 0);
    let plugin = |id: &str| advanced_fields(&fx.host, &Page::Plugin(id.into()));
    assert_eq!((plugin(CATALOG_ID), plugin(CANDLES)), (1, 6));
    assert_eq!(advanced_fields(&fx.host, &Page::App), 0);
}
