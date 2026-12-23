//! Removing and restoring the bundled plugins while the app runs (#74): what the plugin
//! manager, a chart's Restore and the restore commands ask for.

use achart_core::ChartId;
use achart_desktop::{Host, ManagerRequest, ShellChoice, UnloadError, WindowKey};
use achart_host::settings_schema::ToSchema;

use super::AChart;
use crate::bundled::{Bundled, SAMPLE_SOURCE, is_loaded};
use crate::installed::is_bundled;
use crate::removal::PRICES_COMMAND;
use crate::removal::rows::Usage;
use crate::removal::sources;
use crate::{charts, preferences, removal, report, shell, workspace};

impl AChart {
    /// Carries out what the user asked the plugin manager, open in `window`, to do with the
    /// bundled plugins.
    pub(super) fn change_bundled(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        request: ManagerRequest,
    ) {
        match request {
            ManagerRequest::RemoveBundled(id) => self.remove_bundled(host, window, &id),
            ManagerRequest::RestoreBundled(id) => {
                self.restore_bundled(host, window, &[id]);
            }
            ManagerRequest::RestoreDefaults => {
                let removed = removal::removed_ids(preferences::of(host));
                self.restore_bundled(host, window, &removed);
            }
            ManagerRequest::Review(_)
            | ManagerRequest::Remove(_)
            | ManagerRequest::RemoveAnyway(_)
            | ManagerRequest::Install
            | ManagerRequest::Close => {}
        }
    }

    /// Removes the bundled plugin `id`: it goes on the list the next start leaves out, then off
    /// the host, which keeps its nodes and series for a restore. A shell stops first, so the
    /// windows draw as plain windows. If the list can't be saved, nothing changes.
    fn remove_bundled(&mut self, host: &mut Host, window: WindowKey, id: &str) {
        if !is_bundled(id, self.trust.bundled()) {
            return;
        }
        let name = removal::name_of(host, id);
        let used = Usage::of(host, id).is_used();
        if let Err(error) =
            preferences::of_mut(host).and_then(|preferences| removal::add_removed(preferences, id))
        {
            report(&format!("couldn't remove {id}: {error}"));
            self.close_manager_with(window, &format!("Couldn't remove {name}"));
            return;
        }
        // The picker may list entries of the plugin's catalog, which closes.
        self.close_picker(host);
        if host.shell() == Some(id) {
            host.stop_shell();
        }
        match host.unload_plugin_keeping(id) {
            Ok(_) | Err(UnloadError::NotLoaded(_)) => {
                report(&format!("removed {id}"));
                self.rebuild_keymap(host);
                self.trust.refresh_bundled(host, (!used).then_some(id));
            }
            Err(reason) => {
                report(&format!("removed {id}; it runs until quit: {reason}"));
                let until = if matches!(reason, UnloadError::Needed(_)) {
                    "needed"
                } else {
                    "active"
                };
                self.close_manager_with(window, &format!("{name} {until} until quit"));
            }
        }
    }

    /// Restores each bundled plugin of `ids`: loads it, which builds the nodes the host kept of it
    /// again, and takes it off the list of removed ones. The configured shell starts again if
    /// it came back. If one couldn't be restored, closes the manager and names the last such one
    /// in `window`. Otherwise the open manager lists them again, or with no manager open,
    /// `window` names the last one restored. Ids the app doesn't bundle are skipped.
    pub(super) fn restore_bundled(&mut self, host: &mut Host, window: WindowKey, ids: &[String]) {
        let mut restored = None;
        let mut failed = None;
        for id in ids {
            if !is_bundled(id, self.trust.bundled()) {
                continue;
            }
            match self.restore_one(host, id) {
                Ok(()) => {
                    report(&format!("restored {id}"));
                    restored = Some(format!("{} restored", removal::name_of(host, id)));
                }
                Err(error) => {
                    report(&format!("couldn't restore {id}: {error}"));
                    let name = removal::name_of(host, id);
                    failed = Some(format!("Couldn't restore {name}"));
                }
            }
        }
        // Its catalog may have a tab now, and the picker behind the manager lists the old ones.
        self.close_picker(host);
        self.rebuild_keymap(host);
        self.start_restored_shell(host, ids);
        if let Some(message) = failed {
            self.close_manager_with(window, &message);
        } else if self.trust.is_open() {
            self.trust.refresh_bundled(host, None);
        } else if let Some(message) = restored {
            self.notices.show_passing(window, &message);
        }
    }

    /// Loads the bundled plugin `id` if it isn't loaded and takes it off the list of removed
    /// ones.
    ///
    /// # Errors
    ///
    /// If it doesn't load, which leaves it removed, or the list can't be saved, which removes it
    /// again at the next start.
    fn restore_one(&mut self, host: &mut Host, id: &str) -> Result<(), String> {
        if !is_loaded(host, id) {
            // Building them again loses which of them a closed chart owned.
            let orphans = sources::orphans(host, id);
            // The app has the settings schemas from the start, for the removed plugins too.
            let _schema =
                removal::load_by_id(host, self.trust.modules(), self.trust.bundled(), id)?;
            let _tidied = sources::tidy(host, &orphans);
            if id == SAMPLE_SOURCE {
                self.give_charts_sample(host)?;
            }
        }
        preferences::of_mut(host)
            .and_then(|preferences| removal::drop_removed(preferences, id))
            .map_err(|error| error.to_string())
    }

    /// Gives the charts that opened with no source while the sample was removed its candles, as the
    /// start does, in one undo step. A workspace that started without the sample gets its node
    /// too; others keep theirs, which the host built again outside the history.
    fn give_charts_sample(&mut self, host: &mut Host) -> Result<(), String> {
        host.graph_mut().begin_group_with_label("Sample restored");
        let sample = workspace::sample_node(host).map_or_else(
            || workspace::add_sample(host).map_err(|error| error.to_string()),
            Ok,
        );
        let given = sample.and_then(|sample| {
            charts::place_missing_bars(host, &mut self.windows, &self.bars, Some(sample))?;
            let all: Vec<_> = host.graph().charts().map(|(chart, _)| chart).collect();
            charts::name_charts(host, &all)
        });
        host.graph_mut().end_group();
        given.map(|_| ())
    }

    /// Tells the shell again what it may show if a chart lost its prices with a removed plugin, or
    /// got them back, as after an undo.
    pub(super) fn sync_prices(&mut self, host: &mut Host) {
        let lost = removal::lost_prices(host);
        if lost != (host.command_state(None, PRICES_COMMAND) == Some(true)) {
            host.set_app_command_state(PRICES_COMMAND, lost.then_some(true));
            self.rebuild_keymap(host);
        }
    }

    /// Hands a removed plugin's source whose chart closed to another chart that draws it, such as
    /// a split, so the next save keeps it.
    ///
    /// The host can't change the owner of a node it only keeps, so the plugin loads for a moment,
    /// with no permissions, and no step runs meanwhile. A source that doesn't build that way
    /// stays as it is, and isn't tried again.
    pub(crate) fn keep_drawn_sources(&mut self, host: &mut Host) {
        // An edit would join the palette's preview, which the user may take back.
        if self.palette.layer.is_previewing() {
            return;
        }
        for id in sources::drawn_orphans(host) {
            let table = self.trust.bundled();
            if is_loaded(host, &id) || !is_bundled(&id, table) || !self.trust.try_hand_over(&id) {
                continue;
            }
            let ungranted: Vec<_> = self
                .trust
                .bundled()
                .iter()
                .map(|plugin| Bundled {
                    grants: Vec::new(),
                    ..plugin.clone()
                })
                .collect();
            let orphans = sources::orphans(host, &id);
            let loaded = removal::load_by_id(host, self.trust.modules(), &ungranted, &id);
            if loaded.is_ok() {
                host.graph_mut().begin_group_with_label(sources::TIDY);
                let _settled = sources::settle(host, &orphans);
                host.graph_mut().end_group();
            }
            let unloaded = loaded.and_then(|_| {
                host.unload_plugin_keeping(&id)
                    .map_err(|error| error.to_string())
            });
            match unloaded {
                Ok(_) if !sources::drawn_orphans(host).contains(&id) => {
                    self.trust.handed_over(&id);
                }
                Ok(_) => report(&format!("couldn't keep a source of {id} for a chart")),
                Err(error) => report(&format!("couldn't hand over a source of {id}: {error}")),
            }
        }
    }

    /// Starts the configured shell again if it's among the restored plugins `ids` and no shell
    /// runs. One the user switched away from stays off.
    fn start_restored_shell(&mut self, host: &mut Host, ids: &[String]) {
        let choice =
            ShellChoice::from_settings(&preferences::of(host).app(&crate::SETTINGS.to_schema()));
        let came_back = ids
            .iter()
            .any(|id| choice == ShellChoice::Plugin(id.clone()) && is_loaded(host, id));
        if came_back && host.shell().is_none() {
            shell::start(host, &self.theme, &self.keymap);
        }
    }

    /// Names, in the window the user works in, the removed plugin that `chart` has a series of,
    /// which is why the chart has no type to change. Says whether there is one.
    pub(super) fn notice_removed_series(&mut self, host: &Host, chart: ChartId) -> bool {
        let name = host
            .graph()
            .series_in_order()
            .filter(|(_, series)| series.placements.iter().any(|at| at.chart == chart))
            .find_map(|(_, series)| host.removed_plugins().get(&series.kind));
        let (Some(name), Some(window)) = (name, self.trust_window()) else {
            return false;
        };
        self.notices
            .show_passing(window, &format!("{name} removed"));
        true
    }

    /// Closes the plugin manager, which would cover it, and says `message` in `window`.
    fn close_manager_with(&mut self, window: WindowKey, message: &str) {
        self.trust.close_manager();
        self.notices.show_passing(window, message);
    }
}

#[cfg(test)]
mod tests;
