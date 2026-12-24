//! Tests of adding RSI: in a pane of its own, drawn with its levels, and gone in one undo.

use std::path::Path;

use achart_core::{NodeId, SeriesId, Setting, Settings};
use achart_desktop::{
    Host, LayerTarget, MultiWindowApp as _, PaletteAction, PaletteEffect, Subject, TargetScope,
    Variant, WindowKey,
};
use achart_draw::input::{NamedKey, TextEvent};
use achart_host::SettingsCodec as _;
use achart_host::palette::{PanePlace, PlanStep};
use achart_palette::check_plan;

use super::{add, app_with_average, chart_of, draws_text, rest_on_row};
use crate::app::palette::series_style;
use crate::app::tests::press;
use crate::app::{AChart, PALETTE, PALETTE_ADD};
use crate::bundled::{LINE, MOVING_AVERAGE, OSCILLATOR, RSI};
use crate::settings_ui::catalog::subject_title;
use crate::settings_ui::{Action, SettingsUi};
use crate::test_support::{
    empty_folder, line_wasm, moving_average_wasm, named_key_press, oscillator_wasm, redo, rsi_wasm,
    undo,
};
use crate::workspace;

/// The app with averages, RSI and the oscillator that draws it.
pub(super) fn app_with_rsi(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host, window) = app_with_average(folder);
    host.load_plugin(&rsi_wasm(), &[]).unwrap();
    host.load_series_plugin(&oscillator_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    (app, host, window)
}

/// One added line: the kind of series, the column it draws, its colour and its pane's place from
/// the top.
pub(super) type Added = (String, String, String, usize);

/// The lines that draw an indicator on `window`'s chart, in order.
pub(super) fn added(app: &AChart, host: &Host, window: WindowKey) -> Vec<Added> {
    let chart = chart_of(app, window);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let panes = layout.chart(chart).unwrap().panes.panes();
    let read = |id: SeriesId| {
        let series = host.graph().series(id)?;
        let is_added = !host.graph().inputs(series.inputs.first()?.node)?.is_empty();
        let settings = Settings::decode(&series.settings).ok()?;
        let pane = panes
            .iter()
            .position(|pane| pane.id == series.placements[0].pane)?;
        is_added.then(|| {
            let text = |field: &str| settings.str(field).unwrap().to_owned();
            (series.kind.clone(), text("column"), text("color"), pane)
        })
    };
    series_style::series_on(host, chart)
        .into_iter()
        .filter_map(read)
        .collect()
}

pub(super) fn line(kind: &str, column: &str, color: &str, pane: usize) -> Added {
    (kind.into(), column.into(), color.into(), pane)
}

/// How many panes `window`'s chart has, and the share of its height the last takes.
pub(super) fn panes(app: &AChart, window: WindowKey) -> (usize, f64) {
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let panes = layout.chart(chart_of(app, window)).unwrap().panes.panes();
    let whole: f64 = panes.iter().map(|pane| pane.height).sum();
    (panes.len(), panes.last().unwrap().height / whole)
}

/// The node of the RSI on `window`'s chart.
pub(super) fn rsi_node(app: &AChart, host: &Host, window: WindowKey) -> NodeId {
    let line = series_style::series_on(host, chart_of(app, window))
        .into_iter()
        .find(|&id| host.graph().series(id).unwrap().kind == OSCILLATOR);
    host.graph().series(line.unwrap()).unwrap().inputs[0].node
}

#[test]
fn rsi_opens_under_the_price_in_the_first_colour_and_goes_in_one_undo() {
    let folder = empty_folder("palette-rsi");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "ema 50");
    let averages = [
        line(LINE, "ma", "{color.line}", 0),
        line(LINE, "ma", "{color.series-2}", 0),
    ];
    assert_eq!(added(&app, &host, window), averages);
    assert_eq!(panes(&app, window).0, 1);

    add(&mut app, &mut host, window, "rsi 14");
    let with_rsi = [
        averages[0].clone(),
        averages[1].clone(),
        line(OSCILLATOR, "rsi", "{color.line}", 1),
    ];
    assert_eq!(added(&app, &host, window), with_rsi);
    let (count, share) = panes(&app, window);
    assert_eq!(count, 2);
    assert!(
        (share - 0.25).abs() < 1e-9,
        "a quarter of the height: {share}"
    );
    assert_eq!(host.graph().undo_label(), Some("RSI 14 added"));
    assert!(draws_text(&mut app, &mut host, window, "RSI 14 added"));

    undo(&mut host, &mut app.windows);
    assert_eq!(added(&app, &host, window), averages, "one step");
    assert_eq!(panes(&app, window).0, 1, "and the pane with it");
    redo(&mut host, &mut app.windows);
    assert_eq!(added(&app, &host, window), with_rsi);
    assert_eq!(panes(&app, window).0, 2);
}

#[test]
fn two_lines_in_one_pane_differ_and_one_in_a_pane_of_its_own_starts_again() {
    let folder = empty_folder("palette-rsi-two");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "rsi 14");
    add(&mut app, &mut host, window, "rsi 7");
    // Named by the user, over the price, where the average is.
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 21 price pane");
    let expected = [
        line(OSCILLATOR, "rsi", "{color.line}", 1),
        line(OSCILLATOR, "rsi", "{color.line}", 2),
        line(LINE, "ma", "{color.line}", 0),
        line(OSCILLATOR, "rsi", "{color.series-2}", 0),
    ];
    assert_eq!(added(&app, &host, window), expected);
}

#[test]
fn a_preview_shows_the_pane_and_takes_it_back() {
    let folder = empty_folder("palette-rsi-preview");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "rsi");
    assert!(app.palette.layer.is_previewing(), "the form is open");
    let expected = [line(OSCILLATOR, "rsi", "{color.line}", 1)];
    assert_eq!(added(&app, &host, window), expected);
    let escape = named_key_press(NamedKey::Escape);
    press(&mut app, &mut host, window, &escape);
    app.close_palette(&mut host);
    assert_eq!(added(&app, &host, window), []);
    assert_eq!(panes(&app, window).0, 1);
}

#[test]
fn rsi_is_found_by_its_name_what_it_stands_for_and_what_it_is() {
    let folder = empty_folder("palette-rsi-search");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    for scope in [PALETTE, PALETTE_ADD] {
        for query in ["rsi", "relative strength", "oscillator"] {
            assert!(app.run_command(&mut host, window, scope));
            let text = TextEvent::Commit(query.into());
            app.text(&mut host, window, text).unwrap();
            let row = app.palette.layer.palette().selected_row().unwrap();
            assert!(
                matches!(&row.action, PaletteAction::OpenAddForm { plugin, place, .. }
                    if plugin == RSI && *place == PanePlace::New),
                "{scope} {query}: {row:?}"
            );
            app.close_palette(&mut host);
        }
    }
}

#[test]
fn without_the_oscillator_a_plain_line_draws_rsi() {
    let folder = empty_folder("palette-rsi-line");
    let (mut app, mut host, window) = app_with_average(&folder);
    host.load_plugin(&rsi_wasm(), &[]).unwrap();
    add(&mut app, &mut host, window, "rsi 14");
    let expected = [line(LINE, "rsi", "{color.line}", 1)];
    assert_eq!(added(&app, &host, window), expected);
}

#[test]
fn a_plan_draws_rsi_with_its_levels_only_when_it_adds_nothing_else() {
    let folder = empty_folder("palette-rsi-plan");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    let step = |plugin: &str, place| PlanStep::Add {
        plugin: plugin.into(),
        inputs: Settings::new(),
        place,
    };
    let rsi = step(RSI, PanePlace::New);
    let average = step(MOVING_AVERAGE, PanePlace::Price);
    for (steps, kinds) in [
        (vec![rsi.clone()], vec![OSCILLATOR]),
        // The engine draws a plan's adds with one kind of series, and a line fits both.
        (vec![rsi, average], vec![LINE, LINE]),
    ] {
        assert!(app.run_command(&mut host, window, PALETTE_ADD));
        let checked = check_plan(&steps, &app.palette.plans.environment());
        let run = PaletteEffect::RunPlan {
            steps: checked.steps,
            undo_title: "Plan".into(),
        };
        assert!(app.apply_palette_effects(&mut host, window, vec![run]));
        let drawn: Vec<_> = added(&app, &host, window)
            .into_iter()
            .map(|(kind, ..)| kind)
            .collect();
        assert_eq!(drawn, kinds);
        undo(&mut host, &mut app.windows);
    }
}

#[test]
fn rsi_goes_by_its_length_and_a_reset_keeps_its_line() {
    let folder = empty_folder("palette-rsi-names");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "rsi 7");
    let before = added(&app, &host, window);
    let node = Subject::Node(rsi_node(&app, &host, window));
    assert_eq!(subject_title(&host, node), "RSI 7");
    let chart = chart_of(&app, window);
    app.settings = Some(SettingsUi::open_full(window, Some(chart)));
    app.apply_settings_actions(&mut host, window, vec![Action::ResetChart(chart)]);
    assert_eq!(subject_title(&host, node), "RSI 14");
    assert_eq!(added(&app, &host, window), before);
}

#[test]
fn a_reset_of_rsi_leaves_its_levels_and_one_of_its_line_takes_them_back() {
    let folder = empty_folder("palette-rsi-reset");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "rsi 7");
    let node = rsi_node(&app, &host, window);
    let line = series_style::series_on(&host, chart_of(&app, window))
        .into_iter()
        .find(|&id| host.graph().series(id).unwrap().kind == OSCILLATOR)
        .unwrap();
    let own = |plugin: &str, scope| LayerTarget {
        plugin: plugin.into(),
        scope,
        variant: Variant::All,
    };
    let form = own(RSI, TargetScope::Node(node));
    let line_view = own(OSCILLATOR, TargetScope::Series(line));
    host.set_layer_value(&line_view, "overbought", Some(Setting::Int(80)))
        .unwrap();
    app.settings = Some(SettingsUi::open_full(window, Some(chart_of(&app, window))));
    let read = |host: &Host| {
        let length = host.resolve_settings(Subject::Node(node)).unwrap();
        let level = host.resolve_settings(Subject::Series(line)).unwrap();
        let length = length.settings.int("length").unwrap();
        (length, level.settings.int("overbought").unwrap())
    };
    assert_eq!(read(&host), (7, 80));
    app.apply_settings_actions(&mut host, window, vec![Action::ResetLayer(form)]);
    assert_eq!(
        read(&host),
        (14, 80),
        "the Form page doesn't show the levels"
    );
    app.apply_settings_actions(&mut host, window, vec![Action::ResetLayer(line_view)]);
    assert_eq!(read(&host), (14, 70));
}

#[test]
fn a_workspace_with_rsi_opens_again_with_its_pane_also_without_the_oscillator() {
    let folder = empty_folder("palette-rsi-reopen");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let before = (added(&app, &host, window), panes(&app, window));
    host.save_workspace(&folder, &app.windows.saved()).unwrap();

    // The save without it keeps the series for the next time it is there.
    for has_oscillator in [true, false, true] {
        let mut again = crate::test_support::host_with_sample(&folder);
        again.load_series_plugin(&line_wasm()).unwrap();
        if has_oscillator {
            again.load_series_plugin(&oscillator_wasm()).unwrap();
        }
        for plugin in [moving_average_wasm(), rsi_wasm()] {
            again.load_plugin(&plugin, &[]).unwrap();
        }
        let access = crate::in_use::Access::Free;
        let named = workspace::Location::Named;
        let started = workspace::open(&mut again, &folder, access, named).unwrap();
        let bars = crate::test_support::bars();
        let mut dialogs = achart_desktop::Dialogs::new();
        let (windows, _) = crate::open_windows(&mut again, &started, &bars, &mut dialogs).unwrap();
        app.windows = windows;
        let window = app.windows.keys()[0];
        let opened = (added(&app, &again, window), panes(&app, window));
        assert_eq!(opened, before, "oscillator: {has_oscillator}");
        again.save_workspace(&folder, &app.windows.saved()).unwrap();
    }
}

#[test]
fn rsi_added_from_a_row_that_showed_has_its_levels() {
    let folder = empty_folder("palette-rsi-rested");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    // `rsi` opens the form for its inputs, which takes over what the row showed.
    for (query, enters, from) in [("rsi 14", 1, 1), ("rsi", 2, 100)] {
        assert!(app.run_command(&mut host, window, PALETTE_ADD));
        app.text(&mut host, window, TextEvent::Commit(query.into()))
            .unwrap();
        rest_on_row(&mut app, &mut host, from);
        let shown = [line(OSCILLATOR, "rsi", "{color.line}", 1)];
        assert_eq!(
            added(&app, &host, window),
            shown,
            "{query} as its row shows"
        );
        for _ in 0..enters {
            press(
                &mut app,
                &mut host,
                window,
                &named_key_press(NamedKey::Enter),
            );
        }
        assert!(!app.palette.layer.is_open(), "{query} is added");
        assert_eq!(added(&app, &host, window), shown, "{query}");
        assert_eq!(host.graph().undo_label(), Some("RSI 14 added"));
        undo(&mut host, &mut app.windows);
        assert_eq!(added(&app, &host, window), []);
    }
}
