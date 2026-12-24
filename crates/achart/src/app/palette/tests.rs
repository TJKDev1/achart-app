mod removals;
mod rsi;

use std::fs;
use std::path::Path;

use achart_chart::ChartView;
use achart_core::{
    ChartId, ColumnSpec, ColumnType, Context, Node, NodeDescription, NodeError, NodeId, Schema,
    Series, SeriesId, Setting, Settings, Timestamp,
};
use achart_desktop::{
    CommandRef, Cursor, Host, LayerTarget, LogicalSize, MultiWindowApp, NewChart, Owner,
    PaletteAction, PaletteEffect, PlanSources, RowId, Scope, SettingTarget, ShellEffect, Subject,
    TargetScope, Variant, WORKSPACE_FILE, WindowKey,
};
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent,
};
use achart_draw::{Command, Point};
use achart_host::SettingsCodec as _;
use achart_host::palette::{PanePlace, PlanStep};
use achart_host::settings_schema::FieldKind;
use achart_host::topics::{SYMBOL, SymbolChange, TopicMessage as _};
use achart_palette::{CATALOG_WAIT_TIMEOUT_NANOS, check_plan};
use achart_view::{Chart, LinkGroup};

use super::{MODULE_FILE, Origins, palette_sources, run_plan_command, take_back_preview};
use crate::app::tests::{app, press, primary_key};
use crate::app::{AChart, AUTOSAVE_EVERY, PALETTE, PALETTE_ADD, PLUGINS, installed_commands};
use crate::bundled::MOVING_AVERAGE;
use crate::settings_ui::catalog::{changed_entries, input_schema, subject_title};
use crate::settings_ui::search::{Destination, search_fields};
use crate::settings_ui::{Action, Change, EditTarget, SettingsEnv, SettingsUi};
use crate::test_support::{
    PROVIDER_ID, SEARCH_ID, bars_with_volume, empty_folder, line_wasm, moving_average_wasm,
    named_key_press, provider_wasm, redo, search_wasm, shell_wasm, undo, volume_wasm,
};
use crate::{bundled, charts, workspace};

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

/// Asserts that adding a paper account ends the preview first, so its step holds the account alone.
#[test]
fn adding_a_paper_account_takes_the_preview_back_first() {
    let (mut app, mut host, window) = app_with_add(&empty_folder("palette-add-paper"));
    crate::test_support::load_paper(&mut host);
    host.load_plugin(&crate::test_support::feed_wasm(), &[])
        .unwrap();
    let chart = app.windows.window(window).unwrap().focus().unwrap();
    let feed = crate::test_support::add_plugin_node(&mut host, crate::test_support::FEED_ID);
    let layout = workspace::new_chart();
    charts::show_bars(host.graph_mut(), &app.bars, chart, &layout, feed).unwrap();
    host.set_chart_symbol(chart, "ONE".into()).unwrap();
    let before = previewing(&mut app, &mut host, window);
    assert!(app.run_command(&mut host, window, crate::app::trade::ADD_PAPER));
    assert!(!app.palette.layer.is_previewing());
    let kinds = host.graph().descriptions().map(|(_, it)| it.kind.clone());
    let kinds: Vec<_> = kinds.collect();
    assert!(!kinds.iter().any(|kind| kind == PROVIDER_ID), "{kinds:?}");
    assert!(kinds.iter().any(|kind| kind == bundled::PAPER_BROKER));
    app.run_command(&mut host, window, crate::app::UNDO);
    assert_eq!(nodes(&host), before, "one step, with the account alone");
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

/// The app with the moving average and the line, as the bundled plugins load.
fn app_with_average(folder: &Path) -> (AChart, Host, WindowKey) {
    let (mut app, mut host) = app(folder);
    host.load_plugin(&moving_average_wasm(), &[]).unwrap();
    host.load_series_plugin(&line_wasm()).unwrap();
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    (app, host, window)
}

/// Types `query` in the palette's Add scope in `window` and presses Enter.
fn add(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) {
    assert!(app.run_command(host, window, PALETTE_ADD));
    app.text(host, window, TextEvent::Commit(query.into()))
        .unwrap();
    press(app, host, window, &named_key_press(NamedKey::Enter));
}

fn chart_of(app: &AChart, window: WindowKey) -> ChartId {
    app.windows.window(window).unwrap().focus().unwrap()
}

/// The lines on `window`'s chart, in order.
fn lines(app: &AChart, host: &Host, window: WindowKey) -> Vec<SeriesId> {
    let mut lines = super::series_style::series_on(host, chart_of(app, window));
    lines.retain(|&id| host.graph().series(id).unwrap().kind == bundled::LINE);
    lines
}

/// The column, the colour and the dash of each line on `window`'s chart, in order.
fn line_styles(app: &AChart, host: &Host, window: WindowKey) -> Vec<[String; 3]> {
    lines(app, host, window)
        .into_iter()
        .map(|id| {
            let settings = Settings::decode(&host.graph().series(id).unwrap().settings).unwrap();
            ["column", "color", "line_style"].map(|field| settings.str(field).unwrap().to_owned())
        })
        .collect()
}

fn styled(color: &str, dash: &str) -> [String; 3] {
    ["ma", color, dash].map(str::to_owned)
}

#[test]
fn each_average_takes_the_next_series_colour_in_its_adds_undo_step() {
    let folder = empty_folder("palette-average");
    let (mut app, mut host, window) = app_with_average(&folder);
    let expected = [
        styled("{color.line}", "{dash.series-1}"),
        styled("{color.series-2}", "{dash.series-2}"),
        styled("{color.series-3}", "{dash.series-3}"),
    ];

    add(&mut app, &mut host, window, "ema 20");
    assert_eq!(line_styles(&app, &host, window), expected[..1]);
    add(&mut app, &mut host, window, "ma sma 50");
    assert_eq!(line_styles(&app, &host, window), expected[..2]);
    assert_eq!(host.graph().undo_label(), Some("SMA 50 added"));
    assert!(draws_text(&mut app, &mut host, window, "SMA 50 added"));

    // With no inputs named, Enter opens the form, whose preview has the colour already.
    add(&mut app, &mut host, window, "moving average");
    assert!(app.palette.layer.is_previewing());
    assert_eq!(line_styles(&app, &host, window), expected);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Escape),
    );
    app.close_palette(&mut host);
    assert_eq!(
        line_styles(&app, &host, window),
        expected[..2],
        "the preview goes with its colour"
    );

    undo(&mut host, &mut app.windows);
    assert_eq!(line_styles(&app, &host, window), expected[..1], "one step");
    redo(&mut host, &mut app.windows);
    assert_eq!(line_styles(&app, &host, window), expected[..2]);
}

#[test]
fn an_average_named_by_its_type_is_of_that_type() {
    let folder = empty_folder("palette-average-types");
    let (mut app, mut host, window) = app_with_average(&folder);
    for query in ["sma 50", "ema 10"] {
        add(&mut app, &mut host, window, query);
    }
    let average = |line: &SeriesId| {
        let graph = host.graph();
        let node = graph.series(*line).unwrap().inputs[0].node;
        subject_title(&host, Subject::Node(node))
    };
    let averages: Vec<_> = lines(&app, &host, window).iter().map(average).collect();
    assert_eq!(averages, ["SMA 50", "EMA 10"]);
}

/// Steps `app` a second at a time from `from` until the selected Add row shows on the chart.
fn rest_on_row(app: &mut AChart, host: &mut Host, from: i64) {
    for second in from..from + 5 {
        app.before_step(host, Timestamp(second * 1_000_000_000))
            .unwrap();
    }
    assert!(app.palette.layer.is_previewing(), "the row shows");
}

#[test]
fn a_row_that_only_showed_changes_nothing_to_save_or_undo() {
    let folder = empty_folder("palette-row-preview");
    let (mut app, mut host, window) = app_with_average(&folder);
    let theme = EditTarget::App {
        field: achart_desktop::THEME_SETTING.into(),
    };
    let stone = Change::Set(Setting::Str("stone".into()));
    let edit = Action::Edit {
        target: theme,
        change: stone,
    };
    app.apply_settings_actions(&mut host, window, vec![edit]);
    let before = app.content_revision(&host);
    let drawn = lines(&app, &host, window).len();

    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.text(&mut host, window, TextEvent::Commit("ema 20".into()))
        .unwrap();
    rest_on_row(&mut app, &mut host, 1);
    assert_eq!(lines(&app, &host, window).len(), drawn + 1);
    assert_ne!(host.graph().revision(), before, "the graph did change");
    assert_eq!(app.content_revision(&host), before);

    app.close_palette(&mut host);
    assert_eq!(lines(&app, &host, window).len(), drawn);
    assert_eq!(app.content_revision(&host), before);
    app.run_command(&mut host, window, crate::app::UNDO);
    assert_eq!(
        app.appearance.theme,
        bundled::DEFAULT_THEME,
        "Undo still works"
    );
}

#[test]
fn a_second_averages_preview_leaves_the_undo_toast() {
    let folder = empty_folder("palette-row-toast");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let before = app.content_revision(&host);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.text(&mut host, window, TextEvent::Commit("ema 50".into()))
        .unwrap();
    // The second line gets a colour of its own, an edit after the preview's.
    rest_on_row(&mut app, &mut host, 1);
    assert_eq!(app.content_revision(&host), before);
    app.close_palette(&mut host);
    assert_eq!(app.content_revision(&host), before);
    let toast = "EMA 20 added";
    assert!(
        draws_text(&mut app, &mut host, window, toast),
        "still there"
    );
}

/// An app whose saver writes nothing to the folder it returns until the user changes something.
fn tentative_app(folder: &Path) -> (AChart, Host, WindowKey, std::path::PathBuf) {
    let (mut app, mut host, window) = app_with_average(folder);
    let target = folder.join("tentative");
    fs::create_dir_all(&target).unwrap();
    let saver = crate::app::Saver::tentative(target.clone(), &mut host, &app.windows);
    app.saver = Some(saver);
    app.before_step(&mut host, Timestamp(0)).unwrap();
    (app, host, window, target.join(WORKSPACE_FILE))
}

#[test]
fn a_change_since_the_last_step_is_saved_on_the_way_out() {
    let (mut app, mut host, window, file) = tentative_app(&empty_folder("palette-tentative-add"));
    add(&mut app, &mut host, window, "ema 20");
    app.save_leaving(&mut host).unwrap();
    assert!(file.is_file());
}

#[test]
fn a_row_that_only_showed_leaves_a_tentative_workspace_unwritten() {
    let (mut app, mut host, window, file) = tentative_app(&empty_folder("palette-tentative-row"));
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.text(&mut host, window, TextEvent::Commit("ema 20".into()))
        .unwrap();
    rest_on_row(&mut app, &mut host, 1);
    app.close_palette(&mut host);
    app.before_step(&mut host, Timestamp(AUTOSAVE_EVERY))
        .unwrap();
    assert!(!file.exists());
}

#[test]
fn a_save_takes_back_a_row_that_shows() {
    let folder = empty_folder("palette-row-save");
    let (mut app, mut host, window) = app_with_average(&folder);
    app.saver = Some(crate::app::Saver::unsaved(folder.join("saved")));
    fs::create_dir_all(folder.join("saved")).unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    app.text(&mut host, window, TextEvent::Commit("ema 20".into()))
        .unwrap();
    rest_on_row(&mut app, &mut host, 1);
    app.save_leaving(&mut host).unwrap();
    assert!(folder.join("saved").join(WORKSPACE_FILE).is_file());
    assert!(!app.palette.layer.is_previewing());
    assert!(lines(&app, &host, window).is_empty());
}

#[test]
fn a_preview_whose_node_fails_is_taken_back_after_the_step() {
    let folder = empty_folder("palette-failed-preview");
    let (mut app, mut host, window) = app_with_add(&folder);
    let before = previewing(&mut app, &mut host, window);
    app.delivered(&mut host).unwrap();
    assert!(app.palette.layer.is_previewing(), "a step that went well");

    let node = host
        .graph()
        .descriptions()
        .filter(|(_, description)| description.kind == PROVIDER_ID)
        .map(|(node, _)| node)
        .last()
        .unwrap();
    let error = achart_core::RunError::Node {
        node,
        error: NodeError {
            message: "no rows".into(),
        },
    };
    app.step_failed(achart_desktop::DesktopError::Step(vec![error]))
        .unwrap();
    assert!(app.delivered(&mut host).unwrap(), "the windows draw again");
    taken_back(&app, &host, before);
}

#[test]
fn colours_the_app_gives_lines_arent_changes() {
    let folder = empty_folder("palette-average-unchanged");
    let (mut app, mut host, window) = app_with_average(&folder);
    let chart = chart_of(&app, window);
    let changed = |host: &Host| {
        let preferences = crate::preferences::of(host);
        let groups = changed_entries(host, preferences, Some(chart)).0;
        let rows = groups.into_iter().flat_map(|group| group.rows);
        rows.map(|row| format!("{} {}", row.label, row.value))
            .collect::<Vec<_>>()
    };
    for query in ["ema 20", "ema 50"] {
        add(&mut app, &mut host, window, query);
    }
    assert_eq!(changed(&host), ["Length 50 bars"]);
    app.apply_settings_actions(&mut host, window, vec![Action::ResetChart(chart)]);
    assert_eq!(changed(&host), Vec::<String>::new());

    // One the user picks is.
    let own = LayerTarget {
        plugin: bundled::LINE.into(),
        scope: TargetScope::Series(lines(&app, &host, window)[1]),
        variant: Variant::All,
    };
    let picked = Some(Setting::from("{color.series-5}"));
    host.set_layer_value(&own, "color", picked).unwrap();
    assert_eq!(changed(&host), ["Colour Series 5", "Line style Series 2"]);
}

#[test]
fn an_add_whose_values_the_preview_doesnt_show_is_one_step_with_its_colour() {
    let folder = empty_folder("palette-average-late");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "moving average");
    assert!(app.palette.layer.is_previewing());
    let late = PaletteEffect::Activate(PaletteAction::AddPlugin {
        plugin: MOVING_AVERAGE.into(),
        inputs: Settings::new().with("length", 50_i64),
        place: PanePlace::Price,
    });
    assert!(app.apply_palette_effects(&mut host, window, vec![late]));
    assert!(!app.palette.layer.is_previewing());
    assert_eq!(
        line_styles(&app, &host, window)[1..],
        [styled("{color.series-2}", "{dash.series-2}")]
    );
    undo(&mut host, &mut app.windows);
    assert_eq!(lines(&app, &host, window).len(), 1, "one step");
}

/// Types `query` in the palette in `window` and presses Enter, then closes it if it's still open.
fn enter(app: &mut AChart, host: &mut Host, window: WindowKey, query: &str) {
    assert!(app.run_command(host, window, PALETTE));
    app.text(host, window, TextEvent::Commit(query.into()))
        .unwrap();
    press(app, host, window, &named_key_press(NamedKey::Enter));
    app.close_palette(host);
}

#[test]
fn a_phrase_sets_an_averages_source_only_to_a_column_it_can_read() {
    let folder = empty_folder("palette-average-phrase");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let line = lines(&app, &host, window)[0];
    let average = host.graph().series(line).unwrap().inputs[0].node;
    let reads = |host: &Host| {
        let graph = host.graph();
        let settings = Settings::decode(&graph.description(average).unwrap().settings).unwrap();
        let is_fed = !graph.connections(average).is_empty();
        (settings.str("source").unwrap().to_owned(), is_fed)
    };
    enter(&mut app, &mut host, window, "source clo");
    assert_eq!(reads(&host), ("close".to_owned(), true), "no such column");
    enter(&mut app, &mut host, window, "source high");
    assert_eq!(reads(&host), ("high".to_owned(), true));
}

#[test]
fn a_phrase_adds_an_average_only_of_a_column_the_chart_has() {
    let folder = empty_folder("palette-average-add-column");
    let (mut app, mut host, window) = app_with_average(&folder);
    for query in ["ema 20 clo", "sma 50 btc"] {
        add(&mut app, &mut host, window, query);
        app.close_palette(&mut host);
        assert_eq!(lines(&app, &host, window), [], "{query}");
        app.open_palette(&mut host, window, None, None);
        app.text(&mut host, window, TextEvent::Commit(query.into()))
            .unwrap();
        let rows = app.palette.layer.palette().rows();
        let adds = rows.iter().filter(|row| {
            matches!(&row.action, PaletteAction::AddPlugin { plugin, .. } if plugin == MOVING_AVERAGE)
        });
        assert_eq!(adds.count(), 0, "{query}");
        app.close_palette(&mut host);
    }
    add(&mut app, &mut host, window, "ema 20 high");
    let line = lines(&app, &host, window)[0];
    let average = host.graph().series(line).unwrap().inputs[0].node;
    let settings = &host.graph().description(average).unwrap().settings;
    let settings = Settings::decode(settings).unwrap();
    assert_eq!(settings.str("source"), Ok("high"));
}

#[test]
fn a_column_setting_offers_its_inputs_columns_and_stays_text_with_none() {
    let folder = empty_folder("palette-average-choices");
    let (app, host, window) = app_with_average(&folder);
    let source_of_defaults = |chart: Option<ChartId>| {
        let mut sources = achart_desktop::PaletteSources::default();
        super::rows::add_settings(&mut sources, &host, &app.app_choices, chart);
        let found = sources.settings.into_iter().find(|setting| {
            setting.field.name == "source"
                && matches!(
                    &setting.target,
                    SettingTarget::Defaults { plugin_id, .. } if plugin_id == MOVING_AVERAGE
                )
        });
        found.unwrap().field.kind
    };
    let FieldKind::Choice { default, options } = source_of_defaults(Some(chart_of(&app, window)))
    else {
        panic!("expected a choice of columns");
    };
    assert_eq!(default, "close");
    let options: Vec<_> = options
        .iter()
        .map(|option| (&*option.value, &*option.label))
        .collect();
    assert_eq!(options[..2], [("open", "Open"), ("high", "High")]);
    assert!(matches!(source_of_defaults(None), FieldKind::Column { .. }));
}

#[test]
fn a_lines_column_is_a_choice_though_its_default_isnt_one() {
    let folder = empty_folder("palette-line-column");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let line = lines(&app, &host, window)[0];
    let mut sources = achart_desktop::PaletteSources::default();
    let chart = Some(chart_of(&app, window));
    super::rows::add_settings(&mut sources, &host, &app.app_choices, chart);
    let column = sources.settings.iter().find(|setting| {
        setting.field.name == "column"
            && matches!(&setting.target, SettingTarget::Series { series, .. } if *series == line)
    });
    let FieldKind::Choice { default, options } = &column.unwrap().field.kind else {
        panic!("expected a choice of columns");
    };
    assert_eq!(default, "close");
    let options: Vec<_> = options.iter().map(|option| &*option.value).collect();
    assert_eq!(options, ["ma"]);
}

#[test]
fn an_adds_column_is_a_choice_only_with_its_default() {
    let folder = empty_folder("palette-add-column-default");
    let (app, host, window) = app_with_average(&folder);
    let chart = Some(chart_of(&app, window));
    for (name, is_choice) in [("high", true), ("vwap", false)] {
        let mut sources = palette_sources(
            &host,
            &app.user_commands(&host),
            &app.keymap,
            &app.origins(),
        );
        let fields = |sources: &mut achart_desktop::PaletteSources| {
            let average = sources
                .add_plugins
                .iter_mut()
                .find(|plugin| plugin.plugin_id == MOVING_AVERAGE);
            let groups = &mut average.unwrap().schema.groups;
            let mut fields = groups.iter_mut().flat_map(|group| &mut group.fields);
            let source = fields.find(|field| field.name == "source").unwrap();
            if let FieldKind::Column { default, .. } = &mut source.kind {
                *default = name.into();
            }
            source.kind.clone()
        };
        fields(&mut sources);
        super::rows::choose_add_columns(&mut sources, &host, chart);
        let kind = fields(&mut sources);
        assert_eq!(
            matches!(kind, FieldKind::Choice { .. }),
            is_choice,
            "{name}"
        );
    }
}

#[test]
fn an_average_beside_volume_is_on_the_prices_axis() {
    let folder = empty_folder("palette-average-volume");
    let (mut app, mut host, _) = app_with_average(&folder);
    host.load_series_plugin(&volume_wasm()).unwrap();
    let sample = workspace::sample_node(&host).unwrap();
    let bars = bars_with_volume();
    let window = charts::open_window(&mut host, &mut app.windows, &bars, sample).unwrap();
    let axes = |app: &AChart, host: &Host| {
        let graph = host.graph();
        let chart = chart_of(app, window);
        let (_, candles) = charts::candles_of(graph, chart).unwrap();
        let (_, volume) = charts::volume_of(graph, chart).unwrap();
        let line = graph.series(lines(app, host, window)[0]).unwrap();
        [candles, line, volume].map(|series| series.placements[0].axis)
    };
    add(&mut app, &mut host, window, "moving average");
    assert!(app.palette.layer.is_previewing());
    let [price, preview, volume] = axes(&app, &host);
    assert_ne!(price, volume);
    assert_eq!(preview, price);
    let added = PaletteEffect::Activate(PaletteAction::AddPlugin {
        plugin: MOVING_AVERAGE.into(),
        inputs: Settings::new().with("length", 50_i64),
        place: PanePlace::Price,
    });
    assert!(app.apply_palette_effects(&mut host, window, vec![added]));
    assert!(!app.palette.layer.is_previewing());
    assert_eq!(axes(&app, &host)[1], price, "and once added");
}

#[test]
fn a_colour_the_user_set_for_every_line_stays() {
    let folder = empty_folder("palette-average-own-colour");
    let (mut app, mut host, window) = app_with_average(&folder);
    let every_line = LayerTarget {
        plugin: bundled::LINE.into(),
        scope: TargetScope::Workspace,
        variant: Variant::All,
    };
    add(&mut app, &mut host, window, "ema 20");
    let chosen = Some(Setting::from("{color.series-1}"));
    host.set_layer_value(&every_line, "color", chosen).unwrap();
    add(&mut app, &mut host, window, "ema 50");
    assert_eq!(
        line_styles(&app, &host, window)[1],
        styled("{color.series-1}", "{dash.series-2}"),
        "only the dash follows, which the user didn't set"
    );
}

#[test]
fn a_plans_averages_take_their_colours_in_the_plans_step() {
    let folder = empty_folder("palette-average-plan");
    let (mut app, mut host, window) = app_with_average(&folder);
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let step = |length: i64| PlanStep::Add {
        plugin: MOVING_AVERAGE.into(),
        inputs: Settings::new().with("length", length),
        place: PanePlace::Price,
    };
    let checked = check_plan(&[step(20), step(50)], &app.palette.plans.environment());
    let run = PaletteEffect::RunPlan {
        steps: checked.steps,
        undo_title: "Add two".into(),
    };
    assert!(app.apply_palette_effects(&mut host, window, vec![run]));
    let colours: Vec<String> = line_styles(&app, &host, window)
        .into_iter()
        .map(|[_, color, _]| color)
        .collect();
    assert_eq!(colours, ["{color.line}", "{color.series-2}"]);
    assert_eq!(host.graph().undo_label(), Some("Add two"));
    undo(&mut host, &mut app.windows);
    assert!(lines(&app, &host, window).is_empty(), "one step");
}

#[test]
fn an_average_draws_and_is_renamed_after_its_length_and_type_change() {
    let folder = empty_folder("palette-average-settings");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let line = lines(&app, &host, window)[0];
    let node = host.graph().series(line).unwrap().inputs[0].node;
    let own = LayerTarget {
        plugin: MOVING_AVERAGE.into(),
        scope: TargetScope::Node(node),
        variant: Variant::All,
    };
    let titles = |host: &Host| {
        [Subject::Node(node), Subject::Series(line)].map(|subject| subject_title(host, subject))
    };
    assert_eq!(titles(&host), ["EMA 20", "EMA 20 line"]);
    for (field, value, title) in [
        ("length", Setting::from(50_i64), "EMA 50"),
        ("type", Setting::from("sma"), "SMA 50"),
    ] {
        host.set_layer_value(&own, field, Some(value.clone()))
            .unwrap();
        let resolved = host.resolve_settings(Subject::Node(node)).unwrap();
        assert_eq!(resolved.settings.get(field), Some(&value));
        assert_eq!(titles(&host), [title.to_owned(), format!("{title} line")]);
        app.before_step(&mut host, Timestamp(1_000_000_000_000_000))
            .unwrap();
        host.step(Timestamp(1_000_000_000_000_000)).unwrap();
        app.draw(&mut host, window, SIZE).unwrap();
        let problems = host.series_mut().take_problems();
        assert!(problems.is_empty(), "{field}: {problems:?}");
    }
    let average = host.graph().output(node.output(0)).unwrap();
    assert!(average.row_count() > 0, "it has values");
}

#[test]
fn a_workspace_with_averages_opens_again_with_and_without_the_plugin() {
    let folder = empty_folder("palette-average-reopen");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    add(&mut app, &mut host, window, "ema 50");
    let before = line_styles(&app, &host, window);
    host.save_workspace(&folder, &app.windows.saved()).unwrap();
    for with_plugin in [true, false] {
        let mut again = crate::test_support::host_with_sample(&folder);
        again.load_series_plugin(&line_wasm()).unwrap();
        if with_plugin {
            again.load_plugin(&moving_average_wasm(), &[]).unwrap();
        }
        let started = workspace::open(
            &mut again,
            &folder,
            crate::in_use::Access::Free,
            workspace::Location::Named,
        )
        .unwrap();
        let (windows, _) = crate::open_windows(
            &mut again,
            &started,
            &crate::test_support::bars(),
            &mut achart_desktop::Dialogs::new(),
        )
        .unwrap();
        app.windows = windows;
        let window = app.windows.keys()[0];
        assert!(
            charts::candles_of(again.graph(), chart_of(&app, window)).is_some(),
            "the chart opens (plugin loaded: {with_plugin})"
        );
        assert_eq!(
            line_styles(&app, &again, window),
            before,
            "with its averages' lines (plugin loaded: {with_plugin})"
        );
        again.save_workspace(&folder, &app.windows.saved()).unwrap();
    }
}

#[test]
fn the_add_rows_are_the_indicators_not_the_sources() {
    let folder = empty_folder("palette-average-rows");
    let (mut app, mut host, window) = app_with_average(&folder);
    let catalog = crate::test_support::catalog_wasm();
    host.load_plugin(&catalog, &[]).unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_ADD));
    let rows: Vec<_> = app
        .palette
        .inputs
        .commands
        .add_plugins
        .iter()
        .map(|plugin| (plugin.plugin_id.as_str(), plugin.name.as_str()))
        .collect();
    assert_eq!(rows, [(MOVING_AVERAGE, "Moving average")]);
}

/// Opens Settings in `window` and makes one edit there, as its controls do.
fn edit(app: &mut AChart, host: &mut Host, window: WindowKey, target: EditTarget, value: &str) {
    let change = Change::Set(Setting::from(value));
    app.apply_settings_actions(host, window, vec![Action::Edit { target, change }]);
}

/// Steps `host` until no node asks for more, and returns how many rows `node` gives, if any.
fn rows_of(host: &mut Host, node: NodeId) -> Option<usize> {
    for _ in 0..10 {
        host.step(Timestamp(1_000_000_000_000_000)).unwrap();
    }
    Some(host.graph().output(node.output(0))?.row_count())
}

#[test]
fn an_average_reads_again_once_its_source_is_a_column_again() {
    let folder = empty_folder("palette-average-source");
    let (mut app, mut host, window) = app_with_average(&folder);
    // With the defaults, so an edit of them reaches it.
    let saved = charts::your_defaults(&host, MOVING_AVERAGE);
    let to_chart = achart_desktop::AddToChart {
        plugin: MOVING_AVERAGE,
        inputs: &Settings::new(),
        chart: chart_of(&app, window),
        pane: achart_desktop::PaneChoice::Price,
        series: bundled::LINE,
        your_defaults: saved.as_your_defaults(),
    };
    let node = app.windows.add_to_chart(&mut host, &to_chart).unwrap().node;
    let rows = rows_of(&mut host, node);
    assert!(rows.is_some_and(|rows| rows > 0));
    let field = || "source".to_owned();
    let defaults = EditTarget::Plugin {
        plugin: MOVING_AVERAGE.into(),
        field: field(),
    };
    let own = EditTarget::Layer {
        target: LayerTarget {
            plugin: MOVING_AVERAGE.into(),
            scope: TargetScope::Node(node),
            variant: Variant::All,
        },
        field: field(),
    };
    for target in [defaults, own] {
        edit(&mut app, &mut host, window, target.clone(), "clo");
        assert_eq!(rows_of(&mut host, node), None, "no such column: {target:?}");
        let schema = input_schema(&host, Subject::Node(node)).unwrap();
        assert!(
            schema.columns.iter().any(|column| column.name == "high"),
            "the form still offers the chart's columns"
        );
        edit(&mut app, &mut host, window, target.clone(), "close");
        assert_eq!(rows_of(&mut host, node), rows, "it reads again: {target:?}");
        assert!(press(&mut app, &mut host, window, &primary_key("z", false)));
        assert_eq!(rows_of(&mut host, node), None, "one step back: {target:?}");
        assert!(press(&mut app, &mut host, window, &primary_key("z", true)));
        assert_eq!(rows_of(&mut host, node), rows, "and again: {target:?}");
    }
}

#[test]
fn a_chart_reset_keeps_each_averages_line_and_colour() {
    let folder = empty_folder("palette-average-reset");
    let (mut app, mut host, window) = app_with_average(&folder);
    for query in ["ema 20", "ema 50", "ema 100"] {
        add(&mut app, &mut host, window, query);
    }
    let styles = line_styles(&app, &host, window);
    let reset = Action::ResetChart(chart_of(&app, window));
    app.apply_settings_actions(&mut host, window, vec![reset]);
    assert_eq!(line_styles(&app, &host, window), styles);
    assert_eq!(host.graph().undo_label(), Some("Chart reset"));
    let node = host
        .graph()
        .series(lines(&app, &host, window)[1])
        .unwrap()
        .inputs[0]
        .node;
    assert_eq!(
        subject_title(&host, Subject::Node(node)),
        "EMA 20",
        "a typed length goes back to the default"
    );
    undo(&mut host, &mut app.windows);
    assert_eq!(
        subject_title(&host, Subject::Node(node)),
        "EMA 50",
        "one step"
    );
    assert_eq!(line_styles(&app, &host, window), styles);
}

#[test]
fn a_reset_of_a_lines_column_keeps_the_one_it_can_draw() {
    let folder = empty_folder("palette-average-column");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let line = lines(&app, &host, window)[0];
    let target = EditTarget::Layer {
        target: LayerTarget {
            plugin: bundled::LINE.into(),
            scope: TargetScope::Series(line),
            variant: Variant::All,
        },
        field: "column".into(),
    };
    let change = Change::Reset;
    let reset = Action::Edit { target, change };
    app.apply_settings_actions(&mut host, window, vec![reset]);
    let expected = styled("{color.line}", "{dash.series-1}");
    assert_eq!(line_styles(&app, &host, window), [expected]);
}

/// A node with two values a row, as bands have, which sends none.
#[derive(Debug)]
struct Bands;

impl Node for Bands {
    fn inputs(&self) -> Vec<Schema> {
        vec![columns(&["close"])]
    }

    fn outputs(&self) -> Vec<Schema> {
        vec![columns(&["upper", "lower"])]
    }

    fn update(
        &mut self,
        _: &mut Context<'_>,
        _: &[achart_core::Input<'_>],
    ) -> Result<Vec<Vec<achart_core::Change>>, NodeError> {
        Ok(vec![Vec::new()])
    }
}

/// A schema keyed by `time` with `f64` columns named `names`.
fn columns(names: &[&str]) -> Schema {
    let values = names
        .iter()
        .map(|&name| ColumnSpec::new(name, ColumnType::F64));
    Schema {
        columns: std::iter::once(ColumnSpec::new("time", ColumnType::Timestamp))
            .chain(values)
            .collect(),
        key: Some(ColumnType::Timestamp),
        tags: Vec::new(),
    }
}

#[test]
fn a_chart_reset_keeps_the_column_of_each_line_of_a_node_with_two() {
    let folder = empty_folder("palette-bands-reset");
    let (mut app, mut host, window) = app_with_average(&folder);
    // An average's line is one to copy.
    add(&mut app, &mut host, window, "ema 20");
    let average = lines(&app, &host, window)[0];
    let line = host.graph().series(average).unwrap().clone();
    let chart = chart_of(&app, window);
    let bars = charts::bars_of(host.graph(), chart).unwrap();
    let description = NodeDescription {
        kind: "test.bands".into(),
        settings: Vec::new(),
        settings_version: 1,
    };
    let graph = host.graph_mut();
    let owner = achart_core::Owner::Chart(chart);
    let bands = graph
        .add_owned(Box::new(Bands), description, owner)
        .unwrap();
    graph.connect(bars, bands.input(0)).unwrap();
    for column in ["upper", "lower"] {
        let settings = Settings::decode(&line.settings).unwrap();
        let band = Series {
            settings: settings.with("column", column).encode().unwrap(),
            inputs: vec![bands.output(0)],
            ..line.clone()
        };
        host.graph_mut().add_series(band).unwrap();
    }
    // Which of a node's two columns a line draws is the user's choice.
    let changed = changed_entries(&host, crate::preferences::of(&host), Some(chart));
    let mut rows = changed.0.iter().flat_map(|group| &group.rows);
    assert!(rows.any(|row| row.value == "Lower"), "{changed:?}");
    app.apply_settings_actions(&mut host, window, vec![Action::ResetChart(chart)]);
    let drawn: Vec<String> = line_styles(&app, &host, window)
        .into_iter()
        .map(|[column, ..]| column)
        .collect();
    assert_eq!(drawn, ["ma", "upper", "lower"]);
}

#[test]
fn source_offers_the_bars_columns_in_search_and_on_both_pages() {
    let folder = empty_folder("palette-average-columns");
    let (mut app, mut host, window) = app_with_average(&folder);
    add(&mut app, &mut host, window, "ema 20");
    let bars = ["open", "high", "low", "close", "volume"];
    let chart = chart_of(&app, window);
    let env = SettingsEnv {
        host: &host,
        preferences: crate::preferences::of(&host),
        theme: &app.theme,
        choices: &app.app_choices,
        bars: app.shell_bars(&host, window),
    };
    let results = search_fields(env, Some(chart), "source");
    let columns_of = |page: &str, place: &str| {
        let mut hits = results.hits.iter();
        let hit = hits.find(|hit| (hit.page_name.as_str(), hit.place) == (page, place));
        hit.unwrap().columns.clone()
    };
    assert_eq!(columns_of("EMA 20", "This chart"), bars);
    let defaults = columns_of("Moving average", "All charts");
    assert_eq!(defaults, bars, "your defaults");
    assert_eq!(columns_of("EMA 20 line", "This chart"), ["ma"]);

    let line = lines(&app, &host, window)[0];
    let node = host.graph().series(line).unwrap().inputs[0].node;
    let pages = [
        Destination::Subject(Subject::Node(node)),
        Destination::Plugin(MOVING_AVERAGE.into()),
    ];
    for page in pages {
        let mut screen = SettingsUi::open_full(window, Some(chart));
        screen.open_destination(&host, page.clone());
        assert_eq!(screen.form_columns(&host, "source"), bars, "{page:?}");
    }
}

#[test]
fn volumes_colours_dont_count_towards_an_averages() {
    let folder = empty_folder("palette-average-volume");
    let (mut app, mut host, _) = app_with_average(&folder);
    host.load_series_plugin(&volume_wasm()).unwrap();
    let sample = workspace::sample_node(&host).unwrap();
    let bars = bars_with_volume();
    let window = charts::open_window(&mut host, &mut app.windows, &bars, sample).unwrap();
    let (volume, _) = charts::volume_of(host.graph(), chart_of(&app, window)).unwrap();
    let own = LayerTarget {
        plugin: bundled::VOLUME.into(),
        scope: TargetScope::Series(volume),
        variant: Variant::All,
    };
    for (field, colour) in [("up", "{color.series-1}"), ("down", "{color.series-2}")] {
        let colour = Some(Setting::from(colour));
        host.set_layer_value(&own, field, colour).unwrap();
    }
    for query in ["ema 20", "ema 50"] {
        add(&mut app, &mut host, window, query);
    }
    assert_eq!(
        line_styles(&app, &host, window),
        [
            styled("{color.line}", "{dash.series-1}"),
            styled("{color.series-2}", "{dash.series-2}")
        ]
    );
}
