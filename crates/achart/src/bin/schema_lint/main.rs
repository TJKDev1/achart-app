//! Checks bundled plugins' settings schemas against `docs/SETTINGS.md` (#28).
//!
//! Reads the ABI 11 `achart.settings` section of each `.wasm` module. The rules live in
//! [`rules`]; per-plugin exceptions live in `plugins/schema-lint.toml`.

mod config;
mod rules;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use achart_host::{read_manifest, read_settings_schema};

use crate::config::{LintConfig, PluginExceptions};
use crate::rules::{Violation, lint_schema};

/// Arguments parsed from the command line.
#[derive(Debug, PartialEq, Eq)]
struct Args {
    /// Path to `schema-lint.toml`.
    config: PathBuf,
    /// Optional `plugins/` source directory to verify every crate has a matching `.wasm` module.
    plugins_dir: Option<PathBuf>,
    /// `.wasm` files or folders holding `.wasm` files to check.
    inputs: Vec<PathBuf>,
}

/// The result of reading and linting one `.wasm` module.
#[derive(Debug, PartialEq, Eq)]
struct Linted {
    /// Plugin id from the module's manifest.
    id: String,
    /// Every rule violation found in the module's schema or its exceptions.
    violations: Vec<Violation>,
}

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let mut err = io::stderr().lock();
    if run(&args, &mut err) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs the linter with `args`, writing diagnostics to `out`. Returns `true` when every check
/// passes.
fn run(args: &[OsString], out: &mut impl Write) -> bool {
    match check(args) {
        Ok(violations) => {
            for violation in &violations {
                drop(writeln!(out, "{violation}"));
            }
            violations.is_empty()
        }
        Err(message) => {
            drop(writeln!(out, "schema-lint: {message}"));
            false
        }
    }
}

/// Parses `args`, loads the exception config, finds the `.wasm` inputs and returns every
/// violation.
fn check(args: &[OsString]) -> Result<Vec<Violation>, String> {
    let parsed = parse_args(args)?;
    let config_path = parsed.config.display();
    let text = fs::read_to_string(&parsed.config)
        .map_err(|error| format!("couldn't read {config_path}: {error}"))?;
    let config = LintConfig::parse(&text).map_err(|error| format!("{config_path}: {error}"))?;
    let modules = collect_modules(&parsed.inputs)?;
    Ok(lint_modules(
        &modules,
        &config,
        parsed.plugins_dir.as_deref(),
    ))
}

/// Parses `--plugins-dir <dir>` (optional), `<config.toml>`, and one or more `.wasm` paths.
fn parse_args(args: &[OsString]) -> Result<Args, String> {
    const USAGE: &str = "usage: schema-lint [--plugins-dir <plugins/>] <config.toml> <wasm|dir>...";
    let mut plugins_dir = None;
    let mut positional = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--plugins-dir" {
            if plugins_dir.is_some() {
                return Err(format!("duplicate --plugins-dir; {USAGE}"));
            }
            let dir = iter.next().ok_or_else(|| USAGE.to_owned())?;
            plugins_dir = Some(PathBuf::from(dir));
        } else if arg.to_str().is_some_and(|text| text.starts_with('-')) {
            return Err(format!("unknown flag {}; {USAGE}", arg.display()));
        } else {
            positional.push(PathBuf::from(arg));
        }
    }
    let mut positional = positional.into_iter();
    let config = positional.next().ok_or_else(|| USAGE.to_owned())?;
    let inputs: Vec<PathBuf> = positional.collect();
    if inputs.is_empty() {
        return Err(USAGE.to_owned());
    }
    Ok(Args {
        config,
        plugins_dir,
        inputs,
    })
}

/// Expands files and directories in `inputs` into a sorted list of `.wasm` paths.
fn collect_modules(inputs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut modules = Vec::new();
    for path in inputs {
        if path.is_dir() {
            let entries = fs::read_dir(path)
                .map_err(|error| format!("couldn't list {}: {error}", path.display()))?;
            for entry in entries {
                let entry =
                    entry.map_err(|error| format!("couldn't read {}: {error}", path.display()))?;
                let file = entry.path();
                if file.is_file() && file.extension().is_some_and(|ext| ext == "wasm") {
                    modules.push(file);
                }
            }
        } else if path.is_file() {
            modules.push(path.clone());
        } else {
            return Err(format!("{} is neither a file nor a folder", path.display()));
        }
    }
    modules.sort();
    modules.dedup();
    if modules.is_empty() {
        return Err("no .wasm modules found to check".into());
    }
    Ok(modules)
}

/// Lints every module in `modules` against `config`, and checks `plugins_dir` coverage when set.
fn lint_modules(
    modules: &[PathBuf],
    config: &LintConfig,
    plugins_dir: Option<&Path>,
) -> Vec<Violation> {
    let mut violations = Vec::new();
    let mut seen_ids = BTreeSet::new();
    for path in modules {
        match lint_wasm_file(path, config) {
            Ok(linted) => {
                seen_ids.insert(linted.id);
                violations.extend(linted.violations);
            }
            Err(message) => violations.push(Violation {
                plugin: path.display().to_string(),
                field: None,
                message,
            }),
        }
    }
    for plugin in config.plugins() {
        if !seen_ids.contains(plugin) {
            violations.push(Violation {
                plugin: plugin.to_owned(),
                field: None,
                message: "config lists a plugin that wasn't checked".into(),
            });
        }
    }
    if let Some(dir) = plugins_dir {
        violations.extend(check_plugins_dir(dir, &seen_ids));
    }
    violations
}

/// Reads and lints one compiled `.wasm` module at `path`, returning its plugin id and violations.
fn lint_wasm_file(path: &Path, config: &LintConfig) -> Result<Linted, String> {
    let wasm = fs::read(path).map_err(|error| format!("couldn't read: {error}"))?;
    lint_wasm_bytes(&wasm, config)
}

/// Reads the manifest and settings schema from `wasm`, returning its plugin id and violations.
fn lint_wasm_bytes(wasm: &[u8], config: &LintConfig) -> Result<Linted, String> {
    let manifest = read_manifest(wasm).map_err(|error| format!("invalid manifest: {error}"))?;
    let schema = read_settings_schema(wasm)
        .map_err(|error| format!("invalid settings schema: {error}"))?
        .unwrap_or_default();
    let exceptions = config
        .exceptions_for(&manifest.id)
        .cloned()
        .unwrap_or_else(PluginExceptions::default);
    let violations = lint_schema(&manifest.id, &schema, &exceptions);
    Ok(Linted {
        id: manifest.id,
        violations,
    })
}

/// Checks every first-party plugin folder `<dir>/<id>/Cargo.toml` against `seen`. Assumes each
/// crate folder's name equals its plugin's manifest id, as `scripts/build-plugins.sh` does.
fn check_plugins_dir(dir: &Path, seen: &BTreeSet<String>) -> Vec<Violation> {
    let expected = match plugin_crate_ids(dir) {
        Ok(ids) => ids,
        Err(message) => {
            return vec![Violation {
                plugin: dir.display().to_string(),
                field: None,
                message,
            }];
        }
    };
    expected
        .into_iter()
        .filter(|id| !seen.contains(id))
        .map(|id| Violation {
            plugin: id,
            field: None,
            message: "plugin crate has no matching .wasm module in the checked inputs".into(),
        })
        .collect()
}

/// Returns the sorted folder names under `dir` that contain the `Cargo.toml` of a crate with a
/// module. Folder names are taken as plugin ids.
fn plugin_crate_ids(dir: &Path) -> Result<Vec<String>, String> {
    let entries = fs::read_dir(dir)
        .map_err(|error| format!("couldn't list plugins folder {}: {error}", dir.display()))?;
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("couldn't read {}: {error}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() && has_module(&path.join("Cargo.toml"))? {
            let name = entry.file_name().into_string().map_err(|raw| {
                format!(
                    "non-UTF-8 plugin folder name {} in {}",
                    raw.display(),
                    dir.display()
                )
            })?;
            ids.push(name);
        }
    }
    ids.sort();
    Ok(ids)
}

/// Whether `manifest` is there and doesn't say `module = false`, which `scripts/build-plugins.sh`
/// reads too: such a crate has no module to build yet.
fn has_module(manifest: &Path) -> Result<bool, String> {
    if !manifest.is_file() {
        return Ok(false);
    }
    let text = fs::read_to_string(manifest)
        .map_err(|error| format!("couldn't read {}: {error}", manifest.display()))?;
    Ok(!text.lines().any(|line| line == "module = false"))
}
