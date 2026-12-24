//! Every way to change a chart's timeframe, checked by the times of the bars it draws after it.
//! What a chart or a setting says its timeframe is decides nothing here.

use std::cell::Cell;

use achart_core::{ChartId, ColumnValues, NodeId, Owner, Setting, Timestamp};
use achart_desktop::{
    CommandRef, Host, LayerTarget, LogicalSize, MultiWindowApp as _, PaletteAction, PaletteEffect,
    Preferences, Subject, TargetScope, Variant, WindowKey, chord_from_text,
};
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_host::Command;
use achart_host::palette::PlanStep;
use achart_palette::{KeyEdit, check_plan};
use achart_view::LinkGroup;

use super::{chart_in, pick, show_catalog, show_kraken, shown, split};
use crate::app::tests::type_in;
use crate::app::{
    AChart, DARK_MODE, NEW_WORKSPACE, OPEN, PALETTE, PALETTE_ADD, PALETTE_SYMBOLS, REDO, UNDO,
};
use crate::bundled::{LINE, MOVING_AVERAGE, VOLUME};
use crate::settings_ui::{Action, Change, EditTarget};
use crate::test_support::{
    FEED_ID, bars_with_volume, catalog_wasm, empty_folder, feed_wasm, find_text_origin, full_app,
    named_key_press,
};
use crate::{charts, workspace};

const WIDE: LogicalSize<u32> = LogicalSize::new(1400, 800);
/// Too narrow for the timeframes side by side, so one menu holds them all.
const NARROW: LogicalSize<u32> = LogicalSize::new(400, 800);

/// Steps the app as its event loop does, a quarter of a second apart: enough for bars to load and
/// a catalog to answer.
fn step(app: &mut AChart, host: &mut Host) {
    thread_local! {
        static NOW: Cell<i64> = const { Cell::new(1_800_000_000_000_000_000) };
    }
    for _ in 0..8 {
        let now = Timestamp(NOW.get() + 250_000_000);
        NOW.set(now.0);
        app.before_step(host, now).unwrap();
        host.step(now).unwrap();
    }
}

/// The minutes from the last bar but one of `node` to its last.
fn spacing(app: &mut AChart, host: &mut Host, node: NodeId) -> i64 {
    step(app, host);
    let bars = host.graph().output(node.output(0)).unwrap();
    let ColumnValues::Timestamp(times) = &bars.column("time").unwrap().values else {
        panic!("a bar's time is a time");
    };
    let [.., before, last] = times.as_slice() else {
        panic!("two bars at least");
    };
    (last.0 - before.0) / 60_000_000_000
}

/// Checks that the bars `chart` draws are `minutes` apart and that it says so.
#[track_caller]
fn check(app: &mut AChart, host: &mut Host, chart: ChartId, minutes: i64, says: &str) {
    let node = charts::bars_of(host.graph(), chart).unwrap().node;
    assert_eq!(spacing(app, host, node), minutes, "the bars of {says}");
    assert_eq!(host.graph().chart(chart).unwrap().timeframe, says);
}

/// Clicks `text` in `window`, drawn at `size`.
#[track_caller]
fn click(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str, size: LogicalSize<u32>) {
    let drawn = app.draw(host, window, size).unwrap();
    let at = find_text_origin(&drawn, text).unwrap_or_else(|| panic!("{text} is drawn"));
    let point = Point::new(at.x + 1.0, at.y - 2.0);
    press_in(app, host, window, point, size);
}

/// Clicks the chart at `point` in `window`.
fn press_at(app: &mut AChart, host: &mut Host, window: WindowKey, point: Point) {
    app.draw(host, window, WIDE).unwrap();
    press_in(app, host, window, point, WIDE);
}

fn press_in(
    app: &mut AChart,
    host: &mut Host,
    window: WindowKey,
    point: Point,
    size: LogicalSize<u32>,
) {
    for action in [
        PointerAction::Moved,
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        let pointer = PointerEvent {
            action,
            point,
            modifiers: Modifiers::NONE,
        };
        app.input(host, window, &Input::Pointer(pointer), size)
            .unwrap();
    }
}

fn press(app: &mut AChart, host: &mut Host, window: WindowKey, key: NamedKey) {
    app.input(host, window, &named_key_press(key), WIDE)
        .unwrap();
}

#[test]
fn the_four_buttons_load_their_bars() {
    let folder = empty_folder("bars-buttons");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    // The first click comes before the first bars.
    for (label, minutes, says) in [
        ("4h", 240, "4h"),
        ("15m", 15, "15m"),
        ("1D", 1_440, "1d"),
        ("1h", 60, "1h"),
    ] {
        click(&mut app, &mut host, window, label, WIDE);
        check(&mut app, &mut host, chart, minutes, says);
    }
}

#[test]
fn the_bar_changes_the_chart_pressed_last() {
    let folder = empty_folder("bars-active");
    let (mut app, mut host, window) = full_app(&folder);
    let first = chart_in(&app, window);
    let second = split(&mut app, &mut host, window, first);
    press_at(&mut app, &mut host, window, Point::new(1_050.0, 400.0));
    assert_eq!(chart_in(&app, window), second, "in the right half");
    click(&mut app, &mut host, window, "4h", WIDE);
    check(&mut app, &mut host, second, 240, "4h");
    check(&mut app, &mut host, first, 60, "1h");

    // A menu takes the keyboard, and gives it back to the same chart.
    click(&mut app, &mut host, window, "More", WIDE);
    click(&mut app, &mut host, window, "5m", WIDE);
    assert_eq!(chart_in(&app, window), second);
    check(&mut app, &mut host, second, 5, "5m");
    check(&mut app, &mut host, first, 60, "1h");

    // A tab gives its chart the keyboard, which the app's own commands go by.
    click(&mut app, &mut host, window, "SAMPLE 1h", WIDE);
    assert_eq!(chart_in(&app, window), first);
    click(&mut app, &mut host, window, "All", WIDE);
    click(&mut app, &mut host, window, "15m", WIDE);
    check(&mut app, &mut host, first, 15, "15m");
    check(&mut app, &mut host, second, 5, "5m");

    // With the chart closed from the menu, the bar means the one that is left.
    press_at(&mut app, &mut host, window, Point::new(1_050.0, 400.0));
    click(&mut app, &mut host, window, "Layout", WIDE);
    click(&mut app, &mut host, window, "Close chart", WIDE);
    assert_eq!(chart_in(&app, window), first);
    click(&mut app, &mut host, window, "4h", WIDE);
    check(&mut app, &mut host, first, 240, "4h");
}

#[test]
fn a_reopened_window_gives_the_keyboard_to_the_chart_its_tab_shows() {
    let folder = empty_folder("bars-reopened");
    let (mut app, mut host, window) = full_app(&folder);
    let first = chart_in(&app, window);
    let second = split(&mut app, &mut host, window, first);
    app.draw(&mut host, window, WIDE).unwrap();
    // The two read alike but for their place.
    click(&mut app, &mut host, window, "SAMPLE 1h · 2", WIDE);
    assert_eq!(chart_in(&app, window), second);
    app.save_leaving(&mut host).unwrap();
    drop((app, host));

    let (mut app, mut host, window) = full_app(&folder);
    assert_eq!(chart_in(&app, window), first, "as the host opens a window");
    // The first step marks the type of the chart with the keyboard.
    app.before_step(&mut host, Timestamp(1)).unwrap();
    let first_drawn = app.draw(&mut host, window, WIDE).unwrap();
    assert_eq!(chart_in(&app, window), second, "the one that shows");
    let drawn = app.draw(&mut host, window, WIDE).unwrap();
    assert_eq!(first_drawn, drawn, "the chart types show at once");
    // The keys of another workspace's windows are the same.
    assert!(app.run_command(&mut host, window, NEW_WORKSPACE));
    assert_eq!(app.told.keyboard, []);
    app.draw(&mut host, window, WIDE).unwrap();
    assert_eq!(app.told.keyboard, [window]);
}

#[test]
fn a_chart_pressed_since_the_window_opened_keeps_the_keyboard() {
    let folder = empty_folder("bars-kept");
    let (mut app, mut host, window) = full_app(&folder);
    let first = chart_in(&app, window);
    let second = split(&mut app, &mut host, window, first);
    app.draw(&mut host, window, WIDE).unwrap();
    click(&mut app, &mut host, window, "SAMPLE 1h · 2", WIDE);
    assert_eq!(chart_in(&app, window), second);
    click(&mut app, &mut host, window, "SAMPLE 1h · 1", WIDE);
    app.draw(&mut host, window, WIDE).unwrap();
    assert_eq!(chart_in(&app, window), first);
}

#[test]
fn the_menus_load_their_bars() {
    let folder = empty_folder("bars-menus");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    check(&mut app, &mut host, chart, 60, "1h");
    click(&mut app, &mut host, window, "More", WIDE);
    click(&mut app, &mut host, window, "5m", WIDE);
    check(&mut app, &mut host, chart, 5, "5m");
    // The menu now reads as the chart's timeframe.
    click(&mut app, &mut host, window, "5m", WIDE);
    click(&mut app, &mut host, window, "1m", WIDE);
    check(&mut app, &mut host, chart, 1, "1m");
    let drawn = app.draw(&mut host, window, NARROW).unwrap();
    assert!(find_text_origin(&drawn, "4h").is_none(), "only the menu");
    click(&mut app, &mut host, window, "1m", NARROW);
    click(&mut app, &mut host, window, "4h", NARROW);
    check(&mut app, &mut host, chart, 240, "4h");
}

#[test]
fn the_bar_offers_the_timeframes_the_charts_source_has() {
    let folder = empty_folder("bars-offered");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let offers = |app: &mut AChart, host: &mut Host, menu: &str, size| {
        click(app, host, window, menu, size);
        let drawn = app.draw(host, window, size).unwrap();
        let offered = ["1m", "5m", "15m", "30m", "1h", "4h", "1D", "1W", "15D"]
            .into_iter()
            .filter(|timeframe| find_text_origin(&drawn, timeframe).is_some())
            .collect::<Vec<_>>();
        app.input(host, window, &named_key_press(NamedKey::Escape), size)
            .unwrap();
        offered
    };
    let sample = ["1m", "5m", "15m", "1h", "4h", "1D"];
    assert_eq!(offers(&mut app, &mut host, "More", WIDE), sample);
    assert_eq!(offers(&mut app, &mut host, "1h", NARROW), sample);

    show_kraken(&app, &mut host, window, chart, "ETH/USD");
    app.rebuild_keymap(&mut host);
    let kraken = ["1m", "5m", "15m", "30m", "1h", "4h", "1D", "1W", "15D"];
    assert_eq!(offers(&mut app, &mut host, "More", WIDE), kraken);
    let rows = crate::app::user_commands(&host).commands;
    let is_listed = |command: &Command| command.id.starts_with("chart.timeframe.");
    assert!(!rows.iter().any(is_listed), "only the shell reads the list");

    show_catalog(&mut app, &mut host, window, chart);
    app.rebuild_keymap(&mut host);
    let drawn = app.draw(&mut host, window, WIDE).unwrap();
    for control in ["1h", "4h", "More"] {
        assert!(find_text_origin(&drawn, control).is_none(), "{control}");
    }
}

#[test]
fn a_changed_shortcut_keeps_the_sources_timeframes() {
    let folder = empty_folder("bars-rebound");
    let (mut app, mut host, window) = full_app(&folder);
    let offers_week = |app: &mut AChart, host: &mut Host| {
        click(app, host, window, "More", WIDE);
        let drawn = app.draw(host, window, WIDE).unwrap();
        app.input(host, window, &named_key_press(NamedKey::Escape), WIDE)
            .unwrap();
        assert!(find_text_origin(&drawn, "5m").is_some(), "the menu is open");
        find_text_origin(&drawn, "1W").is_some()
    };
    assert!(!offers_week(&mut app, &mut host), "the sample has no weeks");

    assert!(app.run_command(&mut host, window, PALETTE));
    app.text(&mut host, window, TextEvent::Commit("Dark mode".into()))
        .unwrap();
    press(&mut app, &mut host, window, NamedKey::ArrowRight);
    // Another run's edit of the keys makes this one tell the shell the commands again.
    let mut other = Preferences::open(host.preferences().unwrap().path()).unwrap();
    let mut keys = other.keys().clone();
    let dark = CommandRef {
        owner: achart_desktop::Owner::App,
        command: DARK_MODE.into(),
    };
    keys.set(chord_from_text("primary+j").unwrap(), Some(dark));
    other.set_keys(keys).unwrap();
    let before = app.keymap.clone();
    app.rebind(&mut host, window, &KeyEdit::Remove);
    assert!(app.keymap != before, "the commands went out again");
    app.close_palette(&mut host);
    assert!(!offers_week(&mut app, &mut host));
}

#[test]
fn a_source_without_a_name_gets_its_timeframes_too() {
    let folder = empty_folder("bars-nameless");
    let (_app, mut host, _window) = full_app(&folder);
    host.load_plugin(&feed_wasm(), &[]).unwrap();
    let listed = crate::app::shell_commands(&host).commands;
    let of_feed = |id: &str| {
        let found = listed.iter().find(|command| command.id == id);
        found.map(|command| command.title.clone())
    };
    let hour = of_feed(&format!("chart.timeframe.{FEED_ID}.1h"));
    // The View names a chart's source so, by its id without a name of its own.
    assert_eq!(hour.as_deref(), Some(FEED_ID));
    assert!(of_feed("chart.timeframe").is_some());
}

#[test]
fn a_key_loads_its_bars() {
    let folder = empty_folder("bars-key");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    // The keys are the menu's while it's open.
    for (menu, downs, minutes, says) in [("More", 1, 5, "5m"), ("5m", 0, 1, "1m")] {
        click(&mut app, &mut host, window, menu, WIDE);
        for _ in 0..downs {
            press(&mut app, &mut host, window, NamedKey::ArrowDown);
        }
        press(&mut app, &mut host, window, NamedKey::Enter);
        check(&mut app, &mut host, chart, minutes, says);
    }
}

#[test]
fn search_and_the_picker_load_the_bars_they_name() {
    let folder = empty_folder("bars-search");
    // Without Kraken, whose catalog would ask the network.
    let (mut app, mut host) = crate::app::tests::app(&folder);
    let window = app.windows.keys()[0];
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    let chart = chart_in(&app, window);

    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    let query = TextEvent::Commit("sym003 5m".into());
    app.text(&mut host, window, query).unwrap();
    step(&mut app, &mut host);
    press(&mut app, &mut host, window, NamedKey::Enter);
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM003");
    check(&mut app, &mut host, chart, 5, "5m");

    for (steps, minutes, says) in [(0, 1, "1m"), (1, 5, "5m")] {
        assert!(app.run_command(&mut host, window, OPEN));
        type_in(&mut app, &mut host, window, "sym004");
        step(&mut app, &mut host);
        for _ in 0..steps {
            press(&mut app, &mut host, window, NamedKey::ArrowRight);
        }
        press(&mut app, &mut host, window, NamedKey::Enter);
        assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM004");
        check(&mut app, &mut host, chart, minutes, says);
    }
}

#[test]
fn a_setting_and_a_plan_name_the_bars_they_load() {
    let folder = empty_folder("bars-setting");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let node = workspace::sample_node(&host).unwrap();
    let field = || "interval".to_owned();

    let found = PaletteAction::SetNodeSetting {
        node,
        field: field(),
        value: Setting::from("4h"),
    };
    let found = vec![PaletteEffect::Activate(found)];
    assert!(app.apply_palette_effects(&mut host, window, found));
    check(&mut app, &mut host, chart, 240, "4h");

    let target = EditTarget::Layer {
        target: super::super::own_layer(crate::bundled::SAMPLE_SOURCE, node),
        field: field(),
    };
    let change = Change::Set(Setting::from("15m"));
    app.apply_settings_actions(&mut host, window, vec![Action::Edit { target, change }]);
    check(&mut app, &mut host, chart, 15, "15m");

    // A plan reaches only what the chart owns, as it does a source that an entry opened.
    host.set_owner(Subject::Node(node), Some(Owner::Chart(chart)))
        .unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let daily = PlanStep::Set {
        node: u64::try_from(node.index()).unwrap(),
        field: field(),
        value: Setting::from("1d"),
    };
    let checked = check_plan(&[daily], &app.palette.plans.environment());
    assert_eq!(checked.steps.len(), 1, "{checked:?}");
    let plan = PaletteEffect::RunPlan {
        steps: checked.steps,
        undo_title: "Daily bars".into(),
    };
    assert!(app.apply_palette_effects(&mut host, window, vec![plan]));
    check(&mut app, &mut host, chart, 1_440, "1d");
    assert!(app.run_command(&mut host, window, UNDO));
    check(&mut app, &mut host, chart, 15, "15m");
}

#[test]
fn a_linked_half_that_shares_the_source_keeps_its_bars() {
    let folder = empty_folder("bars-split");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let beside = split(&mut app, &mut host, window, chart);
    let node = |host: &Host, chart| charts::bars_of(host.graph(), chart).unwrap().node;
    assert_eq!(node(&host, chart), node(&host, beside));
    for linked in [chart, beside] {
        let group = Some(LinkGroup(1));
        app.windows
            .set_link_group(&mut host, window, linked, group)
            .unwrap();
    }
    // A setting of the shared source goes with the copy.
    let shared = super::super::own_layer(crate::bundled::SAMPLE_SOURCE, node(&host, chart));
    host.set_layer_value(&shared, "start", Some(500.0.into()))
        .unwrap();

    pick(&mut app, &mut host, window, chart, "4h");
    check(&mut app, &mut host, chart, 240, "4h");
    check(&mut app, &mut host, beside, 60, "1h");
    let start = |host: &Host, chart| {
        let subject = Subject::Node(node(host, chart));
        let resolved = host.resolve_settings(subject).unwrap();
        resolved.settings.f64("start").unwrap()
    };
    assert!((start(&host, chart) - 500.0).abs() < f64::EPSILON);

    // The other half's source is its own by now, so nothing is copied.
    let sources = |host: &Host| host.graph().descriptions().count();
    let before = sources(&host);
    pick(&mut app, &mut host, window, beside, "15m");
    check(&mut app, &mut host, chart, 240, "4h");
    check(&mut app, &mut host, beside, 15, "15m");
    assert_eq!(sources(&host), before);

    for (command, chart_minutes, says) in [(UNDO, 60, "1h"), (REDO, 240, "4h")] {
        for _ in 0..2 {
            assert!(app.run_command(&mut host, window, command));
        }
        check(&mut app, &mut host, chart, chart_minutes, says);
    }
    check(&mut app, &mut host, beside, 15, "15m");
}

#[test]
fn averages_and_volume_follow_the_bars() {
    let folder = empty_folder("bars-average");
    let (mut app, mut host, _) = full_app(&folder);
    app.bars = bars_with_volume();
    let sample = workspace::sample_node(&host);
    let AChart { windows, bars, .. } = &mut app;
    charts::open_window(&mut host, windows, bars, sample).unwrap();
    let window = *app.windows.keys().last().unwrap();
    let chart = chart_in(&app, window);
    // The node that the one series of the plugin `kind` reads.
    let read_by = |host: &Host, kind: &str| {
        let mut series = host.graph().series_in_order();
        let (_, series) = series.find(|(_, series)| series.kind == kind).unwrap();
        series.inputs[0].node
    };
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.text(&mut host, window, TextEvent::Commit("ema 20".into()))
        .unwrap();
    press(&mut app, &mut host, window, NamedKey::Enter);
    let average = read_by(&host, LINE);
    let kind = &host.graph().description(average).unwrap().kind;
    assert_eq!(kind, MOVING_AVERAGE);
    for (timeframe, minutes) in [("4h", 240), ("1d", 1_440), ("1h", 60)] {
        pick(&mut app, &mut host, window, chart, timeframe);
        check(&mut app, &mut host, chart, minutes, timeframe);
        for node in [read_by(&host, VOLUME), read_by(&host, LINE)] {
            assert_eq!(spacing(&mut app, &mut host, node), minutes, "{timeframe}");
        }
    }
}

#[test]
fn undo_and_redo_take_the_bars_with_the_name() {
    let folder = empty_folder("bars-undo");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    check(&mut app, &mut host, chart, 60, "1h");
    click(&mut app, &mut host, window, "4h", WIDE);
    click(&mut app, &mut host, window, "1D", WIDE);
    for (command, minutes, says) in [
        (UNDO, 240, "4h"),
        (UNDO, 60, "1h"),
        (REDO, 240, "4h"),
        (REDO, 1_440, "1d"),
    ] {
        assert!(app.run_command(&mut host, window, command));
        check(&mut app, &mut host, chart, minutes, says);
    }
}

#[test]
fn redo_never_makes_a_name_without_its_bars() {
    let folder = empty_folder("bars-redo");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    pick(&mut app, &mut host, window, chart, "1w");
    check(&mut app, &mut host, chart, 60, "1h");
    assert!(
        !app.run_command(&mut host, window, REDO),
        "the engine's step is no step of the user's"
    );
    check(&mut app, &mut host, chart, 60, "1h");
    // A step that earlier versions made: the name alone.
    pick(&mut app, &mut host, window, chart, "15m");
    let named = app.windows.set_timeframe(&mut host, window, chart, "4h");
    assert!(named.unwrap().is_some());
    let renamed = app.windows.set_timeframe(&mut host, window, chart, "15m");
    assert!(renamed.unwrap().is_some());
    assert!(app.run_command(&mut host, window, UNDO));
    check(&mut app, &mut host, chart, 60, "1h");
}

#[test]
fn a_workspace_saved_with_the_wrong_name_opens_with_the_bars_name() {
    let folder = empty_folder("bars-reopen");
    let chart = {
        let (mut app, mut host, window) = full_app(&folder);
        let chart = chart_in(&app, window);
        // As earlier versions left it: the name changed, and the bars stayed.
        let named = app.windows.set_timeframe(&mut host, window, chart, "4h");
        assert!(named.unwrap().is_some());
        host.save_workspace(&folder, &app.windows.saved()).unwrap();
        chart
    };
    let (mut app, mut host, _) = full_app(&folder);
    assert_eq!(shown(&host, chart).0, "1h", "at once, before the bars come");
    check(&mut app, &mut host, chart, 60, "1h");
}

#[test]
fn a_chart_that_no_name_fits_says_none() {
    let folder = empty_folder("bars-rule");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    // Every chart loads 4h but 4h charts, which load 15m. By either name the chart would be wrong.
    let node = workspace::sample_node(&host).unwrap();
    host.set_owner(Subject::Node(node), Some(Owner::Chart(chart)))
        .unwrap();
    let every = LayerTarget {
        plugin: crate::bundled::SAMPLE_SOURCE.into(),
        scope: TargetScope::Workspace,
        variant: Variant::All,
    };
    let rule = LayerTarget {
        variant: Variant::Timeframe("4h".into()),
        ..every.clone()
    };
    host.set_layer_value(&rule, "interval", Some("15m".into()))
        .unwrap();
    check(&mut app, &mut host, chart, 60, "1h");
    let target = EditTarget::Layer {
        target: every,
        field: "interval".into(),
    };
    let change = Change::Set("4h".into());
    app.apply_settings_actions(&mut host, window, vec![Action::Edit { target, change }]);
    check(&mut app, &mut host, chart, 240, "");
    // A timeframe picked is the chart's own, which goes before the rule.
    pick(&mut app, &mut host, window, chart, "4h");
    check(&mut app, &mut host, chart, 240, "4h");
}
