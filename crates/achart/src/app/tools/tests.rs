use achart_core::{ChartId, Timestamp};
use achart_desktop::{Host, LogicalSize, MultiWindowApp, WindowKey, chord_from_text};
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent,
};

use super::{POINTER, TOOL_USE_COMMAND, drawing_count};
use crate::app::tests::{app, app_with_shell, has_text, open_other};
use crate::app::{AChart, PALETTE, REDO, UNDO, installed_commands};
use crate::bundled::TRENDLINE;
use crate::test_support::{
    bars_with_volume, empty_folder, named_key_press, trendline_wasm, volume_wasm,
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
    format!("{TOOL_USE_COMMAND}{TRENDLINE}")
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

#[test]
fn the_palette_lists_the_tools_and_a_rebind_keeps_them() {
    let (mut app, mut host, window) = drawing_app("tool-palette");
    assert!(app.run_command(&mut host, window, PALETTE));
    let rows = |app: &AChart| -> Vec<(String, Option<String>)> {
        app.palette
            .inputs
            .commands
            .app_commands
            .iter()
            .filter(|row| row.command.id.starts_with("tool."))
            .map(|row| (row.command.title.clone(), row.shortcut.clone()))
            .collect()
    };
    let listed = rows(&app);
    let titles: Vec<&str> = listed.iter().map(|(title, _)| title.as_str()).collect();
    assert_eq!(titles, ["Pointer", "Trend line"]);
    assert!(listed.iter().all(|(_, shortcut)| shortcut.is_some()));

    // Another run's edit of the keys makes a rebind of the row publish them again.
    app.text(&mut host, window, TextEvent::Commit("Trend line".into()))
        .unwrap();
    send(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::ArrowRight),
    );
    let mut other = achart_desktop::Preferences::open(host.preferences().unwrap().path()).unwrap();
    let mut keys = other.keys().clone();
    let trendline = achart_desktop::CommandRef {
        owner: achart_desktop::Owner::App,
        command: trendline_command(),
    };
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
    assert_eq!(rows(&app).len(), 2, "still listed");
}

#[test]
fn the_tools_come_bound_and_only_once_a_tool_is_loaded() {
    let (_, mut host) = app(&empty_folder("tool-bindings"));
    let tool_keys = |host: &Host| -> Vec<(String, bool)> {
        installed_commands(host)
            .keybindings
            .into_iter()
            .filter(|binding| binding.command.starts_with("tool."))
            .map(|binding| (binding.command, binding.chord.primary))
            .collect()
    };
    assert!(tool_keys(&host).is_empty());
    assert!(
        !installed_commands(&host)
            .commands
            .iter()
            .any(|command| command.id == POINTER),
        "nothing to point away from"
    );
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    assert_eq!(
        tool_keys(&host),
        [(POINTER.to_owned(), true), (trendline_command(), true)]
    );
    let commands = installed_commands(&host);
    for (index, binding) in commands.keybindings.iter().enumerate() {
        assert!(
            commands.keybindings[..index]
                .iter()
                .all(|other| other.chord != binding.chord),
            "{} takes another command's chord",
            binding.command
        );
    }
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

#[test]
fn a_line_drawn_in_the_volume_pane_stays_in_it() {
    let (mut app, mut host, _) = drawing_app("tool-panes");
    host.load_series_plugin(&volume_wasm()).unwrap();
    let sample = workspace::sample_node(&host).unwrap();
    let window =
        charts::open_window(&mut host, &mut app.windows, &bars_with_volume(), sample).unwrap();
    host.step(Timestamp(180_000_000_000)).unwrap();
    app.draw(&mut host, window, SIZE).unwrap();

    use_trendline(&mut app, &mut host, window);
    drag(&mut app, &mut host, window, [FROM, TO]);
    use_trendline(&mut app, &mut host, window);
    // The volume pane is the bottom fifth of the plot, above the time axis and the status bar.
    let foot = Point::new(FROM.x, 680.0);
    drag(&mut app, &mut host, window, [foot, Point::new(TO.x, 700.0)]);

    let panes: Vec<_> = host
        .graph()
        .drawings()
        .map(|(_, drawing)| drawing.placement.pane)
        .collect();
    assert_eq!(panes.len(), 2);
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let (volume, _) = charts::volume_of(host.graph(), chart).unwrap();
    let volume_pane = host.graph().series(volume).unwrap().placements[0].pane;
    assert_ne!(panes[0], volume_pane, "the first is on the price");
    assert_eq!(panes[1], volume_pane);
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
    without.draw(&mut host, window, SIZE).unwrap();
    without.save_workspace_now(&mut host);
    drop((without, host));

    let (mut with, mut host) = app(&folder);
    assert_eq!(states(&host), saved);
    host.load_tool_plugin(&trendline_wasm()).unwrap();
    host.step(Timestamp(0)).unwrap();
    let window = with.windows.keys()[0];
    with.draw(&mut host, window, SIZE).unwrap();
    undo(&mut with, &mut host, window);
    assert_eq!(drawing_count(&host), 0, "the saved step still undoes");
}

fn kinds(host: &Host) -> Vec<String> {
    host.graph()
        .drawings()
        .map(|(_, drawing)| drawing.tool.clone())
        .collect()
}
