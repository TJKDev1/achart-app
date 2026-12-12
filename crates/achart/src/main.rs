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
//! and `workspaces/default`, the one workspace until the app can open others (#20).

use std::env;
use std::error::Error;
use std::path::Path;
use std::time::Duration;

use achart_core::NodeId;
use achart_desktop::{
    APPEARANCE, ChartView, DesktopError, FileStorage, Host, PLUGINS_FOLDER, Plot, Preferences,
    WindowIcon, WindowOptions, Windows, palette, run_windows,
};
use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Length, Paint, Stroke};
use achart_host::settings_schema::StaticSettingsSchema;

use crate::app::{AChart, Failures, Saver, TITLE};
use crate::data_folder::{System, data_folder};

mod app;
mod bundled;
mod data_folder;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
mod workspace;

/// The graph's random numbers, which the sample source draws its prices from. Any seed works.
const SEED: u64 = 7;
/// How many bytes each plugin may keep in its store: 1 MiB.
const STORE_QUOTA: usize = 1 << 20;
/// How long from one step to the next. The sample source adds at most one bar a minute.
const STEP_EVERY: Duration = Duration::from_millis(250);
/// The app's own settings: the engine's light or dark theme, until AChart's themes (#7).
const SETTINGS: StaticSettingsSchema = StaticSettingsSchema {
    groups: &[APPEARANCE],
};

fn main() -> Result<(), Box<dyn Error>> {
    let data = data_folder(System::current(), |name| env::var_os(name))
        .ok_or("can't find the data folder: the variable that names it is unset")?;
    let folder = data.join("workspaces").join("default");
    let preferences = open_preferences(&data.join("preferences.toml"));

    let mut host = Host::new(
        SEED,
        FileStorage::new(folder.join(PLUGINS_FOLDER), STORE_QUOTA),
    )?;
    load_plugins(&mut host, &bundled::folder_beside(&env::current_exe()?))?;
    let started = workspace::open(&mut host, &preferences, &folder)?;
    if let Some(damaged) = &started.set_aside {
        report(&format!(
            "couldn't open the workspace ({}); moved its file to {} and started a new one",
            damaged.error,
            damaged.to.display()
        ));
    }

    let mut windows = Windows::new(host.bus());
    let plots = vec![close_of(started.source)];
    // Every chart shows the sample source's closes until the chart has a symbol (#1).
    windows.restore(&started.windows, |_, _, _| ChartView::new(plots.clone()))?;
    if windows.keys().is_empty() {
        windows.open(ChartView::new(plots), workspace::new_chart());
    }
    let saver = if started.as_saved {
        Saver::new(folder, &host, started.windows)
    } else {
        Saver::unsaved(folder)
    };
    let theme = Theme::new(palette(&preferences.app(&SETTINGS.to_schema())));
    let options = WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme: theme.clone(),
        icon: Some(window_icon()?),
    };
    let app = AChart {
        source: started.source,
        windows,
        theme,
        saver,
        close_save_failed: false,
        failures: Failures::default(),
    };
    run_windows(host, app, options)?;
    Ok(())
}

/// The brand mark in white on a teal tile, 64 by 64 pixels of RGBA, which
/// `scripts/rasterise-icon.py` draws from `assets/brand/mark.svg`. `WindowOptions` takes one
/// size, which the system scales, so the 32-pixel icon drawn from `mark-24.svg` waits until it
/// takes several.
const ICON: &[u8] = include_bytes!("../../../assets/brand/icon-64.rgba");
/// The width and height of [`ICON`], in pixels.
const ICON_SIZE: u32 = 64;

/// The icon of every window: the brand mark.
///
/// # Errors
///
/// If [`ICON`] isn't [`ICON_SIZE`] pixels square, or the system can't make an icon of it.
fn window_icon() -> Result<WindowIcon, DesktopError> {
    WindowIcon::from_rgba(ICON.to_vec(), ICON_SIZE, ICON_SIZE)
}

/// Loads the bundled plugins in `folder`, and reports each module it skipped.
///
/// # Errors
///
/// If a plugin the app needs didn't load.
fn load_plugins(host: &mut Host, folder: &Path) -> Result<(), String> {
    let table = bundled::table();
    let loaded = bundled::load(host, folder, &table);
    for problem in &loaded.problems {
        report(problem);
    }
    let missing = loaded.missing(&table);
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
