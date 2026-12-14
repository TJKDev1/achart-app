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
    /// The keys of the windows whose layouts the repair changed: those that took a chart no
    /// window showed ([`show_unshown`]).
    pub(crate) relaid: BTreeSet<u64>,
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
/// It leaves a repair open on the graph, with the sample source in it if it added one, for the
/// rest of the start's fixes. [`end_repair`] ends it. A graph edited before the open refuses a
/// repair; that is reported, and the fixes go in the undo history.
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
            Err(error) => set_aside_to = Some(set_aside_damaged(&file, error)?),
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
        set_aside: set_aside_to,
        as_saved,
        relaid,
    })
}

/// Ends the repair [`open`] started, dropping the saved steps that no longer apply: those the
/// graph finds clash with the repair, and those that lay out a window of `relaid`, whose layout
/// the repair changed. Reports how many steps it dropped. With no repair open it does nothing.
pub(crate) fn end_repair(host: &mut Host, relaid: &BTreeSet<u64>) -> Repaired {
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

/// The tag the app edits of `Windows` start with when they lay windows out, in the version this
/// engine writes (engine ADR 0066).
const LAYOUTS_TAG: &[u8] = b"achart-desktop.layouts.1";

/// Whether `step`, as the graph's history saves it, lays out one of `windows`: whether one of its
/// app edits is a layout edit of `Windows` that names one of them.
///
/// The engine keeps no public reader of those edits yet (TJKDev1/achartengine#473), so until it
/// has one this reads the format ADR 0066 gives: netstrings, `<length>:<bytes>,`, the first
/// [`LAYOUTS_TAG`] and then each window's key in decimal followed by its layout. An edit under
/// another tag, or one that doesn't read, is one `Windows::walked` skips too, so it can't apply
/// a stale layout.
pub(crate) fn lays_out(step: &[SavedEdit], windows: &BTreeSet<u64>) -> bool {
    step.iter().any(|edit| {
        let SavedEdit::App(app) = edit else {
            return false;
        };
        [&app.apply, &app.take_back]
            .into_iter()
            .filter_map(|bytes| layout_keys(bytes))
            .flatten()
            .any(|key| windows.contains(&key))
    })
}

/// The keys of the windows a layout edit of `Windows` names, or `None` if `bytes` aren't one in
/// the version of [`LAYOUTS_TAG`] or don't read.
fn layout_keys(bytes: &[u8]) -> Option<Vec<u64>> {
    let mut rest = bytes;
    if netstring(&mut rest)? != LAYOUTS_TAG {
        return None;
    }
    let mut keys = Vec::new();
    while !rest.is_empty() {
        let key = std::str::from_utf8(netstring(&mut rest)?).ok()?;
        keys.push(key.parse().ok()?);
        // The window's layout, which only says the key names a window.
        netstring(&mut rest)?;
    }
    Some(keys)
}

/// The netstring at the start of `rest`, which then starts after it, or `None` if there isn't
/// one.
fn netstring<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let colon = rest.iter().position(|&byte| byte == b':')?;
    let length: usize = std::str::from_utf8(rest.get(..colon)?).ok()?.parse().ok()?;
    let start = colon.checked_add(1)?;
    let end = start.checked_add(length)?;
    let bytes = rest.get(start..end)?;
    if rest.get(end) != Some(&b',') {
        return None;
    }
    *rest = rest.get(end.checked_add(1)?..)?;
    Some(bytes)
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
) -> BTreeSet<u64> {
    let mut relaid = BTreeSet::new();
    for &chart in charts {
        let Some(state) = graph.chart(chart) else {
            continue;
        };
        let key = state.window.0;
        let Some(window) = windows.iter_mut().find(|window| window.key == key) else {
            let layout = ChartLayout::single(chart, new_chart());
            windows.push(SavedWindow::new(key, Some(layout), Vec::new()));
            relaid.insert(key);
            continue;
        };
        let Some(layout) = &mut window.layout else {
            window.layout = Some(ChartLayout::single(chart, new_chart()));
            relaid.insert(key);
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
                relaid.insert(key);
            }
            Err(error) => report(&format!("couldn't show {chart}: {error}")),
        }
    }
    windows.sort_by_key(|window| window.key);
    relaid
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
