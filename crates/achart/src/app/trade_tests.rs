//! Tests of Trade mode with the real shell, host and undo history, on [`ticket_wasm`]'s panel.

use std::path::Path;

use achart_core::Timestamp;
use achart_desktop::{Host, LogicalSize, MultiWindowApp as _, QuotesStatus, WindowKey};

use super::tests::{app_with_shell, open_other, press, primary_key};
use super::{AChart, SHOW_WATCHLIST};
use crate::bundled::{SHELL_DEFAULT, WATCHLIST};
use crate::test_support::{
    CATALOG_ID, TICKET_ID, catalog_wasm, empty_folder, find_text_origin, load_watchlist,
    ticket_wasm,
};
use crate::watchlist::tests::entry;

const SIZE: LogicalSize<u32> = LogicalSize::new(1000, 700);
const MODE: &str = "toggle-trade";
const TICKET: &str = "toggle-ticket";

/// An app on a new workspace that shows the watchlist, with the ticket's plugin loaded.
fn started(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app_with_shell(folder);
    load_watchlist(&mut host);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    host.load_plugin(&ticket_wasm(), &[]).unwrap();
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
    assert_eq!(panels(&app, &host, window), [WATCHLIST, TICKET_ID]);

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
