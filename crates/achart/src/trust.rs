//! The app's trust screens: the permission prompt for installing or reviewing a plugin, the
//! plugin manager (engine ADR 0059) and first-start trust mark setup (VISION §3, #31).
//!
//! The engine draws the prompt and manager using the theme's tokens and the user's trust mark
//! from [`Host::trust_mark`]; the app draws setup itself. A screen covers every window and takes
//! their input while it's open, so nothing around it can be clicked.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use achart_chart::Clock;
use achart_desktop::{
    Approval, Cursor, Decision, Host, InstallError, InstalledPlugin, LogicalSize, ManagerRequest,
    PermissionPrompt, PluginFile, PluginFolder, PluginLoaded, PluginManager, Regranted, TextArea,
    UnloadError, WindowKey, monotonic_clock,
};
use achart_draw::input::{Input, TextEvent};
use achart_draw::text::Measure;
use achart_draw::theme::Theme;
use achart_draw::{Command, Rect};
use achart_host::manifest::Permission;
use achart_view::ZoneOffsets;

use crate::bundled::{Bundled, is_loaded, is_tool, tool_problem};
use crate::installed::is_bundled;
use crate::removal::rows::bundled_rows;
use crate::report;
use crate::trust_mark;
use crate::trust_mark::setup::{SetupOutcome, TrustMarkSetup};

/// The open trust screen, if any, and the folder where user plugins are installed.
#[derive(Debug)]
pub(crate) struct Trust {
    installs: PluginFolder,
    /// The bundled plugins, whose ids an install can't take.
    bundled: Vec<Bundled>,
    /// The folder of the bundled plugins' modules, which says what a removed one is.
    modules: PathBuf,
    /// What the user asked the manager to do with a bundled plugin, until
    /// [`take_bundled_request`](Self::take_bundled_request) asks.
    bundled_request: Option<ManagerRequest>,
    /// The size of the window the screen was last drawn in, which text events don't carry.
    size: LogicalSize<u32>,
    pub(crate) shown: Option<Shown>,
    /// The plugin whose load the last approved install or review began, until
    /// [`take_began`](Self::take_began) asks.
    began: Option<String>,
    /// The plugins whose install is compiling (engine #519), each with the window that shows
    /// it, which [`install_ended`](Self::install_ended) tells once it ends. `None` until
    /// [`take_began`](Self::take_began) says which window it is.
    installing: BTreeMap<String, Option<WindowKey>>,
    /// The window whose install a removal, or a new load that couldn't start, cancelled, until
    /// [`take_cancelled`](Self::take_cancelled) asks.
    cancelled: Option<WindowKey>,
    /// The plugin whose grants a review changed, and what applying them restarted, until
    /// [`take_regranted`](Self::take_regranted) asks.
    regranted: Option<(String, Regranted)>,
    /// The plugin the user removed, until [`take_removed`](Self::take_removed) asks.
    removed: Option<Removal>,
    /// How the last install of a drawing tool ended, `true` if the tool loaded, until
    /// [`take_tool_loaded`](Self::take_tool_loaded) asks. `None` if none ended since.
    tool_loaded: Option<bool>,
    manager_message: Option<&'static str>,
    /// Whether a copy of a plugin's log failed, until
    /// [`take_copy_failed`](Self::take_copy_failed) asks.
    copy_failed: bool,
    /// The time presses in the manager come at, by which it ignores the rest of a double click.
    pub(crate) clock: ManagerClock,
}

/// A clock that never goes back.
pub(crate) struct ManagerClock(Clock);

impl ManagerClock {
    /// A clock at `nanos` each time it is read.
    #[cfg(test)]
    pub(crate) fn at(nanos: impl Fn() -> u64 + 'static) -> Self {
        Self(std::rc::Rc::new(nanos))
    }

    fn now(&self) -> Duration {
        Duration::from_nanos((self.0)())
    }
}

impl fmt::Debug for ManagerClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ManagerClock")
    }
}

/// What happened to a plugin after its files were deleted.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Removal {
    pub(crate) id: String,
    pub(crate) outcome: RemovalOutcome,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RemovalOutcome {
    Stopped,
    /// The display name for the chart notice and Undo toast.
    LeftChart(String),
    /// The host refused to unload the plugin.
    StillRunning {
        name: String,
        reason: UnloadError,
    },
}

/// A trust screen.
#[derive(Debug)]
pub(crate) enum Shown {
    /// First-start setup screen where the user chooses and confirms their trust mark (#31).
    Setup {
        screen: Box<TrustMarkSetup>,
        /// Where confirmation writes `trust-mark.toml`.
        mark_path: PathBuf,
        /// A `--install <plugin.wasm>` path deferred until setup confirms.
        pending_install: Option<PathBuf>,
    },
    /// The permission prompt for installing `file`.
    Install {
        file: PluginFile,
        prompt: PermissionPrompt,
    },
    /// The permission prompt for reviewing the installed `file`. Once the user decides, the
    /// manager shows again if the review came `from` it.
    Review {
        file: PluginFile,
        prompt: PermissionPrompt,
        from: Origin,
    },
    Manager(Box<PluginManager>),
}

/// How an install's load ended, which [`Trust::install_ended`] returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ended {
    /// The window that showed the install, if the app still knows it.
    pub(crate) window: Option<WindowKey>,
    /// Whether the plugin loaded.
    pub(crate) loaded: bool,
}

/// Where a review was opened.
#[derive(Debug)]
pub(crate) enum Origin {
    /// The manager, which shows again as it was, such as on the plugin's page.
    Manager(Box<PluginManager>),
    /// The source picker, which shows again when the prompt closes.
    Picker,
}

impl Trust {
    /// No screen open yet, for plugins installed in `installs`, and the bundled `table`.
    pub(crate) fn new(installs: PluginFolder, table: Vec<Bundled>) -> Self {
        Self {
            installs,
            bundled: table,
            modules: PathBuf::new(),
            bundled_request: None,
            size: LogicalSize::new(0, 0),
            shown: None,
            began: None,
            installing: BTreeMap::new(),
            cancelled: None,
            regranted: None,
            removed: None,
            tool_loaded: None,
            manager_message: None,
            copy_failed: false,
            clock: ManagerClock(monotonic_clock()),
        }
    }

    /// These screens with the bundled plugins' modules in `modules`.
    pub(crate) fn with_modules(self, modules: PathBuf) -> Self {
        Self { modules, ..self }
    }

    /// The folder of the bundled plugins' modules.
    pub(crate) fn modules(&self) -> &Path {
        &self.modules
    }

    /// The folder of the plugins the user installed.
    pub(crate) fn installs(&self) -> &PluginFolder {
        &self.installs
    }

    /// The bundled plugins.
    pub(crate) fn bundled(&self) -> &[Bundled] {
        &self.bundled
    }

    /// Opens first-start trust mark setup, saving to `mark_path` on confirmation and then opening
    /// `pending_install` if `--install` was passed.
    pub(crate) fn open_setup(&mut self, mark_path: PathBuf, pending_install: Option<PathBuf>) {
        self.shown = Some(Shown::Setup {
            screen: Box::new(TrustMarkSetup::new()),
            mark_path,
            pending_install,
        });
    }

    /// Whether a screen is open.
    pub(crate) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Opens the permission prompt for installing the plugin at `path`, starting from what the
    /// user approved for an installed plugin with its id and showing `host`'s trust mark.
    ///
    /// # Errors
    ///
    /// Why the file can't be installed: it doesn't read, the app bundles a plugin with its id, or
    /// it's a drawing tool the app can't run ([`tool_problem`]).
    pub(crate) fn start_install(&mut self, host: &Host, path: &Path) -> Result<(), String> {
        let cant = |error: &dyn fmt::Display| format!("can't install {}: {error}", path.display());
        let file = PluginFile::read(path).map_err(|error| cant(&error))?;
        let id = &file.manifest().id;
        if is_bundled(id, &self.bundled) {
            return Err(cant(&format!(
                "the app bundles a plugin with the id `{id}`"
            )));
        }
        if let Some(problem) = tool_problem(file.manifest()) {
            return Err(cant(&problem));
        }
        let replaces = self
            .installs
            .replaces(&file)
            .map_err(|error| cant(&error))?;
        // A damaged grants file starts the prompt afresh, and the install writes over it.
        let previous = self.installs.approval(id).ok().flatten();
        let prompt = PermissionPrompt::install(&file, replaces, previous.as_ref())
            .with_trust_mark(host.trust_mark().cloned());
        self.shown = Some(Shown::Install { file, prompt });
        Ok(())
    }

    /// Opens the plugin manager, listing the installed plugins with `host`'s trust mark.
    ///
    /// # Errors
    ///
    /// If the folder of installed plugins can't be listed.
    pub(crate) fn open_manager(&mut self, host: &Host) -> Result<(), InstallError> {
        let listed = self.installs.list()?;
        let manager = PluginManager::new(&listed)
            .with_bundled(bundled_rows(host, &self.modules, &self.bundled, None))
            .with_trust_mark(host.trust_mark().cloned());
        self.shown = Some(Shown::Manager(Box::new(manager)));
        Ok(())
    }

    /// Lists the bundled plugins again if the manager is open, after one was removed or
    /// restored. `unused` is the one just removed if nothing used it.
    pub(crate) fn refresh_bundled(&mut self, host: &Host, unused: Option<&str>) {
        if let Some(Shown::Manager(manager)) = &mut self.shown {
            manager.set_bundled(bundled_rows(host, &self.modules, &self.bundled, unused));
        }
    }

    /// Closes the plugin manager if it's open.
    pub(crate) fn close_manager(&mut self) {
        if matches!(self.shown, Some(Shown::Manager(_))) {
            self.shown = None;
        }
    }

    /// What the user asked the manager to do with a bundled plugin since the last call.
    pub(crate) fn take_bundled_request(&mut self) -> Option<ManagerRequest> {
        self.bundled_request.take()
    }

    /// Opens the permission prompt for reviewing the installed plugin `id`, from the source
    /// picker, as the manager's Review does.
    ///
    /// # Errors
    ///
    /// Why it can't be reviewed: the app bundles it, so its grants come from the bundled table,
    /// it isn't installed, or its folder doesn't read.
    pub(crate) fn review(&mut self, host: &Host, id: &str) -> Result<(), String> {
        if is_bundled(id, &self.bundled) {
            return Err(format!("can't review {id}: the app bundles it"));
        }
        match self.installs.plugin(id) {
            Ok(Some(plugin)) => {
                self.open_review(host, plugin, Origin::Picker);
                Ok(())
            }
            Ok(None) => Err(format!("can't review {id}: it isn't installed")),
            Err(error) => Err(format!("can't review {id}: {error}")),
        }
    }

    fn open_review(&mut self, host: &Host, plugin: InstalledPlugin, from: Origin) {
        let prompt = PermissionPrompt::review(&plugin).with_trust_mark(host.trust_mark().cloned());
        self.shown = Some(Shown::Review {
            file: plugin.file,
            prompt,
            from,
        });
    }

    /// Applies `input` to the open screen, drawn with `theme` in a window of `size`, carries out
    /// what the user decided, and says whether the windows should draw again.
    pub(crate) fn input(
        &mut self,
        host: &mut Host,
        input: &Input,
        theme: &Theme,
        size: LogicalSize<u32>,
    ) -> bool {
        match &mut self.shown {
            None => false,
            Some(Shown::Setup { screen, .. }) => {
                let outcome = screen.input(input, theme, size, host.measurer());
                self.finish_setup(host, outcome)
            }
            Some(Shown::Install { prompt, .. } | Shown::Review { prompt, .. }) => {
                let changed = prompt.input(input, theme, size, host.measurer());
                self.settle(host) || changed
            }
            Some(Shown::Manager(manager)) => {
                let response = manager.input(input, self.clock.now(), theme, size, host.measurer());
                match response.request {
                    Some(request) => {
                        self.request(host, request);
                        true
                    }
                    None => response.redraw,
                }
            }
        }
    }

    /// Routes IME text to the setup screen, and to the manager, where the user types the name of
    /// a required plugin to remove it; the prompts take none.
    pub(crate) fn text(&mut self, host: &mut Host, event: &TextEvent, theme: &Theme) -> bool {
        match &mut self.shown {
            Some(Shown::Setup { screen, .. }) => {
                let outcome = screen.text(event, theme, host.measurer());
                self.finish_setup(host, outcome)
            }
            Some(Shown::Manager(manager)) => {
                let response = manager.text(event, theme, self.size, host.measurer());
                if let Some(request) = response.request {
                    self.request(host, request);
                    return true;
                }
                response.redraw
            }
            Some(Shown::Install { .. } | Shown::Review { .. }) | None => false,
        }
    }

    /// Current pointer cursor over the open trust screen.
    #[must_use]
    pub(crate) const fn cursor(&self) -> Cursor {
        match &self.shown {
            Some(Shown::Setup { screen, .. }) => screen.cursor(),
            Some(Shown::Install { .. } | Shown::Review { .. } | Shown::Manager(_)) | None => {
                Cursor::Arrow
            }
        }
    }

    /// Focused text field and caret in window pixels when trust mark setup holds IME focus, or
    /// the window's middle while the manager is open.
    ///
    /// The event loop sends typed text only while there is a text area, and the engine's manager
    /// doesn't say when or where its field for a required plugin's name shows. It ignores text
    /// while there is none.
    #[must_use]
    pub(crate) fn text_area(&self) -> Option<TextArea> {
        match &self.shown {
            Some(Shown::Setup { screen, .. }) => screen.text_area(),
            Some(Shown::Manager(_)) => {
                let size = self.size.cast::<f32>();
                let middle = Rect {
                    x: size.width / 2.0,
                    y: size.height / 2.0,
                    width: 0.0,
                    height: 0.0,
                };
                Some(TextArea {
                    field: middle,
                    caret: middle,
                })
            }
            Some(Shown::Install { .. } | Shown::Review { .. }) | None => None,
        }
    }

    /// Saves a confirmed trust mark to disk, hands it to `host`, opens any deferred `--install`
    /// prompt and returns whether the window should redraw. Keeps setup open with an error if the
    /// save fails.
    fn finish_setup(&mut self, host: &mut Host, outcome: SetupOutcome) -> bool {
        let Some(mark) = outcome.saved else {
            return outcome.redraw;
        };
        let Some(Shown::Setup {
            screen,
            mark_path,
            pending_install,
        }) = &mut self.shown
        else {
            return outcome.redraw;
        };
        if let Err(error) = trust_mark::save(mark_path, &mark) {
            report(&format!(
                "couldn't save trust mark in {}: {error}",
                mark_path.display()
            ));
            screen.set_save_failed();
            return true;
        }
        let deferred = pending_install.take();
        host.set_trust_mark(Some(mark));
        self.shown = None;
        if let Some(install) = deferred
            && let Err(error) = self.start_install(host, &install)
        {
            report(&error);
        }
        true
    }

    /// The open screen's draw list, over a window of `size`.
    pub(crate) fn draw(
        &mut self,
        theme: &Theme,
        size: LogicalSize<u32>,
        measure: &dyn Measure,
    ) -> Vec<Command> {
        self.size = size;
        match &mut self.shown {
            None => Vec::new(),
            Some(Shown::Setup { screen, .. }) => screen.draw(theme, size, measure),
            Some(Shown::Install { prompt, .. } | Shown::Review { prompt, .. }) => {
                prompt.draw(theme, size, measure).commands
            }
            Some(Shown::Manager(manager)) => manager.draw(theme, size, measure).commands,
        }
    }

    /// Once the user has decided in the prompt, carries out the decision and closes it, and
    /// says whether it did.
    ///
    /// An approved install goes into the folder of installed plugins and, if no plugin with its
    /// id runs yet, starts compiling on a worker; [`install_ended`](Self::install_ended) loads
    /// it. A reviewed plugin's new grants are saved, and the manager opens again if the review
    /// came from it. A loaded plugin runs with them at once.
    pub(crate) fn settle(&mut self, host: &mut Host) -> bool {
        let decided = match &self.shown {
            Some(Shown::Install { prompt, .. } | Shown::Review { prompt, .. }) => {
                prompt.decision().cloned()
            }
            Some(Shown::Setup { .. } | Shown::Manager(_)) | None => None,
        };
        let Some(decision) = decided else {
            return false;
        };
        match self.shown.take() {
            Some(Shown::Install { file, .. }) => self.install(host, &file, &decision),
            Some(Shown::Review { file, from, .. }) => {
                self.regranted = self.save_and_apply_review(host, &file, &decision);
                if let Origin::Manager(manager) = from {
                    self.shown = Some(Shown::Manager(manager));
                    self.reopen_manager(host);
                }
            }
            Some(Shown::Setup { .. } | Shown::Manager(_)) | None => {}
        }
        true
    }

    /// The window that shows the load the last approved install or review began, since the
    /// last call: the one it showed in already, or else `window`.
    pub(crate) fn take_began(&mut self, window: WindowKey) -> Option<WindowKey> {
        let id = self.began.take()?;
        let shown = self.installing.get_mut(&id)?;
        Some(*shown.get_or_insert(window))
    }

    /// Whether an install that `window` shows is still compiling.
    pub(crate) fn installs_in(&self, window: WindowKey) -> bool {
        self.installing.values().any(|shown| *shown == Some(window))
    }

    /// Forgets the windows that show the installs still compiling, whose keys a switch to
    /// another workspace gave up. The installs still end and are recorded, unseen.
    pub(crate) fn forget_windows(&mut self) {
        for shown in self.installing.values_mut() {
            *shown = None;
        }
    }

    /// Ends the install whose load `loaded` reports: says how it went and returns the window
    /// that showed it and whether the plugin loaded. `None` for a load no install began.
    pub(crate) fn install_ended(&mut self, host: &Host, loaded: &PluginLoaded) -> Option<Ended> {
        let id = &loaded.plugin;
        let window = self.installing.remove(id)?;
        let loaded = match &loaded.result {
            Ok(_) => {
                let version = host
                    .manifest(id)
                    .map(|manifest| manifest.version.as_str())
                    .unwrap_or_default();
                report(&format!("installed {id} {version}"));
                true
            }
            Err(error) => {
                report(&format!("installed {id}, but it didn't load: {error}"));
                false
            }
        };
        Some(Ended { window, loaded })
    }

    /// The window whose install a removal, or a new load that couldn't start, cancelled since
    /// the last call.
    pub(crate) fn take_cancelled(&mut self) -> Option<WindowKey> {
        self.cancelled.take()
    }

    /// The plugin whose grants a review changed since the last call, and what applying them
    /// restarted, so the picker can ask the catalog that started again for its page and the
    /// app can offer to undo the restart of its nodes.
    pub(crate) fn take_regranted(&mut self) -> Option<(String, Regranted)> {
        self.regranted.take()
    }

    /// The plugin the user removed since the last call, so the app can drop what it kept for
    /// it, such as its pin.
    pub(crate) fn take_removed(&mut self) -> Option<Removal> {
        self.removed.take()
    }

    fn install(&mut self, host: &mut Host, file: &PluginFile, decision: &Decision) {
        let manifest = file.manifest();
        let Decision::Approved(approval) = decision else {
            report(&format!("{} wasn't installed", manifest.id));
            return;
        };
        if let Err(error) = self.installs.install(file, approval) {
            report(&format!("couldn't install {}: {error}", manifest.id));
            return;
        }
        if is_loaded(host, &manifest.id) {
            // Unloading the old version would remove its nodes from the workspace.
            report(&format!(
                "installed {} {}; it runs from the next start",
                manifest.id, manifest.version
            ));
            return;
        }
        if is_tool(manifest) {
            self.load_tool(host, &manifest.id, file.wasm());
            return;
        }
        self.begin(host, &manifest.id, file.wasm(), &approval.approved);
    }

    /// Loads the installed drawing tool `id` in `wasm`. The host compiles a tool on the event
    /// loop only, so the windows wait for it. A load of an earlier file of the same id that still
    /// compiles stops.
    fn load_tool(&mut self, host: &mut Host, id: &str, wasm: &[u8]) {
        let _was_compiling = host.cancel_load(id);
        self.cancelled = self.installing.remove(id).flatten();
        match host.load_tool_plugin(wasm) {
            Ok(id) => {
                report(&format!("installed {id}"));
                self.tool_loaded = Some(true);
            }
            Err(error) => {
                report(&format!("installed {id}, but it didn't load: {error}"));
                self.tool_loaded = Some(false);
            }
        }
    }

    /// How the install of a drawing tool since the last call ended, `true` if the tool loaded, or
    /// `None` if no tool was installed.
    pub(crate) fn take_tool_loaded(&mut self) -> Option<bool> {
        self.tool_loaded.take()
    }

    /// Starts loading the plugin `id` in `wasm` with `approved` on a worker, so the windows
    /// keep drawing while it compiles (engine #519). A load of it still compiling had an earlier
    /// file or earlier answers, so it stops and this one takes its place, shown where it was.
    fn begin(&mut self, host: &mut Host, id: &str, wasm: &[u8], approved: &[Permission]) {
        let _was_compiling = host.cancel_load(id);
        match host.begin_load(wasm.to_vec(), approved.to_vec()) {
            Ok(id) => {
                self.installing.entry(id.clone()).or_default();
                self.began = Some(id);
            }
            Err(error) => {
                report(&format!("installed {id}, but it didn't load: {error}"));
                self.cancelled = self.installing.remove(id).flatten();
            }
        }
    }

    /// Saves what the user approved in a review and, if that changed the plugin's grants,
    /// applies them at once. Returns the plugin and what became of its catalog, or `None` when
    /// nothing changed. Grants compare as sets, so the order of the answers doesn't matter.
    fn save_and_apply_review(
        &mut self,
        host: &mut Host,
        file: &PluginFile,
        decision: &Decision,
    ) -> Option<(String, Regranted)> {
        let Decision::Approved(approval) = decision else {
            return None;
        };
        let manifest = file.manifest();
        let id = &manifest.id;
        let before = self.installs.approval(id).ok().flatten();
        if let Err(error) = self.installs.set_approval(file, approval) {
            report(&format!("couldn't save what {id} may do: {error}"));
            return None;
        }
        if before.is_some_and(|before| before.grants(manifest) == approval.grants(manifest)) {
            return None;
        }
        if host.is_compiling(id) {
            // Its install is still compiling with the earlier answers: compile it again with
            // these. If the first compile has finished, the module cache holds the module.
            self.begin(host, id, file.wasm(), &approval.approved);
            return None;
        }
        Some((id.clone(), apply_grants(host, id, approval)))
    }

    /// Gives the open manager what the host's log says: which plugins stopped and why, and the lines
    /// of the plugin whose page is open. Returns whether that changed what it shows.
    pub(crate) fn read_log(&mut self, host: &Host) -> bool {
        match &mut self.shown {
            // The status bar shows times in UTC too.
            Some(Shown::Manager(manager)) => manager.read_log(host.logs(), &ZoneOffsets::UTC),
            Some(Shown::Setup { .. } | Shown::Install { .. } | Shown::Review { .. }) | None => {
                false
            }
        }
    }

    /// The manager closes first because trust screens cover message dialogs.
    pub(crate) fn take_manager_message(&mut self) -> Option<&'static str> {
        self.manager_message.take()
    }

    /// Whether a copy of a plugin's log failed since the last call.
    pub(crate) fn take_copy_failed(&mut self) -> bool {
        std::mem::take(&mut self.copy_failed)
    }

    /// Carries out what the user asked the manager for.
    pub(crate) fn request(&mut self, host: &mut Host, request: ManagerRequest) {
        match request {
            ManagerRequest::Close => self.shown = None,
            // The app does these: they reach the windows, the shell and the keymap.
            ManagerRequest::RemoveBundled(_)
            | ManagerRequest::RestoreBundled(_)
            | ManagerRequest::RestoreDefaults => self.bundled_request = Some(request),
            ManagerRequest::Install => {
                self.shown = None;
                self.manager_message = Some(
                    "Quit AChart, then run achart --install plugin.wasm in a terminal. \
                     Replace plugin.wasm with your plugin’s path.",
                );
            }
            ManagerRequest::Copy(text) => self.copy_log(host, &text),
            ManagerRequest::Review(id) => match self.installs.plugin(&id) {
                Ok(Some(plugin)) => {
                    if let Some(Shown::Manager(manager)) = self.shown.take() {
                        self.open_review(host, plugin, Origin::Manager(manager));
                    }
                }
                Ok(None) => self.reopen_manager(host),
                Err(error) => report(&format!("can't review {id}: {error}")),
            },
            // An update can bundle an id the user already installed. Startup skipped that
            // copy, so neither the running plugin nor its dependents belong to this install.
            ManagerRequest::Remove(id) | ManagerRequest::RemoveAnyway(id)
                if is_bundled(&id, &self.bundled) =>
            {
                match self.installs.remove_anyway(&id) {
                    Ok(()) => self.reopen_manager(host),
                    Err(error) => report(&format!("couldn't remove {id}: {error}")),
                }
            }
            ManagerRequest::Remove(id) => match self.installs.remove(&id, host.bus()) {
                Ok(_rerouted) => self.removed(host, &id),
                Err(InstallError::Needed(dependents)) => {
                    if let Some(Shown::Manager(manager)) = &mut self.shown {
                        manager.confirm_removal(&id, &dependents);
                    }
                }
                Err(error) => report(&format!("couldn't remove {id}: {error}")),
            },
            ManagerRequest::RemoveAnyway(id) => match self.installs.remove_anyway(&id) {
                Ok(()) => self.removed(host, &id),
                Err(error) => report(&format!("couldn't remove {id}: {error}")),
            },
        }
    }

    /// Puts `text`, the log on the open page, on the clipboard.
    fn copy_log(&mut self, host: &Host, text: &str) {
        match host.copy_text(text) {
            Ok(()) => {
                if let Some(Shown::Manager(manager)) = &mut self.shown {
                    manager.log_copied();
                }
            }
            Err(error) => {
                report(&format!("couldn't copy a plugin's log: {error}"));
                self.copy_failed = true;
            }
        }
    }

    fn removed(&mut self, host: &mut Host, id: &str) {
        let name = host
            .manifest(id)
            .map_or(id, |manifest| manifest.display_name())
            .to_owned();
        let outcome = match host.unload_plugin(id) {
            Ok(unloaded) => {
                // Unloading also cancels a pending install.
                if let Some(window) = self.installing.remove(id).flatten() {
                    self.cancelled = Some(window);
                }
                if unloaded.nodes.is_empty() && unloaded.series.is_empty() {
                    RemovalOutcome::Stopped
                } else {
                    RemovalOutcome::LeftChart(name)
                }
            }
            Err(UnloadError::NotLoaded(_)) => RemovalOutcome::Stopped,
            Err(reason) => RemovalOutcome::StillRunning { name, reason },
        };
        // A trust screen covers the chart notice and blocks its Undo button.
        match &outcome {
            RemovalOutcome::Stopped => self.reopen_manager(host),
            RemovalOutcome::LeftChart(_) | RemovalOutcome::StillRunning { .. } => self.shown = None,
        }
        if let RemovalOutcome::StillRunning { reason, .. } = &outcome {
            report(&format!("removed {id}; it runs until quit: {reason}"));
        } else {
            report(&format!("removed {id}"));
        }
        self.removed = Some(Removal {
            id: id.to_owned(),
            outcome,
        });
    }

    /// Lists the plugins again in the open manager, which knows of the press that asked for it, so
    /// a double click can't act twice. Opens one if none is open.
    fn reopen_manager(&mut self, host: &Host) {
        let listed = match &mut self.shown {
            Some(Shown::Manager(manager)) => self.installs.list().map(|listed| {
                manager.set_installed(&listed);
                manager.set_bundled(bundled_rows(host, &self.modules, &self.bundled, None));
            }),
            Some(Shown::Setup { .. } | Shown::Install { .. } | Shown::Review { .. }) | None => {
                self.open_manager(host)
            }
        };
        if let Err(error) = listed {
            report(&format!("can't list the installed plugins: {error}"));
            self.shown = None;
        }
    }
}

/// Runs the loaded plugin `id` with `approval` from now on, and says what became of its nodes
/// and its catalog. A plugin that isn't loaded has nothing to restart.
fn apply_grants(host: &mut Host, id: &str, approval: &Approval) -> Regranted {
    if host.manifest(id).is_none() {
        return Regranted::default();
    }
    match host.set_approval(id, &approval.approved) {
        Ok(regranted) => {
            for gone in &regranted.removed {
                report(&format!(
                    "removed a node of {id} that didn't start with its new grants: {}",
                    gone.error
                ));
            }
            regranted
        }
        Err(error) => {
            report(&format!("couldn't apply what {id} may do: {error}"));
            Regranted::default()
        }
    }
}

#[cfg(test)]
mod tests;
