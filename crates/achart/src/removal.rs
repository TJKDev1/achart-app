//! Removing and restoring the plugins the app bundles (#74, VISION §3).
//!
//! The ids of the plugins the user removed are an app setting no settings page shows,
//! [`REMOVED_SETTING`], and [`load`] leaves them out at the start. While the app runs,
//! [`AChart`](crate::app::AChart) unloads and loads them with the host, which keeps what the
//! workspace holds of a removed plugin. Everything here goes by a plugin's row in the bundled
//! table and its manifest's roles, so a new bundled plugin needs no code of its own.

use std::fs;
use std::path::{Path, PathBuf};

use achart_chart::{Problem, SeriesProblem};
use achart_desktop::{Host, Preferences, PreferencesError};
use achart_host::manifest::Manifest;
use achart_host::settings_schema::{
    SettingsSchema, StaticChoice, StaticField, StaticGroup, StaticSettingsSchema, ToSchema,
};
use achart_host::{Command, read_manifest, read_services};

use crate::bundled::{
    self, Bundled, Loaded, LoadedPlugin, is_loaded, load_one, loaded_tools, modules,
};
use crate::charts::candles_of;
use crate::installed::is_bundled;
use crate::settings_ui::catalog::display_name;

pub(crate) mod rows;
pub(crate) mod sources;

/// The app setting that holds the removed bundled plugins: their ids, between spaces.
pub(crate) const REMOVED_SETTING: &str = "plugins.removed";
/// The schema of [`REMOVED_SETTING`]. The app doesn't pass it to the settings pages: the plugin manager
/// changes it, and users never see ids (SETTINGS.md §1).
pub(crate) const REMOVAL_STATE: StaticSettingsSchema =
    StaticSettingsSchema::new(&[StaticGroup::inputs(
        "Removed plugins",
        &[StaticField::text(REMOVED_SETTING, "Removed plugins", "")],
    )]);

/// The app setting that says which removals the plugin manager confirms.
pub(crate) const CONFIRM: &str = "confirm-removals";
const CONFIRM_FIELDS: [StaticField; 1] = [StaticField::choice(
    CONFIRM,
    "Confirm removals",
    "risk",
    &[
        StaticChoice {
            value: "always",
            label: "Always",
        },
        StaticChoice {
            value: "risk",
            label: "By risk",
        },
        StaticChoice {
            value: "required",
            label: "Required only",
        },
    ],
)
.with_keywords(&["plugin", "remove", "warning"])];
/// The settings group of the plugin manager.
pub(crate) const GROUP: StaticGroup = StaticGroup::inputs("Plugins", &CONFIRM_FIELDS);

/// The app's command that opens the plugin manager from the status bar's mark, listed only while
/// a required plugin is removed. Its title is the mark's text, such as "Candles removed".
/// `shell.default` looks for this id.
pub(crate) const REMOVED_COMMAND: &str = "plugins.removed";
/// The app's command listed only while a chart has lost its prices with a removed plugin, required
/// or not ([`lost_prices`]). It does nothing: `shell.default` looks for this id, since its readout
/// would show another series' value, such as volume, as the price.
pub(crate) const PRICES_COMMAND: &str = "plugins.prices-removed";
/// The prefix of the app's command that restores a removed plugin, which the plugin's id
/// follows, as in `plugins.restore.chart.candles`.
pub(crate) const RESTORE_COMMAND: &str = "plugins.restore.";

/// The ids in `preferences` of the plugins the user removed, each once. One this version of the
/// app doesn't bundle stays in the list, for a version that does.
pub(crate) fn removed_ids(preferences: &Preferences) -> Vec<String> {
    let settings = preferences.app(&REMOVAL_STATE.to_schema());
    let mut removed: Vec<String> = Vec::new();
    for id in settings
        .str(REMOVED_SETTING)
        .unwrap_or_default()
        .split_whitespace()
    {
        if !removed.iter().any(|known| known == id) {
            removed.push(id.to_owned());
        }
    }
    removed
}

/// Adds the bundled plugin `id` to the removed ones in `preferences`.
///
/// # Errors
///
/// If the preferences file can't be written. The list stays as it was.
pub(crate) fn add_removed(preferences: &mut Preferences, id: &str) -> Result<(), PreferencesError> {
    let mut ids = removed_ids(preferences);
    ids.retain(|other| other != id);
    ids.push(id.to_owned());
    save_removed(preferences, &ids)
}

/// Takes the plugin `id` out of the removed ones in `preferences`.
///
/// # Errors
///
/// As [`add_removed`].
pub(crate) fn drop_removed(
    preferences: &mut Preferences,
    id: &str,
) -> Result<(), PreferencesError> {
    let mut ids = removed_ids(preferences);
    ids.retain(|other| other != id);
    save_removed(preferences, &ids)
}

/// Saves `ids` as the removed plugins, or takes the setting out if there are none.
fn save_removed(preferences: &mut Preferences, ids: &[String]) -> Result<(), PreferencesError> {
    if ids.is_empty() {
        return preferences.reset_app_value(REMOVED_SETTING);
    }
    let schema = REMOVAL_STATE.to_schema();
    preferences.set_app_value(&schema, REMOVED_SETTING, ids.join(" "))
}

/// Loads the bundled plugins of `table` in `folder` into `host`, as [`bundled::load`] does, but
/// for those the user removed.
///
/// Each removed one is loaded first and unloaded at once, before the workspace opens. It gets no
/// node, catalog, shell or host call; loading a series plugin binds it once with its default
/// settings, to learn whether it's a chart type. That tells the host its name, which a chart
/// without it shows beside Restore, and gives the app the candles' settings schema, which a
/// chart's series needs even while the candles are removed. [`Loaded`] counts it as loaded: a
/// required plugin whose module is missing or broken stops the app whether or not the user removed
/// it.
pub(crate) fn load(host: &mut Host, folder: &Path, table: &[Bundled]) -> Loaded {
    let removed = host.preferences().map(removed_ids).unwrap_or_default();
    let mut left_out = Loaded::default();
    for id in removed.iter().filter(|id| is_bundled(id, table)) {
        let schema = load_by_id(host, folder, table, id).and_then(|schema| {
            host.unload_plugin_keeping(id)
                .map_err(|error| error.to_string())?;
            Ok(schema)
        });
        // The load of the rest tries a module that fails here again, and reports it.
        if let Ok(schema) = schema {
            left_out.ids.push(id.clone());
            left_out
                .series
                .extend(schema.map(|schema| (id.clone(), schema)));
        }
    }
    let mut loaded = bundled::load(host, folder, table);
    loaded.ids.extend(left_out.ids);
    loaded.series.extend(left_out.series);
    loaded
}

/// The module in `folder` of the plugin `id`, with its manifest.
///
/// # Errors
///
/// If the folder can't be listed or no module in it has the id.
pub(crate) fn module_of(folder: &Path, id: &str) -> Result<(PathBuf, Manifest), String> {
    modules(folder)
        .map_err(|error| format!("couldn't list {}: {error}", folder.display()))?
        .into_iter()
        .find_map(|path| {
            let manifest = read_manifest(&fs::read(&path).ok()?).ok()?;
            (manifest.id == id).then_some((path, manifest))
        })
        .ok_or_else(|| format!("{} has no module of {id}", folder.display()))
}

/// Loads the bundled plugin `id` of `table` from its module in `folder` into `host`, with the
/// permissions the table grants it, and returns its settings schema if it's a series plugin.
/// The host builds the nodes it kept of the plugin again.
///
/// # Errors
///
/// If the module isn't there or doesn't load.
pub(crate) fn load_by_id(
    host: &mut Host,
    folder: &Path,
    table: &[Bundled],
    id: &str,
) -> Result<Option<SettingsSchema>, String> {
    let (path, _) = module_of(folder, id)?;
    match load_one(host, &path, table)? {
        LoadedPlugin::Series(_, schema) => Ok(Some(schema)),
        LoadedPlugin::Other(_) => Ok(None),
    }
}

/// Whether a loaded plugin lacks a service that the removed plugin `id` provides, so that the host
/// wouldn't unload it again. `false` if its module in `folder` can't be read, which a load reports.
pub(crate) fn is_needed(host: &Host, folder: &Path, id: &str) -> bool {
    let provided = module_of(folder, id)
        .ok()
        .and_then(|(path, _)| fs::read(path).ok())
        .and_then(|wasm| read_services(&wasm).ok());
    provided.is_some_and(|services| {
        let unmet = host.bus().unmet_needs();
        unmet
            .iter()
            .any(|need| services.provided(&need.need.name).is_some())
    })
}

/// The name of the plugin `id` as people read it, whether `host` runs it or the user removed it.
pub(crate) fn name_of(host: &Host, id: &str) -> String {
    let tool = || {
        loaded_tools(host)
            .into_iter()
            .find(|tool| tool.plugin == id)
    };
    host.removed_plugins()
        .get(id)
        .cloned()
        .or_else(|| tool().map(|tool| tool.name))
        .unwrap_or_else(|| display_name(host, id))
}

/// The removed plugins `host` runs without, by id, each with its name.
pub(crate) fn removed(host: &Host) -> impl Iterator<Item = (&str, &str)> {
    // The host lists one that is back until each of its nodes is.
    host.removed_plugins()
        .iter()
        .filter(|(id, _)| !is_loaded(host, id))
        .map(|(id, name)| (id.as_str(), name.as_str()))
}

/// Whether `problem` is only that the user removed the plugin that draws the series, which the
/// chart says already.
pub(crate) fn is_removal(host: &Host, problem: &SeriesProblem) -> bool {
    matches!(&problem.kind, Problem::UnknownKind(kind) if host.removed_plugins().contains_key(kind))
}

/// The app's command to restore each removed plugin, for the palette and the keymap. A shell isn't
/// told of them, since a plugin mustn't bring another back ([`crate::app::AChart`] refuses it).
pub(crate) fn restore_commands(host: &Host) -> impl Iterator<Item = Command> {
    removed(host)
        .map(|(id, name)| Command::new(format!("{RESTORE_COMMAND}{id}"), format!("Restore {name}")))
}

/// Whether a chart's prices are drawn by a series whose plugin the user removed.
pub(crate) fn lost_prices(host: &Host) -> bool {
    let graph = host.graph();
    graph
        .charts()
        .filter_map(|(chart, _)| candles_of(graph, chart))
        .any(|(_, series)| host.removed_plugins().contains_key(&series.kind))
}

/// The app's [`PRICES_COMMAND`] while a chart has lost its prices, or `None`.
pub(crate) fn prices_command(host: &Host) -> Option<Command> {
    lost_prices(host).then(|| Command::new(PRICES_COMMAND, "Prices removed"))
}

/// The app's [`REMOVED_COMMAND`] while a required plugin of `table` is removed, or `None`.
pub(crate) fn mark_command(host: &Host, table: &[Bundled]) -> Option<Command> {
    let required: Vec<&str> = removed(host)
        .filter(|(id, _)| {
            table
                .iter()
                .any(|plugin| plugin.required && plugin.id == *id)
        })
        .map(|(_, name)| name)
        .collect();
    let what = match required[..] {
        [] => return None,
        [name] => name.to_owned(),
        _ => required.len().to_string(),
    };
    Some(Command::new(REMOVED_COMMAND, format!("{what} removed")))
}

#[cfg(test)]
mod tests;
