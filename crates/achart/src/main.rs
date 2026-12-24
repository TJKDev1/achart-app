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
//! The data folder holds:
//!
//! - `preferences.toml`, the user's settings for the app and each plugin;
//! - `trust-mark.toml`, the user's trust mark shown on every host trust screen ([`trust_mark`]);
//! - `workspaces`, the named workspaces ([`workspaces`](mod@workspaces)), of which the app opens
//!   the one it ran last unless `achart --workspace <folder>` names another folder;
//! - `recent-workspaces`, the workspaces it ran lately ([`recent`]);
//! - `plugins`, the plugins the user installed ([`installed`]);
//! - `unsaved`, the plugins' stores of runs whose workspace hasn't opened or saved yet
//!   ([`unsaved`](mod@unsaved)).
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
use std::fs;
use std::io;
use std::path::{self, Path, PathBuf};
use std::process;
use std::time::Duration;

use achart_chart::{ChartView, DRAW_BUDGET_NANOS};
use achart_desktop::{
    Appearance, BundledThemes, DesktopError, Dialogs, FileStorage, Host, Keymap, PLUGINS_FOLDER,
    PluginFolder, Preferences, THEME_FILE, ThemeFiles, ThemeProblem, WORKSPACE_FILE, WindowIcon,
    WindowKey, WindowOptions, Windows, appearance_fields, holds_only_stores, monotonic_clock,
    run_windows,
};
use achart_draw::theme::{Mode, Theme};
use achart_host::settings_schema::{StaticField, StaticGroup, StaticSettingsSchema, ToSchema};

use crate::app::{
    AChart, AppPalette, Failures, PickFor, Saver, TITLE, WatchlistState, build_theme,
};
use crate::bundled::{Bundled, CANDLES, DEFAULT_THEME, VOLUME};
use crate::charts::Bars;
use crate::data_folder::{System, data_folder};
use crate::in_use::{Access, InUse, Unclaimed};
use crate::notice::Notices;
use crate::recent::{RECENT_FILE, Recent};
use crate::settings_ui::appearance::AppChoices;
use crate::toast::Toasts;
use crate::trust::Trust;
use crate::unsaved::Unsaved;
use crate::workspace::{Location, Started, Unopened};

mod app;
mod broker;
mod bundled;
mod charts;
mod data_folder;
mod dialogs;
mod foot;
mod in_use;
mod indicators;
mod installed;
mod notice;
mod numbers;
mod panel;
mod picker;
mod preferences;
mod recent;
mod removal;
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
mod watchlist;
mod workspace;
mod workspaces;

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
const APPEARANCE_FIELDS: [StaticField; 3] = {
    let [theme, overlays, mode] = appearance_fields(DEFAULT_THEME);
    [
        theme.with_aliases(&["colour scheme", "color scheme"]),
        overlays.with_keywords(&["preset"]),
        StaticField {
            label: "Light or dark",
            ..mode.with_keywords(&["mode", "system", "colour scheme", "color scheme"])
        },
    ]
};
const APPEARANCE_GROUP: StaticGroup = StaticGroup::inputs("Appearance", &APPEARANCE_FIELDS);
pub(crate) const SETTINGS: StaticSettingsSchema =
    StaticSettingsSchema::new(&[APPEARANCE_GROUP, removal::GROUP, shell::GROUP]);
/// The system's mode until a window reports it, and for good where the system never does (X11).
const SYSTEM_MODE_AT_START: Mode = Mode::Dark;

fn main() -> Result<(), Box<dyn Error>> {
    let mut reports = Vec::new();
    let mut launch = match prepare(&mut reports) {
        Ok(launch) => launch,
        Err(error) => {
            let window = dialogs::failure_window(&reports, &error.to_string());
            if let Err(display) =
                window.and_then(|(host, app, options)| achart_desktop::run(host, app, options))
            {
                report(&display.to_string());
            }
            return Err(error);
        }
    };
    launch.app.start_shell(&mut launch.host);
    let options = window_options(launch.app.theme.clone());
    let ran = run_windows(launch.host, launch.app, options);
    clean_up(launch.unsaved, &launch.opening, &launch.data);
    Ok(ran?)
}

struct Launch {
    host: Host,
    app: AChart,
    unsaved: Option<Unsaved>,
    opening: Opening,
    data: PathBuf,
}

/// Where this system keeps the app's data ([`data_folder()`]).
///
/// # Errors
///
/// If the environment lacks the variable that names it.
fn this_systems_data_folder() -> Result<PathBuf, &'static str> {
    data_folder(System::current(), |name| env::var_os(name))
        .ok_or("can't find the data folder: the variable that names it is unset")
}

// After run_windows starts, the desktop event loop can't be started a second time.
fn prepare(reports: &mut Vec<String>) -> Result<Launch, Box<dyn Error>> {
    let Args { install, workspace } = args(env::args_os().skip(1))?;
    let data = this_systems_data_folder()?;
    let mut recent = open_recent(data.join(RECENT_FILE));
    let claimed = claim_workspace(&data, workspace, &recent, reports)?;
    let (mut opening, in_use) = claimed.opening(&data.join(workspaces::FOLDER));
    let (stores, unsaved) = stores_before_open(&data, &opening.folder, opening.access);
    let mut host = host_with_preferences(&data, &stores)?;
    let exe = env::current_exe()?;
    let trust = trust_beside(installed::folder_in(&data), &exe);
    let bars = load_plugins_and_bars(&mut host, &exe, trust.installs(), reports)?;
    let mut dialogs = Dialogs::new();
    let (started, mut windows, as_saved) = start(&mut host, &mut opening, &bars, &mut dialogs)?;
    dialogs::startup_reports(&mut dialogs, reports);
    let (themes, folder) = (bundled::themes_beside(&exe), &opening.folder);
    let folder = theme_folder(&started, folder);
    let opened_theme = open_theme(preferences::of(&host), &themes, folder, &mut windows);
    let notices = start_notices(&started);
    let saver = saver_for(started, as_saved, &opening, &mut host, &windows);
    add_recent(&mut recent, saver.as_ref());
    let app = AChart {
        desk: app::Desk::opened(host.graph(), &windows),
        bars,
        dialogs,
        notices,
        saver,
        windows,
        appearance: opened_theme.appearance,
        theme_files: opened_theme.theme_files,
        app_choices: AppChoices::default(),
        system_mode: SYSTEM_MODE_AT_START,
        theme: opened_theme.theme,
        theme_problems: opened_theme.problems,
        close_save_failed: false,
        failures: Failures::default(),
        trust: open_trust(&mut host, &data, trust, install.as_deref()),
        keymap: Keymap::default(),
        picker: None,
        linked: None,
        settings: None,
        palette: AppPalette::new(),
        latest_input: None,
        told: app::Told::default(),
        pref_undo: None,
        pick_for: PickFor::Chart,
        watchlist: WatchlistState::new(&host),
        toasts: Toasts::default(),
        recent,
        folder: opening.folder.clone(),
        in_use,
        data: data.clone(),
    };
    Ok(Launch {
        host,
        app,
        unsaved,
        opening,
        data,
    })
}

/// The plugin manager and the trust screens for the plugins in `installs` and those bundled beside
/// `exe`.
fn trust_beside(installs: PluginFolder, exe: &Path) -> Trust {
    Trust::new(installs, bundled::table()).with_modules(bundled::folder_beside(exe))
}

/// What a run leaves once its windows have closed: deletes its `unsaved` stores, and the
/// folder of a [`Pick::Fallback`] run that saved nothing ([`remove_untouched`]), with the lock
/// files in the data folder `data`.
fn clean_up(unsaved: Option<Unsaved>, opening: &Opening, data: &Path) {
    if let Some(unsaved) = unsaved {
        release_unsaved(unsaved);
    }
    if opening.pick == Pick::Fallback
        && let Err(error) = remove_untouched(data, &opening.folder)
    {
        report(&format!(
            "couldn't delete {}: {error}",
            opening.folder.display()
        ));
    }
}

/// Deletes `folder`, a `default N` this run made when other runs held `default`
/// ([`Pick::Fallback`]), if the run never saved it: it holds nothing then, or only what plugins
/// leave without storing anything ([`remove_empty_stores`]), and the next start goes back to
/// `default`. Takes the folder's lock first, so a run that has it open since keeps it. A folder that
/// holds anything else, such as a theme file, stays, and so does one that's gone already; neither is
/// an error.
///
/// # Errors
///
/// If the folder couldn't be deleted for another reason.
fn remove_untouched(data: &Path, folder: &Path) -> io::Result<()> {
    let Ok(_lock) = InUse::take(data, folder) else {
        return Ok(());
    };
    if folder.join(WORKSPACE_FILE).exists() {
        return Ok(());
    }
    remove_empty_stores(&folder.join(PLUGINS_FOLDER))?;
    match fs::remove_dir(folder) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        done => done,
    }
}

/// Deletes `plugins`, the stores folder of a workspace that was never saved, if no plugin stored
/// anything there: a paper account claims its name before it has anything to keep, and the files the
/// engine locks for that are empty. Leaves it whole if a plugin's folder holds a file, or if anything
/// but stores is in it ([`holds_only_stores`]). The caller holds the workspace's lock.
///
/// # Errors
///
/// If the folder can't be read, or something in it can't be deleted.
fn remove_empty_stores(plugins: &Path) -> io::Result<()> {
    if !holds_only_stores(plugins).unwrap_or(false) {
        return Ok(());
    }
    let entries = fs::read_dir(plugins)?.collect::<io::Result<Vec<_>>>()?;
    let (stores, locks): (Vec<PathBuf>, Vec<PathBuf>) = entries
        .iter()
        .map(fs::DirEntry::path)
        .partition(|path| path.is_dir());
    for store in &stores {
        if fs::read_dir(store)?.next().is_some() {
            return Ok(());
        }
    }
    stores.iter().try_for_each(fs::remove_dir)?;
    locks.iter().try_for_each(fs::remove_file)?;
    fs::remove_dir(plugins)
}

/// Loads the plugins beside `exe` and in `installs` into `host` ([`load_plugins`]), starts its
/// clock for the draw budget, and returns the bars with the settings in the host's preferences,
/// with volume if its plugin loaded.
///
/// # Errors
///
/// If a plugin the app needs didn't load, or the candles have no settings schema.
fn load_plugins_and_bars(
    host: &mut Host,
    exe: &Path,
    installs: &PluginFolder,
    reports: &mut Vec<String>,
) -> Result<Bars, Box<dyn Error>> {
    let table = bundled::table();
    let loaded = load_plugins(
        host,
        &bundled::folder_beside(exe),
        installs,
        &table,
        reports,
    )?;
    let candles = loaded
        .series_schema(CANDLES)
        .ok_or_else(|| format!("{CANDLES} has no settings schema"))?;
    let mut bars = Bars::new(candles, preferences::of(host))?;
    // The app starts without volume, so a problem with it is only reported.
    if let Some(volume) = loaded.series_schema(VOLUME)
        && let Err(error) = bars.add_volume(volume, preferences::of(host))
    {
        report(&format!("couldn't add volume to new workspaces: {error}"));
    }
    // The host reports a series whose Draw takes over 2 ms in 60 frames running.
    host.series_mut()
        .set_clock(monotonic_clock(), DRAW_BUDGET_NANOS);
    Ok(bars)
}

/// Loads the saved trust mark into `host` and returns `trust` with the screen to start on:
/// first-start setup when no valid trust mark exists yet (deferring any `--install` until setup
/// confirms), or the prompt for `install`.
fn open_trust(host: &mut Host, data: &Path, mut trust: Trust, install: Option<&Path>) -> Trust {
    let mark_path = trust_mark::path_in(data);
    let loaded = trust_mark::load(&mark_path).unwrap_or_else(|error| {
        report(&error);
        None
    });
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

/// The options the app's windows open with, drawn with `theme` until it changes.
fn window_options(theme: Theme) -> WindowOptions {
    WindowOptions {
        title: TITLE.into(),
        step_every: STEP_EVERY,
        theme,
        icon: window_icon()
            .inspect_err(|error| report(&error.to_string()))
            .ok(),
    }
}

/// The saver of the workspace `started` in `opening`'s folder, `None` if the app saves nothing this run.
/// `as_saved` says whether the host's graph and `started`'s windows are still what the folder
/// holds, so nothing needs saving until they change.
///
/// A new workspace in place of a damaged one is saved at once with `windows`, which switches the
/// stores to its folder: until then they are in the unsaved stores, which a crash would lose. If
/// that save fails, it's reported and the first autosave tries again. A new workspace of a
/// [`Pick::Fallback`] run is saved only once the user changes it ([`Saver::tentative`]).
fn saver_for(
    started: Started,
    as_saved: bool,
    opening: &Opening,
    host: &mut Host,
    windows: &Windows,
) -> Option<Saver> {
    let folder = opening.folder.clone();
    match started.unopened {
        Some(Unopened::LeftAlone(_) | Unopened::Held) => None,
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
        None if opening.pick == Pick::Fallback => Some(Saver::tentative(folder, host, windows)),
        None => Some(Saver::unsaved(folder)),
    }
}

/// Where the host keeps the plugins' stores until the workspace in `folder` opens
/// ([`workspace::stores_before_open`]), and this run's claim on its unsaved stores in the data
/// folder `data` if that's where. Reports what went wrong claiming them, and carries on.
fn stores_before_open(data: &Path, folder: &Path, access: Access) -> (PathBuf, Option<Unsaved>) {
    let id = process::id();
    let unsaved = unsaved::folder_of(data, id);
    let stores = workspace::stores_before_open(folder, &unsaved, access);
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

/// [`new_host`] with the user's preferences from `data`, before any node or shell reads them.
fn host_with_preferences(data: &Path, stores: &Path) -> Result<Host, DesktopError> {
    let mut host = new_host(data, stores)?;
    host.set_preferences(open_preferences(&data.join("preferences.toml")));
    Ok(host)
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

/// Opens the workspace of `opening`, unless another run has it open ([`Access::Held`]), and its
/// windows, each chart drawing its source's bars with `bars`, and reports a file that didn't
/// open or that the claim moved aside. What the workspace lacks, the sample source, the candles,
/// the windows of charts no window showed and a new workspace's first window, is made in one
/// repair, outside the undo history: [`workspace::open`] starts it and [`open_windows`] ends it. Returns what opened, the windows, and whether the graph is still the
/// one `workspace.json` holds.
///
/// # Errors
///
/// As [`workspace::open`] and [`open_windows`].
fn start(
    host: &mut Host,
    opening: &mut Opening,
    bars: &Bars,
    dialogs: &mut Dialogs,
) -> Result<(Started, Windows, bool), Box<dyn Error>> {
    let (access, location) = (opening.access, opening.location);
    let mut started = workspace::open(host, &opening.folder, access, location)?;
    // The claim moved the damaged workspace aside, so the open found an empty folder.
    if let Some(set_aside) = opening.set_aside.take() {
        started.unopened = Some(set_aside);
    }
    report_unopened(dialogs, &started, &opening.folder);
    let (windows, as_saved) = open_windows(host, &started, bars, dialogs)?;
    Ok((started, windows, as_saved))
}

/// The windows of the workspace `started`, or one window with a new chart if it saved none,
/// each chart drawing its source's bars with `bars`, or nothing if it has no source and the user
/// removed the sample. Returns them, and whether the graph is still the one `workspace.json`
/// holds: charts saved before they drew series get candles.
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
    dialogs: &mut Dialogs,
) -> Result<(Windows, bool), String> {
    let mut windows = workspace::new_windows(host);
    let sample = started.source;
    windows
        .restore(host, &started.windows, |_, _, _| ChartView::new())
        .map_err(|error| error.to_string())?;
    let tidied = removal::sources::tidy(host, &[]);
    let rewired = broker::connect_all(host) > 0;
    let as_saved = if windows.keys().is_empty() {
        let window = charts::open_window(host, &mut windows, bars, sample)?;
        open_watchlist(host, &mut windows, window);
        false
    } else {
        let placed = charts::place_missing_bars(host, &mut windows, bars, sample)?;
        started.as_saved && placed == 0 && !tidied && !rewired
    };
    // A workspace saved before charts took their source's symbol has charts with none. Naming
    // them in the repair drops the saved undo steps that touched them.
    let all: Vec<_> = host.graph().charts().map(|(chart, _)| chart).collect();
    let named = charts::name_charts(host, &all);
    // Earlier versions let a chart say another timeframe than its bars have.
    let misnamed = charts::misnamed(host);
    let renamed = charts::name_timeframes(host, &misnamed);
    let as_saved = as_saved && named == Ok(0) && misnamed.is_empty();
    // A chart without its name is no reason to keep the workspace shut.
    for error in [named.err(), renamed.err()].into_iter().flatten() {
        report(&error);
    }
    if !watchlist::is_readable(host) {
        report(UNREADABLE_WATCHLIST);
        dialogs::message(dialogs, UNREADABLE_WATCHLIST);
    }
    let repaired = workspace::end_repair(host, &started.relaid);
    if let Some(message) = workspace::dropped_message(repaired) {
        report(&message);
        dialogs::message(dialogs, &message);
    }
    Ok((windows, as_saved))
}

/// What the start says of a list this app can't read, which shows as an empty one.
const UNREADABLE_WATCHLIST: &str =
    "The watchlist is damaged or from a newer AChart, so it stays as it is and can't be changed.";

/// Opens the watchlist in a new workspace's first `window`, if its plugin loaded. The app starts
/// without it otherwise.
fn open_watchlist(host: &mut Host, windows: &mut Windows, window: WindowKey) {
    if host.manifest(bundled::WATCHLIST).is_some()
        && let Err(error) = app::open_watchlist(host, windows, window)
    {
        report(&format!("couldn't open the watchlist: {error}"));
    }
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

/// How a run came to its workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    /// The user's: the folder `--workspace` gave, a recent one, or a `default` that was there or
    /// that nothing held.
    Chosen,
    /// A new `default N` the run made because other runs held `default` and each one before it.
    /// It goes in the recent list and stays only once the user changes it.
    Fallback,
}

/// The workspace a run opens.
#[derive(Debug)]
struct Opening {
    /// Its folder.
    folder: PathBuf,
    /// Whether another run has it open.
    access: Access,
    /// Where it is, which decides what the app may do with a `workspace.json` that doesn't open.
    location: Location,
    /// How the run came to it.
    pick: Pick,
    /// The damaged named workspace the claim moved aside ([`Unopened::SetAside`]), so a new one
    /// starts in its place. Taken by [`start`].
    set_aside: Option<Unopened>,
}

#[cfg(test)]
impl Opening {
    /// The workspace in `folder`, at `location`, which the user chose and no other run has open.
    fn chosen(folder: &Path, location: Location) -> Self {
        Self {
            folder: folder.to_path_buf(),
            access: Access::Free,
            location,
            pick: Pick::Chosen,
            set_aside: None,
        }
    }
}

/// The workspace a run starts in.
#[derive(Debug)]
struct Claimed {
    /// Its folder.
    folder: PathBuf,
    /// This run's lock on it, if the run holds one.
    in_use: Option<InUse>,
    /// Whether another run has it open, so this run doesn't open it and saves nothing.
    access: Access,
    /// How the run came to it.
    pick: Pick,
    /// The damaged named workspace the claim moved aside, if it did.
    set_aside: Option<Unopened>,
}

impl Claimed {
    /// What the run opens, this workspace at its place beside `workspaces`, the data folder's
    /// named workspaces, and the lock it holds on it.
    fn opening(self, workspaces: &Path) -> (Opening, Option<InUse>) {
        let opening = Opening {
            location: Location::of(workspaces, &self.folder),
            folder: self.folder,
            access: self.access,
            pick: self.pick,
            set_aside: self.set_aside,
        };
        (opening, self.in_use)
    }

    /// The workspace in `folder`, which `pick` chose, as [`InUse::take`] answered `taken`. A lock
    /// that can't be taken at all is reported, and the run carries on without one.
    fn new(folder: PathBuf, taken: Result<InUse, Unclaimed>, pick: Pick) -> Self {
        let (in_use, access) = match taken {
            Ok(lock) => (Some(lock), Access::Free),
            Err(Unclaimed::Taken(_)) => (None, Access::Held),
            Err(Unclaimed::Unlockable(message)) => {
                report(&message);
                (None, Access::Free)
            }
        };
        Self {
            folder,
            in_use,
            access,
            pick,
            set_aside: None,
        }
    }

    /// This claim, with `set_aside` the damaged workspace moved out of its folder.
    fn with_set_aside(self, set_aside: Option<Unopened>) -> Self {
        Self { set_aside, ..self }
    }
}

/// What a run may do with a named workspace whose `workspace.json` doesn't open for a reason
/// other than damage, such as a newer app's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unopenable {
    /// Start in it anyway: the run leaves the file alone and saves nothing (ARCHITECTURE.md §7).
    LeaveAlone,
    /// Try the next candidate, rather than sit on its lock while saving nothing.
    Skip,
}

/// Checks the workspace in `folder`, at `location`, before a run starts in it: whether its
/// `workspace.json`, if it has one, opens ([`workspace::probe`]). A damaged named one is moved
/// aside here, whole, so a move that fails is a reason to try the next candidate rather than
/// stop the start, and its folder is made again. A [`Location::Elsewhere`] one that doesn't open,
/// for any reason, is refused and left as it is; a named one that doesn't open for another
/// reason is taken or refused as `unopenable` says.
///
/// # Errors
///
/// Why the run won't start in it, in words for the user.
fn check_candidate(
    folder: &Path,
    location: Location,
    unopenable: Unopenable,
) -> Result<Option<Unopened>, String> {
    let Err(error) = workspace::probe(folder) else {
        return Ok(None);
    };
    if location == Location::Elsewhere {
        return Err(workspace::refusal(folder, &error));
    }
    if workspace::is_damaged(&error) {
        let set_aside = workspace::set_aside_damaged(folder, error).map_err(|e| e.to_string())?;
        make_folder(folder)?;
        return Ok(Some(set_aside));
    }
    match unopenable {
        Unopenable::LeaveAlone => Ok(None),
        Unopenable::Skip => Err(format!(
            "skipped the workspace in {}: {error}",
            folder.display()
        )),
    }
}

/// The workspace the app starts in, made if it's missing, with this run's lock on it: the folder
/// `--workspace` gave, `workspace` ([`claim_given`]), or else the first free one
/// ([`claim_first_free`]).
///
/// # Errors
///
/// As [`claim_given`] and [`claim_first_free`].
fn claim_workspace(
    data: &Path,
    workspace: Option<PathBuf>,
    recent: &Recent,
    reports: &mut Vec<String>,
) -> Result<Claimed, String> {
    match workspace {
        Some(given) => claim_given(data, &given),
        None => claim_first_free(data, recent, reports),
    }
}

/// Makes `folder` and the folders it goes in, if they're missing.
///
/// # Errors
///
/// If it can't be made, in words for the user.
fn make_folder(folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder)
        .map_err(|error| format!("couldn't make {}: {error}", folder.display()))
}

/// The workspace in the folder `--workspace` gave, `given`, even if another run has it open: the
/// run then starts a new workspace that it doesn't save, and says so in its windows, rather than
/// show nothing. The lock files are in the data folder `data`.
///
/// # Errors
///
/// If `given` isn't a folder the app can run ([`workspace_folder`]), can't be made, or holds a
/// `workspace.json` the run refuses ([`check_candidate`]).
fn claim_given(data: &Path, given: &Path) -> Result<Claimed, String> {
    let folder = workspace_folder(given)?;
    make_folder(&folder)?;
    let taken = InUse::take(data, &folder);
    if matches!(taken, Err(Unclaimed::Taken(_))) {
        return Ok(Claimed::new(folder, taken, Pick::Chosen));
    }
    let location = Location::of(&data.join(workspaces::FOLDER), &folder);
    let set_aside = check_candidate(&folder, location, Unopenable::LeaveAlone)?;
    Ok(Claimed::new(folder, taken, Pick::Chosen).with_set_aside(set_aside))
}

/// The first workspace no other run has open, with the lock files in the data folder `data`.
///
/// That is where the user was: the newest workspace of the `recent` list that is still there, no
/// other run has open, and whose `workspace.json` opens ([`check_candidate`]), so the run never
/// sits on the lock of one it would save nothing to. Failing that, it's `default`, or
/// `default 2`, `default 3` and so on if other runs have those open or a damaged one can't be
/// moved aside, so a second run always starts in a workspace of its own. A `default N` made
/// that way is a [`Pick::Fallback`]. Each candidate it passes over for a reason other than a
/// lock is reported.
///
/// # Errors
///
/// If a folder can't be made, or other runs have a thousand default workspaces open.
fn claim_first_free(
    data: &Path,
    recent: &Recent,
    reports: &mut Vec<String>,
) -> Result<Claimed, String> {
    let workspaces = data.join(workspaces::FOLDER);
    for folder in recent.existing() {
        let taken = InUse::take(data, folder);
        if matches!(taken, Err(Unclaimed::Taken(_))) {
            continue;
        }
        let location = Location::of(&workspaces, folder);
        match check_candidate(folder, location, Unopenable::Skip) {
            Ok(set_aside) => {
                let claimed = Claimed::new(folder.to_path_buf(), taken, Pick::Chosen);
                return Ok(claimed.with_set_aside(set_aside));
            }
            Err(message) => {
                report(&message);
                reports.push(format!("Skipped workspace: {}", folder.display()));
            }
        }
    }
    let defaults = workspaces::numbered(workspaces::DEFAULT).map(|name| workspaces.join(name));
    for (number, folder) in defaults.enumerate() {
        let fresh = !folder.join(WORKSPACE_FILE).exists();
        make_folder(&folder)?;
        let taken = InUse::take(data, &folder);
        if matches!(taken, Err(Unclaimed::Taken(_))) {
            continue;
        }
        let set_aside = match check_candidate(&folder, Location::Named, Unopenable::LeaveAlone) {
            Ok(set_aside) => set_aside,
            Err(message) => {
                report(&message);
                reports.push(format!("Skipped workspace: {}", folder.display()));
                continue;
            }
        };
        let pick = if number > 0 && fresh {
            Pick::Fallback
        } else {
            Pick::Chosen
        };
        return Ok(Claimed::new(folder, taken, pick).with_set_aside(set_aside));
    }
    Err("other runs of AChart have every default workspace open".into())
}

/// The folder `--workspace` gave, made absolute. A missing folder whose parent is there starts
/// a new workspace; one whose parent is missing too is more likely a typo than a place for one.
/// A folder without a `workspace.json` starts one only if it holds nothing else
/// ([`holds_other_files`]), so a new workspace never mixes with the user's files.
///
/// # Errors
///
/// If something other than a folder is there, the folder holds other files and no workspace, or
/// the folder and its parent are both missing.
fn workspace_folder(given: &Path) -> Result<PathBuf, String> {
    let folder =
        path::absolute(given).map_err(|error| format!("can't use {}: {error}", given.display()))?;
    if folder.exists() {
        if !folder.is_dir() {
            return Err(format!("{} isn't a folder", folder.display()));
        }
        if !folder.join(WORKSPACE_FILE).exists() && holds_other_files(&folder) {
            return Err(format!(
                "{} holds other files and no workspace; give an empty folder or a workspace's",
                folder.display()
            ));
        }
        return Ok(folder);
    }
    if folder.parent().is_some_and(Path::is_dir) {
        return Ok(folder);
    }
    Err(format!(
        "there is no folder {}, nor the one it would go in",
        folder.display()
    ))
}

/// Whether `folder` holds anything but what a workspace keeps beside `workspace.json`, a
/// crashed first save's `*.partial` files, and the files systems leave in any folder, such as
/// `.DS_Store`. What a workspace keeps is `theme.toml`, the lock its saves hold and folders of
/// plugins' stores ([`is_stores_folder`], [`holds_only_stores`]). A folder that can't be read, or a
/// link in the place of one, counts as holding some.
fn holds_other_files(folder: &Path) -> bool {
    const IGNORED: [&str; 5] = [
        THEME_FILE,
        ".workspace.lock",
        ".DS_Store",
        "Thumbs.db",
        "desktop.ini",
    ];
    let Ok(entries) = fs::read_dir(folder) else {
        return true;
    };
    entries.flatten().any(|entry| {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return true;
        };
        if is_stores_folder(&name) {
            return !holds_only_stores(&entry.path()).unwrap_or(false);
        }
        !(IGNORED.contains(&name.as_str()) || name.ends_with(PARTIAL))
    })
}

/// The ending of a file a save writes before it renames it into place.
const PARTIAL: &str = ".partial";

/// Whether a workspace's stores can be in a folder called `name`: `plugins`, or `stores-` and a
/// number, which a save from elsewhere makes (engine ADR 0096).
fn is_stores_folder(name: &str) -> bool {
    // The engine writes the number in digits, with no sign and no leading zero.
    let number = name.strip_prefix("stores-");
    let is_number = |text: &str| text.parse::<u32>().is_ok_and(|n| n.to_string() == text);
    name == PLUGINS_FOLDER || number.is_some_and(is_number)
}

/// What the app was started with.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    /// The `.wasm` file to install: `--install <file>`.
    install: Option<PathBuf>,
    /// The workspace's folder to open: `--workspace <folder>`. A folder without a workspace
    /// starts a new one there.
    workspace: Option<PathBuf>,
}

/// The arguments the app started with: `--install <file>` and `--workspace <folder>`, each at
/// most once, in any order.
///
/// # Errors
///
/// If a flag has nothing after it or comes twice, or another argument is there.
fn args(mut list: impl Iterator<Item = OsString>) -> Result<Args, String> {
    const USAGE: &str = "usage: achart [--install <plugin.wasm>] [--workspace <folder>]";
    let mut args = Args::default();
    while let Some(flag) = list.next() {
        let slot = if flag == "--install" {
            &mut args.install
        } else if flag == "--workspace" {
            &mut args.workspace
        } else {
            return Err(format!("unknown argument {}; {USAGE}", flag.display()));
        };
        let value = list.next().ok_or(USAGE)?;
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("{} given twice; {USAGE}", flag.display()));
        }
    }
    Ok(args)
}

/// The recent workspaces in `file`. If the file can't be read, the app reports that and starts
/// an empty list, which replaces the file at the next change; if a newer app wrote it, the app
/// reports that it keeps the file as it is.
fn open_recent(file: PathBuf) -> Recent {
    let recent = Recent::open(file.clone()).unwrap_or_else(|error| {
        report(&format!(
            "{}: {error}; starting the recent workspaces again",
            file.display()
        ));
        Recent::empty(file)
    });
    if recent.is_newer() {
        report(&format!(
            "{}: written by a newer AChart, so it's left as it is, and this run keeps its recent \
             workspaces to itself",
            recent.file().display()
        ));
    }
    recent
}

/// Adds the workspace `saver` saves to at the front of `recent`, as the one the app started in.
/// A run that saves nothing, or a fallback run the user hasn't changed yet
/// ([`Saver::tentative`]), leaves the list as it is.
fn add_recent(recent: &mut Recent, saver: Option<&Saver>) {
    if let Some(saver) = saver
        && !saver.is_tentative()
        && let Err(error) = recent.add(&saver.folder)
    {
        report(&format!("couldn't update the recent workspaces: {error}"));
    }
}

/// Loads the bundled plugins of `table` in `folder` that the user didn't remove, then the plugins
/// they installed in `installs`, reports each plugin it skipped, and returns what the bundled
/// load did.
///
/// # Errors
///
/// If a plugin the app needs didn't load.
fn load_plugins(
    host: &mut Host,
    folder: &Path,
    installs: &PluginFolder,
    table: &[Bundled],
    reports: &mut Vec<String>,
) -> Result<bundled::Loaded, String> {
    let loaded = removal::load(host, folder, table);
    let installed = installed::load(host, installs, table);
    for problem in loaded.problems.iter().chain(&installed.problems) {
        report(&problem.detail);
        reports.push(problem.summary.clone());
    }
    let missing = loaded.missing(table);
    if missing.is_empty() {
        return Ok(loaded);
    }
    report(&format!(
        "Build the plugins in {} with scripts/build-plugins.sh",
        folder.display()
    ));
    Err(format!("missing required plugins: {}", missing.join(", ")))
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
        Unopened::Held => Some(format!(
            "the workspace in {folder} is open in another AChart; this run starts a new one and \
             saves nothing"
        )),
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

fn report_unopened(dialogs: &mut Dialogs, started: &Started, folder: &Path) {
    if let Some(message) = unopened_message(started, folder) {
        report(&message);
    }
    let text = match &started.unopened {
        None => return,
        Some(Unopened::SetAside { to, .. }) => {
            format!("Damaged workspace moved to {}", to.display())
        }
        Some(Unopened::LeftAlone(_)) => {
            format!("Changes won't save. Couldn't open {}", folder.display())
        }
        Some(Unopened::Held) => {
            format!("Changes won't save. Open elsewhere: {}", folder.display())
        }
    };
    dialogs::message(dialogs, &text);
}

/// Keep the warning visible after OK while the app saves nothing.
fn start_notices(started: &Started) -> Notices {
    let mut notices = Notices::default();
    match &started.unopened {
        None | Some(Unopened::SetAside { .. }) => {}
        Some(Unopened::LeftAlone(_)) => notices.show_standing("Workspace not opened, not saving"),
        Some(Unopened::Held) => notices.show_standing("Open elsewhere, not saving"),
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
