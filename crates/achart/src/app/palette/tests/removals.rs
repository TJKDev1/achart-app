//! Tests of taking indicators off a chart: from the search, a phrase and a chart's menu.

use achart_core::{ChartId, NodeId, Owner, SeriesId, Setting};
use achart_desktop::{
    Host, LayerTarget, ManagerRequest, MultiWindowApp as _, NewChart, ShellEffect, Subject,
    TargetScope, Variant, WindowKey,
};
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_host::MenuContext;
use achart_view::{Beside, Direction, Place};

use super::rsi::{added, app_with_rsi, panes, rsi_node};
use super::{SIZE, add, chart_of, draws_text};
use crate::app::tests::press;
use crate::app::{AChart, PALETTE, installed_commands};
use crate::bundled::{MOVING_AVERAGE, RSI};
use crate::indicators::{self, Indicator, REMOVE};
use crate::settings_ui::search::Destination;
use crate::settings_ui::{Action, Page};
use crate::test_support::{empty_folder, find_text_origin, full_app, named_key_press, redo, undo};
use crate::workspace;

/// The indicators on the focused chart of `window`.
fn listed(app: &AChart, host: &Host, window: WindowKey) -> Vec<Indicator> {
    indicators::on(host, chart_of(app, window))
}

/// What removes each of them.
fn labels(app: &AChart, host: &Host, window: WindowKey) -> Vec<String> {
    let listed = listed(app, host, window);
    listed.iter().map(Indicator::remove_label).collect()
}

/// Types `query` in the search and runs the first row.
fn search(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) {
    assert!(app.run_command(host, window, PALETTE));
    app.text(host, window, TextEvent::Commit(query.into()))
        .unwrap();
    press(app, host, window, &named_key_press(NamedKey::Enter));
    assert!(!app.palette.layer.is_open(), "{query} ran");
}

/// Makes the average `reader` read the average `node` in place of the bars.
fn reads(host: &mut Host, reader: NodeId, node: NodeId) {
    let own = LayerTarget {
        plugin: MOVING_AVERAGE.into(),
        scope: TargetScope::Node(reader),
        variant: Variant::All,
    };
    host.set_layer_value(&own, "source", Some(Setting::Str("ma".into())))
        .unwrap();
    let graph = host.graph_mut();
    let _bars = graph.disconnect(reader.input(0));
    graph.connect(node.output(0), reader.input(0)).unwrap();
}

#[test]
fn an_indicator_goes_with_its_line_and_its_pane_in_one_undo() {
    let folder = empty_folder("removals-rsi");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let before = (added(&app, &host, window), panes(&app, window));
    let names = ["Remove EMA 20", "Remove RSI 14"];
    assert_eq!(labels(&app, &host, window), names);

    let rsi = rsi_node(&app, &host, window);
    search(&mut app, &mut host, window, "remove rsi 14");
    assert!(host.graph().description(rsi).is_none());
    assert_eq!(added(&app, &host, window), before.0[..1], "EMA 20 stays");
    assert_eq!(panes(&app, window).0, 1, "its pane closed");
    assert_eq!(host.graph().undo_label(), Some("RSI 14 removed"));
    assert!(draws_text(&mut app, &mut host, window, "RSI 14 removed"));

    undo(&mut host, &mut app.windows);
    let back = (added(&app, &host, window), panes(&app, window));
    assert_eq!(back, before, "one step");
    redo(&mut host, &mut app.windows);
    assert_eq!(panes(&app, window).0, 1);
    assert_eq!(labels(&app, &host, window), names[..1]);

    // An average leaves the price where it is, with the pane of RSI there or not.
    undo(&mut host, &mut app.windows);
    let before = panes(&app, window);
    search(&mut app, &mut host, window, "remove ema 20");
    assert_eq!(panes(&app, window), before);
    assert!(host.price_series(chart_of(&app, window)).is_some());
}

#[test]
fn a_pane_stays_while_another_series_is_in_it() {
    let folder = empty_folder("removals-shared-pane");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "ema 50");
    let candles = host.graph().series_in_order().count() - 2;
    search(&mut app, &mut host, window, "delete the ema 20");
    assert_eq!(labels(&app, &host, window), ["Remove EMA 50"]);
    assert_eq!(panes(&app, window).0, 1, "the price has one too");
    assert_eq!(host.graph().series_in_order().count(), candles + 1);
}

#[test]
fn every_indicator_goes_in_one_undo() {
    let folder = empty_folder("removals-all");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    for query in ["ema 20", "ema 50", "rsi 14"] {
        add(&mut app, &mut host, window, query);
    }
    let before = added(&app, &host, window);
    search(&mut app, &mut host, window, "clear chart");
    assert_eq!(listed(&app, &host, window), []);
    assert_eq!(panes(&app, window).0, 1);
    let step = "3 indicators removed";
    assert_eq!(host.graph().undo_label(), Some(step));
    assert!(draws_text(&mut app, &mut host, window, step));
    undo(&mut host, &mut app.windows);
    assert_eq!(added(&app, &host, window), before);
}

#[test]
fn an_indicator_says_what_reads_it_and_takes_that_along() {
    let folder = empty_folder("removals-readers");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    for query in ["ema 20", "ma sma 9", "ma sma 5"] {
        add(&mut app, &mut host, window, query);
    }
    let nodes: Vec<_> = listed(&app, &host, window)
        .iter()
        .map(|one| one.node)
        .collect();
    reads(&mut host, nodes[1], nodes[0]);
    let expected = ["Remove EMA 20 with SMA 9", "Remove SMA 9", "Remove SMA 5"];
    assert_eq!(labels(&app, &host, window), expected);
    // An average of the average of the average.
    reads(&mut host, nodes[2], nodes[1]);
    let expected = [
        "Remove EMA 20 with 2 others",
        "Remove SMA 9 with SMA 5",
        "Remove SMA 5",
    ];
    assert_eq!(labels(&app, &host, window), expected);

    let node = nodes[1].index().to_string();
    assert!(app.remove_indicators(&mut host, window, &node));
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"]);
    assert_eq!(host.graph().undo_label(), Some("2 indicators removed"));
    undo(&mut host, &mut app.windows);
    assert_eq!(
        labels(&app, &host, window),
        expected,
        "still read each other"
    );
}

/// Splits the focused chart of `window`, and returns the new one, which shows its bars.
fn split(app: &mut AChart, host: &mut Host, window: WindowKey) -> ChartId {
    let from = chart_of(app, window);
    let beside = Beside {
        next_to: from,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let empty = NewChart {
        view: achart_chart::ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    let chart = app.windows.split(host, window, beside, empty).unwrap();
    let effect = ShellEffect::ChartSplit {
        window,
        chart,
        from,
    };
    app.apply_shell_effect(host, effect);
    chart
}

#[test]
fn another_chart_keeps_what_it_shows() {
    let folder = empty_folder("removals-split");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let first = chart_of(&app, window);
    let average = listed(&app, &host, window)[0].node;
    let other = split(&mut app, &mut host, window);
    assert_eq!(indicators::on(&host, other), [], "a split starts without");

    // A line of the other chart draws the same average.
    let line = host
        .graph()
        .series_in_order()
        .find(|(_, series)| series.inputs[0].node == average);
    let mut line = line.unwrap().1.clone();
    line.owner = Some(Owner::Chart(other));
    let candles = host.price_series(other).unwrap().1.placements.clone();
    line.placements = candles;
    let drawn: SeriesId = host.graph_mut().add_series(line).unwrap();

    let nodes = [average];
    let label = "EMA 20 removed";
    indicators::remove(&mut host, &mut app.windows, (first, &nodes), label);
    assert_eq!(indicators::on(&host, first), []);
    assert!(host.graph().series(drawn).is_some());
    let names: Vec<_> = indicators::on(&host, other)
        .into_iter()
        .map(|one| one.name)
        .collect();
    assert_eq!(names, ["EMA 20"], "it is the other chart's now");
    undo(&mut host, &mut app.windows);
    assert_eq!(host.graph().owner(average), Some(Owner::Chart(first)));
}

#[test]
fn a_removed_plugins_indicators_can_go_and_dont_come_back() {
    let folder = empty_folder("removals-of-removed");
    let (mut app, mut host, window) = full_app(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let first = chart_of(&app, window);
    let other = split(&mut app, &mut host, window);
    let on_first = |host: &Host| -> Vec<String> {
        let listed = indicators::on(host, first);
        listed.iter().map(Indicator::remove_label).collect()
    };
    let request = |request: fn(String) -> ManagerRequest| request(MOVING_AVERAGE.into());
    app.change_bundled(&mut host, window, request(ManagerRequest::RemoveBundled));
    let names = ["Remove EMA 20", "Remove RSI 14"];
    assert_eq!(on_first(&host), names, "its plugin is gone");
    assert_eq!(indicators::on(&host, other), [], "the other chart has none");

    search(&mut app, &mut host, window, "remove ema 20");
    assert_eq!(on_first(&host), names[1..]);
    app.change_bundled(&mut host, window, request(ManagerRequest::RestoreBundled));
    assert_eq!(on_first(&host), names[1..], "not with a restore");
    undo(&mut host, &mut app.windows);
    assert_eq!(on_first(&host), names);
    assert!(host.manifest(RSI).is_some());
}

#[test]
fn a_charts_menu_opens_the_search_on_what_can_go() {
    let folder = empty_folder("removals-menu");
    let (mut app, mut host, window) = full_app(&folder);
    let in_menu = |host: &Host| {
        let menu = installed_commands(host).menu;
        let mut chart = menu
            .iter()
            .filter(|entry| entry.context == MenuContext::Chart);
        chart.any(|entry| entry.command == REMOVE)
    };
    assert!(!in_menu(&host) && !app.told.has_indicators);
    let opens = |app: &mut AChart, host: &mut Host| {
        let run = ShellEffect::RunCommand {
            window,
            command: REMOVE.into(),
            node: None,
            point: None,
        };
        app.apply_shell_effect(host, run);
        app.palette.layer.is_open()
    };
    assert!(!opens(&mut app, &mut host));
    assert!(draws_text(&mut app, &mut host, window, "No indicators"));

    add(&mut app, &mut host, window, "ema 20");
    app.before_step(&mut host, achart_core::Timestamp(1))
        .unwrap();
    assert!(in_menu(&host) && app.told.has_indicators);
    assert!(opens(&mut app, &mut host));
    let row = app.palette.layer.palette().selected_row().unwrap();
    assert_eq!(row.title, "Remove EMA 20");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert_eq!(listed(&app, &host, window), []);
    app.before_step(&mut host, achart_core::Timestamp(2))
        .unwrap();
    assert!(!in_menu(&host) && !app.told.has_indicators);
}

#[test]
fn its_settings_page_removes_an_indicator_and_goes_on_to_its_plugins() {
    let folder = empty_folder("removals-settings");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let rsi = rsi_node(&app, &host, window);
    app.open_settings_full(&mut host, window);
    let settings = app.settings.as_mut().unwrap();
    settings.open_destination(&host, Destination::Subject(Subject::Node(rsi)));
    let remove = Action::RemoveIndicator(rsi);
    app.apply_settings_actions(&mut host, window, vec![remove.clone()]);
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"]);
    let page = app.settings.as_ref().unwrap().page();
    assert_eq!(page, &Page::Plugin(RSI.into()));
    assert!(draws_text(&mut app, &mut host, window, "RSI 14 removed"));

    // One that is gone already changes nothing.
    let revision = host.graph().revision();
    app.apply_settings_actions(&mut host, window, vec![remove]);
    assert_eq!(host.graph().revision(), revision);
}

#[test]
fn only_an_indicators_page_can_remove() {
    let folder = empty_folder("removals-settings-pages");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let node = listed(&app, &host, window)[0].node;
    let line = host
        .graph()
        .series_in_order()
        .find(|(_, series)| series.inputs[0].node == node);
    let line = line.unwrap().0;
    let candles = host.price_series(chart_of(&app, window)).unwrap().0;
    app.open_settings_full(&mut host, window);
    for (subject, removes) in [
        (Subject::Node(node), true),
        // The Line view is of the same page.
        (Subject::Series(line), true),
        (Subject::Series(candles), false),
    ] {
        let settings = app.settings.as_mut().unwrap();
        settings.open_destination(&host, Destination::Subject(subject));
        let commands = app.draw(&mut host, window, SIZE).unwrap();
        let shows = find_text_origin(&commands, "Remove").is_some();
        assert_eq!(shows, removes, "{subject:?}");
    }
}

/// Presses `button` at `at` in `window`, and lets go.
fn press_at(app: &mut AChart, host: &mut Host, window: WindowKey, (at, button): (Point, Button)) {
    for action in [
        PointerAction::Moved,
        PointerAction::Pressed(button),
        PointerAction::Released(button),
    ] {
        let event = PointerEvent {
            action,
            point: at,
            modifiers: Modifiers::default(),
        };
        app.input(host, window, &Input::Pointer(event), SIZE)
            .unwrap();
        app.draw(host, window, SIZE).unwrap();
    }
}

#[test]
fn a_charts_menu_is_about_the_chart_it_opened_on() {
    let folder = empty_folder("removals-menu-split");
    let (mut app, mut host, window) = full_app(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let left = chart_of(&app, window);
    let right = split(&mut app, &mut host, window);
    app.before_step(&mut host, achart_core::Timestamp(1))
        .unwrap();
    app.draw(&mut host, window, SIZE).unwrap();
    let (at_left, at_right) = (Point::new(250.0, 300.0), Point::new(600.0, 300.0));
    // Opens the menu of the chart at `menu` while the other, `focused` at `focus`, has the focus.
    let choose = |app: &mut AChart, host: &mut Host, (focused, focus): (ChartId, Point), menu| {
        press_at(app, host, window, (focus, Button::Primary));
        assert_eq!(chart_of(app, window), focused);
        press_at(app, host, window, (menu, Button::Secondary));
        let commands = app.draw(host, window, SIZE).unwrap();
        let entry = find_text_origin(&commands, "Remove indicator").expect("the entry");
        let entry = Point::new(entry.x + 4.0, entry.y - 4.0);
        press_at(app, host, window, (entry, Button::Primary));
    };
    choose(&mut app, &mut host, (left, at_left), at_right);
    assert!(!app.palette.layer.is_open());
    let commands = app.draw(&mut host, window, SIZE).unwrap();
    assert!(find_text_origin(&commands, "No indicators").is_some());

    // The search has the pressed chart's indicators, whichever has the focus.
    press_at(&mut app, &mut host, window, (at_right, Button::Primary));
    assert_eq!(chart_of(&app, window), right);
    assert!(app.search_removals(&mut host, window, Some(left)));
    assert_eq!(chart_of(&app, window), right);
    let row = app.palette.layer.palette().selected_row().unwrap();
    assert_eq!(row.title, "Remove EMA 20");
    app.close_palette(&mut host);

    choose(&mut app, &mut host, (right, at_right), at_left);
    let row = app.palette.layer.palette().selected_row().unwrap();
    assert_eq!(row.title, "Remove EMA 20");
    let enter = named_key_press(NamedKey::Enter);
    press(&mut app, &mut host, window, &enter);
    assert_eq!(indicators::on(&host, left), []);
    assert_eq!(host.graph().undo_label(), Some("EMA 20 removed"));
}

#[test]
fn the_rows_are_in_the_order_the_indicators_were_added() {
    let folder = empty_folder("removals-order");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    // Nodes 9 and 10, whose numbers are in another order as text.
    while host
        .graph()
        .descriptions()
        .map(|(node, _)| node.index())
        .max()
        < Some(8)
    {
        add(&mut app, &mut host, window, "ema 5");
    }
    app.remove_indicators(&mut host, window, "all.0");
    add(&mut app, &mut host, window, "rsi 14");
    add(&mut app, &mut host, window, "ema 20");
    let numbers: Vec<_> = listed(&app, &host, window)
        .iter()
        .map(|one| one.node.index())
        .collect();
    assert_eq!(numbers, [9, 10]);
    assert!(app.run_command(&mut host, window, REMOVE));
    let mut rows = Vec::new();
    for _ in 0..3 {
        rows.push(
            app.palette
                .layer
                .palette()
                .selected_row()
                .unwrap()
                .title
                .clone(),
        );
        press(
            &mut app,
            &mut host,
            window,
            &named_key_press(NamedKey::ArrowDown),
        );
    }
    assert_eq!(
        rows,
        ["Remove RSI 14", "Remove EMA 20", "Remove 2 indicators"]
    );
    for _ in 0..2 {
        press(
            &mut app,
            &mut host,
            window,
            &named_key_press(NamedKey::Escape),
        );
    }

    // Neither the search's rows nor a phrase's are remembered: another workspace has other nodes.
    let before = app.palette.inputs.history.clone();
    search(&mut app, &mut host, window, "remove ema 20");
    search(&mut app, &mut host, window, "delete the rsi");
    assert_eq!(app.palette.inputs.history, before);
    assert_eq!(listed(&app, &host, window), []);
}
