//! The engine's trust screens in the app: the permission prompt for a plugin the user installs
//! or reviews, from the plugin manager or the source picker, and the plugin manager (engine
//! ADR 0059).
//!
//! A screen covers every window and takes their input while it's open, so nothing around it
//! can be clicked. The engine lays the screens out with the theme's tokens; the app only acts
//! on what the user decides.

use std::path::Path;

use achart_desktop::{
    Decision, Host, InstallError, InstalledPlugin, LogicalSize, ManagerRequest, PermissionPrompt,
    PluginFile, PluginFolder, PluginManager,
};
use achart_draw::Command;
use achart_draw::input::Input;
use achart_draw::text::Measure;
use achart_draw::theme::Theme;

use crate::bundled::Bundled;
use crate::installed::is_bundled;
use crate::report;

/// The trust screen that's open, if any, and the folder the plugins are installed in.
#[derive(Debug)]
pub(crate) struct Trust {
    installs: PluginFolder,
    /// The bundled plugins, whose ids an install can't take.
    bundled: Vec<Bundled>,
    pub(crate) shown: Option<Shown>,
    /// Whether an install loaded a plugin since [`take_loaded`](Self::take_loaded) last asked,
    /// so the app's keymap takes in the plugin's commands.
    loaded: bool,
    /// The plugin whose grants a review changed, until
    /// [`take_regranted`](Self::take_regranted) asks.
    regranted: Option<String>,
    /// The plugin the user removed, until [`take_removed`](Self::take_removed) asks.
    removed: Option<String>,
}

/// A trust screen.
#[derive(Debug)]
pub(crate) enum Shown {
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

    /// Whether a screen is open.
    pub(crate) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// Opens the permission prompt for installing the plugin at `path`, starting from what the
    /// user approved for an installed plugin with its id.
    ///
    /// # Errors
    ///
    /// Why the file can't be installed: it doesn't read, or the app bundles a plugin with its id.
    pub(crate) fn start_install(&mut self, path: &Path) -> Result<(), String> {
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
        let prompt = PermissionPrompt::install(&file, replaces, previous.as_ref());
        self.shown = Some(Shown::Install { file, prompt });
        Ok(())
    }

    /// Opens the plugin manager, listing the installed plugins.
    ///
    /// # Errors
    ///
    /// If the folder of installed plugins can't be listed.
    pub(crate) fn open_manager(&mut self) -> Result<(), InstallError> {
        let listed = self.installs.list()?;
        self.shown = Some(Shown::Manager(PluginManager::new(&listed)));
        Ok(())
    }

    /// Opens the permission prompt for reviewing the installed plugin `id`, from the source
    /// picker, as the manager's Review does.
    ///
    /// # Errors
    ///
    /// Why it can't be reviewed: the app bundles it, so its grants come from the bundled table,
    /// it isn't installed, or its folder doesn't read.
    pub(crate) fn review(&mut self, id: &str) -> Result<(), String> {
        if is_bundled(id, &self.bundled) {
            return Err(format!("can't review {id}: the app bundles it"));
        }
        match self.installs.plugin(id) {
            Ok(Some(plugin)) => {
                self.open_review(plugin, Origin::Picker);
                Ok(())
            }
            Ok(None) => Err(format!("can't review {id}: it isn't installed")),
            Err(error) => Err(format!("can't review {id}: {error}")),
        }
    }

    fn open_review(&mut self, plugin: InstalledPlugin, from: Origin) {
        let prompt = PermissionPrompt::review(&plugin);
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

    /// The open screen's draw list, over a window of `size`.
    pub(crate) fn draw(
        &self,
        theme: &Theme,
        size: LogicalSize<u32>,
        measure: &dyn Measure,
    ) -> Vec<Command> {
        match &self.shown {
            None => Vec::new(),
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
    /// opens again if the review came from it.
    pub(crate) fn settle(&mut self, host: &mut Host) -> bool {
        let decided = match &self.shown {
            Some(Shown::Install { prompt, .. } | Shown::Review { prompt, .. }) => {
                prompt.decision().cloned()
            }
            Some(Shown::Manager(_)) | None => None,
        };
        let Some(decision) = decided else {
            return false;
        };
        match self.shown.take() {
            Some(Shown::Install { file, .. }) => self.install(host, &file, &decision),
            Some(Shown::Review { file, from, .. }) => {
                if self.save_review(&file, &decision) {
                    self.regranted = Some(file.manifest().id.clone());
                }
                if from == Origin::Manager {
                    self.reopen_manager();
                }
            }
            Some(Shown::Manager(_)) | None => {}
        }
        true
    }

    /// Whether an install loaded a plugin since the last call.
    pub(crate) fn take_loaded(&mut self) -> bool {
        std::mem::take(&mut self.loaded)
    }

    /// The plugin whose grants a review changed since the last call, so a catalog of it that
    /// runs can start again.
    pub(crate) fn take_regranted(&mut self) -> Option<String> {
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

    /// Saves what the user approved in a review, and says whether it changed what the plugin
    /// may do: the grants its manifest and the approval give, which hold each permission once
    /// and don't depend on the order the user's answers were listed in.
    fn save_review(&self, file: &PluginFile, decision: &Decision) -> bool {
        let Decision::Approved(approval) = decision else {
            return false;
        };
        let manifest = file.manifest();
        let id = &manifest.id;
        let before = self.installs.approval(id).ok().flatten();
        match self.installs.set_approval(file, approval) {
            // The host can't change a loaded plugin's grants, so they apply from the next start.
            Ok(()) => {
                report(&format!(
                    "saved what {id} may do; it applies from the next start"
                ));
                before.is_none_or(|before| before.grants(manifest) != approval.grants(manifest))
            }
            Err(error) => {
                report(&format!("couldn't save what {id} may do: {error}"));
                false
            }
        }
    }

    /// Carries out what the user asked the manager for.
    pub(crate) fn request(&mut self, host: &Host, request: ManagerRequest) {
        match request {
            ManagerRequest::Close => self.shown = None,
            ManagerRequest::Review(id) => match self.installs.plugin(&id) {
                Ok(Some(plugin)) => self.open_review(plugin, Origin::Manager),
                Ok(None) => self.reopen_manager(),
                Err(error) => report(&format!("can't review {id}: {error}")),
            },
            ManagerRequest::Remove(id) => match self.installs.remove(&id, host.bus()) {
                Ok(_rerouted) => self.removed(&id),
                Err(InstallError::Needed(dependents)) => {
                    if let Some(Shown::Manager(manager)) = &mut self.shown {
                        manager.confirm_removal(&id, &dependents);
                    }
                }
                Err(error) => report(&format!("couldn't remove {id}: {error}")),
            },
            ManagerRequest::RemoveAnyway(id) => match self.installs.remove_anyway(&id) {
                Ok(()) => self.removed(&id),
                Err(error) => report(&format!("couldn't remove {id}: {error}")),
            },
        }
    }

    fn removed(&mut self, id: &str) {
        // The host can't unload a plugin, so it runs until the app quits.
        report(&format!("removed {id}; it stops at the next start"));
        self.removed = Some(id.to_owned());
        self.reopen_manager();
    }

    fn reopen_manager(&mut self) {
        if let Err(error) = self.open_manager() {
            report(&format!("can't list the installed plugins: {error}"));
            self.shown = None;
        }
    }
}

#[cfg(test)]
mod tests;
