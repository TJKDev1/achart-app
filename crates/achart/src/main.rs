//! AChart, a desktop charting app on AChartEngine's `achart-desktop`.
//!
//! On start the app loads the bundled plugins from the `plugins` folder beside the executable
//! ([`bundled`]) and opens the workspace in the user's data folder
//! ([`data_folder`](mod@data_folder)). The first time, the workspace is new, and the app adds a
//! node of the sample source with the settings in the user's preferences. The window shows the
//! source's closes on a chart, which the user pans with a drag and zooms with the wheel. Closing
//! the window saves the workspace.
//!
//! The data folder holds `preferences.toml`, the user's settings for the app and each plugin,
//! and `workspaces/default`, the one workspace until the app can open others (#20).

use std::env;
use std::error::Error;
use std::path::Path;
use std::time::Duration;

use achart_core::{NodeId, Timestamp};
use achart_desktop::{
    APPEARANCE, ChartView, FileStorage, Host, PLUGINS_FOLDER, Plot, Preferences, WORKSPACE_FILE,
    WindowOptions, Windows, palette, run_windows,
};
use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Length, Paint, Stroke};
use achart_host::settings_schema::StaticSettingsSchema;
use achart_view::{Chart, PaneLayout, Viewport};

use crate::app::{AChart, TITLE};
use crate::data_folder::{System, data_folder};

mod app;
mod bundled;
mod data_folder;

/// The id of the source the chart shows.
const SAMPLE_SOURCE: &str = "src.sample";
/// The graph's random numbers, which the sample source draws its prices from. Any seed works.
const SEED: u64 = 7;
/// How many bytes each plugin may keep in its store: 1 MiB.
const STORE_QUOTA: usize = 1 << 20;
/// How long from one step to the next. The sample source adds at most one bar a minute, and a
/// closed window waits for the next step to save.
const STEP_EVERY: Duration = Duration::from_millis(250);
/// The app's own settings: the engine's light or dark theme, until AChart's themes (#7).
const SETTINGS: StaticSettingsSchema = StaticSettingsSchema {
    groups: &[APPEARANCE],
};

fn main() -> Result<(), Box<dyn Error>> {
    let data = data_folder(System::current(), |name| env::var_os(name))
        .ok_or("can't find the data folder: the variable that names it is unset")?;
    let workspace = data.join("workspaces").join("default");
    let preferences = open_preferences(&data.join("preferences.toml"));

    let mut host = Host::new(
        SEED,
        FileStorage::new(workspace.join(PLUGINS_FOLDER), STORE_QUOTA),
    )?;
    bundled::load(&mut host, &bundled::folder_beside(&env::current_exe()?))?;
    let (source, chart) = open_workspace(&mut host, &preferences, &workspace)?;

    let mut windows = Windows::new(host.bus());
    windows.open(ChartView::new(vec![close_of(source)]), chart);
    let theme = Theme::new(palette(&preferences.app(&SETTINGS.to_schema())));
    let options = WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme: theme.clone(),
    };
    let app = AChart {
        source,
        windows,
        workspace,
        theme,
        closing: false,
    };
    run_windows(host, app, options)?;
    Ok(())
}

/// Opens the workspace in `folder` if it was saved before, and returns the sample source's node
/// and the chart to show. A new workspace gets a sample source with the settings in
/// `preferences`, and so does one that has none.
fn open_workspace(
    host: &mut Host,
    preferences: &Preferences,
    folder: &Path,
) -> Result<(NodeId, Chart), Box<dyn Error>> {
    let mut chart = None;
    if folder.join(WORKSPACE_FILE).is_file() {
        let opened = host.open_workspace(folder)?;
        for unbuilt in &opened.unbuilt {
            report(&format!(
                "left out a node the plugins can't build: {unbuilt:?}"
            ));
        }
        chart = opened
            .layout
            .and_then(|layout| layout.charts().first().map(|&(_, chart)| chart.clone()));
    }
    let source = match sample_node(host) {
        Some(node) => node,
        None => add_sample(host, preferences)?,
    };
    let chart = match chart {
        Some(chart) => chart,
        None => new_chart()?,
    };
    Ok((source, chart))
}

/// The first node of the sample source in the host's graph.
fn sample_node(host: &Host) -> Option<NodeId> {
    host.graph()
        .descriptions()
        .find(|(_, description)| description.kind == SAMPLE_SOURCE)
        .map(|(node, _)| node)
}

/// Adds a node of the sample source with the settings the preferences give it.
fn add_sample(host: &mut Host, preferences: &Preferences) -> Result<NodeId, Box<dyn Error>> {
    let schema = host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .map(|(_, schema)| schema.clone())
        .ok_or_else(|| format!("the bundled plugins have no {SAMPLE_SOURCE}"))?;
    let settings = preferences.plugin(SAMPLE_SOURCE, &schema);
    Ok(host.add_node(SAMPLE_SOURCE, settings.encode()?)?)
}

/// A chart with no symbol or link group yet.
fn new_chart() -> Result<Chart, Box<dyn Error>> {
    Ok(Chart {
        // The view shows every bar until the user moves it, so this range isn't drawn.
        viewport: Viewport::new(Timestamp(0), Timestamp(1))?,
        panes: PaneLayout::default(),
        link: None,
        symbol: None,
    })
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
