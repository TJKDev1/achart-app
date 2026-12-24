mod page;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use achart_chart::ChartView;
use achart_core::{
    ChartId, Drawing, DrawingPlacement, NodeId, Owner, Placement, Series, Setting, Settings,
    Timestamp, WindowId,
};
use achart_desktop::{
    BundledState, Host, LogicalSize, ManagerRequest, MultiWindowApp, NewChart, PaletteEffect,
    ShellChoice, ShellEffect, WindowKey,
};
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::catalog::{Entry, EntryKind};
use achart_host::palette::PanePlace;
use achart_host::settings_schema::ToSchema;
use achart_host::{Clipboard, LogLevel, MemoryClipboard};
use achart_view::{Beside, Direction, LinkGroup, Place};

use crate::app::tests::{press, primary_key};
use crate::app::{AChart, PALETTE_ADD, PLUGINS, REDO, UNDO, installed_commands};
use crate::bundled::{
    self, CANDLES, KRAKEN_SOURCE, LINE, MOVING_AVERAGE, SAMPLE_SOURCE, SHELL_DEFAULT, TRENDLINE,
    is_loaded,
};
use crate::charts::Picked;
use crate::removal::rows::Usage;
use crate::removal::{self, PRICES_COMMAND, REMOVED_COMMAND};
use crate::settings_ui::{Action, Change, EditTarget};
use crate::test_support::{
    CATALOG_ID, PROVIDER_ID, USER_ID, add_kraken, add_plugin_node, app_without, catalog_wasm,
    empty_folder, full_app, named_key_press, provider_wasm, slow_presses, user_wasm,
};
use crate::trust::ManagerClock;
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

/// Clicks `label` on the manager's row that shows `name`, and returns where.
fn click_in_row(
    app: &mut AChart,
    host: &mut Host,
    window: WindowKey,
    name: &str,
    label: &str,
) -> Point {
    let found = texts(app, host, window);
    // The manager draws last, over the window.
    let (_, row) = found.iter().rfind(|(text, _)| text == name).unwrap();
    let (_, at) = found
        .iter()
        .rfind(|(text, at)| text == label && (at.y - row.y).abs() < 6.0)
        .unwrap_or_else(|| panic!("no {label} beside {name}: {found:?}"));
    click(app, host, window, *at);
    *at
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
fn a_plugins_page_shows_its_log_and_follows_it() {
    let folder = empty_folder("manager-log");
    let (mut app, mut host, window) = full_app(&folder);
    assert!(app.run_command(&mut host, window, PLUGINS));
    let found = texts(&mut app, &mut host, window);
    let (_, name) = found.iter().rfind(|(text, _)| text == "Sample").unwrap();
    click(&mut app, &mut host, window, *name);
    // The host calls it after each input and each step.
    assert!(app.delivered(&mut host).unwrap(), "the page has a log");
    assert!(draws(&mut app, &mut host, window, "Nothing logged"));
    assert!(!app.delivered(&mut host).unwrap(), "nothing new");

    let log = host.logs().written_by(SAMPLE_SOURCE);
    log.write(LogLevel::Warn, "Lost a bar");
    assert!(app.delivered(&mut host).unwrap(), "a line more");
    assert!(draws(&mut app, &mut host, window, "Lost a bar"));

    app.trust.shown = None;
    log.write(LogLevel::Warn, "Lost another");
    assert!(!app.delivered(&mut host).unwrap(), "no page to show it");
}

/// A clipboard that can't be written, as without a display server.
struct Unreachable;

impl Clipboard for Unreachable {
    fn read_text(&mut self) -> Result<Option<String>, String> {
        Err("no display server".into())
    }

    fn write_text(&mut self, _text: &str) -> Result<(), String> {
        Err("no display server".into())
    }
}

/// The app with the page of the sample source open in the manager, whose log has one line.
fn app_with_a_log(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host, window) = full_app(folder);
    assert!(app.run_command(&mut host, window, PLUGINS));
    let found = texts(&mut app, &mut host, window);
    let (_, name) = found.iter().rfind(|(text, _)| text == "Sample").unwrap();
    click(&mut app, &mut host, window, *name);
    let log = host.logs().written_by(SAMPLE_SOURCE);
    log.write(LogLevel::Warn, "Lost a bar");
    assert!(app.delivered(&mut host).unwrap());
    (app, host, window)
}

fn click_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) {
    let found = texts(app, host, window);
    let (_, at) = found.iter().rfind(|(content, _)| content == text).unwrap();
    click(app, host, window, *at);
}

#[test]
fn a_plugins_log_goes_to_the_clipboard() {
    let folder = empty_folder("manager-copy");
    let (mut app, mut host, window) = app_with_a_log(&folder);
    let clipboard = Rc::new(RefCell::new(MemoryClipboard::default()));
    host.set_clipboard(Rc::<RefCell<MemoryClipboard>>::clone(&clipboard));
    click_text(&mut app, &mut host, window, "Copy");
    let copied = clipboard.borrow().text.clone().unwrap();
    assert!(copied.contains("Lost a bar"), "{copied}");
    assert!(draws(&mut app, &mut host, window, "Copied"));
    assert!(!draws(&mut app, &mut host, window, "Copy failed"));
}

#[test]
fn a_copy_that_fails_says_so_over_the_manager() {
    let folder = empty_folder("manager-copy-fails");
    let (mut app, mut host, window) = app_with_a_log(&folder);
    host.set_clipboard(Rc::new(RefCell::new(Unreachable)));
    // A toast from before stays under the manager.
    app.toasts
        .edited(window, "Edited", app.content_revision(&host));
    let last = |app: &mut AChart, host: &mut Host| texts(app, host, window).pop().unwrap().0;
    assert_ne!(last(&mut app, &mut host), "Undo");

    click_text(&mut app, &mut host, window, "Copy");
    assert_eq!(last(&mut app, &mut host), "Copy failed", "drawn last");
    assert!(!draws(&mut app, &mut host, window, "Copied"));
    assert!(app.trust.is_open(), "the page stays");
    assert!(!app.trust.take_copy_failed(), "said once");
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
fn a_double_click_on_remove_does_not_answer_what_it_asks() {
    let folder = empty_folder("remove-double-click");
    let (mut app, mut host, window) = full_app(&folder);
    app.trust.clock = ManagerClock::at(|| 0);
    app.run_command(&mut host, window, PLUGINS);
    let at = click_in_row(&mut app, &mut host, window, "Sample", "Remove");
    click(&mut app, &mut host, window, at);
    assert!(!is_removed(&host, SAMPLE_SOURCE));
    assert!(draws(&mut app, &mut host, window, "1 chart goes empty"));
}

#[test]
fn a_second_press_at_once_on_the_questions_own_remove_answers_it() {
    let folder = empty_folder("remove-answer");
    let (mut app, mut host, window) = full_app(&folder);
    app.trust.clock = ManagerClock::at(|| 0);
    app.run_command(&mut host, window, PLUGINS);
    let asked = click_in_row(&mut app, &mut host, window, "Sample", "Remove");
    let answered = click_in_row(&mut app, &mut host, window, "Sample", "Remove");
    assert_ne!(asked, answered, "the question has a button of its own");
    assert!(is_removed(&host, SAMPLE_SOURCE));
}

#[test]
fn a_second_enter_at_once_does_not_answer_what_the_first_one_asks() {
    for (clock, goes) in [(ManagerClock::at(|| 0), false), (slow_presses(), true)] {
        let folder = empty_folder(&format!("remove-double-enter-{goes}"));
        let (mut app, mut host, window) = full_app(&folder);
        app.trust.clock = clock;
        app.run_command(&mut host, window, PLUGINS);
        // The name of the first row, then its Remove.
        for key in [NamedKey::ArrowDown, NamedKey::Tab, NamedKey::Enter] {
            press(&mut app, &mut host, window, &named_key_press(key));
        }
        assert!(draws(&mut app, &mut host, window, "1 chart goes empty"));
        press(
            &mut app,
            &mut host,
            window,
            &named_key_press(NamedKey::Enter),
        );
        assert_eq!(is_removed(&host, SAMPLE_SOURCE), goes);
    }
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
    assert_eq!(charts::sources(host.graph()), []);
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
    let unowned = add_kraken(&mut host);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.close_requested(&mut host, other).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(!is_live(&host, kraken), "its feed stays closed");
    assert!(host.unbuilt_nodes().is_empty(), "and no save keeps it");
    assert!(!is_live(&host, unowned), "nor one that no chart shows");
}

#[test]
fn a_closed_charts_average_doesnt_come_back() {
    let folder = empty_folder("restore-closed-average");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let average = add_average(&mut host, chart_in(&app, other));
    remove(&mut app, &mut host, window, MOVING_AVERAGE);
    app.close_requested(&mut host, other).unwrap();
    restore(&mut app, &mut host, window, MOVING_AVERAGE);
    assert!(!is_live(&host, average));
    assert!(is_live(&host, sample), "the shared sample stays");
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

/// The test catalog's symbol `symbol`, picked for `chart` of `window`.
fn picked((window, chart): (WindowKey, ChartId), symbol: &str) -> Picked {
    Picked {
        plugin: CATALOG_ID.into(),
        entry: Entry {
            id: symbol.into(),
            title: symbol.into(),
            detail: String::new(),
            kind: EntryKind::Symbol(symbol.into()),
            settings: Settings::new().with("symbol", symbol),
            timeframes: Vec::new(),
        },
        timeframe: None,
        window,
        chart,
    }
}

/// Opens the test catalog's symbol `symbol` on the chart `at`, as the picker does.
fn pick(app: &mut AChart, host: &mut Host, at: (WindowKey, ChartId), symbol: &str) {
    assert!(app.open_picked(host, &picked(at, symbol)));
}

/// The node that feeds the average `node`, if one does.
fn feeds(host: &Host, node: NodeId) -> Option<NodeId> {
    let wires = host.graph().connections(node);
    let mut into = wires.iter().filter(|wire| wire.to.node == node);
    into.next().map(|wire| wire.from.node)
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
    let as_saved = started(&|host, chart| {
        add_average(host, chart);
    });
    assert!(as_saved, "an average on its chart's bars isn't a change");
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
    let settled = started(&|host, _| {
        add_kraken(host);
    });
    assert!(!settled, "a source no chart shows went");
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
    restore(&mut app, &mut host, window, CANDLES);

    let line = host.run_chart_type_command(chart, "chart.type.chart.line");
    assert!(line.unwrap().unwrap(), "now a line draws the price");
    let first = chart_in(&app, window);
    host.run_chart_type_command(first, "chart.type.chart.line");
    remove(&mut app, &mut host, window, LINE);
    assert!(!volume(&mut app, &mut host), "nor once Line is removed");
    assert!(
        !draws(&mut app, &mut host, other, "Line removed"),
        "it isn't required, so there's no mark"
    );
    // An undo can bring prices back or take them away between two removals.
    let lists = |host: &Host| {
        let commands = installed_commands(host).commands;
        let listed = commands.iter().any(|command| command.id == PRICES_COMMAND);
        assert_eq!(
            host.command_state(None, PRICES_COMMAND) == Some(true),
            listed
        );
        listed
    };
    app.before_step(&mut host, Timestamp(0)).unwrap();
    assert!(lists(&host));
    app.run_command(&mut host, window, UNDO);
    app.run_command(&mut host, window, UNDO);
    app.before_step(&mut host, Timestamp(1)).unwrap();
    assert!(!lists(&host), "both charts draw candles again");
    assert!(!volume(&mut app, &mut host));
}

/// Splits `chart` of `window` as the shell does, and returns the new chart.
fn split(app: &mut AChart, host: &mut Host, window: WindowKey, chart: ChartId) -> ChartId {
    let beside = Beside {
        next_to: chart,
        direction: Direction::LeftToRight,
        place: Place::After,
    };
    let empty = NewChart {
        view: ChartView::new(),
        chart: workspace::new_chart(),
        symbol: String::new(),
        timeframe: String::new(),
    };
    let new = app.windows.split(host, window, beside, empty).unwrap();
    app.apply_shell_effect(
        host,
        ShellEffect::ChartSplit {
            window,
            chart: new,
            from: chart,
        },
    );
    new
}

#[test]
fn a_split_while_the_source_is_removed_draws_it_once_its_back() {
    let folder = empty_folder("split-removed");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let kraken = draw_kraken(&app, &mut host, window, chart);
    host.set_chart_symbol(chart, "BTC/USD".into()).unwrap();
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let new = split(&mut app, &mut host, window, chart);
    let bars = |host: &Host| charts::bars_of(host.graph(), new);
    assert_eq!(bars(&host), charts::bars_of(host.graph(), chart));
    assert_eq!(bars(&host).unwrap().node, kraken, "never the sample");
    let found = texts(&mut app, &mut host, window);
    let said = found.iter().filter(|(text, _)| text == "Kraken removed");
    assert_eq!(said.count(), 2, "both charts say so");
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(is_live(&host, kraken));
    assert_eq!(bars(&host).unwrap().node, kraken);
    assert!(!draws(&mut app, &mut host, window, "Nothing to draw"));
}

#[test]
fn an_average_leaves_a_removed_source_of_another_chart_with_its_own() {
    let folder = empty_folder("shared-average-moved");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let kraken = draw_kraken(&app, &mut host, other, chart_in(&app, other));
    let chart = chart_in(&app, window);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(host.graph_mut(), &app.bars, chart, layout, kraken).unwrap();
    let average = add_average(&mut host, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let next = workspace::add_sample(&mut host).unwrap();
    move_to(&app, &mut host, window, next);
    assert!(is_fed(&mut host, chart, average, 1));
}

#[test]
fn a_split_of_an_empty_chart_stays_empty() {
    let folder = empty_folder("split-empty");
    let (mut app, mut host, window) = full_app(&folder);
    let empty = charts::open_window(&mut host, &mut app.windows, &app.bars, None).unwrap();
    let chart = chart_in(&app, empty);
    let new = split(&mut app, &mut host, empty, chart);
    assert_eq!(charts::bars_of(host.graph(), new), None);
    let sampled = chart_in(&app, window);
    let new = split(&mut app, &mut host, window, sampled);
    let bars = charts::bars_of(host.graph(), new);
    assert_eq!(bars, charts::bars_of(host.graph(), sampled));
}

#[test]
fn undo_and_redo_across_a_restore_make_no_edit() {
    let folder = empty_folder("restore-undo");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let chart = chart_in(&app, other);
    let kraken = draw_kraken(&app, &mut host, other, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.close_requested(&mut host, other).unwrap();
    assert!(
        is_removed(&host, KRAKEN_SOURCE),
        "loaded only for the close"
    );
    assert!(host.unbuilt_nodes().is_empty(), "the source closed with it");
    let first = chart_in(&app, window);
    host.set_chart_symbol(first, "LATER".into()).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(!is_live(&host, kraken));

    let symbol = |host: &Host| host.graph().chart(first).unwrap().symbol.clone();
    for _ in 0..2 {
        app.run_command(&mut host, window, UNDO);
        assert_eq!(symbol(&host), "SAMPLE", "the restore is no step");
        assert!(!is_live(&host, kraken), "the chart is still closed");
        app.run_command(&mut host, window, UNDO);
        assert_eq!(app.windows.keys().len(), 2, "one undo opens it again");
        assert_eq!(host.graph().owner(kraken), Some(Owner::Chart(chart)));

        app.run_command(&mut host, window, REDO);
        assert_eq!(app.windows.keys().len(), 1);
        assert!(!is_live(&host, kraken), "it closes with its chart");
        app.run_command(&mut host, window, REDO);
        assert_eq!(symbol(&host), "LATER");
        assert!(!host.graph().can_redo());
    }
}

#[test]
fn an_entry_opened_without_the_old_source_replaces_it_in_one_step() {
    // Whose source it is, and which plugins are back in which order.
    let orders = [
        vec![KRAKEN_SOURCE],
        vec![MOVING_AVERAGE],
        vec![KRAKEN_SOURCE, MOVING_AVERAGE],
        vec![MOVING_AVERAGE, KRAKEN_SOURCE],
    ];
    for (is_split, order) in [false, true].iter().flat_map(|split| {
        let with = |order| (*split, order);
        orders.iter().map(with)
    }) {
        let folder = empty_folder("pick-removed");
        let (mut app, mut host, window) = full_app(&folder);
        host.load_plugin(&catalog_wasm(), &[]).unwrap();
        let first = chart_in(&app, window);
        let kraken = draw_kraken(&app, &mut host, window, first);
        let chart = if is_split {
            split(&mut app, &mut host, window, first)
        } else {
            first
        };
        let average = add_average(&mut host, chart);
        assert_eq!(feeds(&host, average), Some(kraken));
        for id in order {
            remove(&mut app, &mut host, window, id);
        }
        pick(&mut app, &mut host, (window, chart), "SYM001");
        for id in order {
            assert!(is_removed(&host, id), "{id} loaded only for the edit");
        }
        assert_eq!(host.graph().undo_label(), Some("Symbol changed"));
        for id in order {
            restore(&mut app, &mut host, window, id);
        }
        let said = format!("split {is_split}, {order:?}");
        assert_eq!(host.graph().undo_label(), Some("Symbol changed"), "{said}");
        let drawn = |host: &Host| charts::bars_of(host.graph(), chart).unwrap().node;
        let picked = drawn(&host);
        for _ in 0..2 {
            assert_eq!(drawn(&host), picked, "{said}");
            assert_eq!(feeds(&host, average), Some(picked), "{said}");
            assert_eq!(is_live(&host, kraken), is_split, "{said}");
            app.run_command(&mut host, window, UNDO);
            assert_eq!(drawn(&host), kraken, "{said}");
            assert_eq!(feeds(&host, average), Some(kraken), "{said}");
            let owner = Some(Owner::Chart(first));
            assert_eq!(host.graph().owner(kraken), owner, "{said}");
            app.run_command(&mut host, window, REDO);
        }
    }
}

#[test]
fn a_plugin_loaded_for_an_edit_gets_no_permissions() {
    let folder = empty_folder("kept-ungranted");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    draw_kraken(&app, &mut host, window, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let granted = |host: &Host| host.grants(KRAKEN_SOURCE).map(|it| it.permissions().len());
    let during = app.with_kept(&mut host, &[chart], |_, host| granted(host));
    assert_eq!(during, Some(0));
    let other = app.with_kept(&mut host, &[ChartId(99)], |_, host| granted(host));
    assert_eq!(other, None, "another chart's edit doesn't load it");
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(granted(&host), Some(2));
}

#[test]
fn a_plugin_a_loaded_one_needs_isnt_loaded_for_an_edit() {
    let folder = empty_folder("kept-needed");
    let (mut app, mut host, window) = full_app(&folder);
    let modules = folder.join("modules");
    fs::create_dir(&modules).unwrap();
    fs::write(modules.join("test.provider.wasm"), provider_wasm()).unwrap();
    let table = vec![bundled::Bundled {
        id: PROVIDER_ID,
        grants: Vec::new(),
        required: false,
    }];
    let installs = crate::installed::folder_in(&folder);
    app.trust = Trust::new(installs, table).with_modules(modules);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    let chart = chart_in(&app, window);
    let node = add_plugin_node(&mut host, PROVIDER_ID);
    let owner = Some(Owner::Chart(chart));
    host.graph_mut().set_owner(node, owner).unwrap();
    remove(&mut app, &mut host, window, PROVIDER_ID);
    let loads = |app: &mut AChart, host: &mut Host| {
        app.with_kept(host, &[chart], |_, host| is_loaded(host, PROVIDER_ID))
    };
    assert!(loads(&mut app, &mut host));
    host.load_plugin(&user_wasm(), &[]).unwrap();
    assert!(!loads(&mut app, &mut host), "it couldn't be unloaded");
    assert!(is_removed(&host, PROVIDER_ID));
    restore(&mut app, &mut host, window, PROVIDER_ID);
    assert!(is_live(&host, node));
}

#[test]
fn plugins_loaded_for_an_edit_are_unloaded_in_reverse() {
    let folder = empty_folder("kept-reverse");
    let (mut app, mut host, window) = full_app(&folder);
    let modules = folder.join("modules");
    fs::create_dir(&modules).unwrap();
    let both = [(PROVIDER_ID, provider_wasm()), (USER_ID, user_wasm())];
    let mut table = Vec::new();
    for (id, wasm) in &both {
        fs::write(modules.join(format!("{id}.wasm")), wasm).unwrap();
        table.push(bundled::Bundled {
            id,
            grants: Vec::new(),
            required: false,
        });
    }
    let installs = crate::installed::folder_in(&folder);
    app.trust = Trust::new(installs, table).with_modules(modules);
    let chart = chart_in(&app, window);
    for (id, wasm) in &both {
        host.load_plugin(wasm, &[]).unwrap();
        let node = add_plugin_node(&mut host, id);
        let owner = Some(Owner::Chart(chart));
        host.graph_mut().set_owner(node, owner).unwrap();
    }
    for id in [USER_ID, PROVIDER_ID] {
        remove(&mut app, &mut host, window, id);
    }
    let ids = [PROVIDER_ID, USER_ID];
    let during = app.with_kept(&mut host, &[chart], |_, host| {
        ids.map(|id| is_loaded(host, id))
    });
    assert_eq!(during, [true, true]);
    assert_eq!(ids.map(|id| is_removed(&host, id)), [true, true]);
}

/// Closes `charts` of `window` one by one as the shell does, without asking the app first.
fn close_panes(app: &mut AChart, host: &mut Host, window: WindowKey, charts: &[ChartId]) {
    app.keep_closed(host, |app, host| {
        for &chart in charts {
            app.windows.close_chart(host, window, chart).unwrap();
        }
    });
}

#[test]
fn a_pane_the_shell_closes_settles_its_removed_source_in_that_step() {
    for is_drawn in [false, true] {
        let folder = empty_folder("close-pane");
        let (mut app, mut host, window) = full_app(&folder);
        let first = chart_in(&app, window);
        let sampled = split(&mut app, &mut host, window, first);
        let kraken = draw_kraken(&app, &mut host, window, first);
        let left = if is_drawn {
            split(&mut app, &mut host, window, first)
        } else {
            sampled
        };
        host.set_chart_symbol(sampled, "BEFORE".into()).unwrap();
        remove(&mut app, &mut host, window, KRAKEN_SOURCE);
        close_panes(&mut app, &mut host, window, &[first]);
        assert!(is_removed(&host, KRAKEN_SOURCE));
        assert!(host.graph().chart(first).is_none());
        assert_eq!(host.unbuilt_nodes().is_empty(), !is_drawn);
        host.set_chart_symbol(sampled, "AFTER".into()).unwrap();
        restore(&mut app, &mut host, window, KRAKEN_SOURCE);

        let symbol = |host: &Host| host.graph().chart(sampled).unwrap().symbol.clone();
        let owner = |host: &Host| host.graph().owner(kraken);
        let heir = is_drawn.then_some(Owner::Chart(left));
        for _ in 0..2 {
            assert_eq!(is_live(&host, kraken), is_drawn, "no feed nobody sees");
            assert_eq!(owner(&host), heir);
            app.run_command(&mut host, window, UNDO);
            assert_eq!(symbol(&host), "BEFORE", "the restore is no step");
            assert_eq!(is_live(&host, kraken), is_drawn);
            app.run_command(&mut host, window, UNDO);
            assert_eq!(symbol(&host), "BEFORE", "one step for the close");
            assert!(host.graph().chart(first).is_some());
            assert_eq!(owner(&host), Some(Owner::Chart(first)));
            app.run_command(&mut host, window, REDO);
            assert!(host.graph().chart(first).is_none());
            app.run_command(&mut host, window, REDO);
            assert_eq!(symbol(&host), "AFTER");
        }
    }
}

#[test]
fn each_close_the_shell_makes_stays_a_step() {
    let folder = empty_folder("close-panes");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let left = chart_in(&app, other);
    let second = split(&mut app, &mut host, other, left);
    let third = split(&mut app, &mut host, other, left);
    let sources = [second, third].map(|chart| draw_kraken(&app, &mut host, other, chart));
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    close_panes(&mut app, &mut host, other, &[second, third]);
    let has =
        |host: &Host, charts: [ChartId; 2]| charts.map(|chart| host.graph().chart(chart).is_some());
    assert_eq!(has(&host, [second, third]), [false, false]);
    assert!(host.unbuilt_nodes().is_empty());
    app.run_command(&mut host, window, UNDO);
    assert_eq!(has(&host, [second, third]), [false, true], "the last first");
    app.run_command(&mut host, window, UNDO);
    assert_eq!(has(&host, [second, third]), [true, true]);

    // A window goes with all its charts in one step.
    app.keep_closed(&mut host, |app, host| app.windows.close(host, other));
    assert_eq!(app.windows.keys(), [window]);
    assert!(host.unbuilt_nodes().is_empty());
    app.run_command(&mut host, window, UNDO);
    assert_eq!(app.windows.keys(), [window, other]);
    assert_eq!(has(&host, [second, third]), [true, true]);
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    for (source, chart) in sources.into_iter().zip([second, third]) {
        assert_eq!(host.graph().owner(source), Some(Owner::Chart(chart)));
    }
}

#[test]
fn a_close_among_other_edits_of_the_shell_stays_as_it_is() {
    for label in ["", "Labelled"] {
        let folder = empty_folder("close-and-edit");
        let (mut app, mut host, window) = full_app(&folder);
        let first = chart_in(&app, window);
        let left = split(&mut app, &mut host, window, first);
        let kraken = draw_kraken(&app, &mut host, window, first);
        remove(&mut app, &mut host, window, KRAKEN_SOURCE);
        app.keep_closed(&mut host, |app, host| {
            app.windows.close_chart(host, window, first).unwrap();
            host.graph_mut().begin_group_with_label(label);
            host.set_chart_symbol(left, "EDITED".into()).unwrap();
            host.graph_mut().end_group();
        });
        assert_eq!(host.graph().chart(left).unwrap().symbol, "EDITED");
        assert!(host.graph().chart(first).is_none());
        assert_eq!(host.unbuilt_nodes().len(), 1, "left for the restore");
        restore(&mut app, &mut host, window, KRAKEN_SOURCE);
        assert!(!is_live(&host, kraken));
        app.run_command(&mut host, window, UNDO);
        assert!(host.graph().chart(first).is_some(), "back to its chart");
        assert_ne!(host.graph().chart(left).unwrap().symbol, "EDITED");
        assert!(is_live(&host, kraken));
        app.run_command(&mut host, window, REDO);
        assert!(!is_live(&host, kraken));
        assert_eq!(host.graph().chart(left).unwrap().symbol, "EDITED");
    }
}

/// The app with a Kraken pane that the shell closed while Kraken was removed and its module
/// couldn't be read, then a later edit, and Kraken back. Returns the closed chart, the other one
/// and Kraken.
fn restored_after_a_lost_close(folder: &Path) -> (AChart, Host, WindowKey, [ChartId; 2], NodeId) {
    let (mut app, mut host, window) = full_app(folder);
    let first = chart_in(&app, window);
    let left = split(&mut app, &mut host, window, first);
    let kraken = draw_kraken(&app, &mut host, window, first);
    host.set_chart_symbol(left, "OLDER".into()).unwrap();
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let module = app.trust.modules().join("src.kraken.wasm");
    let wasm = fs::read(&module).unwrap();
    fs::remove_file(&module).unwrap();
    close_panes(&mut app, &mut host, window, &[first]);
    fs::write(&module, wasm).unwrap();
    host.set_chart_symbol(left, "LATER".into()).unwrap();
    (app, host, window, [first, left], kraken)
}

#[test]
fn an_undo_past_a_restore_goes_on_to_the_sources_chart() {
    let folder = empty_folder("undo-lost-close");
    let (mut app, mut host, window, [first, left], kraken) = restored_after_a_lost_close(&folder);
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    let symbol = |host: &Host| host.graph().chart(left).unwrap().symbol.clone();
    for _ in 0..2 {
        assert!(!is_live(&host, kraken));
        assert_eq!(symbol(&host), "LATER");
        app.run_command(&mut host, window, UNDO);
        assert!(is_live(&host, kraken));
        assert_eq!(charts::source_of(host.graph(), first), None);
        let drawn = charts::bars_of(host.graph(), first).unwrap();
        assert_eq!(drawn.node, kraken, "with the chart that draws it");
        assert_eq!(symbol(&host), "OLDER");
        // Giving it its owner is an edit, which would drop the redo.
        app.before_step(&mut host, Timestamp(0)).unwrap();
        assert!(draws(&mut app, &mut host, window, "Redo"));
        app.run_command(&mut host, window, REDO);
        assert!(host.graph().chart(first).is_none());
        assert!(!host.graph().can_redo(), "one redo makes it all again");
    }
    app.run_command(&mut host, window, UNDO);
    app.run_command(&mut host, window, UNDO);
    assert_ne!(symbol(&host), "OLDER", "an older step can be reached");
    assert!(is_live(&host, kraken));

    host.set_chart_symbol(left, "NEW".into()).unwrap();
    app.before_step(&mut host, Timestamp(1)).unwrap();
    let owner = Some(Owner::Chart(first));
    assert_eq!(host.graph().owner(kraken), owner);
    app.run_command(&mut host, window, UNDO);
    assert_ne!(symbol(&host), "NEW", "it goes with the user's step");
    app.run_command(&mut host, window, REDO);
    assert_eq!(symbol(&host), "NEW");
    assert_eq!(host.graph().owner(kraken), owner);
    close_panes(&mut app, &mut host, window, &[first]);
    assert!(!is_live(&host, kraken), "so it closes with its chart");
}

#[test]
fn a_chart_closed_before_its_source_has_an_owner_takes_it_along() {
    let folder = empty_folder("undo-then-close");
    let (mut app, mut host, window, [first, _], kraken) = restored_after_a_lost_close(&folder);
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    app.run_command(&mut host, window, UNDO);
    assert_eq!(host.graph().owner(kraken), None);
    close_panes(&mut app, &mut host, window, &[first]);
    app.before_step(&mut host, Timestamp(0)).unwrap();
    assert!(!is_live(&host, kraken));
    app.run_command(&mut host, window, UNDO);
    assert!(host.graph().chart(first).is_some());
    assert!(is_live(&host, kraken));
}

#[test]
fn an_undo_that_finds_no_chart_for_a_source_says_it_couldnt() {
    let folder = empty_folder("undo-trimmed");
    let (mut app, mut host, window, [_, left], kraken) = restored_after_a_lost_close(&folder);
    // The history holds only so many steps, and the close is too old.
    host.graph_mut().set_undo_limit(2);
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert!(app.run_command(&mut host, window, UNDO));
    assert!(draws(&mut app, &mut host, window, "Couldn't undo"));
    assert!(!is_live(&host, kraken));
    assert_eq!(host.graph().chart(left).unwrap().symbol, "LATER");
    assert!(!host.graph().can_redo(), "everything is as it was");
}

#[test]
fn a_plain_step_walks_alone_whatever_source_it_leaves() {
    let folder = empty_folder("undo-plain");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let owners = [Owner::Chart(chart), Owner::Window(WindowId(window.0))];
    for owner in owners {
        host.set_chart_symbol(chart, "BEFORE".into()).unwrap();
        host.graph_mut().begin_group();
        let kraken = add_kraken(&mut host);
        host.graph_mut().set_owner(kraken, Some(owner)).unwrap();
        host.graph_mut().end_group();
        host.set_chart_symbol(chart, "BETWEEN".into()).unwrap();
        host.graph_mut().remove(kraken);
        host.set_chart_symbol(chart, "AFTER".into()).unwrap();
        let symbol = |host: &Host| host.graph().chart(chart).unwrap().symbol.clone();
        app.run_command(&mut host, window, UNDO);
        assert_eq!(
            (symbol(&host), is_live(&host, kraken)),
            ("BETWEEN".into(), false)
        );
        app.run_command(&mut host, window, UNDO);
        assert_eq!(
            (symbol(&host), is_live(&host, kraken)),
            ("BETWEEN".into(), true)
        );
        assert_eq!(host.graph().owner(kraken), Some(owner));
        app.run_command(&mut host, window, UNDO);
        app.run_command(&mut host, window, UNDO);
        assert_eq!(
            (symbol(&host), is_live(&host, kraken)),
            ("BEFORE".into(), false)
        );
    }
    // Nothing later settles it, so the redo is that step alone.
    host.graph_mut().begin_group();
    let kraken = add_kraken(&mut host);
    let owner = Some(owners[0]);
    host.graph_mut().set_owner(kraken, owner).unwrap();
    host.graph_mut().end_group();
    host.set_chart_symbol(chart, "LAST".into()).unwrap();
    app.run_command(&mut host, window, UNDO);
    app.run_command(&mut host, window, UNDO);
    app.run_command(&mut host, window, REDO);
    assert!(is_live(&host, kraken));
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "BEFORE");
    app.run_command(&mut host, window, REDO);
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "LAST");
}

#[test]
fn a_pick_that_changes_nothing_offers_no_undo() {
    let folder = empty_folder("pick-nothing");
    let (mut app, mut host, window) = full_app(&folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let chart = chart_in(&app, window);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let theirs = chart_in(&app, other);
    pick(&mut app, &mut host, (window, chart), "SYM001");
    add_average(&mut host, chart);
    // The pick settles the settings the average was added with.
    pick(&mut app, &mut host, (window, chart), "SYM001");
    pick(&mut app, &mut host, (other, theirs), "SYM002");
    assert!(draws(&mut app, &mut host, other, "Undo"));
    remove(&mut app, &mut host, window, MOVING_AVERAGE);
    let field = |confirm: &str| {
        let value = Change::Set(Setting::Str(confirm.into()));
        let target = EditTarget::App {
            field: removal::CONFIRM.into(),
        };
        vec![Action::Edit {
            target,
            change: value,
        }]
    };
    app.apply_settings_actions(&mut host, other, field("always"));
    let confirms = |host: &Host| {
        let values = preferences::of(host).app(&crate::SETTINGS.to_schema());
        values.str(removal::CONFIRM).unwrap().to_owned()
    };
    pick(&mut app, &mut host, (window, chart), "SYM001");
    assert!(!draws(&mut app, &mut host, window, "Undo"), "no step");
    app.run_command(&mut host, window, UNDO);
    assert_eq!(confirms(&host), "risk", "the setting was the last edit");
    assert_eq!(host.graph().chart(theirs).unwrap().symbol, "SYM002");

    // Nor does one that fails.
    app.apply_settings_actions(&mut host, other, field("always"));
    let mut picked = picked((window, chart), "SYM003");
    picked.entry.settings = Settings::new().with("no such setting", 1_i64);
    assert!(!app.open_picked(&mut host, &picked));
    app.run_command(&mut host, window, UNDO);
    assert_eq!(confirms(&host), "risk");

    app.apply_settings_actions(&mut host, other, field("always"));
    pick(&mut app, &mut host, (window, chart), "SYM004");
    assert!(draws(&mut app, &mut host, window, "Undo"));
    app.run_command(&mut host, window, UNDO);
    assert_eq!(confirms(&host), "always", "the pick was the last edit");
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SYM001");
}

#[test]
fn a_linked_charts_removed_plugins_are_there_for_a_pick() {
    let folder = empty_folder("pick-linked");
    let (mut app, mut host, window) = full_app(&folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    let chart = chart_in(&app, window);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let theirs = chart_in(&app, other);
    let kraken = draw_kraken(&app, &mut host, other, theirs);
    let average = add_average(&mut host, theirs);
    for (window, chart) in [(window, chart), (other, theirs)] {
        let group = Some(LinkGroup(1));
        let windows = &mut app.windows;
        windows
            .set_link_group(&mut host, window, chart, group)
            .unwrap();
    }
    for id in [KRAKEN_SOURCE, MOVING_AVERAGE] {
        remove(&mut app, &mut host, window, id);
    }
    pick(&mut app, &mut host, (window, chart), "SYM001");
    let kept = host.unbuilt_nodes().iter().map(|entry| entry.node.id);
    assert_eq!(kept.collect::<Vec<_>>(), [average], "their source went");
    for id in [KRAKEN_SOURCE, MOVING_AVERAGE] {
        restore(&mut app, &mut host, window, id);
    }
    assert_eq!(host.graph().undo_label(), Some("Symbol changed"));
    let drawn = charts::bars_of(host.graph(), theirs).unwrap().node;
    assert_eq!(feeds(&host, average), Some(drawn));
    app.run_command(&mut host, window, UNDO);
    assert_eq!(feeds(&host, average), Some(kraken));
}

/// Opens the palette's Add in `window` and previews a moving average.
fn preview_average(app: &mut AChart, host: &mut Host, window: WindowKey) {
    assert!(app.run_command(host, window, PALETTE_ADD));
    let preview = PaletteEffect::UpdatePreview {
        plugin: MOVING_AVERAGE.into(),
        inputs: Settings::new(),
        place: PanePlace::Price,
    };
    app.apply_palette_effects(host, window, vec![preview]);
    assert!(app.palette.layer.is_previewing());
}

#[test]
fn an_edit_with_kept_nodes_takes_the_palettes_preview_back() {
    let folder = empty_folder("kept-preview");
    let (mut app, mut host, window) = full_app(&folder);
    let chart = chart_in(&app, window);
    let kraken = draw_kraken(&app, &mut host, window, chart);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    // In the other window, whose chart has a source to read.
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    preview_average(&mut app, &mut host, other);
    app.with_kept(&mut host, &[chart], |app, host| {
        assert!(!app.palette.layer.is_previewing());
        assert!(is_live(host, kraken));
    });
    assert!(is_removed(&host, KRAKEN_SOURCE));
}

#[test]
fn a_removal_and_a_restore_take_the_palettes_preview_back() {
    let folder = empty_folder("remove-preview");
    let (mut app, mut host, window) = full_app(&folder);
    let steps = host.graph().undo_label().map(str::to_owned);
    preview_average(&mut app, &mut host, window);
    app.remove_bundled(&mut host, window, KRAKEN_SOURCE);
    assert!(is_removed(&host, KRAKEN_SOURCE));
    preview_average(&mut app, &mut host, window);
    app.restore_bundled(&mut host, window, &[KRAKEN_SOURCE.to_owned()]);
    assert!(!is_removed(&host, KRAKEN_SOURCE));
    assert!(!app.palette.layer.is_previewing());
    assert_eq!(host.graph().undo_label().map(str::to_owned), steps);
}

#[test]
fn a_chart_opened_without_the_sample_gets_it_once_its_back() {
    let folder = empty_folder("restore-sample-new-chart");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, SAMPLE_SOURCE);
    let new = charts::open_window(&mut host, &mut app.windows, &app.bars, None).unwrap();
    let chart = chart_in(&app, new);
    restore(&mut app, &mut host, window, SAMPLE_SOURCE);
    let sample = workspace::sample_node(&host).unwrap();
    let bars = charts::bars_of(host.graph(), chart).unwrap();
    assert_eq!(bars.node, sample);
    assert_eq!(host.graph().chart(chart).unwrap().symbol, "SAMPLE");
    assert_eq!(charts::sources(host.graph()), [sample], "the one it had");
}

#[test]
fn a_split_keeps_its_source_when_the_first_chart_closes() {
    for removed in [false, true] {
        let folder = empty_folder("hand-over");
        let (mut app, mut host, window) = full_app(&folder);
        let sample = workspace::sample_node(&host).unwrap();
        let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
        let kraken = draw_kraken(&app, &mut host, other, chart_in(&app, other));
        let chart = chart_in(&app, window);
        let layout = app.windows.window(window).unwrap().layout().unwrap();
        let layout = layout.chart(chart).unwrap();
        charts::show_bars(host.graph_mut(), &app.bars, chart, layout, kraken).unwrap();
        if removed {
            remove(&mut app, &mut host, window, KRAKEN_SOURCE);
        }
        app.close_requested(&mut host, other).unwrap();
        assert_eq!(is_removed(&host, KRAKEN_SOURCE), removed);
        assert_eq!(is_live(&host, kraken), !removed, "it doesn't run meanwhile");
        app.save_leaving(&mut host).unwrap();
        drop((app, host));

        let without: &[&str] = if removed { &[KRAKEN_SOURCE] } else { &[] };
        let (mut app, mut host, window) = app_without(&folder, without);
        restore(&mut app, &mut host, window, KRAKEN_SOURCE);
        assert_eq!(charts::source_of(host.graph(), chart), Some(kraken));
        assert_eq!(host.graph().owner(kraken), Some(Owner::Chart(chart)));
        let grants = host.grants(KRAKEN_SOURCE).unwrap();
        assert_eq!(grants.permissions().len(), 2, "restored with its grants");
    }
}

#[test]
fn a_restore_settles_a_close_its_plugin_didnt_load_for() {
    let folder = empty_folder("hand-over-fails");
    let (mut app, mut host, window) = full_app(&folder);
    let sample = workspace::sample_node(&host).unwrap();
    let other = charts::open_window(&mut host, &mut app.windows, &app.bars, sample).unwrap();
    let kraken = draw_kraken(&app, &mut host, other, chart_in(&app, other));
    let chart = chart_in(&app, window);
    let layout = app.windows.window(window).unwrap().layout().unwrap();
    let layout = layout.chart(chart).unwrap();
    charts::show_bars(host.graph_mut(), &app.bars, chart, layout, kraken).unwrap();
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let module = app.trust.modules().join("src.kraken.wasm");
    let wasm = fs::read(&module).unwrap();
    fs::remove_file(&module).unwrap();
    app.close_requested(&mut host, other).unwrap();
    assert_eq!(app.windows.keys(), [window], "it closes all the same");
    fs::write(&module, wasm).unwrap();
    restore(&mut app, &mut host, window, KRAKEN_SOURCE);
    assert_eq!(charts::source_of(host.graph(), chart), Some(kraken));
}

#[test]
fn a_shell_is_neither_told_of_a_restore_nor_obeyed() {
    let folder = empty_folder("shell-restore");
    let (mut app, mut host, window) = full_app(&folder);
    remove(&mut app, &mut host, window, KRAKEN_SOURCE);
    let command = "plugins.restore.src.kraken";
    let has = |commands: achart_host::Commands| {
        commands.commands.iter().any(|listed| listed.id == command)
    };
    assert!(!has(installed_commands(&host)), "what a shell is sent");
    assert!(has(crate::app::user_commands(&host)), "what the user has");
    let run = |command: &str| ShellEffect::RunCommand {
        window,
        command: command.into(),
        node: None,
        point: None,
    };
    assert!(!app.apply_shell_effect(&mut host, run(command)));
    assert!(is_removed(&host, KRAKEN_SOURCE));
    remove(&mut app, &mut host, window, CANDLES);
    app.apply_shell_effect(&mut host, run(REMOVED_COMMAND));
    assert!(app.trust.is_open(), "the mark opens the manager");
}
