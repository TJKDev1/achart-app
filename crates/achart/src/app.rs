//! What AChart does in its windows while it runs.

mod settings;

use std::collections::BTreeMap;
use std::path::PathBuf;

use achart_chart::ChartView;
use achart_core::{ChartId, Timestamp, Walked};
use achart_desktop::{
    Appearance, ChartWindow, CommandRun, Cursor, DesktopError, Host, Keymap, LogicalSize,
    ModeSetting, MultiWindowApp, Owner, Preferences, PreferencesUndoError, Regranted,
    ReservedAction, SavedWindow, Scope, ShellEffect, Subject, TextArea, ThemeFiles, ThemeOptions,
    ThemeProblem, ThemeStack, WindowFrame, WindowKey, Windows, WorkspaceError, chord_from_text,
};
use achart_draw::Command;
use achart_draw::input::{Input, KeyEvent, TextEvent};
use achart_draw::theme::{LengthToken, Mode, Theme};
use achart_host::settings_schema::ToSchema;
use achart_host::{CommandFlags, Commands, Keybinding};

use crate::charts::{self, Bars, Picked};
use crate::notice::Notices;
use crate::picker::draw::{self, Surface};
use crate::picker::{self, Picker, Response};
use crate::report;
use crate::settings_ui::undo::PrefUndo;
use crate::settings_ui::{SettingsEnv, SettingsUi, SubjectOpen};
use crate::shell;
use crate::toast::{Pointed, Toasts, Walk, toast_height};
use crate::trust::Trust;
use crate::workspace;

/// The title of every AChart window.
pub(crate) const TITLE: &str = "AChart";

/// How long from one autosave to the next, in nanoseconds: five minutes. A crash loses at most
/// this much work.
pub(crate) const AUTOSAVE_EVERY: i64 = 5 * 60 * 1_000_000_000;

/// The app while it runs: its windows, how they draw, and the workspace it saves to.
#[derive(Debug)]
pub(crate) struct AChart {
    /// How a chart draws its source's bars.
    pub(crate) bars: Bars,
    pub(crate) windows: Windows,
    /// The theme, overlays and mode the user picked, which [`theme`](Self::theme) is built from.
    pub(crate) appearance: Appearance,
    /// Where the theme files are: `themes` and `theme.toml` beside the preferences, and the
    /// workspace's `theme.toml`.
    pub(crate) theme_files: ThemeFiles,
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
    /// The user's settings: the app's, such as the appearance and the picker's pins, their
    /// changes to the keybindings, which the keymap is built again with when a plugin is
    /// installed, and the plugins' sections, which are your defaults for a source's catalog
    /// and for the node an entry adds.
    pub(crate) preferences: Preferences,
    /// The source picker, while it's open.
    pub(crate) picker: Option<Picker>,
    /// The settings screen, while it's open (`docs/SETTINGS.md`, #16).
    pub(crate) settings: Option<SettingsUi>,
    /// The most recent app setting edit, which Undo walks outside the workspace graph.
    pub(crate) pref_undo: Option<PrefUndo>,
    /// The notice each window shows: a series problem, or one of the app's own.
    pub(crate) notices: Notices,
    /// The toast after an undo or a redo.
    pub(crate) toasts: Toasts,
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

/// The app's commands that turn something on or off, whose state the app sets with
/// [`AChart::sync_toggles`] so menus and the palette can mark them (engine ADR 0078).
const TOGGLES: &[&str] = &[PIN];

/// The app's commands, each with the chord it comes bound to, which the user can change in
/// `preferences.toml`. Each chord holds the primary modifier: Command on macOS, as its apps'
/// shortcuts do, and Control elsewhere.
pub(crate) fn commands() -> Commands {
    // Primary+Shift+X opens the extensions in other editors and browsers, Primary+O opens a
    // file, Primary+, opens settings, Primary+Z undoes and Primary+Shift+Z redoes in nearly every
    // app. Primary+P prints elsewhere; AChart has nothing to print, and pins only inside the
    // picker.
    let bound = [
        (PLUGINS, "Plugins", "primary+shift+x"),
        (OPEN, "Open", "primary+o"),
        (SETTINGS_CMD, "Settings", "primary+,"),
        (UNDO, "Undo", "primary+z"),
        (REDO, "Redo", "primary+shift+z"),
        (PIN, "Pin source", "primary+p"),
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
                    chord: chord_from_text(chord)?,
                    command: id.into(),
                })
            })
            .collect(),
        menu: Vec::new(),
    }
}

impl AChart {
    /// Builds an [`AChart`] on a fresh workspace in `folder` for unit tests.
    #[cfg(test)]
    pub(crate) fn new_for_test(folder: &std::path::Path) -> (Self, Host) {
        let mut host = crate::test_support::host_with_sample(folder);
        let preferences = Preferences::empty(folder.join("preferences.toml"));
        let bars = crate::test_support::bars();
        let (_, windows, _) = crate::start(&mut host, &preferences, folder, &bars).unwrap();
        let app = Self {
            bars,
            windows,
            appearance: Appearance::default(),
            theme_files: ThemeFiles::beside(preferences.path(), Some(folder)),
            system_mode: Mode::Dark,
            theme: Theme::new(Mode::Dark),
            theme_problems: Vec::new(),
            saver: Some(Saver::unsaved(folder.to_path_buf())),
            close_save_failed: false,
            failures: Failures::default(),
            trust: Trust::new(crate::installed::folder_in(folder), crate::bundled::table()),
            keymap: Keymap::default(),
            preferences,
            picker: None,
            settings: None,
            pref_undo: None,
            notices: Notices::default(),
            toasts: Toasts::default(),
        };
        (app, host)
    }

    /// Builds the keymap again from the app's commands, those of the plugins loaded on `host`,
    /// and the user's changes, and updates any running shell's `Installed` snapshot.
    pub(crate) fn rebuild_keymap(&mut self, host: &mut Host) {
        let app_commands = commands();
        self.keymap = Keymap::new(
            &app_commands,
            &host.bus().commands(),
            self.preferences.keys(),
        );
        host.shell_installed(&app_commands, &self.keymap, shell::RESERVED_COMMANDS);
    }

    /// Whether a trust screen is open and drawn in `window`.
    fn trust_in(&self, window: WindowKey) -> bool {
        self.trust.is_open() && self.trust_window() == Some(window)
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
        match self.windows.run_command(host, window, &command) {
            Ok(CommandRun::App) => self.run_command(host, window, &command.command),
            Ok(CommandRun::Shell { redraw }) => {
                let effects = self.handle_shell_effects(host);
                redraw || effects
            }
            Ok(CommandRun::Queued) => false,
            Err(error) => {
                report(&format!("couldn't run the command: {error}"));
                false
            }
        }
    }

    /// Applies every [`ShellEffect`] queued by the shell, the plain window bar or a reserved chord.
    pub(crate) fn handle_shell_effects(&mut self, host: &mut Host) -> bool {
        let mut redraw = false;
        for effect in self.windows.take_shell_effects() {
            redraw |= self.apply_shell_effect(host, effect);
        }
        redraw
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
            ShellEffect::RunCommand {
                window, command, ..
            } => self.run_command(host, window, &command),
            ShellEffect::PluginManager => self
                .trust_window()
                .is_some_and(|window| self.run_command(host, window, PLUGINS)),
            ShellEffect::OpenPalette {
                scope: None | Some(Scope::Symbols),
                ..
            } => self.open_picker(host),
            ShellEffect::ShellChanged(choice) => {
                if let Err(error) = choice.save(&mut self.preferences, &crate::SETTINGS.to_schema())
                {
                    report(&format!("couldn't save the shell choice: {error}"));
                }
                true
            }
            ShellEffect::Reserved {
                action: ReservedAction::Save,
                ..
            } => {
                self.save_workspace_now(host);
                false
            }
            ShellEffect::Reserved {
                window,
                action: ReservedAction::Settings,
            } => self.open_settings_full(host, window),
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
            // In-app install flow, command palette scopes beyond Symbols, and unconfigured
            // reserved actions (panic/shells) aren't wired yet.
            ShellEffect::Install
            | ShellEffect::OpenPalette { scope: Some(_), .. }
            | ShellEffect::Reserved { .. } => false,
        }
    }

    /// Gives a newly opened or split chart candles from `from`'s source or the sample source, and
    /// that source's symbol ([`charts::name_charts`]).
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
        let source = from
            .and_then(|parent| charts::source_of(host.graph(), parent))
            .or_else(|| workspace::sample_node(host));
        let Some(source) = source else {
            return;
        };
        if let Err(error) = charts::show_bars(host.graph_mut(), &self.bars, chart, &layout, source)
        {
            report(&format!("couldn't place candles on new chart: {error}"));
            return;
        }
        if let Err(error) = charts::name_charts(host, &[chart]) {
            report(&format!("couldn't name new chart: {error}"));
        }
    }

    /// Saves the workspace immediately, such as on the reserved save chord.
    fn save_workspace_now(&mut self, host: &mut Host) {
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

    /// Runs the app's command `command`, pressed in `window`, and says whether the windows
    /// should draw again.
    fn run_command(&mut self, host: &mut Host, window: WindowKey, command: &str) -> bool {
        match command {
            PLUGINS => {
                if let Err(error) = self.trust.open_manager(host) {
                    report(&format!("can't open the plugin manager: {error}"));
                    return false;
                }
                true
            }
            OPEN => self.open_picker(host),
            SETTINGS_CMD => self.open_settings_full(host, window),
            UNDO => self.walk(host, window, Walk::Undo),
            REDO => self.walk(host, window, Walk::Redo),
            // The picker takes its window's keys, so the command reaches it there.
            _ => false,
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
        let revision = host.graph().revision();
        if self.try_walk_preferences(host, window, walk, revision) {
            return true;
        }
        let before = self.windows.keys();
        let walked = match walk_once(host, &mut self.preferences, walk) {
            Ok(walked) => walked,
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                self.toasts.failed(window, walk, revision);
                return true;
            }
        };
        let Walked::Step { app_edits, .. } = walked else {
            return false;
        };
        self.lay_out(host, &app_edits);
        if self.windows.keys().is_empty() {
            match walk_once(host, &mut self.preferences, walk.back()) {
                Ok(Walked::Step { app_edits, .. }) => self.lay_out(host, &app_edits),
                Ok(_) => report("couldn't open the last window again: no step to walk back"),
                Err(error) => report(&format!("couldn't open the last window again: {error}")),
            }
            self.forget_gone(host, &before);
            return true;
        }
        self.forget_gone(host, &before);
        let shown_in = if self.windows.window(window).is_some() {
            Some(window)
        } else {
            self.trust_window()
        };
        if let Some(shown_in) = shown_in {
            self.toasts.walked(shown_in, walk, host.graph().revision());
        }
        true
    }

    /// Lays the windows out again after an undo or a redo that walked `app_edits`.
    fn lay_out(&mut self, host: &Host, app_edits: &[Vec<u8>]) {
        let _later_versions = self
            .windows
            .walked(host.graph(), app_edits, |_, _, _| ChartView::new());
    }

    /// Forgets what each window of `before` that is no longer open showed: its notice and its
    /// toast. Closes the picker if its window went or its chart did.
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
            .settings
            .as_ref()
            .is_some_and(|settings| !after.contains(&settings.window))
        {
            self.settings = None;
        }
    }

    /// Returns true if the active toast in `window` took the pointer event.
    fn handle_toast_pointer(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> bool {
        let Input::Pointer(event) = input else {
            return false;
        };
        let above = self.toast_above(window);
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        match self.toasts.pointer(window, event, surface, above) {
            Pointed::Passed => false,
            Pointed::Taken => {
                // Already redrawing here; drain the flag so the next input doesn't redraw twice.
                let _changed = self.toasts.take_changed();
                true
            }
            Pointed::Pressed(walk) => {
                self.walk(host, window, walk);
                // Already redrawing here; drain the flag so the next input doesn't redraw twice.
                let _changed = self.toasts.take_changed();
                true
            }
        }
    }

    /// How far above the foot of `window` its toast goes: clear of its notice, if it shows one.
    fn toast_above(&self, window: WindowKey) -> f32 {
        if self.notices.shows(window) {
            toast_height(&self.theme) + self.theme.length(LengthToken::SmallSpace)
        } else {
            0.0
        }
    }

    /// Opens the source picker on the chart that has the keyboard, at the tab of the source it
    /// shows, and says whether it opened. A picker open in another window closes first.
    pub(crate) fn open_picker(&mut self, host: &mut Host) -> bool {
        self.close_picker(host);
        let Some(key) = self.trust_window() else {
            return false;
        };
        let Some(chart) = self.windows.window(key).and_then(ChartWindow::focus) else {
            return false;
        };
        let graph = host.graph();
        let current = charts::source_of(graph, chart)
            .and_then(|node| graph.description(node))
            .map(|description| description.kind.clone());
        self.picker = Some(Picker::open(
            host,
            &self.preferences,
            key,
            chart,
            current.as_deref(),
        ));
        self.sync_toggles(host);
        true
    }

    /// Tells the host whether each of the app's [`TOGGLES`] is on. `pin` follows whether the
    /// picker's current tab is pinned, and has no state while the picker is closed. The host
    /// resends the commands only when a state changes.
    pub(crate) fn sync_toggles(&self, host: &mut Host) {
        let pinned = self.picker.as_ref().and_then(Picker::source_pinned);
        if host.command_state(None, PIN) != pinned {
            host.set_app_command_state(PIN, pinned);
        }
    }

    /// Closes the source picker, if it's open, and stops the catalogs it started.
    pub(crate) fn close_picker(&mut self, host: &mut Host) {
        if self.picker.take().is_some() {
            host.close_catalogs();
            self.sync_toggles(host);
        }
    }

    /// Closes `window`. The graph's window goes with it, with its charts and the sources and
    /// series they own, so the sources stop; one undo would open it again.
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
        if self.trust.take_loaded() {
            // The plugin may bring commands of its own.
            self.rebuild_keymap(host);
        }
        // The host applied the new grants at once and started the catalog again (engine #364).
        if let Some((plugin, regranted)) = self.trust.take_regranted() {
            if let Some(picker) = &mut self.picker {
                picker.regranted(&plugin, &regranted.catalog);
            }
            self.restarted(host, window, &plugin, &regranted);
        }
        if let Some(plugin) = self.trust.take_removed() {
            if let Err(error) = picker::unpin(&mut self.preferences, &plugin) {
                report(&format!("couldn't unpin {plugin}: {error}"));
            }
            if let Some(picker) = &mut self.picker {
                picker.reload_pins(&self.preferences);
            }
        }
        redraw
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
        self.toasts
            .edited(window, format!("{name} restarted"), host.graph().revision());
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
            return picker.toggle_pin(&mut self.preferences);
        }
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        match picker.input(host, &mut self.preferences, input, surface) {
            Response::Redraw(redraw) => return redraw,
            Response::Close => self.close_picker(host),
            Response::Open(entry) => self.open_picked(host, &entry),
            Response::Review(plugin) => {
                // The picker stays open under the prompt, and shows again when it closes.
                if let Err(error) = self.trust.review(host, &plugin) {
                    report(&error);
                    picker.notice("Can't review");
                }
            }
        }
        true
    }

    /// Opens `picked` on its chart and closes the picker, or shows why it didn't open.
    fn open_picked(&mut self, host: &mut Host, picked: &Picked) {
        match charts::open(
            host,
            &mut self.windows,
            &self.preferences,
            &self.bars,
            picked,
        ) {
            Ok(()) => self.close_picker(host),
            Err(error) => {
                report(&format!(
                    "couldn't open {} from {}: {error}",
                    picked.entry.id, picked.plugin
                ));
                if let Some(picker) = &mut self.picker {
                    picker.notice(error.label());
                }
            }
        }
    }
}

impl MultiWindowApp for AChart {
    fn before_step(&mut self, host: &mut Host, now: Timestamp) -> Result<(), DesktopError> {
        // The app keeps no journal yet, so it drops each step's to keep memory flat.
        drop(host.take_journal());
        // Every source, the sample and those entries opened, decides at each step whether it
        // has something to do, such as a bar to add or a reconnect whose wait is over.
        for source in charts::sources(host.graph()) {
            host.graph_mut().wake(source);
        }
        if let Some(picker) = &mut self.picker {
            picker.step(host, &self.preferences, now);
        }
        self.sync_toggles(host);
        self.notices.step(now, host.graph(), host.series());
        self.toasts.step(now, host.graph().revision());
        if let Some(saver) = &mut self.saver {
            match saver.autosave(host, &self.windows, now) {
                // The work is saved, so the next close saves again rather than quit without it.
                Ok(true) => self.close_save_failed = false,
                Ok(false) => {}
                Err(error) => report(&format!(
                    "couldn't autosave the workspace in {}: {error}",
                    saver.folder.display()
                )),
            }
        }
        self.failures.stepping();
        Ok(())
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
        if self.settings_in(window) {
            return Ok(self.settings_input(host, window, input, size));
        }
        if self.picker_in(window) {
            let redraw = self.picker_input(host, input, size);
            self.sync_toggles(host);
            return Ok(redraw);
        }
        // A toast whose step an edit has since followed walks nothing.
        self.toasts.follow(host.graph().revision());
        if self.handle_toast_pointer(host, window, input, size) {
            return Ok(true);
        }
        // Reserved chords, the shell and charts see the event first; a bound keymap command runs
        // only when none of them used the key.
        let routed = self.windows.input(host, window, input, size)?;
        let shell_redraw = self.handle_shell_effects(host);
        let key_redraw = match input {
            Input::Key(key) if !routed.used => self.run_key_command(host, window, key),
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
            return Ok(self.trust_in(window) && self.trust.text(host, &event, &self.theme));
        }
        if self.settings_in(window) {
            return Ok(self.settings_text(host, window, &event));
        }
        if self.picker_in(window) {
            return Ok(false);
        }
        let routed = self.windows.text(host, window, event);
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
        // Linked charts take a symbol only; loading it in their own sources is #27.
        let (changed, _symbols) = self.windows.receive(host);
        let shell_changed = self.windows.follow_shell(host);
        let picked = self.picker.as_mut().is_some_and(Picker::take_changed);
        let noticed = self.notices.take_changed();
        let toasted = self.toasts.take_changed();
        Ok(changed || shell_changed || picked || noticed || toasted)
    }

    fn draw(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Result<Vec<Command>, DesktopError> {
        let mut commands = self.windows.draw_window(host, window, size, &self.theme)?;
        let problems = host.series_mut().take_problems();
        self.notices.add(host.graph(), window, &problems);
        commands.extend(self.notices.draw(window, &self.theme, size));
        let above = self.toast_above(window);
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        if let Some(picker) = &self.picker
            && picker.window == window
        {
            commands.extend(draw::draw(&picker.view(), surface).commands);
        }
        if let Some(settings) = &mut self.settings
            && settings.window == window
        {
            let env = SettingsEnv {
                host,
                preferences: &self.preferences,
                theme: &self.theme,
            };
            commands.extend(settings.draw(env, size));
        }
        // Toast renders above settings so Undo stays visible and clickable (docs/SETTINGS.md §10).
        commands.extend(self.toasts.draw(window, surface, above));
        if self.trust_window() == Some(window) {
            commands.extend(self.trust.draw(&self.theme, size, host.measurer()));
        }
        Ok(commands)
    }

    /// Closing a window that isn't the last closes it; the next autosave drops it from the
    /// workspace. Closing the last one saves the workspace first, because the app quits with
    /// it, unless the app saves nothing this run. If that save fails, the window stays open and
    /// the error is reported, and the very next close of the last window quits without saving. A
    /// save or another close in between starts over, so a later close saves again.
    fn close_requested(&mut self, host: &mut Host, window: WindowKey) -> Result<(), DesktopError> {
        if self.picker_in(window) {
            self.close_picker(host);
        }
        if self.settings_in(window) {
            self.settings = None;
        }
        let last = self.windows.keys() == [window];
        if !last {
            self.close_save_failed = false;
            self.close(host, window);
            return Ok(());
        }
        if self.close_save_failed {
            self.close(host, window);
            return Ok(());
        }
        let Some(saver) = &mut self.saver else {
            self.close(host, window);
            return Ok(());
        };
        match saver.save(host, &self.windows) {
            Ok(()) => self.close(host, window),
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
        Ok(())
    }
}

/// Takes back the graph's last step, or makes the last one taken back again, as `walk` says,
/// with any change the step made to your defaults in `preferences` (engine #615).
fn walk_once(
    host: &mut Host,
    preferences: &mut Preferences,
    walk: Walk,
) -> Result<Walked, PreferencesUndoError> {
    match walk {
        Walk::Undo => host.undo_with_preferences(preferences),
        Walk::Redo => host.redo_with_preferences(preferences),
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
        }
    }

    /// A saver for a workspace that was never saved, which the first autosave writes.
    pub(crate) fn unsaved(folder: PathBuf) -> Self {
        Self {
            folder,
            saved: None,
            last_due: None,
        }
    }

    /// Saves the graph, `windows` and any running shell's layout state.
    ///
    /// # Errors
    ///
    /// If the workspace can't be written. The last save stays as it was.
    pub(crate) fn save(
        &mut self,
        host: &mut Host,
        windows: &Windows,
    ) -> Result<(), WorkspaceError> {
        let windows = windows.saved();
        // The host asks the running shell for its state as it saves (engine #309).
        host.save_workspace(&self.folder, &windows)?;
        self.saved = Some(Saved {
            revision: host.graph().revision(),
            windows,
            shells: host.shell_states().clone(),
        });
        Ok(())
    }

    /// Saves if an autosave is due at `now` and the graph, `windows` or shell state changed since
    /// the last save. The first call only starts the clock. Returns whether it saved.
    ///
    /// # Errors
    ///
    /// As [`save`](Self::save). The next autosave tries again.
    pub(crate) fn autosave(
        &mut self,
        host: &mut Host,
        windows: &Windows,
        now: Timestamp,
    ) -> Result<bool, WorkspaceError> {
        let Some(last) = self.last_due else {
            self.last_due = Some(now);
            return Ok(false);
        };
        if now.0.saturating_sub(last.0) < AUTOSAVE_EVERY {
            return Ok(false);
        }
        self.last_due = Some(now);
        // Asks the running shell for its state, to tell whether it changed since the last save.
        let _shell_changed = host.save_shell_state();
        let unchanged = self.saved.as_ref().is_some_and(|saved| {
            saved.revision == host.graph().revision()
                && saved.windows == windows.saved()
                && saved.shells == *host.shell_states()
        });
        if unchanged {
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
mod tests;
