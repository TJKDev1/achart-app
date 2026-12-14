//! What AChart does in its windows while it runs.

use std::path::PathBuf;

use achart_chart::ChartView;
use achart_core::{Timestamp, Walked};
use achart_desktop::{
    Appearance, ChartWindow, DesktopError, Host, Keymap, ModeSetting, MultiWindowApp, Owner,
    PhysicalSize, Preferences, SavedWindow, ThemeFiles, ThemeOptions, ThemeProblem, ThemeStack,
    WindowKey, Windows, WorkspaceError, chord_from_text,
};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::theme::{LengthToken, Mode, Theme};
use achart_host::{Commands, Keybinding};

use crate::charts::{self, Bars, Picked};
use crate::notice::Notices;
use crate::picker::draw::{self, Surface};
use crate::picker::{self, Picker, Response};
use crate::report;
use crate::toast::{Pointed, Toasts, Walk, toast_height};
use crate::trust::Trust;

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
    /// The plugins whose grants the user changed since the app started, which apply from the
    /// next start (engine #364).
    pub(crate) regranted: Vec<String>,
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
/// The app's command that pins or unpins the source picker's tab the user is on. It acts only
/// while the picker is open.
pub(crate) const PIN: &str = "pin";

/// The app's commands, each with the chord it comes bound to, which the user can change in
/// `preferences.toml`. Each chord holds the primary modifier: Command on macOS, as its apps'
/// shortcuts do, and Control elsewhere.
pub(crate) fn commands() -> Commands {
    // Primary+Shift+X opens the extensions in other editors and browsers, and Primary+O opens a
    // file, Primary+Z undoes and Primary+Shift+Z redoes in nearly every app. Primary+P prints
    // elsewhere; AChart has nothing to print, and pins only inside the picker.
    let bound = [
        (PLUGINS, "Plugins", "primary+shift+x"),
        (OPEN, "Open", "primary+o"),
        (UNDO, "Undo", "primary+z"),
        (REDO, "Redo", "primary+shift+z"),
        (PIN, "Pin source", "primary+p"),
    ];
    Commands {
        commands: bound
            .iter()
            .map(|&(id, title, _)| achart_host::Command {
                id: id.into(),
                title: title.into(),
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
    /// Builds the keymap again from the app's commands, those of the plugins loaded on `host`,
    /// and the user's changes.
    pub(crate) fn rebuild_keymap(&mut self, host: &Host) {
        self.keymap = Keymap::new(&commands(), &host.bus().commands(), self.preferences.keys());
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
                if let Err(error) = self.trust.open_manager() {
                    report(&format!("can't open the plugin manager: {error}"));
                    return false;
                }
                true
            }
            OPEN => self.open_picker(host),
            UNDO => self.walk(host, window, Walk::Undo),
            REDO => self.walk(host, window, Walk::Redo),
            // The picker takes its window's keys, so the command reaches it there.
            _ => false,
        }
    }

    /// Walks the workspace's undo history one step, `walk`, from a key or a toast in `window`,
    /// shows the toast for it, and says whether the windows should draw again. With nothing to
    /// walk, nothing happens.
    ///
    /// The step's app edits go through [`Windows::walked`] first, which lays the windows out
    /// again. The app records no app edits of its own yet, so any left over come from a later
    /// version of it, and it skips them.
    ///
    /// A step that would leave no window, such as the open of the only one in a workspace saved
    /// before its first window opened outside the history, is walked back at once, so the app
    /// never loses its last window to an undo. It counts as nothing to walk.
    fn walk(&mut self, host: &mut Host, window: WindowKey, walk: Walk) -> bool {
        let before = self.windows.keys();
        let walked = match walk_once(host, walk) {
            Ok(walked) => walked,
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                self.toasts.failed(window, walk, host.graph().revision());
                return true;
            }
        };
        let Walked::Step { app_edits } = walked else {
            return false;
        };
        self.lay_out(host, &app_edits);
        if self.windows.keys().is_empty() {
            match walk_once(host, walk.back()) {
                Ok(Walked::Step { app_edits }) => self.lay_out(host, &app_edits),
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
        let mut picker = Picker::open(host, &self.preferences, key, chart, current.as_deref());
        for plugin in &self.regranted {
            picker.mark_regranted(plugin);
        }
        self.picker = Some(picker);
        true
    }

    /// Closes the source picker, if it's open, and stops the catalogs it started.
    pub(crate) fn close_picker(&mut self, host: &mut Host) {
        if self.picker.take().is_some() {
            host.close_catalogs();
        }
    }

    /// Closes `window`. The graph's window goes with it, with its charts and the sources and
    /// series they own, so the sources stop; one undo would open it again.
    fn close(&mut self, host: &mut Host, window: WindowKey) {
        self.windows.close(host, window);
        self.notices.close(window);
        self.toasts.close(window);
    }

    /// Applies `input` to the open trust screen in a window of `size`, and says whether the
    /// windows should draw again. After a review that changed what a plugin may do, the
    /// picker says the change applies from the next start, until then. A removed plugin loses
    /// its pin.
    fn trust_input(&mut self, host: &mut Host, input: &Input, size: PhysicalSize<u32>) -> bool {
        let redraw = self.trust.input(host, input, &self.theme, size);
        if self.trust.take_loaded() {
            // The plugin may bring commands of its own.
            self.rebuild_keymap(host);
        }
        // The host can't change a loaded plugin's grants yet (engine #364), so its catalog
        // would start again with the old ones and answer as before.
        if let Some(plugin) = self.trust.take_regranted() {
            if let Some(picker) = &mut self.picker {
                picker.mark_regranted(&plugin);
            }
            if !self.regranted.contains(&plugin) {
                self.regranted.push(plugin);
            }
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

    /// Applies `input` to the source picker, open in a window of `size`, carries out what it
    /// asks for, and says whether the windows should draw again. The app's `pin` command pins
    /// the picker's tab; every other key goes to the picker.
    fn picker_input(&mut self, host: &mut Host, input: &Input, size: PhysicalSize<u32>) -> bool {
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
                if let Err(error) = self.trust.review(&plugin) {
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

    fn input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
        size: PhysicalSize<u32>,
    ) -> Result<bool, DesktopError> {
        if self.trust.is_open() {
            // The screen takes every window's input, so nothing around it can be clicked, but
            // only the window it's drawn in reaches it, where its controls are.
            if self.trust_window() != Some(window) {
                return Ok(false);
            }
            return Ok(self.trust_input(host, input, size));
        }
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.window == window)
        {
            return Ok(self.picker_input(host, input, size));
        }
        // A toast whose step an edit has since followed walks nothing.
        self.toasts.follow(host.graph().revision());
        if let Input::Pointer(event) = input {
            let above = self.toast_above(window);
            let surface = Surface {
                theme: &self.theme,
                size,
            };
            match self.toasts.pointer(window, event, surface, above) {
                Pointed::Passed => {}
                Pointed::Taken => return Ok(true),
                Pointed::Pressed(walk) => {
                    self.walk(host, window, walk);
                    return Ok(true);
                }
            }
        }
        if let Input::Key(key) = input {
            // A plugin's command goes out on the bus, and reaches its nodes at the next step.
            match self.keymap.press(key, host.bus()) {
                // A bound key runs its command only, and doesn't reach the chart.
                Ok(Some(command)) => {
                    let app_command =
                        (command.owner == Owner::App).then(|| command.command.clone());
                    return Ok(app_command.is_some_and(|id| self.run_command(host, window, &id)));
                }
                Ok(None) => {}
                Err(error) => {
                    report(&format!("couldn't run the command: {error}"));
                    return Ok(false);
                }
            }
        }
        // A toast the pointer moved onto or off draws again.
        let toast = self.toasts.take_changed();
        // The app has no panels yet, so the keymap above runs first and a key a chart doesn't
        // use goes nowhere else.
        let routed = self.windows.input(host, window, input, size)?;
        Ok(routed.redraw || toast)
    }

    fn delivered(&mut self, host: &mut Host) -> Result<bool, DesktopError> {
        self.failures.delivered();
        // Linked charts take a symbol only; loading it in their own sources is #27.
        let (changed, _symbols) = self.windows.receive(host);
        let picked = self.picker.as_mut().is_some_and(Picker::take_changed);
        let noticed = self.notices.take_changed();
        let toasted = self.toasts.take_changed();
        Ok(changed || picked || noticed || toasted)
    }

    fn draw(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        size: PhysicalSize<u32>,
    ) -> Result<Vec<Command>, DesktopError> {
        host.before_frame(&self.windows.shown_charts(window));
        let (graph, series) = host.draw_parts();
        let mut commands = self.windows.draw(graph, series, window, size)?;
        let problems = series.take_problems();
        self.notices.add(graph, window, &problems);
        commands.extend(self.notices.draw(window, &self.theme, size));
        let above = self.toast_above(window);
        let surface = Surface {
            theme: &self.theme,
            size,
        };
        commands.extend(self.toasts.draw(window, surface, above));
        if let Some(picker) = &self.picker
            && picker.window == window
        {
            commands.extend(draw::draw(&picker.view(), surface).commands);
        }
        if self.trust_window() == Some(window) {
            commands.extend(self.trust.draw(&self.theme, size));
        }
        Ok(commands)
    }

    /// Closing a window that isn't the last closes it; the next autosave drops it from the
    /// workspace. Closing the last one saves the workspace first, because the app quits with
    /// it, unless the app saves nothing this run. If that save fails, the window stays open and
    /// the error is reported, and the very next close of the last window quits without saving. A
    /// save or another close in between starts over, so a later close saves again.
    fn close_requested(&mut self, host: &mut Host, window: WindowKey) -> Result<(), DesktopError> {
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.window == window)
        {
            self.close_picker(host);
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

/// Takes back the graph's last step, or makes the last one taken back again, as `walk` says.
fn walk_once(host: &mut Host, walk: Walk) -> Result<Walked, achart_core::UndoError> {
    match walk {
        Walk::Undo => host.undo(),
        Walk::Redo => host.redo(),
    }
}

/// Saves the workspace, and knows whether the graph or the windows changed since the last save.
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

/// What a save held: the graph's revision and the windows.
///
/// The graph's [`revision`](achart_core::Graph::revision) changes with every edit that changes
/// what it saves, so comparing it costs nothing however large the graph grows. The windows are
/// a few kilobytes at most, so they are kept and compared whole, as engine ADR 0066 suggests.
#[derive(Debug, PartialEq)]
struct Saved {
    revision: u64,
    windows: Vec<SavedWindow>,
}

impl Saver {
    /// A saver for the workspace in `folder`, from which the host opened the graph it runs and
    /// `windows`, as [`Opened`](achart_desktop::Opened) gave them. Nothing needs autosaving
    /// until the graph or the windows change.
    pub(crate) fn new(folder: PathBuf, host: &Host, windows: Vec<SavedWindow>) -> Self {
        Self {
            folder,
            saved: Some(Saved {
                revision: host.graph().revision(),
                windows,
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

    /// Saves the graph and `windows`.
    ///
    /// # Errors
    ///
    /// If the workspace can't be written. The last save stays as it was.
    pub(crate) fn save(
        &mut self,
        host: &mut Host,
        windows: &Windows,
    ) -> Result<(), WorkspaceError> {
        let saved = Saved {
            revision: host.graph().revision(),
            windows: windows.saved(),
        };
        host.save_workspace(&self.folder, &saved.windows)?;
        self.saved = Some(saved);
        Ok(())
    }

    /// Saves if an autosave is due at `now` and the graph or `windows` changed since the last
    /// save. The first call only starts the clock. Returns whether it saved.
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
        let unchanged = self.saved.as_ref().is_some_and(|saved| {
            saved.revision == host.graph().revision() && saved.windows == windows.saved()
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
