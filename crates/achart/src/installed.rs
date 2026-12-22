//! The plugins the user installed, which the app loads on start with what the user approved.
//!
//! They live in the `plugins` folder of the data folder, apart from the bundled plugins beside
//! the binary (the app's ADR 0004). Each has a folder named after its id with its module and its
//! grants, as the engine's [`PluginFolder`] keeps them (engine ADR 0059). The bundled table plays
//! no part here: an installed plugin runs with what the user approved in the permission prompt.

use std::path::Path;

use achart_desktop::{Host, PluginFolder};
use achart_host::manifest::{Manifest, Role};

use crate::bundled::{Bundled, Loaded};

/// The folder in the data folder that holds the installed plugins.
pub(crate) const FOLDER: &str = "plugins";

/// The installed plugins in the data folder `data`.
pub(crate) fn folder_in(data: &Path) -> PluginFolder {
    PluginFolder::new(data.join(FOLDER))
}

/// Loads each plugin installed in `installs` into `host` with what the user approved for it.
///
/// A plugin that doesn't read or load is skipped and noted, so one bad install doesn't stop
/// the app. So is one whose id is in the bundled `table`: the bundled plugin keeps its id, and
/// the installed copy can't take its place. So is one the user hasn't decided on, with no
/// grants file or grants written for another module, as when the module was swapped after
/// they approved it: nothing installed runs before the user decides, and the plugin manager
/// lists it for review. A plugin whose grants ask for less than its manifest loads with what
/// the user approved, and the note says to review it.
pub(crate) fn load(host: &mut Host, installs: &PluginFolder, table: &[Bundled]) -> Loaded {
    let mut loaded = Loaded::default();
    let listed = match installs.list() {
        Ok(listed) => listed,
        Err(error) => {
            loaded.problem(
                "Couldn't list installed plugins".into(),
                format!(
                    "couldn't list the installed plugins in {}: {error}",
                    installs.folder().display()
                ),
            );
            return loaded;
        }
    };
    for entry in listed {
        load_one(host, entry, table, &mut loaded);
    }
    loaded
}

fn load_one(
    host: &mut Host,
    entry: achart_desktop::Listed,
    table: &[Bundled],
    loaded: &mut Loaded,
) {
    let plugin = match entry.plugin {
        Ok(plugin) => plugin,
        Err(error) => {
            loaded.problem(
                format!("Couldn't load {}", entry.id),
                format!("skipped the installed {}: {error}", entry.id),
            );
            return;
        }
    };
    if is_bundled(&entry.id, table) {
        loaded.problem(
            format!("Already bundled: {}", entry.id),
            format!(
                "skipped the installed {}: the app bundles a plugin with that id",
                entry.id
            ),
        );
        return;
    }
    let Some(approval) = &plugin.approval else {
        loaded.problem(
            format!("Review permissions: {}", entry.id),
            format!(
                "didn't load the installed {}: you haven't decided what it may do. Review it \
                 in the plugin manager",
                entry.id
            ),
        );
        return;
    };
    if !plugin.newly_asked().is_empty() {
        loaded.problem(
            format!("New permissions requested: {}", entry.id),
            format!(
                "the installed {} asks for more than you approved; it runs with your earlier \
                 answers until you review it in the plugin manager",
                entry.id
            ),
        );
    }
    let wasm = plugin.file.wasm();
    let result = if is_tool(plugin.file.manifest()) {
        host.load_tool_plugin(wasm)
    } else {
        host.load_plugin(wasm, &approval.approved)
    };
    match result {
        Ok(id) => loaded.ids.push(id),
        Err(error) => loaded.problem(
            format!("Couldn't load {}", entry.id),
            format!("skipped the installed {}: {error}", entry.id),
        ),
    }
}

/// Whether `manifest` is a drawing tool's, which the host loads as a kind of drawing rather
/// than of node and gives no permissions (engine ADR 0048).
pub(crate) fn is_tool(manifest: &Manifest) -> bool {
    manifest.roles.contains(&Role::Tool)
}

/// What the user approved for `plugin`, in the form [`Host::load_plugin`] takes. Nothing if
/// they haven't decided on its module, in which case [`load`] doesn't load it.
#[cfg(test)]
pub(crate) fn approved(
    plugin: &achart_desktop::InstalledPlugin,
) -> Vec<achart_host::manifest::Permission> {
    plugin
        .approval
        .as_ref()
        .map(|approval| approval.approved.clone())
        .unwrap_or_default()
}

/// Whether the bundled `table` has a plugin with the id `id`.
pub(crate) fn is_bundled(id: &str, table: &[Bundled]) -> bool {
    table.iter().any(|plugin| plugin.id == id)
}

#[cfg(test)]
mod tests;
