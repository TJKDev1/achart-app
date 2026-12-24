//! Opening the workspace the app starts with or switches to, and building the graph a new one
//! needs.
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
    FileStorage, Host, Opened, PLUGINS_FOLDER, SavedWindow, WORKSPACE_FILE, WindowKey, Windows,
    WorkspaceError, layout_edit_windows,
};
use achart_host::SettingsCodec;
use achart_view::{
    AxisMargins, Beside, Chart, ChartLayout, ChartRange, Direction, Latest, PaneLayout, Place,
    YAxis,
};

use crate::bundled::SAMPLE_SOURCE;
use crate::in_use::Access;
use crate::preferences;
use crate::recent::same_folder;
use crate::{SEED, STORE_QUOTA, report};

/// Where a workspace's folder is, which decides what the app may do with a `workspace.json`
/// that doesn't open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Location {
    /// In the data folder's `workspaces`, which holds nothing but workspaces: a damaged one's
    /// whole folder is moved aside ([`set_aside`]).
    Named,
    /// Anywhere else, such as a folder `--workspace` gave. It may hold the user's own files, and
    /// its `workspace.json` may be another tool's, so the app never moves, renames or deletes
    /// anything there: a `workspace.json` that doesn't open is refused ([`refusal`]).
    Elsewhere,
}

impl Location {
    /// Where `folder` is, with `workspaces` the data folder's folder of named workspaces.
    pub(crate) fn of(workspaces: &Path, folder: &Path) -> Self {
        if folder
            .parent()
            .is_some_and(|parent| same_folder(parent, workspaces))
        {
            Self::Named
        } else {
            Self::Elsewhere
        }
    }
}

/// The workspace the app runs, once [`open`] has opened or started it.
#[derive(Debug)]
pub(crate) struct Started {
    /// The node of the sample source, which charts with no source of their own show, or `None` if
    /// the user removed the sample.
    pub(crate) source: Option<NodeId>,
    /// The windows `workspace.json` holds, each with its charts' viewports, panes, link groups
    /// and symbols. Empty for a new workspace.
    pub(crate) windows: Vec<SavedWindow>,
    /// The `workspace.json` that didn't open, if there was one, and what [`open`] or [`switch`]
    /// did with it. A switch never leaves one alone: it fails instead.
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
    /// The file is damaged, so its folder was moved to `to` with the plugins' stores in it, and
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
    /// Another run of the app has the workspace open, so the app doesn't open it, starts a new
    /// workspace and saves nothing this run, as when it leaves one alone.
    Held,
}

impl Started {
    /// Whether the app may save the workspace into its folder this run.
    pub(crate) fn saves(&self) -> bool {
        !matches!(self.unopened, Some(Unopened::LeftAlone(_) | Unopened::Held))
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
/// A workspace another run has open ([`Access::Held`]) is never opened, so its stores are
/// `unsaved` too.
pub(crate) fn stores_before_open(folder: &Path, unsaved: &Path, access: Access) -> PathBuf {
    if access == Access::Held || folder.join(WORKSPACE_FILE).is_file() {
        unsaved.to_path_buf()
    } else {
        folder.join(PLUGINS_FOLDER)
    }
}

/// Opens the workspace in `folder` if it was saved before, and returns the sample source's node
/// and the windows to restore.
///
/// A new workspace gets a sample source with the settings in the host's preferences, and so
/// does one that has none. If the `workspace.json` of a [`Location::Named`] workspace doesn't open, a new
/// workspace starts, and the folder is either moved aside whole, stores and all, if
/// [`is_damaged`] says so (see [`set_aside`]), or left as it was. Either way a damaged or newer
/// file doesn't stop every start, and no store of the old workspace is lost. A workspace another
/// run has open ([`Access::Held`]) isn't opened at all: a new workspace starts, which the app
/// doesn't save ([`Unopened::Held`]).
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
/// If the `workspace.json` of a [`Location::Elsewhere`] folder doesn't open ([`refusal`]), the
/// folder of a damaged one can't be moved aside, or the sample source can't be added.
pub(crate) fn open(
    host: &mut Host,
    folder: &Path,
    access: Access,
    location: Location,
) -> Result<Started, Box<dyn Error>> {
    let mut opened = None;
    let mut unopened = None;
    if access == Access::Held {
        unopened = Some(Unopened::Held);
    } else if folder.join(WORKSPACE_FILE).is_file() {
        match host.open_workspace(folder) {
            Ok(workspace) => opened = Some(workspace),
            Err(error) if location == Location::Elsewhere => {
                return Err(refusal(folder, &error).into());
            }
            Err(error) if is_damaged(&error) => unopened = Some(set_aside_damaged(folder, error)?),
            Err(error) => unopened = Some(Unopened::LeftAlone(error)),
        }
    }
    repair(host, opened, unopened)
}

/// Opens the saved workspace in `folder` in place of the graph the host runs, as [`open`] does
/// at the start, with a repair left open for [`end_repair`].
///
/// A damaged `workspace.json` is set aside as [`open`] sets it aside, and a new workspace starts
/// in its place ([`write_empty`]). A file [`open`] would leave alone, such as one a newer app
/// wrote, is left alone too, but the switch fails instead, so the app stays in the workspace it
/// runs, which it can save, rather than run one it can't.
///
/// # Errors
///
/// If `folder` holds no `workspace.json`, it doesn't open and isn't damaged, it doesn't open and
/// is [`Location::Elsewhere`], or it's damaged and can't be moved aside or replaced. The host then runs the graph it ran before, with its
/// stores. Also if the sample source can't be added after the open, when the host already runs
/// the other graph ([`Unswitched::graph_kept`]).
pub(crate) fn switch(
    host: &mut Host,
    folder: &Path,
    location: Location,
) -> Result<Started, Unswitched> {
    let kept = |error: Box<dyn Error>| Unswitched {
        message: error.to_string(),
        graph_kept: true,
    };
    if !folder.join(WORKSPACE_FILE).is_file() {
        return Err(kept(
            format!("{} holds no workspace", folder.display()).into(),
        ));
    }
    let (opened, unopened) = match host.open_workspace(folder) {
        Ok(opened) => (opened, None),
        Err(error) if location == Location::Elsewhere => {
            return Err(kept(refusal(folder, &error).into()));
        }
        Err(error) if is_damaged(&error) => {
            let unopened = set_aside_damaged(folder, error).map_err(kept)?;
            write_empty(folder).map_err(kept)?;
            let opened = host
                .open_workspace(folder)
                .map_err(|error| kept(error.into()))?;
            (opened, Some(unopened))
        }
        Err(error) => {
            return Err(kept(
                format!(
                    "couldn't open the workspace in {} ({error}); left it as it is",
                    folder.display()
                )
                .into(),
            ));
        }
    };
    repair(host, Some(opened), unopened).map_err(|error| Unswitched {
        message: error.to_string(),
        graph_kept: false,
    })
}

/// Why [`switch`] failed.
#[derive(Debug)]
pub(crate) struct Unswitched {
    /// What went wrong, for the user.
    pub(crate) message: String,
    /// Whether the host still runs the graph it ran before, with its stores. If not, it runs
    /// the other workspace's, which failed after it opened.
    pub(crate) graph_kept: bool,
}

/// Writes a workspace with an empty graph and no windows in `folder`, which mustn't hold one,
/// for [`switch`] to open as a new workspace.
///
/// The host can open a saved workspace in place of its graph but can't start an empty one, so a
/// host of its own, with no plugins, saves it. Its stores are the folder's, which this leaves as
/// they are.
///
/// # Errors
///
/// If the host can't be made or the workspace can't be written.
pub(crate) fn write_empty(folder: &Path) -> Result<(), Box<dyn Error>> {
    let stores = || FileStorage::new(folder.join(PLUGINS_FOLDER), STORE_QUOTA);
    let mut empty = Host::new(SEED, stores(), stores())?;
    empty.save_workspace(folder, &[])?;
    Ok(())
}

/// Finishes opening the workspace: reports the nodes it left out, puts unshown charts in windows,
/// starts the repair and adds the sample source if it's missing and loaded. `opened` is `None`
/// for a new workspace, and `unopened` is the file that didn't open, if there was one.
///
/// # Errors
///
/// If the sample source can't be added.
fn repair(
    host: &mut Host,
    opened: Option<Opened>,
    unopened: Option<Unopened>,
) -> Result<Started, Box<dyn Error>> {
    let was_saved = opened
        .as_ref()
        .is_some_and(|opened| !opened.settings_changed());
    let mut windows = Vec::new();
    let mut relaid = BTreeSet::new();
    if let Some(opened) = opened {
        for node in &opened.seeded_layers {
            report(&format!(
                "kept the saved settings of {node:?} in its own layer"
            ));
        }
        for migration in &opened.migrated_layers {
            if let Some(message) = migration_message(&migration.target, migration.dropped.len()) {
                report(&message);
            }
        }
        for unbuilt in &opened.unbuilt {
            report(&format!(
                "left out a node the plugins can't build: {unbuilt:?}"
            ));
        }
        if let Some(folder) = &opened.missing_stores {
            report(&format!(
                "the plugins' saved data isn't at {}, so they start without it",
                folder.display()
            ));
        }
        windows = opened.windows;
        relaid = show_unshown(host.graph(), &mut windows, &opened.unshown);
    }
    // Before any edit, which would close the graph to repairs. If the graph refuses one, its
    // fixes go in the history instead, where an undo can take them back, but the app starts.
    if let Err(error) = host.graph_mut().begin_repair() {
        report(&format!(
            "the start's fixes go in the undo history, since the graph can't repair: {error}"
        ));
    }
    let saved_source = sample_node(host);
    let added = if saved_source.is_none() && host.manifest(SAMPLE_SOURCE).is_some() {
        Some(add_sample(host)?)
    } else {
        None
    };
    let as_saved = was_saved && added.is_none() && relaid.is_empty();
    let source = saved_source.or(added);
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
/// the repair changed. Returns the number of undo and redo steps dropped. With no repair open
/// it does nothing.
pub(crate) fn end_repair(host: &mut Host, relaid: &BTreeSet<WindowKey>) -> Repaired {
    host.graph_mut()
        .end_repair_with(|step| lays_out(step, relaid))
}

/// A settings upgrade is silent unless it reset saved values.
fn migration_message(target: impl std::fmt::Display, dropped: usize) -> Option<String> {
    let noun = match dropped {
        0 => return None,
        1 => "setting",
        _ => "settings",
    };
    Some(format!("reset {dropped} {noun} while upgrading {target}"))
}

/// What to tell the user if `repaired` dropped saved steps: how many.
pub(crate) fn dropped_message(repaired: Repaired) -> Option<String> {
    let dropped = repaired.undo_dropped + repaired.redo_dropped;
    let steps = match dropped {
        0 => return None,
        1 => "step",
        _ => "steps",
    };
    Some(format!("Repair removed {dropped} history {steps}"))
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
/// text, isn't valid workspace JSON, or its graph doesn't load though this engine reads its
/// format version.
///
/// A file whose format version is newer than this engine reads (`WorkspaceError::Newer`) stays
/// untouched so a save never overwrites it, and so does a file the app wasn't allowed to read.
pub(crate) fn is_damaged(error: &WorkspaceError) -> bool {
    match error {
        WorkspaceError::Io { error, .. } => error.kind() == io::ErrorKind::InvalidData,
        WorkspaceError::Read(_) | WorkspaceError::Load(_) => true,
        WorkspaceError::Newer { .. } | WorkspaceError::Windows(_) | WorkspaceError::Previewing => {
            false
        }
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
    let to = free_path(Path::new(&name));
    fs::rename(path, &to)?;
    Ok(to)
}

/// `path` if nothing is there, or else the first of `<path>.1`, `<path>.2` and so on that is
/// free, so an older damaged workspace is never overwritten.
fn free_path(path: &Path) -> PathBuf {
    let mut to = path.to_path_buf();
    let mut number = 0_u32;
    while fs::symlink_metadata(&to).is_ok() {
        number += 1;
        let mut numbered = path.as_os_str().to_owned();
        numbered.push(format!(".{number}"));
        to = PathBuf::from(numbered);
    }
    to
}

/// The first node of the sample source in the host's graph.
pub(crate) fn sample_node(host: &Host) -> Option<NodeId> {
    host.graph()
        .descriptions()
        .find(|(_, description)| description.kind == SAMPLE_SOURCE)
        .map(|(node, _)| node)
}

/// Adds a node of the sample source with its settings and your defaults from the host's
/// preferences.
///
/// # Errors
///
/// If the sample source isn't loaded, or its node doesn't start.
pub(crate) fn add_sample(host: &mut Host) -> Result<NodeId, Box<dyn Error>> {
    let schema = host
        .settings_schemas()
        .find(|&(id, _)| id == SAMPLE_SOURCE)
        .map(|(_, schema)| schema.clone())
        .ok_or_else(|| format!("the bundled plugins have no {SAMPLE_SOURCE}"))?;
    let preferences = preferences::of(host);
    let settings = preferences.plugin(SAMPLE_SOURCE, &schema);
    let yours = preferences.your_defaults(SAMPLE_SOURCE, &schema);
    Ok(host.add_node(SAMPLE_SOURCE, settings.encode()?, yours.as_your_defaults())?)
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

/// Whether the `workspace.json` in `folder`, if it has one, opens. Opens it on a host of its own
/// with no plugins, which reads the file and changes nothing.
///
/// # Errors
///
/// Why it doesn't open, as [`Host::open_workspace`] says.
pub(crate) fn probe(folder: &Path) -> Result<(), WorkspaceError> {
    if !folder.join(WORKSPACE_FILE).exists() {
        return Ok(());
    }
    let stores = || FileStorage::new(folder.join(PLUGINS_FOLDER), STORE_QUOTA);
    let mut probe = Host::new(SEED, stores(), stores()).map_err(|error| WorkspaceError::Io {
        path: folder.to_path_buf(),
        error: io::Error::other(error.to_string()),
    })?;
    probe.open_workspace(folder).map(drop)
}

/// Why the app refuses the [`Location::Elsewhere`] workspace in `folder`, whose `workspace.json`
/// didn't open with `error`: the file may be another tool's, so the folder is left as it is.
pub(crate) fn refusal(folder: &Path, error: &WorkspaceError) -> String {
    format!(
        "couldn't open the workspace in {} ({error}); it may be another program's file, so \
         AChart leaves the folder as it is",
        folder.display()
    )
}

/// Moves the folder of the damaged named workspace in `folder` aside after `error`, whole
/// ([`set_aside`]).
///
/// # Errors
///
/// If it can't be moved, in words for the user.
pub(crate) fn set_aside_damaged(
    folder: &Path,
    error: WorkspaceError,
) -> Result<Unopened, Box<dyn Error>> {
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

/// How wide a new chart draws each bar, in pixels: readable candles, about 140 of them in the
/// final design's window.
const BAR_WIDTH: f64 = 7.5;
/// How many bars' room a new chart leaves right of the newest one.
const BARS_OF_ROOM: f64 = 4.0;

/// What a new chart shows, and one whose symbol or timeframe changes while it's on fixed times:
/// its newest bars, which it follows (#116).
pub(crate) fn starting_range() -> ChartRange {
    // Both are finite and in range, so this never falls back.
    Latest::new(BAR_WIDTH, BARS_OF_ROOM).map_or(ChartRange::All, ChartRange::Latest)
}

/// The windows of `host`, whose charts open as [`new_chart`] makes them, also one the shell splits
/// off or opens in a new window.
pub(crate) fn new_windows(host: &Host) -> Windows {
    let mut windows = Windows::new(host.bus());
    windows.set_starting_range(starting_range());
    windows.set_new_chart_panes(new_chart().panes);
    windows.set_reserved_chords(crate::shell::reserved_chords());
    windows
}

/// The room a new chart keeps above and below its prices, as shares of the pane, so a high doesn't
/// touch the pane's edge and a low stays clear of the time axis.
const PRICE_MARGINS: AxisMargins = AxisMargins {
    top: 0.15,
    bottom: 0.07,
};

/// A chart on its newest bars, with one pane and no link group yet.
pub(crate) fn new_chart() -> Chart {
    let mut panes = PaneLayout::default();
    let price = panes.panes().first().and_then(|pane| pane.axes.first());
    if let Some(price) = price.copied() {
        // The axis is there and the margins are valid, so this is never refused.
        let _set = panes.set_axis(YAxis {
            margins: PRICE_MARGINS,
            ..price
        });
    }
    Chart {
        range: starting_range(),
        panes,
        link: None,
    }
}

#[cfg(test)]
mod tests;
