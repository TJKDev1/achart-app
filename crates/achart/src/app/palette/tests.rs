use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_core::{Settings, Timestamp};
use achart_desktop::{
    Cursor, Host, LogicalSize, MultiWindowApp, NewChart, PaletteAction, PaletteEffect, PlanSources,
    RowId, Scope, ShellEffect, WindowKey,
};
use achart_draw::input::{
    Button, Input, KeyEvent, KeyState, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::palette::{PanePlace, PlanStep};
use achart_host::topics::{SYMBOL, SymbolChange, TopicMessage as _};
use achart_palette::{CATALOG_WAIT_TIMEOUT_NANOS, check_plan};

use super::{Origins, run_plan_command};
use crate::app::tests::{app, press, primary_key};
use crate::app::{AChart, PALETTE_ADD, PLUGINS, commands};
use crate::test_support::{
    PROVIDER_ID, SEARCH_ID, empty_folder, line_wasm, named_key_press, provider_wasm, search_wasm,
    shell_wasm,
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
fn open_other(app: &mut AChart, host: &mut Host) -> WindowKey {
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
fn the_shell_opens_the_palette_and_the_picker_takes_symbols() {
    let folder = empty_folder("palette-shell");
    let (mut app, mut host, window) = app_with_add(&folder);
    let open = |scope| ShellEffect::OpenPalette {
        window,
        scope,
        anchor: None,
    };
    assert!(app.apply_shell_effect(&mut host, open(Some(Scope::Ask))));
    assert_eq!(app.palette.layer.palette().scope(), Some(Scope::Ask));
    app.close_palette(&mut host);
    assert!(app.apply_shell_effect(&mut host, open(Some(Scope::Symbols))));
    assert!(app.picker.is_some(), "the picker opens symbols");
    assert!(!app.palette.layer.is_open());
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
        .rows
        .history
        .get(&RowId::app_command(PLUGINS))
        .unwrap();
    assert_eq!(recorded.count, 1, "the history keeps the pick for Recent");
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
    crate::test_support::undo(&mut host, &mut app.windows);
    assert_eq!(nodes(&host), before, "one undo takes it back");
}

#[test]
fn an_add_that_fails_is_reported_and_draws() {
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
fn text_in_another_window_takes_the_preview_back_unless_it_loses_the_keyboard() {
    let folder = empty_folder("palette-text");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    let before = previewing(&mut app, &mut host, window);
    app.text(&mut host, other, TextEvent::FocusLost).unwrap();
    assert!(
        app.palette.layer.is_previewing(),
        "the user clicked into the palette's window"
    );
    app.text(&mut host, other, TextEvent::Commit("1".into()))
        .unwrap();
    taken_back(&app, &host, before);
}

#[test]
fn a_linked_symbol_takes_the_preview_back() {
    let folder = empty_folder("palette-symbol");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    host.deliver();
    app.delivered(&mut host).unwrap();
    assert!(
        app.palette.layer.is_previewing(),
        "a delivery without a symbol keeps it"
    );
    let change = SymbolChange {
        source: "test.watchlist".into(),
        group: Some(1),
        symbol: "ETH".into(),
    };
    host.bus()
        .publish(SYMBOL, change.encode().unwrap())
        .unwrap();
    host.deliver();
    app.delivered(&mut host).unwrap();
    taken_back(&app, &host, before);
}

#[test]
fn closing_another_window_takes_the_preview_back_and_the_palettes_closes_it() {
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
        modifiers: achart_draw::input::Modifiers::default(),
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
    app.trust.open_manager(&host).unwrap();
    press(&mut app, &mut host, window, &named_key_press(NamedKey::Tab));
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
    let saved = fs::read_to_string(folder.join(achart_desktop::WORKSPACE_FILE)).unwrap();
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
    crate::test_support::undo(&mut host, &mut app.windows);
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
    assert_eq!(app.palette.rows.now, now, "the time, while closed too");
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
        PlanSources::gather(&host, &commands(), chart),
        "the plans see the node the chart just got"
    );
    let snapshot = app.palette.rows.chart.as_ref().unwrap();
    assert_eq!(snapshot.symbol, bundled::SAMPLE_SYMBOL);
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .map(|node| node.plugin.as_str())
            .collect::<Vec<_>>(),
        [PROVIDER_ID]
    );
    assert!(
        !app.palette.take_redraw(),
        "with no provider, a quiet step draws nothing"
    );
}

#[test]
fn bundled_plugins_come_first_and_installed_ones_by_their_install() {
    let folder = empty_folder("palette-origins");
    let installs = folder.join("plugins");
    let module = installs.join(PROVIDER_ID).join("plugin.wasm");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    let origins = Origins {
        installs,
        table: bundled::table(),
    };
    assert_eq!(
        origins.of(bundled::SAMPLE_SOURCE),
        (true, Timestamp(0)),
        "bundled"
    );
    let (bundled, installed_at) = origins.of(PROVIDER_ID);
    assert!(!bundled);
    assert!(installed_at > Timestamp(0), "when its module was written");
    assert_eq!(
        origins.of("not.installed"),
        (false, Timestamp(0)),
        "no module"
    );
}

#[test]
fn the_add_rows_know_their_plugins_install() {
    let folder = empty_folder("palette-add-origins");
    let (mut app, mut host, window) = app_with_add(&folder);
    let module = installed_module(&app.data);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let add = app
        .palette
        .rows
        .sources
        .add_plugins
        .iter()
        .find(|plugin| plugin.plugin_id == PROVIDER_ID)
        .unwrap();
    assert!(!add.bundled);
    assert!(add.installed_at > Timestamp(0));
}

/// Where `test.provider`'s module would be if the user had installed it in `data`.
fn installed_module(data: &Path) -> std::path::PathBuf {
    crate::installed::folder_in(data)
        .folder()
        .join(PROVIDER_ID)
        .join("plugin.wasm")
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
        modifiers: achart_draw::input::Modifiers::default(),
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
        command: "toggle-toolbar".into(),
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
fn the_providers_know_their_plugins_install() {
    let folder = empty_folder("palette-provider-origins");
    let (mut app, mut host, window) = app_with_add(&folder);
    host.load_plugin(&search_wasm(), &[]).unwrap();
    let module = crate::installed::folder_in(&app.data)
        .folder()
        .join(SEARCH_ID)
        .join("plugin.wasm");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    press(&mut app, &mut host, window, &primary_key("k", false));
    let providers = app.palette.rows.providers.search_providers_mut();
    assert_eq!(providers.len(), 1, "its instance started");
    assert!(!providers[0].bundled);
    assert!(providers[0].installed_at > Timestamp(0));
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
fn an_undo_that_closes_the_palettes_window_closes_the_palette() {
    let folder = empty_folder("palette-undo-window");
    let (mut app, mut host, window) = app_with_add(&folder);
    let other = open_other(&mut app, &mut host);
    assert!(app.run_command(&mut host, other, PALETTE_ADD));
    press(&mut app, &mut host, window, &primary_key("z", false));
    assert!(!app.windows.keys().contains(&other), "the undo closed it");
    assert!(!app.palette.layer.is_open());
}
