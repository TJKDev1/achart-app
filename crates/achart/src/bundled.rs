//! The first-party plugins that ship with the app.
//!
//! `scripts/build-plugins.sh` builds each crate in `plugins/` for wasm32 and copies its module
//! into a `plugins` folder beside the `achart` binary, named after the plugin's id. An
//! installer puts them in the same place.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_desktop::Host;
use achart_host::read_manifest;

/// The folder beside the executable at `exe` that holds the bundled plugins.
pub(crate) fn folder_beside(exe: &Path) -> PathBuf {
    exe.with_file_name("plugins")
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

/// Loads every module in `folder` into `host`, and returns the plugins' ids.
///
/// Bundled plugins come with the app, so each gets the permissions its manifest asks for. The
/// permission prompt for plugins the user installs comes with the plugin manager (#21).
///
/// # Errors
///
/// A message naming the module that couldn't be read or loaded.
pub(crate) fn load(host: &mut Host, folder: &Path) -> Result<Vec<String>, String> {
    let modules = modules(folder).map_err(|error| {
        format!(
            "couldn't list the bundled plugins in {}: {error}. Build them with \
             scripts/build-plugins.sh",
            folder.display()
        )
    })?;
    let mut ids = Vec::new();
    for path in modules {
        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        let wasm = fs::read(&path).map_err(|error| failed(&error))?;
        let manifest = read_manifest(&wasm).map_err(|error| failed(&error))?;
        let id = host
            .load_plugin(&wasm, &manifest.permissions)
            .map_err(|error| failed(&error))?;
        ids.push(id);
    }
    Ok(ids)
}

#[cfg(test)]
mod tests;
