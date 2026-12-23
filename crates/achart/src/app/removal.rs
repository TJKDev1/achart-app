//! Removing and restoring the bundled plugins while the app runs (#74): what the plugin
//! manager, a chart's Restore and the restore commands ask for.

use achart_core::ChartId;
use achart_desktop::{Host, ManagerRequest, ShellChoice, UnloadError, WindowKey};
use achart_host::settings_schema::ToSchema;

use super::AChart;
use crate::bundled::{SAMPLE_SOURCE, is_loaded};
use crate::installed::is_bundled;
use crate::removal::rows::Usage;
use crate::removal::sources;
use crate::{charts, preferences, removal, report, shell, workspace};

/// Whether a chart's prices are drawn by a series whose plugin the user removed.
pub(super) fn lost_prices(host: &Host) -> bool {
    let graph = host.graph();
    graph
        .charts()
        .filter_map(|(chart, _)| charts::candles_of(graph, chart))
        .any(|(_, series)| host.removed_plugins().contains_key(&series.kind))
}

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
                self.sync_toggles(host);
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
        self.sync_toggles(host);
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
            sources::settle_orphans(host, &orphans);
            let _refed = sources::feed_all_moved(host);
            let _replaced = sources::drop_all_replaced(host);
            if id == SAMPLE_SOURCE {
                self.give_charts_sample(host)?;
            }
        }
        preferences::of_mut(host)
            .and_then(|preferences| removal::drop_removed(preferences, id))
            .map_err(|error| error.to_string())
    }

    /// Gives a workspace that started without the sample source its node, and the charts that
    /// have had no source since their candles, as the start does, in one undo step. Most
    /// workspaces have the node already, and the host built it again outside the history.
    fn give_charts_sample(&mut self, host: &mut Host) -> Result<(), String> {
        if workspace::sample_node(host).is_some() {
            return Ok(());
        }
        host.graph_mut().begin_group_with_label("Sample restored");
        let given = workspace::add_sample(host)
            .map_err(|error| error.to_string())
            .and_then(|sample| {
                charts::place_missing_bars(host, &mut self.windows, &self.bars, Some(sample))?;
                let all: Vec<_> = host.graph().charts().map(|(chart, _)| chart).collect();
                charts::name_charts(host, &all)
            });
        host.graph_mut().end_group();
        given.map(|_| ())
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
