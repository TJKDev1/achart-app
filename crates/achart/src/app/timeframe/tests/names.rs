//! That a chart's name never changes without its bars: in a link group, with its source's plugin
//! removed, and over the steps that only changed a name.

use achart_core::{ChartId, Owner, Settings};
use achart_desktop::{
    AddToChart, Host, LayerTarget, LogicalSize, ManagerRequest, MultiWindowApp as _, PaneChoice,
    ShellEffect, TargetScope, Variant, WindowKey,
};
use achart_host::SettingsCodec as _;
use achart_view::LinkGroup;

use super::{both, chart_in, pick, show_catalog, show_kraken, shown, split};
use crate::app::{AChart, REDO, UNDO};
use crate::bundled::{KRAKEN_SOURCE, LINE, MOVING_AVERAGE, SAMPLE_SOURCE};
use crate::charts;
use crate::settings_ui::{Action, Change, EditTarget};
use crate::test_support::{app_without, empty_folder, find_text_origin, full_app};
use crate::workspace;

/// The symbol `chart` says it shows, the timeframe it says, and the one its source loads.
fn all(host: &Host, chart: ChartId) -> (String, (String, String)) {
    let symbol = host.graph().chart(chart).unwrap().symbol.clone();
    (symbol, shown(host, chart))
}

fn says(host: &Host, chart: ChartId) -> &str {
    &host.graph().chart(chart).unwrap().timeframe
}

fn symbol(host: &Host, chart: ChartId) -> &str {
    &host.graph().chart(chart).unwrap().symbol
}

/// Changes only what `chart` says its timeframe is, as the engine does before it asks the app, and
/// as earlier versions left it.
fn only_name(app: &mut AChart, host: &mut Host, (window, chart): (WindowKey, ChartId), name: &str) {
    let old = app.windows.set_timeframe(host, window, chart, name);
    assert!(old.unwrap().is_some(), "it's another one");
}

fn remove(app: &mut AChart, host: &mut Host, window: WindowKey, id: &str) {
    app.change_bundled(host, window, ManagerRequest::RemoveBundled(id.into()));
}

fn restore(app: &mut AChart, host: &mut Host, window: WindowKey, id: &str) {
    app.change_bundled(host, window, ManagerRequest::RestoreBundled(id.into()));
}

#[test]
fn linked_charts_keep_their_names_while_one_changes_its_timeframe() {
    let folder = empty_folder("names-linked");
    let (mut app, mut host, window) = full_app(&folder);
    let btc = chart_in(&app, window);
    let eth = split(&mut app, &mut host, window, btc);
    let sample = split(&mut app, &mut host, window, btc);
    show_kraken(&app, &mut host, window, btc, "BTC/USD");
    show_kraken(&app, &mut host, window, eth, "ETH/USD");
    for chart in [btc, eth, sample] {
        app.windows
            .set_link_group(&mut host, window, chart, Some(LinkGroup(1)))
            .unwrap();
    }
    let on_show = |host: &Host| [btc, eth, sample].map(|chart| all(host, chart));
    let before = [
        ("BTC/USD".into(), both("1h")),
        ("ETH/USD".into(), both("1h")),
        ("SAMPLE".into(), both("1h")),
    ];
    assert_eq!(on_show(&host), before);

    // Kraken has weeks, and the sample hasn't.
    pick(&mut app, &mut host, window, btc, "1w");
    let mut weekly = before.clone();
    weekly[0].1 = both("1w");
    assert_eq!(on_show(&host), weekly);
    pick(&mut app, &mut host, window, sample, "1w");
    assert_eq!(on_show(&host), weekly, "the one that lacks it stays too");
    // Every source here has 4 hours.
    pick(&mut app, &mut host, window, sample, "4h");
    weekly[2].1 = both("4h");
    assert_eq!(on_show(&host), weekly);

    for _ in 0..2 {
        assert!(app.run_command(&mut host, window, UNDO));
    }
    assert_eq!(on_show(&host), before);
}

#[test]
fn a_name_that_cant_be_taken_back_loads_nothing() {
    let folder = empty_folder("names-stuck");
    let (mut app, mut host, window) = full_app(&folder);
    let btc = chart_in(&app, window);
    let eth = split(&mut app, &mut host, window, btc);
    show_kraken(&app, &mut host, window, btc, "BTC/USD");
    show_kraken(&app, &mut host, window, eth, "ETH/USD");
    for chart in [btc, eth] {
        app.windows
            .set_link_group(&mut host, window, chart, Some(LinkGroup(1)))
            .unwrap();
    }
    // The step also changed your defaults, and their file can't be written when it's taken back.
    host.graph_mut().begin_group();
    let length = [("length", Some(9_i64.into()))];
    host.set_your_defaults(MOVING_AVERAGE, &Variant::All, &length)
        .unwrap();
    only_name(&mut app, &mut host, (window, btc), "4h");
    host.graph_mut().end_group();
    let file = crate::preferences::of(&host).path().to_owned();
    std::fs::write(file, "this isn't = = TOML").unwrap();

    let old = "1h".to_owned();
    let effect = ShellEffect::TimeframeChanged {
        window,
        chart: btc,
        old,
    };
    assert!(app.apply_shell_effect(&mut host, effect));
    assert_eq!(all(&host, btc), ("BTC/USD".into(), both("1h")));
    assert_eq!(all(&host, eth), ("ETH/USD".into(), both("1h")));
}

#[test]
fn a_value_for_one_timeframe_goes_when_a_chart_leaves_it() {
    let folder = empty_folder("names-rule");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let beside = split(&mut app, &mut host, window, chart);
    pick(&mut app, &mut host, window, beside, "4h");
    let saved = charts::your_defaults(&host, MOVING_AVERAGE);
    let averages = [chart, beside].map(|chart| {
        let add = AddToChart {
            plugin: MOVING_AVERAGE,
            inputs: &Settings::new(),
            chart,
            pane: PaneChoice::Price,
            series: LINE,
            your_defaults: saved.as_your_defaults(),
        };
        app.windows.add_to_chart(&mut host, &add).unwrap().node
    });
    let hourly = LayerTarget {
        plugin: MOVING_AVERAGE.into(),
        scope: TargetScope::Defaults,
        variant: Variant::Both {
            symbol: "SAMPLE".into(),
            timeframe: "1h".into(),
        },
    };
    let set = Action::Edit {
        target: EditTarget::Layer {
            target: hourly,
            field: "length".into(),
        },
        change: Change::Set(9_i64.into()),
    };
    app.apply_settings_actions(&mut host, window, vec![set]);
    let lengths = |host: &Host| {
        averages.map(|node| {
            let settings = &host.graph().description(node).unwrap().settings;
            Settings::decode(settings).unwrap().int("length").unwrap()
        })
    };
    let names = |host: &Host| [chart, beside].map(|chart| shown(host, chart));
    assert_eq!(lengths(&host), [9, 20], "only the chart it names");

    pick(&mut app, &mut host, window, chart, "4h");
    assert_eq!(lengths(&host), [20, 20]);
    assert_eq!(names(&host), [both("4h"), both("4h")]);
    pick(&mut app, &mut host, window, beside, "1h");
    assert_eq!(lengths(&host), [20, 9]);
    assert_eq!(names(&host), [both("4h"), both("1h")]);
    for _ in 0..2 {
        assert!(app.run_command(&mut host, window, UNDO));
    }
    assert_eq!(lengths(&host), [9, 20]);
    assert_eq!(names(&host), [both("1h"), both("4h")]);
}

#[test]
fn redo_passes_over_a_timeframe_refused_without_its_plugin() {
    let folder = empty_folder("names-refused");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    show_kraken(&app, &mut host, window, chart, "BTC/USD");
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    pick(&mut app, &mut host, window, chart, "4h");
    assert_eq!(says(&host, chart), "1h");
    assert!(!app.run_command(&mut host, window, REDO), "nothing to redo");
    assert_eq!(says(&host, chart), "1h");
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(shown(&host, chart), both("1h"));

    // Nothing can tell what timeframe this source loads, so the step alone says it's no user's.
    show_catalog(&mut app, &mut host, window, chart);
    pick(&mut app, &mut host, window, chart, "4h");
    assert!(!app.run_command(&mut host, window, REDO), "nothing to redo");
    assert_eq!(says(&host, chart), "1m");
    assert!(app.run_command(&mut host, window, UNDO));
    assert_eq!(all(&host, chart), ("BTC/USD".into(), both("1h")));
}

#[test]
fn a_timeframe_loaded_before_its_plugin_went_still_undoes() {
    let folder = empty_folder("names-undo-removed");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    show_kraken(&app, &mut host, window, chart, "BTC/USD");
    pick(&mut app, &mut host, window, chart, "4h");
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    for (command, timeframe) in [(UNDO, "1h"), (REDO, "4h"), (UNDO, "1h")] {
        assert!(app.run_command(&mut host, window, command));
        assert_eq!(says(&host, chart), timeframe);
        assert_eq!(symbol(&host, chart), "BTC/USD", "one step");
    }
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(shown(&host, chart), both("1h"));
}

#[test]
fn a_restore_puts_a_wrong_name_right() {
    let folder = empty_folder("names-restore");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    show_kraken(&app, &mut host, window, chart, "BTC/USD");
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    only_name(&mut app, &mut host, (window, chart), "4h");
    app.save_leaving(&mut host).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(shown(&host, chart), both("1h"));
    assert!(app.run_command(&mut host, window, UNDO));
    assert_eq!(shown(&host, chart), both("1h"), "no undo leads back to it");
    drop((app, host));

    // The same for a workspace that opened without the plugin.
    let (mut app, mut host, window) = app_without(&folder, &[KRAKEN_SOURCE]);
    assert_eq!(says(&host, chart), "4h", "nothing can tell yet");
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(shown(&host, chart), both("1h"));
}

#[test]
fn a_copied_source_leaves_the_old_one_to_a_chart_that_draws_it() {
    let folder = empty_folder("names-owner");
    let (mut app, mut host, window) = full_app(&folder);
    let first = chart_in(&app, window);
    let sample = charts::bars_of(host.graph(), first).unwrap().node;
    let node = |host: &Host, chart| charts::bars_of(host.graph(), chart).unwrap().node;
    let second = split(&mut app, &mut host, window, first);
    pick(&mut app, &mut host, window, first, "4h");
    assert_eq!(host.graph().owner(sample), None, "still every chart's");
    let shared = node(&host, first);
    let third = split(&mut app, &mut host, window, first);
    assert_eq!(node(&host, third), shared);
    pick(&mut app, &mut host, window, first, "1d");
    assert_eq!(host.graph().owner(shared), Some(Owner::Chart(third)));
    let own = Some(Owner::Chart(first));
    assert_eq!(host.graph().owner(node(&host, first)), own);

    app.apply_settings_actions(&mut host, window, vec![Action::ResetChart(first)]);
    assert_eq!(shown(&host, first), both("1h"), "back to its default");
    assert_eq!(shown(&host, third), both("4h"), "another chart's bars");

    show_catalog(&mut app, &mut host, window, first);
    let drawn = [second, third].map(|chart| node(&host, chart));
    let samples = host.graph().descriptions();
    let samples = samples.filter(|(_, description)| description.kind == SAMPLE_SOURCE);
    for (source, _) in samples {
        assert!(drawn.contains(&source), "{source} runs for nothing");
    }
}

/// The app with two charts of the sample that earlier versions left with these steps: the first named
/// 4h alone, two new symbols for the other one, and the name put right again. Returns the charts too.
fn after_older_steps(folder: &std::path::Path) -> (AChart, Host, WindowKey, [ChartId; 2]) {
    let (mut app, mut host, window) = full_app(folder);
    let chart = chart_in(&app, window);
    let beside = split(&mut app, &mut host, window, chart);
    only_name(&mut app, &mut host, (window, chart), "4h");
    for name in ["FIRST", "SECOND"] {
        host.graph_mut().begin_group_with_label(name);
        host.set_chart_symbol(beside, name.into()).unwrap();
        host.graph_mut().end_group();
    }
    only_name(&mut app, &mut host, (window, chart), "1h");
    (app, host, window, [chart, beside])
}

/// Undoes the two symbols of [`after_older_steps`], and checks that each is one undo that says so
/// and leaves the first chart's name right. `redoes` says which of them can be redone, and so offer
/// it: not one after which the app had to put the name right itself.
#[track_caller]
fn undo_both_symbols(
    app: &mut AChart,
    host: &mut Host,
    window: WindowKey,
    [chart, beside]: [ChartId; 2],
    redoes: [bool; 2],
) {
    let undone = [("Undone: SECOND", "FIRST"), ("Undone: FIRST", "SAMPLE")];
    for ((toast, left), redoes) in undone.into_iter().zip(redoes) {
        assert!(app.run_command(host, window, UNDO));
        assert_eq!(symbol(host, beside), left);
        assert_eq!(all(host, chart), ("SAMPLE".into(), both("1h")));
        let size = LogicalSize::new(1400, 800);
        let drawn = app.draw(host, window, size).unwrap();
        assert!(find_text_origin(&drawn, toast).is_some(), "{toast}");
        let offers = find_text_origin(&drawn, "Redo").is_some();
        assert_eq!(offers, redoes, "{toast}");
        assert_eq!(host.graph().can_redo(), redoes, "{toast}");
    }
}

#[test]
fn undo_among_older_steps_takes_back_one_and_keeps_the_name_right() {
    let folder = empty_folder("names-older");
    let (mut app, mut host, window, charts) = after_older_steps(&folder);
    undo_both_symbols(&mut app, &mut host, window, charts, [false, true]);
    // The last undo ended at the right name without an edit, which would have dropped the redo.
    assert!(app.run_command(&mut host, window, REDO));
    assert_eq!(symbol(&host, charts[1]), "FIRST");
    assert_eq!(shown(&host, charts[0]), both("1h"));
}

#[test]
fn undo_of_bars_takes_back_the_name_an_older_step_gave_them() {
    let folder = empty_folder("names-before-bars");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    only_name(&mut app, &mut host, (window, chart), "4h");
    let node = workspace::sample_node(&host).unwrap();
    let sample = super::super::own_layer(SAMPLE_SOURCE, node);
    host.graph_mut().begin_group_with_label("BARS");
    let bars = Some("4h".into());
    host.set_layer_value(&sample, "interval", bars).unwrap();
    host.graph_mut().end_group();
    assert_eq!(shown(&host, chart), both("4h"));

    assert!(app.run_command(&mut host, window, UNDO), "a step went");
    assert_eq!(shown(&host, chart), both("1h"));
    let size = LogicalSize::new(1400, 800);
    let drawn = app.draw(&mut host, window, size).unwrap();
    assert!(find_text_origin(&drawn, "Undone: BARS").is_some());
    assert!(!app.run_command(&mut host, window, UNDO), "nothing is left");
}

#[test]
fn a_name_for_the_bars_a_chart_has_is_a_step_of_the_users() {
    let folder = empty_folder("names-first");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    only_name(&mut app, &mut host, (window, chart), "");
    pick(&mut app, &mut host, window, chart, "1h");
    assert_eq!(shown(&host, chart), both("1h"));
    for (command, name) in [(UNDO, ""), (REDO, "1h")] {
        assert!(app.run_command(&mut host, window, command), "a step went");
        assert_eq!(shown(&host, chart), (name.into(), "1h".into()));
    }
}

#[test]
fn undo_goes_on_where_the_history_lost_the_oldest_step() {
    let folder = empty_folder("names-trimmed");
    let (mut app, mut host, window, charts) = after_older_steps(&folder);
    host.graph_mut().set_undo_limit(3);
    undo_both_symbols(&mut app, &mut host, window, charts, [false, false]);
    assert!(!app.run_command(&mut host, window, UNDO), "nothing is left");
    assert_eq!(symbol(&host, charts[1]), "SAMPLE");
    assert_eq!(shown(&host, charts[0]), both("1h"));
}
