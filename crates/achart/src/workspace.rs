//! Opening the workspace the app starts with, and building the graph a new one needs.
//!
//! What the app fixes in the graph it opens goes in a repair (engine ADR 0045), outside the undo
//! history, so the user's first undo takes back the latest step the workspace saved. [`open`]
//! starts the repair and [`end_repair`] ends it, once the windows are open.

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_core::{ChartId, Graph, NodeId, Repaired, SavedEdit};
use achart_desktop::{
    Host, PLUGINS_FOLDER, Preferences, SavedWindow, WORKSPACE_FILE, WindowKey, WorkspaceError,
    layout_edit_windows,
};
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
    /// The `workspace.json` that didn't open, if there was one, and what [`open`] did with it.
    pub(crate) unopened: Option<Unopened>,
    /// Whether the graph is the one `workspace.json` holds, with nothing added since.
    pub(crate) as_saved: bool,
    /// The keys of the windows whose layouts the repair changed: those that took a chart no
    /// window showed ([`show_unshown`]).
    pub(crate) relaid: BTreeSet<WindowKey>,
}

/// A `workspace.json` that [`open`] couldn't open, and what it did with its folder.
#[derive(Debug)]
pub(crate) enum Unopened {
    /// The file is damaged, so the folder was moved to `to` with the plugins' stores in it, and
    /// a new workspace starts in its place.
    SetAside {
        /// Where the folder went.
        to: PathBuf,
        /// Why the file couldn't be opened.
        error: WorkspaceError,
    },
    /// The file may be one a newer app wrote, so the folder is left as it was, and the app saves
    /// nothing this run: a save would replace the file with one holding only what this app
    /// reads, and the stores with the new workspace's (engine ADR 0055).
    LeftAlone(WorkspaceError),
}

impl Started {
    /// Whether the app may save the workspace into its folder this run.
    pub(crate) fn saves(&self) -> bool {
        !matches!(self.unopened, Some(Unopened::LeftAlone(_)))
    }
}

/// Where the host keeps the plugins' stores until [`open`] opens the workspace in `folder`.
///
/// With no `workspace.json`, a new workspace starts in the folder, so it is the folder's
/// `plugins`. Stores already there, such as those a save wrote before a crash stopped it ahead of
/// `workspace.json`, are kept and used, where a save from elsewhere would delete them (engine
/// ADR 0055). With a `workspace.json` the app may not write in the folder until it opens, so
/// it is `unsaved`. Opening the workspace switches the stores to its folder, and so does the save
/// that `main` makes as soon as a new workspace replaces a damaged one, which copies them there.
pub(crate) fn stores_before_open(folder: &Path, unsaved: &Path) -> PathBuf {
    if folder.join(WORKSPACE_FILE).is_file() {
        unsaved.to_path_buf()
    } else {
        folder.join(PLUGINS_FOLDER)
    }
}

/// Opens the workspace in `folder` if it was saved before, and returns the sample source's node
/// and the windows to restore.
///
/// A new workspace gets a sample source with the settings in `preferences`, and so does one
/// that has none. If `workspace.json` doesn't open, a new workspace starts, and the folder is
/// either moved aside whole, stores and all, if [`is_damaged`] says so (see [`set_aside`]), or
/// left as it was. Either way a damaged or newer file doesn't stop every start, and no store of
/// the old workspace is lost.
///
/// The host has to keep its stores where [`stores_before_open`] says, so that a folder left alone
/// stays as it was while the new workspace runs, and stores in a folder without a
/// `workspace.json` are kept.
///
/// It leaves a repair open on the graph, with the sample source in it if it added one, for the
/// rest of the start's fixes. [`end_repair`] ends it. A graph edited before the open refuses a
/// repair; that is reported, and the fixes go in the undo history.
///
/// # Errors
///
/// If the folder of a damaged `workspace.json` can't be moved aside, or the sample source can't
/// be added.
pub(crate) fn open(
    host: &mut Host,
    preferences: &Preferences,
    folder: &Path,
) -> Result<Started, Box<dyn Error>> {
    let file = folder.join(WORKSPACE_FILE);
    let mut windows = Vec::new();
    let mut unopened = None;
    let mut relaid = BTreeSet::new();
    if file.is_file() {
        match host.open_workspace(folder) {
            Ok(opened) => {
                for unbuilt in &opened.unbuilt {
                    report(&format!(
                        "left out a node the plugins can't build: {unbuilt:?}"
                    ));
                }
                windows = opened.windows;
                relaid = show_unshown(host.graph(), &mut windows, &opened.unshown);
            }
            Err(error) if is_damaged(&error) => {
                unopened = Some(set_aside_damaged(folder, error)?);
            }
            Err(error) => unopened = Some(Unopened::LeftAlone(error)),
        }
    }
    // Before any edit, which would close the graph to repairs. If the graph refuses one, its
    // fixes go in the history instead, where an undo can take them back, but the app starts.
    if let Err(error) = host.graph_mut().begin_repair() {
        report(&format!(
            "the start's fixes go in the undo history, since the graph can't repair: {error}"
        ));
    }
    let saved_source = sample_node(host);
    let as_saved = file.is_file() && saved_source.is_some() && relaid.is_empty();
    let source = match saved_source {
        Some(node) => node,
        None => add_sample(host, preferences)?,
    };
    Ok(Started {
        source,
        windows,
        unopened,
        as_saved,
        relaid,
    })
}

/// Ends the repair [`open`] started, dropping the saved steps that no longer apply: those the
/// graph finds clash with the repair, and those that lay out a window of `relaid`, whose layout
/// the repair changed. Reports how many steps it dropped. With no repair open it does nothing.
pub(crate) fn end_repair(host: &mut Host, relaid: &BTreeSet<WindowKey>) -> Repaired {
    let repaired = host
        .graph_mut()
        .end_repair_with(|step| lays_out(step, relaid));
    if let Some(message) = dropped_message(repaired) {
        report(&message);
    }
    repaired
}

/// What to tell the user if `repaired` dropped saved steps: how many.
pub(crate) fn dropped_message(repaired: Repaired) -> Option<String> {
    let dropped = repaired.undo_dropped + repaired.redo_dropped;
    let steps = match dropped {
        0 => return None,
        1 => "step",
        _ => "steps",
    };
    Some(format!(
        "dropped {dropped} saved undo {steps} that no longer apply to the workspace as opened"
    ))
}

/// Whether `step`, as the graph's history saves it, lays out one of `windows`: whether one of its
/// app edits is a layout edit of `Windows` that names one of them. An edit under another tag, or
/// one that doesn't read, is one `Windows::walked` skips too, so it can't apply a stale layout.
pub(crate) fn lays_out(step: &[SavedEdit], windows: &BTreeSet<WindowKey>) -> bool {
    step.iter().any(|edit| {
        let SavedEdit::App(app) = edit else {
            return false;
        };
        [&app.apply, &app.take_back]
            .into_iter()
            .filter_map(|bytes| layout_edit_windows(bytes))
            .flatten()
            .any(|key| windows.contains(&key))
    })
}

/// Whether `error`, from opening a workspace, says its `workspace.json` is damaged: it isn't
/// text, or its graph doesn't load though this engine reads its format version.
///
/// A file whose format version this engine doesn't read may come from a newer app, so it doesn't
/// count. The engine reports it with the same error as a file that isn't JSON
/// (TJKDev1/achartengine#479), so that doesn't count either, and neither does a file the app
/// wasn't allowed to read.
pub(crate) fn is_damaged(error: &WorkspaceError) -> bool {
    match error {
        WorkspaceError::Io { error, .. } => error.kind() == io::ErrorKind::InvalidData,
        WorkspaceError::Load(_) => true,
        WorkspaceError::Read(_) | WorkspaceError::Windows(_) => false,
    }
}

/// Moves `path`, a file or a folder, to the first free name of `<name>.damaged`,
/// `<name>.damaged.1`, `<name>.damaged.2` and so on, so an older damaged one is never
/// overwritten. Returns where it went.
///
/// # Errors
///
/// If it can't be renamed.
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
/// every bar. Returns the keys of the windows it put one in. A chart that doesn't fit its
/// window's layout, such as one that would be too deep, stays unshown and is reported.
///
/// A workspace saved before its windows' charts were the graph's can have them: the conversion
/// pairs the graph's charts with a window's where it can (engine ADR 0066). Showing them keeps
/// the user's charts and sources, where closing them would lose them.
pub(crate) fn show_unshown(
    graph: &Graph,
    windows: &mut Vec<SavedWindow>,
    charts: &[ChartId],
) -> BTreeSet<WindowKey> {
    let mut relaid = BTreeSet::new();
    for &chart in charts {
        let Some(state) = graph.chart(chart) else {
            continue;
        };
        let key = state.window.0;
        let Some(window) = windows.iter_mut().find(|window| window.key == key) else {
            let layout = ChartLayout::single(chart, new_chart());
            windows.push(SavedWindow::new(key, Some(layout), Vec::new()));
            relaid.insert(WindowKey(key));
            continue;
        };
        let Some(layout) = &mut window.layout else {
            window.layout = Some(ChartLayout::single(chart, new_chart()));
            relaid.insert(WindowKey(key));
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
            Ok(()) => {
                relaid.insert(WindowKey(key));
            }
            Err(error) => report(&format!("couldn't show {chart}: {error}")),
        }
    }
    windows.sort_by_key(|window| window.key);
    relaid
}

/// Moves the `folder` of a damaged `workspace.json` aside after `error`.
fn set_aside_damaged(folder: &Path, error: WorkspaceError) -> Result<Unopened, Box<dyn Error>> {
    match set_aside(folder) {
        Ok(to) => Ok(Unopened::SetAside { to, error }),
        Err(rename) => Err(format!(
            "couldn't open the workspace in {} ({error}), and couldn't move it aside to start a \
             new one: {rename}",
            folder.display()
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
