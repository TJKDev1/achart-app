mod bars;
mod names;

use achart_chart::ChartView;
use achart_core::{ChartId, Setting, Settings};
use achart_desktop::{Host, LayerTarget, NewChart, ShellEffect, TargetScope, Variant, WindowKey};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};
use achart_host::settings_schema::{Field, FieldKind};
use achart_view::{Beside, Direction, Place};

use super::count_and_unit;
use crate::app::tests::app;
use crate::app::{AChart, settings};
use crate::test_support::{
    CATALOG_ID, add_kraken, catalog_wasm, empty_folder, kraken_wasm, redo, undo,
};
use crate::{charts, workspace};

/// Sets the timeframe of `chart` as a shell does.
fn pick(app: &mut AChart, host: &mut Host, window: WindowKey, chart: ChartId, timeframe: &str) {
    let old = app
        .windows
        .set_timeframe(host, window, chart, timeframe)
        .unwrap()
        .expect("it's another one");
    let effect = ShellEffect::TimeframeChanged { window, chart, old };
    assert!(app.apply_shell_effect(host, effect), "the window draws");
}

/// What `chart` says its timeframe is, and the one its source loads.
fn shown(host: &Host, chart: ChartId) -> (String, String) {
    let node = charts::bars_of(host.graph(), chart).unwrap().node;
    let settings = &host.graph().description(node).unwrap().settings;
    let settings = Settings::decode(settings).unwrap();
    (
        host.graph().chart(chart).unwrap().timeframe.clone(),
        settings.str("interval").unwrap().to_owned(),
    )
}

fn both(timeframe: &str) -> (String, String) {
    (timeframe.into(), timeframe.into())
}

fn chart_in(app: &AChart, window: WindowKey) -> ChartId {
    app.windows.window(window).unwrap().focus().unwrap()
}

/// Splits `chart` as the shell does, and returns the new chart, which draws the same source.
fn split(app: &mut AChart, host: &mut Host, window: WindowKey, chart: ChartId) -> ChartId {
    let beside = Beside {
        next_to: chart,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let empty = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    let new = app.windows.split(host, window, beside, empty).unwrap();
    let effect = ShellEffect::ChartSplit {
        window,
        chart: new,
        from: chart,
    };
    app.apply_shell_effect(host, effect);
    new
}

/// Gives `chart` Kraken's bars of `pair` in an hour, as an entry of its catalog does.
fn show_kraken(app: &AChart, host: &mut Host, window: WindowKey, chart: ChartId, pair: &str) {
    if !crate::bundled::is_loaded(host, crate::bundled::KRAKEN_SOURCE) {
        host.load_plugin(&kraken_wasm(), &[]).unwrap();
    }
    let node = add_kraken(host);
    let own = LayerTarget {
        plugin: crate::bundled::KRAKEN_SOURCE.into(),
        scope: TargetScope::Node(node),
        variant: Variant::All,
    };
    host.set_layer_value(&own, "pair", Some(pair.into()))
        .unwrap();
    let owner = Some(achart_core::Owner::Chart(chart));
    host.graph_mut().set_owner(node, owner).unwrap();
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(host.graph_mut(), &app.bars, chart, layout, node).unwrap();
    host.set_chart_symbol(chart, pair.into()).unwrap();
    charts::name_timeframes(host, &[chart]).unwrap();
}

/// Opens an entry of the catalog test plugin on `chart`, whose bars are a minute long. No setting of
/// that source answers to "timeframe".
fn show_catalog(app: &mut AChart, host: &mut Host, window: WindowKey, chart: ChartId) {
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let one_minute = Timeframe {
        count: 1,
        unit: TimeUnit::Minutes,
        settings: Settings::new().with("minutes", 1_i64),
    };
    let picked = charts::Picked {
        plugin: CATALOG_ID.into(),
        entry: Entry {
            id: "SYM001".into(),
            title: "SYM001".into(),
            detail: String::new(),
            kind: EntryKind::Symbol("SYM001".into()),
            settings: Settings::new().with("symbol", "SYM001"),
            timeframes: vec![one_minute],
        },
        timeframe: None,
        window,
        chart,
    };
    charts::open(host, &mut app.windows, &app.bars, &picked, &[]).unwrap();
}

#[test]
fn a_picked_timeframe_loads_its_bars_in_one_step() {
    let folder = empty_folder("timeframe-sample");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = chart_in(&app, window);
    assert_eq!(shown(&host, chart), both("1h"), "a new chart says it too");
    let beside = split(&mut app, &mut host, window, chart);
    assert_eq!(shown(&host, beside), both("1h"));

    pick(&mut app, &mut host, window, chart, "4h");
    assert_eq!(shown(&host, chart), both("4h"));
    assert_eq!(
        shown(&host, beside),
        both("1h"),
        "the other keeps the sample"
    );
    assert_eq!(host.graph().undo_label(), Some("Timeframe changed"));
    undo(&mut host, &mut app.windows);
    assert_eq!(shown(&host, chart), both("1h"));
    assert_eq!(shown(&host, beside), both("1h"));
    redo(&mut host, &mut app.windows);
    assert_eq!(shown(&host, chart), both("4h"));
}

#[test]
fn a_chart_that_shares_a_catalogs_source_gets_its_own() {
    let folder = empty_folder("timeframe-kraken");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = chart_in(&app, window);
    show_kraken(&app, &mut host, window, chart, "ETH/USD");
    let beside = split(&mut app, &mut host, window, chart);
    let pair = |host: &Host, chart| {
        let node = charts::bars_of(host.graph(), chart).unwrap().node;
        let settings = &host.graph().description(node).unwrap().settings;
        let settings = Settings::decode(settings).unwrap();
        settings.str("pair").unwrap().to_owned()
    };
    for (picked, timeframe) in [(beside, "1d"), (chart, "1w")] {
        pick(&mut app, &mut host, window, picked, timeframe);
        assert_eq!(shown(&host, picked), both(timeframe));
        assert_eq!(pair(&host, picked), "ETH/USD", "the same market");
        assert_eq!(host.graph().chart(picked).unwrap().symbol, "ETH/USD");
        assert_eq!(host.graph().undo_label(), Some("Timeframe changed"));
    }
    assert_eq!(shown(&host, beside), both("1d"), "the other keeps its own");
    undo(&mut host, &mut app.windows);
    assert_eq!(shown(&host, chart), both("1h"));
    undo(&mut host, &mut app.windows);
    assert_eq!(shown(&host, beside), both("1h"));
}

#[test]
fn a_timeframe_the_source_lacks_leaves_the_chart_as_it_is() {
    let folder = empty_folder("timeframe-none");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let chart = chart_in(&app, window);
    let label = host.graph().undo_label().map(str::to_owned);
    pick(&mut app, &mut host, window, chart, "1w");
    assert_eq!(shown(&host, chart), both("1h"));
    assert_eq!(
        host.graph().undo_label(),
        label.as_deref(),
        "nothing to undo"
    );
    let size = achart_desktop::LogicalSize::new(800, 600);
    let drawn = crate::app::MultiWindowApp::draw(&mut app, &mut host, window, size).unwrap();
    let says = |command: &achart_draw::Command| matches!(command, achart_draw::Command::Text { content, .. } if content == "No such timeframe");
    assert!(drawn.iter().any(says));

    // A source without the setting has no timeframe to pick either.
    show_catalog(&mut app, &mut host, window, chart);
    pick(&mut app, &mut host, window, chart, "4h");
    assert_eq!(host.graph().chart(chart).unwrap().timeframe, "1m");
}

#[test]
fn a_chart_takes_the_name_of_the_interval_set_in_the_settings() {
    let folder = empty_folder("timeframe-settings");
    let (app, mut host) = app(&folder);
    let chart = chart_in(&app, app.windows.keys()[0]);
    let target = LayerTarget {
        plugin: crate::bundled::SAMPLE_SOURCE.into(),
        scope: TargetScope::Node(workspace::sample_node(&host).unwrap()),
        variant: Variant::All,
    };
    let set = |host: &mut Host, field: &str, value: Setting| {
        settings::edit_and_feed(host, |host| {
            host.set_layer_value(&target, field, Some(value))
        })
        .unwrap();
        shown(host, chart)
    };
    assert_eq!(set(&mut host, "interval", "15m".into()), both("15m"));
    assert_eq!(set(&mut host, "live", false.into()), both("15m"));
    // An edit that leaves the bars leaves their name, however it's written. One that changes them
    // names a chart that says none too.
    for (name, live) in [("900s", true), ("", false)] {
        host.set_chart_timeframe(chart, name.into()).unwrap();
        let after = set(&mut host, "live", live.into());
        assert_eq!(after, (name.into(), "15m".into()));
    }
    assert_eq!(set(&mut host, "interval", "4h".into()), both("4h"));
}

#[test]
fn a_timeframe_reads_as_its_count_and_unit() {
    for (count, unit, name) in [
        (100, TimeUnit::Ticks, "100t"),
        (30, TimeUnit::Seconds, "30s"),
        (15, TimeUnit::Minutes, "15m"),
        (4, TimeUnit::Hours, "4h"),
        (1, TimeUnit::Days, "1d"),
        (2, TimeUnit::Weeks, "2w"),
        (1, TimeUnit::Months, "1M"),
    ] {
        assert_eq!(count_and_unit(name), Some((count, unit)));
        let timeframe = Timeframe {
            count,
            unit,
            settings: Settings::new(),
        };
        assert_eq!(timeframe.chart_timeframe(), name, "as the engine names it");
    }
    for name in ["", "h", "0h", "4", "4x", "-1h", "é"] {
        assert_eq!(count_and_unit(name), None, "{name:?}");
    }
}

#[test]
fn a_sources_timeframe_is_the_choice_that_answers_to_it() {
    let folder = empty_folder("timeframe-field");
    let (_app, host) = app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let (plugin, field) = charts::timeframe_field(&host, sample).unwrap();
    assert_eq!(
        (plugin, &*field.name),
        (crate::bundled::SAMPLE_SOURCE, "interval")
    );
    let switch = Field {
        kind: FieldKind::Bool { default: true },
        ..field.clone()
    };
    let another = Field {
        aliases: vec!["period".into()],
        ..field.clone()
    };
    for (field, is_one) in [(field, true), (&switch, false), (&another, false)] {
        assert_eq!(charts::is_timeframe(field), is_one, "{field:?}");
    }
}

#[test]
fn a_chart_is_misnamed_only_if_its_bars_have_another_length() {
    let folder = empty_folder("timeframe-misnamed");
    let (app, mut host) = app(&folder);
    let chart = chart_in(&app, app.windows.keys()[0]);
    for (name, is_misnamed) in [("60m", false), ("1h", false), ("", false), ("4h", true)] {
        host.set_chart_timeframe(chart, name.into()).unwrap();
        assert_eq!(!charts::misnamed(&host).is_empty(), is_misnamed, "{name:?}");
    }
    for (one, other, same) in [
        ("60m", "1h", true),
        ("120s", "2m", true),
        ("24h", "1d", true),
        ("7d", "1w", true),
        ("1M", "1m", false),
        ("30d", "1M", false),
        ("1t", "1s", false),
        ("tick", "tick", true),
        ("tick", "time", false),
    ] {
        assert_eq!(charts::is_same_timeframe(one, other), same, "{one} {other}");
    }
}
