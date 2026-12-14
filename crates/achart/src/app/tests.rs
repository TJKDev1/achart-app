use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_core::{HostEdit, NodeId, Timestamp};
use achart_desktop::{
    Appearance, CommandRef, Host, Keymap, ModeSetting, MultiWindowApp, NewChart, Owner,
    PhysicalSize, ThemeFiles, WORKSPACE_FILE, WindowKey, Windows,
};
use achart_draw::Command;
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
};
use achart_draw::theme::{Mode, Theme};

use super::{AChart, AUTOSAVE_EVERY, Failures, OPEN, PLUGINS, Saver};
use crate::notice::Notices;
use crate::test_support::{CATALOG_ID, bars, catalog_wasm, feed_wasm};
use crate::test_support::{empty_folder, host_with_sample};
use crate::trust::{Shown, Trust};
use crate::{bundled, charts, installed, workspace};

/// The app on a new workspace in `folder`, as `main` starts it, with its host.
fn app(folder: &Path) -> (AChart, Host) {
    let mut host = host_with_sample(folder);
    let preferences = achart_desktop::Preferences::empty(folder.join("preferences.toml"));
    let started = workspace::open(&mut host, &preferences, folder).unwrap();
    let mut windows = Windows::new(host.bus());
    let bars = bars();
    charts::open_window(&mut host, &mut windows, &bars, started.source).unwrap();
    let app = AChart {
        bars,
        windows,
        appearance: Appearance::default(),
        theme_files: ThemeFiles::beside(preferences.path(), Some(folder)),
        system_mode: Mode::Dark,
        theme: Theme::new(Mode::Dark),
        theme_problems: Vec::new(),
        saver: Saver::unsaved(folder.to_path_buf()),
        close_save_failed: false,
        failures: Failures::default(),
        trust: Trust::new(installed::folder_in(folder), bundled::table()),
        keymap: Keymap::default(),
        preferences,
        picker: None,
        notices: Notices::default(),
    };
    (app, host)
}

/// The node of the sample source.
fn sample(host: &Host) -> NodeId {
    workspace::sample_node(host).unwrap()
}

/// Opens another window of a chart with no series.
fn open_other(app: &mut AChart, host: &mut Host) -> WindowKey {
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
fn pan(app: &mut AChart, host: &Host, window: WindowKey) {
    let size = PhysicalSize::new(800, 600);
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
        app.windows
            .input(host.graph(), window, &input, size)
            .unwrap();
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
    workspace::add_sample(&mut host, &achart_desktop::Preferences::empty("unused")).unwrap();
    assert!(!autosave(&mut host, minutes(12)), "changed, but not due");
    assert!(autosave(&mut host, minutes(15)), "due, and changed");
    assert_eq!(AUTOSAVE_EVERY, minutes(5).0, "five minutes apart");
}

#[test]
fn steps_dont_count_as_changes() {
    let folder = empty_folder("steps");
    let (mut app, mut host) = app(&folder);
    app.saver.save(&mut host, &app.windows).unwrap();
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
    app.saver.save(&mut host, &app.windows).unwrap();
    app.before_step(&mut host, minutes(0)).unwrap();
    let window = app.windows.keys()[0];
    pan(&mut app, &host, window);
    assert!(
        app.saver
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
        .restore(reopened.graph(), &opened.windows, |_, _, _| {
            ChartView::new()
        })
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
fn a_failed_save_at_close_keeps_the_window_until_a_second_close() {
    let folder = empty_folder("close-fails");
    let (mut app, mut host) = app(&folder);
    // A file where the workspace's folder should be, so the save can't write into it.
    let blocked = folder.join("blocked");
    fs::write(&blocked, b"").unwrap();
    app.saver = Saver::unsaved(blocked);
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
    app.saver = Saver::unsaved(blocked.clone());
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
    pan(&mut app, &host, window);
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
    app.saver = Saver::unsaved(blocked);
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

/// Control+Shift+X going down, as a US layout reports it.
fn control_shift_x() -> KeyEvent {
    KeyEvent {
        key: Key::Character("X".into()),
        unmodified: Key::Character("x".into()),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            shift: true,
            control: true,
            ..Modifiers::default()
        },
    }
}

#[test]
fn control_shift_x_runs_the_plugins_command() {
    let folder = empty_folder("keymap");
    let (mut app, host) = app(&folder);
    app.rebuild_keymap(&host);
    assert_eq!(
        app.keymap.command_for(&control_shift_x()),
        Some(&CommandRef {
            owner: Owner::App,
            command: PLUGINS.into(),
        }),
        "bound by the app"
    );
}

#[test]
fn the_key_opens_the_manager_and_a_trust_screen_eats_keys() {
    let folder = empty_folder("trust-keys");
    let (mut app, mut host) = app(&folder);
    app.rebuild_keymap(&host);
    let window = app.windows.keys()[0];
    let size = PhysicalSize::new(800, 600);
    let file = folder.join("feed.wasm");
    fs::write(&file, feed_wasm()).unwrap();
    app.trust.start_install(&file).unwrap();
    app.input(&mut host, window, &Input::Key(control_shift_x()), size)
        .unwrap();
    assert!(
        matches!(app.trust.shown, Some(Shown::Install { .. })),
        "the prompt took the key, so the manager didn't open"
    );
    app.trust.shown = None;
    assert!(
        app.input(&mut host, window, &Input::Key(control_shift_x()), size)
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

/// Control+O going down.
fn control_o() -> KeyEvent {
    KeyEvent {
        key: Key::Character("o".into()),
        unmodified: Key::Character("o".into()),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            control: true,
            ..Modifiers::default()
        },
    }
}

/// The app with the catalog test plugin loaded too.
fn app_with_catalog(folder: &Path) -> (AChart, Host) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    app.rebuild_keymap(&host);
    (app, host)
}

/// Whether the window draws the text `text`.
fn draws_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    let size = PhysicalSize::new(800, 600);
    app.draw(host, window, size)
        .unwrap()
        .iter()
        .any(|command| matches!(command, Command::Text { content, .. } if content == text))
}

#[test]
fn control_o_runs_the_open_command() {
    let folder = empty_folder("open-key");
    let (app, _host) = app_with_catalog(&folder);
    assert_eq!(
        app.keymap.command_for(&control_o()),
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
    let size = PhysicalSize::new(800, 600);
    assert!(
        app.input(&mut host, window, &Input::Key(control_o()), size)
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
    app.input(&mut host, window, &Input::Key(control_o()), size)
        .unwrap();
    let escape = key(Key::Named(NamedKey::Escape));
    assert!(app.input(&mut host, window, &escape, size).unwrap());
    assert!(app.picker.is_none());
    assert_eq!(host.open_catalogs().count(), 0);
}

#[test]
fn the_picker_takes_only_its_windows_input() {
    let folder = empty_folder("picker-windows");
    let (mut app, mut host) = app_with_catalog(&folder);
    let first = app.windows.keys()[0];
    let second = open_other(&mut app, &mut host);
    app.focused(second, true);
    let size = PhysicalSize::new(800, 600);
    app.input(&mut host, second, &Input::Key(control_o()), size)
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
    let size = PhysicalSize::new(800, 600);
    app.input(&mut host, first, &Input::Key(control_o()), size)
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
    let size = PhysicalSize::new(800, 600);
    app.input(&mut host, window, &Input::Key(control_o()), size)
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
    let size = PhysicalSize::new(800, 600);
    app.input(&mut host, window, &Input::Key(control_o()), size)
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
