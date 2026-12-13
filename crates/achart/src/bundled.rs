//! The first-party plugins that ship with the app.
//!
//! `scripts/build-plugins.sh` builds each crate in `plugins/` for wasm32 and copies its module
//! into a `plugins` folder beside the `achart` binary, named after the plugin's id. An
//! installer puts them in the same place.
//!
//! Anyone who can write to that folder can drop a module into it, so the folder alone doesn't
//! make a plugin trusted. [`table`] lists the plugins the app bundles, with the permissions it
//! grants each, and a module whose id isn't there doesn't load. Plugins the user installs get
//! the permission prompt instead, and live in the data folder ([`installed`](crate::installed)).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_desktop::Host;
use achart_host::manifest::Permission;
use achart_host::read_manifest;

/// The id of the sample source, which a new workspace charts until the picker (#1) exists.
pub(crate) const SAMPLE_SOURCE: &str = "src.sample";
/// The id of the Kraken source, which reads Kraken's public market data.
pub(crate) const KRAKEN_SOURCE: &str = "src.kraken";
/// The hosts the Kraken source may reach: Kraken's REST API and its WebSocket.
pub(crate) const KRAKEN_HOSTS: [&str; 2] = ["api.kraken.com", "ws.kraken.com"];

/// A plugin the app bundles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bundled {
    pub(crate) id: &'static str,
    /// The permissions the app grants it. A permission its manifest asks for that isn't here
    /// is left out, so a module that was swapped for one asking for more gets no more.
    pub(crate) grants: Vec<Permission>,
    /// Whether the app can't start without it.
    pub(crate) required: bool,
}

/// The plugins the app bundles. Add a plugin here when its crate goes into `plugins/`.
pub(crate) fn table() -> Vec<Bundled> {
    vec![
        Bundled {
            id: SAMPLE_SOURCE,
            grants: Vec::new(),
            required: true,
        },
        Bundled {
            id: KRAKEN_SOURCE,
            grants: vec![
                Permission::Net(KRAKEN_HOSTS.iter().map(|&host| host.into()).collect()),
                Permission::Storage,
            ],
            required: false,
        },
    ]
}

/// The folder beside the executable at `exe` that holds the bundled plugins.
pub(crate) fn folder_beside(exe: &Path) -> PathBuf {
    exe.with_file_name("plugins")
}

/// What [`load`] did.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    /// The ids of the plugins it loaded, in the order it loaded them.
    pub(crate) ids: Vec<String>,
    /// Why each module it skipped didn't load, or why the folder couldn't be listed.
    pub(crate) problems: Vec<String>,
}

impl Loaded {
    /// The required plugins of `table` that didn't load.
    pub(crate) fn missing<'a>(&self, table: &'a [Bundled]) -> Vec<&'a str> {
        table
            .iter()
            .filter(|plugin| plugin.required && !self.ids.iter().any(|id| id == plugin.id))
            .map(|plugin| plugin.id)
            .collect()
    }
}

/// Loads each module in `folder` whose plugin is in `table` into `host`, with the permissions
/// [`granted`] gives it. A module that can't be read or loaded, or isn't in the table, is
/// skipped, and the problem is noted, so one bad file doesn't stop the app.
pub(crate) fn load(host: &mut Host, folder: &Path, table: &[Bundled]) -> Loaded {
    let mut loaded = Loaded::default();
    let modules = match modules(folder) {
        Ok(modules) => modules,
        Err(error) => {
            loaded.problems.push(format!(
                "couldn't list the bundled plugins in {}: {error}",
                folder.display()
            ));
            return loaded;
        }
    };
    for path in modules {
        match load_one(host, &path, table) {
            Ok(id) => loaded.ids.push(id),
            Err(problem) => loaded
                .problems
                .push(format!("skipped {}: {problem}", path.display())),
        }
    }
    loaded
}

/// The permissions in `requested` that `grants` holds too. Each must match whole: a grant of
/// the network to one host doesn't cover a request for two.
pub(crate) fn granted(requested: &[Permission], grants: &[Permission]) -> Vec<Permission> {
    requested
        .iter()
        .filter(|permission| grants.contains(permission))
        .cloned()
        .collect()
}

/// The modules in `folder`: every `.wasm` file, by name in byte order, so the plugins load in
/// the same order on every run.
///
/// # Errors
///
/// If the folder can't be listed.
pub(crate) fn modules(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut modules = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "wasm")
            && path.is_file()
        {
            modules.push(path);
        }
    }
    modules.sort();
    Ok(modules)
}

/// Loads the module at `path` if `table` lists its plugin, and returns the plugin's id.
fn load_one(host: &mut Host, path: &Path, table: &[Bundled]) -> Result<String, String> {
    let wasm = fs::read(path).map_err(|error| error.to_string())?;
    let manifest = read_manifest(&wasm).map_err(|error| error.to_string())?;
    let bundled = table
        .iter()
        .find(|plugin| plugin.id == manifest.id)
        .ok_or_else(|| format!("`{}` isn't a plugin the app bundles", manifest.id))?;
    let approved = granted(&manifest.permissions, &bundled.grants);
    host.load_plugin(&wasm, &approved)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
