//! AChart, a desktop charting app on AChartEngine's `achart-desktop`.
//!
//! On start the app loads the bundled plugins from the `plugins` folder beside the executable
//! ([`bundled`]) and opens the workspace in the user's data folder
//! ([`data_folder`](mod@data_folder)). The first time, the workspace is new, and the app adds a
//! node of the sample source with the settings in the user's preferences. Each window shows a
//! chart of the source's bars as candles, drawn by the bundled `chart.candles`, which the user
//! pans with a drag and zooms with the wheel. The workspace keeps the windows with each chart's
//! range and series, and closing the last window saves it.
//!
//! The data folder holds `preferences.toml`, the user's settings for the app and each plugin,
//! `workspaces/default`, the one workspace until the app can open others (#20), and `plugins`,
//! the plugins the user installed ([`installed`]). Until the workspace opens or first saves, the
//! plugins keep their stores in `unsaved/<process id>`, which the app deletes when it quits.
//! `achart --install <plugin.wasm>` shows the permission prompt for a plugin and installs it
//! there if the user approves. Ctrl+Shift+X
//! opens the plugin manager ([`trust`]), and Ctrl+Z and Ctrl+Shift+Z undo and redo the
//! workspace's edits. On macOS each of these holds Command in place of Ctrl.

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::time::Duration;

use achart_chart::{ChartView, DRAW_BUDGET_NANOS};
use achart_desktop::{
    APPEARANCE, Appearance, DesktopError, FileStorage, Host, Keymap, PluginFolder, Preferences,
    ThemeFiles, ThemeProblem, WindowIcon, WindowOptions, Windows, monotonic_clock, run_windows,
};
use achart_draw::theme::{Mode, Theme};
use achart_host::settings_schema::{StaticSettingsSchema, ToSchema};

use crate::app::{AChart, Failures, Saver, TITLE, build_theme};
use crate::bundled::{Bundled, CANDLES};
use crate::charts::Bars;
use crate::data_folder::{System, data_folder};
use crate::notice::Notices;
use crate::toast::Toasts;
use crate::trust::Trust;
use crate::workspace::{Started, Unopened};

mod app;
mod bundled;
mod charts;
mod data_folder;
mod installed;
mod notice;
mod picker;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod toast;
mod trust;
mod workspace;

/// The graph's random numbers, which the sample source draws its prices from. Any seed works.
const SEED: u64 = 7;
/// How many bytes each plugin may keep in its store: 1 MiB.
const STORE_QUOTA: usize = 1 << 20;
/// The folder in the data folder that holds each source catalog's store, outside every
/// workspace so a save never deletes it (engine ADR 0067).
const CATALOGS_FOLDER: &str = "catalogs";
/// The folder in the data folder that holds the plugins' stores of each run whose workspace
/// hasn't opened or saved yet, in a folder named after the process id.
const UNSAVED_FOLDER: &str = "unsaved";
/// How long from one step to the next. The sample source adds at most one bar a minute.
const STEP_EVERY: Duration = Duration::from_millis(250);
/// The app's own settings: the engine's theme, overlays and mode, until AChart's themes (#7).
const SETTINGS: StaticSettingsSchema = StaticSettingsSchema {
    groups: &[APPEARANCE],
};
/// The system's mode until a window reports it, and for good where the system never does (X11).
const SYSTEM_MODE_AT_START: Mode = Mode::Dark;

fn main() -> Result<(), Box<dyn Error>> {
    let install = install_arg(env::args_os().skip(1))?;
    let data = data_folder(System::current(), |name| env::var_os(name))
        .ok_or("can't find the data folder: the variable that names it is unset")?;
    let folder = data.join("workspaces").join("default");
    let preferences = open_preferences(&data.join("preferences.toml"));
    let unsaved = data.join(UNSAVED_FOLDER).join(process::id().to_string());

    let mut host = new_host(&data, &unsaved)?;
    let table = bundled::table();
    let installs = installed::folder_in(&data);
    let beside = bundled::folder_beside(&env::current_exe()?);
    let loaded = load_plugins(&mut host, &beside, &installs, &table)?;
    let candles = loaded
        .series_schema(CANDLES)
        .ok_or_else(|| format!("{CANDLES} has no settings schema"))?;
    let bars = Bars::new(candles, &preferences)?;
    // The host reports a series whose Draw takes over 2 ms in 60 frames running.
    host.series_mut()
        .set_clock(monotonic_clock(), DRAW_BUDGET_NANOS);
    let (started, mut windows, as_saved) = start(&mut host, &preferences, &folder, &bars)?;
    let workspace_themes = started.saves().then_some(folder.as_path());
    let (appearance, theme_files, theme, theme_problems) =
        open_theme(&preferences, workspace_themes, &mut windows);
    let notices = start_notices(&started, &windows);
    let saver = saver_for(started, as_saved, folder, &host);
    let mut trust = Trust::new(installs, table);
    if let Some(path) = install
        && let Err(error) = trust.start_install(&path)
    {
        report(&error);
    }
    let mut app = AChart {
        bars,
        windows,
        appearance,
        theme_files,
        system_mode: SYSTEM_MODE_AT_START,
        theme,
        theme_problems,
        saver,
        close_save_failed: false,
        failures: Failures::default(),
        trust,
        keymap: Keymap::default(),
        preferences,
        picker: None,
        notices,
        toasts: Toasts::default(),
    };
    app.rebuild_keymap(&host);
    let options = WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme: app.theme.clone(),
        icon: Some(window_icon()?),
    };
    let ran = run_windows(host, app, options);
    if let Err(error) = delete_unsaved(&unsaved) {
        report(&format!("couldn't delete {}: {error}", unsaved.display()));
    }
    ran?;
    Ok(())
}

/// The saver of the workspace `started` in `folder`, `None` if the app saves nothing this run.
/// `as_saved` says whether the host's graph and `started`'s windows are still what the folder
/// holds, so nothing needs saving until they change.
fn saver_for(started: Started, as_saved: bool, folder: PathBuf, host: &Host) -> Option<Saver> {
    if !started.saves() {
        return None;
    }
    if as_saved {
        return Some(Saver::new(folder, host, started.windows));
    }
    Some(Saver::unsaved(folder))
}

/// Deletes the stores the plugins kept in `unsaved` before the workspace opened or saved, if
/// they kept any. A save copied them into the workspace; the rest are what the user quit without
/// saving.
///
/// # Errors
///
/// If `unsaved` is there but can't be deleted.
fn delete_unsaved(unsaved: &Path) -> io::Result<()> {
    match fs::remove_dir_all(unsaved) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        deleted => deleted,
    }
}

/// A host whose nodes keep their stores in `unsaved` until a workspace opens or saves, and
/// whose source catalogs keep theirs in the data folder `data`, outside every workspace
/// (engine ADR 0067).
///
/// The stores start outside the workspace's folder, since the host is made before the app knows
/// whether it may write there ([`workspace::open`]).
fn new_host(data: &Path, unsaved: &Path) -> Result<Host, DesktopError> {
    Host::new(
        SEED,
        FileStorage::new(unsaved, STORE_QUOTA),
        FileStorage::new(data.join(CATALOGS_FOLDER), STORE_QUOTA),
    )
}

/// The appearance `preferences` hold, where the theme files are, beside the preferences and in
/// the workspace's `folder` if the app opened it, the theme they give, which `windows` draw their
/// own layers on, and the theme files it left out, which [`build_theme`] reported.
fn open_theme(
    preferences: &Preferences,
    folder: Option<&Path>,
    windows: &mut Windows,
) -> (Appearance, ThemeFiles, Theme, Vec<ThemeProblem>) {
    let appearance = Appearance::from_settings(&preferences.app(&SETTINGS.to_schema()));
    let files = ThemeFiles::beside(preferences.path(), folder);
    let mut problems = Vec::new();
    let theme = build_theme(
        &appearance,
        &files,
        SYSTEM_MODE_AT_START,
        windows,
        &mut problems,
    );
    (appearance, files, theme, problems)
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
    if let Some(message) = unopened_message(&started) {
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

/// What to tell the user in full if `started` has a workspace file that didn't open: why, and
/// where its folder went or that nothing will be saved.
fn unopened_message(started: &Started) -> Option<String> {
    match started.unopened.as_ref()? {
        Unopened::SetAside { to, error } => Some(format!(
            "couldn't open the workspace ({error}); moved it to {} and started a new one",
            to.display()
        )),
        Unopened::LeftAlone(error) => Some(format!(
            "couldn't open the workspace ({error}); left it as it is, and this run saves nothing"
        )),
    }
}

/// The notice the first of `windows` shows if `started` has a workspace file that didn't open,
/// in a few words: a passing one if the app set it aside, and one that stays if the app saves
/// nothing this run.
fn start_notices(started: &Started, windows: &Windows) -> Notices {
    let mut notices = Notices::default();
    let first = windows.keys().first().copied();
    if let (Some(unopened), Some(window)) = (&started.unopened, first) {
        match unopened {
            Unopened::SetAside { .. } => {
                notices.show_passing(window, "Damaged workspace set aside");
            }
            Unopened::LeftAlone(_) => {
                notices.show_until_quit(window, "Workspace not opened, not saving");
            }
        }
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
