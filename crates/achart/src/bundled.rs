//! The first-party plugins and themes that ship with the app.
//!
//! `scripts/build-plugins.sh` builds each crate in `plugins/` for wasm32 and copies its module
//! into a `plugins` folder beside the `achart` binary, named after the plugin's id, and stages
//! `assets/themes/*.toml` into a `themes` folder beside it. An installer puts both in the same
//! place.
//!
//! Anyone who can write to that folder can drop a module into it, so the folder alone doesn't
//! make a plugin trusted. [`table`] lists the plugins the app bundles, with the permissions it
//! grants each, and a module whose id isn't there doesn't load. Plugins the user installs get
//! the permission prompt instead, and live in the data folder ([`installed`](crate::installed)).
//!
//! A series plugin, such as [`CANDLES`], loads as a kind of series rather than of node. It gets
//! no permissions whatever its row says: the host refuses every call a series makes (engine
//! ADR 0065). A tool plugin, such as [`TRENDLINE`], loads as a kind of drawing, and gets none
//! either (engine ADR 0048).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_desktop::{Host, Keymap, THEMES_FOLDER};
use achart_host::manifest::{Manifest, Permission, Role, valid_id};
use achart_host::settings_schema::SettingsSchema;
use achart_host::shell::ToolPlugin;
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_host::{Commands, read_manifest, read_settings_schema};
use achart_ui::Icon;

/// The id of the sample source, which a new workspace charts until the picker (#1) exists.
pub(crate) const SAMPLE_SOURCE: &str = "src.sample";
/// The symbol a chart of the sample source shows, in the top bar, its tab and its readout.
pub(crate) const SAMPLE_SYMBOL: &str = "SAMPLE";
/// The id of the Kraken source, which reads Kraken's public market data.
pub(crate) const KRAKEN_SOURCE: &str = "src.kraken";
/// The bundled sources of bars. A chart opens one with a symbol, so the palette doesn't offer to
/// add one as it adds an indicator.
pub(crate) const SOURCES: [&str; 2] = [SAMPLE_SOURCE, KRAKEN_SOURCE];
/// The hosts the Kraken source may reach: Kraken's REST API and its WebSocket.
pub(crate) const KRAKEN_HOSTS: [&str; 2] = ["api.kraken.com", "ws.kraken.com"];
/// The id of the candles, the series every chart draws its source's bars with.
pub(crate) const CANDLES: &str = "chart.candles";
/// The id of the line, a series of one column of a source.
pub(crate) const LINE: &str = "chart.line";
/// The id of the volume bars a new workspace's chart shows under its price.
pub(crate) const VOLUME: &str = "chart.volume";
/// The id of the oscillator, a line between two levels on an axis from 0 to 100.
pub(crate) const OSCILLATOR: &str = "chart.oscillator";
/// The id of the moving average, an indicator the palette adds to a chart.
pub(crate) const MOVING_AVERAGE: &str = "ind.ma";
/// The id of the relative strength index, an indicator the palette adds in a pane of its own.
pub(crate) const RSI: &str = "ind.rsi";
/// The id of the trend line, a drawing tool.
pub(crate) const TRENDLINE: &str = "tool.trendline";
/// The bundled theme the app starts with and maps `default` to when preferences omit or reset
/// the theme (DESIGN-SYSTEM §2).
pub(crate) const DEFAULT_THEME: &str = "achart";
/// The id of the bundled shell plugin that provides the Workstation layout.
pub(crate) const SHELL_DEFAULT: &str = "shell.default";

/// The id of the broker that keeps a paper account for one market. The app doesn't bundle it until it
/// has the panels to trade with.
pub(crate) const PAPER_BROKER: &str = "broker.paper";
/// The id of the watchlist panel, which lists symbols with their prices.
pub(crate) const WATCHLIST: &str = "panel.watchlist";
/// The topic the watchlist asks the app to edit its list on.
pub(crate) const WATCHLIST_EDIT_TOPIC: &str = "watchlist.edit.1";

/// What a notice calls a series of kind `kind`: the name of a bundled series, or "Series".
/// Plugins name themselves once manifests carry a name for people (TJKDev1/achartengine#444).
pub(crate) fn series_title(kind: &str) -> &'static str {
    match kind {
        CANDLES => "Candles",
        LINE => "Line",
        VOLUME => "Volume",
        OSCILLATOR => "Oscillator",
        _ => "Series",
    }
}

/// A plugin the app bundles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bundled {
    pub(crate) id: &'static str,
    /// The permissions the app grants it. A permission its manifest asks for that isn't here
    /// is left out, so a module that was swapped for one asking for more gets no more.
    pub(crate) grants: Vec<Permission>,
    /// Whether the app can't start without its module, and removing it asks the user to type its
    /// name (VISION §3).
    pub(crate) required: bool,
}

/// The plugins the app bundles. Add a plugin here when its crate goes into `plugins/`.
pub(crate) fn table() -> Vec<Bundled> {
    vec![
        optional(SAMPLE_SOURCE),
        Bundled {
            id: KRAKEN_SOURCE,
            grants: vec![
                Permission::Net(KRAKEN_HOSTS.iter().map(|&host| host.into()).collect()),
                Permission::Storage,
            ],
            required: false,
        },
        // Without its candles a chart draws no bars.
        Bundled {
            id: CANDLES,
            grants: Vec::new(),
            required: true,
        },
        optional(LINE),
        optional(VOLUME),
        optional(OSCILLATOR),
        optional(MOVING_AVERAGE),
        optional(RSI),
        // Without its default shell a window has only the host's bar.
        Bundled {
            id: SHELL_DEFAULT,
            grants: Vec::new(),
            required: true,
        },
        optional(TRENDLINE),
        Bundled {
            id: WATCHLIST,
            grants: vec![Permission::Bus {
                publish: vec![SymbolChange::TOPIC.into(), WATCHLIST_EDIT_TOPIC.into()],
                subscribe: Vec::new(),
            }],
            required: false,
        },
    ]
}

/// A bundled plugin with no permissions that the app starts without.
fn optional(id: &'static str) -> Bundled {
    Bundled {
        id,
        grants: Vec::new(),
        required: false,
    }
}

/// The icon of the bundled plugin `id` in the plugin manager.
pub(crate) fn icon(id: &str) -> Option<Icon> {
    match id {
        SAMPLE_SOURCE | KRAKEN_SOURCE => Some(Icon::SYMBOL),
        CANDLES => Some(Icon::CANDLES),
        LINE | MOVING_AVERAGE | OSCILLATOR | RSI => Some(Icon::LINE),
        VOLUME => Some(Icon::LAYERS),
        SHELL_DEFAULT => Some(Icon::PANE),
        TRENDLINE => Some(Icon::TREND_LINE),
        WATCHLIST => Some(Icon::EYE),
        _ => None,
    }
}

/// What the bundled plugin `id` adds, in a few words for the plugin manager.
pub(crate) fn summary(id: &str) -> &'static str {
    match id {
        SAMPLE_SOURCE => "Made-up bars",
        KRAKEN_SOURCE => "Live crypto prices",
        CANDLES => "Prices as candlesticks",
        LINE => "Prices as a line",
        VOLUME => "Volume under the price",
        OSCILLATOR => "A line between levels",
        MOVING_AVERAGE => "Simple and exponential",
        RSI => "Relative strength index",
        SHELL_DEFAULT => "Bars, tabs and panels",
        TRENDLINE => "Lines between two points",
        WATCHLIST => "Symbols with live prices",
        _ => "",
    }
}

/// The prefix of the app's command that makes a tool plugin the active tool, which the plugin's
/// id follows, as in `tool.use.tool.trendline`.
const TOOL_USE_COMMAND: &str = "tool.use.";

/// The id of the app's command that makes the tool plugin `plugin` the active tool, or `None` if
/// `plugin` is so long that no command can be named after it: a shell refuses a list of commands
/// that holds an invalid id.
pub(crate) fn tool_command(plugin: &str) -> Option<String> {
    Some(format!("{TOOL_USE_COMMAND}{plugin}")).filter(|id| valid_id(id))
}

/// The tool plugin that the app's command `command` makes the active tool, if it's such a command.
pub(crate) fn tool_of_command(command: &str) -> Option<&str> {
    command.strip_prefix(TOOL_USE_COMMAND)
}

/// Whether `manifest` is a drawing tool's, which the host loads as a kind of drawing rather
/// than of node and gives no permissions (engine ADR 0048).
pub(crate) fn is_tool(manifest: &Manifest) -> bool {
    manifest.roles.contains(&Role::Tool)
}

/// Why the app can't run the tool plugin of `manifest`, or `None` if it can or it isn't a tool.
pub(crate) fn tool_problem(manifest: &Manifest) -> Option<&'static str> {
    if !is_tool(manifest) {
        None
    } else if manifest.roles.len() > 1 {
        Some("a drawing tool can't have another role")
    } else if tool_command(&manifest.id).is_none() {
        Some("its id is too long for a drawing tool")
    } else {
        None
    }
}

/// The tool plugins loaded in `host`, which doesn't keep their manifests.
pub(crate) fn loaded_tools(host: &Host) -> Vec<ToolPlugin> {
    host.installed(&Commands::default(), &Keymap::default(), &[])
        .tools
}

/// Whether a plugin with the id `id` runs, a drawing tool or any other kind.
pub(crate) fn is_loaded(host: &Host, id: &str) -> bool {
    host.manifest(id).is_some() || loaded_tools(host).iter().any(|tool| tool.plugin == id)
}

/// The folder beside the executable at `exe` that holds the bundled plugins.
pub(crate) fn folder_beside(exe: &Path) -> PathBuf {
    exe.with_file_name("plugins")
}

/// The folder beside the executable at `exe` that holds the bundled themes.
pub(crate) fn themes_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(THEMES_FOLDER)
}

/// What [`load`] did.
#[derive(Debug, Default)]
pub(crate) struct Loaded {
    /// The ids of the plugins it loaded, in the order it loaded them.
    pub(crate) ids: Vec<String>,
    /// The settings schema of each series plugin it loaded, by id, which a new series of the
    /// plugin starts from: the host keeps the schemas of node plugins only.
    pub(crate) series: Vec<(String, SettingsSchema)>,
    /// Why each module it skipped didn't load, or why the folder couldn't be listed.
    pub(crate) problems: Vec<LoadProblem>,
}

#[derive(Debug)]
pub(crate) struct LoadProblem {
    pub(crate) summary: String,
    pub(crate) detail: String,
}

impl Loaded {
    pub(crate) fn problem(&mut self, summary: String, detail: String) {
        self.problems.push(LoadProblem { summary, detail });
    }

    pub(crate) fn add(&mut self, plugin: LoadedPlugin) {
        match plugin {
            LoadedPlugin::Other(id) => self.ids.push(id),
            LoadedPlugin::Series(id, schema) => {
                self.ids.push(id.clone());
                self.series.push((id, schema));
            }
        }
    }

    /// The settings schema of the series plugin `id`, if it loaded.
    pub(crate) fn series_schema(&self, id: &str) -> Option<&SettingsSchema> {
        self.series
            .iter()
            .find(|(loaded, _)| loaded == id)
            .map(|(_, schema)| schema)
    }

    /// The required plugins of `table` that didn't load.
    pub(crate) fn missing<'a>(&self, table: &'a [Bundled]) -> Vec<&'a str> {
        table
            .iter()
            .filter(|plugin| plugin.required && !self.ids.iter().any(|id| id == plugin.id))
            .map(|plugin| plugin.id)
            .collect()
    }
}

/// A plugin [`load_one`] loaded.
pub(crate) enum LoadedPlugin {
    /// A series plugin, by its id, with its settings schema.
    Series(String, SettingsSchema),
    /// Any other plugin, by its id.
    Other(String),
}

/// Loads each module in `folder` whose plugin is in `table` into `host`, with the permissions
/// [`granted`] gives it. A module that can't be read or loaded, or isn't in the table, is
/// skipped, and the problem is noted, so one bad file doesn't stop the app. One `host` says the
/// user removed is left out ([`removal::load`](crate::removal::load)).
pub(crate) fn load(host: &mut Host, folder: &Path, table: &[Bundled]) -> Loaded {
    let mut loaded = Loaded::default();
    let modules = match modules(folder) {
        Ok(modules) => modules,
        Err(error) => {
            loaded.problem(
                "Couldn't list bundled plugins".into(),
                format!(
                    "couldn't list the bundled plugins in {}: {error}",
                    folder.display()
                ),
            );
            return loaded;
        }
    };
    for path in modules {
        if is_removed(host, &path) {
            continue;
        }
        match load_one(host, &path, table) {
            Ok(plugin) => loaded.add(plugin),
            Err(problem) => loaded.problem(
                format!(
                    "Couldn't load {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
                format!("skipped {}: {problem}", path.display()),
            ),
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

/// Whether the module at `path` is of a plugin `host` unloaded for the user.
fn is_removed(host: &Host, path: &Path) -> bool {
    !host.removed_plugins().is_empty()
        && fs::read(path)
            .ok()
            .and_then(|wasm| read_manifest(&wasm).ok())
            .is_some_and(|manifest| host.removed_plugins().contains_key(&manifest.id))
}

/// Loads the module at `path` if `table` lists its plugin, and returns what it loaded.
pub(crate) fn load_one(
    host: &mut Host,
    path: &Path,
    table: &[Bundled],
) -> Result<LoadedPlugin, String> {
    let wasm = fs::read(path).map_err(|error| error.to_string())?;
    let manifest = read_manifest(&wasm).map_err(|error| error.to_string())?;
    let bundled = table
        .iter()
        .find(|plugin| plugin.id == manifest.id)
        .ok_or_else(|| format!("`{}` isn't a plugin the app bundles", manifest.id))?;
    if manifest.roles.contains(&Role::Series) {
        let schema = read_settings_schema(&wasm)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("`{}` declares no settings", manifest.id))?;
        let id = host
            .load_series_plugin(&wasm)
            .map_err(|error| error.to_string())?;
        return Ok(LoadedPlugin::Series(id, schema));
    }
    if is_tool(&manifest) {
        return host
            .load_tool_plugin(&wasm)
            .map(LoadedPlugin::Other)
            .map_err(|error| error.to_string());
    }
    let approved = granted(&manifest.permissions, &bundled.grants);
    let id = host
        .load_plugin(&wasm, &approved)
        .map_err(|error| error.to_string())?;
    Ok(LoadedPlugin::Other(id))
}

#[cfg(test)]
mod tests;
