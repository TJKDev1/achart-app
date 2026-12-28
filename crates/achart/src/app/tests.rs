use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_chart::{Problem, SeriesProblem};
use achart_core::{ColumnValues, HostEdit, NodeId, SeriesId, Timestamp};
use achart_desktop::{
    Appearance, CommandRef, Cursor, Host, Keymap, LogicalSize, ModeSetting, MultiWindowApp,
    NewChart, Owner, Platform, Preferences, ShellChoice, ShellEffect, WORKSPACE_FILE, WindowFrame,
    WindowKey, Windows, chord_label,
};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent, TouchEvent, TouchPhase,
};
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme};
use achart_draw::{Command, Paint, Point, Rect};

use super::{
    AChart, AUTOSAVE_EVERY, DARK_MODE, Failures, OPEN, PIN, PLUGINS, POINTER, REDO, Saver, UNDO,
    installed_commands,
};
use crate::foot;
use crate::picker::{PICKER_STATE, PINNED};
use crate::settings_ui::ShellBars;
use crate::test_support::{
    CATALOG_ID, FEED_ID, bars, catalog_wasm, feed_wasm, hand_empty_preferences,
};
use crate::test_support::{empty_folder, finish_loads, host_with_sample, line_wasm};
use crate::toast::Walk;
use crate::trust::Shown;
use crate::{bundled, charts, workspace};
use achart_desktop::{CHART_TYPE_COMMAND, ChartWindow, ManagerRequest};
use achart_host::settings_schema::ToSchema;

/// How high the time axis under a chart is.
const AXIS: f32 = 24.0;

/// The app on a new workspace in `folder`, as `main` starts it, with its host. Its data folder
/// is `data` inside `folder`.
pub(crate) fn app(folder: &Path) -> (AChart, Host) {
    AChart::new_for_test(folder)
}

/// The app on the workspace in `folder`, opened or started as `main` does it, with its host,
/// and `data` as its data folder.
pub(crate) fn started_app(folder: &Path, data: &Path) -> (AChart, Host) {
    AChart::started_for_test(folder, data)
}

/// The node of the sample source.
fn sample(host: &Host) -> NodeId {
    workspace::sample_node(host).unwrap()
}

/// Opens another window of a chart with no series.
pub(super) fn open_other(app: &mut AChart, host: &mut Host) -> WindowKey {
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    app.windows.open(host, new).unwrap().0
}

fn minutes(count: i64) -> Timestamp {
    Timestamp(count * 60_000_000_000)
}

/// Drags across the middle of `window`, as a user pans its chart.
fn pan(app: &mut AChart, host: &mut Host, window: WindowKey) {
    let size = LogicalSize::new(800, 600);
    let at = |x| Point::new(x, 300.0);
    let pointer = |action, x| {
        Input::Pointer(PointerEvent {
            action,
            point: at(x),
            modifiers: Modifiers::default(),
        })
    };
    for input in [
        pointer(PointerAction::Moved, 400.0),
        pointer(PointerAction::Pressed(Button::Primary), 400.0),
        pointer(PointerAction::Moved, 200.0),
        pointer(PointerAction::Released(Button::Primary), 200.0),
    ] {
        app.windows.input(host, window, &input, size).unwrap();
    }
}

#[test]
fn autosave_waits_for_its_interval_and_a_change() {
    let folder = empty_folder("autosave");
    let (app, mut host) = app(&folder);
    let mut saver = Saver::unsaved(folder.clone());
    let mut autosave = |host: &mut Host, now| saver.autosave(host, &app.windows, now).unwrap();
    assert!(
        !autosave(&mut host, minutes(0)),
        "the first call starts the clock"
    );
    assert!(!autosave(&mut host, minutes(4)), "not due yet");
    assert!(autosave(&mut host, minutes(5)), "due, and never saved");
    assert!(
        folder.join(WORKSPACE_FILE).is_file(),
        "the workspace was written"
    );
    assert!(
        !autosave(&mut host, minutes(10)),
        "due, but nothing changed"
    );
    workspace::add_sample(&mut host).unwrap();
    assert!(!autosave(&mut host, minutes(12)), "changed, but not due");
    assert!(autosave(&mut host, minutes(15)), "due, and changed");
    assert_eq!(AUTOSAVE_EVERY, minutes(5).0, "five minutes apart");
}

#[test]
fn a_moved_window_is_saved_but_isnt_an_undo_step() {
    let folder = empty_folder("frame");
    let (mut app, mut host) = app(&folder);
    let key = app.windows.keys()[0];
    assert_eq!(
        app.frame(key),
        WindowFrame::NONE,
        "a new window lets the system pick"
    );
    let mut saver = Saver::unsaved(folder.clone());
    saver.save(&mut host, &app.windows).unwrap();
    let can_undo = host.graph().can_undo();
    let moved = WindowFrame {
        size: Some(achart_desktop::FrameSize {
            width: 900,
            height: 600,
        }),
        position: Some(achart_desktop::FramePosition { x: 40, y: 30 }),
        ..WindowFrame::NONE
    };
    app.frame_changed(key, moved);
    assert_eq!(app.frame(key), moved, "the window opens there next time");
    assert_eq!(host.graph().can_undo(), can_undo, "no undo step");
    let mut autosave = |host: &mut Host, now| saver.autosave(host, &app.windows, now).unwrap();
    assert!(!autosave(&mut host, minutes(0)), "starts the clock");
    assert!(
        autosave(&mut host, minutes(5)),
        "the move is a change to save"
    );
}

#[test]
fn steps_dont_count_as_changes() {
    let folder = empty_folder("steps");
    let (mut app, mut host) = app(&folder);
    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    app.before_step(&mut host, minutes(0)).unwrap();
    for minute in 1..=5 {
        host.step(minutes(minute)).unwrap();
    }
    fs::remove_file(folder.join(WORKSPACE_FILE)).unwrap();
    app.before_step(&mut host, minutes(5)).unwrap();
    assert!(
        !folder.join(WORKSPACE_FILE).exists(),
        "new bars change no saved state"
    );
}

#[test]
fn panning_a_chart_counts_as_a_change() {
    let folder = empty_folder("pan");
    let (mut app, mut host) = app(&folder);
    for minute in 0..10 {
        let sample = sample(&host);
        host.graph_mut().wake(sample);
        host.step(minutes(minute)).unwrap();
    }
    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    app.before_step(&mut host, minutes(0)).unwrap();
    let window = app.windows.keys()[0];
    pan(&mut app, &mut host, window);
    assert!(
        app.saver
            .as_mut()
            .unwrap()
            .autosave(&mut host, &app.windows, minutes(5))
            .unwrap(),
        "the chart's viewport changed"
    );
    let opened = host_with_sample(&folder)
        .open_workspace(&folder)
        .unwrap()
        .windows;
    assert_eq!(opened, app.windows.saved(), "the panned viewport was saved");
}

#[test]
fn a_saver_for_an_opened_workspace_waits_for_a_change() {
    let folder = empty_folder("opened");
    let (app, mut host) = app(&folder);
    host.save_workspace(&folder, &app.windows.saved()).unwrap();
    let mut reopened = host_with_sample(&folder);
    let opened = reopened.open_workspace(&folder).unwrap();
    let mut windows = Windows::new(reopened.bus());
    windows
        .restore(&reopened, &opened.windows, |_, _, _| ChartView::new())
        .unwrap();
    fs::remove_file(folder.join(WORKSPACE_FILE)).unwrap();
    let mut saver = Saver::new(folder.clone(), &reopened, opened.windows);
    saver.autosave(&mut reopened, &windows, minutes(0)).unwrap();
    let wrote = saver.autosave(&mut reopened, &windows, minutes(5)).unwrap();
    assert!(!wrote, "the graph and windows are as they were opened");
    assert!(!folder.join(WORKSPACE_FILE).exists(), "nothing written");
}

#[test]
fn closing_the_last_window_saves_then_closes() {
    let folder = empty_folder("close");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    app.close_requested(&mut host, window).unwrap();
    assert!(folder.join(WORKSPACE_FILE).is_file(), "saved");
    assert!(app.windows().is_empty(), "then closed");
}

#[test]
fn closing_another_window_closes_it_without_saving() {
    let folder = empty_folder("close-other");
    let (mut app, mut host) = app(&folder);
    let other = open_other(&mut app, &mut host);
    app.close_requested(&mut host, other).unwrap();
    assert_eq!(app.windows().len(), 1, "the other window closed");
    assert!(!folder.join(WORKSPACE_FILE).exists(), "nothing saved yet");
}

#[test]
fn quitting_with_windows_open_saves_the_workspace() {
    let folder = empty_folder("quit-saves");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    pan(&mut app, &mut host, window);
    let panned = app.windows.saved();
    app.exiting(&mut host, None).unwrap();
    let saved = host_with_sample(&folder)
        .open_workspace(&folder)
        .unwrap()
        .windows;
    assert_eq!(saved, panned);
}

#[test]
fn a_failed_save_at_quit_leaves_the_app_free_to_end() {
    let folder = empty_folder("quit-fails");
    let (mut app, mut host) = app(&folder);
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Some(Saver::unsaved(blocked.clone()));
    app.exiting(&mut host, None).unwrap();
    assert!(blocked.is_file(), "the file in the way is untouched");
}

#[test]
fn an_app_without_a_saver_never_saves() {
    let folder = empty_folder("no-saver");
    let (mut app, mut host) = app(&folder);
    app.saver = None;
    let window = app.windows.keys()[0];
    pan(&mut app, &mut host, window);
    for minute in [0, 5, 10] {
        app.before_step(&mut host, minutes(minute)).unwrap();
    }
    app.close_requested(&mut host, window).unwrap();
    assert!(app.windows().is_empty(), "the last close quits");
    assert!(!app.close_save_failed, "with nothing to fail");
    assert!(!folder.join(WORKSPACE_FILE).exists(), "nothing was saved");
}

#[test]
fn a_failed_save_at_close_keeps_the_window_until_a_second_close() {
    let folder = empty_folder("close-fails");
    let (mut app, mut host) = app(&folder);
    // A file where the workspace's folder should be, so the save can't write into it.
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Some(Saver::unsaved(blocked));
    let window = app.windows.keys()[0];
    app.close_requested(&mut host, window).unwrap();
    assert!(app.close_save_failed, "the save failed");
    assert_eq!(app.windows().len(), 1, "the window stays open");
    app.close_requested(&mut host, window).unwrap();
    assert!(app.windows().is_empty(), "a second close quits");
}

#[test]
fn a_successful_autosave_after_a_failed_close_makes_the_next_close_save() {
    let folder = empty_folder("close-fails-then-saves");
    let (mut app, mut host) = app(&folder);
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Some(Saver::unsaved(blocked.clone()));
    let window = app.windows.keys()[0];
    app.close_requested(&mut host, window).unwrap();
    assert!(app.close_save_failed, "the save at close failed");

    // The user keeps working, the folder becomes writable, and an autosave succeeds.
    fs::remove_file(&blocked).unwrap();
    for minute in 0..10 {
        let sample = sample(&host);
        host.graph_mut().wake(sample);
        host.step(minutes(minute)).unwrap();
    }
    app.before_step(&mut host, minutes(10)).unwrap();
    app.before_step(&mut host, minutes(15)).unwrap();
    assert!(blocked.join(WORKSPACE_FILE).is_file(), "the autosave wrote");
    assert!(!app.close_save_failed, "and cleared the failure");

    // A pan after the autosave, which only the close can have saved.
    pan(&mut app, &mut host, window);
    let panned = app.windows.saved();
    app.close_requested(&mut host, window).unwrap();
    assert!(app.windows().is_empty(), "closed");
    let saved = host_with_sample(&blocked)
        .open_workspace(&blocked)
        .unwrap()
        .windows;
    assert_eq!(saved, panned, "the close saved the pan");
}

#[test]
fn closing_another_window_after_a_failed_close_makes_the_next_close_save() {
    let folder = empty_folder("close-fails-then-other");
    let (mut app, mut host) = app(&folder);
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Some(Saver::unsaved(blocked));
    let window = app.windows.keys()[0];
    app.close_requested(&mut host, window).unwrap();
    let other = open_other(&mut app, &mut host);
    app.close_requested(&mut host, other).unwrap();
    assert!(!app.close_save_failed, "another close starts over");
    app.close_requested(&mut host, window).unwrap();
    assert_eq!(
        app.windows().len(),
        1,
        "the last close tried to save, failed, and stayed"
    );
}

#[test]
fn a_repeated_failure_is_reported_once() {
    let mut failures = Failures::default();
    let mut step = |outcome: Option<&str>| {
        failures.stepping();
        if let Some(message) = outcome {
            return failures.failed(message.into());
        }
        failures.delivered();
        None
    };
    assert_eq!(step(Some("a")), Some("a".into()), "the first failure");
    assert_eq!(step(Some("a")), None, "the same again");
    assert_eq!(step(Some("b")), Some("b".into()), "a different one");
    assert_eq!(step(None), None, "a step that succeeds");
    assert_eq!(step(Some("b")), Some("b".into()), "after a success");
}

#[test]
fn delivering_after_input_doesnt_count_as_a_successful_step() {
    let mut failures = Failures::default();
    failures.stepping();
    assert!(failures.failed("a".into()).is_some(), "reported");
    // The bus delivers after the failed step, and after input, with no step between.
    failures.delivered();
    failures.delivered();
    failures.stepping();
    assert_eq!(failures.failed("a".into()), None, "no step succeeded");
}

#[test]
fn every_app_chord_holds_the_primary_modifier_alone() {
    let commands = super::commands();
    for binding in &commands.keybindings {
        let chord = &binding.chord;
        assert!(chord.primary, "{}", binding.command);
        assert!(
            !(chord.modifiers.control || chord.modifiers.meta || chord.modifiers.alt),
            "{}",
            binding.command
        );
    }
    let label = |platform| {
        let redo = commands
            .keybindings
            .iter()
            .find(|binding| binding.command == REDO);
        chord_label(&redo.unwrap().chord, platform)
    };
    assert_eq!(label(Platform::MacOs), "\u{21e7}\u{2318}Z");
    assert_eq!(label(Platform::Windows), "Ctrl+Shift+Z");
}

/// The modifier the app's commands hold: Command on macOS, Control elsewhere.
fn primary() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::META
    } else {
        Modifiers::CONTROL
    }
}

/// Primary+Shift+X going down, as a US layout reports it.
fn primary_shift_x() -> KeyEvent {
    KeyEvent {
        key: Key::Character("X".into()),
        unmodified: Key::Character("x".into()),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            shift: true,
            ..primary()
        },
    }
}

#[test]
fn primary_shift_x_runs_the_plugins_command() {
    let folder = empty_folder("keymap");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    assert_eq!(
        app.keymap.command_for(&primary_shift_x()),
        Some(&CommandRef {
            owner: Owner::App,
            command: PLUGINS.into(),
        }),
        "bound by the app"
    );
}

pub(super) fn has_text(commands: &[Command], needle: &str) -> bool {
    commands.iter().any(|command| {
        if let Command::Text { content, .. } = command {
            content.contains(needle)
        } else if let Command::Clip { commands, .. } = command {
            has_text(commands, needle)
        } else {
            false
        }
    })
}

#[test]
fn the_key_opens_the_manager_and_a_trust_screen_eats_keys() {
    let folder = empty_folder("trust-keys");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    let file = folder.join("feed.wasm");
    fs::write(&file, feed_wasm()).unwrap();
    app.trust.start_install(&host, &file).unwrap();
    let drawn = app.draw(&mut host, window, size).unwrap();
    assert!(
        has_text(&drawn, FEED_ID),
        "the trust window draws the open prompt"
    );
    app.input(&mut host, window, &Input::Key(primary_shift_x()), size)
        .unwrap();
    assert!(
        matches!(app.trust.shown, Some(Shown::Install { .. })),
        "the prompt took the key, so the manager didn't open"
    );
    app.trust.shown = None;
    assert!(
        app.input(&mut host, window, &Input::Key(primary_shift_x()), size)
            .unwrap(),
        "redraws"
    );
    assert!(
        matches!(app.trust.shown, Some(Shown::Manager(_))),
        "with the prompt closed, the key opens the manager"
    );
}

#[test]
fn the_theme_follows_the_systems_mode_by_default() {
    let folder = empty_folder("system-mode");
    let (mut app, _host) = app(&folder);
    assert!(
        !app.system_mode_changed(Mode::Dark),
        "the mode it already follows changes nothing"
    );
    for mode in [Mode::Light, Mode::Dark] {
        assert!(app.system_mode_changed(mode), "the windows draw again");
        assert_eq!(app.theme.mode(), mode, "the theme in the system's mode");
        let window = app.windows.keys()[0];
        assert_eq!(
            app.window_theme(window).map(Theme::mode),
            Some(mode),
            "and each window's"
        );
    }
}

#[test]
fn a_light_or_dark_setting_ignores_the_systems_mode() {
    let folder = empty_folder("fixed-mode");
    let (mut app, _host) = app(&folder);
    for (setting, mode) in [
        (ModeSetting::Light, Mode::Light),
        (ModeSetting::Dark, Mode::Dark),
    ] {
        app.appearance.mode = setting;
        app.rebuild_theme();
        for system in [Mode::Light, Mode::Dark] {
            assert!(!app.system_mode_changed(system), "nothing to draw again");
            assert_eq!(app.theme.mode(), mode, "the mode the user picked");
        }
    }
}

#[test]
fn a_theme_file_left_out_is_kept_as_reported() {
    let folder = empty_folder("missing-theme");
    let (mut app, _host) = app(&folder);
    app.appearance.theme = "missing".into();
    app.rebuild_theme();
    assert_eq!(app.theme_problems.len(), 1, "the missing theme");
    app.appearance.theme = Appearance::default().theme;
    app.rebuild_theme();
    assert!(app.theme_problems.is_empty(), "no file left out");
}

/// A key going down with no modifier.
fn key(key: Key) -> Input {
    Input::Key(KeyEvent {
        unmodified: key.clone(),
        key,
        state: KeyState::Pressed,
        modifiers: Modifiers::default(),
    })
}

/// Primary+O going down.
fn primary_o() -> KeyEvent {
    KeyEvent {
        key: Key::Character("o".into()),
        unmodified: Key::Character("o".into()),
        state: KeyState::Pressed,
        modifiers: primary(),
    }
}

/// The app with the catalog test plugin loaded too.
fn app_with_catalog(folder: &Path) -> (AChart, Host) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    (app, host)
}

/// Whether the window draws the text `text`.
fn draws_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    let size = LogicalSize::new(800, 600);
    app.draw(host, window, size)
        .unwrap()
        .iter()
        .any(|command| matches!(command, Command::Text { content, .. } if content == text))
}

#[test]
fn primary_o_runs_the_open_command() {
    let folder = empty_folder("open-key");
    let (app, _host) = app_with_catalog(&folder);
    assert_eq!(
        app.keymap.command_for(&primary_o()),
        Some(&CommandRef {
            owner: Owner::App,
            command: OPEN.into(),
        })
    );
}

#[test]
fn the_picker_opens_an_entry_on_the_chart_and_closes() {
    let folder = empty_folder("picker-app");
    let (mut app, mut host) = app_with_catalog(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    assert!(
        app.input(&mut host, window, &Input::Key(primary_o()), size)
            .unwrap()
    );
    assert!(app.picker.is_some());
    assert_eq!(host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
    app.before_step(&mut host, minutes(1)).unwrap();
    assert!(app.delivered(&mut host).unwrap(), "the first page draws");
    assert!(!app.delivered(&mut host).unwrap(), "once");
    assert!(draws_text(&mut app, &mut host, window, "SYM000/USD"));

    let down = key(Key::Named(NamedKey::ArrowDown));
    assert!(app.input(&mut host, window, &down, size).unwrap());
    let enter = key(Key::Named(NamedKey::Enter));
    assert!(app.input(&mut host, window, &enter, size).unwrap());
    assert!(app.picker.is_none(), "it closes");
    assert_eq!(host.open_catalogs().count(), 0, "with its catalogs");
    assert!(draws_text(&mut app, &mut host, window, "Symbol changed"));
    assert!(!draws_text(&mut app, &mut host, window, "SYM000/USD"));
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let (chart, _) = layout.charts()[0];
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM001");
    let node = charts::source_of(host.graph(), chart).unwrap();
    assert_eq!(host.graph().description(node).unwrap().kind, CATALOG_ID);
    let (_, candles) = charts::candles_of(host.graph(), chart).unwrap();
    assert_eq!(
        candles.inputs,
        [node.output(0)],
        "its candles draw the entry"
    );

    // The picker opens again at the source the chart shows.
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    app.before_step(&mut host, minutes(2)).unwrap();
    let (first, other) = check_linked_picker(&mut app, &mut host, window);

    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    let escape = key(Key::Named(NamedKey::Escape));
    assert!(app.input(&mut host, window, &escape, size).unwrap());
    assert!(app.picker.is_none());
    assert_eq!(host.open_catalogs().count(), 0);

    // The palette submits the same selection without a picker to show progress.
    assert!(app.open_picked(&mut host, &first));
    assert!(app.loading_in(window));
    check_loading_clears_the_foot(&mut app, &mut host, window);
    app.before_step(&mut host, minutes(4)).unwrap();
    assert!(!app.loading_in(window));
    assert_eq!(host.graph().chart(other).unwrap().symbol, "SYM000");
}

/// How far above the foot of `window`, of `size`, a toast's area ends.
fn toast_above(app: &mut AChart, host: &mut Host, window: WindowKey, size: (u32, u16)) -> f32 {
    let (width, height) = size;
    let size = LogicalSize::new(width, height.into());
    app.draw(host, window, size).unwrap();
    let area = app.toast_area(host, window, size);
    f32::from(height) - area.y - area.height
}

/// A toast goes above the Loading label, and both rise by the status bar once the shell
/// draws one.
fn check_loading_clears_the_foot(app: &mut AChart, host: &mut Host, window: WindowKey) {
    let label_y = |app: &mut AChart, host: &mut Host| {
        app.draw(host, window, LogicalSize::new(800, 600))
            .unwrap()
            .iter()
            .find_map(|command| {
                if let Command::Text {
                    content, origin, ..
                } = command
                    && content == "Loading"
                {
                    Some(origin.y)
                } else {
                    None
                }
            })
            .expect("the Loading label")
    };
    let notice = foot::height(&app.theme) + app.theme.length(LengthToken::SmallSpace);
    assert!(
        (toast_above(app, host, window, (800, 600)) - (AXIS + notice)).abs() < 0.001,
        "above the label, which is above the dates"
    );
    let plain = label_y(app, host);
    let dates = 600.0 - AXIS;
    assert!(
        (dates - foot::height(&app.theme)..dates).contains(&plain),
        "the label is drawn just above the dates, not at {plain}"
    );

    host.load_plugin(&crate::test_support::shell_wasm(), &[])
        .unwrap();
    app.rebuild_keymap(host);
    crate::shell::start(host, &app.theme, &app.keymap);
    let status = app.status_bar_height(host, window);
    assert!(status > 0.0);
    assert!(
        (toast_above(app, host, window, (800, 600)) - (AXIS + status + notice)).abs() < 0.001,
        "above the label, the dates and the status bar"
    );
    let raised = label_y(app, host);
    assert!(
        // Their panels sit on whole pixels, so up to half of one is lost.
        (plain - raised - status).abs() <= 0.5,
        "the label clears the status bar"
    );
}

/// A release leaves the lookup running. Browsing cancels it, then the next pick
/// updates both charts while keeping the follower's five-minute interval.
fn check_linked_picker(
    app: &mut AChart,
    host: &mut Host,
    window: WindowKey,
) -> (charts::Picked, achart_core::ChartId) {
    let size = LogicalSize::new(800, 600);
    let enter = key(Key::Named(NamedKey::Enter));
    let down = key(Key::Named(NamedKey::ArrowDown));
    let chart = app.picker.as_ref().unwrap().chart;
    let other = link_five_minute_chart(app, host, window);
    assert!(app.picker_input(host, &enter, size));
    let first = app.linked.as_ref().unwrap().picked.clone();
    assert!(!app.loading_in(window), "the picker has its own status");
    let status = app.picker.as_ref().unwrap().view().status.unwrap();
    assert_eq!(status.label, "Loading");
    let mut release = primary_o();
    release.state = KeyState::Released;
    app.picker_input(host, &Input::Key(release), size);
    assert!(app.linked.is_some(), "a key release keeps the lookup");
    let touch = |phase| {
        Input::Touch(TouchEvent {
            finger: 1,
            phase,
            point: Point::new(100.0, 100.0),
        })
    };
    app.picker_input(host, &touch(TouchPhase::Ended), size);
    assert!(app.linked.is_some(), "lifting a finger keeps the lookup");
    assert!(app.picker_input(host, &touch(TouchPhase::Started), size));
    assert!(app.linked.is_none(), "a new touch cancels the lookup");
    assert!(app.picker_input(host, &enter, size));
    assert!(app.linked.is_some());
    assert!(app.picker_input(host, &down, size));
    assert!(app.linked.is_none(), "browsing cancels the lookup");
    assert!(app.picker.as_ref().unwrap().view().status.is_none());
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM001");

    assert!(app.picker_input(host, &down, size));
    assert!(app.picker_input(host, &enter, size));
    app.before_step(host, minutes(3)).unwrap();
    assert!(app.picker.is_none());
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM002");
    let state = host.graph().chart(other).unwrap();
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        ("SYM002", "5m")
    );
    let source = charts::source_of(host.graph(), other).unwrap();
    assert_eq!(
        host.graph().description(source).unwrap().kind,
        crate::test_support::SECOND_CATALOG_ID
    );
    (first, other)
}

/// Give the follower its own catalog and a different timeframe before linking it.
fn link_five_minute_chart(
    app: &mut AChart,
    host: &mut Host,
    window: WindowKey,
) -> achart_core::ChartId {
    use crate::test_support::{SECOND_CATALOG_ID, second_catalog_wasm};

    // The second catalog lists the same entries under a different plugin id.
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    let other = open_other(app, host);
    let view = app.picker.as_ref().unwrap().view();
    let row = view.rows.first().expect("the picker has its first page");
    assert_eq!(row.entry.id, "SYM000");
    let picked = charts::Picked {
        window: other,
        chart: app.windows.window(other).unwrap().focus().unwrap(),
        plugin: SECOND_CATALOG_ID.into(),
        entry: row.entry.clone(),
        timeframe: Some(1),
    };
    charts::open(host, &mut app.windows, &app.bars, &picked, &[]).unwrap();
    for key in [window, other] {
        let chart = app.windows.window(key).unwrap().focus().unwrap();
        app.windows
            .set_link_group(host, key, chart, Some(achart_view::LinkGroup(1)))
            .unwrap();
    }
    picked.chart
}

#[test]
fn the_picker_takes_only_its_windows_input() {
    let folder = empty_folder("picker-windows");
    let (mut app, mut host) = app_with_catalog(&folder);
    let first = app.windows.keys()[0];
    let second = open_other(&mut app, &mut host);
    app.focused(&mut host, second, true);
    let size = LogicalSize::new(800, 600);
    app.input(&mut host, second, &Input::Key(primary_o()), size)
        .unwrap();
    assert_eq!(
        app.picker.as_ref().map(|picker| picker.window),
        Some(second)
    );
    let escape = key(Key::Named(NamedKey::Escape));
    app.input(&mut host, first, &escape, size).unwrap();
    assert!(
        app.picker.is_some(),
        "another window's key goes to its chart"
    );
    assert!(!draws_text(&mut app, &mut host, first, "Search"));
    assert!(draws_text(&mut app, &mut host, second, "Search"));

    app.close_requested(&mut host, second).unwrap();
    assert!(app.picker.is_none(), "closing its window closes it");
    assert_eq!(host.open_catalogs().count(), 0);
}

#[test]
fn closing_a_window_stops_the_sources_opened_in_it() {
    let folder = empty_folder("picker-close-window");
    let (mut app, mut host) = app_with_catalog(&folder);
    let first = app.windows.keys()[0];
    open_other(&mut app, &mut host);
    let size = LogicalSize::new(800, 600);
    app.input(&mut host, first, &Input::Key(primary_o()), size)
        .unwrap();
    app.before_step(&mut host, minutes(1)).unwrap();
    let enter = key(Key::Named(NamedKey::Enter));
    app.input(&mut host, first, &enter, size).unwrap();
    let opened = host.graph().owned_by(achart_core::Owner::Chart(
        host.graph().charts().next().unwrap().0,
    ));
    assert_eq!(opened.len(), 1);
    app.close_requested(&mut host, first).unwrap();
    assert!(host.graph().description(opened[0]).is_none());
    assert!(host.graph().description(sample(&host)).is_some());
}

#[test]
fn an_entry_that_doesnt_open_keeps_the_picker_with_a_notice() {
    let folder = empty_folder("picker-notice");
    let (mut app, mut host) = app_with_catalog(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    app.before_step(&mut host, minutes(1)).unwrap();
    // The chart goes before the entry opens.
    let (chart, _) = app
        .windows
        .window(window)
        .unwrap()
        .layout()
        .unwrap()
        .charts()[0];
    if let Some(picker) = &mut app.picker {
        picker.chart = achart_core::ChartId(chart.0 + 1);
    }
    let enter = key(Key::Named(NamedKey::Enter));
    assert!(app.input(&mut host, window, &enter, size).unwrap());
    assert!(app.picker.is_some(), "it stays open");
    assert!(draws_text(&mut app, &mut host, window, "Chart closed"));
}

#[test]
fn every_source_wakes_at_each_step_the_one_an_entry_added_too() {
    let folder = empty_folder("wake-sources");
    let (mut app, mut host) = app_with_catalog(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    app.before_step(&mut host, minutes(1)).unwrap();
    let enter = key(Key::Named(NamedKey::Enter));
    app.input(&mut host, window, &enter, size).unwrap();
    let (chart, _) = host.graph().charts().next().unwrap();
    let added = charts::source_of(host.graph(), chart).unwrap();

    app.before_step(&mut host, minutes(2)).unwrap();
    host.step(minutes(2)).unwrap();
    let journal = host.take_journal();
    let woken: Vec<_> = journal
        .steps
        .iter()
        .flat_map(|step| &step.edits)
        .filter_map(|edit| {
            let HostEdit::Wake { node } = edit else {
                return None;
            };
            Some(*node)
        })
        .collect();
    // The step's edits start with the first step's wake, which no step took yet.
    assert!(
        woken.ends_with(&[sample(&host), added]),
        "the sample and the added source: {woken:?}"
    );
}

/// A key going down with the primary modifier held, and Shift if `shift`, as a US layout
/// reports it.
pub(crate) fn primary_key(character: &str, shift: bool) -> Input {
    let key = if shift {
        character.to_uppercase()
    } else {
        character.into()
    };
    Input::Key(KeyEvent {
        key: Key::Character(key),
        unmodified: Key::Character(character.into()),
        state: KeyState::Pressed,
        modifiers: Modifiers { shift, ..primary() },
    })
}

/// Presses `input` in `window`, and returns whether the windows draw again.
pub(crate) fn press(app: &mut AChart, host: &mut Host, window: WindowKey, input: &Input) -> bool {
    app.input(host, window, input, LogicalSize::new(800, 600))
        .unwrap()
}

/// The symbol of the chart `window` shows first.
fn first_symbol(app: &AChart, host: &Host, window: WindowKey) -> String {
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    host.graph().chart(chart).unwrap().symbol.clone()
}

#[test]
fn primary_z_undoes_and_primary_shift_z_redoes() {
    let folder = empty_folder("undo-keys");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    for symbol in ["BTC", "ETH"] {
        app.windows
            .set_symbol(&mut host, window, chart, symbol)
            .unwrap();
    }
    assert!(press(&mut app, &mut host, window, &primary_key("z", false)));
    assert_eq!(first_symbol(&app, &host, window), "BTC");
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "Undone: symbol changed"
    ));
    assert!(
        draws_text(&mut app, &mut host, window, "Redo"),
        "the toast's button"
    );
    assert!(press(&mut app, &mut host, window, &primary_key("z", true)));
    assert_eq!(first_symbol(&app, &host, window), "ETH");
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "Redone: symbol changed"
    ));
    assert!(draws_text(&mut app, &mut host, window, "Undo"));
    assert!(
        !press(&mut app, &mut host, window, &primary_key("z", true)),
        "nothing to redo, so nothing draws again"
    );
    assert!(
        draws_text(&mut app, &mut host, window, "Redone: symbol changed"),
        "and the toast stays as it was"
    );
}

#[test]
fn the_undo_keys_can_be_bound_to_other_chords() {
    let folder = empty_folder("undo-rebind");
    let (mut app, mut host) = app(&folder);
    let path = folder.join("preferences.toml");
    let keys = "version = 1\n[keys]\n\"primary+y\" = \"app/redo\"\n\"primary+shift+z\" = \"\"\n";
    fs::write(&path, keys).unwrap();
    host.set_preferences(Preferences::open(&path).unwrap());
    app.rebuild_keymap(&mut host);
    let redo = |key: &Input| {
        let Input::Key(key) = key else {
            panic!("a key");
        };
        app.keymap.command_for(key).cloned()
    };
    let bound = Some(CommandRef {
        owner: Owner::App,
        command: REDO.into(),
    });
    assert_eq!(redo(&primary_key("y", false)), bound, "Primary+Y redoes");
    assert_eq!(
        redo(&primary_key("z", true)),
        None,
        "Primary+Shift+Z is free"
    );
    let window = app.windows.keys()[0];
    assert!(
        !press(&mut app, &mut host, window, &primary_key("y", false)),
        "nothing to redo"
    );
}

#[test]
fn nothing_to_undo_changes_nothing() {
    let folder = empty_folder("undo-nothing");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    assert!(
        !press(&mut app, &mut host, window, &primary_key("z", false)),
        "the first window is outside the history"
    );
    assert_eq!(app.windows.keys(), [window], "it stays");
    assert!(
        !draws_text(&mut app, &mut host, window, "Undone"),
        "no toast"
    );
}

#[test]
fn an_undo_that_would_close_the_last_window_is_walked_back() {
    let folder = empty_folder("undo-last-window");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = workspace::open(
        &mut host,
        &folder,
        crate::in_use::Access::Free,
        workspace::Location::Named,
    )
    .unwrap();
    workspace::end_repair(&mut host, &started.relaid);
    // A first window opened in the history, as an app before the repair opened one.
    let mut windows = Windows::new(host.bus());
    let bars = bars();
    charts::open_window(&mut host, &mut windows, &bars, started.source).unwrap();
    let (mut app, _) = app(&empty_folder("undo-last-window-app"));
    app.windows = windows;
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    assert!(press(&mut app, &mut host, window, &primary_key("z", false)));
    assert_eq!(app.windows.keys(), [window], "the window stays");
    assert!(
        charts::candles_of(
            host.graph(),
            app.windows.window(window).unwrap().focus().unwrap()
        )
        .is_some(),
        "with its chart and candles"
    );
    assert!(host.graph().can_undo(), "the step is there to undo again");
    assert!(!host.graph().can_redo(), "and was made again");
    assert!(
        !draws_text(&mut app, &mut host, window, "Undone"),
        "no toast"
    );
}

#[test]
fn an_undo_that_closes_a_window_forgets_what_it_showed() {
    let folder = empty_folder("undo-close");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let first = app.windows.keys()[0];
    let other = open_other(&mut app, &mut host);
    for window in [first, other] {
        let failed = SeriesProblem {
            series: SeriesId(99),
            kind: Problem::Draw("failed".into()),
        };
        app.notices.add(host.graph(), window, &[failed]);
    }
    assert!(press(&mut app, &mut host, other, &primary_key("z", false)));
    assert!(app.windows.window(other).is_none(), "the open taken back");
    assert!(!app.notices.shows(other), "its notice went with it");
    assert!(app.notices.shows(first), "the other window's stays");
    assert!(
        draws_text(&mut app, &mut host, first, "Undone"),
        "the toast moves to a window that's open"
    );
    assert!(press(&mut app, &mut host, first, &primary_key("z", true)));
    assert!(app.windows.window(other).is_some(), "and opened again");
}

#[test]
fn the_toast_sits_above_a_notice() {
    let folder = empty_folder("toast-notice");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    press(&mut app, &mut host, window, &primary_key("z", false));
    let top_of = |app: &mut AChart, host: &mut Host, text: &str| {
        let size = LogicalSize::new(800, 600);
        app.draw(host, window, size)
            .unwrap()
            .into_iter()
            .find_map(|command| {
                let Command::Text {
                    content, origin, ..
                } = command
                else {
                    return None;
                };
                (content == text).then_some(origin.y)
            })
            .unwrap()
    };
    let alone = top_of(&mut app, &mut host, "Undone: symbol changed");
    let failed = SeriesProblem {
        series: SeriesId(99),
        kind: Problem::Draw("failed".into()),
    };
    app.notices.add(host.graph(), window, &[failed]);
    let notice = top_of(&mut app, &mut host, "Series failed");
    let above = top_of(&mut app, &mut host, "Undone: symbol changed");
    assert!((notice - alone).abs() < 0.001, "the notice takes the foot");
    let theme = &app.theme;
    let gap = foot::height(theme) + theme.length(LengthToken::SmallSpace);
    assert!((notice - above - gap).abs() < 0.001, "the toast clears it");
}

#[test]
fn the_toasts_button_walks_back_and_the_toast_keeps_the_click() {
    let folder = empty_folder("toast-click");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    press(&mut app, &mut host, window, &primary_key("z", false));
    let size = LogicalSize::new(800, 600);
    let commands = app.draw(&mut host, window, size).unwrap();
    let Some(origin) = commands.iter().find_map(|command| {
        let Command::Text {
            content, origin, ..
        } = command
        else {
            return None;
        };
        (content == "Redo").then_some(*origin)
    }) else {
        panic!("the toast draws Redo");
    };
    let click = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(origin.x + 1.0, origin.y - 2.0),
        modifiers: Modifiers::default(),
    });
    assert!(press(&mut app, &mut host, window, &click));
    assert_eq!(first_symbol(&app, &host, window), "BTC", "redone");
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "Redone: symbol changed"
    ));
}

#[test]
fn the_pointer_moving_onto_the_toasts_button_draws_again() {
    let folder = empty_folder("toast-hover");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    press(&mut app, &mut host, window, &primary_key("z", false));
    let commands = app
        .draw(&mut host, window, LogicalSize::new(800, 600))
        .unwrap();
    let origin_of = |text: &str| {
        commands
            .iter()
            .find_map(|command| {
                let Command::Text {
                    content, origin, ..
                } = command
                else {
                    return None;
                };
                (content == text).then_some(Point::new(origin.x + 1.0, origin.y - 2.0))
            })
            .unwrap()
    };
    let (label, button) = (origin_of("Undone: symbol changed"), origin_of("Redo"));
    let pointer = |action, point| {
        Input::Pointer(PointerEvent {
            action,
            point,
            modifiers: Modifiers::default(),
        })
    };
    press(
        &mut app,
        &mut host,
        window,
        &pointer(PointerAction::Moved, label),
    );
    // A release the chart ignores, which only the toast's hover sees.
    let release = pointer(PointerAction::Released(Button::Secondary), button);
    assert!(
        press(&mut app, &mut host, window, &release),
        "the button lights up"
    );
    assert!(
        !press(&mut app, &mut host, window, &release),
        "and nothing changes the second time"
    );
}

#[test]
fn a_toast_covers_the_chart_so_no_crosshair_shows_under_it() {
    let folder = empty_folder("toast-crosshair");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    for step in 0..3 {
        app.before_step(&mut host, Timestamp(step)).unwrap();
        host.step(Timestamp(step)).unwrap();
    }
    let revision = app.content_revision(&host);
    app.toasts.walked(window, Walk::Undo, None, revision);
    let size = LogicalSize::new(800, 600);
    // A first draw gives the chart its size, which it needs to follow the pointer.
    drop(app.draw(&mut host, window, size).unwrap());
    let alone = app.draw(&mut host, window, size).unwrap();
    let toast = alone.iter().rev().find_map(|command| {
        let Command::Shadow { rect, .. } = command else {
            return None;
        };
        Some(*rect)
    });
    let toast = toast.expect("a toast casts a shadow");
    let mut draws_at = |point| {
        let moved = Input::Pointer(PointerEvent {
            action: PointerAction::Moved,
            point,
            modifiers: Modifiers::default(),
        });
        press(&mut app, &mut host, window, &moved);
        app.draw(&mut host, window, size).unwrap()
    };
    let on_chart = draws_at(Point::new(300.0, 200.0));
    assert_ne!(on_chart, alone, "the crosshair follows the pointer");
    let on_toast = draws_at(Point::new(toast.x + 4.0, toast.y + 4.0));
    assert_eq!(on_toast, alone, "the toast is over the chart");
}

#[test]
fn an_undo_that_closes_the_pickers_window_closes_the_picker() {
    let folder = empty_folder("undo-picker");
    let (mut app, mut host) = app_with_catalog(&folder);
    let first = app.windows.keys()[0];
    let other = open_other(&mut app, &mut host);
    app.windows.set_focused(&mut host, other, true);
    assert!(app.open_picker(&mut host));
    assert_eq!(app.picker.as_ref().map(|picker| picker.window), Some(other));
    // The picker takes its window's keys, so the undo comes from the other window.
    assert!(press(&mut app, &mut host, first, &primary_key("z", false)));
    assert!(app.windows.window(other).is_none());
    assert!(app.picker.is_none(), "it closed with its window");
}

#[test]
fn a_toast_going_draws_again() {
    let folder = empty_folder("toast-goes");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    press(&mut app, &mut host, window, &primary_key("z", false));
    app.delivered(&mut host).unwrap();
    assert!(!app.delivered(&mut host).unwrap(), "nothing changed");
    let revision = host.graph().revision();
    app.toasts.step(minutes(0), revision);
    app.toasts.step(minutes(1), revision);
    assert!(app.delivered(&mut host).unwrap(), "the toast went");
    assert!(!draws_text(
        &mut app,
        &mut host,
        window,
        "Undone: symbol changed"
    ));
}

#[test]
fn an_edit_after_an_undo_takes_its_toast_and_button_away() {
    let folder = empty_folder("toast-stale");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    app.windows
        .set_symbol(&mut host, window, chart, "BTC")
        .unwrap();
    press(&mut app, &mut host, window, &primary_key("z", false));
    let commands = app
        .draw(&mut host, window, LogicalSize::new(800, 600))
        .unwrap();
    let Some(redo) = commands.iter().find_map(|command| {
        let Command::Text {
            content, origin, ..
        } = command
        else {
            return None;
        };
        (content == "Redo").then_some(Point::new(origin.x + 1.0, origin.y - 2.0))
    }) else {
        panic!("the toast draws Redo");
    };
    app.windows
        .set_symbol(&mut host, window, chart, "ETH")
        .unwrap();
    let click = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: redo,
        modifiers: Modifiers::default(),
    });
    press(&mut app, &mut host, window, &click);
    assert_eq!(first_symbol(&app, &host, window), "ETH", "nothing redone");
    assert!(
        !draws_text(&mut app, &mut host, window, "Undone: symbol changed"),
        "the toast went"
    );
}

#[test]
fn a_walked_back_last_window_keeps_its_notice() {
    let folder = empty_folder("undo-last-notice");
    let mut host = host_with_sample(&folder);
    hand_empty_preferences(&mut host, &folder);
    let started = workspace::open(
        &mut host,
        &folder,
        crate::in_use::Access::Free,
        workspace::Location::Named,
    )
    .unwrap();
    workspace::end_repair(&mut host, &started.relaid);
    let mut windows = Windows::new(host.bus());
    let bars = bars();
    charts::open_window(&mut host, &mut windows, &bars, started.source).unwrap();
    let (mut app, _) = app(&empty_folder("undo-last-notice-app"));
    app.windows = windows;
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let failed = SeriesProblem {
        series: SeriesId(99),
        kind: Problem::Draw("failed".into()),
    };
    app.notices.add(host.graph(), window, &[failed]);
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(app.notices.shows(window), "the window never really went");
}

#[test]
fn an_undo_that_takes_the_pickers_chart_closes_the_picker() {
    let folder = empty_folder("undo-picker-chart");
    let (mut app, mut host) = app_with_catalog(&folder);
    let window = app.windows.keys()[0];
    let first = app.windows.window(window).unwrap().focus().unwrap();
    let beside = achart_view::Beside {
        next_to: first,
        direction: achart_view::Direction::LeftToRight,
        place: achart_view::Place::After,
    };
    let new = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    let split = app.windows.split(&mut host, window, beside, new).unwrap();
    app.picker = Some(crate::picker::Picker::open(&mut host, window, split, None));
    let other = open_other(&mut app, &mut host);
    // The picker takes its window's keys, so the walks come as the toast's button would.
    assert!(app.walk(&mut host, other, Walk::Undo));
    assert!(app.windows.window(other).is_none());
    assert!(app.picker.is_some(), "its window and chart stay");
    assert!(app.walk(&mut host, window, Walk::Undo));
    assert_eq!(app.windows.keys(), [window], "the window stays");
    assert!(app.picker.is_none(), "its chart went");
}

/// The app with the catalog test plugin installed as a user would, its storage refused.
fn app_with_installed_catalog(folder: &Path) -> (AChart, Host) {
    let (mut app, mut host) = app(folder);
    let file = folder.join("catalog.wasm");
    fs::write(&file, catalog_wasm()).unwrap();
    app.trust.start_install(&host, &file).unwrap();
    let Some(Shown::Install { prompt, .. }) = &mut app.trust.shown else {
        panic!("the install prompt is open");
    };
    assert!(prompt.choose(0, achart_desktop::Choice::Refuse));
    prompt.approve();
    app.trust.settle(&mut host);
    assert!(host.is_compiling(CATALOG_ID), "the catalog started loading");
    for loaded in finish_loads(&mut host, 1) {
        assert!(
            app.install_finished(&mut host, &loaded),
            "an install's load"
        );
    }
    (app, host)
}

#[test]
fn enter_on_a_refusal_opens_the_review_and_the_picker_comes_back() {
    let folder = empty_folder("picker-review-app");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    search(&mut app, &mut host, window, "refused");
    assert!(draws_text(&mut app, &mut host, window, "Needs storage"));

    let enter = key(Key::Named(NamedKey::Enter));
    assert!(app.input(&mut host, window, &enter, size).unwrap());
    assert!(
        matches!(app.trust.shown, Some(Shown::Review { .. })),
        "the permission prompt opened"
    );
    assert!(app.picker.is_some(), "the picker stays under it");

    let escape = key(Key::Named(NamedKey::Escape));
    assert!(app.input(&mut host, window, &escape, size).unwrap());
    assert!(
        !app.trust.is_open(),
        "Escape closed the prompt, and the manager didn't open"
    );
    let picker = app.picker.as_ref().expect("the picker came back");
    assert_eq!(picker.view().query, "refused", "as it was");
    assert!(draws_text(&mut app, &mut host, window, "Needs storage"));
}

/// Primary+P going down.
fn primary_p() -> Input {
    primary_key("p", false)
}

/// Types `text` into the picker in `window`, one key at a time.
pub(super) fn type_in(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) {
    let size = LogicalSize::new(800, 600);
    for character in text.chars() {
        app.input(host, window, &key(Key::Character(character.into())), size)
            .unwrap();
    }
}

/// Opens the picker in `window` and searches it for `query`, which the test catalog answers
/// with Denied when it's `denied`.
fn search(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) {
    let size = LogicalSize::new(800, 600);
    app.input(host, window, &Input::Key(primary_o()), size)
        .unwrap();
    type_in(app, host, window, query);
    app.before_step(host, minutes(1)).unwrap();
    app.before_step(host, minutes(2)).unwrap();
}

#[test]
fn primary_p_pins_in_the_picker_and_writes_only_the_pins() {
    let folder = empty_folder("picker-pins-app");
    let (mut app, mut host) = app_with_catalog(&folder);
    let path = folder.join("preferences.toml");
    fs::write(&path, "version = 1\n[app]\nmode = \"dark\"\nnewer = 2\n").unwrap();
    host.set_preferences(Preferences::open(&path).unwrap());
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    assert!(
        !app.input(&mut host, window, &primary_p(), size).unwrap(),
        "with the picker closed, nothing to pin"
    );
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    assert!(app.input(&mut host, window, &primary_p(), size).unwrap());
    assert_eq!(
        app.picker.as_ref().unwrap().view().query,
        "",
        "the key doesn't type"
    );
    let escape = key(Key::Named(NamedKey::Escape));
    app.input(&mut host, window, &escape, size).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    let app_lines: Vec<&str> = saved
        .lines()
        .skip_while(|line| *line != "[app]")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect();
    assert_eq!(
        app_lines,
        [
            "mode = \"dark\"",
            "newer = 2",
            "\"picker.pinned\" = \"test.catalog\""
        ],
        "no defaults, and the other settings kept, a newer version's too"
    );

    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    assert_eq!(
        app.picker.as_ref().unwrap().view().pinned,
        1,
        "the pin stays"
    );
    app.input(&mut host, window, &primary_p(), size).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        !saved.contains("picker.pinned"),
        "no pins, no line: {saved}"
    );
}

#[test]
fn pin_source_is_a_toggle_that_shows_whether_the_tab_is_pinned() {
    let folder = empty_folder("picker-pin-toggle");
    let (mut app, mut host) = app_with_catalog(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    assert!(
        super::commands()
            .commands
            .iter()
            .any(|command| command.id == PIN && command.flags.toggle),
        "declared a toggle"
    );
    assert_eq!(host.command_state(None, PIN), None, "picker closed");
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    assert_eq!(host.command_state(None, PIN), Some(false));
    app.input(&mut host, window, &primary_p(), size).unwrap();
    assert_eq!(host.command_state(None, PIN), Some(true));
    app.input(&mut host, window, &key(Key::Named(NamedKey::Escape)), size)
        .unwrap();
    assert_eq!(host.command_state(None, PIN), None, "closed again");
}

#[test]
fn the_pin_key_can_be_bound_to_another_chord() {
    let folder = empty_folder("pin-rebind");
    let (mut app, mut host) = app_with_catalog(&folder);
    let path = folder.join("preferences.toml");
    let keys = "version = 1\n[keys]\n\"primary+k\" = \"app/pin\"\n\"primary+p\" = \"\"\n";
    fs::write(&path, keys).unwrap();
    host.set_preferences(Preferences::open(&path).unwrap());
    app.rebuild_keymap(&mut host);
    let pin = |app: &AChart, input: &Input| {
        let Input::Key(key) = input else {
            panic!("a key");
        };
        app.keymap.command_for(key).cloned()
    };
    let bound = Some(CommandRef {
        owner: Owner::App,
        command: PIN.into(),
    });
    assert_eq!(pin(&app, &primary_key("k", false)), bound, "Primary+K pins");
    assert_eq!(pin(&app, &primary_p()), None, "Primary+P is free");
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(800, 600);
    app.input(&mut host, window, &Input::Key(primary_o()), size)
        .unwrap();
    app.input(&mut host, window, &primary_p(), size).unwrap();
    assert_eq!(app.picker.as_ref().unwrap().view().pinned, 0);
    app.input(&mut host, window, &primary_key("k", false), size)
        .unwrap();
    assert_eq!(app.picker.as_ref().unwrap().view().pinned, 1);
}

#[test]
fn a_review_that_cant_open_says_so_in_the_picker() {
    let folder = empty_folder("picker-review-none");
    // The catalog test plugin is loaded, not installed, so there's nothing to review.
    let (mut app, mut host) = app_with_catalog(&folder);
    let window = app.windows.keys()[0];
    search(&mut app, &mut host, window, "refused");
    let enter = key(Key::Named(NamedKey::Enter));
    let size = LogicalSize::new(800, 600);
    assert!(app.input(&mut host, window, &enter, size).unwrap());
    assert!(!app.trust.is_open());
    assert!(draws_text(&mut app, &mut host, window, "Can't review"));
}

#[test]
fn a_review_from_the_picker_applies_at_once_and_lists_again() {
    let folder = empty_folder("picker-review-change");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    search(&mut app, &mut host, window, "refused");
    assert!(draws_text(&mut app, &mut host, window, "Needs storage"));
    let size = LogicalSize::new(800, 600);
    let enter = key(Key::Named(NamedKey::Enter));
    app.input(&mut host, window, &enter, size).unwrap();
    let Some(Shown::Review { prompt, .. }) = &mut app.trust.shown else {
        panic!("the review is open");
    };
    assert!(prompt.choose(0, achart_desktop::Choice::Allow));
    prompt.approve();
    // The decision is carried out at the next input the prompt takes.
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(1.0, 1.0),
        modifiers: Modifiers::default(),
    });
    app.input(&mut host, window, &moved, size).unwrap();
    assert!(!app.trust.is_open());
    assert!(app.picker.is_some());
    assert!(draws_text(&mut app, &mut host, window, "Loading"));
    assert!(!draws_text(&mut app, &mut host, window, "Restart to apply"));
    assert!(!draws_text(&mut app, &mut host, window, "Review"));

    app.before_step(&mut host, minutes(5)).unwrap();
    assert!(
        draws_text(&mut app, &mut host, window, "SYM000/USD"),
        "the first page, asked of the catalog started again with storage"
    );
    assert!(!draws_text(&mut app, &mut host, window, "Needs storage"));
    assert_eq!(host.open_catalogs().collect::<Vec<_>>(), [CATALOG_ID]);
}

/// Opens `query`'s first entry from the installed catalog on the chart in `window`, then
/// allows the catalog storage in a review, which restarts its node.
fn open_then_allow_storage(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) {
    let size = LogicalSize::new(800, 600);
    search(app, host, window, query);
    app.input(host, window, &key(Key::Named(NamedKey::Enter)), size)
        .unwrap();
    assert!(app.picker.is_none(), "the entry opened");
    let sources = |host: &Host| {
        host.graph()
            .descriptions()
            .filter(|(_, description)| description.kind == CATALOG_ID)
            .count()
    };
    assert_eq!(sources(host), 1, "a node of the catalog's plugin");
    app.trust.review(host, CATALOG_ID).unwrap();
    let Some(Shown::Review { prompt, .. }) = &mut app.trust.shown else {
        panic!("the review is open");
    };
    assert!(prompt.choose(0, achart_desktop::Choice::Allow));
    prompt.approve();
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(1.0, 1.0),
        modifiers: Modifiers::default(),
    });
    app.input(host, window, &moved, size).unwrap();
    assert!(!app.trust.is_open());
}

#[test]
fn a_review_that_restarts_a_source_offers_to_undo_the_restart() {
    let folder = empty_folder("review-restart-undo");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    let before = host.graph().revision();
    open_then_allow_storage(&mut app, &mut host, window, "sym000");
    assert_ne!(host.graph().revision(), before);
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog restarted"
    ));
    assert!(draws_text(&mut app, &mut host, window, "Undo"));
    assert!(
        !draws_text(
            &mut app,
            &mut host,
            window,
            "test.catalog removed from chart"
        ),
        "every node started again"
    );
    assert!(press(&mut app, &mut host, window, &primary_key("z", false)));
    assert!(
        draws_text(&mut app, &mut host, window, "Undone: restart test.catalog"),
        "Undo took back the restart"
    );
}

#[test]
fn a_review_whose_restart_removes_a_source_says_so() {
    let folder = empty_folder("review-restart-removed");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    open_then_allow_storage(&mut app, &mut host, window, "fragile");
    assert!(
        host.graph()
            .descriptions()
            .all(|(_, description)| description.kind != CATALOG_ID),
        "the node didn't start with storage, and went"
    );
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog restarted"
    ));
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog removed from chart"
    ));
}

#[test]
fn a_review_of_a_plugin_with_no_nodes_shows_no_toast() {
    let folder = empty_folder("review-no-nodes");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    search(&mut app, &mut host, window, "refused");
    app.input(
        &mut host,
        window,
        &key(Key::Named(NamedKey::Enter)),
        LogicalSize::new(800, 600),
    )
    .unwrap();
    let Some(Shown::Review { prompt, .. }) = &mut app.trust.shown else {
        panic!("the review is open");
    };
    assert!(prompt.choose(0, achart_desktop::Choice::Allow));
    prompt.approve();
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(1.0, 1.0),
        modifiers: Modifiers::default(),
    });
    app.input(&mut host, window, &moved, LogicalSize::new(800, 600))
        .unwrap();
    assert!(!draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog restarted"
    ));
}

#[test]
fn removing_a_plugin_in_the_manager_unpins_it() {
    let folder = empty_folder("picker-unpin-removed-app");
    let (mut app, mut host) = app_with_installed_catalog(&folder);
    let window = app.windows.keys()[0];
    open_then_allow_storage(&mut app, &mut host, window, "sym000");
    let schema = PICKER_STATE.to_schema();
    host.preferences_mut()
        .unwrap()
        .set_app_value(&schema, PINNED, format!("{CATALOG_ID} other"))
        .unwrap();
    app.trust.open_manager(&host).unwrap();
    app.trust
        .request(&mut host, ManagerRequest::Remove(CATALOG_ID.into()));
    let moved = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(1.0, 1.0),
        modifiers: Modifiers::default(),
    });
    app.trust_input(&mut host, window, &moved, LogicalSize::new(800, 600));
    assert!(!app.trust.is_open());
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog removed from chart"
    ));
    assert!(draws_text(
        &mut app,
        &mut host,
        window,
        "test.catalog removed"
    ));
    assert!(press(&mut app, &mut host, window, &primary_key("z", false)));
    assert_eq!(host.unbuilt_nodes().len(), 1);
    let saved = Preferences::open(host.preferences().unwrap().path()).unwrap();
    assert_eq!(
        saved.app(&schema).str(PINNED),
        Ok("other"),
        "the removed plugin's pin is gone, the others stay"
    );
}

#[test]
fn the_pins_never_reach_the_settings_pages() {
    let folder = empty_folder("picker-pins-pages");
    let (_app, mut host) = app_with_catalog(&folder);
    host.preferences_mut()
        .unwrap()
        .set_app_value(&PICKER_STATE.to_schema(), PINNED, CATALOG_ID)
        .unwrap();
    let schema = crate::SETTINGS.to_schema();
    assert!(
        schema.field(PINNED).is_none(),
        "the schema the pages show has no pins"
    );
    let pages = host
        .preferences()
        .unwrap()
        .pages(&schema, host.settings_schemas());
    assert!(pages.len() > 1, "the app's page and the plugins'");
    for page in &pages {
        let names: Vec<String> = page
            .form
            .sections
            .iter()
            .flat_map(|section| &section.entries)
            .map(|entry| entry.field.name.clone())
            .collect();
        assert!(
            names.iter().all(|name| name != PINNED),
            "{:?} shows the pins: {names:?}",
            page.owner
        );
    }
}

/// The app with `shell.default` loaded and started.
pub(super) fn app_with_shell(folder: &Path) -> (AChart, Host) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&crate::test_support::shell_wasm(), &[])
        .unwrap();
    app.rebuild_keymap(&mut host);
    crate::shell::start(&mut host, &app.theme, &app.keymap);
    (app, host)
}

#[test]
fn shell_start_loads_workstation_by_default_and_draws_its_top_bar() {
    let folder = empty_folder("shell-start-default");
    let (mut app, mut host) = app_with_shell(&folder);
    assert_eq!(host.shell(), Some(bundled::SHELL_DEFAULT));
    assert!(
        host.shell_failure().is_none(),
        "default shell must report no startup failure"
    );

    let window = app.windows.keys()[0];
    let drawn = app
        .draw(&mut host, window, LogicalSize::new(1200, 800))
        .unwrap();
    assert!(has_text(&drawn, "Layout"), "draws Workstation top bar");
    assert!(has_text(&drawn, "Search"), "draws the Search button");
    assert!(
        has_text(&drawn, "Indicators"),
        "draws the button for the app's Add command"
    );
    assert!(
        !has_text(&drawn, "Settings"),
        "Settings is a cog, with no text"
    );
    assert!(
        !has_text(&drawn, "Plugins"),
        "the plugin manager is a command, not a top-bar button"
    );
}

#[test]
fn a_missing_configured_shell_falls_back_to_workstation() {
    let folder = empty_folder("shell-fallback");
    let (app, mut host) = app_with_shell(&folder);
    let schema = crate::SETTINGS.to_schema();
    ShellChoice::Plugin("shell.missing".into())
        .save(host.preferences_mut().unwrap(), &schema)
        .unwrap();
    crate::shell::start(&mut host, &app.theme, &app.keymap);
    assert_eq!(
        host.shell(),
        Some(bundled::SHELL_DEFAULT),
        "missing shell falls back to bundled shell.default"
    );
}

#[test]
fn shell_choice_none_stops_the_shell_and_keeps_the_host_bar() {
    let folder = empty_folder("shell-none");
    let (app, mut host) = app_with_shell(&folder);
    let schema = crate::SETTINGS.to_schema();
    ShellChoice::None
        .save(host.preferences_mut().unwrap(), &schema)
        .unwrap();
    crate::shell::start(&mut host, &app.theme, &app.keymap);
    assert_eq!(host.shell(), None, "None stops active shell");
    assert!(host.uses_shells(), "host bar stays enabled in None mode");
}

#[test]
fn primary_shift_n_opens_a_second_window_with_candles() {
    let folder = empty_folder("shell-new-window");
    let (mut app, mut host) = app_with_shell(&folder);
    let first = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, first, size).unwrap();

    let new_win = primary_key("n", true);
    assert!(
        app.input(&mut host, first, &new_win, size).unwrap(),
        "new-window chord redraws"
    );
    assert_eq!(app.windows.keys().len(), 2, "opened a second window");
    let second = app.windows.keys()[1];
    let second_chart = app.windows.window(second).unwrap().focus().unwrap();
    assert!(
        charts::candles_of(host.graph(), second_chart).is_some(),
        "new window's chart received sample candles"
    );
}

#[test]
fn splitting_a_chart_via_the_shell_attaches_candles_to_the_new_chart() {
    let folder = empty_folder("shell-split");
    let (mut app, mut host) = app_with_shell(&folder);
    let first = app.windows.keys()[0];
    app.draw(&mut host, first, LogicalSize::new(1200, 800))
        .unwrap();

    assert!(
        app.windows.shell_command(&mut host, first, "split-right"),
        "split-right shell command succeeds"
    );
    assert!(
        app.handle_shell_effects(&mut host),
        "ChartSplit effect triggers redraw"
    );
    let charts = app
        .windows
        .window(first)
        .unwrap()
        .layout()
        .unwrap()
        .charts();
    assert_eq!(charts.len(), 2, "first window now has two split charts");
    for (chart_id, _) in charts {
        assert!(
            charts::candles_of(host.graph(), chart_id).is_some(),
            "every split chart has candles"
        );
    }
}

#[test]
fn a_chart_the_shell_adds_keeps_its_prices_clear_of_the_panes_edges() {
    let folder = empty_folder("shell-new-chart-panes");
    let (mut app, mut host, first) = crate::test_support::full_app(&folder);
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, first, size).unwrap();
    for command in ["split-right", "new-window"] {
        assert!(app.windows.shell_command(&mut host, first, command));
        app.handle_shell_effects(&mut host);
    }

    let layouts = app.windows.keys().into_iter().map(|window| {
        let layout = app.windows.window(window).unwrap().layout().unwrap();
        layout.charts().into_iter().map(|(_, chart)| &chart.panes)
    });
    let panes: Vec<_> = layouts.flatten().collect();
    assert_eq!(panes.len(), 3, "the first chart, the split and the window");
    for panes in panes {
        assert_eq!(*panes, workspace::new_chart().panes);
    }
}

#[test]
fn autosave_writes_when_only_shell_layout_state_changed() {
    let folder = empty_folder("shell-autosave");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    app.draw(&mut host, window, LogicalSize::new(1200, 800))
        .unwrap();

    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    let initial = host.shell_state(bundled::SHELL_DEFAULT).unwrap().to_vec();

    assert!(
        app.windows
            .shell_command(&mut host, window, "toggle-toolbar")
    );
    let saver = app.saver.as_mut().unwrap();
    assert!(!saver.autosave(&mut host, &app.windows, minutes(0)).unwrap());
    assert!(
        saver.autosave(&mut host, &app.windows, minutes(5)).unwrap(),
        "autosave writes when only shell layout state changed"
    );
    let toggled = host.shell_state(bundled::SHELL_DEFAULT).unwrap().to_vec();
    assert_ne!(initial, toggled, "toggling toolbar changes saved bytes");
}

#[test]
fn reopening_a_workspace_restores_shell_default_layout_state() {
    let folder = empty_folder("shell-reopen");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();
    assert!(
        app.windows
            .shell_command(&mut host, window, "toggle-toolbar")
    );
    app.saver
        .as_mut()
        .unwrap()
        .save(&mut host, &app.windows)
        .unwrap();
    let saved_bytes = host.shell_state(bundled::SHELL_DEFAULT).unwrap().to_vec();

    let mut reopened_host = host_with_sample(&folder);
    reopened_host
        .load_plugin(&crate::test_support::shell_wasm(), &[])
        .unwrap();
    let preferences = Preferences::empty(folder.join("preferences.toml"));
    reopened_host.set_preferences(preferences.clone());
    let started = workspace::open(
        &mut reopened_host,
        &folder,
        crate::in_use::Access::Free,
        workspace::Location::Named,
    )
    .unwrap();
    let (mut windows, _) = crate::open_windows(
        &mut reopened_host,
        &started,
        &bars(),
        &mut achart_desktop::Dialogs::new(),
    )
    .unwrap();
    let theme = Theme::new(Mode::Dark);
    let keymap = Keymap::new(
        &crate::app::commands(),
        &reopened_host.bus().commands(),
        preferences.keys(),
    );
    crate::shell::start(&mut reopened_host, &theme, &keymap);
    windows
        .draw_window(&mut reopened_host, windows.keys()[0], size, &theme)
        .unwrap();
    assert!(reopened_host.save_shell_state());
    assert_eq!(
        reopened_host.shell_state(bundled::SHELL_DEFAULT),
        Some(saved_bytes.as_slice()),
        "reopened workspace restores shell.default layout state"
    );
}

#[test]
fn reserved_primary_s_saves_the_workspace_immediately() {
    let folder = empty_folder("shell-save-chord");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();

    let save_key = primary_key("s", false);
    app.input(&mut host, window, &save_key, size).unwrap();
    assert!(
        folder.join(WORKSPACE_FILE).is_file(),
        "reserved save chord writes workspace.json"
    );
}

#[test]
fn reserved_shells_chord_opens_the_escape_hatch_menu() {
    let folder = empty_folder("shell-escape-hatch");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();

    let escape_hatch = Input::Key(KeyEvent {
        key: Key::Named(NamedKey::F12),
        unmodified: Key::Named(NamedKey::F12),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            control: true,
            shift: true,
            alt: false,
            meta: false,
        },
    });
    assert!(
        app.input(&mut host, window, &escape_hatch, size).unwrap(),
        "escape hatch redraws"
    );
    assert!(
        app.windows.shells_menu_open(window),
        "default shells chord opens the plain window Shells menu"
    );
}

#[test]
fn shell_changed_effect_persists_choice_in_preferences() {
    let folder = empty_folder("shell-pref-save");
    let (mut app, mut host) = app_with_shell(&folder);
    assert!(app.apply_shell_effect(&mut host, ShellEffect::ShellChanged(ShellChoice::None)));
    let saved = Preferences::open(host.preferences().unwrap().path()).unwrap();
    assert_eq!(
        ShellChoice::from_settings(&saved.app(&crate::SETTINGS.to_schema())),
        ShellChoice::None,
        "ShellChanged persists to preferences.toml"
    );
}

#[test]
fn multi_window_shell_delegates_forward_text_cursor_and_title_bar_state() {
    let folder = empty_folder("shell-delegates");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    app.draw(&mut host, window, LogicalSize::new(1200, 800))
        .unwrap();

    assert!(
        !app.take_title_bar_press(window),
        "no title bar press pending before click"
    );
    app.windows
        .set_title_bar(
            window,
            Some(Rect {
                x: 0.0,
                y: 0.0,
                width: 1200.0,
                height: 32.0,
            }),
        )
        .unwrap();
    app.draw(&mut host, window, LogicalSize::new(1200, 800))
        .unwrap();
    let title_press = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(400.0, 10.0),
        modifiers: Modifiers::NONE,
    });
    app.input(&mut host, window, &title_press, LogicalSize::new(1200, 800))
        .unwrap();
    assert!(
        app.take_title_bar_press(window),
        "bare title-bar press is forwarded by take_title_bar_press"
    );
    assert!(
        !app.take_title_bar_press(window),
        "take_title_bar_press clears after reading"
    );
    assert_eq!(
        app.cursor(window),
        Cursor::Arrow,
        "default cursor is arrow before hover"
    );
    assert!(
        app.text_area(&host, window).is_none(),
        "no text field focused at start"
    );
    assert!(
        !app.text(&mut host, window, TextEvent::Commit("a".into()))
            .unwrap(),
        "unfocused text commit causes no redraw"
    );
    assert!(app.delivered(&mut host).is_ok());
}

#[test]
fn shell_start_stops_shell_when_bundled_default_is_not_loaded() {
    let folder = empty_folder("shell-unloaded-fallback");
    let (app_one, mut host) = app(&folder);
    crate::shell::start(&mut host, &app_one.theme, &app_one.keymap);
    assert_eq!(host.shell(), None, "missing default stops shell cleanly");
    assert!(host.uses_shells(), "plain-window fallback stays active");

    // A missing third-party shell when the bundled default isn't loaded also stops cleanly.
    let (other_app, mut other_host) = app(&empty_folder("shell-unloaded-third-party"));
    ShellChoice::Plugin("shell.missing".into())
        .save(
            other_host.preferences_mut().unwrap(),
            &crate::SETTINGS.to_schema(),
        )
        .unwrap();
    crate::shell::start(&mut other_host, &other_app.theme, &other_app.keymap);
    assert_eq!(other_host.shell(), None);
    assert!(
        other_host.uses_shells(),
        "double fallback enters plain-window mode"
    );
}

#[test]
fn overlays_mask_shell_cursor_and_text_only_in_the_overlay_window() {
    let folder = empty_folder("shell-overlay-mask");
    let (mut app, mut host) = app_with_shell(&folder);
    let first = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, first, size).unwrap();

    // Open a second window and prime both shells.
    let new_win = primary_key("n", true);
    app.input(&mut host, first, &new_win, size).unwrap();
    let second = app.windows.keys()[1];
    app.draw(&mut host, second, size).unwrap();

    // Hovering a top-bar button sets Cursor::Hand on both windows.
    let hover = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(18.0, 14.0),
        modifiers: Modifiers::NONE,
    });
    app.input(&mut host, first, &hover, size).unwrap();
    app.input(&mut host, second, &hover, size).unwrap();
    assert_eq!(app.cursor(first), Cursor::Hand, "hovered shell shows hand");
    assert_eq!(app.cursor(second), Cursor::Hand, "second window shows hand");

    // Opening the source picker on window 1 masks window 1 only, not window 2.
    app.input(&mut host, first, &primary_key("o", false), size)
        .unwrap();
    assert_eq!(
        app.cursor(first),
        Cursor::Arrow,
        "picker masks its window's cursor"
    );
    assert_eq!(
        app.cursor(second),
        Cursor::Hand,
        "picker leaves the other window's cursor alone"
    );
    assert!(
        !app.text(&mut host, first, TextEvent::FocusLost).unwrap(),
        "picker blocks text events to shell"
    );

    // Opening the plugin manager masks every window.
    app.trust.open_manager(&host).unwrap();
    assert_eq!(
        app.cursor(second),
        Cursor::Arrow,
        "trust screen masks every window's cursor"
    );
}

#[test]
fn shell_text_focus_loss_redraws_and_open_menu_blocks_keymap_chords() {
    let folder = empty_folder("shell-text-and-used");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    let drawn = app.draw(&mut host, window, size).unwrap();
    let layout = crate::test_support::find_text_origin(&drawn, "Layout")
        .expect("the top bar draws its Layout menu");

    // Open chart context menu with secondary press on the chart area.
    let ctx_press = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Secondary),
        point: Point::new(400.0, 300.0),
        modifiers: Modifiers::NONE,
    });
    assert!(app.input(&mut host, window, &ctx_press, size).unwrap());
    // FocusLost through `MultiWindowApp::text` closes the context menu and requests redraw.
    assert!(
        app.text(&mut host, window, TextEvent::FocusLost).unwrap(),
        "FocusLost closing context menu must redraw"
    );

    // Clicking the Layout menu's trigger, just above its label's baseline, opens a popover
    // that consumes keys before keymap.
    let layout_pt = Point::new(layout.x + 4.0, layout.y - 4.0);
    for action in [
        PointerAction::Moved,
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        let ev = Input::Pointer(PointerEvent {
            action,
            point: layout_pt,
            modifiers: Modifiers::NONE,
        });
        app.input(&mut host, window, &ev, size).unwrap();
    }
    app.draw(&mut host, window, size).unwrap();
    let _ = app
        .input(&mut host, window, &primary_key("o", false), size)
        .unwrap();
    assert!(
        app.picker.is_none(),
        "key consumed by open shell popover must not run app keymap command"
    );
}

#[test]
fn delivered_detects_shell_swap_and_bound_toggle_command_redraws() {
    let folder = empty_folder("shell-delivered-and-toggle");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    app.draw(&mut host, window, size).unwrap();

    // Bind `primary+t` to `shell.default`'s `toggle-panels` (redraw=true, effects=false).
    // `toggle-toolbar` is hidden while no tool plugin is installed.
    let mut keys = host.preferences().unwrap().keys().clone();
    keys.set(
        achart_desktop::chord_from_text("primary+t").unwrap(),
        Some(CommandRef {
            owner: Owner::Plugin(bundled::SHELL_DEFAULT.into()),
            command: "toggle-panels".into(),
        }),
    );
    host.preferences_mut().unwrap().set_keys(keys).unwrap();
    app.rebuild_keymap(&mut host);
    assert!(
        app.input(&mut host, window, &primary_key("t", false), size)
            .unwrap(),
        "shell command without side effects still redraws"
    );

    // Swapping shell out-of-band causes `delivered` to report a redraw via `follow_shell`.
    let app_commands = crate::app::commands();
    let ctx = achart_desktop::ShellContext::new(
        &app.theme,
        &app_commands,
        &app.keymap,
        crate::shell::RESERVED_COMMANDS,
    );
    host.swap_shell(&ShellChoice::None, &ctx).unwrap();
    assert!(
        app.delivered(&mut host).unwrap(),
        "delivered redraws when shell changes"
    );
    assert!(
        !app.apply_shell_effect(&mut host, ShellEffect::Install),
        "unwired shell effects return false"
    );
}

#[test]
fn trust_setup_routes_text_cursor_and_text_area_only_in_trust_window() {
    let folder = empty_folder("trust-setup-app-routing");
    let (mut app, mut host) = app(&folder);
    let first = app.windows.keys()[0];
    let sample = workspace::sample_node(&host).unwrap();
    charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let second = app.windows.keys()[1];
    app.trust
        .open_setup(crate::trust_mark::path_in(&folder), None);
    let size = LogicalSize::new(900, 700);
    let drawn = app.draw(&mut host, first, size).unwrap();

    // Click directly on the rendered `#0B7285` text inside the Colour field so it holds focus.
    let origin = crate::test_support::find_text_origin(&drawn, "#0B7285").unwrap();
    let click = |action| {
        Input::Pointer(PointerEvent {
            point: Point::new(origin.x + 2.0, origin.y - 2.0),
            action,
            modifiers: Modifiers::NONE,
        })
    };
    let pressed = click(PointerAction::Pressed(Button::Primary));
    let released = click(PointerAction::Released(Button::Primary));
    assert!(app.input(&mut host, first, &pressed, size).unwrap());
    drop(app.input(&mut host, first, &released, size));
    drop(app.draw(&mut host, first, size).unwrap());

    assert!(
        app.text_area(&host, first).is_some(),
        "trust window IME area"
    );
    assert_eq!(app.text_area(&host, second), None, "other window IME area");
    assert!(
        app.text(&mut host, first, TextEvent::Commit("!".into()))
            .unwrap()
    );
    assert!(
        !app.text(&mut host, second, TextEvent::Commit("B".into()))
            .unwrap()
    );
    assert_eq!(app.cursor(first), Cursor::Text, "hovered field cursor");
    assert_eq!(app.cursor(second), Cursor::Arrow, "other window cursor");
}

/// Shift+F10 going down, keyboard Inspect's chord.
fn shift_f10() -> Input {
    Input::Key(KeyEvent {
        key: Key::Named(NamedKey::F10),
        unmodified: Key::Named(NamedKey::F10),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    })
}

#[test]
fn inspect_and_settings_keep_their_reserved_chords() {
    let chords = crate::shell::reserved_chords();
    assert_eq!(
        chords.inspect,
        Some(achart_desktop::default_inspect_chord())
    );
    assert_eq!(
        chords.settings,
        Some(achart_desktop::chord_from_text("primary+,").unwrap())
    );
}

#[test]
fn keyboard_inspect_names_the_chart_with_the_keyboard() {
    let folder = empty_folder("inspect-keyboard");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    let other = open_other(&mut app, &mut host);
    assert_eq!(
        app.inspect_focused(&mut host, window),
        None,
        "no input gave the window's size yet"
    );
    app.draw(&mut host, window, LogicalSize::new(800, 600))
        .unwrap();
    assert!(
        !press(&mut app, &mut host, window, &shift_f10()),
        "the reserved chord takes the key and draws nothing"
    );
    assert_eq!(app.latest_input, Some((window, LogicalSize::new(800, 600))));
    let found = app.inspect_focused(&mut host, window).unwrap();
    assert!(
        found.starts_with("inspect at (1, 1): Chart {"),
        "one pixel inside the chart: {found}"
    );
    assert!(found.contains("Background"), "{found}");
    assert_eq!(
        app.inspect_focused(&mut host, other),
        None,
        "the latest input was in another window"
    );
}

#[test]
fn dark_mode_switches_the_mode_with_undo_and_shows_whether_it_is_dark() {
    let folder = empty_folder("dark-mode-toggle");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    assert!(
        super::commands()
            .commands
            .iter()
            .any(|command| command.id == DARK_MODE && command.flags.toggle),
        "declared a toggle"
    );
    app.sync_toggles(&mut host);
    assert_eq!(app.theme.mode(), Mode::Dark, "the system's mode at first");
    assert_eq!(app.appearance.mode, ModeSetting::System);
    assert_eq!(host.command_state(None, DARK_MODE), Some(true));

    assert!(app.run_command(&mut host, window, DARK_MODE), "draws again");
    assert_eq!(
        app.appearance.mode,
        ModeSetting::Light,
        "the system is dark"
    );
    assert_eq!(app.theme.mode(), Mode::Light);
    assert_eq!(host.command_state(None, DARK_MODE), Some(false));
    let drawn = app.draw(&mut host, window, size).unwrap();
    assert!(
        has_text(&drawn, "Light mode"),
        "the toast names the new mode"
    );
    assert!(!has_text(&drawn, "System mode"));

    app.run_command(&mut host, window, UNDO);
    assert_eq!(
        app.appearance.mode,
        ModeSetting::System,
        "Undo puts back following the system"
    );
    assert_eq!(app.theme.mode(), Mode::Dark);
    let drawn = app.draw(&mut host, window, size).unwrap();
    assert!(has_text(&drawn, "Undone: light mode"), "what was undone");
}

#[test]
fn dark_mode_back_to_the_systems_mode_follows_the_system_again() {
    let folder = empty_folder("dark-mode-system");
    let (mut app, mut host) = app(&folder);
    let window = app.windows.keys()[0];
    assert!(app.run_command(&mut host, window, DARK_MODE));
    assert_eq!(app.appearance.mode, ModeSetting::Light);
    assert!(app.run_command(&mut host, window, DARK_MODE));
    assert_eq!(
        app.appearance.mode,
        ModeSetting::System,
        "dark is the system's mode, so the setting goes back to the system"
    );
    assert_eq!(app.theme.mode(), Mode::Dark);
    let drawn = app
        .draw(&mut host, window, LogicalSize::new(1200, 800))
        .unwrap();
    assert!(has_text(&drawn, "Dark mode"));

    assert!(!app.system_mode_changed(Mode::Dark));
    assert!(
        app.system_mode_changed(Mode::Light),
        "following the system, the app turns light with it"
    );
    assert_eq!(app.theme.mode(), Mode::Light);
}

#[test]
fn the_app_lists_a_command_for_each_chart_type() {
    let folder = empty_folder("chart-type-list");
    let (_app, mut host) = app(&folder);
    host.load_series_plugin(&line_wasm()).unwrap();
    let types: Vec<(String, String)> = installed_commands(&host)
        .commands
        .into_iter()
        .filter(|command| command.id.starts_with(CHART_TYPE_COMMAND))
        .map(|command| (command.id, command.title))
        .collect();
    assert_eq!(
        types,
        [
            ("chart.type.chart.candles".into(), "Candles".into()),
            ("chart.type.chart.line".into(), "Line".into()),
        ],
        "titled with the series plugins' names"
    );
    assert!(
        super::commands()
            .commands
            .iter()
            .all(|command| !command.id.starts_with(CHART_TYPE_COMMAND)),
        "the host's, not declared by the app"
    );
}

#[test]
fn chart_type_commands_switch_the_focused_charts_type_and_mark_it() {
    let folder = empty_folder("chart-type-command");
    let (mut app, mut host) = app(&folder);
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    let chart = app
        .windows
        .window(window)
        .and_then(ChartWindow::focus)
        .expect("a focused chart");
    assert_eq!(host.command_state(None, "chart.type.chart.candles"), None);
    app.sync_chart_type(&mut host);
    assert_eq!(app.told.chart_type, Some(chart));
    assert_eq!(
        host.command_state(None, "chart.type.chart.candles"),
        Some(true)
    );

    assert!(app.run_command(&mut host, window, "chart.type.chart.line"));
    assert_eq!(host.price_series(chart).unwrap().1.kind, "chart.line");
    assert_eq!(
        host.command_state(None, "chart.type.chart.line"),
        Some(true)
    );
    assert_eq!(
        host.command_state(None, "chart.type.chart.candles"),
        Some(false)
    );
    assert!(
        !app.run_command(&mut host, window, "chart.type.chart.line"),
        "already a line"
    );
    assert!(
        !app.run_command(&mut host, window, "chart.type.chart.missing"),
        "no such chart type"
    );

    app.told.chart_type = None;
    app.sync_chart_type(&mut host);
    assert_eq!(
        app.told.chart_type,
        Some(chart),
        "follows the focused chart"
    );
}

#[test]
fn toasts_and_notices_sit_above_the_dates_and_the_status_bar() {
    let folder = empty_folder("toast-above-status");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    let size = app.theme.length(LengthToken::TextSm);
    let run = achart_draw::text::Run {
        content: "Ag",
        size,
        font: achart_draw::Font::Token(achart_draw::theme::FontToken::Ui),
        weight: achart_draw::Weight::Token(achart_draw::theme::WeightToken::Text),
    };
    let line = host.measurer().measure(&run).height().max(size);
    let status = line
        + 2.0 * app.theme.length(LengthToken::SmallSpace)
        + app.theme.length(LengthToken::ThinLineWidth).max(1.0);
    assert!(status > 0.0);
    assert!((app.status_bar_height(&host, window) - status).abs() < 0.001);
    let above = |app: &mut AChart, host: &mut Host| toast_above(app, host, window, (800, 600));
    assert!((above(&mut app, &mut host) - (AXIS + status)).abs() < 0.001);

    app.notices.show_until_taken_down(window, "Installing");
    let notice = foot::height(&app.theme) + app.theme.length(LengthToken::SmallSpace);
    assert!(
        (above(&mut app, &mut host) - (AXIS + status + notice)).abs() < 0.001,
        "above the notice, which is above the dates"
    );
    app.open_settings_full(&mut host, window);
    assert!(
        (above(&mut app, &mut host) - (status + notice)).abs() < 0.001,
        "in the dialog, which has no dates"
    );
    let size = LogicalSize::new(800, 600);
    let charts = app.charts_area(&host, window, size);
    assert!(
        (600.0 - charts.y - charts.height - (AXIS + status)).abs() < 0.001,
        "the notice under the dialog stays above the dates"
    );

    let plain = empty_folder("toast-above-plain");
    let (plain_app, plain_host) = super::tests::app(&plain);
    let window = plain_app.windows.keys()[0];
    assert_eq!(plain_host.shell(), None);
    assert!(
        plain_app.status_bar_height(&plain_host, window).abs() < f32::EPSILON,
        "no shell, no status bar"
    );
}

/// Every rectangle across a window `width` wide that `commands` fill.
fn strips(commands: &[Command], width: f32) -> Vec<Rect> {
    let mut found = Vec::new();
    for command in commands {
        if let Command::Clip {
            offset, commands, ..
        } = command
        {
            let inside = strips(commands, width).into_iter();
            found.extend(inside.map(|rect| Rect {
                x: rect.x + offset.x,
                y: rect.y + offset.y,
                ..rect
            }));
        } else if let Command::FillRects { rects, .. } = command {
            found.extend(rects.iter().filter(|rect| rect.width >= width).copied());
        }
    }
    found
}

#[test]
fn settings_open_between_the_bars_the_shell_draws() {
    let folder = empty_folder("settings-between-bars");
    let (mut app, mut host) = app_with_shell(&folder);
    let window = app.windows.keys()[0];
    // In the second theme a line of text is taller than a control.
    let themes = app.theme_files.themes.clone();
    fs::create_dir_all(&themes).unwrap();
    let large = "version = 1\nsize.text-md = 40\nspace.small = 5\n";
    fs::write(themes.join("large.toml"), large).unwrap();
    let mut heights = Vec::new();
    for theme in ["default", "large"] {
        app.appearance.theme = theme.into();
        app.rebuild_theme();
        assert!(app.theme_problems.is_empty(), "{:?}", app.theme_problems);
        let bars = app.shell_bars(&host, window);
        let size = LogicalSize::new(1200, 700);
        let drawn = strips(&app.draw(&mut host, window, size).unwrap(), 1200.0);
        let has = |top: f32, foot: f32| {
            let near = |a: f32, b: f32| (a - b).abs() < 0.01;
            let is_it = |rect: &Rect| near(rect.y, top) && near(rect.y + rect.height, foot);
            drawn.iter().any(is_it)
        };
        assert!(has(0.0, bars.top), "{theme}: {bars:?} in {drawn:?}");
        assert!(
            has(700.0 - bars.foot, 700.0),
            "{theme}: {bars:?} in {drawn:?}"
        );
        heights.push(bars.top);
    }
    assert!(heights[1] > heights[0] + 10.0, "{heights:?}");

    let (plain, plain_host) = super::tests::app(&empty_folder("settings-no-bars"));
    let window = plain.windows.keys()[0];
    let none = plain.shell_bars(&plain_host, window);
    assert_eq!(none, ShellBars::default(), "no shell, no bars");
}

#[test]
fn a_tool_command_makes_its_tool_plugin_the_active_tool() {
    let folder = empty_folder("tool-use-command");
    let (mut app, mut host) = app(&folder);
    host.load_tool_plugin(&crate::test_support::tool_feed_wasm())
        .unwrap();
    let id = bundled::tool_command(FEED_ID).unwrap();
    let commands = installed_commands(&host);
    let listed: Vec<&str> = commands
        .commands
        .iter()
        .map(|command| command.id.as_str())
        .filter(|command| command.starts_with("tool."))
        .collect();
    assert_eq!(listed, [POINTER, &id], "one per tool plugin, and none");
    assert!(
        commands
            .keybindings
            .iter()
            .all(|binding| binding.command != id),
        "a tool the app doesn't bundle comes unbound"
    );
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    assert_eq!(host.active_tool(), None);
    assert!(app.run_command(&mut host, window, &id), "draws again");
    assert_eq!(host.active_tool(), Some(FEED_ID));
    assert!(
        !app.run_command(&mut host, window, "tool.use.missing"),
        "a tool that isn't loaded stays unpicked"
    );
    assert_eq!(host.active_tool(), Some(FEED_ID));
    assert!(app.run_command(&mut host, window, POINTER), "draws again");
    assert_eq!(host.active_tool(), None, "the pointer drops the tool");
}

#[test]
fn the_chart_type_mark_follows_the_focused_chart_after_another_is_marked() {
    let folder = empty_folder("chart-type-resync");
    let (mut app, mut host) = app(&folder);
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let chart = app.focused_chart();
    assert!(chart.is_some());
    assert!(
        !super::chart_type_marked(&host, chart),
        "nothing marked before the first step"
    );
    app.sync_chart_type(&mut host);
    let candles = "chart.type.chart.candles";
    assert_eq!(host.command_state(None, candles), Some(true));
    assert!(
        super::chart_type_marked(&host, chart),
        "a marked chart isn't marked again at every step"
    );
    // As the shell's Set chart type call does for its own chart, which marks that one.
    host.set_command_chart(None);
    assert_eq!(host.command_state(None, candles), None);
    assert!(!super::chart_type_marked(&host, chart));
    assert!(
        super::chart_type_marked(&host, None),
        "no chart, nothing to mark"
    );
    app.sync_chart_type(&mut host);
    assert_eq!(
        host.command_state(None, candles),
        Some(true),
        "the focused chart's type is marked again"
    );
}

#[test]
fn the_shell_hides_toggle_tools_until_a_tool_plugin_loads() {
    let folder = empty_folder("toggle-tools-hidden");
    let (mut app, mut host) = app_with_shell(&folder);
    let shell = Some(bundled::SHELL_DEFAULT);
    // Availability's wire tags: 0 enabled, 1 disabled, 2 hidden.
    assert_eq!(
        host.command_availability(shell, "toggle-toolbar").tag(),
        2,
        "the shell reported it hidden through the host"
    );
    host.load_tool_plugin(&crate::test_support::tool_feed_wasm())
        .unwrap();
    app.rebuild_keymap(&mut host);
    assert_eq!(
        host.command_availability(shell, "toggle-toolbar").tag(),
        0,
        "a tool plugin brings it back"
    );
}

#[test]
fn the_last_prices_line_keeps_right_of_the_readout_on_a_log_scale_too() {
    use achart_view::{AxisScale, YRange};

    for scale in [AxisScale::Linear, AxisScale::Log] {
        let folder = empty_folder(&format!("price-line-{scale:?}"));
        let (mut app, mut host, _) = crate::test_support::full_app(&folder);
        host.step(minutes(1)).unwrap();
        let last = {
            let bars = host.graph().output(sample(&host).output(0)).unwrap();
            let ColumnValues::F64(closes) = &bars.column("close").unwrap().values else {
                panic!("prices are numbers");
            };
            *closes.last().unwrap()
        };
        // The last price is in the middle of the axis, and then beside the readout at its top.
        let mut starts = Vec::new();
        for (low, high) in [(0.9, 1.1), (0.5, 1.05)] {
            let mut chart = workspace::new_chart();
            let axis = chart.panes.panes()[0].axes[0];
            chart
                .panes
                .set_axis(achart_view::YAxis {
                    y: YRange::Fixed(achart_view::Span::new(last * low, last * high)),
                    scale,
                    // Without them, the price reaches the readout.
                    margins: achart_view::AxisMargins::default(),
                    ..axis
                })
                .unwrap();
            let new = NewChart {
                view: ChartView::new(),
                chart,
                symbol: String::new(),
                timeframe: String::new(),
            };
            let (window, chart) = app.windows.open(&mut host, new).unwrap();
            app.attach_candles(&mut host, window, chart, None);
            let size = LogicalSize::new(1200, 800);
            app.draw(&mut host, window, size).unwrap();
            let drawn = app.draw(&mut host, window, size).unwrap();
            starts.push(price_line_start(&drawn).unwrap());
        }
        let [free, beside] = starts[..] else {
            panic!("two charts");
        };
        assert!(beside > free + 100.0, "{scale:?}: {free}, {beside}");
    }
}

/// Where the dashed line of the last price starts.
fn price_line_start(commands: &[Command]) -> Option<f32> {
    commands.iter().find_map(|command| match command {
        Command::Clip {
            commands, offset, ..
        } => price_line_start(commands).map(|x| x + offset.x),
        Command::Segments { stroke, segments } => {
            let is_price = matches!(
                stroke.color,
                Paint::Token(
                    ColorToken::LastPrice | ColorToken::LastPriceUp | ColorToken::LastPriceDown
                )
            );
            let [[from, _]] = segments.as_slice() else {
                return None;
            };
            is_price.then_some(from.x)
        }
        Command::Text { .. }
        | Command::FillRects { .. }
        | Command::FillTriangles { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. }
        | Command::Shadow { .. } => None,
    })
}

/// A window too small for a chart shows none, as one that a panel fills does, and has no chart for the
/// keyboard then.
#[test]
fn a_window_that_shows_no_chart_does_nothing_with_a_key_or_a_command_for_one() {
    let folder = empty_folder("app-no-chart-shown");
    let (mut app, mut host, window) = crate::test_support::full_app(&folder);
    let (small, large) = (LogicalSize::new(40, 30), LogicalSize::new(1400, 800));
    let focus = |app: &AChart| app.windows.window(window).unwrap().focus();
    let _drawn = app.draw(&mut host, window, large).unwrap();
    let chart = focus(&app).expect("the chart of a new workspace");
    let _drawn = app.draw(&mut host, window, small).unwrap();
    assert_eq!(focus(&app), None);

    let before = host.graph().revision();
    let line = format!("{CHART_TYPE_COMMAND}{}", bundled::LINE);
    assert!(!app.run_command(&mut host, window, &line));
    for command in [
        OPEN,
        crate::indicators::REMOVE,
        super::PALETTE,
        super::SETTINGS_CMD,
    ] {
        let _redraw = app.run_command(&mut host, window, command);
        let _drawn = app.draw(&mut host, window, small).unwrap();
        for pressed in [NamedKey::Delete, NamedKey::Enter, NamedKey::Escape] {
            let press = crate::test_support::named_key_press(pressed);
            let _handled = app.input(&mut host, window, &press, small).unwrap();
        }
        app.close_palette(&mut host);
        app.settings = None;
    }
    assert!(app.picker.is_none(), "no chart to open a symbol on");
    assert_eq!(host.graph().revision(), before, "nothing changed");

    let _drawn = app.draw(&mut host, window, large).unwrap();
    assert_eq!(focus(&app), Some(chart), "it is back with the chart");
    assert!(app.run_command(&mut host, window, &line));
}

type Act = fn(&mut AChart, &mut Host);

/// What of the app's can lie over a window, and how it opens and closes.
const LAYERS: [(&str, Act, Act); 6] = [
    (
        "the search",
        |app, host| {
            let window = app.windows.keys()[0];
            assert!(app.run_command(host, window, super::PALETTE));
        },
        |app, host| app.close_palette(host),
    ),
    (
        "Settings",
        |app, host| {
            let window = app.windows.keys()[0];
            assert!(app.run_command(host, window, super::SETTINGS_CMD));
        },
        |app, _| app.settings = None,
    ),
    (
        "the source picker",
        |app, host| assert!(app.open_picker(host)),
        |app, host| app.close_picker(host),
    ),
    (
        "the plugin manager",
        |app, host| assert!(app.open_trust_manager(host)),
        |app, _| app.trust.shown = None,
    ),
    (
        "the first start",
        |app, _| app.trust.open_setup("mark.toml".into(), None),
        |app, _| app.trust.shown = None,
    ),
    (
        "a message",
        |app, _| crate::dialogs::message(&mut app.dialogs, "Something went wrong"),
        |app, _| app.dialogs = achart_desktop::Dialogs::new(),
    ),
];

/// Each layer takes the pointer from the chart, which would otherwise stay marked and keep its
/// crosshair, also once the layer is gone.
#[test]
fn the_pointer_leaves_the_chart_when_something_of_the_apps_opens_over_it() {
    let folder = empty_folder("app-pointer-leaves");
    let (mut app, mut host, window) = crate::test_support::full_app(&folder);
    let size = LogicalSize::new(1400, 800);
    let draw = |app: &mut AChart, host: &mut Host| app.draw(host, window, size).unwrap();
    let point = Point::new(600.0, 400.0);
    let over_the_chart = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point,
        modifiers: Modifiers::default(),
    });
    // There is no crosshair without bars.
    for minute in 0..3 {
        let sample = sample(&host);
        host.graph_mut().wake(sample);
        host.step(minutes(minute)).unwrap();
    }
    for (layer, open, close) in LAYERS {
        // As the chart is after it without the pointer. The layer itself can change the bar's icons.
        open(&mut app, &mut host);
        let _covered = draw(&mut app, &mut host);
        close(&mut app, &mut host);
        let alone = draw(&mut app, &mut host);
        app.input(&mut host, window, &over_the_chart, size).unwrap();
        assert_ne!(draw(&mut app, &mut host), alone, "a crosshair");
        open(&mut app, &mut host);
        let _covered = draw(&mut app, &mut host);
        // The pointer goes on over the layer.
        app.input(&mut host, window, &over_the_chart, size).unwrap();
        let _covered = draw(&mut app, &mut host);
        close(&mut app, &mut host);
        assert_eq!(draw(&mut app, &mut host), alone, "{layer}");
        // The next move is the chart's again.
        app.input(&mut host, window, &over_the_chart, size).unwrap();
        assert_ne!(draw(&mut app, &mut host), alone);
        let left = app.windows.leave_pointer(&mut host, window, size);
        left.unwrap();
    }
}

/// A shell plugin of the user's own that was built with an earlier engine can't read what this one
/// sends. The user keeps the charts, reads which plugin it is, and can go back to the app's shell.
#[test]
fn a_shell_from_an_earlier_engine_leaves_a_plain_window_that_names_it() {
    let folder = empty_folder("app-old-shell");
    let (mut app, mut host) = app_with_shell(&folder);
    let old = achart_host_wasmtime::build_plugin!("achart-test-plugin-shell").unwrap();
    host.load_plugin(&old, &[]).unwrap();
    let window = app.windows.keys()[0];
    let size = LogicalSize::new(1200, 800);
    let mut texts_with = |shell: &str| {
        super::save_shell_choice(&mut host, &ShellChoice::Plugin(shell.into()));
        crate::shell::start(&mut host, &app.theme, &app.keymap);
        assert_eq!(host.shell(), Some(shell));
        // The first View finds out, and the next draw has no shell.
        let _first = app.draw(&mut host, window, size).unwrap();
        let drawn = app.draw(&mut host, window, size).unwrap();
        let has = |text| crate::test_support::find_text_origin(&drawn, text).is_some();
        // The legend of the chart's candles, the notice, and the bar of the app's own shell.
        [has("O \u{2014}"), has("test.shell crashed"), has("Layout")]
    };
    assert_eq!(texts_with("test.shell"), [true, true, false]);
    assert_eq!(texts_with(bundled::SHELL_DEFAULT), [true, false, true]);
}
