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
use achart_host::shell::KeyboardTarget;
use achart_view::{Beside, Direction, Place};

use super::rsi::{added, app_with_rsi, panes, rsi_node};
use super::{SIZE, add, chart_of, draws_text, rest_on_row};
use crate::app::tests::{press, primary_key};
use crate::app::{AChart, PALETTE, SHOW_WATCHLIST, installed_commands};
use crate::bundled::{MOVING_AVERAGE, RSI};
use crate::indicators::{self, Indicator, REMOVE};
use crate::settings_ui::search::Destination;
use crate::settings_ui::{Action, Page};
use crate::test_support::{
    add_plugin_node, empty_folder, find_text_origin, full_app, named_key_press, redo, undo,
};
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

    search(&mut app, &mut host, window, "remove sma 9");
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
    indicators::remove(&mut host, &mut app.windows, (first, &nodes), label).unwrap();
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
fn an_average_that_another_charts_reads_goes_to_that_chart() {
    let folder = empty_folder("removals-read-elsewhere");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let first = chart_of(&app, window);
    let average = listed(&app, &host, window)[0].node;
    let other = split(&mut app, &mut host, window);
    let target = KeyboardTarget::Chart(other);
    let set = app.windows.set_keyboard_target(&mut host, window, target);
    set.unwrap();
    add(&mut app, &mut host, window, "sma 9");
    let reader = listed(&app, &host, window)[0].node;
    reads(&mut host, reader, average);

    let label = "EMA 20 removed";
    indicators::remove(&mut host, &mut app.windows, (first, &[average]), label).unwrap();
    assert_eq!(indicators::on(&host, first), []);
    assert_eq!(host.graph().owner(average), Some(Owner::Chart(other)));
    let wires = host.graph().connections(reader);
    let from: Vec<_> = wires.iter().map(|wire| wire.from.node).collect();
    assert_eq!(from, [average], "it still reads it");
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
    // Without the watchlist at the right, each chart has half of the window.
    app.draw(&mut host, window, SIZE).unwrap();
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(app.watchlist_in(host.graph(), window).is_none());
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
    // The menu gives the chart it's of the focus, so what is added next goes there too.
    choose(&mut app, &mut host, (left, at_left), at_right);
    assert!(!app.palette.layer.is_open());
    assert!(draws_text(&mut app, &mut host, window, "No indicators"));
    assert_eq!(chart_of(&app, window), right);

    choose(&mut app, &mut host, (right, at_right), at_left);
    assert_eq!(chart_of(&app, window), left);
    let row = app.palette.layer.palette().selected_row().unwrap();
    assert_eq!(row.title, "Remove EMA 20");
    assert_eq!(row.hint, "SAMPLE 1h · 1", "the split shows the same");
    let enter = named_key_press(NamedKey::Enter);
    press(&mut app, &mut host, window, &enter);
    assert_eq!(indicators::on(&host, left), []);
    let step = "EMA 20 removed from SAMPLE 1h · 1";
    assert_eq!(host.graph().undo_label(), Some(step));
    assert!(draws_text(&mut app, &mut host, window, step));
}

#[test]
fn the_rows_are_in_the_order_the_indicators_were_added() {
    let folder = empty_folder("removals-order");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    // Nodes 9 and 10, whose numbers are in another order as text.
    let last = |host: &Host| {
        let nodes = host.graph().descriptions().map(|(node, _)| node.index());
        nodes.max()
    };
    for _ in 0..8 {
        if last(&host) < Some(8) {
            add(&mut app, &mut host, window, "ema 5");
        }
    }
    search(&mut app, &mut host, window, "remove all");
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

/// Every row the search has for `query`, the row Enter runs first. It closes the search.
fn found(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) -> Vec<String> {
    assert!(app.run_command(host, window, PALETTE));
    app.text(host, window, TextEvent::Commit(query.into()))
        .unwrap();
    let palette = app.palette.layer.palette();
    let first = palette.selected_row().map(|row| row.title.clone());
    let rows = palette.rows().iter().map(|row| row.title.clone());
    let rows = first.into_iter().chain(rows).collect();
    app.close_palette(host);
    rows
}

#[test]
fn only_a_removal_word_finds_a_removal() {
    let folder = empty_folder("removals-ordinary-search");
    let (mut app, mut host, window) = full_app(&folder);
    for query in ["ema 20", "ema 50", "rsi 14"] {
        add(&mut app, &mut host, window, query);
    }
    let ordinary = [
        "indicators",
        "ind",
        "rsi",
        "ema 20",
        "ema",
        "3",
        "20",
        "-",
        "restore rsi",
        "removed",
        "e",
        // The titles that remove something start with these.
        "r",
        "re",
        "rem",
        ">r",
        ">e",
        ">",
        ">ind",
    ];
    let request = |request: fn(String) -> ManagerRequest| request(RSI.into());
    for removed in [false, true] {
        if removed {
            app.change_bundled(&mut host, window, request(ManagerRequest::RemoveBundled));
        }
        for query in ordinary {
            let rows = found(&mut app, &mut host, window, query);
            let removes = rows.iter().find(|row| row.starts_with("Remove "));
            assert_eq!(removes, None, "{query}, removed: {removed}");
            assert!(!rows.iter().any(|row| row.starts_with('-')), "{query}");
        }
        let every = [
            "Remove EMA 20",
            "Remove EMA 20",
            "Remove EMA 50",
            "Remove RSI 14",
            "Remove 3 indicators",
        ];
        for query in ["remove", "remove ", ">remove", "remove ind"] {
            let mut rows = found(&mut app, &mut host, window, query);
            rows.truncate(5);
            assert_eq!(rows, every, "{query}, removed: {removed}");
        }
        // The watchlist's own comes after the indicators, or for a text that names it.
        let unlist = "Remove from watchlist";
        for (query, place) in [("remove", 5), ("remove ", 5), ("watch", 3), ("remove w", 0)] {
            let rows = found(&mut app, &mut host, window, query);
            let found = rows.iter().position(|row| row == unlist);
            assert_eq!(found, Some(place), "{query}: {rows:?}");
        }
        let rows = found(&mut app, &mut host, window, "remove e");
        assert_eq!(rows[..3], every[..3], "removed: {removed}");
        assert!(!rows.contains(&every[3].to_owned()));
    }
}

#[test]
fn the_watchlists_removal_comes_and_goes_as_the_text_changes() {
    let folder = empty_folder("removals-typed");
    let (mut app, mut host, window) = full_app(&folder);
    assert!(app.run_command(&mut host, window, PALETTE));
    let mut listed = |app: &mut AChart, typed: &str| {
        app.text(&mut host, window, TextEvent::Commit(typed.into()))
            .unwrap();
        let rows = app.palette.layer.palette().rows().iter();
        let listed = rows
            .filter(|row| row.title == "Remove from watchlist")
            .count();
        for _ in typed.chars() {
            press(
                app,
                &mut host,
                window,
                &named_key_press(NamedKey::Backspace),
            );
        }
        listed
    };
    for (typed, count) in [
        ("remove", 1),
        ("re", 0),
        ("watch", 1),
        ("remove", 1),
        ("e", 0),
    ] {
        assert_eq!(listed(&mut app, typed), count, "{typed}");
    }
}

#[test]
fn only_clear_takes_the_chart_for_every_indicator() {
    let folder = empty_folder("removals-chart-words");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "ema 50");
    let every = "Remove 2 indicators".to_owned();
    for query in [
        "delete chart",
        "remove chart",
        "drop the chart",
        "take off chart",
    ] {
        let rows = found(&mut app, &mut host, window, query);
        assert!(!rows.contains(&every), "{query}: {rows:?}");
    }
    for query in ["clear chart", "clear the chart", "delete all"] {
        assert_eq!(
            found(&mut app, &mut host, window, query)[0],
            every,
            "{query}"
        );
    }
}

#[test]
fn opening_the_search_ends_no_indicators() {
    let folder = empty_folder("removals-notice");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    assert!(app.run_command(&mut host, window, REMOVE));
    assert!(draws_text(&mut app, &mut host, window, "No indicators"));
    assert!(app.run_command(&mut host, window, PALETTE));
    assert!(!draws_text(&mut app, &mut host, window, "No indicators"));
    app.close_palette(&mut host);

    // Another notice stays.
    app.notices.show_passing(window, "Not saved");
    assert!(app.run_command(&mut host, window, PALETTE));
    assert!(draws_text(&mut app, &mut host, window, "Not saved"));
}

#[test]
fn a_reader_added_first_goes_with_what_it_reads() {
    let folder = empty_folder("removals-reader-first");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "ma sma 9");
    let listed = listed(&app, &host, window);
    reads(&mut host, listed[0].node, listed[1].node);
    let expected = ["Remove EMA 20", "Remove SMA 9 with EMA 20"];
    assert_eq!(labels(&app, &host, window), expected);
    search(&mut app, &mut host, window, "remove sma 9");
    assert_eq!(labels(&app, &host, window), [""; 0]);
    for one in listed {
        assert!(host.graph().description(one.node).is_none(), "{one:?}");
    }
    undo(&mut host, &mut app.windows);
    assert_eq!(labels(&app, &host, window), expected);
}

#[test]
fn a_preview_tells_the_shell_nothing() {
    let folder = empty_folder("removals-preview");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    assert!(app.run_command(&mut host, window, PALETTE));
    app.text(&mut host, window, TextEvent::Commit("ema 20".into()))
        .unwrap();
    rest_on_row(&mut app, &mut host, 1);
    assert!(app.palette.layer.is_previewing());
    app.before_step(&mut host, achart_core::Timestamp(7_000_000_000))
        .unwrap();
    assert!(app.palette.layer.is_previewing());
    assert!(!app.told.has_indicators, "it may go again");
    let enter = named_key_press(NamedKey::Enter);
    press(&mut app, &mut host, window, &enter);
    app.before_step(&mut host, achart_core::Timestamp(8_000_000_000))
        .unwrap();
    assert!(app.told.has_indicators);
}

#[test]
fn a_removal_takes_back_what_a_row_showed() {
    let folder = empty_folder("removals-over-preview");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let before = (added(&app, &host, window), host.graph().undo_label());
    let before = (before.0, before.1.map(str::to_owned));
    let shows = |app: &mut AChart, host: &mut Host, from: i64| {
        assert!(app.run_command(host, window, PALETTE));
        app.text(host, window, TextEvent::Commit("ema 50".into()))
            .unwrap();
        rest_on_row(app, host, from);
        assert!(app.palette.layer.is_previewing());
    };

    // The same box, whose text now names a removal.
    shows(&mut app, &mut host, 1);
    let all = primary_key("a", false);
    press(&mut app, &mut host, window, &all);
    app.text(&mut host, window, TextEvent::Commit("remove rsi".into()))
        .unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"]);
    undo(&mut host, &mut app.windows);
    assert_eq!(added(&app, &host, window), before.0);
    assert_eq!(host.graph().undo_label(), before.1.as_deref());

    // The page of an indicator, with the box still open.
    let rsi = rsi_node(&app, &host, window);
    app.open_settings_full(&mut host, window);
    shows(&mut app, &mut host, 100);
    app.apply_settings_actions(&mut host, window, vec![Action::RemoveIndicator(rsi)]);
    assert!(!app.palette.layer.is_previewing());
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"]);
    undo(&mut host, &mut app.windows);
    assert_eq!(added(&app, &host, window), before.0);
    assert_eq!(host.graph().undo_label(), before.1.as_deref());
}

#[test]
fn all_of_them_are_those_the_search_listed() {
    let folder = empty_folder("removals-listed");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    for query in ["ema 20", "ema 50", "rsi 14"] {
        add(&mut app, &mut host, window, query);
    }
    assert!(app.run_command(&mut host, window, PALETTE));
    let text = TextEvent::Commit("clear chart".into());
    app.text(&mut host, window, text).unwrap();
    // One goes and one comes before the next step.
    let first = listed(&app, &host, window)[0].node;
    let wires = host.graph().connections(first);
    let bars = wires
        .iter()
        .find(|wire| wire.to.node == first)
        .unwrap()
        .from;
    let chart = chart_of(&app, window);
    indicators::remove(&mut host, &mut app.windows, (chart, &[first]), "gone").unwrap();
    let late = add_plugin_node(&mut host, MOVING_AVERAGE);
    let graph = host.graph_mut();
    graph.set_owner(late, Some(Owner::Chart(chart))).unwrap();
    graph.connect(bars, late.input(0)).unwrap();
    assert_eq!(listed(&app, &host, window).len(), 3);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    let left: Vec<_> = listed(&app, &host, window)
        .iter()
        .map(|one| one.node)
        .collect();
    assert_eq!(left, [late], "the row didn't list it");
    assert_eq!(host.graph().undo_label(), Some("2 indicators removed"));
}

/// Presses the text `text` in `window`, the one drawn over the others.
fn press_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) {
    let commands = app.draw(host, window, SIZE).unwrap();
    let mut last_first = commands.iter().rev();
    let at = last_first.find_map(|command| find_text_origin(std::slice::from_ref(command), text));
    let at = at.expect(text);
    let at = Point::new(at.x + 4.0, at.y - 4.0);
    press_at(app, host, window, (at, Button::Primary));
}

#[test]
fn removing_from_its_page_first_sets_what_was_being_typed() {
    let folder = empty_folder("removals-half-typed");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let node = listed(&app, &host, window)[0].node;
    app.open_settings_full(&mut host, window);
    let page = Destination::Subject(Subject::Node(node));
    app.settings.as_mut().unwrap().open_destination(&host, page);
    press_text(&mut app, &mut host, window, "20");
    press(&mut app, &mut host, window, &primary_key("a", false));
    app.text(&mut host, window, TextEvent::Commit("50".into()))
        .unwrap();
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"], "typing");
    press_text(&mut app, &mut host, window, "Remove");
    assert_eq!(labels(&app, &host, window), [""; 0]);
    assert_eq!(host.graph().undo_label(), Some("EMA 50 removed"));
    undo(&mut host, &mut app.windows);
    assert_eq!(labels(&app, &host, window), ["Remove EMA 50"]);
    undo(&mut host, &mut app.windows);
    assert_eq!(labels(&app, &host, window), ["Remove EMA 20"]);
}

#[test]
fn a_removal_that_cant_finish_changes_nothing_and_says_so() {
    let folder = empty_folder("removals-fail");
    let (mut app, mut host, window) = full_app(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "rsi 14");
    let request = ManagerRequest::RemoveBundled(MOVING_AVERAGE.into());
    app.change_bundled(&mut host, window, request);
    let module = app.trust.modules().join(format!("{MOVING_AVERAGE}.wasm"));
    std::fs::remove_file(module).unwrap();
    let names = labels(&app, &host, window);
    let step = host.graph().undo_label().map(str::to_owned);
    let (drawn, shown) = (added(&app, &host, window), panes(&app, window));
    for (query, couldnt) in [
        ("remove all", "Couldn't remove 2 indicators"),
        ("remove ema 20", "Couldn't remove EMA 20"),
    ] {
        search(&mut app, &mut host, window, query);
        assert_eq!(labels(&app, &host, window), names, "{query}");
        assert_eq!(added(&app, &host, window), drawn);
        assert_eq!(panes(&app, window), shown);
        assert_eq!(host.graph().undo_label().map(str::to_owned), step);
        assert!(draws_text(&mut app, &mut host, window, couldnt), "{query}");
        for label in ["2 indicators removed", "EMA 20 removed"] {
            assert!(!draws_text(&mut app, &mut host, window, label), "{query}");
        }
    }
    search(&mut app, &mut host, window, "remove rsi 14");
    assert_eq!(labels(&app, &host, window), names[..1], "without it");
}

#[test]
fn a_box_left_open_lists_what_is_left() {
    let folder = empty_folder("removals-keep-open");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    for query in ["ema 20", "ema 50", "rsi 14"] {
        add(&mut app, &mut host, window, query);
    }
    assert!(app.run_command(&mut host, window, REMOVE));
    let titles = |app: &AChart| -> Vec<String> {
        let rows = app.palette.layer.palette().rows().iter();
        let rows = rows.filter(|row| row.group == achart_palette::RowGroup::BestMatch);
        rows.map(|row| row.title.clone()).collect()
    };
    assert_eq!(titles(&app).len(), 4);
    let first = listed(&app, &host, window)[0].node;
    let chart = chart_of(&app, window);
    indicators::remove(&mut host, &mut app.windows, (chart, &[first]), "gone").unwrap();
    app.before_step(&mut host, achart_core::Timestamp(1))
        .unwrap();
    let left = ["Remove EMA 50", "Remove RSI 14", "Remove 2 indicators"];
    assert_eq!(titles(&app), left);

    // A new length is a new name, for the same indicator.
    let own = LayerTarget {
        plugin: MOVING_AVERAGE.into(),
        scope: TargetScope::Node(listed(&app, &host, window)[0].node),
        variant: Variant::All,
    };
    host.set_layer_value(&own, "length", Some(Setting::Int(60)))
        .unwrap();
    app.before_step(&mut host, achart_core::Timestamp(2))
        .unwrap();
    let left = ["Remove EMA 60", "Remove RSI 14", "Remove 2 indicators"];
    assert_eq!(titles(&app), left);
}

#[test]
fn a_split_names_its_charts_as_their_tabs_do() {
    let folder = empty_folder("removals-chart-names");
    let (mut app, mut host, window) = app_with_rsi(&folder);
    let left = chart_of(&app, window);
    let name = |app: &AChart, host: &Host, chart| {
        let name = crate::charts::name_among(host, &app.windows, window, chart);
        name.unwrap_or_default()
    };
    assert_eq!(name(&app, &host, left), "", "one needs no name");
    let right = split(&mut app, &mut host, window);
    let named = |app: &AChart, host: &Host| [left, right].map(|chart| name(app, host, chart));
    assert_eq!(named(&app, &host), ["SAMPLE 1h · 1", "SAMPLE 1h · 2"]);
    let mut show = |symbol: &str, timeframe: &str| {
        host.set_chart_symbol(right, symbol.into()).unwrap();
        let set = host.set_chart_timeframe(right, timeframe.into());
        set.unwrap();
        named(&app, &host)
    };
    assert_eq!(show("BTC/USD", "1h"), ["SAMPLE 1h", "BTC/USD 1h"]);
    assert_eq!(show("SAMPLE", "4h"), ["SAMPLE 1h", "SAMPLE 4h"]);
    assert_eq!(show("SAMPLE", "1d")[1], "SAMPLE 1D");
    assert_eq!(show("SAMPLE", "2w")[1], "SAMPLE 2W");
    assert_eq!(show("SAMPLE", "")[1], "SAMPLE");
    assert_eq!(show("", "1h"), ["SAMPLE 1h", "Chart 2"]);
}
