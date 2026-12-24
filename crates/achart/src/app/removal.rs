//! Removing and restoring the bundled plugins while the app runs (#74): what the plugin
//! manager, a chart's Restore and the restore commands ask for.

use achart_core::ChartId;
use achart_desktop::{Host, ManagerRequest, ShellChoice, UnloadError, WindowKey, Windows};
use achart_host::settings_schema::ToSchema;

use super::AChart;
use crate::bundled::{Bundled, SAMPLE_SOURCE, is_loaded};
use crate::installed::is_bundled;
use crate::removal::PRICES_COMMAND;
use crate::removal::rows::Usage;
use crate::removal::sources;
use crate::toast::Walk;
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
            | ManagerRequest::Copy(_)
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
        // The host unloads nothing while the palette shows a preview.
        self.before_outside_edit(host);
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
        // A preview's undo group would take in what a restore edits.
        self.before_outside_edit(host);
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
            // While its plugin was away, nothing could tell the timeframe of a source.
            charts::tidy_names(host);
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

    /// Makes `edit`, which closes or changes `charts`, with the nodes the host keeps for them of
    /// removed plugins built. So a source that goes, changes owner or loses its readers does so in
    /// the user's own undo step, as if its plugin were there, and a restore finds it as it should
    /// be.
    ///
    /// Each plugin loads only for the edit, with no permissions, and no step runs meanwhile. One
    /// that doesn't load, or that a loaded plugin needs, stays out, since it couldn't be unloaded
    /// again; a restore then puts right what it can ([`sources::tidy`]).
    pub(super) fn with_kept<T>(
        &mut self,
        host: &mut Host,
        charts: &[ChartId],
        edit: impl FnOnce(&mut Self, &mut Host) -> T,
    ) -> T {
        let kept = sources::kept_for(host, charts);
        // The palette's preview holds an undo group open, which an unload mustn't happen in.
        self.before_outside_edit(host);
        let ungranted: Vec<_> = self
            .trust
            .bundled()
            .iter()
            .map(|plugin| Bundled {
                grants: Vec::new(),
                ..plugin.clone()
            })
            .collect();
        let modules = self.trust.modules();
        let mut loaded = Vec::new();
        for id in kept {
            if removal::is_needed(host, modules, &id) {
                continue;
            }
            match removal::load_by_id(host, modules, &ungranted, &id) {
                Ok(_) => loaded.push(id),
                Err(error) => report(&format!("couldn't build what {id} left: {error}")),
            }
        }
        let made = edit(self, host);
        // The last first, since a plugin may need one loaded before it.
        for id in loaded.into_iter().rev() {
            if let Err(error) = host.unload_plugin_keeping(&id) {
                report(&format!("{id} runs until quit: {error}"));
            }
        }
        made
    }

    /// Runs `call`, in which the shell may close charts. The engine does that without asking the app,
    /// so a chart that closes takes its sources along, but not those of a removed plugin. If it
    /// owned any, the app makes the close again ([`Self::close_again`]).
    pub(crate) fn keep_closed<T>(
        &mut self,
        host: &mut Host,
        call: impl FnOnce(&mut Self, &mut Host) -> T,
    ) -> T {
        let before: Vec<ChartId> = host.graph().charts().map(|(chart, _)| chart).collect();
        let made = call(self, host);
        let is_gone = |chart: &ChartId| host.graph().chart(*chart).is_none();
        let closed: Vec<ChartId> = before.into_iter().filter(is_gone).collect();
        if sources::owns_kept(host, &closed) {
            self.close_again(host, &closed);
        }
        made
    }

    /// Takes back the steps that just closed `closed` and closes the charts again, as many at once
    /// as before, with what they own of removed plugins there ([`Self::with_kept`]). So each close
    /// stays one step, which settles their sources too.
    ///
    /// If the shell did more than close charts, its steps stay as they are, and a restore settles
    /// the sources ([`sources::tidy`]).
    fn close_again(&mut self, host: &mut Host, closed: &[ChartId]) {
        // For each step the windows and the charts it closed, the last step first.
        let mut steps: Vec<(Vec<WindowKey>, Vec<ChartId>)> = Vec::new();
        let mut waiting = closed.to_vec();
        while !waiting.is_empty() {
            let open = self.windows.keys();
            // The engine doesn't label a close.
            if host.graph().undo_label().is_some() || !self.walk_step(host, Walk::Undo) {
                break;
            }
            let (back, gone): (Vec<_>, Vec<_>) = waiting
                .iter()
                .partition(|&&chart| host.graph().chart(chart).is_some());
            let mut windows = self.windows.keys();
            windows.retain(|key| !open.contains(key));
            let is_close = !back.is_empty();
            steps.push((windows, back));
            waiting = gone;
            if !is_close {
                break;
            }
        }
        if !waiting.is_empty() {
            for _ in steps {
                self.walk_step(host, Walk::Redo);
            }
            return;
        }
        self.with_kept(host, closed, |app, host| {
            for (windows, charts) in steps.iter().rev() {
                host.graph_mut().begin_group();
                for &window in windows {
                    app.windows.close(host, window);
                }
                for &chart in charts {
                    close_pane(&mut app.windows, host, chart);
                }
                host.graph_mut().end_group();
            }
        });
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

/// Closes `chart` in its window, unless it went with the window already.
fn close_pane(windows: &mut Windows, host: &mut Host, chart: ChartId) {
    let Some(state) = host.graph().chart(chart) else {
        return;
    };
    let window = WindowKey(state.window.0);
    if let Err(error) = windows.close_chart(host, window, chart) {
        report(&format!("couldn't close {chart} again: {error}"));
    }
}

#[cfg(test)]
mod tests;
