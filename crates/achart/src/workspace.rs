//! Opening the workspace the app starts with, and building the graph a new one needs.

use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_core::{ChartId, Graph, NodeId};
use achart_desktop::{Host, Preferences, SavedWindow, WORKSPACE_FILE, WorkspaceError};
use achart_host::SettingsCodec;
use achart_view::{Beside, Chart, ChartLayout, Direction, PaneLayout, Place};

use crate::bundled::SAMPLE_SOURCE;
use crate::report;

/// The workspace the app runs, once [`open`] has opened or started it.
#[derive(Debug)]
pub(crate) struct Started {
    /// The node of the sample source the charts show.
    pub(crate) source: NodeId,
    /// The windows `workspace.json` holds, each with its charts' viewports, panes, link groups
    /// and symbols. Empty for a new workspace.
    pub(crate) windows: Vec<SavedWindow>,
    /// The `workspace.json` that couldn't be opened, if one was moved aside for a new one.
    pub(crate) set_aside: Option<SetAside>,
    /// Whether the graph is the one `workspace.json` holds, with nothing added since.
    pub(crate) as_saved: bool,
}

/// A damaged `workspace.json` that [`open`] moved aside.
#[derive(Debug)]
pub(crate) struct SetAside {
    /// Where it went.
    pub(crate) to: PathBuf,
    /// Why it couldn't be opened.
    pub(crate) error: WorkspaceError,
}

/// Opens the workspace in `folder` if it was saved before, and returns the sample source's node
/// and the windows to restore.
///
/// A new workspace gets a sample source with the settings in `preferences`, and so does one
/// that has none. If `workspace.json` can't be read or loaded, it is moved aside (see
/// [`set_aside`]) and a new workspace starts, so a damaged file doesn't stop every start. The
/// plugins' stores in the folder stay where they are.
///
/// # Errors
///
/// If a damaged `workspace.json` can't be moved aside, or the sample source can't be added.
pub(crate) fn open(
    host: &mut Host,
    preferences: &Preferences,
    folder: &Path,
) -> Result<Started, Box<dyn Error>> {
    let file = folder.join(WORKSPACE_FILE);
    let mut windows = Vec::new();
    let mut set_aside_to = None;
    let mut all_shown = true;
    if file.is_file() {
        match host.open_workspace(folder) {
            Ok(opened) => {
                for unbuilt in &opened.unbuilt {
                    report(&format!(
                        "left out a node the plugins can't build: {unbuilt:?}"
                    ));
                }
                windows = opened.windows;
                all_shown = !show_unshown(host.graph(), &mut windows, &opened.unshown);
            }
            Err(error) => set_aside_to = Some(set_aside_damaged(&file, error)?),
        }
    }
    let saved_source = sample_node(host);
    let as_saved = file.is_file() && saved_source.is_some() && all_shown;
    let source = match saved_source {
        Some(node) => node,
        None => add_sample(host, preferences)?,
    };
    Ok(Started {
        source,
        windows,
        set_aside: set_aside_to,
        as_saved,
    })
}

/// Moves `path` to the first free name of `<name>.damaged`, `<name>.damaged.1`,
/// `<name>.damaged.2` and so on, so an older damaged file is never overwritten. Returns where
/// it went.
///
/// # Errors
///
/// If the file can't be renamed.
pub(crate) fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let mut name = path.as_os_str().to_owned();
    name.push(".damaged");
    let mut to = PathBuf::from(&name);
    let mut number = 0_u32;
    while to.exists() {
        number += 1;
        let mut numbered = name.clone();
        numbered.push(format!(".{number}"));
        to = PathBuf::from(numbered);
    }
    fs::rename(path, &to)?;
    Ok(to)
}

/// The first node of the sample source in the host's graph.
pub(crate) fn sample_node(host: &Host) -> Option<NodeId> {
    host.graph()
        .descriptions()
        .find(|(_, description)| description.kind == SAMPLE_SOURCE)
        .map(|(node, _)| node)
}

/// Adds a node of the sample source with the settings the preferences give it.
///
/// # Errors
///
/// If the sample source isn't loaded, or its node doesn't start.
pub(crate) fn add_sample(
    host: &mut Host,
    preferences: &Preferences,
) -> Result<NodeId, Box<dyn Error>> {
    let schema = host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .map(|(_, schema)| schema.clone())
        .ok_or_else(|| format!("the bundled plugins have no {SAMPLE_SOURCE}"))?;
    let settings = preferences.plugin(SAMPLE_SOURCE, &schema);
    Ok(host.add_node(SAMPLE_SOURCE, settings.encode()?)?)
}

/// Puts each of `charts`, the graph's charts no window shows, in the window of `windows` for
/// its graph window, after the window's last chart, or in a new window of its own, showing
/// every bar. Returns whether it put any. A chart that doesn't fit its window's layout, such as
/// one that would be too deep, stays unshown and is reported.
///
/// A workspace saved before its windows' charts were the graph's can have them: the conversion
/// pairs the graph's charts with a window's where it can (engine ADR 0066). Showing them keeps
/// the user's charts and sources, where closing them would lose them.
pub(crate) fn show_unshown(
    graph: &Graph,
    windows: &mut Vec<SavedWindow>,
    charts: &[ChartId],
) -> bool {
    let mut shown = false;
    for &chart in charts {
        let Some(state) = graph.chart(chart) else {
            continue;
        };
        let key = state.window.0;
        let Some(window) = windows.iter_mut().find(|window| window.key == key) else {
            let layout = ChartLayout::single(chart, new_chart());
            windows.push(SavedWindow::new(key, Some(layout), Vec::new()));
            shown = true;
            continue;
        };
        let Some(layout) = &mut window.layout else {
            window.layout = Some(ChartLayout::single(chart, new_chart()));
            shown = true;
            continue;
        };
        let Some(&(last, _)) = layout.charts().last() else {
            continue;
        };
        let beside = Beside {
            next_to: last,
            direction: Direction::LeftToRight,
            place: Place::After,
        };
        match layout.split(beside, chart, new_chart()) {
            Ok(()) => shown = true,
            Err(error) => report(&format!("couldn't show {chart}: {error}")),
        }
    }
    windows.sort_by_key(|window| window.key);
    shown
}

/// Moves the damaged `file` aside after `error`.
fn set_aside_damaged(file: &Path, error: WorkspaceError) -> Result<SetAside, Box<dyn Error>> {
    match set_aside(file) {
        Ok(to) => Ok(SetAside { to, error }),
        Err(rename) => Err(format!(
            "couldn't open {} ({error}), and couldn't move it aside to start a new workspace: \
             {rename}",
            file.display()
        )
        .into()),
    }
}

/// A chart that shows every bar, with one pane and no link group yet.
pub(crate) fn new_chart() -> Chart {
    Chart {
        viewport: None,
        panes: PaneLayout::default(),
        link: None,
    }
}

#[cfg(test)]
mod tests;
