//! The app's trust screens: the permission prompt for installing or reviewing a plugin, the
//! plugin manager (engine ADR 0059) and first-start trust mark setup (VISION §3, #31).
//!
//! The engine draws the prompt and manager using the theme's tokens and the user's trust mark
//! from [`Host::trust_mark`]; the app draws setup itself. A screen covers every window and takes
//! their input while it's open, so nothing around it can be clicked.

use std::path::{Path, PathBuf};

use achart_desktop::{
    BundledRow, CatalogRestart, Cursor, Decision, Host, InstallError, InstalledPlugin, LogicalSize,
    ManagerRequest, PermissionPrompt, PluginFile, PluginFolder, PluginManager, TextArea, describe,
};
use achart_draw::Command;
use achart_draw::input::{Input, TextEvent};
use achart_draw::text::Measure;
use achart_draw::theme::Theme;

use crate::bundled::{Bundled, granted};
use crate::installed::is_bundled;
use crate::report;
use crate::trust_mark;
use crate::trust_mark::setup::{SetupOutcome, TrustMarkSetup};

/// The open trust screen, if any, and the folder where user plugins are installed.
#[derive(Debug)]
pub(crate) struct Trust {
    installs: PluginFolder,
    /// The bundled plugins, whose ids an install can't take.
    bundled: Vec<Bundled>,
    pub(crate) shown: Option<Shown>,
    /// Whether an install loaded a plugin since [`take_loaded`](Self::take_loaded) last asked,
    /// so the app's keymap takes in the plugin's commands.
    loaded: bool,
    /// The plugin whose grants a review changed, and what the host did with its catalog, until
    /// [`take_regranted`](Self::take_regranted) asks.
    regranted: Option<(String, CatalogRestart)>,
    /// The plugin the user removed, until [`take_removed`](Self::take_removed) asks.
    removed: Option<String>,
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
    /// manager opens again if the review came `from` it.
    Review {
        file: PluginFile,
        prompt: PermissionPrompt,
        from: Origin,
    },
    Manager(PluginManager),
}

/// Where a review was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    Manager,
    /// The source picker, which shows again when the prompt closes.
    Picker,
}

impl Trust {
    /// No screen open yet, for plugins installed in `installs`, and the bundled `table`.
    pub(crate) fn new(installs: PluginFolder, table: Vec<Bundled>) -> Self {
        Self {
            installs,
            bundled: table,
            shown: None,
            loaded: false,
            regranted: None,
            removed: None,
        }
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
    /// Why the file can't be installed: it doesn't read, or the app bundles a plugin with its id.
    pub(crate) fn start_install(&mut self, host: &Host, path: &Path) -> Result<(), String> {
        let cant =
            |error: &dyn std::fmt::Display| format!("can't install {}: {error}", path.display());
        let file = PluginFile::read(path).map_err(|error| cant(&error))?;
        let id = &file.manifest().id;
        if is_bundled(id, &self.bundled) {
            return Err(cant(&format!(
                "the app bundles a plugin with the id `{id}`"
            )));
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
            .with_bundled(bundled_rows(host, &self.bundled))
            .with_trust_mark(host.trust_mark().cloned());
        self.shown = Some(Shown::Manager(manager));
        Ok(())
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
                let response = manager.input(input, theme, size, host.measurer());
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

    /// Routes IME text to the setup screen; the other screens take none.
    pub(crate) fn text(&mut self, host: &mut Host, event: &TextEvent, theme: &Theme) -> bool {
        let Some(Shown::Setup { screen, .. }) = &mut self.shown else {
            return false;
        };
        let outcome = screen.text(event, theme, host.measurer());
        self.finish_setup(host, outcome)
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

    /// Focused text field and caret in window pixels when trust mark setup holds IME focus.
    #[must_use]
    pub(crate) fn text_area(&self) -> Option<TextArea> {
        match &self.shown {
            Some(Shown::Setup { screen, .. }) => screen.text_area(),
            Some(Shown::Install { .. } | Shown::Review { .. } | Shown::Manager(_)) | None => None,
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
    /// id runs yet, loads at once. A reviewed plugin's new grants are saved, and the manager
    /// opens again if the review came from it. A loaded plugin runs with them at once.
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
                self.regranted = self.save_review(host, &file, &decision);
                if from == Origin::Manager {
                    self.reopen_manager(host);
                }
            }
            Some(Shown::Setup { .. } | Shown::Manager(_)) | None => {}
        }
        true
    }

    /// Whether an install loaded a plugin since the last call.
    pub(crate) fn take_loaded(&mut self) -> bool {
        std::mem::take(&mut self.loaded)
    }

    /// The plugin whose grants a review changed since the last call, and what the host did
    /// with its catalog, so the picker can ask the catalog that started again for its page.
    pub(crate) fn take_regranted(&mut self) -> Option<(String, CatalogRestart)> {
        self.regranted.take()
    }

    /// The plugin the user removed since the last call, so the app can drop what it kept for
    /// it, such as its pin.
    pub(crate) fn take_removed(&mut self) -> Option<String> {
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
        if host.manifest(&manifest.id).is_some() {
            // The host can't unload a plugin, so the old version runs until the next start.
            report(&format!(
                "installed {} {}; it runs from the next start",
                manifest.id, manifest.version
            ));
            return;
        }
        match host.load_plugin(file.wasm(), &approval.approved) {
            Ok(_) => {
                self.loaded = true;
                report(&format!("installed {} {}", manifest.id, manifest.version));
            }
            Err(error) => report(&format!(
                "installed {}, but it didn't load: {error}",
                manifest.id
            )),
        }
    }

    /// Saves what the user approved in a review and, if the plugin is loaded, runs it with
    /// that from now on (`Host::set_approval`), which restarts its nodes in one undo step and
    /// its open catalog. Returns the plugin and what happened to its catalog if the review
    /// changed what the plugin may do: the grants its manifest and the approval give, which
    /// hold each permission once and don't depend on the order the user's answers were listed
    /// in.
    fn save_review(
        &self,
        host: &mut Host,
        file: &PluginFile,
        decision: &Decision,
    ) -> Option<(String, CatalogRestart)> {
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
        let catalog = if host.manifest(id).is_some() {
            match host.set_approval(id, &approval.approved) {
                Ok(regranted) => {
                    for gone in &regranted.removed {
                        report(&format!(
                            "removed a node of {id} that didn't start with its new grants: {}",
                            gone.error
                        ));
                    }
                    regranted.catalog
                }
                Err(error) => {
                    report(&format!("couldn't apply what {id} may do: {error}"));
                    CatalogRestart::NotOpen
                }
            }
        } else {
            CatalogRestart::NotOpen
        };
        Some((id.clone(), catalog))
    }

    /// Carries out what the user asked the manager for.
    pub(crate) fn request(&mut self, host: &Host, request: ManagerRequest) {
        match request {
            ManagerRequest::Close => self.shown = None,
            ManagerRequest::Review(id) => match self.installs.plugin(&id) {
                Ok(Some(plugin)) => self.open_review(host, plugin, Origin::Manager),
                Ok(None) => self.reopen_manager(host),
                Err(error) => report(&format!("can't review {id}: {error}")),
            },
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

    fn removed(&mut self, host: &Host, id: &str) {
        // The host can't unload a plugin, so it runs until the app quits.
        report(&format!("removed {id}; it stops at the next start"));
        self.removed = Some(id.to_owned());
        self.reopen_manager(host);
    }

    fn reopen_manager(&mut self, host: &Host) {
        if let Err(error) = self.open_manager(host) {
            report(&format!("can't list the installed plugins: {error}"));
            self.shown = None;
        }
    }
}

/// The manager's Built in rows: each plugin of the bundled `table` that loaded, with its
/// manifest's version and the permissions it runs with, which are those its manifest asks for
/// that the table grants. A bundled module that didn't load isn't listed.
fn bundled_rows(host: &Host, table: &[Bundled]) -> Vec<BundledRow> {
    table
        .iter()
        .filter_map(|bundled| {
            let manifest = host.manifest(bundled.id)?;
            Some(BundledRow {
                id: bundled.id.into(),
                version: manifest.version.clone(),
                granted: granted(&manifest.permissions, &bundled.grants)
                    .iter()
                    .map(describe)
                    .collect(),
                required: bundled.required,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
