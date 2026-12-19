//! AChart, a desktop charting app on AChartEngine's `achart-desktop`.
//!
//! On start the app loads the bundled plugins and themes from the `plugins` and `themes` folders
//! beside the executable ([`bundled`]), opens the workspace in the user's data folder
//! ([`data_folder`](mod@data_folder)) and starts the configured shell ([`shell`], defaulting to
//! `shell.default`'s Workstation layout). The first time, the workspace is new, and the app adds a
//! node of the sample source with the settings in the user's preferences. Each window shows a
//! chart of the source's bars as candles, drawn by the bundled `chart.candles`, which the user
//! pans with a drag and zooms with the wheel. The workspace keeps the windows with each chart's
//! range and series, and closing the last window saves it.
//!
//! The data folder holds `preferences.toml`, the user's settings for the app and each plugin,
//! `trust-mark.toml`, the user's trust mark shown on every host trust screen ([`trust_mark`]),
//! `workspaces/default`, the one workspace until the app can open others (#20), `plugins`, the
//! plugins the user installed ([`installed`]), and `unsaved`, the plugins' stores of runs whose
//! workspace hasn't opened or saved yet ([`unsaved`](mod@unsaved)).
//!
//! On first start (when `trust-mark.toml` doesn't exist yet), the app asks the user to pick and
//! confirm their trust mark before normal interaction or any `--install` prompt.
//! `achart --install <plugin.wasm>` shows the permission prompt for a plugin and installs it in
//! `plugins` if the user approves. Ctrl+Shift+X opens the plugin manager ([`trust`]), and Ctrl+Z
//! and Ctrl+Shift+Z undo and redo the workspace's edits. On macOS each of these holds Command in
//! place of Ctrl.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Duration;

use achart_chart::{ChartView, DRAW_BUDGET_NANOS};
use achart_desktop::{
    Appearance, BundledThemes, DesktopError, FileStorage, Host, Keymap, PluginFolder, Preferences,
    ThemeFiles, ThemeProblem, WindowIcon, WindowOptions, Windows, appearance_fields,
    monotonic_clock, run_windows,
};
use achart_draw::theme::{Mode, Theme};
use achart_host::settings_schema::{StaticField, StaticGroup, StaticSettingsSchema, ToSchema};

use crate::app::{AChart, Failures, Saver, TITLE, build_theme};
use crate::bundled::{Bundled, CANDLES, DEFAULT_THEME};
use crate::charts::Bars;
use crate::data_folder::{System, data_folder};
use crate::notice::Notices;
use crate::toast::Toasts;
use crate::trust::Trust;
use crate::unsaved::Unsaved;
use crate::workspace::{Started, Unopened};

mod app;
mod bundled;
mod charts;
mod data_folder;
mod installed;
mod notice;
mod picker;
mod settings_ui;
mod shell;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod toast;
mod trust;
mod trust_mark;
mod unsaved;
mod workspace;

/// The graph's random numbers, which the sample source draws its prices from. Any seed works.
const SEED: u64 = 7;
/// How many bytes each plugin may keep in its store: 1 MiB.
const STORE_QUOTA: usize = 1 << 20;
/// The folder in the data folder that holds each source catalog's store, outside every
/// workspace so a save never deletes it (engine ADR 0067).
const CATALOGS_FOLDER: &str = "catalogs";
/// How long from one step to the next. The sample source adds at most one bar a minute.
const STEP_EVERY: Duration = Duration::from_millis(250);
/// The app's own settings shown in its settings pages: appearance (defaulting to AChart's bundled
/// theme) and shell. Split into constants because `StaticGroup::inputs` borrows its fields. The
/// picker keeps its pins apart, in `picker::PICKER_STATE`.
const APPEARANCE_FIELDS: [StaticField; 3] = appearance_fields(DEFAULT_THEME);
const APPEARANCE_GROUP: StaticGroup = StaticGroup::inputs("Appearance", &APPEARANCE_FIELDS);
pub(crate) const SETTINGS: StaticSettingsSchema =
    StaticSettingsSchema::new(&[APPEARANCE_GROUP, shell::GROUP]);
/// The system's mode until a window reports it, and for good where the system never does (X11).
const SYSTEM_MODE_AT_START: Mode = Mode::Dark;

fn main() -> Result<(), Box<dyn Error>> {
    let install = install_arg(env::args_os().skip(1))?;
    let data = data_folder(System::current(), |name| env::var_os(name))
        .ok_or("can't find the data folder: the variable that names it is unset")?;
    let folder = data.join("workspaces").join("default");
    let preferences = open_preferences(&data.join("preferences.toml"));
    let (stores, unsaved) = stores_before_open(&data, &folder);
    let mut host = new_host(&data, &stores)?;
    let table = bundled::table();
    let installs = installed::folder_in(&data);
    let exe = env::current_exe()?;
    let loaded = load_plugins(&mut host, &bundled::folder_beside(&exe), &installs, &table)?;
    let candles = loaded
        .series_schema(CANDLES)
        .ok_or_else(|| format!("{CANDLES} has no settings schema"))?;
    let bars = Bars::new(candles, &preferences)?;
    // The host reports a series whose Draw takes over 2 ms in 60 frames running.
    host.series_mut()
        .set_clock(monotonic_clock(), DRAW_BUDGET_NANOS);
    let (started, mut windows, as_saved) = start(&mut host, &preferences, &folder, &bars)?;
    windows.set_reserved_chords(shell::reserved_chords());
    let opened_theme = open_theme(
        &preferences,
        &bundled::themes_beside(&exe),
        theme_folder(&started, &folder),
        &mut windows,
    );
    let trust = open_trust(&mut host, &data, installs, table, install.as_deref());
    let mut app = AChart {
        bars,
        notices: start_notices(&started, &windows),
        saver: saver_for(started, as_saved, folder, &mut host, &windows),
        windows,
        appearance: opened_theme.appearance,
        theme_files: opened_theme.theme_files,
        system_mode: SYSTEM_MODE_AT_START,
        theme: opened_theme.theme,
        theme_problems: opened_theme.problems,
        close_save_failed: false,
        failures: Failures::default(),
        trust,
        keymap: Keymap::default(),
        preferences,
        picker: None,
        settings: None,
        pref_undo: None,
        regranted: Vec::new(),
        toasts: Toasts::default(),
    };
    app.rebuild_keymap(&mut host);
    shell::start(&mut host, &app.preferences, &app.theme, &app.keymap);
    let options = WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme: app.theme.clone(),
        icon: Some(window_icon()?),
    };
    let ran = run_windows(host, app, options);
    if let Some(unsaved) = unsaved {
        release_unsaved(unsaved);
    }
    Ok(ran?)
}

/// Loads the saved trust mark into `host` and creates the trust state, opening first-start setup
/// when no valid trust mark exists yet (deferring any `--install` until setup confirms).
fn open_trust(
    host: &mut Host,
    data: &Path,
    installs: PluginFolder,
    table: Vec<Bundled>,
    install: Option<&Path>,
) -> Trust {
    let mark_path = trust_mark::path_in(data);
    let loaded = trust_mark::load(&mark_path).unwrap_or_else(|error| {
        report(&error);
        None
    });
    let mut trust = Trust::new(installs, table);
    let Some(mark) = loaded else {
        trust.open_setup(mark_path, install.map(Path::to_path_buf));
        return trust;
    };
    host.set_trust_mark(Some(mark));
    if let Some(path) = install
        && let Err(error) = trust.start_install(host, path)
    {
        report(&error);
    }
    trust
}

/// The saver of the workspace `started` in `folder`, `None` if the app saves nothing this run.
/// `as_saved` says whether the host's graph and `started`'s windows are still what the folder
/// holds, so nothing needs saving until they change.
///
/// A new workspace in place of a damaged one is saved at once with `windows`, which switches the
/// stores to its folder: until then they are in the unsaved stores, which a crash would lose. If
/// that save fails, it's reported and the first autosave tries again.
fn saver_for(
    started: Started,
    as_saved: bool,
    folder: PathBuf,
    host: &mut Host,
    windows: &Windows,
) -> Option<Saver> {
    match started.unopened {
        Some(Unopened::LeftAlone(_)) => None,
        Some(Unopened::SetAside { .. }) => {
            let mut saver = Saver::unsaved(folder);
            if let Err(error) = saver.save(host, windows) {
                report(&format!(
                    "couldn't save the new workspace in {}: {error}",
                    saver.folder.display()
                ));
            }
            Some(saver)
        }
        None if as_saved => Some(Saver::new(folder, host, started.windows)),
        None => Some(Saver::unsaved(folder)),
    }
}

/// Where the host keeps the plugins' stores until the workspace in `folder` opens
/// ([`workspace::stores_before_open`]), and this run's claim on its unsaved stores in the data
/// folder `data` if that's where. Reports what went wrong claiming them, and carries on.
fn stores_before_open(data: &Path, folder: &Path) -> (PathBuf, Option<Unsaved>) {
    let id = process::id();
    let unsaved = unsaved::folder_of(data, id);
    let stores = workspace::stores_before_open(folder, &unsaved);
    if stores != unsaved {
        return (stores, None);
    }
    let (unsaved, problems) = Unsaved::claim(data, id);
    for problem in problems {
        report(&problem);
    }
    (stores, Some(unsaved))
}

/// Deletes `unsaved`, reporting a failure: a save copied what it held into the workspace, and the
/// rest is what the user quit without saving.
fn release_unsaved(unsaved: Unsaved) {
    let folder = unsaved.folder().to_path_buf();
    if let Err(error) = unsaved.release() {
        report(&format!("couldn't delete {}: {error}", folder.display()));
    }
}

/// A host whose nodes keep their stores in `stores` until a workspace opens or saves
/// ([`workspace::stores_before_open`]), and whose source catalogs keep theirs in the data folder
/// `data`, outside every workspace (engine ADR 0067).
fn new_host(data: &Path, stores: &Path) -> Result<Host, DesktopError> {
    Host::new(
        SEED,
        FileStorage::new(stores, STORE_QUOTA),
        FileStorage::new(data.join(CATALOGS_FOLDER), STORE_QUOTA),
    )
}

/// The workspace folder whose theme file the app reads: `folder`, unless the app left the
/// workspace there alone, so the run isn't that workspace.
fn theme_folder<'a>(started: &Started, folder: &'a Path) -> Option<&'a Path> {
    started.saves().then_some(folder)
}

/// The theme stack opened at start-up, with the settings and files it came from.
struct OpenedTheme {
    appearance: Appearance,
    theme_files: ThemeFiles,
    theme: Theme,
    problems: Vec<ThemeProblem>,
}

/// Builds the theme the app starts with and applies its stack to `windows`. Bundled themes come
/// from `bundled_themes`, user themes and `theme.toml` from beside `preferences`, and the
/// workspace's `theme.toml` from `folder` if the app opened that workspace.
fn open_theme(
    preferences: &Preferences,
    bundled_themes: &Path,
    folder: Option<&Path>,
    windows: &mut Windows,
) -> OpenedTheme {
    let theme_files = ThemeFiles::beside(preferences.path(), folder)
        .with_bundled(BundledThemes::with_default(bundled_themes, DEFAULT_THEME));
    let appearance = theme_files.appearance(&preferences.app(&SETTINGS.to_schema()));
    let mut problems = Vec::new();
    let theme = build_theme(
        &appearance,
        &theme_files,
        SYSTEM_MODE_AT_START,
        windows,
        &mut problems,
    );
    OpenedTheme {
        appearance,
        theme_files,
        theme,
        problems,
    }
}

/// Opens the workspace in `folder` and its windows, each chart drawing its source's bars with
/// `bars`, and reports a file that didn't open. What the workspace lacks, the sample source,
/// the candles, the windows of charts no window showed and a new workspace's first window, is
/// made in one repair, outside the undo history: [`workspace::open`] starts it and
/// [`open_windows`] ends it. Returns what opened, the windows, and whether the graph is still the
/// one `workspace.json` holds.
///
/// # Errors
///
/// As [`workspace::open`] and [`open_windows`].
fn start(
    host: &mut Host,
    preferences: &Preferences,
    folder: &Path,
    bars: &Bars,
) -> Result<(Started, Windows, bool), Box<dyn Error>> {
    let started = workspace::open(host, preferences, folder)?;
    if let Some(message) = unopened_message(&started, folder) {
        report(&message);
    }
    let (windows, as_saved) = open_windows(host, &started, bars)?;
    Ok((started, windows, as_saved))
}

/// The windows of the workspace `started`, or one window with a new chart if it saved none,
/// each chart drawing its source's bars with `bars`. Returns them, and whether the graph is
/// still the one `workspace.json` holds: charts saved before they drew series get candles.
///
/// The new window and the candles go in the repair [`workspace::open`] started, which this ends
/// ([`workspace::end_repair`]), so an undo can't take them back: the user's first undo takes
/// back the latest step the workspace saved, and a new workspace starts with nothing to undo.
///
/// # Errors
///
/// If the saved windows break a rule of the engine's `check_windows` or don't fit the graph,
/// which opening the workspace already checked, or the graph refuses a chart or its candles.
fn open_windows(
    host: &mut Host,
    started: &Started,
    bars: &Bars,
) -> Result<(Windows, bool), String> {
    let mut windows = Windows::new(host.bus());
    let sample = started.source;
    windows
        .restore(host.graph(), &started.windows, |_, _, _| ChartView::new())
        .map_err(|error| error.to_string())?;
    let as_saved = if windows.keys().is_empty() {
        charts::open_window(host, &mut windows, bars, sample)?;
        false
    } else {
        let placed = charts::place_missing_bars(host, &mut windows, bars, sample)?;
        started.as_saved && placed == 0
    };
    // A workspace saved before charts took their source's symbol has charts with none. Naming
    // them in the repair drops the saved undo steps that touched them.
    let all: Vec<_> = host.graph().charts().map(|(chart, _)| chart).collect();
    let named = charts::name_charts(host, &all)?;
    let as_saved = as_saved && named == 0;
    workspace::end_repair(host, &started.relaid);
    Ok((windows, as_saved))
}

/// The brand mark in white on a teal tile, which `scripts/rasterise-icon.py` draws in each size
/// from the mark made for it (DESIGN-SYSTEM §6): each image's side in pixels and its RGBA, the
/// smallest first. On Windows the title bar shows the 16 at 100% scaling and the 24 at 125% and
/// 150%, and the taskbar the 32 at 100% and the 48 at 125% and 150%. At 200% they show the 32 and
/// the 64.
const ICONS: [(u32, &[u8]); 5] = [
    (16, include_bytes!("../../../assets/brand/icon-16.rgba")),
    (24, include_bytes!("../../../assets/brand/icon-24.rgba")),
    (32, include_bytes!("../../../assets/brand/icon-32.rgba")),
    (48, include_bytes!("../../../assets/brand/icon-48.rgba")),
    (64, include_bytes!("../../../assets/brand/icon-64.rgba")),
];

/// The icon of every window: the brand mark in each size of [`ICONS`].
///
/// # Errors
///
/// If an image of [`ICONS`] isn't its side squared times four bytes, or the system can't make an
/// icon of it.
fn window_icon() -> Result<WindowIcon, DesktopError> {
    let [(side, rgba), rest @ ..] = ICONS;
    rest.iter().try_fold(
        WindowIcon::from_rgba(rgba.to_vec(), side, side)?,
        |icon, &(side, rgba)| icon.with_rgba(rgba.to_vec(), side, side),
    )
}

/// The `.wasm` file to install, from the arguments the app started with: `--install <file>`,
/// or nothing.
///
/// # Errors
///
/// If `--install` has no file after it, or another argument is there.
fn install_arg(mut args: impl Iterator<Item = OsString>) -> Result<Option<PathBuf>, String> {
    const USAGE: &str = "usage: achart [--install <plugin.wasm>]";
    let Some(first) = args.next() else {
        return Ok(None);
    };
    if first != "--install" {
        return Err(format!("unknown argument {}; {USAGE}", first.display()));
    }
    let path = args.next().ok_or(USAGE)?;
    if let Some(extra) = args.next() {
        return Err(format!("unknown argument {}; {USAGE}", extra.display()));
    }
    Ok(Some(PathBuf::from(path)))
}

/// Loads the bundled plugins of `table` in `folder`, then the plugins the user installed in
/// `installs`, reports each plugin it skipped, and returns what the bundled load did.
///
/// # Errors
///
/// If a plugin the app needs didn't load.
fn load_plugins(
    host: &mut Host,
    folder: &Path,
    installs: &PluginFolder,
    table: &[Bundled],
) -> Result<bundled::Loaded, String> {
    let loaded = bundled::load(host, folder, table);
    let installed = installed::load(host, installs, table);
    for problem in loaded.problems.iter().chain(&installed.problems) {
        report(problem);
    }
    let missing = loaded.missing(table);
    if missing.is_empty() {
        return Ok(loaded);
    }
    Err(format!(
        "the app needs {} from {}. Build the plugins with scripts/build-plugins.sh",
        missing.join(", "),
        folder.display()
    ))
}

/// The preferences in the file at `path`. Until the app has a settings screen (#16), it
/// reports a damaged line or a file it can't read, and carries on without it.
fn open_preferences(path: &Path) -> Preferences {
    match Preferences::open(path) {
        Ok(preferences) => {
            for damaged in preferences.damaged_lines() {
                report(&format!(
                    "{} line {}: expected {}; the line is left out",
                    path.display(),
                    damaged.line,
                    damaged.expected
                ));
            }
            preferences
        }
        Err(error) => {
            report(&format!("{error}; carrying on without preferences"));
            Preferences::empty(path)
        }
    }
}

/// What to tell the user in full if `started` has a workspace in `folder` whose file didn't open:
/// why, and where the folder went, or that nothing will be saved and how to start a new workspace.
fn unopened_message(started: &Started, folder: &Path) -> Option<String> {
    let folder = folder.display();
    match started.unopened.as_ref()? {
        Unopened::SetAside { to, error } => Some(format!(
            "couldn't open the workspace in {folder} ({error}); moved it to {} and started a new \
             one",
            to.display()
        )),
        Unopened::LeftAlone(error) => Some(format!(
            "couldn't open the workspace in {folder} ({error}); left it as it is, and this run \
             saves nothing. To start a new workspace, quit, move or delete {folder}, and start \
             again"
        )),
    }
}

/// The notices if `started` has a workspace file that didn't open, in a few words: a passing one
/// in the first of `windows` if the app set it aside, and a standing one in every window if the
/// app saves nothing this run.
fn start_notices(started: &Started, windows: &Windows) -> Notices {
    let mut notices = Notices::default();
    match &started.unopened {
        None => {}
        Some(Unopened::SetAside { .. }) => {
            if let Some(&window) = windows.keys().first() {
                notices.show_passing(window, "Damaged workspace set aside");
            }
        }
        Some(Unopened::LeftAlone(_)) => notices.show_standing("Workspace not opened, not saving"),
    }
    notices
}

/// Tells the user about a problem the app carries on after.
#[expect(
    clippy::print_stderr,
    reason = "the app has no status bar or log screen yet, so the terminal is where it reports"
)]
pub(crate) fn report(message: &str) {
    eprintln!("achart: {message}");
}
