use std::fs;

use achart_core::{
    ChartId, Drawing, DrawingPlacement, NodeId, Owner, Placement, Series, Timestamp,
};
use achart_desktop::{
    BundledState, Host, LogicalSize, ManagerRequest, MultiWindowApp, ShellChoice, ShellEffect,
    WindowKey,
};
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::settings_schema::ToSchema;

use crate::app::tests::{press, primary_key};
use crate::app::{AChart, PLUGINS, installed_commands};
use crate::bundled::{
    self, CANDLES, KRAKEN_SOURCE, LINE, MOVING_AVERAGE, SAMPLE_SOURCE, SHELL_DEFAULT, TRENDLINE,
    is_loaded,
};
use crate::removal::rows::Usage;
use crate::removal::{self, REMOVED_COMMAND};
use crate::test_support::{
    CATALOG_ID, PROVIDER_ID, add_kraken, add_plugin_node, app_without, catalog_wasm, empty_folder,
    full_app, named_key_press, provider_wasm, user_wasm,
};
use crate::trust::{Shown, Trust};
use crate::{charts, preferences, workspace};

const SIZE: LogicalSize<u32> = LogicalSize::new(1200, 800);

/// Every text `window` draws, with where it starts.
fn texts(app: &mut AChart, host: &mut Host, window: WindowKey) -> Vec<(String, Point)> {
    fn walk(commands: &[Command], by: Point, found: &mut Vec<(String, Point)>) {
        for command in commands {
            if let Command::Text {
                origin, content, ..
            } = command
            {
                let at = Point::new(origin.x + by.x, origin.y + by.y);
                found.push((content.clone(), at));
            } else if let Command::Clip {
                offset, commands, ..
            } = command
            {
                walk(
                    commands,
                    Point::new(by.x + offset.x, by.y + offset.y),
                    found,
                );
            }
        }
    }
    let mut found = Vec::new();
    let drawn = app.draw(host, window, SIZE).unwrap();
    walk(&drawn, Point::new(0.0, 0.0), &mut found);
    found
}

fn draws(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    texts(app, host, window)
        .iter()
        .any(|(content, _)| content == text)
}

fn click(app: &mut AChart, host: &mut Host, window: WindowKey, at: Point) {
    let pressed = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(at.x + 1.0, at.y - 2.0),
        modifiers: Modifiers::NONE,
    });
    app.input(host, window, &pressed, SIZE).unwrap();
}

/// Types `text` in `window` as the event loop does: only while the app has a text area there.
fn type_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    app.draw(host, window, SIZE).unwrap();
    assert!(
        app.text_area(host, window).is_some(),
        "typed text goes nowhere"
    );
    app.text(host, window, TextEvent::Commit(text.into()))
        .unwrap()
}

/// Clicks `label` on the manager's row that shows `name`.
fn click_in_row(app: &mut AChart, host: &mut Host, window: WindowKey, name: &str, label: &str) {
    let found = texts(app, host, window);
    // The manager draws last, over the window.
    let (_, row) = found.iter().rfind(|(text, _)| text == name).unwrap();
    let (_, at) = found
        .iter()
        .rfind(|(text, at)| text == label && (at.y - row.y).abs() < 6.0)
        .unwrap_or_else(|| panic!("no {label} beside {name}: {found:?}"));
    click(app, host, window, *at);
}

fn is_removed(host: &Host, id: &str) -> bool {
    let listed = removal::removed_ids(preferences::of(host))
        .iter()
        .any(|removed| removed == id);
    assert_eq!(listed, !is_loaded(host, id), "{id}'s list and host");
    listed
}

/// Asks the manager to do `request`, as a click does once it's confirmed.
fn ask(app: &mut AChart, host: &mut Host, window: WindowKey, request: ManagerRequest) {
    app.change_bundled(host, window, request);
}

fn remove(app: &mut AChart, host: &mut Host, window: WindowKey, id: &str) {
    ask(app, host, window, ManagerRequest::RemoveBundled(id.into()));
}

fn restore(app: &mut AChart, host: &mut Host, window: WindowKey, id: &str) {
    ask(app, host, window, ManagerRequest::RestoreBundled(id.into()));
}

#[test]
fn a_used_plugin_asks_goes_and_comes_back_with_undo() {
    let folder = empty_folder("remove-sample");
    let (mut app, mut host, window) = full_app(&folder);
    let node = workspace::sample_node(&host).unwrap();
    assert!(app.run_command(&mut host, window, PLUGINS));
    click_in_row(&mut app, &mut host, window, "Sample", "Remove");
    assert!(!is_removed(&host, SAMPLE_SOURCE), "it asks first");
    assert!(draws(&mut app, &mut host, window, "1 chart goes empty"));
    click_in_row(&mut app, &mut host, window, "Sample", "Remove");
    assert!(is_removed(&host, SAMPLE_SOURCE));
    assert_eq!(workspace::sample_node(&host), None);
    assert!(draws(&mut app, &mut host, window, "Removed Sample"));
    assert!(
        draws(&mut app, &mut host, window, "Sample removed"),
        "on the chart"
    );

    click_in_row(&mut app, &mut host, window, "Sample", "Undo");
    assert!(!is_removed(&host, SAMPLE_SOURCE));
    assert_eq!(workspace::sample_node(&host), Some(node), "the same node");
    assert!(!draws(&mut app, &mut host, window, "Removed Sample"));
    assert!(app.trust.is_open(), "the manager stays");
}

#[test]
fn an_unused_plugin_goes_at_once() {
    let folder = empty_folder("remove-line");
    let (mut app, mut host, window) = full_app(&folder);
    app.run_command(&mut host, window, PLUGINS);
    click_in_row(&mut app, &mut host, window, "Line", "Remove");
    assert!(is_removed(&host, LINE));
    let said = "Removed · was not used";
    assert!(draws(&mut app, &mut host, window, said));
    let palette = app.run_command(&mut host, window, "plugins.restore.chart.line");
    assert!(
        palette && !is_removed(&host, LINE),
        "its command restores it"
    );
    let gone = !app.run_command(&mut host, window, "no.such.command");
    assert!(gone, "an unknown command does nothing");
}

#[test]
fn restoring_a_plugin_the_app_doesnt_bundle_says_nothing() {
    let folder = empty_folder("restore-unknown");
    let (mut app, mut host, window) = full_app(&folder);
    app.run_command(&mut host, window, "plugins.restore.no.such");
    assert!(!app.notices.shows(window));
}

#[test]
fn the_mark_and_the_restore_commands_outlast_a_rebound_key() {
    let folder = empty_folder("remove-rebind");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, CANDLES);
    press(&mut app, &mut host, window, &primary_key("p", true));
    type_text(&mut app, &mut host, window, "Plugins");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::ArrowRight),
    );
    app.rebind(&mut host, window, &achart_palette::KeyEdit::Remove);
    let plugins = primary_key("x", true);
    let Input::Key(event) = &plugins else {
        panic!("a key");
    };
    assert_eq!(app.keymap.command_for(event), None, "the key is free");
    let found = texts(&mut app, &mut host, window);
    let said = found.iter().filter(|(text, _)| text == "Candles removed");
    assert_eq!(said.count(), 2, "the status bar still says so");
}

#[test]
fn a_required_plugin_goes_only_once_its_name_is_typed() {
    let folder = empty_folder("remove-candles");
    let (mut app, mut host, window) = full_app(&folder);
    app.run_command(&mut host, window, PLUGINS);
    click_in_row(&mut app, &mut host, window, "Candles", "Remove");
    assert!(draws(&mut app, &mut host, window, "Bars leave 1 chart"));
    assert!(draws(
        &mut app,
        &mut host,
        window,
        "New charts draw no bars"
    ));
    let enter = named_key_press(NamedKey::Enter);
    assert!(
        type_text(&mut app, &mut host, window, "Candle"),
        "the field draws"
    );
    press(&mut app, &mut host, window, &enter);
    assert!(!is_removed(&host, CANDLES), "the name isn't whole");
    type_text(&mut app, &mut host, window, "s");
    press(&mut app, &mut host, window, &enter);
    assert!(is_removed(&host, CANDLES));
    let commands = installed_commands(&host).commands;
    let mark = commands
        .iter()
        .find(|command| command.id == REMOVED_COMMAND);
    assert_eq!(mark.unwrap().title, "Candles removed", "for the status bar");

    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );
    assert!(!app.trust.is_open());
    let found = texts(&mut app, &mut host, window);
    let said = found.iter().filter(|(text, _)| text == "Candles removed");
    assert_eq!(said.count(), 2, "the chart and the status bar say so");
    let notice = found.iter().any(|(text, _)| text == "Candles missing");
    assert!(!notice, "no notice repeats it");
    let (_, button) = found.iter().rfind(|(text, _)| text == "Restore").unwrap();
    click(&mut app, &mut host, window, *button);
    assert!(
        !is_removed(&host, CANDLES),
        "a chart's Restore brings it back"
    );
    assert!(!app.trust.is_open(), "without the manager");
    assert!(draws(&mut app, &mut host, window, "Candles restored"));
}

#[test]
fn the_status_bars_mark_opens_the_manager() {
    let folder = empty_folder("remove-mark");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, CANDLES);
    let found = texts(&mut app, &mut host, window);
    let lowest = found
        .iter()
        .filter(|(text, _)| text == "Candles removed")
        .max_by(|a, b| a.1.y.total_cmp(&b.1.y))
        .unwrap();
    assert!(lowest.1.y > 780.0, "at the window's foot: {:?}", lowest.1);
    click(&mut app, &mut host, window, lowest.1);
    assert!(matches!(app.trust.shown, Some(Shown::Manager(_))));
}

#[test]
fn without_the_shell_the_keys_still_bring_it_back() {
    let folder = empty_folder("remove-shell");
    let (mut app, mut host, window) = full_app(&folder);
    app.draw(&mut host, window, SIZE).unwrap();
    remove(&mut app, &mut host, window, SHELL_DEFAULT);
    assert!(is_removed(&host, SHELL_DEFAULT));
    assert_eq!(host.shell(), None);
    assert!(
        !draws(&mut app, &mut host, window, "Indicators"),
        "no top bar"
    );
    assert!(
        draws(&mut app, &mut host, window, "Plugins"),
        "the host's bar"
    );

    press(&mut app, &mut host, window, &primary_key("x", true));
    assert!(matches!(app.trust.shown, Some(Shown::Manager(_))));
    click_in_row(&mut app, &mut host, window, "Workstation", "Restore");
    assert!(!is_removed(&host, SHELL_DEFAULT));
    assert_eq!(host.shell(), Some(SHELL_DEFAULT), "it runs again");
    assert_eq!(host.shell_failure(), None);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );

    remove(&mut app, &mut host, window, SHELL_DEFAULT);
    press(&mut app, &mut host, window, &primary_key("k", false));
    assert_eq!(
        app.palette.layer.window(),
        Some(window),
        "the palette opens"
    );
    type_text(&mut app, &mut host, window, "Restore Work");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert_eq!(host.shell(), Some(SHELL_DEFAULT), "from the palette");
    assert!(draws(&mut app, &mut host, window, "Workstation restored"));
}

#[test]
fn a_shell_the_user_turned_away_from_stays_off_when_restored() {
    let folder = empty_folder("restore-other-shell");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, SHELL_DEFAULT);
    let schema = crate::SETTINGS.to_schema();
    let saved = preferences::of_mut(&mut host).unwrap();
    ShellChoice::None.save(saved, &schema).unwrap();
    restore(&mut app, &mut host, window, SHELL_DEFAULT);
    assert!(!is_removed(&host, SHELL_DEFAULT));
    assert_eq!(host.shell(), None);
}

#[test]
fn restoring_another_plugin_leaves_the_shell_running() {
    let folder = empty_folder("restore-keeps-shell");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, LINE);
    host.stop_shell();
    restore(&mut app, &mut host, window, LINE);
    assert_eq!(host.shell(), None, "only a restored shell starts");
}

#[test]
fn restore_defaults_brings_back_every_removed_plugin() {
    let folder = empty_folder("restore-defaults");
    let (mut app, mut host, window) = full_app(&folder);
    app.run_command(&mut host, window, PLUGINS);
    let ids: Vec<&str> = bundled::table().iter().map(|plugin| plugin.id).collect();
    for id in &ids {
        remove(&mut app, &mut host, window, id);
        assert!(is_removed(&host, id));
    }
    let Some(Shown::Manager(manager)) = &app.trust.shown else {
        panic!("the manager stays open");
    };
    assert_eq!(manager.bundled().len(), ids.len());
    assert!(
        manager
            .bundled()
            .iter()
            .all(|row| row.state == BundledState::Removed)
    );
    let saved = preferences::of_mut(&mut host).unwrap();
    removal::add_removed(saved, "ind.later").unwrap();
    ask(&mut app, &mut host, window, ManagerRequest::RestoreDefaults);
    for id in &ids {
        assert!(!is_removed(&host, id));
    }
    assert_eq!(removal::removed_ids(preferences::of(&host)), ["ind.later"]);
    assert_eq!(host.shell(), Some(SHELL_DEFAULT));
    assert!(workspace::sample_node(&host).is_some());
    assert!(app.trust.is_open());
}

#[test]
fn a_plugin_that_doesnt_load_stays_removed_and_says_so() {
    let folder = empty_folder("restore-fails");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, LINE);
    fs::remove_file(app.trust.modules().join("chart.line.wasm")).unwrap();
    app.run_command(&mut host, window, PLUGINS);
    restore(&mut app, &mut host, window, LINE);
    assert!(is_removed(&host, LINE));
    assert!(!app.trust.is_open(), "it would cover the notice");
    assert!(draws(&mut app, &mut host, window, "Couldn't restore Line"));
}

#[test]
fn a_removal_that_cant_be_saved_changes_nothing() {
    let folder = empty_folder("remove-unsaved");
    let (mut app, mut host, window) = full_app(&folder);
    // A folder where the preferences file goes can't be written over.
    fs::create_dir_all(preferences::of(&host).path()).unwrap();
    app.run_command(&mut host, window, PLUGINS);
    remove(&mut app, &mut host, window, LINE);
    assert!(!is_removed(&host, LINE));
    assert!(draws(&mut app, &mut host, window, "Couldn't remove Line"));
}

#[test]
fn a_plugin_another_needs_runs_until_quit() {
    let folder = empty_folder("remove-needed");
    let (mut app, mut host, window) = full_app(&folder);
    let table = vec![bundled::Bundled {
        id: PROVIDER_ID,
        grants: Vec::new(),
        required: false,
    }];
    app.trust = Trust::new(crate::installed::folder_in(&folder), table);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    host.load_plugin(&user_wasm(), &[]).unwrap();
    remove(&mut app, &mut host, window, PROVIDER_ID);
    assert_eq!(removal::removed_ids(preferences::of(&host)), [PROVIDER_ID]);
    assert!(host.manifest(PROVIDER_ID).is_some());
    let said = "Provider needed until quit";
    assert!(draws(&mut app, &mut host, window, said));
    restore(&mut app, &mut host, window, PROVIDER_ID);
    assert!(
        removal::removed_ids(preferences::of(&host)).is_empty(),
        "kept"
    );
}

#[test]
fn only_bundled_plugins_are_removed_or_restored_here() {
    let folder = empty_folder("remove-installed");
    let (mut app, mut host, window) = full_app(&folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    remove(&mut app, &mut host, window, CATALOG_ID);
    assert!(host.manifest(CATALOG_ID).is_some());
    assert!(removal::removed_ids(preferences::of(&host)).is_empty());
    let missing = ShellEffect::RestorePlugin {
        window,
        plugin: "test.gone".into(),
    };
    assert!(app.apply_shell_effect(&mut host, missing));
    assert!(app.trust.is_open(), "one to install opens the manager");
}

#[test]
fn removed_plugins_stay_out_after_a_restart_and_the_work_comes_back() {
    let folder = empty_folder("remove-restart");
    let (mut app, mut host, window) = full_app(&folder);
    let node = workspace::sample_node(&host).unwrap();
    for id in [SAMPLE_SOURCE, CANDLES] {
        remove(&mut app, &mut host, window, id);
    }
    app.save_leaving(&mut host).unwrap();
    drop((app, host));

    let (mut app, mut host, window) = app_without(&folder, &[SAMPLE_SOURCE, CANDLES]);
    assert!(draws(&mut app, &mut host, window, "Candles removed"));
    restore(&mut app, &mut host, window, CANDLES);
    assert!(draws(&mut app, &mut host, window, "Sample removed"));
    restore(&mut app, &mut host, window, SAMPLE_SOURCE);
    assert_eq!(workspace::sample_node(&host), Some(node));
    assert!(!draws(&mut app, &mut host, window, "Nothing to draw"));
    assert_eq!(host.graph().undo_label(), None, "neither is an undo step");
}

#[test]
fn a_new_workspace_starts_without_a_source_and_gets_the_sample_back() {
    let folder = empty_folder("start-no-source");
    let (mut app, mut host, window) = app_without(&folder, &[SAMPLE_SOURCE, CANDLES]);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    assert_eq!(host.graph().descriptions().count(), 0);
    assert!(charts::candles_of(host.graph(), chart).is_none());
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "");
    app.draw(&mut host, window, SIZE).unwrap();

    restore(&mut app, &mut host, window, SAMPLE_SOURCE);
    let sample = workspace::sample_node(&host).unwrap();
    let (_, candles) = charts::candles_of(host.graph(), chart).unwrap();
    assert_eq!(candles.inputs, [sample.output(0)]);
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SAMPLE");
    assert!(draws(&mut app, &mut host, window, "Candles removed"));
    restore(&mut app, &mut host, window, CANDLES);
    assert!(!draws(&mut app, &mut host, window, "Nothing to draw"));
}

/// A node of Kraken's plugin that `chart` owns and draws, as an entry opened on it.
fn draw_kraken(app: &AChart, host: &mut Host, window: WindowKey, chart: ChartId) -> NodeId {
    let node = add_kraken(host);
    let graph = host.graph_mut();
    graph.set_owner(node, Some(Owner::Chart(chart))).unwrap();
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(graph, &app.bars, chart, layout, node).unwrap();
    node
}

fn chart_in(app: &AChart, window: WindowKey) -> ChartId {
    app.windows.window(window).unwrap().focus().unwrap()
}

fn is_live(host: &Host, node: NodeId) -> bool {
    host.graph().description(node).is_some()
}

#[test]
fn a_closed_charts_source_doesnt_come_back_live() {
    let folder = empty_folder("restore-closed-chart");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let chart = chart_in(&app, other);
    let kraken = draw_kraken(&app, &mut host, other, chart);
    let shared = add_kraken(&mut host);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.close_requested(&mut host, other).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(!is_live(&host, kraken), "its feed stays closed");
    assert!(host.unbuilt_nodes().is_empty(), "and no save keeps it");
    assert!(is_live(&host, shared), "one that never had an owner stays");
}

#[test]
fn a_closed_charts_source_another_chart_draws_becomes_its_own() {
    let folder = empty_folder("restore-split-chart");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let kraken = draw_kraken(&app, &mut host, other, chart_in(&app, other));
    let chart = chart_in(&app, window);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(host.graph_mut(), &app.bars, chart, layout, kraken).unwrap();
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.close_requested(&mut host, other).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(charts::source_of(host.graph(), chart), Some(kraken));
}

#[test]
fn a_source_replaced_while_removed_goes_when_its_workspace_opens_again() {
    let folder = empty_folder("restore-elsewhere");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let old = draw_kraken(&app, &mut host, window, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    // An entry of another source opened on the chart: it owns a second source, which it draws.
    let sample = workspace::add_sample(&mut host).unwrap();
    let graph = host.graph_mut();
    graph.set_owner(sample, Some(Owner::Chart(chart))).unwrap();
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(graph, &app.bars, chart, layout, sample).unwrap();

    app.new_workspace(&mut host, "other").unwrap();
    let window = app.windows.keys()[0];
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.open_folder(&mut host, &folder).unwrap();
    assert!(!is_live(&host, old), "the replaced source is gone");
    let window = app.windows.keys()[0];
    let chart = chart_in(&app, window);
    assert_eq!(charts::source_of(host.graph(), chart), Some(sample));
}

#[test]
fn a_new_type_for_a_chart_without_its_candles_says_why_not() {
    let folder = empty_folder("remove-chart-type");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, CANDLES);
    assert!(app.run_command(&mut host, window, "chart.type.chart.line"));
    assert!(app.notices.shows(window));
}

/// Adds a moving average of what `chart` draws, with the line that draws it, as Indicators does.
fn add_average(host: &mut Host, chart: ChartId) -> NodeId {
    let node = add_plugin_node(host, MOVING_AVERAGE);
    let graph = host.graph_mut();
    graph.set_owner(node, Some(Owner::Chart(chart))).unwrap();
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    let Placement { pane, axis, .. } = candles.placements[0];
    let line = Series {
        kind: LINE.into(),
        settings: Vec::new(),
        settings_version: None,
        inputs: vec![node.output(0)],
        owner: Some(Owner::Chart(chart)),
        placements: vec![Placement { chart, pane, axis }],
    };
    graph.add_series(line).unwrap();
    charts::feed_readers(host, chart, None);
    node
}

/// Whether the average `node` reads what `chart` draws and has values of it after a step.
fn is_fed(host: &mut Host, chart: ChartId, node: NodeId, minute: i64) -> bool {
    let bars = charts::bars_of(host.graph(), chart).unwrap();
    let wires = host.graph().connections(node);
    let reads = wires
        .iter()
        .any(|wire| wire.from == bars && wire.to == node.input(0));
    host.graph_mut().wake(bars.node);
    host.step(Timestamp(minute * 60_000_000_000)).unwrap();
    let rows = host
        .graph()
        .output(node.output(0))
        .map(achart_core::Dataset::row_count);
    reads && rows.is_some_and(|rows| rows > 0)
}

/// Draws `node` on the chart of `window`, whose indicators follow it, as opening an entry does.
fn move_to(app: &AChart, host: &mut Host, window: WindowKey, node: NodeId) {
    let chart = chart_in(app, window);
    let before = charts::bars_of(host.graph(), chart);
    let graph = host.graph_mut();
    graph.set_owner(node, Some(Owner::Chart(chart))).unwrap();
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(graph, &app.bars, chart, layout, node).unwrap();
    charts::feed_readers(host, chart, before);
}

#[test]
fn an_average_comes_back_fed_after_it_or_its_source_was_removed() {
    let folder = empty_folder("restore-average");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let average = add_average(&mut host, chart);
    assert!(is_fed(&mut host, chart, average, 1));
    assert_eq!(Usage::of(&host, MOVING_AVERAGE).charts, 1);
    let label = host.graph().undo_label().map(str::to_owned);
    for (minute, id) in [(2, MOVING_AVERAGE), (3, SAMPLE_SOURCE), (4, LINE)] {
        remove(&mut app, &mut host, window, id);
        assert_eq!(
            host.graph().series_in_order().count(),
            2,
            "{id}: the line stays"
        );
        restore(&mut app, &mut host, window, id);
        assert!(is_fed(&mut host, chart, average, minute), "{id} is back");
    }
    assert_eq!(host.graph().undo_label(), label.as_deref(), "no undo steps");
}

#[test]
fn an_average_restored_after_its_chart_moved_reads_what_the_chart_draws() {
    let folder = empty_folder("restore-average-moved");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let average = add_average(&mut host, chart);
    remove(&mut app, &mut host, window, MOVING_AVERAGE);
    let other = workspace::add_sample(&mut host).unwrap();
    move_to(&app, &mut host, window, other);
    restore(&mut app, &mut host, window, MOVING_AVERAGE);
    assert!(is_fed(&mut host, chart, average, 1), "not the first sample");
    let wires = host.graph().connections(average);
    assert_eq!(wires.len(), 1);
    assert_eq!(wires[0].from.node, other);
}

#[test]
fn an_averages_old_wire_doesnt_keep_a_replaced_source() {
    for order in [
        [KRAKEN_SOURCE, MOVING_AVERAGE],
        [MOVING_AVERAGE, KRAKEN_SOURCE],
    ] {
        let folder = empty_folder("restore-average-both");
        let (mut app, mut host, window) = full_app(&folder);
        let chart = chart_in(&app, window);
        let kraken = add_kraken(&mut host);
        move_to(&app, &mut host, window, kraken);
        let average = add_average(&mut host, chart);
        for id in order {
            remove(&mut app, &mut host, window, id);
        }
        let other = workspace::add_sample(&mut host).unwrap();
        move_to(&app, &mut host, window, other);
        for id in order {
            restore(&mut app, &mut host, window, id);
        }
        assert!(!is_live(&host, kraken), "{order:?}: no feed left behind");
        assert!(is_fed(&mut host, chart, average, 1), "{order:?}");
    }
}

#[test]
fn an_average_that_followed_its_chart_lets_the_old_source_go() {
    let folder = empty_folder("restore-average-followed");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let kraken = add_kraken(&mut host);
    move_to(&app, &mut host, window, kraken);
    let average = add_average(&mut host, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let other = workspace::add_sample(&mut host).unwrap();
    move_to(&app, &mut host, window, other);
    assert!(is_fed(&mut host, chart, average, 1), "it follows meanwhile");
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(!is_live(&host, kraken));
    assert!(is_fed(&mut host, chart, average, 2));
}

#[test]
fn a_workspace_opens_with_its_averages_on_what_its_charts_draw() {
    let folder = empty_folder("restore-average-elsewhere");
    let (mut app, mut host, window) = full_app(&folder);
    let average = {
        let chart = chart_in(&app, window);
        add_average(&mut host, chart)
    };
    remove(&mut app, &mut host, window, MOVING_AVERAGE);
    let other = workspace::add_sample(&mut host).unwrap();
    move_to(&app, &mut host, window, other);
    app.new_workspace(&mut host, "other").unwrap();
    let window = app.windows.keys()[0];
    restore(&mut app, &mut host, window, MOVING_AVERAGE);
    app.open_folder(&mut host, &folder).unwrap();
    let chart = chart_in(&app, app.windows.keys()[0]);
    assert!(is_fed(&mut host, chart, average, 1));
    assert_eq!(host.graph().connections(average)[0].from.node, other);
}

#[test]
fn averages_and_drawings_come_back_after_a_restart_without_their_plugins() {
    let folder = empty_folder("restore-average-restart");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let average = add_average(&mut host, chart);
    let (_, candles) = charts::candles_of(host.graph(), chart).unwrap();
    let placement = DrawingPlacement {
        chart,
        pane: candles.placements[0].pane,
        axis: None,
    };
    let drawing = Drawing {
        tool: TRENDLINE.into(),
        state: Vec::new(),
        placement,
    };
    host.graph_mut().add_drawing(drawing.clone()).unwrap();
    host.set_active_tool(Some(TRENDLINE)).unwrap();
    app.run_command(&mut host, window, PLUGINS);
    click_in_row(&mut app, &mut host, window, "Trend line", "Remove");
    assert!(draws(&mut app, &mut host, window, "1 drawing hides"));
    click_in_row(&mut app, &mut host, window, "Trend line", "Remove");
    assert!(is_removed(&host, TRENDLINE));
    assert!(draws(&mut app, &mut host, window, "Removed Trend line"));
    assert_eq!(host.active_tool(), None, "nothing to draw with");
    let tools = |host: &Host| {
        let commands = installed_commands(host).commands;
        commands
            .iter()
            .any(|command| command.id == "tool.use.tool.trendline")
    };
    assert!(!tools(&host));
    remove(&mut app, &mut host, window, MOVING_AVERAGE);
    app.save_leaving(&mut host).unwrap();
    drop((app, host));

    let (mut app, mut host, window) = app_without(&folder, &[MOVING_AVERAGE, TRENDLINE]);
    assert!(is_removed(&host, TRENDLINE) && is_removed(&host, MOVING_AVERAGE));
    assert_eq!(host.graph().drawings().next().unwrap().1, &drawing);
    app.run_command(&mut host, window, "plugins.restore.tool.trendline");
    assert!(draws(&mut app, &mut host, window, "Trend line restored"));
    assert!(tools(&host), "its button and key are back");
    restore(&mut app, &mut host, window, MOVING_AVERAGE);
    let chart = chart_in(&app, window);
    assert!(is_fed(&mut host, chart, average, 1));
    let names = removal::restore_commands(&host).count();
    assert_eq!(names, 0, "nothing left to restore");
}

#[test]
fn a_workspace_changed_by_the_start_is_saved_again() {
    let folder = empty_folder("start-as-saved");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    app.save_leaving(&mut host).unwrap();
    let mut started = |change: &dyn Fn(&mut Host, ChartId)| {
        host.open_workspace(&folder).unwrap();
        change(&mut host, chart);
        let case = folder.join("case");
        host.save_workspace(&case, &app.windows.saved()).unwrap();
        let mut opening = crate::Opening::chosen(&case, workspace::Location::Elsewhere);
        let bars = crate::test_support::bars();
        let mut dialogs = achart_desktop::Dialogs::new();
        crate::start(&mut host, &mut opening, &bars, &mut dialogs)
            .unwrap()
            .2
    };
    assert!(started(&|_, _| {}), "as it was saved");
    let candles = |host: &Host, chart| charts::candles_of(host.graph(), chart).unwrap().0;
    let placed = started(&|host, chart| {
        let id = candles(host, chart);
        host.graph_mut().remove_series(id);
    });
    assert!(!placed, "a chart got candles");
    let refed = started(&|host, chart| {
        let average = add_average(host, chart);
        host.graph_mut().disconnect(average.input(0));
    });
    assert!(!refed, "an average got its bars");
    let replaced = started(&|host, chart| {
        for draws in [false, true] {
            let node = add_kraken(host);
            let graph = host.graph_mut();
            graph.set_owner(node, Some(Owner::Chart(chart))).unwrap();
            if draws {
                let (id, series) = charts::candles_of(graph, chart).unwrap();
                let inputs = vec![node.output(0)];
                let series = Series {
                    inputs,
                    ..series.clone()
                };
                graph.set_series(id, series).unwrap();
            }
        }
    });
    assert!(!replaced, "a replaced source went");
}

#[test]
fn the_readout_never_shows_volume_as_the_price() {
    let folder = empty_folder("remove-readout");
    let (mut app, mut host, window) = full_app(&folder);
    app.bars = crate::test_support::bars_with_volume();
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let chart = chart_in(&app, other);
    let average = add_average(&mut host, chart);
    assert!(is_fed(&mut host, chart, average, 1));
    let volume = |app: &mut AChart, host: &mut Host| {
        let found = texts(app, host, other);
        let (legend, _) = found
            .iter()
            .find(|(text, _)| text.starts_with("Vol "))
            .unwrap();
        let number = legend.trim_start_matches("Vol ").to_owned();
        found.iter().any(|(text, _)| *text == number)
    };
    assert!(
        !volume(&mut app, &mut host),
        "the price is the candles' close"
    );
    remove(&mut app, &mut host, window, CANDLES);
    assert!(
        !volume(&mut app, &mut host),
        "no number rather than a wrong one"
    );
    let state = |host: &Host| host.command_state(None, REMOVED_COMMAND);
    assert_eq!(state(&host), Some(true));
    restore(&mut app, &mut host, window, CANDLES);
    assert_eq!(state(&host), Some(false));
}
