//! What AChart does in its windows while it runs.

mod indicators;
pub(crate) mod palette;
mod removal;
mod settings;
mod timeframe;
mod tools;
mod trade;
mod watchlist;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::PathBuf;

use achart_chart::ChartView;
use achart_core::{ChartId, Graph, NodeId, Timestamp, Walked};
use achart_desktop::{
    Appearance, CHART_TYPE_COMMAND, ChartWindow, CommandRun, Cursor, DesktopError, Dialogs, Host,
    Keymap, LogicalSize, ModeSetting, MultiWindowApp, Owner, PluginLoaded, PreferencesUndoError,
    Regranted, ReservedAction, SavedWindow, ShellChoice, ShellEffect, Subject, TextArea,
    ThemeFiles, ThemeOptions, ThemeProblem, ThemeStack, WindowFrame, WindowKey, Windows,
    WorkspaceError, chord_from_text, palette_command,
};
use achart_draw::input::{
    Input, KeyEvent, KeyState, PointerAction, PointerEvent, TextEvent, TouchPhase,
};
use achart_draw::text::Run;
use achart_draw::theme::{FontToken, LengthToken, Mode, Theme, WeightToken};
use achart_draw::{Command, Font, Weight};
use achart_host::catalog::Entry;
use achart_host::settings_schema::ToSchema;
use achart_host::{CommandFlags, Commands, InvokeError, Keybinding, MenuContext, MenuEntry};

use crate::broker;
use crate::bundled;
use crate::charts::{self, Bars, Picked};
use crate::foot::{self, Foot};
use crate::in_use::InUse;
use crate::notice::Notices;
use crate::picker::draw::{self, Surface};
use crate::picker::linked::Lookup;
use crate::picker::{self, Picker, Response};
use crate::preferences;
use crate::recent::Recent;
use crate::removal::{
    REMOVED_COMMAND, RESTORE_COMMAND, is_removal, mark_command, prices_command, restore_commands,
    sources,
};
use crate::report;
use crate::settings_ui::appearance::AppChoices;
use crate::settings_ui::undo::PrefUndo;
use crate::settings_ui::{SettingsEnv, SettingsUi, ShellBars, SubjectOpen};
use crate::shell;
use crate::toast::{Pointed, Toasts, Walk};
use crate::trust::{Removal, RemovalOutcome, Trust};
use crate::workspace;
use tools::POINTER;

pub(crate) use palette::AppPalette;
pub(crate) use trade::Desk;
pub(crate) use watchlist::{PickFor, WatchlistState, open_panel as open_watchlist};

/// The title of every AChart window.
pub(crate) const TITLE: &str = "AChart";

/// How long from one autosave to the next, in nanoseconds: five minutes. A crash loses at most
/// this much work.
pub(crate) const AUTOSAVE_EVERY: i64 = 5 * 60 * 1_000_000_000;
/// How long after a save that failed a new paper account is saved again: 5 seconds.
pub(crate) const ACCOUNT_AGAIN: u64 = 5 * 1_000_000_000;

/// The app while it runs: its windows, how they draw, and the workspace it saves to.
#[derive(Debug)]
pub(crate) struct AChart {
    /// How a chart draws its source's bars.
    pub(crate) bars: Bars,
    pub(crate) dialogs: Dialogs,
    pub(crate) windows: Windows,
    /// The theme, overlays and mode the user picked, which [`theme`](Self::theme) is built from.
    pub(crate) appearance: Appearance,
    /// Where the theme files are: `themes` and `theme.toml` beside the preferences, and the
    /// workspace's `theme.toml`.
    pub(crate) theme_files: ThemeFiles,
    /// What the app's settings can be set to, as last read.
    pub(crate) app_choices: AppChoices,
    /// The mode the system shows, which [`theme`](Self::theme) follows if the user picked
    /// `system`.
    pub(crate) system_mode: Mode,
    /// The theme every window draws with, under its own layer and its charts'.
    pub(crate) theme: Theme,
    /// The theme files the last build of [`theme`](Self::theme) left out, which the app
    /// reported.
    pub(crate) theme_problems: Vec<ThemeProblem>,
    /// Saves the workspace. `None` if the app saves nothing this run, because the workspace's
    /// file didn't open and its folder is left as it was ([`Unopened::LeftAlone`]).
    ///
    /// [`Unopened::LeftAlone`]: crate::workspace::Unopened::LeftAlone
    pub(crate) saver: Option<Saver>,
    /// Whether the save when the user closed the last window failed, and nothing was saved or
    /// closed since. The window stayed open, and closing it again quits without saving.
    pub(crate) close_save_failed: bool,
    pub(crate) failures: Failures,
    pub(crate) trust: Trust,
    /// Which command each key runs: the app's [`commands`], the plugins' and the user's
    /// changes in `preferences.toml`.
    pub(crate) keymap: Keymap,
    /// The source picker, while it's open.
    pub(crate) picker: Option<Picker>,
    /// What the open picker's next entry is for.
    pub(crate) pick_for: PickFor,
    /// An entry waiting for the other sources in its link group.
    pub(crate) linked: Option<Lookup>,
    /// The settings screen, while it's open (`docs/SETTINGS.md`, #16).
    pub(crate) settings: Option<SettingsUi>,
    /// The command palette, on the host's layer (engine ADR 0075).
    pub(crate) palette: AppPalette,
    /// The window the latest input arrived in and its size then. Keyboard Inspect needs the size,
    /// which shell effects don't carry; the chord's own key sets it, so it is current when
    /// Inspect runs.
    pub(crate) latest_input: Option<(WindowKey, LogicalSize<u32>)>,
    /// What the shell last heard of the charts.
    pub(crate) told: Told,
    /// The most recent app setting edit, which Undo walks outside the workspace graph.
    pub(crate) pref_undo: Option<PrefUndo>,
    /// What the app knows of the watchlist panels.
    pub(crate) watchlist: WatchlistState,
    /// What the panels for trading show.
    pub(crate) desk: Desk,
    /// The notice each window shows: a series problem, or one of the app's own.
    pub(crate) notices: Notices,
    /// The toast after an undo or a redo.
    pub(crate) toasts: Toasts,
    /// The workspaces the app ran lately.
    pub(crate) recent: Recent,
    /// The folder of the workspace this run is in. Same as `saver`'s folder when there is a
    /// saver. With none, it's the folder this run left alone or found open elsewhere, which the
    /// recent list and Previous skip.
    pub(crate) folder: PathBuf,
    /// This run's lock on the workspace it runs. `None` if the file system couldn't lock it, or
    /// another run has the workspace open and this one saves nothing.
    pub(crate) in_use: Option<InUse>,
    /// The data folder, which holds the named workspaces and the workspaces' locks.
    pub(crate) data: PathBuf,
}

/// The theme for `appearance` from the theme files in `files`, where the system shows
/// `system_mode`, with which `windows` draw their own layers from now on.
///
/// Until the app has a settings screen (#16), it reports the theme files it left out, unless
/// they're the ones in `reported`, which it sets to them. A build after the system's mode
/// changed reads the same files, so it reports nothing again.
pub(crate) fn build_theme(
    appearance: &Appearance,
    files: &ThemeFiles,
    system_mode: Mode,
    windows: &mut Windows,
    reported: &mut Vec<ThemeProblem>,
) -> Theme {
    let options = ThemeOptions {
        system_mode,
        ..ThemeOptions::default()
    };
    let stack = ThemeStack::build(appearance, files, options);
    if stack.problems() != reported.as_slice() {
        for problem in stack.problems() {
            report(&format!("left out of the theme: {problem}"));
        }
        *reported = stack.problems().to_vec();
    }
    let theme = stack.theme();
    windows.set_theme(stack);
    theme
}

/// How high a chart's time axis is, in pixels. The engine's chart keeps this room and doesn't say so.
const TIME_AXIS_HEIGHT: f32 = 24.0;

/// The app's command that opens the plugin manager.
pub(crate) const PLUGINS: &str = "plugins";
/// The app's command that opens the source picker.
pub(crate) const OPEN: &str = "open";
/// The app's command that takes back the workspace's last edit (SETTINGS.md §6).
pub(crate) const UNDO: &str = "undo";
/// The app's command that makes the last edit taken back again.
pub(crate) const REDO: &str = "redo";
/// The app's command that opens the settings screen (`docs/SETTINGS.md`, #16). Named
/// `SETTINGS_CMD` rather than `SETTINGS` to avoid colliding with `crate::SETTINGS`.
pub(crate) const SETTINGS_CMD: &str = "settings";
/// The app's command that pins or unpins the source picker's tab the user is on. It acts only
/// while the picker is open.
pub(crate) const PIN: &str = "pin";
/// The app's command that copies the workspace to a new one and switches to the copy.
pub(crate) const DUPLICATE_WORKSPACE: &str = "duplicate-workspace";
/// The app's command that starts a new workspace and switches to it.
pub(crate) const NEW_WORKSPACE: &str = "new-workspace";
/// The app's command that switches to the workspace the app ran before this one.
pub(crate) const PREVIOUS_WORKSPACE: &str = "previous-workspace";
/// The app's command that opens the command palette on all scopes.
pub(crate) const PALETTE: &str = "palette";
/// The app's command that opens the command palette on its commands.
pub(crate) const PALETTE_COMMANDS: &str = "palette.commands";
/// The app's command that opens the command palette on Add.
pub(crate) const PALETTE_ADD: &str = "palette.add";
/// The app's command that opens the command palette on Ask.
pub(crate) const PALETTE_ASK: &str = "palette.ask";
/// The app's command that opens the command palette on the sources' symbols.
pub(crate) const PALETTE_SYMBOLS: &str = "palette.symbols";
/// The app's command that opens the command palette on the settings.
pub(crate) const PALETTE_SETTINGS: &str = "palette.settings";
/// The app's command that opens the command palette on the workspaces.
pub(crate) const PALETTE_WORKSPACES: &str = "palette.workspaces";

/// The app's command that pins or unpins the source whose tab the palette's symbols show. The
/// palette takes its chord in its own window; anywhere else it does nothing.
pub(crate) const PALETTE_PIN: &str = achart_desktop::PIN_COMMAND;

/// The app's command that switches between the light and the dark mode, on while dark.
pub(crate) const DARK_MODE: &str = "dark-mode";
/// The bundled shell's command that gives the keyboard to the chart its window shows alone.
const CLAIM_KEYBOARD: &str = "claim-keyboard";
/// The bundled shell's command that says its window has closed.
const FORGET_WINDOW: &str = "forget-window";
/// The app's command that shows and hides the watchlist, on while the window shows it.
pub(crate) const SHOW_WATCHLIST: &str = "panel.watchlist";
/// The app's command that opens the source picker to add a symbol to the watchlist. The shell puts a
/// button for `<panel>.add` in the panel's heading.
pub(crate) const WATCHLIST_ADD: &str = "panel.watchlist.add";
/// The app's command that takes the active chart's symbol off the watchlist.
pub(crate) const WATCHLIST_REMOVE: &str = "panel.watchlist.remove";

/// The app's commands that turn something on or off, whose state the app sets with
/// [`AChart::sync_toggles`] so menus and the palette can mark them (engine ADR 0078).
const TOGGLES: &[&str] = &[PIN, DARK_MODE, SHOW_WATCHLIST];

/// The app's commands, each with the chord it comes bound to, if any, which the user can change
/// in `preferences.toml`. Each chord holds the primary modifier: Command on macOS, as its apps'
/// shortcuts do, and Control elsewhere.
pub(crate) fn commands() -> Commands {
    // Primary+Shift+X opens the extensions in other editors and browsers, Primary+O opens a
    // file, Primary+, opens settings, Primary+Z undoes and Primary+Shift+Z redoes in nearly every
    // app. Primary+P prints elsewhere; AChart has nothing to print, and pins only inside the
    // picker. The workspace commands are in the command palette: most users have one
    // workspace, and a key that swaps every window for another workspace's, with no name on
    // screen to say which, would confuse more than it saves. Primary+K opens a command menu in
    // many apps, and Primary+Shift+P an editor's commands. The palette's other scopes come
    // unbound: Primary+O stays the picker's, which steps an entry's timeframes and reviews a
    // source's grants; Primary+, opens the settings screen; and the mock's Primary+Alt+O for the
    // workspaces holds Alt, which no app chord holds, since it's AltGr on many keyboards.
    // The mock pins a source tab with Primary+P, which the picker's `pin` holds, so the
    // palette's pin takes Primary+D, a browser's bookmark key.
    let bound = [
        (PLUGINS, "Plugins", Some("primary+shift+x")),
        (OPEN, "Open", Some("primary+o")),
        (SETTINGS_CMD, "Settings", Some("primary+,")),
        (UNDO, "Undo", Some("primary+z")),
        (REDO, "Redo", Some("primary+shift+z")),
        (PIN, "Pin source", Some("primary+p")),
        (DUPLICATE_WORKSPACE, "Duplicate workspace", None),
        (NEW_WORKSPACE, "New workspace", None),
        (PREVIOUS_WORKSPACE, "Previous workspace", None),
        (PALETTE, "Command palette", Some("primary+k")),
        (PALETTE_COMMANDS, "Find command", Some("primary+shift+p")),
        (PALETTE_ADD, "Add to chart", None),
        (PALETTE_ASK, "Ask", None),
        (PALETTE_SYMBOLS, "Find symbol", None),
        (PALETTE_SETTINGS, "Find setting", None),
        (PALETTE_WORKSPACES, "Find workspace", None),
        (PALETTE_PIN, "Pin palette tab", Some("primary+d")),
        (DARK_MODE, "Dark mode", None),
        (SHOW_WATCHLIST, "Watchlist", Some("primary+shift+l")),
        (WATCHLIST_ADD, "Add to watchlist", None),
        (WATCHLIST_REMOVE, "Remove from watchlist", None),
    ];
    Commands {
        commands: bound
            .iter()
            .map(|&(id, title, _)| {
                let command = achart_host::Command::new(id, title);
                if TOGGLES.contains(&id) {
                    command.with_flags(CommandFlags::TOGGLE)
                } else {
                    command
                }
            })
            .collect(),
        keybindings: bound
            .iter()
            .filter_map(|&(id, _, chord)| {
                Some(Keybinding {
                    chord: chord_from_text(chord?)?,
                    command: id.into(),
                })
            })
            .collect(),
        menu: Vec::new(),
    }
}

/// What the shell last heard of the charts, whose commands change with them.
#[derive(Debug, Default)]
pub(crate) struct Told {
    /// The windows the shell has drawn, which it was then asked to give the keyboard to the chart it
    /// shows alone.
    pub(crate) keyboard: Vec<WindowKey>,
    /// The chart whose type the chart-type commands mark, as the app last told the host.
    pub(crate) chart_type: Option<ChartId>,
    /// Whether a chart had an indicator to remove.
    pub(crate) has_indicators: bool,
    /// Whether the chart in use could get a paper account.
    pub(crate) offers_paper: bool,
    /// The windows whose pointer goes to something of the app's that lies over them.
    pub(crate) covered: Vec<WindowKey>,
}

/// Every command the app offers with the plugins loaded in `host`: its own [`commands`], one for
/// each chart type (`Host::chart_type_commands`) and those of the drawing tools
/// ([`tools::add_commands`]).
/// With plugins removed it also has the status bar's mark and the command that says a chart lost
/// its prices ([`removal`](crate::removal)).
pub(crate) fn installed_commands(host: &Host) -> Commands {
    let mut app = commands();
    app.commands.extend(host.chart_type_commands());
    tools::add_commands(&mut app, host);
    app.commands.extend(mark_command(host, &bundled::table()));
    app.commands.extend(prices_command(host));
    if crate::indicators::any(host) {
        app.commands.push(achart_host::Command::new(
            crate::indicators::REMOVE,
            "Remove indicator",
        ));
        app.menu.push(MenuEntry {
            context: MenuContext::Chart,
            command: crate::indicators::REMOVE.into(),
        });
    }
    app
}

/// The commands the shell's Installed takes: the [`installed_commands`] and those that open the
/// panels of its Trade mode ([`trade::open_commands`]).
pub(crate) fn shell_commands(host: &Host) -> Commands {
    let mut app = installed_commands(host);
    app.commands.extend(trade::open_commands(host));
    app
}

/// The [`installed_commands`] and those that restore a removed plugin, which only the user may run,
/// so the keymap and the palette have them and a shell doesn't.
pub(crate) fn user_commands(host: &Host) -> Commands {
    let mut app = installed_commands(host);
    app.commands.extend(restore_commands(host));
    app
}

/// Whether the chart-type command of `chart`'s type is marked on, or `chart` has no chart
/// type to mark.
fn chart_type_marked(host: &Host, chart: Option<ChartId>) -> bool {
    let Some((_, series)) = chart.and_then(|chart| host.price_series(chart)) else {
        return true;
    };
    let command = format!("{CHART_TYPE_COMMAND}{}", series.kind);
    host.command_state(None, &command) == Some(true)
}

impl AChart {
    /// Builds an [`AChart`] on a fresh workspace in `folder` for unit tests, with `data` inside
    /// `folder` as its data folder.
    #[cfg(test)]
    pub(crate) fn new_for_test(folder: &std::path::Path) -> (Self, Host) {
        Self::started_for_test(folder, &folder.join("data"))
    }

    /// Builds an [`AChart`] on the workspace in `folder`, opened or started as `main` does it,
    /// with its host, saver, notices, recent list and lock, and `data` as its data folder.
    #[cfg(test)]
    pub(crate) fn started_for_test(
        folder: &std::path::Path,
        data: &std::path::Path,
    ) -> (Self, Host) {
        Self::picked_for_test(folder, data, crate::Pick::Chosen)
    }

    /// As [`started_for_test`](Self::started_for_test), for a run that came to `folder` as
    /// `pick` says.
    #[cfg(test)]
    pub(crate) fn picked_for_test(
        folder: &std::path::Path,
        data: &std::path::Path,
        pick: crate::Pick,
    ) -> (Self, Host) {
        let mut host = crate::test_support::host_with_sample(folder);
        host.set_preferences(achart_desktop::Preferences::empty(
            data.join("preferences.toml"),
        ));
        Self::on_host_for_test(host, folder, data, pick)
    }

    /// As [`started_for_test`](Self::started_for_test), with every bundled plugin but those in
    /// `without`, which the user removed.
    #[cfg(test)]
    pub(crate) fn started_without_for_test(
        folder: &std::path::Path,
        data: &std::path::Path,
        without: &[&str],
    ) -> (Self, Host) {
        let mut host = crate::test_support::empty_host(folder);
        let mut saved = achart_desktop::Preferences::empty(data.join("preferences.toml"));
        std::fs::create_dir_all(data).unwrap();
        for id in without {
            crate::removal::add_removed(&mut saved, id).unwrap();
        }
        host.set_preferences(saved);
        let modules = crate::test_support::bundled_folder(folder);
        let loaded = crate::removal::load(&mut host, &modules, &bundled::table());
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        assert_eq!(loaded.ids.len(), bundled::table().len(), "every one");
        Self::on_host_for_test(host, folder, data, crate::Pick::Chosen)
    }

    /// Builds the app on `host`, which has its plugins and preferences.
    #[cfg(test)]
    fn on_host_for_test(
        mut host: Host,
        folder: &std::path::Path,
        data: &std::path::Path,
        pick: crate::Pick,
    ) -> (Self, Host) {
        std::fs::create_dir_all(folder).unwrap();
        let in_use = crate::in_use::claim(data, folder).unwrap();
        let bars = crate::test_support::bars();
        let mut opening = crate::Opening {
            set_aside: None,
            folder: folder.to_path_buf(),
            access: crate::in_use::Access::Free,
            location: workspace::Location::of(&data.join(crate::workspaces::FOLDER), folder),
            pick,
        };
        let mut dialogs = Dialogs::new();
        let (started, windows, as_saved) =
            crate::start(&mut host, &mut opening, &bars, &mut dialogs).unwrap();
        let theme_folder = started.saves().then_some(folder);
        let notices = crate::start_notices(&started);
        let saver = crate::saver_for(started, as_saved, &opening, &mut host, &windows);
        let mut recent = crate::open_recent(data.join(crate::recent::RECENT_FILE));
        crate::add_recent(&mut recent, saver.as_ref());
        let app = Self {
            desk: Desk::opened(),
            bars,
            dialogs,
            windows,
            appearance: Appearance::default(),
            theme_files: ThemeFiles::beside(preferences::of(&host).path(), theme_folder),
            app_choices: AppChoices::default(),
            system_mode: Mode::Dark,
            theme: Theme::new(Mode::Dark),
            theme_problems: Vec::new(),
            saver,
            close_save_failed: false,
            failures: Failures::default(),
            trust: Trust::new(crate::installed::folder_in(data), bundled::table()),
            keymap: Keymap::default(),
            picker: None,
            linked: None,
            settings: None,
            palette: AppPalette::new(),
            latest_input: None,
            told: Told::default(),
            pref_undo: None,
            pick_for: PickFor::Chart,
            watchlist: WatchlistState::new(&host),
            notices,
            toasts: Toasts::default(),
            recent,
            folder: folder.to_path_buf(),
            in_use,
            data: data.to_path_buf(),
        };
        (app, host)
    }

    /// Builds the keymap, starts the configured shell ([`shell::start`]), and lets a tentative
    /// saver take the shell's state as the start's ([`Saver::shell_started`]).
    pub(crate) fn start_shell(&mut self, host: &mut Host) {
        self.rebuild_keymap(host);
        shell::start(host, &self.theme, &self.keymap);
        if let Some(saver) = &mut self.saver {
            saver.shell_started(host, &self.windows);
        }
    }

    /// The [`user_commands`], with the one that goes with the chart in use. The shell gives Trade mode
    /// an account by itself, so it isn't told of that one.
    fn user_commands(&self, host: &Host) -> Commands {
        let mut app = user_commands(host);
        let offered = self.told.offers_paper.then(trade::paper_command);
        app.commands.extend(offered);
        app
    }

    /// Builds the keymap again from the app's commands, those of the plugins loaded on `host`,
    /// and the user's changes, and updates any running shell's `Installed` snapshot.
    pub(crate) fn rebuild_keymap(&mut self, host: &mut Host) {
        self.keymap = Keymap::new(
            &self.user_commands(host),
            &host.bus().commands(),
            preferences::of(host).keys(),
        );
        host.shell_installed(
            &shell_commands(host),
            &self.keymap,
            shell::RESERVED_COMMANDS,
        );
        // The plugins changed, and with them perhaps the shells.
        self.app_choices = AppChoices::read(host, &self.theme_files);
    }

    /// Whether a trust screen is open and drawn in `window`.
    fn trust_in(&self, window: WindowKey) -> bool {
        self.trust.is_open() && self.trust_window() == Some(window)
    }

    /// Whether something of the app's lies over `window` and takes its pointer, so that
    /// [`input`](MultiWindowApp::input) gives the window none of it.
    fn covers(&self, window: WindowKey) -> bool {
        self.trust.is_open()
            || self.dialogs.is_open()
            || self.palette.layer.window() == Some(window)
            || self.settings_in(window)
            || self.picker_in(window)
    }

    /// Takes the pointer off `window`, of `size`, once something [lies over it](Self::covers).
    /// Otherwise its last chart would stay marked and keep its crosshair. Each draw checks it, since
    /// all of that starts with one, whatever opened it.
    fn leave_covered(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Result<(), DesktopError> {
        let is_covered = self.covers(window);
        if is_covered == self.told.covered.contains(&window) {
            return Ok(());
        }
        if is_covered {
            self.told.covered.push(window);
            // The window draws right after this.
            let _redraw = self.windows.leave_pointer(host, window, size)?;
        } else {
            self.told.covered.retain(|&covered| covered != window);
        }
        Ok(())
    }

    /// Whether the source picker is open in `window`.
    fn picker_in(&self, window: WindowKey) -> bool {
        self.picker
            .as_ref()
            .is_some_and(|picker| picker.window == window)
    }

    /// Runs the keymap command matching `key` in `window`, if any, routing shell commands through
    /// `self.windows` so host calls apply to the open windows.
    fn run_key_command(&mut self, host: &mut Host, window: WindowKey, key: &KeyEvent) -> bool {
        let Some(command) = self.keymap.command_for(key).cloned() else {
            return false;
        };
        let ran = self.keep_closed(host, |app, host| {
            app.windows.run_command(host, window, &command)
        });
        match ran {
            Ok(CommandRun::App) => self.run_command(host, window, &command.command),
            Ok(CommandRun::Shell { redraw }) => {
                let effects = self.handle_shell_effects(host);
                redraw || effects
            }
            // A key of a command that is hidden or greyed now does nothing.
            Ok(CommandRun::Queued) | Err(InvokeError::Unavailable(_)) => false,
            Err(error) => {
                report(&format!("couldn't run the command: {error}"));
                false
            }
        }
    }

    /// Applies every [`ShellEffect`] queued by the shell, the plain window bar or a reserved chord.
    /// The palette's preview is taken back first, since most of them edit; keyboard Inspect
    /// doesn't.
    pub(crate) fn handle_shell_effects(&mut self, host: &mut Host) -> bool {
        let effects = self.windows.take_shell_effects();
        let inspects = |effect: &ShellEffect| {
            matches!(
                effect,
                ShellEffect::Reserved {
                    action: ReservedAction::Inspect,
                    ..
                }
            )
        };
        if !effects.iter().all(inspects) {
            self.before_outside_edit(host);
        }
        let mut redraw = false;
        for effect in effects {
            redraw |= self.apply_shell_effect(host, effect);
        }
        redraw
    }

    /// Runs the app's command `command` for the shell in `window`, and says whether the windows
    /// should draw again.
    fn run_for_shell(&mut self, host: &mut Host, window: WindowKey, command: &str) -> bool {
        // Only the user brings back what they removed, and its permissions with it.
        if command.starts_with(RESTORE_COMMAND) {
            report("a shell can't restore a plugin");
            return false;
        }
        if command == crate::indicators::REMOVE {
            return self.removals_from_menu(host, window);
        }
        if let Some(panels) = trade::opened_by(command) {
            return self.open_trade(host, window, panels);
        }
        self.run_command(host, window, command)
    }

    fn apply_shell_effect(&mut self, host: &mut Host, effect: ShellEffect) -> bool {
        match effect {
            ShellEffect::WindowOpened { window, chart } => {
                self.attach_candles(host, window, chart, None);
                true
            }
            ShellEffect::ChartSplit {
                window,
                chart,
                from,
            } => {
                self.attach_candles(host, window, chart, Some(from));
                true
            }
            // The host already updated the chart in the graph; redraw to reflect it.
            ShellEffect::SymbolChanged(_) | ShellEffect::TimeframeChanged { .. } => true,
            effect @ (ShellEffect::SetTimeframe { .. } | ShellEffect::TimeframeRefused { .. }) => {
                self.timeframe_refused(&effect)
            }
            ShellEffect::RunCommand {
                window, command, ..
            } => self.run_for_shell(host, window, &command),
            ShellEffect::RestorePlugin { window, plugin }
                if crate::installed::is_bundled(&plugin, self.trust.bundled()) =>
            {
                self.restore_bundled(host, window, &[plugin]);
                true
            }
            // Any other plugin a chart misses is one to install, which the manager starts.
            ShellEffect::PluginManager | ShellEffect::RestorePlugin { .. } => self
                .trust_window()
                .is_some_and(|window| self.run_command(host, window, PLUGINS)),
            ShellEffect::OpenPalette {
                window,
                scope,
                anchor,
            } => self.open_palette(host, window, scope, anchor),
            ShellEffect::ShellChanged(choice) => {
                save_shell_choice(host, &choice);
                true
            }
            ShellEffect::Reserved { window, action } => self.apply_reserved(host, window, action),
            ShellEffect::OpenSettings {
                window,
                node,
                target,
                view,
            } => self.open_settings_node(
                host,
                SubjectOpen {
                    window,
                    subject: Subject::Node(node),
                    target,
                    view,
                },
            ),
            // A panel shows what its own plugin draws, so the app has nothing to add to it.
            ShellEffect::PanelOpened { node, .. } => {
                self.desk.choose(host, &[node]);
                false
            }
            // The in-app install flow isn't wired yet.
            ShellEffect::PanelClosed { .. } | ShellEffect::Install => false,
        }
    }

    /// Carries out the reserved chord `action` pressed in `window`, and says whether the windows
    /// draw again.
    fn apply_reserved(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        action: ReservedAction,
    ) -> bool {
        match action {
            ReservedAction::Save => {
                self.save_workspace_now(host);
                false
            }
            ReservedAction::Settings => self.open_settings_full(host, window),
            ReservedAction::Inspect => {
                if let Some(found) = self.inspect_focused(host, window) {
                    report(&found);
                }
                false
            }
            // Panic has no chord until live trading exists; the host handles Shells and focus.
            ReservedAction::Panic
            | ReservedAction::Shells
            | ReservedAction::FocusNext
            | ReservedAction::FocusPrevious => false,
        }
    }

    /// Keyboard Inspect in `window` (engine ADR 0093): what has its keyboard, inspected at the
    /// size of the window's latest input, named in a line. `None` if nothing has the keyboard,
    /// the latest input was in another window, or the inspect failed, which is reported. Until the app
    /// shows Inspect's card (#7, #16), the line is all it shows, on standard error.
    pub(crate) fn inspect_focused(&mut self, host: &mut Host, window: WindowKey) -> Option<String> {
        let (_, size) = self.latest_input.filter(|(input, _)| *input == window)?;
        match self
            .windows
            .inspect_focused(host, (window, size), &self.theme)
        {
            Ok(found) => found.map(|(point, inspection)| {
                let tokens: Vec<String> = inspection
                    .tokens
                    .iter()
                    .map(|token| format!("{:?}", token.token))
                    .collect();
                format!(
                    "inspect at ({}, {}): {:?}, tokens [{}]",
                    point.x,
                    point.y,
                    inspection.object,
                    tokens.join(", ")
                )
            }),
            Err(error) => {
                report(&format!("couldn't inspect: {error}"));
                None
            }
        }
    }

    /// Has the shell give the keyboard to the chart it shows alone in `window`, once the window has
    /// been drawn, and says whether another chart had it. The host gives it to the first chart of a
    /// window it opens, and a saved tab can show another, which the app's commands, the palette and
    /// the watchlist would then not act on.
    fn settle_keyboard(&mut self, host: &mut Host, window: WindowKey) -> bool {
        self.tell_closed(host);
        if self.told.keyboard.contains(&window) {
            return false;
        }
        self.told.keyboard.push(window);
        let focus = |windows: &Windows| windows.window(window).and_then(ChartWindow::focus);
        let before = focus(&self.windows);
        if watchlist::has_bundled_shell(host) {
            self.windows.shell_command(host, window, CLAIM_KEYBOARD);
        }
        focus(&self.windows) != before
    }

    /// Tells the shell which of the windows it drew have closed, which the engine doesn't, so that it
    /// saves nothing of them. An undo can open one again under the same key.
    fn tell_closed(&mut self, host: &mut Host) {
        let open = self.windows.keys();
        let drawn = std::mem::take(&mut self.told.keyboard);
        let (open, closed): (Vec<_>, Vec<_>) =
            drawn.into_iter().partition(|key| open.contains(key));
        self.told.keyboard = open;
        if watchlist::has_bundled_shell(host) {
            for window in closed {
                self.windows.shell_command(host, window, FORGET_WINDOW);
            }
        }
    }

    /// Gives a new chart candles: of what `from` draws if it was split from there, even while the
    /// plugin of that source is removed, or else of the sample source. Names it after the source
    /// ([`charts::name_charts`]).
    fn attach_candles(
        &self,
        host: &mut Host,
        window: WindowKey,
        chart: ChartId,
        from: Option<ChartId>,
    ) {
        let Some(layout) = self
            .windows
            .window(window)
            .and_then(|win| win.layout()?.chart(chart).cloned())
        else {
            return;
        };
        let graph = host.graph();
        // Never the sample for a split: it would show made-up prices under the chart's symbol.
        let input = match from {
            Some(parent) => charts::bars_of(graph, parent),
            None => workspace::sample_node(host).map(|sample| charts::bars_port(graph, sample)),
        };
        let Some(input) = input else {
            return;
        };
        if let Err(error) = charts::show_output(host.graph_mut(), &self.bars, chart, &layout, input)
        {
            report(&format!("couldn't place candles on new chart: {error}"));
            return;
        }
        if let Err(error) = charts::name_charts(host, &[chart]) {
            report(&format!("couldn't name new chart: {error}"));
        }
    }

    /// The graph's revision, less the palette's previews: one that is open or was taken back
    /// isn't a change to save, or an edit that Undo's toast or an app setting's undo is behind.
    pub(crate) fn content_revision(&self, host: &Host) -> u64 {
        let layer = &self.palette.layer;
        let under = self.palette.under_preview;
        let under = under.filter(|_| layer.is_previewing());
        under.unwrap_or_else(|| layer.content_revision(host))
    }

    /// Takes the palette's preview back, which the host refuses to save, and tells the saver
    /// what it is about to write.
    pub(crate) fn prepare_save(&mut self, host: &mut Host) {
        self.before_outside_edit(host);
        let revision = self.content_revision(host);
        if let Some(saver) = &mut self.saver {
            saver.content_is(revision);
        }
    }

    /// Saves the workspace immediately, such as on the reserved save chord.
    fn save_workspace_now(&mut self, host: &mut Host) {
        self.prepare_save(host);
        let Some(saver) = &mut self.saver else {
            return;
        };
        match saver.save(host, &self.windows) {
            Ok(()) => self.close_save_failed = false,
            Err(error) => report(&format!(
                "couldn't save the workspace in {}: {error}",
                saver.folder.display()
            )),
        }
        self.add_recent_if_kept();
    }

    /// Builds the theme again, as the appearance, the theme files and the system's mode give
    /// it ([`build_theme`]).
    pub(crate) fn rebuild_theme(&mut self) {
        self.theme = build_theme(
            &self.appearance,
            &self.theme_files,
            self.system_mode,
            &mut self.windows,
            &mut self.theme_problems,
        );
    }

    /// The window a trust screen shows in: the one with the keyboard, or the first while
    /// another app has it.
    pub(crate) fn trust_window(&self) -> Option<WindowKey> {
        self.windows
            .focused()
            .or_else(|| self.windows.keys().first().copied())
    }

    /// The plugin manager if it is open in `window`, with the toast `above` the window's foot over it
    /// if that says what became of a press there.
    fn draw_manager(
        &mut self,
        host: &Host,
        (window, size): (WindowKey, LogicalSize<u32>),
        above: f32,
    ) -> Vec<Command> {
        if self.trust_window() != Some(window) {
            return Vec::new();
        }
        let mut commands = self.trust.draw(&self.theme, size, host.measurer());
        if self.toasts.is_over_manager() {
            let surface = Surface {
                theme: &self.theme,
                size,
            };
            let foot = Foot {
                surface,
                above,
                measure: host.measurer(),
            };
            commands.extend(self.toasts.draw(window, foot));
        }
        commands
    }

    /// Opens the plugin manager over the palette, which it closes, and says whether it opened.
    pub(crate) fn open_trust_manager(&mut self, host: &mut Host) -> bool {
        self.close_palette(host);
        if let Err(error) = self.trust.open_manager(host) {
            report(&format!("can't open the plugin manager: {error}"));
            return false;
        }
        true
    }

    /// Runs the app's command `command`, pressed in `window`, and says whether the windows
    /// should draw again.
    pub(crate) fn run_command(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        command: &str,
    ) -> bool {
        match command {
            PLUGINS | REMOVED_COMMAND => self.open_trust_manager(host),
            OPEN => self.open_picker(host),
            SETTINGS_CMD => self.open_settings_full(host, window),
            UNDO => self.walk(host, window, Walk::Undo),
            REDO => self.walk(host, window, Walk::Redo),
            DUPLICATE_WORKSPACE => self.duplicate_with_free_name(host),
            NEW_WORKSPACE => self.new_with_free_name(host),
            PREVIOUS_WORKSPACE => self.switch_to_previous(host),
            DARK_MODE => self.toggle_mode(host, window),
            SHOW_WATCHLIST => self.toggle_watchlist(host, window),
            WATCHLIST_ADD => self.pick_for_watchlist(host),
            WATCHLIST_REMOVE => self.unlist_active(host, window),
            trade::ADD_PAPER => self.add_paper(host, window),
            _ if command.starts_with(CHART_TYPE_COMMAND) => self.run_chart_type(host, command),
            POINTER => tools::use_tool(host, None),
            _ if let Some(tool) = bundled::tool_of_command(command) => {
                tools::use_tool(host, Some(tool))
            }
            _ if let Some(plugin) = command.strip_prefix(RESTORE_COMMAND) => {
                self.restore_bundled(host, window, &[plugin.to_owned()]);
                true
            }
            crate::indicators::REMOVE => self.search_removals(host, window),
            _ => match palette_command(command) {
                Some(palette) => self.open_palette(host, window, palette.scope, None),
                // The picker takes its window's keys, so `pin` reaches it there.
                None => false,
            },
        }
    }

    /// Walks the workspace's undo history one step, `walk`, from a key or a toast in `window`,
    /// shows the toast for it, and says whether the windows should draw again. A preference edit
    /// made in Settings is walked first, until a graph edit follows it. With nothing to walk,
    /// nothing happens.
    ///
    /// The step's app edits go through [`Windows::walked`] first, which lays the windows out
    /// again. The app records no app edits of its own yet, so any left over come from a later
    /// version of it, and it skips them.
    ///
    /// A step that would leave no window, such as the open of the only one in a workspace saved
    /// before its first window opened outside the history, is walked back at once, so the app
    /// never loses its last window to an undo. It counts as nothing to walk.
    fn walk(&mut self, host: &mut Host, window: WindowKey, walk: Walk) -> bool {
        let revision = self.content_revision(host);
        if self.try_walk_preferences(host, window, walk, revision) {
            return true;
        }
        let before = self.windows.keys();
        let accounts = broker::resting(host);
        let (steps, label) = match self.walk_users_step(host, walk) {
            Ok((0, _)) => return false,
            Ok(walked) => walked,
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                self.toasts
                    .failed(window, walk, self.content_revision(host));
                return true;
            }
        };
        if self.windows.keys().is_empty() {
            self.walk_back(host, walk, steps);
            self.forget_gone(host, &before);
            return true;
        }
        // The step that would put the name right may be behind another of the user's, or too old for
        // the history to hold. This drops the steps left to redo, but the name stays true.
        charts::tidy_names(host);
        self.forget_gone(host, &before);
        let shown_in = if self.windows.window(window).is_some() {
            Some(window)
        } else {
            self.trust_window()
        };
        if let Some(shown_in) = shown_in {
            let revision = self.content_revision(host);
            let label = broker::walked(host, label, &accounts);
            self.toasts
                .walked(shown_in, walk, label.as_deref(), revision);
            let can_walk_back = match walk {
                Walk::Undo => host.graph().can_redo(),
                Walk::Redo => host.graph().can_undo(),
            };
            if !can_walk_back {
                self.toasts.drop_button();
            }
        }
        true
    }

    /// Walks a step of the user's ([`walk_with_tidying`](Self::walk_with_tidying)) and returns how many
    /// steps that took, or 0 if there is none, and the step's name.
    ///
    /// A step that only names a timeframe without its bars ([`charts::only_renamed`]) isn't the user's.
    /// It goes with the next one, or with the one before it if that leaves a chart with a name its bars
    /// don't have.
    ///
    /// # Errors
    ///
    /// If a step can't be walked. The graph is then as it was.
    fn walk_users_step(
        &mut self,
        host: &mut Host,
        walk: Walk,
    ) -> Result<(usize, Option<String>), String> {
        let mut steps = 0;
        let mut label;
        loop {
            // A redo ends with the tidying after the step, and an undo with the step itself.
            label = users_label(host.graph());
            let walked = match self.walk_with_tidying(host, walk) {
                Ok(walked) if walked.steps > 0 => walked,
                none => {
                    self.walk_back(host, walk, steps);
                    return none.map(|_| (0, None));
                }
            };
            steps += walked.steps;
            if !walked.only_names {
                break;
            }
        }
        if walk == Walk::Undo {
            label = users_label(host.graph());
        }
        let mut names = 0;
        while !charts::misnamed(host).is_empty() {
            let walked = self.walk_with_tidying(host, walk).unwrap_or_default();
            names += walked.steps;
            // No step is left, or the next is the user's.
            if walked.steps == 0 || !walked.only_names {
                self.walk_back(host, walk, names);
                names = 0;
                break;
            }
        }
        Ok((steps + names, label))
    }

    /// Walks a step of the user's, and with it each step in which the app tidied up after a restore
    /// ([`sources::TIDY`]), which goes with the step before it. It walks no step if there is none.
    ///
    /// A tidying may have removed a source whose chart closed steps earlier, so an undo of one
    /// goes on while it leaves a source running that nothing reads, until that chart is back. A
    /// redo goes on to the tidying in the same way.
    ///
    /// # Errors
    ///
    /// If a step can't be walked, or an undo finds no step that settles such a source. The graph is
    /// then as it was.
    fn walk_with_tidying(&mut self, host: &mut Host, walk: Walk) -> Result<UsersStep, String> {
        let unread = sources::unread(host);
        let is_tidying = |host: &Host| {
            let graph = host.graph();
            let label = match walk {
                Walk::Undo => graph.undo_label(),
                Walk::Redo => graph.redo_label(),
            };
            label == Some(sources::TIDY)
        };
        let mut steps = 0;
        let mut tidied = false;
        let mut is_settled = true;
        let mut only_names = true;
        loop {
            let tidying = is_tidying(host);
            let before = charts::on_show(host);
            match walk_once(host, walk) {
                Ok(Walked::Step { app_edits, .. }) => self.lay_out(host, &app_edits),
                Ok(_) => break,
                Err(error) => {
                    self.walk_back(host, walk, steps);
                    return Err(error.to_string());
                }
            }
            steps += 1;
            tidied |= tidying;
            only_names &= tidying || charts::only_renamed(host, &before);
            is_settled = sources::unread(host).is_subset(&unread);
            let is_done = match walk {
                Walk::Undo => !tidying && (is_settled || !tidied),
                Walk::Redo => is_settled && !is_tidying(host),
            };
            if is_done {
                return Ok(UsersStep { steps, only_names });
            }
        }
        if walk == Walk::Undo && steps > 0 {
            self.walk_back(host, walk, steps);
            if is_settled {
                return Ok(UsersStep::default());
            }
            return Err("no earlier step closed the chart of a restored source".to_owned());
        }
        // No tidying follows, so the redo is the user's one step. It left a source that nothing reads,
        // which a name can't.
        self.walk_back(host, walk, steps.saturating_sub(1));
        Ok(UsersStep {
            steps: steps.min(1),
            only_names: false,
        })
    }

    /// Takes back the last `steps` steps of `walk`.
    fn walk_back(&mut self, host: &mut Host, walk: Walk, steps: usize) {
        for _ in 0..steps {
            self.walk_step(host, walk.back());
        }
    }

    /// Walks one step of the graph's history and lays the windows out again, and says whether there
    /// was one. A failure is reported, and nothing changes then.
    fn walk_step(&mut self, host: &mut Host, walk: Walk) -> bool {
        match walk_once(host, walk) {
            Ok(Walked::Step { app_edits, .. }) => {
                self.lay_out(host, &app_edits);
                true
            }
            Ok(_) => false,
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                false
            }
        }
    }

    /// Lays the windows out again after an undo or a redo that walked `app_edits`.
    fn lay_out(&mut self, host: &Host, app_edits: &[Vec<u8>]) {
        let _later_versions = self
            .windows
            .walked(host, app_edits, |_, _, _| ChartView::new());
    }

    /// Forgets what each window of `before` that is no longer open showed: its notice and its
    /// toast. Closes the picker if its window went or its chart did, and the palette if its
    /// window went.
    fn forget_gone(&mut self, host: &mut Host, before: &[WindowKey]) {
        let after = self.windows.keys();
        for &gone in before.iter().filter(|key| !after.contains(key)) {
            self.notices.close(gone);
            self.toasts.close(gone);
        }
        // `Windows::walked` takes out of each layout the charts the graph no longer has there.
        let picker_gone = self.picker.as_ref().is_some_and(|picker| {
            !self
                .windows
                .shown_charts(picker.window)
                .contains(&picker.chart)
        });
        if picker_gone {
            self.close_picker(host);
        }
        if self
            .palette
            .layer
            .window()
            .is_some_and(|window| !after.contains(&window))
        {
            self.close_palette(host);
        }
        if self
            .settings
            .as_ref()
            .is_some_and(|settings| !after.contains(&settings.window))
        {
            self.settings = None;
        }
    }

    /// Gives `input` to the toast in `window`, and makes the walk its button asks for. Returns what
    /// the chart gets instead, or `None` if the toast took it.
    fn past_toast<'i>(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &'i Input,
        size: LogicalSize<u32>,
    ) -> Option<Cow<'i, Input>> {
        let Input::Pointer(event) = input else {
            return Some(Cow::Borrowed(input));
        };
        let above = self.toast_above(host, window);
        let foot = Foot {
            surface: Surface {
                theme: &self.theme,
                size,
            },
            above,
            measure: host.measurer(),
        };
        match self.toasts.pointer(window, event, foot) {
            Pointed::Passed => return Some(Cow::Borrowed(input)),
            Pointed::Over => {
                return Some(Cow::Owned(Input::Pointer(PointerEvent {
                    action: PointerAction::Left,
                    ..*event
                })));
            }
            Pointed::Taken => {}
            Pointed::Pressed(walk) => {
                self.walk(host, window, walk);
            }
        }
        // The window redraws anyway; drain the flag so the next input doesn't redraw it again.
        let _changed = self.toasts.take_changed();
        None
    }

    /// The palette closes before the catalogs answer. The picker has its own status line.
    fn loading_in(&self, window: WindowKey) -> bool {
        self.picker.is_none()
            && self
                .linked
                .as_ref()
                .is_some_and(|lookup| lookup.picked.window == window)
    }

    /// How far above the foot of `window` its toast goes: clear of the chart's dates, the status bar
    /// and its notice, if it shows them (docs/SETTINGS.md: toasts sit above the status bar).
    pub(crate) fn toast_above(&self, host: &Host, window: WindowKey) -> f32 {
        let notice = if self.loading_in(window) || self.notices.shows(window) {
            foot::height(&self.theme) + self.theme.length(LengthToken::SmallSpace)
        } else {
            0.0
        };
        // Settings covers the dates, and the toast sits in its dialog.
        let below = if self.settings_in(window) {
            self.status_bar_height(host, window)
        } else {
            self.clear_of_chart(host, window)
        };
        below + notice
    }

    /// How far above the foot of `window` something covers neither the status bar nor the dates on
    /// a chart's time axis.
    fn clear_of_chart(&self, host: &Host, window: WindowKey) -> f32 {
        let is_dated = !self.windows.shown_charts(window).is_empty();
        self.status_bar_height(host, window) + if is_dated { TIME_AXIS_HEIGHT } else { 0.0 }
    }

    /// How much of `window` the bars that `shell.default` draws at its top and foot take.
    pub(crate) fn shell_bars(&self, host: &Host, window: WindowKey) -> ShellBars {
        ShellBars {
            top: self.top_bar_height(host),
            foot: self.status_bar_height(host, window),
        }
    }

    /// Whether `shell.default` draws the windows.
    fn has_default_shell(host: &Host) -> bool {
        host.shell() == Some(bundled::SHELL_DEFAULT) && host.shell_failure().is_none()
    }

    /// The height of the bar `shell.default` draws along the top of a window, or 0 when it draws
    /// none: a control and three times `space.small`, as the shell's `Metrics::top_bar_h` measures
    /// it.
    fn top_bar_height(&self, host: &Host) -> f32 {
        if !Self::has_default_shell(host) {
            return 0.0;
        }
        let small = self.theme.length(LengthToken::SmallSpace).max(0.0);
        let line = self.line_height(host, LengthToken::TextMd);
        let control = self.theme.length(LengthToken::ControlHeight);
        control.max(line + 2.0 * small).max(1.0) + 3.0 * small
    }

    /// The height of a line of text of `size`, as the shell measures it.
    fn line_height(&self, host: &Host, size: LengthToken) -> f32 {
        let size = self.theme.length(size).max(1.0);
        let run = Run {
            content: "Ag",
            size,
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(WeightToken::Text),
        };
        host.measurer().measure(&run).height().max(size)
    }

    /// The height of the status bar `shell.default` draws along the foot of `window` while it
    /// shows a chart, or 0 when it draws none: a line of `size.text-sm`, `space.small` above
    /// and below it, and its divider, as the shell's `Metrics::status_h` measures it.
    pub(crate) fn status_bar_height(&self, host: &Host, window: WindowKey) -> f32 {
        let shows = Self::has_default_shell(host) && !self.windows.shown_charts(window).is_empty();
        if !shows {
            return 0.0;
        }
        self.line_height(host, LengthToken::TextSm)
            + 2.0 * self.theme.length(LengthToken::SmallSpace).max(0.0)
            + self.theme.length(LengthToken::ThinLineWidth).max(1.0)
    }

    /// Opens the source picker on the chart that has the keyboard, at the tab of the source it
    /// shows, and says whether it opened. A picker open in another window closes first. In a window
    /// with no chart a notice says so.
    pub(crate) fn open_picker(&mut self, host: &mut Host) -> bool {
        self.close_picker(host);
        // The palette's symbols run the same catalogs, which the picker starts again.
        self.close_palette(host);
        let Some(key) = self.trust_window() else {
            return false;
        };
        let Some(chart) = self.chart_or_notice(key) else {
            return false;
        };
        let graph = host.graph();
        let current = charts::source_of(graph, chart)
            .and_then(|node| graph.description(node))
            .map(|description| description.kind.clone());
        self.picker = Some(Picker::open(host, key, chart, current.as_deref()));
        self.sync_toggles(host);
        true
    }

    /// The chart that has, or last had, the keyboard in `window`. If the window has none, a notice
    /// there says so.
    fn chart_or_notice(&mut self, window: WindowKey) -> Option<ChartId> {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        if chart.is_none() {
            self.notices.show_passing(window, "No chart open");
        }
        chart
    }

    /// Tells the host whether each of the app's [`TOGGLES`] is on. `pin` follows whether the
    /// picker's current tab is pinned, and has no state while the picker is closed;
    /// `dark-mode` follows the theme's mode, and `panel.watchlist` whether the window with the
    /// keyboard shows a watchlist. The host resends the commands only when a state changes.
    pub(crate) fn sync_toggles(&self, host: &mut Host) {
        let pinned = self.picker.as_ref().and_then(Picker::source_pinned);
        let dark = Some(self.theme.mode() == Mode::Dark);
        let listing = self.shows_watchlist(host);
        for (command, state) in [(PIN, pinned), (DARK_MODE, dark), (SHOW_WATCHLIST, listing)] {
            if host.command_state(None, command) != state {
                host.set_app_command_state(command, state);
            }
        }
    }

    /// The chart that has the keyboard in the window the user works in.
    fn focused_chart(&self) -> Option<ChartId> {
        self.trust_window()
            .and_then(|key| self.windows.window(key))
            .and_then(ChartWindow::focus)
    }

    /// Makes the chart-type commands mark the type of the chart the user works in, once that
    /// chart changes, or once its type is no longer the one marked, as after the shell set
    /// another chart's type, which marks that chart.
    pub(crate) fn sync_chart_type(&mut self, host: &mut Host) {
        let focused = self.focused_chart();
        if focused != self.told.chart_type || !chart_type_marked(host, focused) {
            self.told.chart_type = focused;
            host.set_command_chart(focused);
        }
    }

    /// Runs the chart-type command `command` on the chart the user works in, and says whether
    /// the windows should draw again.
    fn run_chart_type(&mut self, host: &mut Host, command: &str) -> bool {
        let Some(chart) = self.focused_chart() else {
            return false;
        };
        self.told.chart_type = Some(chart);
        match host.run_chart_type_command(chart, command) {
            Some(Ok(changed)) => changed,
            Some(Err(error)) => {
                report(&format!("couldn't change the chart type: {error}"));
                self.notice_removed_series(host, chart)
            }
            None => false,
        }
    }

    /// Closes the source picker, if it's open, and stops the catalogs it started.
    pub(crate) fn close_picker(&mut self, host: &mut Host) {
        let lookup = self.linked.take();
        self.pick_for = PickFor::Chart;
        if self.picker.take().is_some() || lookup.is_some() {
            host.close_catalogs();
            self.sync_toggles(host);
        }
    }

    /// Closes `window`. The graph's window goes with it, with its charts and the sources and
    /// series they own, so the sources stop; one undo would open it again. The engine gives a
    /// source that a chart in another window draws too to that chart.
    fn close(&mut self, host: &mut Host, window: WindowKey) {
        self.windows.close(host, window);
        self.notices.close(window);
        self.toasts.close(window);
    }

    /// Applies `input` to the open trust screen in `window`, of `size`, and says whether the
    /// windows should draw again. After a review that changed what a plugin may do, the
    /// picker asks its catalog, started again with the new grants, for the query's first page,
    /// and `window` offers to undo the restart of the plugin's nodes. A removed plugin loses its
    /// pin.
    fn trust_input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> bool {
        let redraw = self.trust.input(host, input, &self.theme, size);
        if let Some(message) = self.trust.take_manager_message() {
            crate::dialogs::message(&mut self.dialogs, message);
        }
        if self.trust.take_copy_failed() {
            self.toasts.copy_failed(window, self.content_revision(host));
        }
        if let Some(shown) = self.trust.take_began(window) {
            self.notices.show_until_taken_down(shown, "Installing");
        }
        if let Some(cancelled) = self.trust.take_cancelled()
            && !self.trust.installs_in(cancelled)
        {
            self.notices.take_down(cancelled);
        }
        // The host applied the new grants at once and started the catalog again (engine #364).
        if let Some((plugin, regranted)) = self.trust.take_regranted() {
            if let Some(picker) = &mut self.picker {
                picker.regranted(&plugin, &regranted.catalog);
            }
            self.restarted(host, window, &plugin, &regranted);
        }
        if let Some(loaded) = self.trust.take_tool_loaded() {
            self.tool_installed(host, window, loaded);
        }
        if let Some(removal) = self.trust.take_removed() {
            self.plugin_removed(host, window, removal);
        }
        if let Some(request) = self.trust.take_bundled_request() {
            self.change_bundled(host, window, request);
        }
        redraw
    }

    fn plugin_removed(&mut self, host: &mut Host, window: WindowKey, removal: Removal) {
        let Removal { id, outcome } = removal;
        if let Err(error) =
            preferences::of_mut(host).and_then(|preferences| picker::unpin(preferences, &id))
        {
            report(&format!("couldn't unpin {id}: {error}"));
        }
        if let RemovalOutcome::StillRunning { name, reason } = outcome {
            if let Some(picker) = &mut self.picker {
                picker.reload_pins(preferences::of(host));
            }
            let message = if matches!(reason, achart_desktop::UnloadError::Needed(_)) {
                "needed until quit"
            } else {
                "active until quit"
            };
            self.notices
                .show_passing(window, &format!("{name} {message}"));
            return;
        }
        self.rebuild_keymap(host);
        // A picker behind the manager may still list entries from the closed catalog.
        self.close_picker(host);
        if let RemovalOutcome::LeftChart(name) = outcome {
            self.toasts.edited(
                window,
                format!("{name} removed"),
                self.content_revision(host),
            );
            self.notices
                .show_passing(window, &format!("{name} removed from chart"));
        }
    }

    /// Ends the install whose load `loaded` reports, if an install began it, and says whether
    /// the windows should draw again. A plugin that loaded brings its commands into the keymap
    /// and its catalog into the open picker. The window that showed Installing shows how it
    /// ended, if it's still open, and Installing again after it while another install it shows
    /// compiles.
    pub(crate) fn install_finished(&mut self, host: &mut Host, loaded: &PluginLoaded) -> bool {
        let Some(ended) = self.trust.install_ended(host, loaded) else {
            return false;
        };
        let ok = ended.loaded;
        if ok {
            self.rebuild_keymap(host);
            if let Some(picker) = &mut self.picker {
                picker.plugin_loaded(host, &loaded.plugin);
            }
        }
        if let Some(window) = ended
            .window
            .filter(|&window| self.windows.window(window).is_some())
        {
            if !self.trust.installs_in(window) {
                self.notices.take_down(window);
            }
            self.show_install_ended(window, ok);
        }
        true
    }

    /// Ends the install of a drawing tool, which loads at once, and shows in `window` how it went.
    /// A tool that `loaded` joins the keymap and the shell's rail.
    fn tool_installed(&mut self, host: &mut Host, window: WindowKey, loaded: bool) {
        if loaded {
            self.rebuild_keymap(host);
        }
        self.show_install_ended(window, loaded);
    }

    /// Shows in `window` whether the plugin it installed `loaded`.
    fn show_install_ended(&mut self, window: WindowKey, loaded: bool) {
        let label = if loaded {
            "Installed"
        } else {
            "Install failed"
        };
        self.notices.show_passing(window, label);
    }

    /// Shows in `window` that new grants restarted `plugin`'s nodes, as `regranted` says, with
    /// the Undo toast for the step that restarted them, and a notice if some didn't start and
    /// left the chart. Nothing shows if the plugin had no nodes, since no step was made.
    fn restarted(&mut self, host: &Host, window: WindowKey, plugin: &str, regranted: &Regranted) {
        if regranted.restarted.is_empty() && regranted.removed.is_empty() {
            return;
        }
        let name = host
            .manifest(plugin)
            .map_or(plugin, |manifest| manifest.display_name());
        self.toasts.edited(
            window,
            format!("{name} restarted"),
            self.content_revision(host),
        );
        if !regranted.removed.is_empty() {
            self.notices
                .show_passing(window, &format!("{name} removed from chart"));
        }
    }

    /// Applies `input` to the source picker, open in a window of `size`, carries out what it
    /// asks for, and says whether the windows should draw again. The app's `pin` command pins
    /// the picker's tab; every other key goes to the picker.
    fn picker_input(&mut self, host: &mut Host, input: &Input, size: LogicalSize<u32>) -> bool {
        let Some(picker) = &mut self.picker else {
            return false;
        };
        if let Input::Key(key) = input
            && let Some(command) = self.keymap.command_for(key)
            && command.owner == Owner::App
            && command.command == PIN
        {
            return picker.toggle_pin(host);
        }
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        let browsing = match input {
            Input::Key(key) => key.state != KeyState::Released,
            Input::Pointer(event) => matches!(event.action, PointerAction::Pressed(_)),
            Input::Wheel(_) => true,
            Input::Touch(event) => event.phase == TouchPhase::Started,
        };
        if browsing && self.linked.take().is_some() {
            picker.resume();
        }
        match picker.input(host, input, surface) {
            Response::Redraw(redraw) => return redraw,
            Response::Close => self.close_picker(host),
            Response::Open(entry) => match self.pick_for {
                PickFor::Chart => {
                    self.open_picked(host, &entry);
                }
                PickFor::Watchlist => self.add_picked(host, &entry),
            },
            Response::Review(plugin) => {
                // A trust screen sits above the palette and closes it. The picker stays open
                // under the prompt, and shows again when it closes.
                self.close_palette(host);
                if let Err(error) = self.trust.review(host, &plugin) {
                    report(&error);
                    if let Some(picker) = &mut self.picker {
                        picker.notice("Can't review");
                    }
                }
            }
        }
        true
    }

    /// Returns true if the selection opened or a lookup started. Wait for other sources
    /// before editing so another action can't join the symbol's undo step.
    fn open_picked(&mut self, host: &mut Host, picked: &Picked) -> bool {
        match Lookup::new(host, &self.windows, picked) {
            Ok(Some(lookup)) => {
                if let Some(picker) = &mut self.picker {
                    picker.pause();
                }
                self.linked = Some(lookup);
                true
            }
            Ok(None) => {
                let opened = self.open_entry(host, picked, &BTreeMap::new());
                self.finish_pick(host, picked, opened)
            }
            Err(error) => self.finish_pick(host, picked, Err(error)),
        }
    }

    /// Opens `picked`, and `matches` on the charts linked to its own ([`charts::open`]). What those
    /// charts own of a removed plugin is there for the edit ([`Self::with_kept`]): the source the
    /// entry replaces goes, and the indicators follow, in the same undo step.
    ///
    /// Returns whether it made a step, which it doesn't if the charts show the entry already.
    /// Building and unbuilding those nodes moves the graph's revision on by itself, so then an app
    /// setting edit stays the one to undo.
    fn open_entry(
        &mut self,
        host: &mut Host,
        picked: &Picked,
        matches: &BTreeMap<String, Entry>,
    ) -> Result<bool, charts::NotOpened> {
        // Asked first: a chart whose source is removed follows as one without a source.
        let linked = charts::linked(host.graph(), &self.windows, picked, matches)?;
        let mut all = vec![picked.chart];
        all.extend(linked.iter().map(|follower| follower.chart));
        let before = self.content_revision(host);
        let opened = self.with_kept(host, &all, |app, host| {
            let start = app.content_revision(host);
            charts::open(host, &mut app.windows, &app.bars, picked, &linked)
                .map(|kept| kept && app.content_revision(host) != start)
        });
        let revision = self.content_revision(host);
        if !matches!(opened, Ok(true))
            && let Some(undo) = &mut self.pref_undo
        {
            undo.follow(before, revision);
        }
        opened
    }

    /// Poll the other catalogs without keeping an undo group open between frames.
    fn step_linked(&mut self, host: &mut Host, now: Timestamp) {
        let Some(mut lookup) = self.linked.take() else {
            return;
        };
        let result = match lookup.ready(host, now) {
            Ok(false) => {
                self.linked = Some(lookup);
                return;
            }
            Ok(true) => self.open_entry(host, &lookup.picked, &lookup.matches),
            Err(error) => Err(error),
        };
        if self.picker.is_none() {
            host.close_catalogs();
        }
        self.finish_pick(host, &lookup.picked, result);
    }

    /// Show the error where the selection came from, or close the picker and offer Undo.
    fn finish_pick(
        &mut self,
        host: &mut Host,
        picked: &Picked,
        result: Result<bool, charts::NotOpened>,
    ) -> bool {
        let edited = match result {
            Ok(edited) => edited,
            Err(error) => {
                report(&format!(
                    "couldn't open {} from {}: {error}",
                    picked.entry.id, picked.plugin
                ));
                if let Some(picker) = &mut self.picker {
                    picker.notice(error.label());
                } else if self.windows.window(picked.window).is_some() {
                    self.notices.show_passing(picked.window, error.label());
                }
                return false;
            }
        };
        self.close_picker(host);
        // Another chart may have been clicked while the source was asked.
        if self
            .windows
            .window(picked.window)
            .and_then(ChartWindow::focus)
            == Some(picked.chart)
        {
            self.choose_account(host, picked.window);
        }
        if edited {
            self.show_undo_toast(host, picked.window);
        }
        true
    }
}

/// What [`AChart::walk_with_tidying`] walked.
#[derive(Debug, Default)]
struct UsersStep {
    /// The steps of the graph's history, with those in which the app tidied up.
    steps: usize,
    /// Whether they only changed what charts say their timeframe is ([`charts::only_renamed`]).
    only_names: bool,
}

/// The name of the step that a redo would make now, unless the app made it to tidy up. After an undo
/// that is the step it took back.
fn users_label(graph: &Graph) -> Option<String> {
    let label = graph.redo_label().filter(|&label| label != sources::TIDY);
    label.map(str::to_owned)
}

impl MultiWindowApp for AChart {
    fn before_step(&mut self, host: &mut Host, now: Timestamp) -> Result<(), DesktopError> {
        // The app keeps no journal yet, so it drops each step's to keep memory flat.
        drop(host.take_journal());
        self.tell_closed(host);
        // Every source, the sample and those entries opened, decides at each step whether it
        // has something to do, such as a bar to add or a reconnect whose wait is over.
        for source in charts::sources(host.graph()) {
            host.graph_mut().wake(source);
        }
        if self.linked.is_some() {
            self.step_linked(host, now);
        } else if let Some(picker) = &mut self.picker {
            picker.step(host, now);
        }
        self.step_palette(host, now);
        // An undo past a restore can leave a source without its owner. Giving it one is an edit, so
        // it waits until there's nothing to redo, which an edit would drop.
        if !host.graph().can_redo() && !self.palette.layer.is_previewing() {
            sources::settle(host, &[]);
        }
        self.quote_watchlist(host, now);
        self.sync_toggles(host);
        self.sync_prices(host);
        self.sync_indicators(host);
        self.sync_chart_type(host);
        self.sync_paper(host);
        self.follow_market(host, now);
        self.notices.step(now, host.graph(), host.series());
        let revision = self.content_revision(host);
        self.toasts.step(now, revision);
        // A preview is the palette's until Add, so an autosave waits for it to end, and the
        // clock keeps running: the first step after saves.
        if let Some(saver) = self
            .saver
            .as_mut()
            .filter(|_| !self.palette.layer.is_previewing())
        {
            saver.content_is(revision);
            match saver.autosave(host, &self.windows, now) {
                // The work is saved, so the next close saves again rather than quit without it.
                Ok(true) => self.close_save_failed = false,
                Ok(false) => {}
                Err(error) => report(&format!(
                    "couldn't autosave the workspace in {}: {error}",
                    saver.folder.display()
                )),
            }
            self.add_recent_if_kept();
        }
        self.failures.stepping();
        Ok(())
    }

    fn plugin_loaded(
        &mut self,
        host: &mut Host,
        loaded: PluginLoaded,
    ) -> Result<bool, DesktopError> {
        Ok(self.install_finished(host, &loaded))
    }

    fn windows(&self) -> Vec<(WindowKey, String)> {
        self.windows
            .keys()
            .into_iter()
            .map(|key| (key, TITLE.into()))
            .collect()
    }

    /// Where the window opens: where it was when the workspace was saved (engine #334).
    fn frame(&self, window: WindowKey) -> WindowFrame {
        self.windows.frame(window)
    }

    /// Keeps the window's new size and position for the next save. Moving a window is saved
    /// with the workspace but isn't an undo step.
    fn frame_changed(&mut self, window: WindowKey, frame: WindowFrame) {
        self.windows.set_frame(window, frame);
    }

    fn input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> Result<bool, DesktopError> {
        if self.trust.is_open() {
            // The screen takes every window's input, so nothing around it can be clicked, but
            // only the window it's drawn in reaches it, where its controls are.
            return Ok(self.trust_in(window) && self.trust_input(host, window, input, size));
        }
        if self.dialogs.is_open() {
            return Ok(self
                .dialogs
                .input(input, &self.theme, size, host.measurer())
                .redraw);
        }
        if let Some(redraw) = self.route_to_palette(host, window, input) {
            return Ok(redraw);
        }
        if self.settings_in(window) {
            return Ok(self.settings_input(host, window, input, size));
        }
        if self.picker_in(window) {
            let redraw = self.picker_input(host, input, size);
            self.sync_toggles(host);
            return Ok(redraw);
        }
        // A toast whose step an edit has since followed walks nothing.
        self.toasts.follow(self.content_revision(host));
        let Some(input) = self.past_toast(host, window, input, size) else {
            return Ok(true);
        };
        let input = input.as_ref();
        // Reserved chords, the shell and charts see the event first; a bound keymap command runs
        // only when none of them used the key.
        self.latest_input = Some((window, size));
        let drawings = tools::drawing_count(host);
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        let routed = self.keep_closed(host, |app, host| {
            app.windows.input(host, window, input, size)
        })?;
        self.offer_drawing_back(host, window, input, drawings);
        self.see_press(host, window, input, chart);
        let shell_redraw = self.handle_shell_effects(host);
        let key_redraw = match input {
            Input::Key(key) if !routed.used => {
                self.run_key_command(host, window, key) || tools::drop_on_escape(host, key)
            }
            Input::Key(_) | Input::Pointer(_) | Input::Wheel(_) | Input::Touch(_) => false,
        };
        // A toast the pointer moved onto or off, or that a walk just showed, draws again.
        let toast = self.toasts.take_changed();
        Ok(routed.redraw || shell_redraw || key_redraw || toast)
    }

    fn text(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        event: TextEvent,
    ) -> Result<bool, DesktopError> {
        // Trust screens sit above settings and take all input first (docs/SETTINGS.md §1).
        if self.trust.is_open() {
            let redraw = self.trust_in(window) && self.trust.text(host, &event, &self.theme);
            if let Some(request) = self.trust.take_bundled_request() {
                self.change_bundled(host, window, request);
            }
            return Ok(redraw);
        }
        if self.dialogs.is_open() {
            return Ok(false);
        }
        if let Some(redraw) = self.route_text_to_palette(host, window, &event) {
            return Ok(redraw);
        }
        if self.settings_in(window) {
            return Ok(self.settings_text(host, window, &event));
        }
        if self.picker_in(window) {
            return Ok(false);
        }
        let routed = self.keep_closed(host, |app, host| app.windows.text(host, window, event));
        let shell_redraw = self.handle_shell_effects(host);
        Ok(routed.redraw || shell_redraw)
    }

    fn cursor(&self, window: WindowKey) -> Cursor {
        // Trust screens sit above settings.
        if self.trust.is_open() {
            return if self.trust_in(window) {
                self.trust.cursor()
            } else {
                Cursor::Arrow
            };
        }
        if self.dialogs.is_open() {
            return Cursor::Arrow;
        }
        if self.palette.layer.window() == Some(window) {
            return self.palette.layer.cursor();
        }
        if let Some(settings) = self.settings_for(window) {
            return settings.cursor();
        }
        if self.picker_in(window) {
            return Cursor::Arrow;
        }
        self.windows.cursor(window)
    }

    fn text_area(&self, host: &Host, window: WindowKey) -> Option<TextArea> {
        // Trust screens sit above settings.
        if self.trust.is_open() {
            return if self.trust_in(window) {
                self.trust.text_area()
            } else {
                None
            };
        }
        if self.dialogs.is_open() {
            return None;
        }
        if self.palette.layer.window() == Some(window) {
            return self.palette.layer.text_area();
        }
        if let Some(settings) = self.settings_for(window) {
            return settings.text_area();
        }
        if self.picker_in(window) {
            return None;
        }
        self.windows.text_area(host, window)
    }

    fn take_title_bar_press(&mut self, window: WindowKey) -> bool {
        self.windows.take_title_bar_press(window)
    }

    fn delivered(&mut self, host: &mut Host) -> Result<bool, DesktopError> {
        self.failures.delivered();
        self.hold_failed(host);
        self.drop_failed_preview(host);
        let received = self.receive(host);
        let heard = self.hear_watchlist(host);
        let quoted = self.show_quotes(host);
        let accounts = self.show_accounts(host);
        let shell_changed = self.windows.follow_shell(host);
        let picked = self.picker.as_mut().is_some_and(Picker::take_changed);
        let noticed = self.notices.take_changed();
        let toasted = self.toasts.take_changed();
        let paletted = self.palette.take_redraw();
        let logged = self.trust.read_log(host);
        Ok(received
            || heard
            || quoted
            || accounts
            || shell_changed
            || picked
            || noticed
            || toasted
            || paletted
            || logged)
    }

    fn draw(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Result<Vec<Command>, DesktopError> {
        self.leave_covered(host, window, size)?;
        let mut commands = self.windows.draw_window(host, window, size, &self.theme)?;
        if self.settle_keyboard(host, window) {
            commands = self.windows.draw_window(host, window, size, &self.theme)?;
        }
        let mut problems = host.series_mut().take_problems();
        problems.retain(|problem| !is_removal(host, problem));
        self.notices.add(host.graph(), window, &problems);
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        let foot = Foot {
            surface,
            above: self.clear_of_chart(host, window),
            measure: host.measurer(),
        };
        commands.extend(if self.loading_in(window) {
            Notices::draw_label("Loading", foot)
        } else {
            self.notices.draw(window, foot)
        });
        let above = self.toast_above(host, window);
        let bars = self.shell_bars(host, window);
        if let Some(picker) = &self.picker
            && picker.window == window
        {
            commands.extend(draw::draw(&picker.view(), surface).commands);
        }
        if let Some(settings) = &mut self.settings
            && settings.window == window
        {
            let env = SettingsEnv::new(host, &self.theme, &self.app_choices, bars);
            if let Some((id, rect)) = settings.preview(env, size)
                && let Some(shown) = self.windows.window(window)
                && let Some(view) = shown.view(id)
                && let Some(chart) = shown.layout().and_then(|layout| layout.chart(id))
            {
                let theme = self.windows.theme(window).unwrap_or(&self.theme);
                settings.draw_preview(host, (view, id, chart), rect, theme)?;
            }
            let env = SettingsEnv::new(host, &self.theme, &self.app_choices, bars);
            commands.extend(settings.draw(env, size));
        }
        // Toast renders above settings so Undo stays visible and clickable (docs/SETTINGS.md §10).
        let foot = Foot {
            surface,
            above,
            measure: host.measurer(),
        };
        commands.extend(self.toasts.draw(window, foot));
        commands.extend(self.draw_palette(host, window, size));
        commands.extend(
            self.dialogs
                .draw(&self.theme, size, host.measurer())
                .commands,
        );
        commands.extend(self.draw_manager(host, (window, size), above));
        Ok(commands)
    }

    /// Closing a window that isn't the last closes it; the next autosave drops it from the
    /// workspace. Closing the last one saves the workspace first, because the app quits with
    /// it, unless the app saves nothing this run. If that save fails, the window stays open and
    /// the error is reported, and the very next close of the last window quits without saving. A
    /// save or another close in between starts over, so a later close saves again.
    fn close_requested(&mut self, host: &mut Host, window: WindowKey) -> Result<(), DesktopError> {
        // Closing a window is an edit, which the palette's preview mustn't hold: the palette
        // closes with its own window, and takes its preview back before another closes.
        if self.palette.layer.window() == Some(window) {
            self.close_palette(host);
        } else {
            self.before_outside_edit(host);
        }
        if self.picker_in(window) {
            self.close_picker(host);
        }
        if self.settings_in(window) {
            self.settings = None;
        }
        let last = self.windows.keys() == [window];
        if !last {
            self.close_save_failed = false;
            let charts = self.windows.shown_charts(window);
            self.with_kept(host, &charts, |app, host| app.close(host, window));
            return Ok(());
        }
        if self.close_save_failed {
            self.close(host, window);
            return Ok(());
        }
        self.prepare_save(host);
        let Some(saver) = &mut self.saver else {
            self.close(host, window);
            return Ok(());
        };
        match saver.save(host, &self.windows) {
            Ok(()) => {
                self.add_recent_if_kept();
                self.close(host, window);
            }
            Err(error) => {
                report(&format!(
                    "couldn't save the workspace in {}: {error}. The window stays open; close \
                     it again to quit without saving",
                    saver.folder.display()
                ));
                self.close_save_failed = true;
            }
        }
        Ok(())
    }

    /// Saves the workspace when the app ends with windows open, as Quit in the macOS app menu
    /// does without closing them first. The process may end when this returns, so a failed save
    /// is reported here.
    fn exiting(
        &mut self,
        host: &mut Host,
        _failure: Option<&DesktopError>,
    ) -> Result<(), DesktopError> {
        if let Err(error) = self.save_leaving(host) {
            report(&error);
        }
        Ok(())
    }

    fn focused(&mut self, host: &mut Host, window: WindowKey, focused: bool) -> bool {
        self.windows.set_focused(host, window, focused)
    }

    fn theme(&self) -> Option<&Theme> {
        Some(&self.theme)
    }

    /// The engine also calls this for the first window, whatever the mode, so a mode the app
    /// already follows changes nothing.
    fn system_mode_changed(&mut self, mode: Mode) -> bool {
        if mode == self.system_mode {
            return false;
        }
        self.system_mode = mode;
        if self.appearance.mode != ModeSetting::System {
            return false;
        }
        self.rebuild_theme();
        true
    }

    fn window_theme(&self, window: WindowKey) -> Option<&Theme> {
        self.windows.theme(window).or(Some(&self.theme))
    }

    /// A source that fails shouldn't close the app: the user sees the last bars it made, and
    /// the graph tries it again at the next step.
    fn step_failed(&mut self, error: DesktopError) -> Result<(), DesktopError> {
        if let Some(message) = self.failures.failed(error.to_string()) {
            report(&message);
        }
        self.note_failed(&error);
        self.palette.stepped = Err(error);
        Ok(())
    }
}

/// Saves `choice` as the shell in the host's preferences, or reports why it couldn't.
fn save_shell_choice(host: &mut Host, choice: &ShellChoice) {
    if let Err(error) = preferences::of_mut(host)
        .and_then(|preferences| choice.save(preferences, &crate::SETTINGS.to_schema()))
    {
        report(&format!("couldn't save the shell choice: {error}"));
    }
}

/// Takes back the graph's last step, or makes the last one taken back again, as `walk` says,
/// with any change the step made to your defaults in the host's preferences (engine #615,
/// #661).
fn walk_once(host: &mut Host, walk: Walk) -> Result<Walked, PreferencesUndoError> {
    match walk {
        Walk::Undo => host.undo_with_preferences(),
        Walk::Redo => host.redo_with_preferences(),
    }
}

/// Saves the workspace, and knows whether the graph, the windows or any running shell's state
/// changed since the last save.
#[derive(Debug)]
pub(crate) struct Saver {
    /// The workspace's folder.
    pub(crate) folder: PathBuf,
    /// What the last save or the open held. `None` if the workspace was never saved, so the
    /// first autosave writes it.
    saved: Option<Saved>,
    /// When the last autosave was due, or when the app first stepped.
    last_due: Option<Timestamp>,
    /// For a [tentative](Self::tentative) saver the user hasn't changed the workspace of yet:
    /// the graph's revision, the windows and the shell states at the start. `None` once a save
    /// writes it.
    untouched: Option<Saved>,
    /// Whether a save just wrote a tentative workspace for the first time, which
    /// [`take_kept`](Self::take_kept) tells once.
    kept: bool,
    /// The graph's revision less the palette's previews, once the app has said it.
    content: Option<u64>,
    /// The paper accounts that the last save or the open held and that haven't gone since.
    accounts: Vec<NodeId>,
    /// When an [`autosave`](Self::autosave) last tried to save a new one, until a save works.
    tried_account: Option<Timestamp>,
}

/// What `host` runs now with `windows`, as a save would hold it, at the revision `content` if the app
/// gave one, once the running shell has snapshotted its state.
fn snapshot(host: &mut Host, windows: &Windows, content: Option<u64>) -> Saved {
    // Asks the running shell to snapshot its state; returns whether its bytes changed.
    let _shell_changed = host.save_shell_state();
    Saved {
        revision: content.unwrap_or_else(|| host.graph().revision()),
        windows: windows.saved(),
        shells: host.shell_states().clone(),
    }
}

/// What a save held: the graph's revision, the windows and the shell states.
///
/// The graph's [`revision`](achart_core::Graph::revision) changes with every edit that changes
/// what it saves, so comparing it costs nothing however large the graph grows. The windows and
/// shell states are a few kilobytes at most, so they are kept and compared whole, as engine
/// ADR 0066 suggests.
#[derive(Debug, PartialEq)]
struct Saved {
    revision: u64,
    windows: Vec<SavedWindow>,
    shells: BTreeMap<String, Vec<u8>>,
}

impl Saved {
    /// Whether `self` and `other` hold the same, but for the windows' frames.
    fn same_but_frames(&self, other: &Self) -> bool {
        let unplaced = |window: &SavedWindow| SavedWindow {
            frame: WindowFrame::NONE,
            ..window.clone()
        };
        self.revision == other.revision
            && self.shells == other.shells
            && self.windows.len() == other.windows.len()
            && self
                .windows
                .iter()
                .zip(&other.windows)
                .all(|(one, two)| unplaced(one) == unplaced(two))
    }
}

impl Saver {
    /// A saver for the workspace in `folder`, from which the host opened the graph it runs and
    /// `windows`, as [`Opened`](achart_desktop::Opened) gave them. Nothing needs autosaving
    /// until the graph, the windows or the shell state changes.
    pub(crate) fn new(folder: PathBuf, host: &Host, windows: Vec<SavedWindow>) -> Self {
        Self {
            folder,
            saved: Some(Saved {
                revision: host.graph().revision(),
                windows,
                shells: host.shell_states().clone(),
            }),
            last_due: None,
            untouched: None,
            kept: false,
            content: None,
            accounts: broker::brokers(host).collect(),
            tried_account: None,
        }
    }

    /// A saver for a workspace that was never saved, which the first autosave writes.
    pub(crate) fn unsaved(folder: PathBuf) -> Self {
        Self {
            folder,
            saved: None,
            last_due: None,
            untouched: None,
            kept: false,
            content: None,
            accounts: Vec::new(),
            tried_account: None,
        }
    }

    /// A saver for the new workspace of a fallback run, in a `default N` it made because other
    /// runs held the others. It writes nothing until the user changes the graph, the windows or
    /// a shell's state past the start's repair, as the host runs them now with `windows`, so a
    /// run the user only looks at leaves nothing behind. Where the windows are doesn't count: the
    /// system places each one as it opens. Once the shell starts,
    /// [`shell_started`](Self::shell_started) takes its state again.
    pub(crate) fn tentative(folder: PathBuf, host: &mut Host, windows: &Windows) -> Self {
        Self {
            untouched: Some(snapshot(host, windows, None)),
            ..Self::unsaved(folder)
        }
    }

    /// The shell has started, with its own layout state: a [tentative](Self::tentative) saver
    /// that is still untouched takes the start's state again, with `windows`, so the shell's
    /// first snapshot isn't taken for a change the user made.
    pub(crate) fn shell_started(&mut self, host: &mut Host, windows: &Windows) {
        if self.untouched.is_some() {
            self.untouched = Some(snapshot(host, windows, None));
        }
    }

    /// Whether the saver is [tentative](Self::tentative) and hasn't written yet.
    pub(crate) fn is_tentative(&self) -> bool {
        self.untouched.is_some()
    }

    /// Whether the saver is [tentative](Self::tentative) and `current` is as the workspace
    /// started but for where its windows are: the system places a new window, and the user may
    /// move one to look, which isn't a change worth keeping a folder for.
    fn is_untouched(&self, current: &Saved) -> bool {
        self.untouched
            .as_ref()
            .is_some_and(|untouched| untouched.same_but_frames(current))
    }

    /// Whether a save wrote the tentative workspace for the first time since the last call, so
    /// it now belongs in the recent list.
    pub(crate) fn take_kept(&mut self) -> bool {
        std::mem::take(&mut self.kept)
    }

    /// Says that the graph is at `revision` once the palette's previews don't count
    /// ([`AChart::content_revision`]), before each save. A saver that isn't told goes by the
    /// graph's own.
    pub(crate) fn content_is(&mut self, revision: u64) {
        self.content = Some(revision);
    }

    /// Saves the graph, `windows` and any running shell's layout state. A
    /// [tentative](Self::tentative) saver writes nothing while the workspace is as it started.
    ///
    /// # Errors
    ///
    /// If the workspace can't be written. The last save stays as it was.
    pub(crate) fn save(
        &mut self,
        host: &mut Host,
        windows: &Windows,
    ) -> Result<(), WorkspaceError> {
        let saved = snapshot(host, windows, self.content);
        if self.is_untouched(&saved) {
            return Ok(());
        }
        host.save_workspace(&self.folder, &saved.windows)?;
        self.saved = Some(saved);
        self.accounts = broker::brokers(host).collect();
        self.tried_account = None;
        if self.untouched.take().is_some() {
            self.kept = true;
        }
        Ok(())
    }

    /// Saves if an autosave is due at `now` and the graph, `windows` or shell state changed since
    /// the last save. The first call only starts the clock. Returns whether it saved.
    ///
    /// A new paper account is saved at once: its broker saves each order before it answers, and an
    /// account that a crash took would leave those behind. If that fails, it is tried again
    /// [every few seconds](ACCOUNT_AGAIN).
    ///
    /// # Errors
    ///
    /// As [`save`](Self::save). The next autosave tries again, or an earlier one for a new account.
    pub(crate) fn autosave(
        &mut self,
        host: &mut Host,
        windows: &Windows,
        now: Timestamp,
    ) -> Result<bool, WorkspaceError> {
        let accounts: Vec<_> = broker::brokers(host).collect();
        // One that an undo took and a redo brings back is new again.
        self.accounts.retain(|it| accounts.contains(it));
        let is_new = accounts.iter().any(|it| !self.accounts.contains(it));
        let tried = self.tried_account;
        let new_account =
            is_new && tried.is_none_or(|last| now.0.abs_diff(last.0) >= ACCOUNT_AGAIN);
        let since = self.last_due.map(|last| now.0.saturating_sub(last.0));
        let is_due = since.is_some_and(|since| since >= AUTOSAVE_EVERY);
        if since.is_none() || is_due {
            self.last_due = Some(now);
        }
        if !is_due && !new_account {
            return Ok(false);
        }
        if is_new {
            self.tried_account = Some(now);
        }
        let current = snapshot(host, windows, self.content);
        if self.saved.as_ref() == Some(&current) || self.is_untouched(&current) {
            return Ok(false);
        }
        self.save(host, windows)?;
        Ok(true)
    }
}

/// The steps that failed, so a failure that repeats at every step is reported once.
#[derive(Debug, Default)]
pub(crate) struct Failures {
    /// The last failure reported, until a step succeeds.
    last: Option<String>,
    /// Whether a step started and hasn't failed yet.
    stepping: bool,
}

impl Failures {
    /// A step starts.
    pub(crate) fn stepping(&mut self) {
        self.stepping = true;
    }

    /// The step failed with `message`. Returns the message if it should be reported: it
    /// differs from the last failure, or a step succeeded since.
    pub(crate) fn failed(&mut self, message: String) -> Option<String> {
        self.stepping = false;
        if self.last.as_ref() == Some(&message) {
            return None;
        }
        self.last = Some(message.clone());
        Some(message)
    }

    /// The bus delivered. After a step that didn't fail, the next failure is reported again.
    pub(crate) fn delivered(&mut self) {
        if self.stepping {
            self.stepping = false;
            self.last = None;
        }
    }
}

#[cfg(test)]
mod install_tests;
#[cfg(test)]
pub(crate) mod tests;
