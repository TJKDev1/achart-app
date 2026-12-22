//! Removing and restoring the plugins the app bundles (#74, VISION §3).
//!
//! The ids of the plugins the user removed are an app setting no settings page shows,
//! [`REMOVED`], and [`load`] leaves them out at the start. While the app runs,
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
use achart_host::{Command, read_manifest};

use crate::bundled::{self, Bundled, Loaded, load_one, modules};
use crate::installed::is_bundled;

pub(crate) mod rows;

/// The app setting that holds the removed bundled plugins: their ids, between spaces.
pub(crate) const REMOVED: &str = "plugins.removed";
/// The schema of [`REMOVED`]. The app doesn't pass it to the settings pages: the plugin manager
/// changes it, and users never see ids (SETTINGS.md §1).
pub(crate) const REMOVAL_STATE: StaticSettingsSchema =
    StaticSettingsSchema::new(&[StaticGroup::inputs(
        "Removed plugins",
        &[StaticField::text(REMOVED, "Removed plugins", "")],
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
pub(crate) const MARK_COMMAND: &str = "plugins.removed";
/// The prefix of the app's command that restores a removed plugin, which the plugin's id
/// follows, as in `plugins.restore.chart.candles`.
pub(crate) const RESTORE_COMMAND: &str = "plugins.restore.";

/// The ids in `preferences` of the plugins the user removed, each once. One this version of the
/// app doesn't bundle stays in the list, for a version that does.
pub(crate) fn read(preferences: &Preferences) -> Vec<String> {
    let settings = preferences.app(&REMOVAL_STATE.to_schema());
    let mut removed: Vec<String> = Vec::new();
    for id in settings.str(REMOVED).unwrap_or_default().split_whitespace() {
        if !removed.iter().any(|known| known == id) {
            removed.push(id.to_owned());
        }
    }
    removed
}

/// Saves in `preferences` whether the user `removed` the bundled plugin `id`.
///
/// # Errors
///
/// If the preferences file can't be written. The list stays as it was.
pub(crate) fn write(
    preferences: &mut Preferences,
    id: &str,
    removed: bool,
) -> Result<(), PreferencesError> {
    let mut ids = read(preferences);
    ids.retain(|other| other != id);
    if removed {
        ids.push(id.to_owned());
    }
    if ids.is_empty() {
        return preferences.reset_app_value(REMOVED);
    }
    preferences.set_app_value(&REMOVAL_STATE.to_schema(), REMOVED, ids.join(" "))
}

/// Loads the bundled plugins of `table` in `folder` into `host`, as [`bundled::load`] does, but
/// for those the user removed.
///
/// Each removed one is loaded first and unloaded at once, before the workspace opens, so none of
/// its code runs. That tells the host its name, which a chart without it shows beside Restore,
/// and gives the app the candles' settings schema, which a chart's series needs even while the
/// candles are removed. [`Loaded`] counts it as loaded: a required plugin whose module is
/// missing or broken stops the app whether or not the user removed it.
pub(crate) fn load(host: &mut Host, folder: &Path, table: &[Bundled]) -> Loaded {
    let removed = host.preferences().map(read).unwrap_or_default();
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
    load_one(host, &path, table).map(|(_, schema)| schema)
}

/// The removed plugins `host` runs without, by id, each with its name.
fn removed(host: &Host) -> impl Iterator<Item = (&str, &str)> {
    // The host lists one that is back until each of its nodes is.
    host.removed_plugins()
        .iter()
        .filter(|(id, _)| host.manifest(id).is_none())
        .map(|(id, name)| (id.as_str(), name.as_str()))
}

/// Whether `problem` is only that the user removed the plugin that draws the series, which the
/// chart says already.
pub(crate) fn is_removal(host: &Host, problem: &SeriesProblem) -> bool {
    matches!(&problem.kind, Problem::UnknownKind(kind) if host.removed_plugins().contains_key(kind))
}

/// The app's command to restore each removed plugin, for the palette, the keymap and the shell.
pub(crate) fn restore_commands(host: &Host) -> impl Iterator<Item = Command> {
    removed(host)
        .map(|(id, name)| Command::new(format!("{RESTORE_COMMAND}{id}"), format!("Restore {name}")))
}

/// The app's [`MARK_COMMAND`] while a required plugin of `table` is removed, or `None`.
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
    Some(Command::new(MARK_COMMAND, format!("{what} removed")))
}

#[cfg(test)]
mod tests;
