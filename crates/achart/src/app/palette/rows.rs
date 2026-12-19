//! The palette's symbol, setting and workspace rows (#89): what they're built from and what
//! picking one does.
//!
//! The symbols come from the source picker's catalogs ([`Picker::catalogs_only`]): the same sources,
//! pins, pages and checks, so an entry opens as the picker opens it. The settings are the app's
//! and those of each node on the chart the palette is over, with their values; picking one sets
//! it as the settings screen does, with its Undo toast. The workspaces are the named ones and
//! the recent ones elsewhere; picking one switches to it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use achart_core::{ChartId, NodeId, Timestamp};
use achart_desktop::{
    ChartWindow, Host, LayerTarget, PaletteAction, PaletteSources, Scope, SettingTarget, Subject,
    TargetScope, Variant, WindowKey,
};
use achart_host::settings_schema::ToSchema;
use achart_host::{SettingsForm, View};
use achart_palette::{CatalogEntry, Workspace, catalog_queries};

use super::{AChart, Origins};
use crate::charts::{self, source_of};
use crate::picker::{self, Picker};
use crate::recent::same_folder;
use crate::settings_ui::catalog::chart_subjects;
use crate::settings_ui::{Action as SettingsAction, Change, EditTarget, SubjectOpen};
use crate::{in_use, preferences, report, workspaces};

/// Adds to `sources` the app's settings and those of each node on the chart `chart`, each
/// with its value now. A node whose form doesn't build, such as one of a newer version, adds
/// nothing.
pub(super) fn add_settings(sources: &mut PaletteSources, host: &Host, chart: Option<ChartId>) {
    let schema = crate::SETTINGS.to_schema();
    let values = preferences::of(host).app(&schema);
    sources.add_settings(
        &SettingsForm::new(&schema, &values, None),
        &SettingTarget::App,
    );
    let Some(chart) = chart else {
        return;
    };
    // A series' own settings have no row: a row sets an app setting or a node's.
    for subject in chart_subjects(host, chart) {
        let Subject::Node(node) = subject.subject else {
            continue;
        };
        let layer = node_layer(&subject.plugin, node);
        let Ok(form) = host.settings_form(subject.subject, &layer, View::Full, None) else {
            continue;
        };
        sources.add_settings(
            &form,
            &SettingTarget::Node {
                node,
                node_name: subject.name,
                plugin_id: subject.plugin,
            },
        );
    }
}

/// The node `node`'s own settings layer, of its plugin `plugin`, which a palette row sets.
fn node_layer(plugin: &str, node: NodeId) -> LayerTarget {
    LayerTarget {
        plugin: plugin.to_owned(),
        scope: TargetScope::Node(node),
        variant: Variant::All,
    }
}

/// The workspaces a row opens: those named in `named_in`, then each of `recent` that isn't one
/// of them, named by its folder. A folder whose path isn't UTF-8 is left out, since a row
/// names its folder in text.
pub(super) fn workspace_rows<'a>(
    named_in: &Path,
    recent: impl IntoIterator<Item = &'a Path>,
) -> Vec<Workspace> {
    let row = |folder: &Path, name: String| {
        // The palette lists only workspaces other than the open one. It counts no charts
        // yet, so each row says "0 charts" until the palette work fills that in.
        Some(Workspace {
            folder: folder.to_str()?.to_owned(),
            name,
            current: false,
            charts: 0,
        })
    };
    let mut rows: Vec<Workspace> = workspaces::named(named_in)
        .into_iter()
        .filter_map(|name| row(&named_in.join(&name), name))
        .collect();
    for folder in recent {
        let listed = rows
            .iter()
            .any(|listed| same_folder(Path::new(&listed.folder), folder));
        let name = folder.file_name().and_then(|name| name.to_str());
        if let (false, Some(name)) = (listed, name)
            && let Some(row) = row(folder, name.to_owned())
        {
            rows.push(row);
        }
    }
    rows
}

/// What a step of the palette's catalogs did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Stepped {
    /// Whether the symbols changed.
    pub(super) changed: bool,
    /// The sources that answered.
    pub(super) answered: Vec<String>,
}

/// A palette row for each entry `catalogs` listed, from a source whose manifest `host` holds,
/// marked bundled or with when it was installed, as `origins` says.
fn symbol_rows(catalogs: &Picker, host: &Host, origins: &Origins) -> Vec<CatalogEntry> {
    let mut installed: BTreeMap<&str, Timestamp> = BTreeMap::new();
    catalogs
        .listed()
        .filter_map(|(plugin, bundled, row)| {
            let manifest = host.manifest(plugin)?;
            let installed_at = *installed
                .entry(plugin)
                .or_insert_with(|| origins.of(plugin).1);
            Some(CatalogEntry {
                plugin_id: plugin.to_owned(),
                plugin_name: manifest.display_name().to_owned(),
                manifest: manifest.clone(),
                bundled,
                installed_at,
                entry: row.entry.clone(),
            })
        })
        .collect()
}

impl AChart {
    /// The workspaces the palette lists: those a row can switch to, so neither the one open
    /// now nor one another run has open, as `previous-workspace` skips them.
    pub(super) fn palette_workspaces(&self) -> Vec<Workspace> {
        let recent: Vec<PathBuf> = self.recent.existing().map(Path::to_path_buf).collect();
        let mut rows = workspace_rows(&self.workspaces(), recent.iter().map(PathBuf::as_path));
        rows.retain(|row| {
            let folder = Path::new(&row.folder);
            !same_folder(folder, &self.folder) && in_use::is_free(&self.data, folder)
        });
        rows
    }

    /// Sends the palette's `query` in `scope`, from `window`, to the catalogs that may read it
    /// (engine ADR 0075), and tells the palette which it waits for. In Symbols those are the
    /// ones the picker opens with: the source the chart shows and the pinned ones. Elsewhere
    /// only a catalog with no network gets the query's symbol word, or nothing.
    pub(super) fn ask_catalogs(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        scope: Option<Scope>,
        query: &str,
    ) {
        let Some(chart) = self.windows.window(window).and_then(ChartWindow::focus) else {
            self.stop_asking_catalogs();
            return;
        };
        let origins = self.origins();
        let current = source_of(host.graph(), chart)
            .and_then(|node| host.graph().description(node))
            .map(|node| node.kind.clone());
        let catalogs = self
            .palette
            .inputs
            .catalogs
            .get_or_insert_with(|| Picker::catalogs_only(host, window, chart));
        let candidates = match scope {
            Some(Scope::Symbols) => catalogs.opening_sources(current.as_deref()),
            _ => picker::sources(host),
        };
        let manifests: Vec<_> = candidates
            .iter()
            .filter_map(|plugin| Some((plugin.as_str(), host.manifest(plugin)?)))
            .collect();
        let asked = catalog_queries(manifests, scope, query);
        // Every catalog asked gets the same routed text. With none asked, the query goes
        // nowhere: no tab keeps a request that a later step could send with it.
        let Some((_, text)) = asked.first() else {
            self.stop_asking_catalogs();
            return;
        };
        let plugins: Vec<String> = asked.iter().map(|(plugin, _)| plugin.clone()).collect();
        catalogs.ask(host, text, &plugins);
        // Enter waits only for the catalogs that will answer: one that didn't start won't.
        let pending: Vec<String> = catalogs
            .loading()
            .into_iter()
            .filter(|plugin| plugins.contains(plugin))
            .collect();
        self.palette
            .layer
            .palette_mut()
            .set_pending_catalogs(pending);
        self.palette.inputs.symbols = symbol_rows(catalogs, host, &origins);
    }

    /// Drops every request the palette's catalogs were to send and the symbols they listed,
    /// for a query no catalog may read, and tells the palette it waits for none.
    fn stop_asking_catalogs(&mut self) {
        if let Some(catalogs) = &mut self.palette.inputs.catalogs {
            catalogs.stop_asking();
        }
        self.palette.inputs.symbols.clear();
        self.palette
            .layer
            .palette_mut()
            .set_pending_catalogs(Vec::new());
    }

    /// Stops the palette's catalogs if they open entries on another window or chart than
    /// `window` and the chart it focuses, so a symbol picked there opens where the box is.
    pub(super) fn follow_catalogs(&mut self, host: &mut Host, window: WindowKey) {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        let elsewhere = self
            .palette
            .inputs
            .catalogs
            .as_ref()
            .is_some_and(|catalogs| (catalogs.window, Some(catalogs.chart)) != (window, chart));
        if elsewhere {
            self.close_catalogs(host);
        }
    }

    /// Steps the palette's catalogs at `now`, if it asked any, and takes their answers into
    /// its symbols.
    pub(super) fn step_catalogs(&mut self, host: &mut Host, now: Timestamp) -> Stepped {
        let origins = self.origins();
        let Some(catalogs) = &mut self.palette.inputs.catalogs else {
            return Stepped::default();
        };
        let before = catalogs.loading();
        catalogs.step(host, now);
        if !catalogs.take_changed() {
            return Stepped::default();
        }
        let after = catalogs.loading();
        self.palette.inputs.symbols = symbol_rows(catalogs, host, &origins);
        let answered = before
            .into_iter()
            .filter(|plugin| !after.contains(plugin))
            .collect();
        Stepped {
            changed: true,
            answered,
        }
    }

    /// Stops the palette's catalogs, if it started any, and forgets their symbols.
    pub(super) fn close_catalogs(&mut self, host: &mut Host) {
        if self.palette.inputs.catalogs.take().is_some() {
            host.close_catalogs();
        }
        self.palette.inputs.symbols.clear();
    }

    /// Carries out `action` if it's a symbol's, a setting's or a workspace's row, picked in
    /// `window`, and says whether the windows draw again. Returns `None` for any other.
    pub(super) fn run_row_action(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        action: &PaletteAction,
    ) -> Option<bool> {
        match action {
            PaletteAction::OpenCatalogEntry {
                plugin,
                entry_id,
                timeframe,
            } => Some(self.open_palette_entry(host, plugin, entry_id, *timeframe)),
            PaletteAction::OpenWorkspace { folder } => {
                Some(match self.open_folder(host, Path::new(folder)) {
                    Ok(()) => true,
                    Err(error) => {
                        report(&format!("couldn't switch to {folder}: {error}"));
                        false
                    }
                })
            }
            PaletteAction::SetAppSetting { .. }
            | PaletteAction::SetNodeSetting { .. }
            | PaletteAction::OpenSettingInForm { .. } => {
                Some(self.run_setting_action(host, window, action))
            }
            PaletteAction::RunAppCommand { .. }
            | PaletteAction::RunPluginCommand { .. }
            | PaletteAction::OpenCommandForm { .. }
            | PaletteAction::OpenSymbol { .. }
            | PaletteAction::AddPlugin { .. }
            | PaletteAction::OpenAddForm { .. }
            | PaletteAction::SetSeriesSetting { .. }
            | PaletteAction::SetDefaultSetting { .. }
            | PaletteAction::SearchAllSources
            | PaletteAction::SearchProviderOnce { .. }
            | PaletteAction::RetryProvider { .. }
            | PaletteAction::SubmitAsk { .. }
            | PaletteAction::ReviewPlugin { .. }
            | PaletteAction::NoOp => None,
        }
    }

    /// Carries out a setting row's `action`, picked in `window`, as the settings screen does,
    /// and says whether the windows draw again.
    fn run_setting_action(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        action: &PaletteAction,
    ) -> bool {
        let (target, value) = match action {
            PaletteAction::SetAppSetting { field, value } => (
                EditTarget::App {
                    field: field.clone(),
                },
                value,
            ),
            PaletteAction::SetNodeSetting { node, field, value } => {
                let Some(plugin) = host
                    .graph()
                    .description(*node)
                    .map(|node| node.kind.clone())
                else {
                    report(&format!("couldn't set {field}: the chart no longer has it"));
                    return false;
                };
                let target = EditTarget::Layer {
                    target: node_layer(&plugin, *node),
                    field: field.clone(),
                };
                (target, value)
            }
            PaletteAction::OpenSettingInForm { target, .. } => {
                return self.open_setting(host, window, target);
            }
            PaletteAction::RunAppCommand { .. }
            | PaletteAction::RunPluginCommand { .. }
            | PaletteAction::OpenCommandForm { .. }
            | PaletteAction::OpenCatalogEntry { .. }
            | PaletteAction::OpenSymbol { .. }
            | PaletteAction::AddPlugin { .. }
            | PaletteAction::OpenAddForm { .. }
            | PaletteAction::OpenWorkspace { .. }
            | PaletteAction::SetSeriesSetting { .. }
            | PaletteAction::SetDefaultSetting { .. }
            | PaletteAction::SearchAllSources
            | PaletteAction::SearchProviderOnce { .. }
            | PaletteAction::RetryProvider { .. }
            | PaletteAction::SubmitAsk { .. }
            | PaletteAction::ReviewPlugin { .. }
            | PaletteAction::NoOp => return false,
        };
        let edit = SettingsAction::Edit {
            target,
            change: Change::Set(value.clone()),
        };
        self.apply_settings_actions(host, window, vec![edit]);
        true
    }

    /// Opens the settings screen in `window` on `target`: the app's settings, or a node's.
    fn open_setting(&mut self, host: &mut Host, window: WindowKey, target: &SettingTarget) -> bool {
        match target {
            SettingTarget::App => self.open_settings_full(host, window),
            SettingTarget::Node {
                node, plugin_id, ..
            } => {
                let open = SubjectOpen {
                    window,
                    subject: Subject::Node(*node),
                    target: node_layer(plugin_id, *node),
                    view: View::Full,
                };
                self.open_settings_node(host, open)
            }
            // The app adds no series or defaults settings to the palette, so no row opens one.
            SettingTarget::Series { .. } | SettingTarget::Defaults { .. } => false,
        }
    }

    /// Opens the entry `entry_id` that `plugin`'s catalog listed, in `timeframe`, as the
    /// picker opens it, and says whether it opened.
    fn open_palette_entry(
        &mut self,
        host: &mut Host,
        plugin: &str,
        entry_id: &str,
        timeframe: Option<usize>,
    ) -> bool {
        let picked = self
            .palette
            .inputs
            .catalogs
            .as_ref()
            .and_then(|catalogs| catalogs.picked(plugin, entry_id, timeframe));
        let Some(picked) = picked else {
            report(&format!("{plugin} no longer lists {entry_id}"));
            return false;
        };
        match charts::open(host, &mut self.windows, &self.bars, &picked) {
            Ok(()) => true,
            Err(error) => {
                report(&format!("couldn't open {entry_id} from {plugin}: {error}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
