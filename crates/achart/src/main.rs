//! AChart, a desktop charting app on AChartEngine's `achart-desktop`.
//!
//! On start the app loads the bundled plugins from the `plugins` folder beside the executable
//! ([`bundled`]) and opens the workspace in the user's data folder
//! ([`data_folder`](mod@data_folder)). The first time, the workspace is new, and the app adds a
//! node of the sample source with the settings in the user's preferences. Each window shows the
//! source's closes on a chart, which the user pans with a drag and zooms with the wheel. The
//! workspace keeps the windows with each chart's range, and closing the last window saves it.
//!
//! The data folder holds `preferences.toml`, the user's settings for the app and each plugin,
//! `workspaces/default`, the one workspace until the app can open others (#20), and `plugins`,
//! the plugins the user installed ([`installed`]). `achart --install <plugin.wasm>` shows the
//! permission prompt for a plugin and installs it there if the user approves, and Control+Shift+X
//! opens the plugin manager ([`trust`]).

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use achart_chart::{ChartView, Plot};
use achart_core::NodeId;
use achart_desktop::{
    APPEARANCE, Appearance, DesktopError, FileStorage, Host, Keymap, PLUGINS_FOLDER, PluginFolder,
    Preferences, ThemeFiles, ThemeProblem, WindowError, WindowIcon, WindowOptions, Windows,
    run_windows,
};
use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme};
use achart_draw::{Dash, Length, Paint, Stroke};
use achart_host::settings_schema::{StaticSettingsSchema, ToSchema};

use crate::app::{AChart, Failures, Saver, TITLE, build_theme};
use crate::bundled::Bundled;
use crate::data_folder::{System, data_folder};
use crate::trust::Trust;
use crate::workspace::Started;

mod app;
mod bundled;
mod data_folder;
mod installed;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod trust;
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

    let mut host = new_host(&data, &folder)?;
    let table = bundled::table();
    let installs = installed::folder_in(&data);
    let beside = bundled::folder_beside(&env::current_exe()?);
    load_plugins(&mut host, &beside, &installs, &table)?;
    let started = workspace::open(&mut host, &preferences, &folder)?;
    if let Some(damaged) = &started.set_aside {
        report(&format!(
            "couldn't open the workspace ({}); moved its file to {} and started a new one",
            damaged.error,
            damaged.to.display()
        ));
    }

    let mut windows = open_windows(&host, &started)?;
    let (appearance, theme_files, theme, theme_problems) =
        open_theme(&preferences, &folder, &mut windows);
    let saver = if started.as_saved {
        Saver::new(folder, &host, started.windows)
    } else {
        Saver::unsaved(folder)
    };
    let mut trust = Trust::new(installs, table);
    if let Some(path) = install
        && let Err(error) = trust.start_install(&path)
    {
        report(&error);
    }
    let key_changes = preferences.keys().clone();
    let mut app = AChart {
        source: started.source,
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
        key_changes,
    };
    app.rebuild_keymap(&host);
    let options = WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme: app.theme.clone(),
        icon: Some(window_icon()?),
    };
    run_windows(host, app, options)?;
    Ok(())
}

/// A host whose nodes keep their stores in the workspace in `folder` and whose source catalogs
/// keep theirs in the data folder `data`, outside every workspace (engine ADR 0067).
fn new_host(data: &Path, folder: &Path) -> Result<Host, DesktopError> {
    Host::new(
        SEED,
        FileStorage::new(folder.join(PLUGINS_FOLDER), STORE_QUOTA),
        FileStorage::new(data.join(CATALOGS_FOLDER), STORE_QUOTA),
    )
}

/// The appearance `preferences` hold, where the theme files are, beside the preferences and in
/// the workspace in `folder`, the theme they give, which `windows` draw their own layers on, and
/// the theme files it left out, which [`build_theme`] reported.
fn open_theme(
    preferences: &Preferences,
    folder: &Path,
    windows: &mut Windows,
) -> (Appearance, ThemeFiles, Theme, Vec<ThemeProblem>) {
    let appearance = Appearance::from_settings(&preferences.app(&SETTINGS.to_schema()));
    let files = ThemeFiles::beside(preferences.path(), Some(folder));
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

/// The windows of the workspace `started`, or one window with a new chart if it saved none.
///
/// # Errors
///
/// If the saved windows break a rule of the engine's `check_windows`, which opening the
/// workspace already checked.
fn open_windows(host: &Host, started: &Started) -> Result<Windows, WindowError> {
    let mut windows = Windows::new(host.bus());
    let plots = vec![close_of(started.source)];
    // Every chart shows the sample source's closes until the chart has a symbol (#1).
    windows.restore(&started.windows, |_, _, _| ChartView::new(plots.clone()))?;
    if windows.keys().is_empty() {
        windows.open(ChartView::new(plots), workspace::new_chart());
    }
    Ok(windows)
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
/// `installs`, and reports each plugin it skipped.
///
/// # Errors
///
/// If a plugin the app needs didn't load.
fn load_plugins(
    host: &mut Host,
    folder: &Path,
    installs: &PluginFolder,
    table: &[Bundled],
) -> Result<(), String> {
    let loaded = bundled::load(host, folder, table);
    let installed = installed::load(host, installs, table);
    for problem in loaded.problems.iter().chain(&installed.problems) {
        report(problem);
    }
    let missing = loaded.missing(table);
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "the app needs {} from {}. Build the plugins with scripts/build-plugins.sh",
        missing.join(", "),
        folder.display()
    ))
}

/// The line of `source`'s closes, in the theme's line colour and width.
fn close_of(source: NodeId) -> Plot {
    Plot {
        port: source.output(0),
        column: "close".into(),
        stroke: Stroke {
            color: Paint::Token(ColorToken::Line),
            width: Length::Token(LengthToken::LineWidth),
            dash: Dash::SOLID,
        },
    }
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

/// Tells the user about a problem the app carries on after.
#[expect(
    clippy::print_stderr,
    reason = "the app has no status bar or log screen yet, so the terminal is where it reports"
)]
pub(crate) fn report(message: &str) {
    eprintln!("achart: {message}");
}
