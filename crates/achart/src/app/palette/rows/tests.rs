use std::fs;
use std::path::{Path, PathBuf};

use achart_core::{NodeId, Setting, Timestamp};
use achart_desktop::{
    ChartWindow, Host, LayerTarget, MODE_SETTING, MultiWindowApp as _, PaletteAction,
    PaletteEffect, Scope, SettingTarget, ShellEffect, Subject, TargetScope, Variant,
    WORKSPACE_FILE, WindowKey,
};
use achart_draw::input::{NamedKey, TextEvent};
use achart_host::settings_schema::ToSchema;
use achart_palette::{RowKind, Workspace};

use super::{node_layer, workspace_rows};
use crate::app::tests::{app, press};
use crate::app::{AChart, OPEN, PALETTE_SETTINGS, PALETTE_SYMBOLS, PALETTE_WORKSPACES, commands};
use crate::test_support::{
    CATALOG_ID, NET_CATALOG_ID, catalog_wasm, empty_folder, named_key_press, net_catalog_wasm,
};
use crate::{preferences, workspace};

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
        .find(|setting| setting.field.name == field)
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
            plugin_id: crate::bundled::SAMPLE_SOURCE.into(),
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
fn settings_without_a_chart_are_the_apps() {
    let folder = empty_folder("palette-settings-no-chart");
    let (_app, host) = app(&folder);
    let mut sources = achart_desktop::PaletteSources::default();
    super::add_settings(&mut sources, &host, None);
    assert!(!sources.settings.is_empty());
    assert!(
        sources
            .settings
            .iter()
            .all(|setting| setting.target == SettingTarget::App)
    );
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
            plugin_id: crate::bundled::SAMPLE_SOURCE.into(),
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
fn workspaces_list_the_one_the_app_runs_and_a_row_switches() {
    let (mut app, mut host, window) = app_with_catalog("palette-workspaces");
    let first = app.folder.clone();
    assert!(app.new_with_free_name(&mut host));
    let window = app.windows.keys().first().copied().unwrap_or(window);
    assert!(app.run_command(&mut host, window, PALETTE_WORKSPACES));
    let listed = &app.palette.inputs.workspaces;
    assert!(
        listed.iter().any(|row| row.name == "workspace"),
        "the new one: {listed:?}"
    );
    let first_row = listed
        .iter()
        .find(|row| Path::new(&row.folder) == first)
        .expect("the one it left, from the recent list")
        .clone();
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
    assert!(!run(&mut app, &mut host, window, action));
    assert_eq!(app.folder, here);
}

#[test]
fn symbols_ask_only_the_charts_source_and_the_pins() {
    let (mut app, mut host, window) = app_with_catalog("palette-symbols-pins");
    host.load_plugin(&crate::test_support::second_catalog_wasm(), &[])
        .unwrap();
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
