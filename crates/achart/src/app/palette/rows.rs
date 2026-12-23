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

use achart_core::{ChartId, NodeId, SeriesId, Setting, Timestamp};
use achart_desktop::{
    ChartWindow, Host, LayerTarget, PaletteAction, PaletteSources, Scope, SettingTarget, Subject,
    TargetScope, Variant, WindowKey,
};
use achart_host::settings_schema::{Choice, Field, FieldKind};
use achart_host::{SettingsForm, View};
use achart_palette::{
    CatalogEntry, SymbolSearch, SymbolSource, Workspace, catalog_queries, split_words,
};

use super::intents::timeframe_token;
use super::quotes::quotes_for;
use super::{AChart, Origins, RowInputs};
use crate::charts::source_of;
use crate::picker::{self, Picker};
use crate::recent::same_folder;
use crate::settings_ui::appearance::{AppChoices, app_fields};
use crate::settings_ui::catalog::{
    bars_schema, chart_subjects, display_name, format_setting, input_schema,
};
use crate::settings_ui::search::columns_for;
use crate::settings_ui::{Action as SettingsAction, Change, EditTarget, SubjectOpen};
use crate::{in_use, preferences, report, workspaces};

/// Adds to `sources` the app's settings, your defaults for each loaded plugin with settings,
/// as the settings screen's All charts lists them, and the settings of each series and node on
/// the chart `chart`, each with its value now. A series or node whose form doesn't build, such
/// as one of a newer version, adds nothing.
pub(super) fn add_settings(
    sources: &mut PaletteSources,
    host: &Host,
    choices: &AppChoices,
    chart: Option<ChartId>,
) {
    let preferences = preferences::of(host);
    let (schema, values) = app_fields(preferences, choices);
    sources.add_settings(
        &SettingsForm::new(&schema, &values, None),
        &SettingTarget::App,
    );
    let bars = bars_schema(host, chart);
    for (plugin, schema) in host.settings_schemas() {
        let values = preferences.plugin(plugin, schema);
        add_form(
            sources,
            &SettingsForm::new_for(schema, &values, bars, Some(plugin)),
            &SettingTarget::Defaults {
                plugin_id: plugin.to_owned(),
                plugin_name: display_name(host, plugin),
            },
        );
    }
    let Some(chart) = chart else {
        return;
    };
    for subject in chart_subjects(host, chart) {
        let (layer, target) = match subject.subject {
            Subject::Node(node) => (
                node_layer(&subject.plugin, node),
                SettingTarget::Node {
                    node,
                    node_name: subject.name,
                    plugin_id: subject.plugin,
                },
            ),
            Subject::Series(series) => (
                series_layer(&subject.plugin, series),
                SettingTarget::Series {
                    series,
                    series_name: subject.name,
                    plugin_id: subject.plugin,
                },
            ),
        };
        let input = input_schema(host, subject.subject);
        let Ok(form) = host.settings_form(subject.subject, &layer, View::Full, input) else {
            continue;
        };
        add_form(sources, &form, &target);
    }
}

/// Adds the settings of `form` to `sources`, each column setting as a choice of the columns its
/// input has. As text a phrase such as `source clo` would set a column that doesn't exist, and an
/// average would draw nothing. With no input known, as with no chart, it stays text.
fn add_form(sources: &mut PaletteSources, form: &SettingsForm<'_>, target: &SettingTarget) {
    let first = sources.settings.len();
    sources.add_settings(form, target);
    let entries = form.sections.iter().flat_map(|section| &section.entries);
    let added = sources.settings.iter_mut().skip(first);
    for (setting, entry) in added.zip(entries) {
        offer_columns(&mut setting.field, &entry.columns);
    }
}

/// Makes each column input of the plugins `sources` can add a choice of the columns that the bars
/// of `chart` have. So a phrase whose word is no column, such as `ema 20 clo`, has no row,
/// instead of one that adds nothing when picked.
pub(super) fn choose_add_columns(
    sources: &mut PaletteSources,
    host: &Host,
    chart: Option<ChartId>,
) {
    let bars = bars_schema(host, chart);
    for plugin in &mut sources.add_plugins {
        let fields = plugin
            .schema
            .groups
            .iter_mut()
            .flat_map(|group| &mut group.fields);
        for field in fields {
            let columns = columns_for(field, bars);
            // An Add fills in the default of an input it isn't given, so that has to be a choice.
            if has_default(field, &columns) {
                offer_columns(field, &columns);
            }
        }
    }
}

/// Whether `columns` have the one `field` names by default.
fn has_default(field: &Field, columns: &[String]) -> bool {
    matches!(&field.kind, FieldKind::Column { default, .. } if columns.contains(default))
}

/// Turns `field`, if it names a column, into a choice of `columns`. It stays text with none known.
fn offer_columns(field: &mut Field, columns: &[impl AsRef<str>]) {
    let FieldKind::Column { default, .. } = &field.kind else {
        return;
    };
    if columns.is_empty() {
        return;
    }
    let options = columns.iter().map(|column| Choice {
        value: column.as_ref().to_owned(),
        label: format_setting(field, &Setting::Str(column.as_ref().to_owned())),
    });
    field.kind = FieldKind::Choice {
        default: default.clone(),
        options: options.collect(),
    };
}

/// The series `series`'s own settings layer, of its plugin `plugin`, which a palette row sets.
fn series_layer(plugin: &str, series: SeriesId) -> LayerTarget {
    LayerTarget {
        plugin: plugin.to_owned(),
        scope: TargetScope::Series(series),
        variant: Variant::All,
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
        Some(Workspace {
            folder: folder.to_str()?.to_owned(),
            name,
            current: false,
            charts: chart_count(folder),
            saved: None,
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

/// How many charts the workspace saved in `folder` has, or `None` if its file doesn't read. The
/// row then shows no count, and picking it reports why it doesn't open.
fn chart_count(folder: &Path) -> Option<usize> {
    Host::workspace_summary(folder)
        .ok()
        .map(|summary| summary.charts)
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

/// What the setting row's `action` edits and the value it sets, as the settings screen edits
/// it: an app setting, your defaults for a plugin, or a node's or a series' own layer. `None`
/// for any other action.
///
/// # Errors
///
/// Why the row can't set it: the chart no longer has the node or series.
fn setting_edit<'a>(
    host: &Host,
    action: &'a PaletteAction,
) -> Result<Option<(EditTarget, &'a Setting)>, String> {
    let graph = host.graph();
    let gone = |field: &str| format!("couldn't set {field}: the chart no longer has it");
    let layer = |target, field: &String| EditTarget::Layer {
        target,
        field: field.clone(),
    };
    let edit = match action {
        PaletteAction::SetAppSetting { field, value } => (
            EditTarget::App {
                field: field.clone(),
            },
            value,
        ),
        PaletteAction::SetDefaultSetting {
            plugin,
            field,
            value,
        } => (
            EditTarget::Plugin {
                plugin: plugin.clone(),
                field: field.clone(),
            },
            value,
        ),
        PaletteAction::SetNodeSetting { node, field, value } => {
            let plugin = graph.description(*node).map(|node| node.kind.as_str());
            let target = node_layer(plugin.ok_or_else(|| gone(field))?, *node);
            (layer(target, field), value)
        }
        PaletteAction::SetSeriesSetting {
            series,
            field,
            value,
        } => {
            let plugin = graph.series(*series).map(|series| series.kind.as_str());
            let target = series_layer(plugin.ok_or_else(|| gone(field))?, *series);
            (layer(target, field), value)
        }
        PaletteAction::RunAppCommand { .. }
        | PaletteAction::RunPluginCommand { .. }
        | PaletteAction::OpenCommandForm { .. }
        | PaletteAction::OpenCatalogEntry { .. }
        | PaletteAction::OpenSymbol { .. }
        | PaletteAction::AddPlugin { .. }
        | PaletteAction::OpenAddForm { .. }
        | PaletteAction::OpenSettingInForm { .. }
        | PaletteAction::OpenWorkspace { .. }
        | PaletteAction::UseScope { .. }
        | PaletteAction::SearchAllSources
        | PaletteAction::SearchProviderOnce { .. }
        | PaletteAction::RetryProvider { .. }
        | PaletteAction::SubmitAsk { .. }
        | PaletteAction::ReviewPlugin { .. }
        | PaletteAction::NoOp => return Ok(None),
    };
    Ok(Some(edit))
}

/// The first word of `query` when the rest names a timeframe (`btc 4h`, `btc 4 hours`).
fn symbol_before_timeframe(query: &str) -> Option<String> {
    let words = split_words(query);
    let (first, rest) = words.split_first()?;
    timeframe_token(rest).map(|_| first.clone())
}

/// The plugin of the source the chart `chart` shows, if it has one.
fn chart_source(host: &Host, chart: ChartId) -> Option<String> {
    source_of(host.graph(), chart)
        .and_then(|node| host.graph().description(node))
        .map(|node| node.kind.clone())
}

impl RowInputs {
    /// Takes `rows` as the symbols the catalogs listed, with the quotes of those an open chart
    /// shows. The quotes read the graph alone, so they ask nothing of any catalog or source.
    fn set_symbols(&mut self, host: &Host, rows: Vec<CatalogEntry>) {
        self.quotes = quotes_for(host.graph(), &rows);
        self.symbols = rows;
    }

    /// Forgets the symbols the catalogs listed and their quotes.
    fn clear_symbols(&mut self) {
        self.symbols.clear();
        self.quotes.clear();
    }
}

impl AChart {
    /// The workspaces the palette lists: the one open now, marked Current, and those a row
    /// can switch to, so not one another run has open, as `previous-workspace` skips them.
    /// Read once each time the box opens.
    pub(super) fn palette_workspaces(&self) -> Vec<Workspace> {
        let recent: Vec<PathBuf> = self.recent.existing().map(Path::to_path_buf).collect();
        let mut rows = workspace_rows(&self.workspaces(), recent.iter().map(PathBuf::as_path));
        for row in &mut rows {
            row.current = same_folder(Path::new(&row.folder), &self.folder);
        }
        rows.retain(|row| row.current || in_use::is_free(&self.data, Path::new(&row.folder)));
        rows
    }

    /// The sources of the symbols' tabs, in the source picker's order with its pins, each
    /// marked current if the palette's symbols open on it: the source the chart in `window`
    /// shows, or the first, as the picker opens. Starts no catalog.
    pub(super) fn palette_symbol_tabs(
        &mut self,
        host: &Host,
        window: WindowKey,
    ) -> Vec<SymbolSource> {
        let Some(chart) = self.windows.window(window).and_then(ChartWindow::focus) else {
            return Vec::new();
        };
        let current = chart_source(host, chart);
        let catalogs = self
            .palette
            .inputs
            .catalogs
            .get_or_insert_with(|| Picker::catalogs_only(host, window, chart));
        let opening = catalogs
            .opening_sources(current.as_deref())
            .into_iter()
            .next();
        catalogs
            .source_tabs()
            .map(|(plugin, pinned)| SymbolSource {
                plugin_id: plugin.to_owned(),
                name: host
                    .manifest(plugin)
                    .map_or_else(|| plugin.to_owned(), |m| m.display_name().to_owned()),
                pinned,
                current: opening.as_deref() == Some(plugin),
            })
            .collect()
    }

    /// Pins or unpins the source `plugin` for the palette in `window`, saved where the source
    /// picker keeps its pins, and shows the tabs in their new order.
    pub(super) fn toggle_palette_pin(&mut self, host: &mut Host, window: WindowKey, plugin: &str) {
        if let Err(error) = preferences::of_mut(host)
            .and_then(|preferences| picker::toggle_pin_in(preferences, plugin))
        {
            report(&format!("couldn't save the pinned sources: {error}"));
            return;
        }
        if let Some(catalogs) = &mut self.palette.inputs.catalogs {
            catalogs.reload_pins(preferences::of(host));
        }
        self.palette.inputs.symbol_tabs = self.palette_symbol_tabs(host, window);
        let inputs = &self.palette.inputs;
        let palette = self.palette.layer.palette_mut();
        inputs.query(inputs.now, |rows| palette.refresh(rows));
        self.palette.redraw = true;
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
        let current = chart_source(host, chart);
        // The tab the palette shows, which a scope's chord or a refresh may have reset.
        let search = self.palette.layer.palette().symbol_search().clone();
        let catalogs = self
            .palette
            .inputs
            .catalogs
            .get_or_insert_with(|| Picker::catalogs_only(host, window, chart));
        let candidates = match (scope, search) {
            (Some(Scope::Symbols), SymbolSearch::CurrentAndPinned) => {
                catalogs.opening_sources(current.as_deref())
            }
            (Some(Scope::Symbols), SymbolSearch::Source(plugin)) => picker::sources(host)
                .into_iter()
                .filter(|source| *source == plugin)
                .collect(),
            (Some(Scope::Symbols), SymbolSearch::AllSources) | (_, _) => picker::sources(host),
        };
        // A symbol with a timeframe, `btc 4h` or `gold daily`, asks for the symbol: the palette
        // reads the timeframe itself.
        let symbol = match scope {
            Some(Scope::Symbols) => symbol_before_timeframe(query),
            _ => None,
        };
        let query = symbol.as_deref().unwrap_or(query);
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
        let rows = symbol_rows(catalogs, host, &origins);
        self.palette.inputs.set_symbols(host, rows);
    }

    /// Drops every request the palette's catalogs were to send and the symbols they listed,
    /// for a query no catalog may read, and tells the palette it waits for none.
    fn stop_asking_catalogs(&mut self) {
        if let Some(catalogs) = &mut self.palette.inputs.catalogs {
            catalogs.stop_asking();
        }
        self.palette.inputs.clear_symbols();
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
        let rows = symbol_rows(catalogs, host, &origins);
        self.palette.inputs.set_symbols(host, rows);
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
        self.palette.inputs.clear_symbols();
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
            // The workspace open now is where the user already is.
            PaletteAction::OpenWorkspace { folder }
                if same_folder(Path::new(folder), &self.folder) =>
            {
                Some(false)
            }
            PaletteAction::OpenWorkspace { folder } => {
                if let Err(error) = self.open_folder(host, Path::new(folder)) {
                    report(&format!("couldn't switch to {folder}: {error}"));
                }
                Some(true)
            }
            PaletteAction::SetAppSetting { .. }
            | PaletteAction::SetNodeSetting { .. }
            | PaletteAction::SetSeriesSetting { .. }
            | PaletteAction::SetDefaultSetting { .. }
            | PaletteAction::OpenSettingInForm { .. } => {
                Some(self.run_setting_action(host, window, action))
            }
            PaletteAction::RunAppCommand { .. }
            | PaletteAction::RunPluginCommand { .. }
            | PaletteAction::OpenCommandForm { .. }
            | PaletteAction::OpenSymbol { .. }
            | PaletteAction::AddPlugin { .. }
            | PaletteAction::OpenAddForm { .. }
            | PaletteAction::UseScope { .. }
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
        if let PaletteAction::OpenSettingInForm { target, .. } = action {
            return self.open_setting(host, window, target);
        }
        let (target, value) = match setting_edit(host, action) {
            Ok(Some(edit)) => edit,
            Ok(None) => return false,
            Err(problem) => {
                report(&problem);
                return false;
            }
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
            SettingTarget::Series {
                series, plugin_id, ..
            } => {
                let open = SubjectOpen {
                    window,
                    subject: Subject::Series(*series),
                    target: series_layer(plugin_id, *series),
                    view: View::Full,
                };
                self.open_settings_node(host, open)
            }
            SettingTarget::Defaults { plugin_id, .. } => {
                self.open_settings_plugin(host, window, plugin_id)
            }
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
        self.open_picked(host, &picked)
    }
}

#[cfg(test)]
mod tests;
