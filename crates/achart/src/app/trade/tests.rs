//! Tests of Trade mode with the real shell, host and undo history, on panels with nothing in them.

use std::path::Path;

use achart_core::{Setting, Settings, Timestamp};
use achart_desktop::{
    CommandRef, Host, LayerTarget, LogicalSize, MultiWindowApp as _, QuotesStatus, TargetScope,
    Variant, WindowKey, chord_from_text,
};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, Modifiers, TextEvent};
use achart_host::{Commands, SettingsCodec as _};

use super::{OPEN_TRADE, open_command};
use crate::app::tests::{app_with_shell, open_other, press, primary_key};
use crate::app::{AChart, PALETTE, SHOW_WATCHLIST};
use crate::bundled::{SHELL_DEFAULT, WATCHLIST};
use crate::test_support::{
    CATALOG_ID, POSITIONS_ID, TICKET_ID, catalog_wasm, empty_folder, find_text_origin,
    load_watchlist, positions_wasm, ticket_wasm, ticket_with_a_setting_wasm,
};
use crate::watchlist::tests::entry;

const SIZE: LogicalSize<u32> = LogicalSize::new(1000, 700);
const MODE: &str = "toggle-trade";
const TICKET: &str = "toggle-ticket";

/// An app on a new workspace that shows the watchlist, with the panels for trading loaded.
fn started(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app_with_shell(folder);
    load_watchlist(&mut host);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    host.load_plugin(&ticket_wasm(), &[]).unwrap();
    host.load_plugin(&positions_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    app.run_command(&mut host, window, SHOW_WATCHLIST);
    assert!(near(dock_width(&mut app, &mut host, window), 232.0));
    (app, host, window)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// How wide the dock is at the design's 13 px text, where these tests have 12 px. Its heading starts
/// 13 px in from its edge, and it is wider with the ticket.
fn dock_width(app: &mut AChart, host: &mut Host, window: WindowKey) -> f32 {
    let drawn = app.draw(host, window, SIZE).unwrap();
    let title = find_text_origin(&drawn, "Watchlist").expect("the dock's heading");
    (1000.0 - title.x + 13.0) * 13.0 / 12.0
}

fn run(app: &mut AChart, host: &mut Host, window: WindowKey, command: &str) {
    assert!(app.windows.shell_command(host, window, command));
    app.handle_shell_effects(host);
}

/// The plugins of the panels open in `window`, on show or not.
fn panels(app: &AChart, host: &Host, window: WindowKey) -> Vec<String> {
    let open = app.windows.window(window).unwrap().panels();
    let plugin = |&node| host.graph().description(node).unwrap().kind.clone();
    open.iter().map(plugin).collect()
}

#[test]
fn trade_is_one_step_that_undo_takes_back_to_ta() {
    let (mut app, mut host, window) = started(&empty_folder("trade-undo"));
    run(&mut app, &mut host, window, MODE);
    assert!(near(dock_width(&mut app, &mut host, window), 288.0));
    assert_eq!(
        panels(&app, &host, window),
        [WATCHLIST, TICKET_ID, POSITIONS_ID]
    );

    // Neither the mode nor closing the ticket is a step.
    let revision = host.graph().revision();
    for (command, width) in [
        (TICKET, 232.0),
        (TICKET, 288.0),
        (MODE, 232.0),
        (MODE, 288.0),
    ] {
        run(&mut app, &mut host, window, command);
        assert!(near(dock_width(&mut app, &mut host, window), width));
    }
    assert_eq!(host.graph().revision(), revision);

    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(near(dock_width(&mut app, &mut host, window), 232.0));
    assert_eq!(panels(&app, &host, window), [WATCHLIST]);
    press(&mut app, &mut host, window, &primary_key("z", true));
    assert!(near(dock_width(&mut app, &mut host, window), 288.0));
}

#[test]
fn the_ticket_has_the_keyboard_once_a_command_opens_it_and_gives_it_back() {
    let (mut app, mut host, window) = started(&empty_folder("trade-keyboard"));
    run(&mut app, &mut host, window, MODE);
    let has_keyboard = |app: &mut AChart, host: &mut Host| {
        app.draw(host, window, SIZE).unwrap();
        let focus = app.windows.window(window).unwrap().panel_focus();
        focus.is_some_and(|node| host.graph().description(node).unwrap().kind == TICKET_ID)
    };
    assert!(!has_keyboard(&mut app, &mut host), "the mode leaves it");
    for shows in [false, true, false] {
        run(&mut app, &mut host, window, TICKET);
        assert_eq!(has_keyboard(&mut app, &mut host), shows);
    }
}

#[test]
fn a_reopened_workspace_is_in_the_mode_it_was_left_in() {
    let folder = empty_folder("trade-reopen");
    let (mut app, mut host, window) = started(&folder);
    let version = |host: &mut Host| {
        assert!(host.save_shell_state());
        host.shell_state(SHELL_DEFAULT).unwrap()[4]
    };
    assert_eq!(version(&mut host), 1, "as before Trade mode");
    run(&mut app, &mut host, window, MODE);
    assert!(near(dock_width(&mut app, &mut host, window), 288.0));
    assert_eq!(version(&mut host), 2);
    // Starting the shell again gives it the state it saved.
    crate::shell::start(&mut host, &app.theme, &app.keymap);
    assert!(near(dock_width(&mut app, &mut host, window), 288.0));
}

#[test]
fn a_closed_window_leaves_no_trade_mode_in_what_is_saved() {
    let (mut app, mut host, window) = started(&empty_folder("trade-closed-window"));
    let other = open_other(&mut app, &mut host);
    app.draw(&mut host, other, SIZE).unwrap();
    run(&mut app, &mut host, other, MODE);
    app.draw(&mut host, other, SIZE).unwrap();
    let version = |host: &mut Host| {
        host.save_shell_state();
        host.shell_state(SHELL_DEFAULT).unwrap()[4]
    };
    assert_eq!(version(&mut host), 2);
    app.close_requested(&mut host, other).unwrap();
    app.before_step(&mut host, Timestamp(0)).unwrap();
    assert_eq!(version(&mut host), 1, "the open window is in TA");
    press(&mut app, &mut host, window, &primary_key("z", false));
    app.draw(&mut host, other, SIZE).unwrap();
    assert_eq!(version(&mut host), 2, "undone, it is there as it was");
}

#[test]
fn prices_come_in_beside_the_ticket_and_stop_with_the_dock_hidden() {
    let (mut app, mut host, window) = started(&empty_folder("trade-quotes"));
    crate::watchlist::add(&mut host, CATALOG_ID, &entry("SYM012")).unwrap();
    let mut now = 0;
    for (command, is_quoted) in [
        (MODE, true),
        ("toggle-panels", false),
        // Showing the ticket shows the dock, and closing it leaves the list there.
        (TICKET, true),
        (TICKET, true),
        (MODE, true),
    ] {
        run(&mut app, &mut host, window, command);
        app.draw(&mut host, window, SIZE).unwrap();
        now += 250_000_000;
        app.before_step(&mut host, Timestamp(now)).unwrap();
        host.step(Timestamp(now)).unwrap();
        app.delivered(&mut host).unwrap();
        let running = matches!(host.quotes_status(CATALOG_ID), QuotesStatus::Running(_));
        assert_eq!(running, is_quoted, "after {command}");
    }
}

#[test]
fn p_shows_and_hides_the_positions_unless_something_is_typed() {
    let (mut app, mut host, window) = started(&empty_folder("trade-key"));
    let p = Input::Key(KeyEvent {
        key: Key::Character("p".into()),
        unmodified: Key::Character("p".into()),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    });
    let focus = |app: &AChart, host: &Host| {
        let node = app.windows.window(window).unwrap().panel_focus()?;
        Some(host.graph().description(node).unwrap().kind.clone())
    };
    press_in(&mut app, &mut host, window, &p);
    assert_eq!(focus(&app, &host), None, "TA has no positions");

    run(&mut app, &mut host, window, MODE);
    app.draw(&mut host, window, SIZE).unwrap();
    // Hidden, shown with the keyboard, and hidden with the keyboard in it.
    for keyboard in [None, Some(POSITIONS_ID.to_owned()), None] {
        press_in(&mut app, &mut host, window, &p);
        assert_eq!(focus(&app, &host), keyboard);
    }
    app.run_command(&mut host, window, PALETTE);
    press_in(&mut app, &mut host, window, &p);
    assert_eq!(focus(&app, &host), None, "typed in the palette");
}

/// Presses `key` in `window` at the size of these tests, then draws.
fn press_in(app: &mut AChart, host: &mut Host, window: WindowKey, key: &Input) {
    app.input(host, window, key, SIZE).unwrap();
    app.draw(host, window, SIZE).unwrap();
}

#[test]
fn trade_opens_only_the_panels_a_window_has_not() {
    let (mut app, mut host, window) = started(&empty_folder("trade-missing"));
    run(&mut app, &mut host, window, "show-panel.panel.ticket");
    assert_eq!(panels(&app, &host, window), [WATCHLIST], "nothing opened");
    let settings = Settings::new().encode().unwrap();
    app.windows
        .open_panel(&mut host, window, POSITIONS_ID, settings)
        .unwrap();
    app.draw(&mut host, window, SIZE).unwrap();
    for _ in 0..2 {
        app.open_trade(&mut host, window);
    }
    assert_eq!(
        panels(&app, &host, window),
        [WATCHLIST, POSITIONS_ID, TICKET_ID]
    );
    assert_eq!(host.graph().undo_label(), Some("Trade mode"));
}

#[test]
fn without_the_plugins_the_shell_is_offered_no_command_and_p_does_nothing() {
    let (mut app, mut host) = app_with_shell(&empty_folder("trade-none"));
    assert!(open_command(&host).is_none());
    let window = app.windows.keys()[0];
    app.draw(&mut host, window, SIZE).unwrap();
    let before = host.graph().revision();
    assert!(!app.open_trade(&mut host, WindowKey(99)), "a closed window");
    app.open_trade(&mut host, window);
    assert_eq!(host.graph().revision(), before);
    host.load_plugin(&positions_wasm(), &[]).unwrap();
    assert!(open_command(&host).is_some());
}

#[test]
fn a_ticket_has_the_users_defaults_alone_and_with_the_positions() {
    let count = |with_positions: bool| {
        let (mut app, mut host) = app_with_shell(&empty_folder("trade-defaults"));
        host.load_plugin(&ticket_with_a_setting_wasm(), &[])
            .unwrap();
        if with_positions {
            host.load_plugin(&positions_wasm(), &[]).unwrap();
        }
        let mine = [("count", Some(Setting::Int(9)))];
        host.set_your_defaults(TICKET_ID, &Variant::All, &mine)
            .unwrap();
        app.rebuild_keymap(&mut host);
        let window = app.windows.keys()[0];
        app.draw(&mut host, window, SIZE).unwrap();
        run(&mut app, &mut host, window, MODE);
        let opened = panels(&app, &host, window);
        assert_eq!(opened.len(), if with_positions { 2 } else { 1 });
        assert_eq!(opened[0], TICKET_ID);
        let node = app.windows.window(window).unwrap().panels()[0];
        let settings = &host.graph().description(node).unwrap().settings;
        let own = Settings::decode(settings).unwrap();
        // What the workspace keeps, which the next panel of the plugin starts from.
        let workspace = LayerTarget {
            plugin: TICKET_ID.into(),
            scope: TargetScope::Defaults,
            variant: Variant::All,
        };
        let kept = host.settings_layer(&workspace).unwrap();
        press(&mut app, &mut host, window, &primary_key("z", false));
        assert!(panels(&app, &host, window).is_empty(), "one step");
        (own.get("count").cloned(), format!("{kept:?}"))
    };
    let alone = count(false);
    assert_eq!(alone.0, Some(Setting::Int(9)));
    assert!(alone.1.contains("count"), "{}", alone.1);
    assert_eq!(count(true), alone, "the same panel either way");
}

#[test]
fn only_the_shell_has_the_command_that_opens_the_panels() {
    let (mut app, mut host, window) = started(&empty_folder("trade-private"));
    let has = |commands: &Commands| commands.commands.iter().any(|one| one.id == OPEN_TRADE);
    assert!(has(&crate::app::shell_commands(&host)));
    assert!(!has(&crate::app::user_commands(&host)));

    // Bound by hand in the preferences, it still isn't one the keymap knows.
    let mut keys = host.preferences().unwrap().keys().clone();
    let open = CommandRef {
        owner: achart_desktop::Owner::App,
        command: OPEN_TRADE.into(),
    };
    keys.set(chord_from_text("primary+j").unwrap(), Some(open));
    let preferences = crate::preferences::of_mut(&mut host).unwrap();
    preferences.set_keys(keys).unwrap();
    app.rebuild_keymap(&mut host);
    let Input::Key(key) = primary_key("j", false) else {
        panic!("a key");
    };
    assert_eq!(app.keymap.command_for(&key), None);

    app.run_command(&mut host, window, PALETTE);
    app.text(&mut host, window, TextEvent::Commit("Trade mode".into()))
        .unwrap();
    let rows = app.palette.layer.palette().rows().iter();
    let titled = rows.filter(|row| row.title == "Trade mode").count();
    assert_eq!(titled, 1, "the shell's own");
}
