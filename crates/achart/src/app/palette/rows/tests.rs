use std::fs;
use std::path::{Path, PathBuf};

use achart_core::{NodeId, Setting, Timestamp};
use achart_desktop::{
    ChartWindow, Host, LayerTarget, MODE_SETTING, MultiWindowApp as _, PaletteAction,
    PaletteEffect, Scope, SettingTarget, ShellEffect, Subject, TargetScope, ThemeFiles, Variant,
    WORKSPACE_FILE, WindowKey,
};
use achart_draw::input::{NamedKey, TextEvent};
use achart_host::catalog::{Entry, EntryKind};
use achart_host::settings_schema::ToSchema;
use achart_palette::{CatalogEntry, RowKind, RowValue, SymbolSearch, Workspace};

use super::{node_layer, setting_edit, workspace_rows};
use crate::app::tests::{app, press, primary_key};
use crate::app::{
    AChart, OPEN, PALETTE_PIN, PALETTE_SETTINGS, PALETTE_SYMBOLS, PALETTE_WORKSPACES, commands,
};
use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::picker::read_pins;
use crate::test_support::{
    BROKEN_CATALOG_ID, CATALOG_ID, NET_CATALOG_ID, SECOND_CATALOG_ID, broken_catalog_wasm,
    catalog_wasm, empty_folder, named_key_press, net_catalog_wasm, second_catalog_wasm,
};
use crate::{in_use, preferences, workspace};

/// The app with the catalog test plugin, and its first window.
fn app_with_catalog(name: &str) -> (AChart, Host, WindowKey) {
    let folder = empty_folder(name);
    let (mut app, mut host) = app(&folder);
    host.load_plugin(&catalog_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    let window = app.windows.keys()[0];
    (app, host, window)
}

/// Steps the app `steps` times, a quarter of a second apart, from `from` seconds.
fn step(app: &mut AChart, host: &mut Host, from: i64, steps: i64) {
    for at in 0..steps {
        let now = Timestamp((from * 4 + at) * 250_000_000);
        app.step_palette(host, now);
    }
}

/// The titles of the palette's rows of `kind`.
fn titles(app: &AChart, kind: RowKind) -> Vec<String> {
    app.palette
        .layer
        .palette()
        .rows()
        .iter()
        .filter(|row| row.kind == kind)
        .map(|row| row.title.clone())
        .collect()
}

/// Runs `action` as a picked row in `window`, and says whether the windows draw again.
fn run(app: &mut AChart, host: &mut Host, window: WindowKey, action: PaletteAction) -> bool {
    app.apply_palette_effects(host, window, vec![PaletteEffect::Activate(action)])
}

/// The chart `window` shows first.
fn chart_symbol(app: &AChart, host: &Host, window: WindowKey) -> String {
    let chart = app.windows.window(window).and_then(ChartWindow::focus);
    host.graph().chart(chart.unwrap()).unwrap().symbol.clone()
}

#[test]
fn each_new_scope_command_opens_the_palette_on_its_scope() {
    let (mut app, mut host, window) = app_with_catalog("palette-new-scopes");
    for (command, scope) in [
        (PALETTE_SYMBOLS, Scope::Symbols),
        (PALETTE_SETTINGS, Scope::Settings),
        (PALETTE_WORKSPACES, Scope::Workspaces),
    ] {
        assert!(app.run_command(&mut host, window, command), "{command}");
        assert_eq!(app.palette.layer.palette().scope(), Some(scope));
    }
}

#[test]
fn the_new_scopes_come_unbound() {
    let bound: Vec<String> = commands()
        .keybindings
        .iter()
        .map(|binding| binding.command.clone())
        .collect();
    for command in [PALETTE_SYMBOLS, PALETTE_SETTINGS, PALETTE_WORKSPACES] {
        assert!(!bound.iter().any(|id| id == command), "{command}");
    }
}

#[test]
fn the_shell_opens_the_palette_on_its_symbols() {
    let (mut app, mut host, window) = app_with_catalog("palette-shell-symbols");
    let open = ShellEffect::OpenPalette {
        window,
        scope: Some(Scope::Symbols),
        anchor: None,
    };
    assert!(app.apply_shell_effect(&mut host, open));
    assert_eq!(app.palette.layer.palette().scope(), Some(Scope::Symbols));
    assert!(app.picker.is_none(), "not the picker");
}

#[test]
fn the_palette_and_the_picker_never_share_the_catalogs() {
    let (mut app, mut host, window) = app_with_catalog("palette-picker-apart");
    assert!(app.run_command(&mut host, window, OPEN));
    assert!(app.picker.is_some());
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    assert!(app.picker.is_none(), "the palette closes the picker");
    assert!(app.palette.inputs.catalogs.is_some());
    assert!(app.run_command(&mut host, window, OPEN));
    assert!(
        !app.palette.layer.is_open(),
        "the picker closes the palette"
    );
    assert!(app.palette.inputs.catalogs.is_none(), "and its catalogs");
    assert!(app.picker.is_some());
}

#[test]
fn symbols_list_the_charts_source_and_open_as_the_picker_opens_them() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    assert_eq!(
        host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID],
        "the box opens on the first source with no query"
    );
    app.text(&mut host, window, TextEvent::Commit("sym007".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    assert_eq!(titles(&app, RowKind::Symbol), ["SYM007/USD"]);
    let row = app.palette.inputs.symbols.first().unwrap();
    assert!(!row.bundled);
    assert_eq!(row.plugin_name, CATALOG_ID, "the plugin has no name");
    assert!(
        row.installed_at > Timestamp(0),
        "not installed by the user, so it sorts last"
    );
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert_eq!(chart_symbol(&app, &host, window), "SYM007");
    assert!(!app.palette.layer.is_open());
    assert_eq!(
        host.open_catalogs().count(),
        0,
        "closing stops the catalogs"
    );
    assert!(app.palette.inputs.symbols.is_empty());
}

#[test]
fn enter_waits_for_the_catalog_and_opens_what_it_listed() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-wait");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym042".into()))
        .unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(app.palette.layer.is_open(), "Enter waits for the catalog");
    // The first step holds the query back while the user types; the next sends it and takes
    // the answer, well inside the wait.
    step(&mut app, &mut host, 1, 2);
    assert_eq!(chart_symbol(&app, &host, window), "SYM042");
    assert!(!app.palette.layer.is_open());
}

#[test]
fn outside_symbols_only_a_catalog_with_no_network_gets_the_symbol_word() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-unscoped");
    host.load_plugin(&net_catalog_wasm(), &[]).unwrap();
    assert!(app.run_command(&mut host, window, crate::app::PALETTE));
    assert_eq!(host.open_catalogs().count(), 0, "no query, nothing asked");
    app.text(&mut host, window, TextEvent::Commit("sym119".into()))
        .unwrap();
    let open: Vec<String> = host.open_catalogs().map(str::to_owned).collect();
    assert_eq!(open, [CATALOG_ID], "not {NET_CATALOG_ID}");
    step(&mut app, &mut host, 1, 3);
    assert_eq!(titles(&app, RowKind::Symbol), ["SYM119/USD"]);
    app.text(
        &mut host,
        window,
        TextEvent::Commit(" why is it down".into()),
    )
    .unwrap();
    assert!(
        titles(&app, RowKind::Symbol).is_empty(),
        "a sentence has no symbol word, so the list for the last one goes"
    );
}

#[test]
fn a_symbol_no_longer_listed_opens_nothing() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-gone");
    let before = chart_symbol(&app, &host, window);
    let action = PaletteAction::OpenCatalogEntry {
        plugin: CATALOG_ID.into(),
        entry_id: "SYM001".into(),
        timeframe: None,
    };
    assert!(!run(&mut app, &mut host, window, action));
    assert_eq!(chart_symbol(&app, &host, window), before);
}

#[test]
fn a_symbol_opens_in_its_timeframe() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-timeframe");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym003".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    let action = PaletteAction::OpenCatalogEntry {
        plugin: CATALOG_ID.into(),
        entry_id: "SYM003".into(),
        timeframe: Some(1),
    };
    assert!(run(&mut app, &mut host, window, action));
    let chart = app.windows.window(window).and_then(ChartWindow::focus);
    let state = host.graph().chart(chart.unwrap()).unwrap();
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        ("SYM003", "5m")
    );
}

/// The setting the palette lists whose field is `field`.
fn setting<'a>(app: &'a AChart, field: &str) -> &'a achart_desktop::PaletteSetting {
    app.palette
        .inputs
        .commands
        .settings
        .iter()
        .find(|setting| {
            setting.field.name == field && !matches!(setting.target, SettingTarget::Defaults { .. })
        })
        .unwrap_or_else(|| panic!("no {field} row"))
}

#[test]
fn settings_list_the_apps_and_the_charts_with_their_values() {
    let (mut app, mut host, window) = app_with_catalog("palette-settings");
    assert!(app.run_command(&mut host, window, PALETTE_SETTINGS));
    let mode = setting(&app, MODE_SETTING);
    assert_eq!(mode.target, SettingTarget::App);
    assert_eq!(mode.group_label, "Appearance");
    assert_eq!(mode.current, Setting::Str("system".into()));
    let live = setting(&app, "live");
    let sample = workspace::sample_node(&host).unwrap();
    assert_eq!(
        live.target,
        SettingTarget::Node {
            node: sample,
            node_name: "Sample".into(),
            plugin_id: SAMPLE_SOURCE.into(),
        },
        "the sample feeds the chart's series"
    );
    assert_eq!(live.current, Setting::Bool(true));
    assert!(
        titles(&app, RowKind::Setting).contains(&"Live bars".to_owned()),
        "a row each"
    );
}

#[test]
fn settings_without_a_chart_are_the_apps_and_your_defaults() {
    let folder = empty_folder("palette-settings-no-chart");
    let (_app, host) = app(&folder);
    let mut sources = achart_desktop::PaletteSources::default();
    super::add_settings(
        &mut sources,
        &host,
        &crate::settings_ui::appearance::AppChoices::default(),
        None,
    );
    assert!(
        sources
            .settings
            .iter()
            .any(|setting| setting.target == SettingTarget::App)
    );
    assert!(sources.settings.iter().all(|setting| matches!(
        setting.target,
        SettingTarget::App | SettingTarget::Defaults { .. }
    )));
}

#[test]
fn a_setting_row_sets_the_apps_setting_with_an_undo_toast() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-app");
    let action = PaletteAction::SetAppSetting {
        field: MODE_SETTING.into(),
        value: Setting::Str("light".into()),
    };
    assert!(run(&mut app, &mut host, window, action));
    let values = preferences::of(&host).app(&crate::SETTINGS.to_schema());
    assert_eq!(values.str(MODE_SETTING), Ok("light"));
    assert!(app.pref_undo.is_some(), "Undo takes it back");
}

#[test]
fn a_setting_row_sets_the_nodes_own_value_as_one_step() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-node");
    let sample = workspace::sample_node(&host).unwrap();
    let action = PaletteAction::SetNodeSetting {
        node: sample,
        field: "live".into(),
        value: Setting::Bool(false),
    };
    let before = host.graph().revision();
    assert!(run(&mut app, &mut host, window, action));
    assert!(host.graph().revision() > before, "a step of the history");
    let resolved = host.resolve_settings(Subject::Node(sample)).unwrap();
    assert_eq!(resolved.settings.bool("live"), Ok(false));
}

#[test]
fn a_setting_of_a_node_that_went_changes_nothing() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-gone");
    let action = PaletteAction::SetNodeSetting {
        node: NodeId::from_index(9_999),
        field: "live".into(),
        value: Setting::Bool(false),
    };
    let before = host.graph().revision();
    assert_eq!(
        setting_edit(&host, &action),
        Err("couldn't set live: the chart no longer has it".into())
    );
    assert!(!run(&mut app, &mut host, window, action));
    assert_eq!(host.graph().revision(), before);
}

#[test]
fn open_in_settings_opens_the_settings_screen_on_the_app_or_the_node() {
    let (mut app, mut host, window) = app_with_catalog("palette-open-setting");
    let app_row = PaletteAction::OpenSettingInForm {
        target: SettingTarget::App,
        field: MODE_SETTING.into(),
    };
    assert!(run(&mut app, &mut host, window, app_row));
    assert!(
        !app.settings.as_ref().unwrap().is_quick(),
        "the full screen"
    );
    app.settings = None;
    let sample = workspace::sample_node(&host).unwrap();
    let node_row = PaletteAction::OpenSettingInForm {
        target: SettingTarget::Node {
            node: sample,
            node_name: "Sample".into(),
            plugin_id: SAMPLE_SOURCE.into(),
        },
        field: "live".into(),
    };
    assert!(run(&mut app, &mut host, window, node_row));
    assert!(app.settings.is_some(), "on the node");
}

#[test]
fn a_nodes_row_sets_its_own_layer() {
    let node = NodeId::from_index(3);
    assert_eq!(
        node_layer("src.sample", node),
        LayerTarget {
            plugin: "src.sample".into(),
            scope: TargetScope::Node(node),
            variant: Variant::All,
        }
    );
}

/// Makes a workspace in `folder`: the folder and its `workspace.json`.
fn make_workspace(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(WORKSPACE_FILE), "{}").unwrap();
}

fn row(folder: &Path, name: &str) -> Workspace {
    Workspace {
        folder: folder.to_str().unwrap().to_owned(),
        name: name.into(),
        current: false,
        charts: None,
        saved: None,
    }
}

#[test]
fn workspaces_are_the_named_ones_then_the_recent_ones_elsewhere() {
    let folder = empty_folder("palette-workspace-rows");
    let named = folder.join("workspaces");
    make_workspace(&named.join("swing"));
    make_workspace(&named.join("default"));
    let elsewhere = folder.join("desk");
    make_workspace(&elsewhere);
    let recent: Vec<PathBuf> = vec![named.join("swing"), elsewhere.clone()];
    assert_eq!(
        workspace_rows(&named, recent.iter().map(PathBuf::as_path)),
        [
            row(&named.join("default"), "default"),
            row(&named.join("swing"), "swing"),
            row(&elsewhere, "desk"),
        ],
        "a recent one that's named is listed once"
    );
    assert!(
        workspace_rows(&folder.join("none"), [Path::new("/")]).is_empty(),
        "a folder with no name of its own isn't one"
    );
}

#[test]
fn a_workspace_row_counts_its_saved_charts_or_says_nothing() {
    let (mut app, mut host, window) = app_with_catalog("palette-workspace-charts");
    // A second window makes two charts; the workspace open now is saved with both as `pair`.
    crate::app::palette::tests::open_other(&mut app, &mut host);
    let pair = app.workspaces().join("pair");
    host.save_workspace(&pair, &app.windows.saved()).unwrap();
    make_workspace(&app.workspaces().join("unread"));
    fs::write(
        app.workspaces().join("unread").join(WORKSPACE_FILE),
        "not a workspace",
    )
    .unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    type_in(&mut app, &mut host, window, "pair");
    let end = |app: &AChart, name: &str| {
        let rows = app.palette.layer.palette().rows();
        let row = rows.iter().find(|row| row.title == name);
        row.unwrap_or_else(|| panic!("no {name} row")).value.clone()
    };
    assert_eq!(end(&app, "pair"), Some(RowValue::Text("2 charts".into())));
    assert!(app.run_command(&mut host, window, crate::app::PALETTE_COMMANDS));
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    type_in(&mut app, &mut host, window, "unread");
    assert_eq!(end(&app, "unread"), None, "no count that would be wrong");
}

#[test]
fn workspaces_mark_the_open_one_current_and_a_row_switches() {
    let (mut app, mut host, window) = app_with_catalog("palette-workspaces");
    let first = app.folder.clone();
    assert!(app.new_with_free_name(&mut host));
    let window = app.windows.keys().first().copied().unwrap_or(window);
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    let listed = &app.palette.inputs.workspaces;
    let current: Vec<&str> = listed
        .iter()
        .filter(|row| row.current)
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(current, ["workspace"], "only the one open now: {listed:?}");
    let first_row = listed
        .iter()
        .find(|row| Path::new(&row.folder) == first)
        .expect("the one it left, from the recent list")
        .clone();
    assert!(!first_row.current);
    let here = app.folder.clone();
    assert!(
        !run(
            &mut app,
            &mut host,
            window,
            PaletteAction::OpenWorkspace {
                folder: here.to_str().unwrap().into(),
            },
        ),
        "the open one stays as it is"
    );
    assert_eq!(app.folder, here);
    assert!(run(
        &mut app,
        &mut host,
        window,
        PaletteAction::OpenWorkspace {
            folder: first_row.folder,
        },
    ));
    assert_eq!(app.folder, first, "switched back");
}

#[test]
fn a_workspace_that_went_stays_where_it_is() {
    let (mut app, mut host, window) = app_with_catalog("palette-workspace-gone");
    let here = app.folder.clone();
    let gone = here.join("gone");
    let action = PaletteAction::OpenWorkspace {
        folder: gone.to_str().unwrap().into(),
    };
    assert!(
        run(&mut app, &mut host, window, action),
        "redraw the dialog"
    );
    assert!(app.dialogs.is_open(), "reports the missing workspace");
    assert_eq!(app.folder, here);
}

#[test]
fn symbols_ask_only_the_charts_source_and_the_pins() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-pins");
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    assert_eq!(
        host.open_catalogs().collect::<Vec<_>>(),
        [CATALOG_ID],
        "the chart shows no catalog's source, so the first tab's, and nothing pinned"
    );
}

#[test]
fn a_symbol_whose_chart_went_opens_nothing() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-chart-gone");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym003".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    assert!(app.palette.take_redraw(), "the listed symbols draw");
    app.windows.close(&mut host, window);
    let action = PaletteAction::OpenCatalogEntry {
        plugin: CATALOG_ID.into(),
        entry_id: "SYM003".into(),
        timeframe: None,
    };
    assert!(!run(&mut app, &mut host, window, action));
}

#[test]
fn a_workspace_another_run_has_open_isnt_listed() {
    let (mut app, mut host, window) = app_with_catalog("palette-workspace-busy");
    let busy = app.workspaces().join("busy");
    make_workspace(&busy);
    let lock = in_use::claim(&app.data, &busy).unwrap();
    assert!(lock.is_some(), "this file system locks");
    // The app holds the lock itself here, which counts as another run's: the lock is per open
    // file, as two runs would hold it.
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    let named = |app: &AChart| {
        app.palette
            .inputs
            .workspaces
            .iter()
            .any(|row| row.name == "busy")
    };
    assert!(!named(&app), "another run has it open");
    drop(lock);
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    assert!(named(&app), "free again");
}

/// The app with the catalog test plugin and a pinned catalog with network, the palette open
/// on its symbols with the network catalog asked for `btc` and its request not yet sent.
fn asked_the_network(name: &str) -> (AChart, Host, WindowKey) {
    use crate::picker::{PICKER_STATE, PINNED};
    let (mut app, mut host, window) = app_with_catalog(name);
    host.load_plugin(&net_catalog_wasm(), &[]).unwrap();
    host.preferences_mut()
        .unwrap()
        .set_app_value(&PICKER_STATE.to_schema(), PINNED, NET_CATALOG_ID.to_owned())
        .unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    step(&mut app, &mut host, 1, 3);
    let typed = PaletteEffect::QueryChanged {
        scope: Some(Scope::Symbols),
        query: "btc".into(),
    };
    app.apply_palette_effects(&mut host, window, vec![typed]);
    let queued = app.palette.inputs.catalogs.as_ref().unwrap();
    assert!(
        queued
            .queries_of(NET_CATALOG_ID)
            .contains(&"btc".to_owned()),
        "Symbols may ask it"
    );
    (app, host, window)
}

#[test]
fn text_typed_after_leaving_symbols_never_reaches_a_catalog_with_network() {
    // A sentence has no symbol word, so no catalog gets it; `eth` is one, which only the
    // catalog with no network may get.
    for (scope, text) in [
        (None, "my secret plan"),
        (None, "eth"),
        (Some(Scope::Commands), "my secret plan"),
        (Some(Scope::Settings), "my secret plan"),
        (Some(Scope::Workspaces), "my secret plan"),
        (Some(Scope::Ask), "my secret plan"),
        (Some(Scope::Add), "my secret plan"),
    ] {
        let (mut app, mut host, window) = asked_the_network("palette-no-leak");
        // Within one step of typing in Symbols, the user leaves it and types.
        let left = PaletteEffect::QueryChanged {
            scope,
            query: text.into(),
        };
        app.apply_palette_effects(&mut host, window, vec![left]);
        let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
        assert!(
            !catalogs.loading().contains(&NET_CATALOG_ID.to_owned()),
            "{scope:?} {text}: its request in Symbols is dropped, not sent later"
        );
        for at in 0..4 {
            step(&mut app, &mut host, 5 + at, 1);
            let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
            let held = catalogs.queries_of(NET_CATALOG_ID);
            assert!(
                !held.iter().any(|query| query.contains(text)),
                "{scope:?} {text}: {held:?}"
            );
        }
    }
}

#[test]
fn text_no_catalog_may_read_lists_no_symbols() {
    let (mut app, mut host, window) = asked_the_network("palette-no-symbols");
    let left = PaletteEffect::QueryChanged {
        scope: Some(Scope::Settings),
        query: "sym".into(),
    };
    app.apply_palette_effects(&mut host, window, vec![left]);
    step(&mut app, &mut host, 5, 3);
    assert!(app.palette.inputs.symbols.is_empty());
}

#[test]
fn reopening_over_another_window_stops_the_catalogs() {
    let (mut app, mut host, window) = app_with_catalog("palette-reopen-elsewhere");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    assert!(app.run_command(&mut host, window, crate::app::PALETTE_COMMANDS));
    assert!(
        app.palette.inputs.catalogs.is_some(),
        "the same window keeps them"
    );
    let other = crate::app::palette::tests::open_other(&mut app, &mut host);
    assert!(app.run_command(&mut host, other, crate::app::PALETTE_COMMANDS));
    assert_eq!(host.open_catalogs().count(), 0, "another stops them");
    let tabs = app.palette.inputs.catalogs.as_ref().unwrap();
    assert_eq!(tabs.window, other, "and lists its tabs alone");
    assert!(app.run_command(&mut host, other, PALETTE_SYMBOLS));
    let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
    assert_eq!(catalogs.window, other, "a symbol opens where the box is");
}

#[test]
fn enter_waits_only_for_a_catalog_that_started() {
    let (mut app, mut host, window) = app_with_catalog("palette-wait-started");
    host.load_plugin(&broken_catalog_wasm(), &[]).unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
    assert!(
        catalogs.queries_of(BROKEN_CATALOG_ID).len() == 1,
        "the first tab, asked, didn't start: {:?}",
        catalogs.queries_of(BROKEN_CATALOG_ID)
    );
    app.text(&mut host, window, TextEvent::Commit("sym".into()))
        .unwrap();
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert!(
        !app.palette.layer.palette().is_waiting_for_catalogs(),
        "nothing to wait for"
    );
}

#[test]
fn symbols_from_an_installed_source_sort_by_when_it_was_installed() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-installed");
    let module = crate::installed::folder_in(&app.data)
        .folder()
        .join(CATALOG_ID)
        .join(super::super::MODULE_FILE);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    fs::write(&module, b"module").unwrap();
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym001".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    let row = app.palette.inputs.symbols.first().unwrap();
    let (_, installed) = app.origins().of(CATALOG_ID);
    assert_eq!(row.installed_at, installed);
    assert!(Timestamp(0) < installed && installed < Timestamp(i64::MAX));
}

#[test]
fn a_step_that_lists_symbols_draws_and_a_quiet_one_doesnt() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-redraw");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym002".into()))
        .unwrap();
    let _opened = app.palette.take_redraw();
    step(&mut app, &mut host, 1, 1);
    assert!(
        app.palette.take_redraw(),
        "held back while typing, but sent"
    );
    step(&mut app, &mut host, 2, 1);
    assert_eq!(titles(&app, RowKind::Symbol), ["SYM002/USD"]);
    assert!(app.palette.take_redraw(), "listed");
    step(&mut app, &mut host, 3, 1);
    assert!(!app.palette.take_redraw(), "nothing new");
}

#[test]
fn the_rows_are_built_from_the_workspaces_and_the_symbols() {
    let (mut app, mut host, window) = app_with_catalog("palette-query-sources");
    make_workspace(&app.workspaces().join("swing"));
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym004".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    let inputs = &app.palette.inputs;
    let sources = inputs.query_sources();
    assert_eq!(
        sources.workspaces,
        [row(&app.workspaces().join("swing"), "swing")],
        "the workspace rows"
    );
    assert_eq!(sources.workspaces, inputs.workspaces.as_slice());
    assert_eq!(sources.catalog_entries.len(), 1, "SYM004");
    assert_eq!(sources.catalog_entries, inputs.symbols.as_slice());
}

/// The app with the catalog test plugin and a second one, open on the palette's symbols.
fn two_catalogs(name: &str) -> (AChart, Host, WindowKey) {
    let (mut app, mut host, window) = app_with_catalog(name);
    host.load_plugin(&second_catalog_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    (app, host, window)
}

/// The palette's symbol tabs, as `(plugin, pinned, current)`.
fn tabs(app: &AChart) -> Vec<(String, bool, bool)> {
    app.palette
        .inputs
        .symbol_tabs
        .iter()
        .map(|tab| (tab.plugin_id.clone(), tab.pinned, tab.current))
        .collect()
}

fn tab(plugin: &str, pinned: bool, current: bool) -> (String, bool, bool) {
    (plugin.to_owned(), pinned, current)
}

#[test]
fn symbol_tabs_are_the_pickers_and_a_pin_saves_where_it_keeps_them() {
    let (mut app, mut host, window) = two_catalogs("palette-symbol-tabs");
    assert_eq!(
        tabs(&app),
        [
            tab(CATALOG_ID, false, true),
            tab(SECOND_CATALOG_ID, false, false)
        ],
        "the chart shows no catalog's source, so the first opens"
    );
    assert_eq!(
        app.palette.inputs.symbol_tabs[0].name, CATALOG_ID,
        "no name"
    );
    let pin = PaletteEffect::TogglePin {
        plugin: SECOND_CATALOG_ID.into(),
    };
    app.apply_palette_effects(&mut host, window, vec![pin.clone()]);
    assert_eq!(read_pins(preferences::of(&host)), [SECOND_CATALOG_ID]);
    assert_eq!(
        tabs(&app),
        [
            tab(SECOND_CATALOG_ID, true, true),
            tab(CATALOG_ID, false, false)
        ],
        "pinned first, and the picker opens on the first"
    );
    assert!(app.palette.take_redraw(), "the tabs draw again");
    app.apply_palette_effects(&mut host, window, vec![pin]);
    assert!(read_pins(preferences::of(&host)).is_empty(), "unpinned");
    assert_eq!(
        tabs(&app),
        [
            tab(CATALOG_ID, false, true),
            tab(SECOND_CATALOG_ID, false, false)
        ]
    );
    assert!(
        crate::picker::Picker::catalogs_only(
            &host,
            window,
            app.palette.inputs.catalogs.as_ref().unwrap().chart
        )
        .source_tabs()
        .all(|(_, pinned)| !pinned),
        "the picker reads the same pins"
    );
}

#[test]
fn symbols_open_on_the_source_the_chart_shows() {
    let (mut app, mut host, window) = two_catalogs("palette-chart-source");
    let next = named_key_press(NamedKey::Tab);
    press(&mut app, &mut host, window, &next);
    press(&mut app, &mut host, window, &next);
    type_in(&mut app, &mut host, window, "sym005");
    step(&mut app, &mut host, 1, 3);
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    assert_eq!(chart_symbol(&app, &host, window), "SYM005");

    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    assert_eq!(
        tabs(&app),
        [
            tab(CATALOG_ID, false, false),
            tab(SECOND_CATALOG_ID, false, true)
        ],
        "the chart's source, not the first tab's"
    );
    type_in(&mut app, &mut host, window, "sym006");
    assert!(asks(&app, SECOND_CATALOG_ID, "sym006"));
    assert!(
        !asks(&app, CATALOG_ID, "sym006"),
        "the first tab's source isn't the chart's, nor pinned"
    );
}

#[test]
fn a_pin_that_cant_be_saved_leaves_the_tabs() {
    let (mut app, mut host, window) = two_catalogs("palette-pin-unsaved");
    let before = tabs(&app);
    app.palette.take_redraw();
    let file = preferences::of(&host).path().to_path_buf();
    if file.exists() {
        fs::remove_file(&file).unwrap();
    }
    fs::create_dir_all(&file).unwrap();
    let pin = PaletteEffect::TogglePin {
        plugin: SECOND_CATALOG_ID.into(),
    };
    app.apply_palette_effects(&mut host, window, vec![pin]);
    assert_eq!(tabs(&app), before);
    assert!(!app.palette.take_redraw(), "nothing changed");
}

#[test]
fn the_pin_chord_pins_the_tab_the_symbols_show() {
    let (mut app, mut host, window) = two_catalogs("palette-pin-chord");
    press(&mut app, &mut host, window, &primary_key("d", false));
    assert!(
        read_pins(preferences::of(&host)).is_empty(),
        "the Pinned tab has no pin"
    );
    press(&mut app, &mut host, window, &named_key_press(NamedKey::Tab));
    press(&mut app, &mut host, window, &named_key_press(NamedKey::Tab));
    press(&mut app, &mut host, window, &primary_key("d", false));
    assert_eq!(read_pins(preferences::of(&host)).len(), 1, "a source's tab");
    assert!(app.palette.layer.is_open());
}

#[test]
fn the_pin_command_has_its_chord_and_no_row() {
    let commands = commands();
    let pin = commands
        .keybindings
        .iter()
        .find(|binding| binding.command == PALETTE_PIN)
        .unwrap();
    assert_eq!(
        achart_desktop::chord_label(&pin.chord, achart_desktop::Platform::MacOs),
        "\u{2318}D"
    );
    let (app, _host, _window) = two_catalogs("palette-pin-row");
    assert!(
        !app.palette
            .inputs
            .commands
            .app_commands
            .iter()
            .any(|command| command.command.id == PALETTE_PIN)
    );
    assert!(
        app.palette
            .inputs
            .commands
            .app_commands
            .iter()
            .any(|command| command.command.id == OPEN),
        "the others stay"
    );
}

/// Types `text` into the palette in `window`.
fn type_in(app: &mut AChart, host: &mut Host, window: WindowKey, text: &str) {
    app.text(host, window, TextEvent::Commit(text.into()))
        .unwrap();
}

/// Whether `plugin`'s catalog was asked for `query` and will answer.
fn asks(app: &AChart, plugin: &str, query: &str) -> bool {
    let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
    catalogs.loading().iter().any(|loading| loading == plugin)
        && catalogs.queries_of(plugin).contains(&query.to_owned())
}

#[test]
fn a_tab_sends_the_query_to_the_sources_it_reaches() {
    let (mut app, mut host, window) = two_catalogs("palette-tab-routing");
    let tab = named_key_press(NamedKey::Tab);
    press(&mut app, &mut host, window, &tab);
    press(&mut app, &mut host, window, &tab);
    assert_eq!(
        app.palette.layer.palette().symbol_search(),
        &SymbolSearch::Source(SECOND_CATALOG_ID.into())
    );
    assert!(
        asks(&app, SECOND_CATALOG_ID, ""),
        "moving to a tab asks its source again"
    );
    type_in(&mut app, &mut host, window, "b");
    assert!(asks(&app, SECOND_CATALOG_ID, "b"), "its own tab");
    assert!(!asks(&app, CATALOG_ID, "b"));
    // The scope's chord inside the box resets the tab to Pinned without telling the app.
    press(&mut app, &mut host, window, &primary_key("k", false));
    type_in(&mut app, &mut host, window, "@a");
    assert_eq!(app.palette.layer.palette().scope(), Some(Scope::Symbols));
    assert_eq!(
        app.palette.layer.palette().symbol_search(),
        &SymbolSearch::CurrentAndPinned
    );
    assert!(
        asks(&app, CATALOG_ID, "a"),
        "Pinned: the source it opens on"
    );
    let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
    assert!(
        !catalogs
            .queries_of(SECOND_CATALOG_ID)
            .contains(&"a".to_owned()),
        "the unpinned source the screen no longer shows gets nothing"
    );
}

#[test]
fn a_symbol_with_a_timeframe_asks_for_the_symbol() {
    let (mut app, mut host, window) = two_catalogs("palette-symbol-timeframe-query");
    for (query, sent) in [
        ("sym003 5m", "sym003"),
        ("gold daily", "gold"),
        ("btc 4 hours", "btc"),
        ("sym 003 x", "sym 003 x"),
        ("btc", "btc"),
    ] {
        let typed = PaletteEffect::QueryChanged {
            scope: Some(Scope::Symbols),
            query: query.into(),
        };
        app.apply_palette_effects(&mut host, window, vec![typed]);
        assert!(asks(&app, CATALOG_ID, sent), "{query} sends {sent}");
    }
    let typed = PaletteEffect::QueryChanged {
        scope: None,
        query: "btc 4 hours".into(),
    };
    app.apply_palette_effects(&mut host, window, vec![typed]);
    assert!(
        !asks(&app, CATALOG_ID, "btc"),
        "outside Symbols the engine's routing decides"
    );
}

#[test]
fn an_intent_opens_a_symbol_at_its_timeframe() {
    let (mut app, mut host, window) = app_with_catalog("palette-intent-symbol");
    assert!(app.run_command(&mut host, window, PALETTE_SYMBOLS));
    app.text(&mut host, window, TextEvent::Commit("sym003 5m".into()))
        .unwrap();
    step(&mut app, &mut host, 1, 3);
    let best = app.palette.layer.palette().rows().first().cloned().unwrap();
    assert_eq!(best.kind, RowKind::Intent);
    assert_eq!(best.title, "SYM003/USD · 5m");
    press(
        &mut app,
        &mut host,
        window,
        &named_key_press(NamedKey::Enter),
    );
    let chart = app.windows.window(window).and_then(ChartWindow::focus);
    let state = host.graph().chart(chart.unwrap()).unwrap();
    assert_eq!(
        (state.symbol.as_str(), state.timeframe.as_str()),
        ("SYM003", "5m")
    );
}

#[test]
fn opening_and_typing_outside_symbols_asks_nothing_for_quotes() {
    let (mut app, mut host, window) = app_with_catalog("palette-quotes-private");
    host.load_plugin(&net_catalog_wasm(), &[]).unwrap();
    host.step(Timestamp(1)).unwrap();
    assert!(app.run_command(&mut host, window, crate::app::PALETTE));
    assert_eq!(host.open_catalogs().count(), 0, "opening asks nothing");
    for text in ["why is it ", "down", " #mode", " sample"] {
        app.text(&mut host, window, TextEvent::Commit(text.into()))
            .unwrap();
        step(&mut app, &mut host, 1, 2);
    }
    assert_eq!(host.open_catalogs().count(), 0, "a sentence asks nothing");
    assert!(app.palette.inputs.quotes.is_empty());
    let catalogs = app.palette.inputs.catalogs.as_ref().unwrap();
    assert!(
        catalogs
            .queries_of(NET_CATALOG_ID)
            .iter()
            .all(String::is_empty),
        "the network catalog holds no text"
    );
}

#[test]
fn the_symbols_listed_take_the_quotes_of_open_charts() {
    let (mut app, mut host, _window) = app_with_catalog("palette-quotes-listed");
    host.step(Timestamp(1)).unwrap();
    let manifest = host.manifest(SAMPLE_SOURCE).unwrap().clone();
    let sample = CatalogEntry {
        plugin_id: SAMPLE_SOURCE.into(),
        plugin_name: "Sample".into(),
        manifest,
        bundled: true,
        installed_at: Timestamp(0),
        entry: Entry {
            id: "sample".into(),
            title: SAMPLE_SYMBOL.into(),
            detail: String::new(),
            kind: EntryKind::Symbol(SAMPLE_SYMBOL.into()),
            settings: achart_core::Settings::new(),
            timeframes: Vec::new(),
        },
    };
    app.palette.inputs.set_symbols(&host, vec![sample]);
    assert_eq!(app.palette.inputs.symbols.len(), 1);
    assert_eq!(app.palette.inputs.quotes.len(), 1, "the sample chart's");
    assert_eq!(app.palette.inputs.quotes[0].entry_id, "sample");
    let inputs = &app.palette.inputs;
    assert_eq!(
        inputs.query_sources().quotes,
        inputs.quotes.as_slice(),
        "the rows are built with them"
    );
    app.palette.inputs.clear_symbols();
    assert!(app.palette.inputs.symbols.is_empty());
    assert!(app.palette.inputs.quotes.is_empty());
}

/// The palette's setting rows whose field is `field`, with their targets.
fn targets(app: &AChart, field: &str) -> Vec<SettingTarget> {
    app.palette
        .inputs
        .commands
        .settings
        .iter()
        .filter(|setting| setting.field.name == field)
        .map(|setting| setting.target.clone())
        .collect()
}

#[test]
fn your_defaults_and_the_charts_series_get_rows() {
    let (mut app, mut host, window) = app_with_catalog("palette-settings-series");
    assert!(app.run_command(&mut host, window, PALETTE_SETTINGS));
    let sample = workspace::sample_node(&host).unwrap();
    assert_eq!(
        targets(&app, "live"),
        [
            SettingTarget::Defaults {
                plugin_id: SAMPLE_SOURCE.into(),
                plugin_name: "Sample".into(),
            },
            SettingTarget::Node {
                node: sample,
                node_name: "Sample".into(),
                plugin_id: SAMPLE_SOURCE.into(),
            },
        ]
    );
    let series: Vec<SettingTarget> = app
        .palette
        .inputs
        .commands
        .settings
        .iter()
        .filter(|setting| matches!(setting.target, SettingTarget::Series { .. }))
        .map(|setting| setting.target.clone())
        .collect();
    let chart = app
        .windows
        .window(window)
        .and_then(ChartWindow::focus)
        .unwrap();
    let (candles, _) = crate::charts::candles_of(host.graph(), chart).unwrap();
    assert!(!series.is_empty(), "the candles' settings");
    assert!(
        series.iter().all(|target| matches!(
            target,
            SettingTarget::Series { series, plugin_id, .. }
                if *series == candles && plugin_id == crate::bundled::CANDLES
        )),
        "{series:?}"
    );
}

#[test]
fn a_series_row_sets_its_own_layer_with_an_undo_toast() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-series");
    let chart = app
        .windows
        .window(window)
        .and_then(ChartWindow::focus)
        .unwrap();
    let (candles, _) = crate::charts::candles_of(host.graph(), chart).unwrap();
    let field = host
        .settings_schemas()
        .find(|(plugin, _)| *plugin == crate::bundled::CANDLES)
        .and_then(|(_, schema)| schema.field("body_fraction").cloned())
        .expect("the candles' setting");
    let value = match field.default_value() {
        Setting::F64(number) => Setting::F64(number / 2.0),
        Setting::Int(number) => Setting::Int(number + 1),
        Setting::Bool(on) => Setting::Bool(!on),
        other @ Setting::Str(_) => panic!("a setting to change: {other:?}"),
    };
    let action = PaletteAction::SetSeriesSetting {
        series: candles,
        field: field.name.clone(),
        value: value.clone(),
    };
    let before = host.graph().revision();
    assert!(run(&mut app, &mut host, window, action));
    assert!(host.graph().revision() > before, "a step of the history");
    let resolved = host.resolve_settings(Subject::Series(candles)).unwrap();
    assert_eq!(resolved.settings.get(&field.name), Some(&value));
    assert!(app.toasts.take_changed(), "with an Undo toast");
}

#[test]
fn a_series_that_went_changes_nothing() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-series-gone");
    let chart = app
        .windows
        .window(window)
        .and_then(ChartWindow::focus)
        .unwrap();
    let (candles, _) = crate::charts::candles_of(host.graph(), chart).unwrap();
    host.graph_mut().remove_series(candles).unwrap();
    let before = host.graph().revision();
    let action = PaletteAction::SetSeriesSetting {
        series: candles,
        field: "anything".into(),
        value: Setting::Bool(true),
    };
    assert_eq!(
        setting_edit(&host, &action),
        Err("couldn't set anything: the chart no longer has it".into())
    );
    assert!(!run(&mut app, &mut host, window, action));
    assert_eq!(host.graph().revision(), before);
}

#[test]
fn a_defaults_row_sets_your_defaults_as_one_step() {
    let (mut app, mut host, window) = app_with_catalog("palette-set-defaults");
    let action = PaletteAction::SetDefaultSetting {
        plugin: SAMPLE_SOURCE.into(),
        field: "live".into(),
        value: Setting::Bool(false),
    };
    let before = host.graph().revision();
    assert!(run(&mut app, &mut host, window, action));
    assert!(host.graph().revision() > before, "a step of the history");
    let schema = host
        .settings_schemas()
        .find(|(plugin, _)| *plugin == SAMPLE_SOURCE)
        .map(|(_, schema)| schema.clone())
        .unwrap();
    let defaults = preferences::of(&host).plugin(SAMPLE_SOURCE, &schema);
    assert_eq!(defaults.bool("live"), Ok(false), "in the preferences");
    assert!(app.toasts.take_changed(), "with an Undo toast");
}

#[test]
fn open_in_settings_opens_a_series_or_your_defaults() {
    let (mut app, mut host, window) = app_with_catalog("palette-open-series");
    let chart = app
        .windows
        .window(window)
        .and_then(ChartWindow::focus)
        .unwrap();
    let (candles, _) = crate::charts::candles_of(host.graph(), chart).unwrap();
    let open = |target| PaletteAction::OpenSettingInForm {
        target,
        field: "any".into(),
    };
    assert!(run(
        &mut app,
        &mut host,
        window,
        open(SettingTarget::Series {
            series: candles,
            series_name: "Candles".into(),
            plugin_id: crate::bundled::CANDLES.into(),
        })
    ));
    assert!(matches!(
        app.settings.as_ref().unwrap().page(),
        crate::settings_ui::Page::Subject { subject: Subject::Series(series), .. } if *series == candles
    ));
    assert!(run(
        &mut app,
        &mut host,
        window,
        open(SettingTarget::Defaults {
            plugin_id: SAMPLE_SOURCE.into(),
            plugin_name: "Sample".into(),
        })
    ));
    assert!(matches!(
        app.settings.as_ref().unwrap().page(),
        crate::settings_ui::Page::Plugin(plugin) if plugin == SAMPLE_SOURCE
    ));
}

#[test]
fn the_overlays_are_the_theme_files_that_build_on_none() {
    let folder = empty_folder("palette-overlays");
    let bundled = folder.join("themes");
    fs::create_dir_all(&bundled).unwrap();
    fs::write(bundled.join("calm.toml"), "base = \"default\"\n").unwrap();
    fs::write(bundled.join("red-up.toml"), "color.up = \"#ff0000\"\n").unwrap();
    fs::write(bundled.join("broken.toml"), "not a theme\n").unwrap();
    let files = ThemeFiles {
        themes: bundled,
        bundled: None,
        user: folder.join("theme.toml"),
        workspace: None,
    };
    assert_eq!(super::super::overlays(&files), ["red-up"]);
}

#[test]
fn a_phrase_turns_on_a_bundled_overlay_and_the_users_own() {
    let (mut app, mut host, window) = app_with_catalog("palette-overlay-phrases");
    let themes = app.theme_files.themes.clone();
    fs::create_dir_all(&themes).unwrap();
    fs::write(themes.join("quiet-grid.toml"), "width.grid = 1\n").unwrap();
    for (phrase, overlays) in [
        ("red up on", "red-up"),
        ("quiet grid on", "red-up quiet-grid"),
        ("red up off", "quiet-grid"),
        ("turn off quiet grid", ""),
    ] {
        assert!(app.run_command(&mut host, window, crate::app::PALETTE));
        type_in(&mut app, &mut host, window, phrase);
        let best = app.palette.layer.palette().rows().first().unwrap();
        assert_eq!(best.kind, RowKind::Intent, "{phrase}");
        press(
            &mut app,
            &mut host,
            window,
            &named_key_press(NamedKey::Enter),
        );
        let values = preferences::of(&host).app(&crate::SETTINGS.to_schema());
        assert_eq!(
            values.str(achart_desktop::OVERLAYS_SETTING),
            Ok(overlays),
            "{phrase}"
        );
    }
}
