use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_core::{Settings, Timestamp};
use achart_desktop::{
    CommandRef, Cursor, Host, LogicalSize, MultiWindowApp, NewChart, Owner, PaletteAction,
    PaletteEffect, PlanSources, RowId, Scope, ShellEffect, WORKSPACE_FILE, WindowKey,
};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::palette::{PanePlace, PlanStep};
use achart_host::topics::{SYMBOL, SymbolChange, TopicMessage as _};
use achart_palette::{CATALOG_WAIT_TIMEOUT_NANOS, check_plan};
use achart_view::{Chart, LinkGroup};

use super::{MODULE_FILE, Origins, run_plan_command, take_back_preview};
use crate::app::tests::{app, press, primary_key};
use crate::app::{AChart, AUTOSAVE_EVERY, PALETTE_ADD, PLUGINS, installed_commands};
use crate::test_support::{
    PROVIDER_ID, SEARCH_ID, empty_folder, line_wasm, named_key_press, provider_wasm, search_wasm,
    shell_wasm, undo,
};
use crate::{bundled, workspace};

const SIZE: LogicalSize<u32> = LogicalSize::new(800, 600);

/// The app with a contained compute plugin to add, `test.provider`, and the line that draws its
/// columns. Returns its first window too.
fn app_with_add(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    (app, host, window)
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

/// The nodes the graph holds.
fn nodes(host: &Host) -> usize {
    host.graph().descriptions().count()
}

/// Opens the palette in `window` on its Add scope and picks `test.provider`, whose form shows
/// the chart its node. Returns how many nodes the graph held before.
fn previewing(app: &mut AChart, host: &mut Host, window: WindowKey) -> usize {
    let before = nodes(host);
    assert!(app.run_command(host, window, PALETTE_ADD));
    app.text(host, window, TextEvent::Commit(PROVIDER_ID.into()))
        .unwrap();
    press(app, host, window, &named_key_press(NamedKey::Enter));
    assert!(
        app.palette.layer.is_previewing(),
        "the chart shows the node"
    );
    assert_eq!(nodes(host), before + 1);
    before
}

/// Asserts the preview was taken back: the node went and left no undo step.
fn taken_back(app: &AChart, host: &Host, before: usize) {
    assert!(!app.palette.layer.is_previewing(), "no preview");
    assert_eq!(nodes(host), before, "the node went");
    assert_ne!(
        host.graph().undo_label(),
        Some("Add test.provider"),
        "and left no step"
    );
}

/// Whether `window` draws the text `text`.
fn draws_text(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) -> bool {
    app.draw(host, window, SIZE)
        .unwrap()
        .iter()
        .any(|command| matches!(command, Command::Text { content, .. } if content == text))
}

/// A key going up, which edits nothing.
fn released(input: &Input) -> Input {
    let Input::Key(key) = input else {
        panic!("a key");
    };
    Input::Key(KeyEvent {
        state: KeyState::Released,
        ..key.clone()
    })
}

#[test]
fn quitting_takes_the_preview_back_before_it_saves() {
    let folder = empty_folder("palette-quit");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    app.exiting(&mut host, None).unwrap();
    taken_back(&app, &host, before);
    assert!(folder.join(WORKSPACE_FILE).is_file(), "saved");
}

#[test]
fn primary_k_opens_the_palette_and_closes_it_again() {
    let folder = empty_folder("palette-key");
    let (mut app, mut host, window) = app_with_add(&folder);
    assert!(press(&mut app, &mut host, window, &primary_key("k", false)));
    assert_eq!(app.palette.layer.window(), Some(window));
    assert_eq!(app.palette.layer.palette().scope(), None, "every scope");
    let drawn = app.draw(&mut host, window, SIZE).unwrap();
    let alone = app
        .windows
        .draw_window(&mut host, window, SIZE, &app.theme.clone());
    assert!(
        drawn.len() > alone.unwrap().len(),
        "the box draws over the window"
    );
    assert!(app.text_area(&host, window).is_some(), "its query field");
    assert!(
        press(&mut app, &mut host, window, &primary_key("k", false)),
        "the same key closes it"
    );
    assert!(!app.palette.layer.is_open());
}

#[test]
fn each_scope_command_opens_the_palette_on_its_scope() {
    let folder = empty_folder("palette-scopes");
    let (mut app, mut host, window) = app_with_add(&folder);
    press(&mut app, &mut host, window, &primary_key("p", true));
    assert_eq!(
        app.palette.layer.palette().scope(),
        Some(Scope::Commands),
        "Primary+Shift+P finds a command"
    );
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    assert_eq!(app.palette.layer.palette().scope(), Some(Scope::Add));
    assert!(
        !app.run_command(&mut host, window, "not-a-command"),
        "an unknown command opens nothing"
    );
}

#[test]
fn the_shell_opens_the_palette() {
    let folder = empty_folder("palette-shell");
    let (mut app, mut host, window) = app_with_add(&folder);
    let open = ShellEffect::OpenPalette {
        window,
        scope: Some(Scope::Ask),
        anchor: None,
    };
    assert!(app.apply_shell_effect(&mut host, open));
    assert_eq!(app.palette.layer.palette().scope(), Some(Scope::Ask));
}

#[test]
fn a_command_row_runs_the_apps_command() {
    let folder = empty_folder("palette-command");
    let (mut app, mut host, window) = app_with_add(&folder);
    press(&mut app, &mut host, window, &primary_key("p", true));
    app.text(&mut host, window, TextEvent::Commit("Plugins".into()))
        .unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(!app.palette.layer.is_open(), "the row closes the box");
    assert!(app.trust.is_open(), "and opens the plugin manager");
    let recorded = app
        .palette
        .inputs
        .history
        .get(&RowId::app_command(PLUGINS))
        .unwrap();
    assert_eq!(recorded.count, 1, "the history keeps the pick for Recent");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );
    check_concurrent_shortcut_edit(&mut app, &mut host, window);
}

/// Another instance binds Plugins while this one has its command level open.
fn check_concurrent_shortcut_edit(app: &mut AChart, host: &mut Host, window: WindowKey) {
    press(app, host, window, &primary_key("p", true));
    app.text(host, window, TextEvent::Commit("Plugins".into()))
        .unwrap();
    press(app, host, window, &named_key_press(NamedKey::ArrowRight));
    assert_eq!(
        app.palette.layer.palette().selected_row().unwrap().title,
        "Keys"
    );

    let mut other = achart_desktop::Preferences::open(host.preferences().unwrap().path()).unwrap();
    let mut keys = other.keys().clone();
    let plugins = CommandRef {
        owner: Owner::App,
        command: PLUGINS.into(),
    };
    keys.set(
        achart_desktop::chord_from_text("primary+j").unwrap(),
        Some(plugins.clone()),
    );
    other.set_keys(keys).unwrap();
    let Input::Key(event) = primary_key("j", false) else {
        panic!("expected a key event");
    };
    assert!(app.keymap.command_for(&event).is_none());
    app.rebind(host, window, &achart_palette::KeyEdit::Remove);
    assert_eq!(app.keymap.command_for(&event), Some(&plugins));
}

#[test]
fn a_plugin_command_row_goes_to_the_plugin() {
    let folder = empty_folder("palette-plugin-command");
    let (mut app, mut host, window) = app_with_add(&folder);
    let action = PaletteAction::RunPluginCommand {
        plugin: "not.loaded".into(),
        command: "smooth".into(),
        arguments: None,
    };
    assert!(
        !app.apply_palette_effects(&mut host, window, vec![PaletteEffect::Activate(action)]),
        "the bus refuses a plugin that isn't loaded, and nothing draws"
    );
}

#[test]
fn an_add_previews_then_commits_as_one_undo_step() {
    let folder = empty_folder("palette-add");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(!app.palette.layer.is_open(), "Add closes the box");
    assert!(!app.palette.layer.is_previewing(), "added");
    assert_eq!(nodes(&host), before + 1);
    let label = host.graph().undo_label().unwrap().to_owned();
    assert!(
        draws_text(&mut app, &mut host, window, &label),
        "the Undo toast names the step"
    );
    undo(&mut host, &mut app.windows);
    assert_eq!(nodes(&host), before, "one undo takes it back");
}

#[test]
fn a_preview_of_a_missing_plugin_is_reported_and_shows_nothing() {
    let folder = empty_folder("palette-add-fails");
    let (mut app, mut host, window) = app_with_add(&folder);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let missing = PaletteEffect::UpdatePreview {
        plugin: "not.loaded".into(),
        inputs: Settings::new(),
        place: PanePlace::New,
    };
    assert!(app.apply_palette_effects(&mut host, window, vec![missing]));
    assert!(!app.palette.layer.is_previewing());
}

#[test]
fn a_key_in_another_window_takes_the_preview_back_before_it_undoes() {
    let folder = empty_folder("palette-other-key");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let windows = app.windows.keys().len();
    let before = previewing(&mut app, &mut host, window);
    press(&mut app, &mut host, other, &primary_key("z", false));
    taken_back(&app, &host, before);
    assert_eq!(
        app.windows.keys().len(),
        windows - 1,
        "the undo took back the other window's open, not the preview"
    );
}

#[test]
fn a_key_going_up_in_another_window_keeps_the_preview() {
    let folder = empty_folder("palette-other-release");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    previewing(&mut app, &mut host, window);
    press(
        &mut app,
        &mut host,
        other,
        &released(&primary_key("z", false)),
    );
    assert!(app.palette.layer.is_previewing());
}

#[test]
fn a_key_in_settings_in_another_window_takes_the_preview_back() {
    let folder = empty_folder("palette-settings");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    assert!(app.open_settings_full(&mut host, other));
    press(&mut app, &mut host, other, &named_key_press(NamedKey::Tab));
    taken_back(&app, &host, before);
}

#[test]
fn a_key_in_the_picker_in_another_window_takes_the_preview_back() {
    let folder = empty_folder("palette-picker");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    app.focused(&mut host, other, true);
    assert!(app.open_picker(&mut host));
    assert_eq!(app.picker.as_ref().unwrap().window, other);
    press(
        &mut app,
        &mut host,
        other,
        &named_key_press(NamedKey::ArrowDown),
    );
    taken_back(&app, &host, before);
}

#[test]
fn text_in_another_window_takes_the_preview_back_unless_its_keyboard_moves() {
    let folder = empty_folder("palette-text");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    app.text(&mut host, other, TextEvent::FocusGained).unwrap();
    app.text(&mut host, other, TextEvent::FocusLost).unwrap();
    assert!(
        app.palette.layer.is_previewing(),
        "the user clicked into the palette's window"
    );
    app.text(&mut host, other, TextEvent::Commit("1".into()))
        .unwrap();
    taken_back(&app, &host, before);
}

/// Opens another window of a chart in link group 1, with no series.
fn open_linked(app: &mut AChart, host: &mut Host) -> WindowKey {
    let new = NewChart {
        view: ChartView::new(),
        chart: Chart {
            link: Some(LinkGroup(1)),
            ..workspace::new_chart()
        },
        symbol: String::new(),
        timeframe: String::new(),
    };
    app.windows.open(host, new).unwrap().0
}

/// Publishes `symbol` on `symbol.1` from `source` for link group `group`, delivers it and
/// returns whether the windows draw again.
fn receive_symbol(
    app: &mut AChart,
    host: &mut Host,
    (source, group): (&str, Option<u64>),
    symbol: &str,
) -> bool {
    let change = SymbolChange {
        source: source.into(),
        group,
        symbol: symbol.into(),
    };
    host.bus()
        .publish(SYMBOL, change.encode().unwrap())
        .unwrap();
    host.deliver();
    app.delivered(host).unwrap()
}

/// The symbol the chart of `window` shows.
fn shown_symbol(app: &AChart, host: &Host, window: WindowKey) -> String {
    let chart = app.windows.shown_charts(window)[0];
    host.graph().chart(chart).unwrap().symbol.clone()
}

#[test]
fn a_linked_symbol_takes_the_preview_back_before_it_applies() {
    let folder = empty_folder("palette-symbol");
    let (mut app, mut host) = app(&folder);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let linked = open_linked(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, linked);
    assert!(
        receive_symbol(&mut app, &mut host, ("test.watchlist", Some(1)), "ETH"),
        "the windows draw again"
    );
    taken_back(&app, &host, before);
    assert_eq!(shown_symbol(&app, &host, linked), "ETH");
    undo(&mut host, &mut app.windows);
    assert_eq!(
        shown_symbol(&app, &host, linked),
        "",
        "one undo takes the symbol back"
    );
    assert_eq!(nodes(&host), before, "and brings no preview back");
}

#[test]
fn a_symbol_no_chart_takes_keeps_the_preview() {
    let folder = empty_folder("palette-symbol-ignored");
    let (mut app, mut host) = app(&folder);
    host.load_plugin(&provider_wasm(), &[]).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let linked = open_linked(&mut app, &mut host);
    previewing(&mut app, &mut host, linked);
    host.deliver();
    assert!(!app.delivered(&mut host).unwrap(), "nothing arrived");
    receive_symbol(&mut app, &mut host, ("test.watchlist", None), "ETH");
    receive_symbol(&mut app, &mut host, ("window:7", Some(1)), "ETH");
    receive_symbol(&mut app, &mut host, ("test.watchlist", Some(2)), "ETH");
    assert!(
        app.palette.layer.is_previewing(),
        "no chart takes a symbol with no group, a window's own or another group's"
    );
    assert_eq!(shown_symbol(&app, &host, linked), "");
}

#[test]
fn a_linked_symbol_with_no_preview_draws_the_windows_again() {
    let folder = empty_folder("palette-symbol-plain");
    let (mut app, mut host) = app(&folder);
    let linked = open_linked(&mut app, &mut host);
    assert!(receive_symbol(
        &mut app,
        &mut host,
        ("test.watchlist", Some(1)),
        "ETH"
    ));
    assert_eq!(shown_symbol(&app, &host, linked), "ETH");
}

#[test]
fn taking_the_preview_back_says_whether_there_was_one() {
    let folder = empty_folder("palette-take-back");
    let (mut app, mut host, window) = app_with_add(&folder);
    let AChart {
        palette, windows, ..
    } = &mut app;
    assert!(!take_back_preview(&mut palette.layer, windows, &mut host));
    let before = previewing(&mut app, &mut host, window);
    let AChart {
        palette, windows, ..
    } = &mut app;
    assert!(take_back_preview(&mut palette.layer, windows, &mut host));
    taken_back(&app, &host, before);
}

#[test]
fn the_inspect_keys_in_another_window_keep_the_preview() {
    let folder = empty_folder("palette-inspect");
    let (mut app, mut host, window) = app_with_add(&folder);
    app.windows
        .set_reserved_chords(crate::shell::reserved_chords());
    let other = open_other(&mut app, &mut host);
    previewing(&mut app, &mut host, window);
    let shift_f10 = Input::Key(KeyEvent {
        key: Key::Named(NamedKey::F10),
        unmodified: Key::Named(NamedKey::F10),
        state: KeyState::Pressed,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::NONE
        },
    });
    let menu = named_key_press(NamedKey::ContextMenu);
    for inspect in [&shift_f10, &menu] {
        press(&mut app, &mut host, other, inspect);
        assert!(app.palette.layer.is_previewing(), "Inspect edits nothing");
    }
    press(&mut app, &mut host, other, &named_key_press(NamedKey::F10));
    assert!(
        !app.palette.layer.is_previewing(),
        "F10 alone isn't the chord"
    );
}

#[test]
fn closing_a_window_takes_the_preview_back_and_closing_the_palettes_closes_it() {
    let folder = empty_folder("palette-close");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    app.close_requested(&mut host, other).unwrap();
    taken_back(&app, &host, before);
    assert!(app.palette.layer.is_open(), "the box stays in its window");
    let third = open_other(&mut app, &mut host);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.close_requested(&mut host, window).unwrap();
    assert!(!app.palette.layer.is_open(), "its window went");
    assert!(app.windows.keys().contains(&third));
}

#[test]
fn a_click_in_another_window_closes_the_box_and_reaches_nothing() {
    let folder = empty_folder("palette-click");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    let click = Input::Pointer(PointerEvent {
        action: PointerAction::Pressed(Button::Primary),
        point: Point::new(10.0, 10.0),
        modifiers: Modifiers::default(),
    });
    assert!(press(&mut app, &mut host, other, &click));
    assert!(!app.palette.layer.is_open());
    taken_back(&app, &host, before);
}

#[test]
fn a_trust_screen_closes_the_palette_and_its_preview() {
    let folder = empty_folder("palette-trust");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    assert!(app.run_command(&mut host, window, PLUGINS));
    assert!(app.trust.is_open());
    assert!(!app.palette.layer.is_open());
    taken_back(&app, &host, before);
}

#[test]
fn a_workspace_switch_closes_the_palette_and_its_preview() {
    let folder = empty_folder("palette-switch");
    let (mut app, mut host, window) = app_with_add(&folder);
    previewing(&mut app, &mut host, window);
    assert!(app.new_with_free_name(&mut host));
    assert!(!app.palette.layer.is_open());
    assert!(!app.palette.layer.is_previewing());
    let saved = fs::read_to_string(folder.join(WORKSPACE_FILE)).unwrap();
    assert!(
        !saved.contains(PROVIDER_ID),
        "the workspace it left was saved without the preview"
    );
}

#[test]
fn a_plan_runs_as_one_undo_step() {
    let folder = empty_folder("palette-plan");
    let (mut app, mut host, window) = app_with_add(&folder);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let before = nodes(&host);
    let step = PlanStep::Add {
        plugin: PROVIDER_ID.into(),
        inputs: Settings::new(),
        place: PanePlace::New,
    };
    let checked = check_plan(&[step], &app.palette.plans.environment());
    let run = PaletteEffect::RunPlan {
        steps: checked.steps,
        undo_title: "Add one".into(),
    };
    assert!(app.apply_palette_effects(&mut host, window, vec![run]));
    assert_eq!(nodes(&host), before + 1);
    assert_eq!(host.graph().undo_label(), Some("Add one"));
    assert!(draws_text(&mut app, &mut host, window, "Add one"));
    undo(&mut host, &mut app.windows);
    assert_eq!(nodes(&host), before);
}

#[test]
fn a_plan_with_nothing_to_run_changes_nothing() {
    let folder = empty_folder("palette-plan-empty");
    let (mut app, mut host, window) = app_with_add(&folder);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let revision = host.graph().revision();
    let run = PaletteEffect::RunPlan {
        steps: Vec::new(),
        undo_title: "Nothing".into(),
    };
    assert!(app.apply_palette_effects(&mut host, window, vec![run]));
    assert_eq!(host.graph().revision(), revision);
    assert!(!draws_text(&mut app, &mut host, window, "Nothing"));
}

#[test]
fn a_plan_runs_none_of_the_apps_commands() {
    let folder = empty_folder("palette-plan-command");
    let (mut app, mut host) = app(&folder);
    let refused = run_plan_command(&mut app.windows, &mut host, "open", None);
    assert_eq!(refused, Err("open can't run in a plan".into()));
}

#[test]
fn each_step_ticks_the_providers_with_the_chart_and_its_plans() {
    let folder = empty_folder("palette-tick");
    let (mut app, mut host, window) = app_with_add(&folder);
    let now = Timestamp(5_000_000_000);
    app.before_step(&mut host, now).unwrap();
    assert_eq!(app.palette.inputs.now, now, "the time, while closed too");
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let add = PaletteEffect::Activate(PaletteAction::AddPlugin {
        plugin: PROVIDER_ID.into(),
        inputs: Settings::new(),
        place: PanePlace::New,
    });
    app.apply_palette_effects(&mut host, window, vec![add]);
    let later = Timestamp(6_000_000_000);
    app.before_step(&mut host, later).unwrap();
    let chart = app.windows.window(window).unwrap().focus();
    assert_eq!(
        app.palette.plans,
        PlanSources::gather(&host, &installed_commands(&host), chart),
        "the plans see the node the chart just got"
    );
    let snapshot = app.palette.inputs.chart.as_ref().unwrap();
    assert_eq!(snapshot.symbol, bundled::SAMPLE_SYMBOL);
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .map(|node| node.plugin.as_str())
            .collect::<Vec<_>>(),
        [PROVIDER_ID]
    );
    let sources = app.palette.inputs.query_sources();
    assert_eq!(
        (sources.chart_symbol, sources.chart_timeframe),
        (
            Some(snapshot.symbol.as_str()),
            Some(snapshot.timeframe.as_str())
        ),
        "the rows see the chart's symbol and timeframe"
    );
    assert!(
        sources
            .chart_snapshot
            .is_some_and(|seen| std::ptr::eq(seen, snapshot)),
        "and Ask its snapshot"
    );
    assert!(
        !app.palette.take_redraw(),
        "with no provider, a quiet step draws nothing"
    );
}

#[test]
fn a_plugin_is_bundled_or_installed_when_its_folder_was_made() {
    let folder = empty_folder("palette-origins");
    let module = installed_module(&folder, PROVIDER_ID);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    let origins = Origins {
        installed_folder: crate::installed::folder_in(&folder).folder().to_path_buf(),
        table: bundled::table(),
    };
    assert_eq!(
        origins.of(bundled::SAMPLE_SOURCE),
        (true, Timestamp(0)),
        "bundled, first"
    );
    let (bundled, installed_at) = origins.of(PROVIDER_ID);
    assert!(!bundled);
    assert!(
        Timestamp(0) < installed_at && installed_at < Timestamp(i64::MAX),
        "when its folder was made"
    );
    assert_eq!(
        origins.of("not.installed"),
        (false, Timestamp(i64::MAX)),
        "unreadable, last"
    );
}

#[test]
fn the_add_rows_know_when_their_plugin_was_installed() {
    let folder = empty_folder("palette-add-origins");
    let (mut app, mut host, window) = app_with_add(&folder);
    let module = installed_module(&app.data, PROVIDER_ID);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let add = app
        .palette
        .inputs
        .commands
        .add_plugins
        .iter()
        .find(|plugin| plugin.plugin_id == PROVIDER_ID)
        .unwrap();
    assert!(!add.bundled);
    assert!(add.installed_at < Timestamp(i64::MAX));
}

/// Where the module of `plugin` would be if the user had installed it in the data folder `data`.
fn installed_module(data: &Path, plugin: &str) -> std::path::PathBuf {
    crate::installed::folder_in(data)
        .folder()
        .join(plugin)
        .join(MODULE_FILE)
}

#[test]
fn the_pointer_over_the_query_field_shows_a_text_beam() {
    let folder = empty_folder("palette-cursor");
    let (mut app, mut host, window) = app_with_add(&folder);
    press(&mut app, &mut host, window, &primary_key("k", false));
    let _drawn: Vec<Command> = app.draw(&mut host, window, SIZE).unwrap();
    let field = app.text_area(&host, window).unwrap().field;
    let over = Input::Pointer(PointerEvent {
        action: PointerAction::Moved,
        point: Point::new(field.x + field.width / 2.0, field.y + field.height / 2.0),
        modifiers: Modifiers::default(),
    });
    press(&mut app, &mut host, window, &over);
    assert_eq!(app.cursor(window), Cursor::Text);
}

#[test]
fn a_shell_command_row_runs_in_the_shell() {
    let folder = empty_folder("palette-shell-command");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&shell_wasm(), &[]).unwrap();
    app.start_shell(&mut host);
    let action = PaletteAction::RunPluginCommand {
        plugin: bundled::SHELL_DEFAULT.into(),
        // `toggle-toolbar` is hidden while no tool plugin is installed.
        command: "toggle-panels".into(),
        arguments: None,
    };
    assert!(
        app.apply_palette_effects(&mut host, window, vec![PaletteEffect::Activate(action)]),
        "the shell ran it and the window draws again"
    );
}

#[test]
fn an_enter_that_waits_for_catalogs_runs_at_a_later_step() {
    let folder = empty_folder("palette-wait");
    let (mut app, mut host, window) = app_with_add(&folder);
    let start = Timestamp(1_000_000_000);
    app.before_step(&mut host, start).unwrap();
    press(&mut app, &mut host, window, &primary_key("k", false));
    app.text(&mut host, window, TextEvent::Commit("Plugins".into()))
        .unwrap();
    app.palette
        .layer
        .palette_mut()
        .set_pending_catalogs(["test.catalog".to_owned()]);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(!app.trust.is_open(), "Enter waits for the catalog");
    let later = Timestamp(start.0 + CATALOG_WAIT_TIMEOUT_NANOS + 1);
    app.before_step(&mut host, later).unwrap();
    assert!(app.trust.is_open(), "the wait ran the row");
    assert!(app.delivered(&mut host).unwrap(), "and the window draws");
}

#[test]
fn the_providers_know_when_their_plugin_was_installed() {
    let folder = empty_folder("palette-provider-origins");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&search_wasm(), &[]).unwrap();
    let module = installed_module(&app.data, SEARCH_ID);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    press(&mut app, &mut host, window, &primary_key("k", false));
    let providers = app.palette.inputs.providers.search_providers_mut();
    assert_eq!(providers.len(), 1, "its instance started");
    assert!(!providers[0].bundled);
    let installed = providers[0].installed_at;
    assert!(
        Timestamp(0) < installed && installed < Timestamp(i64::MAX),
        "when its folder was made: {installed:?}"
    );
}

#[test]
fn a_providers_answer_reaches_the_rows_at_a_step() {
    let folder = empty_folder("palette-provider-answer");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&search_wasm(), &[]).unwrap();
    let start = Timestamp(1_000_000_000);
    app.before_step(&mut host, start).unwrap();
    press(&mut app, &mut host, window, &primary_key("k", false));
    app.text(&mut host, window, TextEvent::Commit("find".into()))
        .unwrap();
    let found = |app: &AChart| {
        app.palette
            .layer
            .palette()
            .rows()
            .iter()
            .any(|row| row.title == "Found")
    };
    assert!(!found(&app), "the query waits a moment before it goes");
    let mut now = start;
    for _ in 0..4 {
        now = Timestamp(now.0 + 100_000_000);
        app.before_step(&mut host, now).unwrap();
    }
    assert!(found(&app), "the provider's row");
    assert!(app.palette.take_redraw(), "and the window draws it");
}

#[test]
fn a_providers_answer_alone_draws_the_window_again() {
    let folder = empty_folder("palette-provider-redraw");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&search_wasm(), &[]).unwrap();
    let mut now = Timestamp(1_000_000_000);
    app.before_step(&mut host, now).unwrap();
    press(&mut app, &mut host, window, &primary_key("k", false));
    app.text(&mut host, window, TextEvent::Commit("find".into()))
        .unwrap();
    let found = |app: &AChart| {
        app.palette
            .layer
            .palette()
            .rows()
            .iter()
            .any(|row| row.title == "Found")
    };
    // The first step takes in the new query; what draws after it is the answer alone, with
    // no Enter waiting and no catalog listing anything.
    now = Timestamp(now.0 + 100_000_000);
    app.before_step(&mut host, now).unwrap();
    assert!(!found(&app), "not yet");
    let _query = app.palette.take_redraw();
    while !found(&app) {
        assert!(!app.palette.take_redraw(), "nothing new before the answer");
        assert!(now.0 < 3_000_000_000, "the provider answers");
        now = Timestamp(now.0 + 100_000_000);
        app.before_step(&mut host, now).unwrap();
    }
    assert!(!app.palette.layer.palette().is_waiting_for_catalogs());
    assert!(app.palette.take_redraw(), "the answer draws");
}

#[test]
fn an_undo_that_closes_the_palettes_window_closes_the_palette() {
    let folder = empty_folder("palette-undo-window");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    assert!(app.run_command(&mut host, other, PALETTE_ADD));
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(!app.windows.keys().contains(&other), "the undo closed it");
    assert!(!app.palette.layer.is_open());
}

#[test]
fn an_autosave_waits_for_the_preview_to_end() {
    let folder = empty_folder("palette-autosave");
    let (mut app, mut host, window) = app_with_add(&folder);
    let file = folder.join(WORKSPACE_FILE);
    let _none = fs::remove_file(&file);
    app.before_step(&mut host, Timestamp(0)).unwrap();
    previewing(&mut app, &mut host, window);
    app.before_step(&mut host, Timestamp(AUTOSAVE_EVERY))
        .unwrap();
    assert!(!file.exists(), "the preview isn't saved");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );
    assert!(!app.palette.layer.is_previewing());
    app.before_step(&mut host, Timestamp(AUTOSAVE_EVERY + 1))
        .unwrap();
    assert!(file.exists(), "the first step after saves");
}

#[test]
fn the_shells_effects_take_the_preview_back_first() {
    let folder = empty_folder("palette-shell-effect");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&shell_wasm(), &[]).unwrap();
    app.start_shell(&mut host);
    let other = open_other(&mut app, &mut host);
    let new_window = CommandRef {
        owner: Owner::Plugin(bundled::SHELL_DEFAULT.into()),
        command: "new-window".into(),
    };
    app.windows
        .run_command(&mut host, window, &new_window)
        .unwrap();
    let before = previewing(&mut app, &mut host, window);
    let moved = |x| {
        Input::Pointer(PointerEvent {
            action: PointerAction::Moved,
            point: Point::new(x, 10.0),
            modifiers: Modifiers::default(),
        })
    };
    press(&mut app, &mut host, other, &moved(10.0));
    taken_back(&app, &host, before);
    let _gone = app.handle_shell_effects(&mut host);
    previewing(&mut app, &mut host, window);
    press(&mut app, &mut host, other, &moved(20.0));
    assert!(
        app.palette.layer.is_previewing(),
        "a move with no effect queued edits nothing"
    );
}

#[test]
fn a_release_in_the_palettes_window_takes_the_preview_back() {
    let folder = empty_folder("palette-release");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    let release = Input::Pointer(PointerEvent {
        action: PointerAction::Released(Button::Primary),
        point: Point::new(2.0, 590.0),
        modifiers: Modifiers::default(),
    });
    press(&mut app, &mut host, window, &release);
    taken_back(&app, &host, before);
}

#[test]
fn a_time_counts_nanoseconds_since_1970_if_it_is_after_it() {
    use std::time::{Duration, UNIX_EPOCH};
    let later = UNIX_EPOCH + Duration::from_secs(5);
    assert_eq!(super::nanos_since_epoch(later), Some(5_000_000_000));
    let before = UNIX_EPOCH - Duration::from_secs(1);
    assert_eq!(super::nanos_since_epoch(before), None, "before 1970");
}
