use achart_core::{ChartId, Settings, Timestamp};
use achart_desktop::{
    AddToChart, CommandRef, Host, LogicalSize, MultiWindowApp, Owner, PaneChoice, WindowKey,
    chord_from_text,
};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::shell::KeyboardTarget;

use super::{POINTER, drawing_count};
use crate::app::tests::{app, app_with_shell, has_text, open_other, primary_key};
use crate::app::{AChart, NEW_WORKSPACE, PALETTE, PLUGINS, REDO, UNDO, installed_commands};
use crate::bundled::{LINE, MOVING_AVERAGE, TRENDLINE, tool_command};
use crate::test_support::{
    LONG_TOOL_ID, bars_with_volume, empty_folder, line_wasm, long_id_tool_wasm,
    moving_average_wasm, named_key_press, trendline_wasm, volume_wasm,
};
use crate::{charts, workspace};

const SIZE: LogicalSize<u32> = LogicalSize::new(1200, 800);
/// The ends of the line [`draw_line`] drags on the chart.
const FROM: Point = Point::new(400.0, 350.0);
const TO: Point = Point::new(700.0, 450.0);
const MIDDLE: Point = Point::new(550.0, 400.0);

/// The app with the trend line, its shell and a chart that has drawn its first bars.
fn drawing_app(test: &str) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app_with_shell(&empty_folder(test));
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    for minute in 0..3 {
        let now = Timestamp(minute * 60_000_000_000);
        app.before_step(&mut host, now).unwrap();
        host.step(now).unwrap();
    }
    let window = app.windows.keys()[0];
    app.draw(&mut host, window, SIZE).unwrap();
    (app, host, window)
}

fn send(app: &mut AChart, host: &mut Host, window: WindowKey, input: &Input) {
    app.input(host, window, input, SIZE).unwrap();
    app.draw(host, window, SIZE).unwrap();
}

fn drag(app: &mut AChart, host: &mut Host, window: WindowKey, [from, to]: [Point; 2]) {
    for (action, point) in [
        (PointerAction::Moved, from),
        (PointerAction::Pressed(Button::Primary), from),
        (PointerAction::Moved, to),
        (PointerAction::Released(Button::Primary), to),
    ] {
        let event = PointerEvent {
            action,
            point,
            modifiers: Modifiers::NONE,
        };
        send(app, host, window, &Input::Pointer(event));
    }
}

fn use_trendline(app: &mut AChart, host: &mut Host, window: WindowKey) {
    assert!(app.run_command(host, window, &trendline_command()));
}

fn trendline_command() -> String {
    tool_command(TRENDLINE).unwrap()
}

/// Draws a line from [`FROM`] to [`TO`], which stays selected.
fn draw_line(app: &mut AChart, host: &mut Host, window: WindowKey) {
    use_trendline(app, host, window);
    drag(app, host, window, [FROM, TO]);
}

/// The saved state of each drawing, in order.
fn states(host: &Host) -> Vec<Vec<u8>> {
    host.graph()
        .drawings()
        .map(|(_, drawing)| drawing.state.clone())
        .collect()
}

fn undo(app: &mut AChart, host: &mut Host, window: WindowKey) {
    assert!(app.run_command(host, window, UNDO));
}

#[test]
fn drawing_moving_reshaping_and_removing_a_line_are_one_undo_step_each() {
    let (mut app, mut host, window) = drawing_app("tool-steps");
    draw_line(&mut app, &mut host, window);
    let drawn = states(&host);
    assert_eq!(drawn.len(), 1);
    assert_eq!(host.active_tool(), None, "one line per pick of the tool");

    let below = Point::new(MIDDLE.x, MIDDLE.y + 60.0);
    drag(&mut app, &mut host, window, [MIDDLE, below]);
    let moved = states(&host);
    assert_ne!(moved, drawn, "the body moves the line");

    let end = Point::new(TO.x, TO.y + 60.0);
    let elsewhere = Point::new(TO.x - 100.0, TO.y - 100.0);
    drag(&mut app, &mut host, window, [end, elsewhere]);
    let reshaped = states(&host);
    assert_ne!(reshaped, moved, "the handle moves an end");

    send(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Delete),
    );
    assert_eq!(drawing_count(&host), 0);

    for expected in [&reshaped, &moved, &drawn, &Vec::new()] {
        undo(&mut app, &mut host, window);
        assert_eq!(states(&host), *expected);
    }
    for expected in [&drawn, &moved, &reshaped, &Vec::new()] {
        assert!(app.run_command(&mut host, window, REDO));
        assert_eq!(states(&host), *expected);
    }
}

#[test]
fn removing_a_line_offers_undo_and_other_keys_dont() {
    for key in [NamedKey::Delete, NamedKey::Backspace] {
        let (mut app, mut host, window) = drawing_app(&format!("tool-remove-{key:?}"));
        draw_line(&mut app, &mut host, window);
        let toast = |app: &mut AChart, host: &mut Host| {
            has_text(&app.draw(host, window, SIZE).unwrap(), "Drawing removed")
        };
        send(&mut app, &mut host, window, &named_key_press(NamedKey::Tab));
        assert!(!toast(&mut app, &mut host), "drawing alone shows no toast");
        send(&mut app, &mut host, window, &named_key_press(key));
        assert_eq!(drawing_count(&host), 0, "{key:?}");
        assert!(toast(&mut app, &mut host), "{key:?}");
    }
}

#[test]
fn delete_with_nothing_selected_removes_nothing_and_shows_nothing() {
    let (mut app, mut host, window) = drawing_app("tool-remove-none");
    draw_line(&mut app, &mut host, window);
    send(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );
    send(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Delete),
    );
    assert_eq!(drawing_count(&host), 1);
    let drawn = app.draw(&mut host, window, SIZE).unwrap();
    assert!(!has_text(&drawn, "Drawing removed"));
}

#[test]
fn only_a_press_of_delete_or_backspace_counts_as_a_removal() {
    let key = |key, state| {
        Input::Key(KeyEvent {
            unmodified: Key::Named(key),
            key: Key::Named(key),
            state,
            modifiers: Modifiers::NONE,
        })
    };
    assert!(super::is_delete(&key(NamedKey::Delete, KeyState::Pressed)));
    assert!(super::is_delete(&key(
        NamedKey::Backspace,
        KeyState::Pressed
    )));
    assert!(!super::is_delete(&key(
        NamedKey::Delete,
        KeyState::Released
    )));
    assert!(!super::is_delete(&key(NamedKey::Enter, KeyState::Pressed)));
}

#[test]
fn backspace_in_a_text_field_leaves_the_selected_line() {
    let (mut app, mut host, window) = drawing_app("tool-text-field");
    draw_line(&mut app, &mut host, window);
    assert!(app.run_command(&mut host, window, PALETTE));
    app.text(&mut host, window, TextEvent::Commit("trend".into()))
        .unwrap();
    for key in [NamedKey::Backspace, NamedKey::Delete] {
        send(&mut app, &mut host, window, &named_key_press(key));
    }
    assert_eq!(app.palette.layer.palette().query(), "tren");
    assert_eq!(drawing_count(&host), 1);
}

/// The title and the shortcut of each of the open palette's rows for the tools.
fn tool_rows(app: &AChart) -> Vec<(String, Option<String>)> {
    app.palette
        .inputs
        .commands
        .app_commands
        .iter()
        .filter(|row| row.command.id.starts_with("tool."))
        .map(|row| (row.command.title.clone(), row.shortcut.clone()))
        .collect()
}

/// The app's command `command`, as the keymap names it.
fn app_command(command: String) -> CommandRef {
    CommandRef {
        owner: Owner::App,
        command,
    }
}

#[test]
fn the_palette_lists_the_tools_with_their_shortcuts() {
    let (mut app, mut host, window) = drawing_app("tool-palette");
    assert!(app.run_command(&mut host, window, PALETTE));
    let rows = tool_rows(&app);
    let titles: Vec<&str> = rows.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(titles, ["Pointer", "Trend line"]);
    assert!(rows.iter().all(|(_, shortcut)| shortcut.is_some()));
}

#[test]
fn changing_a_key_in_the_palette_keeps_the_tools_and_their_keys() {
    let (mut app, mut host, window) = drawing_app("tool-rebind");
    assert!(app.run_command(&mut host, window, PALETTE));
    app.text(&mut host, window, TextEvent::Commit("Trend line".into()))
        .unwrap();
    send(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::ArrowRight),
    );
    // Another run's edit of the keys makes this one publish the commands again.
    let mut other = achart_desktop::Preferences::open(host.preferences().unwrap().path()).unwrap();
    let mut keys = other.keys().clone();
    let trendline = app_command(trendline_command());
    keys.set(
        chord_from_text("primary+j").unwrap(),
        Some(trendline.clone()),
    );
    other.set_keys(keys).unwrap();
    app.rebind(&mut host, window, &achart_palette::KeyEdit::Remove);
    let bound: Vec<_> = app
        .keymap
        .bindings()
        .iter()
        .filter(|binding| binding.command == trendline)
        .map(|binding| binding.chord.clone())
        .collect();
    for chord in ["primary+j", super::TRENDLINE_CHORD] {
        assert!(bound.contains(&chord_from_text(chord).unwrap()), "{chord}");
    }
    assert_eq!(tool_rows(&app).len(), 2, "still listed");
}

#[test]
fn a_command_the_user_binds_to_a_tools_key_takes_it() {
    let (mut app, mut host, window) = drawing_app("tool-key-taken");
    let Input::Key(key) = primary_key("t", true) else {
        panic!("a key");
    };
    let trendline = app_command(trendline_command());
    assert_eq!(app.keymap.command_for(&key), Some(&trendline));

    let plugins = app_command(PLUGINS.into());
    let mut keys = host.preferences().unwrap().keys().clone();
    let chord = chord_from_text(super::TRENDLINE_CHORD).unwrap();
    keys.set(chord, Some(plugins.clone()));
    host.preferences_mut().unwrap().set_keys(keys).unwrap();
    app.rebuild_keymap(&mut host);
    assert_eq!(app.keymap.command_for(&key), Some(&plugins));
    assert!(app.run_command(&mut host, window, PALETTE));
    assert_eq!(
        tool_rows(&app)[1],
        ("Trend line".to_owned(), None),
        "the tool is still there, without a key"
    );
}

#[test]
fn the_tools_commands_come_with_the_first_tool() {
    let (_, mut host) = app(&empty_folder("tool-commands"));
    let tool_commands = |host: &Host| -> Vec<String> {
        installed_commands(host)
            .commands
            .into_iter()
            .map(|command| command.id)
            .filter(|id| id.starts_with("tool."))
            .collect()
    };
    assert!(tool_commands(&host).is_empty(), "nor a pointer alone");
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    assert_eq!(
        tool_commands(&host),
        [POINTER.to_owned(), trendline_command()]
    );
}

#[test]
fn the_tools_default_keys_are_free_and_hold_the_primary_modifier() {
    let (_, mut host) = app(&empty_folder("tool-bindings"));
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    let keys = installed_commands(&host).keybindings;
    for command in [POINTER.to_owned(), trendline_command()] {
        let binding = keys
            .iter()
            .find(|binding| binding.command == command)
            .unwrap();
        assert!(binding.chord.primary, "{command}");
        let same = keys.iter().filter(|other| other.chord == binding.chord);
        assert_eq!(same.count(), 1, "{command} shares its key");
    }
}

#[test]
fn a_tool_with_the_longest_id_leaves_the_shell_running() {
    let (mut app, mut host, window) = drawing_app("tool-long-id");
    host.load_tool_plugin(&long_id_tool_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    app.draw(&mut host, window, SIZE).unwrap();
    assert!(host.shell_failure().is_none());
    assert!(
        installed_commands(&host)
            .commands
            .iter()
            .all(|command| !command.id.contains(LONG_TOOL_ID))
    );
}

#[test]
fn escape_drops_the_tool_while_the_shell_has_the_keyboard() {
    let (mut app, mut host, window) = drawing_app("tool-escape");
    app.windows
        .set_keyboard_target(&mut host, window, KeyboardTarget::Shell)
        .unwrap();
    use_trendline(&mut app, &mut host, window);
    send(&mut app, &mut host, window, &named_key_press(NamedKey::Tab));
    assert_eq!(host.active_tool(), Some(TRENDLINE), "another key keeps it");
    let escape = named_key_press(NamedKey::Escape);
    assert!(app.input(&mut host, window, &escape, SIZE).unwrap());
    assert_eq!(host.active_tool(), None);
    assert!(
        !app.input(&mut host, window, &escape, SIZE).unwrap(),
        "with no tool there is nothing to draw again"
    );
}

/// Engine #885: a drawing belongs to its chart, not to the symbol the chart showed.
#[test]
fn a_line_stays_on_its_chart_when_the_symbol_changes() {
    let (mut app, mut host, window) = drawing_app("tool-symbol");
    draw_line(&mut app, &mut host, window);
    let before = states(&host);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "ETH")
        .unwrap();
    assert_eq!(states(&host), before);
    assert_eq!(
        slanted_lines(&app.draw(&mut host, window, SIZE).unwrap()),
        1
    );
}

#[test]
fn a_workspace_switch_drops_a_half_placed_line_and_keeps_the_tool() {
    let (mut app, mut host, window) = drawing_app("tool-switch");
    use_trendline(&mut app, &mut host, window);
    // A click places one end; the line then follows the pointer until the next press.
    drag(&mut app, &mut host, window, [FROM, FROM]);
    assert!(app.run_command(&mut host, window, NEW_WORKSPACE));
    let window = app.windows.keys()[0];
    host.step(Timestamp(180_000_000_000)).unwrap();
    app.draw(&mut host, window, SIZE).unwrap();
    let moved = PointerEvent {
        action: PointerAction::Moved,
        point: TO,
        modifiers: Modifiers::NONE,
    };
    send(&mut app, &mut host, window, &Input::Pointer(moved));
    assert_eq!(
        slanted_lines(&app.draw(&mut host, window, SIZE).unwrap()),
        0
    );
    assert_eq!(drawing_count(&host), 0);
    assert_eq!(host.active_tool(), Some(TRENDLINE));
    drag(&mut app, &mut host, window, [FROM, TO]);
    assert_eq!(drawing_count(&host), 1, "it draws in the new workspace");
}

#[test]
fn a_line_goes_on_the_chart_it_was_drawn_on() {
    let (mut app, mut host, first) = drawing_app("tool-charts");
    assert!(app.windows.shell_command(&mut host, first, "split-right"));
    assert!(app.handle_shell_effects(&mut host));
    host.step(Timestamp(180_000_000_000)).unwrap();
    app.draw(&mut host, first, SIZE).unwrap();
    let charts: Vec<ChartId> = app.windows.shown_charts(first).into_iter().collect();
    assert_eq!(charts.len(), 2);

    for x in [150.0, 750.0] {
        use_trendline(&mut app, &mut host, first);
        let ends = [Point::new(x, 350.0), Point::new(x + 150.0, 450.0)];
        drag(&mut app, &mut host, first, ends);
    }
    let on: Vec<ChartId> = host
        .graph()
        .drawings()
        .map(|(_, drawing)| drawing.placement.chart)
        .collect();
    assert_eq!(on.len(), 2);
    assert_ne!(on[0], on[1], "one on each side of the split");
    assert!(on.iter().all(|chart| charts.contains(chart)));

    send(
        &mut app,
        &mut host,
        first,
        &named_key_press(NamedKey::Delete),
    );
    let left: Vec<ChartId> = host
        .graph()
        .drawings()
        .map(|(_, drawing)| drawing.placement.chart)
        .collect();
    assert_eq!(left, [on[0]], "Delete acts on the focused chart alone");
}

/// A line near the foot of the plot, above the time axis and the status bar.
const AT_FOOT: [Point; 2] = [Point::new(400.0, 680.0), Point::new(700.0, 700.0)];

/// Opens a window whose chart has volume at the foot of its price pane.
fn open_with_volume(app: &mut AChart, host: &mut Host) -> (WindowKey, ChartId) {
    host.load_series_plugin(&volume_wasm()).unwrap();
    let sample = workspace::sample_node(host).unwrap();
    let window = charts::open_window(host, &mut app.windows, &bars_with_volume(), sample).unwrap();
    host.step(Timestamp(180_000_000_000)).unwrap();
    app.draw(host, window, SIZE).unwrap();
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    (window, chart)
}

#[test]
fn a_line_drawn_over_the_volume_bars_is_on_the_price() {
    let (mut app, mut host, _) = drawing_app("tool-volume");
    let (window, chart) = open_with_volume(&mut app, &mut host);
    use_trendline(&mut app, &mut host, window);
    drag(&mut app, &mut host, window, AT_FOOT);

    let graph = host.graph();
    let (_, line) = graph.drawings().next().unwrap();
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    let (_, volume) = charts::volume_of(graph, chart).unwrap();
    let (price, volume) = (&candles.placements[0], &volume.placements[0]);
    assert_eq!(volume.pane, price.pane, "volume shares the price pane");
    assert_ne!(volume.axis, price.axis);
    assert_eq!(line.placement.pane, price.pane);
    // The ends are 20 pixels apart: under a point of price, and hundreds of volume.
    let ends = saved_values(&line.state);
    let [first, last] = ends[..] else {
        panic!("a line has two ends: {ends:?}");
    };
    assert!((100.0..115.0).contains(&first), "{ends:?}");
    assert!((0.0..2.0).contains(&(first - last)), "{ends:?}");
}

/// The values of the two ends that `state`, a trend line's, holds: each a MessagePack `f64`.
fn saved_values(state: &[u8]) -> Vec<f64> {
    const F64: u8 = 0xcb;
    let mut values = Vec::new();
    let mut rest = state;
    while let Some((&marker, after)) = rest.split_first() {
        rest = after;
        if marker == F64
            && let Some((bytes, after)) = after.split_first_chunk()
        {
            values.push(f64::from_be_bytes(*bytes));
            rest = after;
        }
    }
    values
}

#[test]
fn a_line_drawn_in_a_lower_pane_stays_in_it() {
    let (mut app, mut host, _) = drawing_app("tool-panes");
    host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    let (window, chart) = open_with_volume(&mut app, &mut host);
    let defaults = charts::your_defaults(&host, MOVING_AVERAGE);
    let add = AddToChart {
        plugin: MOVING_AVERAGE,
        inputs: &Settings::new(),
        chart,
        pane: PaneChoice::New,
        series: LINE,
        your_defaults: defaults.as_your_defaults(),
    };
    let average = app.windows.add_to_chart(&mut host, &add).unwrap().series[0];
    host.step(Timestamp(240_000_000_000)).unwrap();
    app.draw(&mut host, window, SIZE).unwrap();

    use_trendline(&mut app, &mut host, window);
    drag(&mut app, &mut host, window, [FROM, TO]);
    use_trendline(&mut app, &mut host, window);
    drag(&mut app, &mut host, window, AT_FOOT);

    let graph = host.graph();
    let panes: Vec<_> = graph
        .drawings()
        .map(|(_, drawing)| drawing.placement.pane)
        .collect();
    let (_, candles) = charts::candles_of(graph, chart).unwrap();
    let lower = graph.series(average).unwrap().placements[0].pane;
    assert_ne!(candles.placements[0].pane, lower);
    assert_eq!(panes, [candles.placements[0].pane, lower]);
}

#[test]
fn a_tool_picked_in_one_window_draws_in_another() {
    let (mut app, mut host, first) = drawing_app("tool-windows");
    let second = open_other(&mut app, &mut host);
    app.draw(&mut host, second, SIZE).unwrap();
    use_trendline(&mut app, &mut host, second);
    drag(&mut app, &mut host, first, [FROM, TO]);
    let (_, drawing) = host.graph().drawings().next().unwrap();
    assert!(
        app.windows
            .shown_charts(first)
            .contains(&drawing.placement.chart)
    );
    assert_eq!(host.active_tool(), None, "for every window");
}

#[test]
fn a_workspace_keeps_its_lines_with_and_without_the_plugin() {
    let folder = empty_folder("tool-save");
    let (mut drawing, mut host) = app_with_shell(&folder);
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    drawing.rebuild_keymap(&mut host);
    host.step(Timestamp(0)).unwrap();
    let window = drawing.windows.keys()[0];
    drawing.draw(&mut host, window, SIZE).unwrap();
    draw_line(&mut drawing, &mut host, window);
    let saved = states(&host);
    assert_eq!(saved.len(), 1);
    drawing.save_workspace_now(&mut host);
    drop((drawing, host));

    // Without the plugin the line is kept but not drawn, and a save keeps it too.
    let (mut without, mut host) = app(&folder);
    assert_eq!(states(&host), saved);
    assert_eq!(kinds(&host), [TRENDLINE]);
    let window = without.windows.keys()[0];
    host.step(Timestamp(0)).unwrap();
    let drawn = without.draw(&mut host, window, SIZE).unwrap();
    assert_eq!(slanted_lines(&drawn), 0);
    without.save_workspace_now(&mut host);
    drop((without, host));

    let (mut with, mut host) = app(&folder);
    assert_eq!(states(&host), saved);
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    host.step(Timestamp(0)).unwrap();
    let window = with.windows.keys()[0];
    let drawn = with.draw(&mut host, window, SIZE).unwrap();
    assert_eq!(slanted_lines(&drawn), 1, "back with its tool");
    undo(&mut with, &mut host, window);
    assert_eq!(drawing_count(&host), 0, "the saved step still undoes");
}

/// How many long lines in `commands` are neither level nor upright, as only trend lines are: the
/// grid, the candles and the dividers all run along an axis, and icons are small.
fn slanted_lines(commands: &[Command]) -> usize {
    const LONG: f32 = 50.0;
    commands
        .iter()
        .map(|command| match command {
            Command::Segments { segments, .. } => segments
                .iter()
                .filter(|[from, to]| (from.x - to.x).abs() > LONG && (from.y - to.y).abs() > LONG)
                .count(),
            Command::Clip { commands, .. } => slanted_lines(commands),
            Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Text { .. } => 0,
        })
        .sum()
}

fn kinds(host: &Host) -> Vec<String> {
    host.graph()
        .drawings()
        .map(|(_, drawing)| drawing.tool.clone())
        .collect()
}
