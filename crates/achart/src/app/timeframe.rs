//! What the app adds to a timeframe the shell sets. The host loads the bars and names the chart by
//! them, in one step (engine ADR 0064). A source marks the setting that picks it with the alias
//! "timeframe" ([`is_timeframe`](crate::charts::is_timeframe)).

use achart_core::ChartId;
use achart_desktop::{Host, OpenedEntry, ShellEffect, Subject, TimeframeOutcome, WindowKey};
use achart_host::Command;

use super::{AChart, walk_once};
use crate::charts::{self, NotOpened};
use crate::report;
use crate::toast::Walk;

/// The label of the undo step that loads another timeframe.
const CHANGED: &str = "Timeframe changed";

/// The commands `shell.default` runs when the host refused the timeframe it set, since the host
/// tells the app nothing of a refused call. The first is for a timeframe the chart's source doesn't
/// offer, the second for one it offers and can't load. Only the shell has them.
const NOT_OFFERED: &str = "chart.timeframe.not-offered";
const NOT_LOADED: &str = "chart.timeframe.not-loaded";

/// The commands for the shell alone, which says with them why the host refused a timeframe.
pub(super) fn refusal_commands() -> [Command; 2] {
    [
        Command::new(NOT_OFFERED, "No such timeframe"),
        Command::new(NOT_LOADED, "Timeframe didn't load"),
    ]
}

impl AChart {
    /// Does what is left to do after the shell set a timeframe, as `effect` says: names the step in
    /// which the host loaded it, or says that the chart's source has none. The windows draw again.
    pub(super) fn timeframe_set(&mut self, host: &mut Host, effect: &ShellEffect) -> bool {
        if let ShellEffect::TimeframeChanged {
            window,
            chart,
            old,
            opened,
        } = effect
        {
            self.name_timeframe_step(host, (*window, *chart), old, opened);
        } else if let ShellEffect::SetTimeframe {
            window, timeframe, ..
        } = effect
        {
            self.has_no_timeframe(*window, timeframe);
        }
        true
    }

    /// Says in `window` that a chart there can't load `timeframe`: it has no source, or one that
    /// doesn't say which of its settings picks it. Nothing changed, and the windows draw the notice.
    fn has_no_timeframe(&mut self, window: WindowKey, timeframe: &str) {
        let error = NotOpened::NoTimeframe;
        report(&format!("couldn't show {timeframe}: {error}"));
        self.notices.show_passing(window, error.label());
    }

    /// Says in `window` why the host refused a timeframe, if `command` is the shell's for that, and
    /// returns whether it is.
    pub(super) fn timeframe_refused(&mut self, window: WindowKey, command: &str) -> bool {
        let error = match command {
            NOT_OFFERED => NotOpened::NoTimeframe,
            NOT_LOADED => NotOpened::Graph("the source can't load that timeframe".into()),
            _ => return false,
        };
        report(&format!("couldn't change the timeframe: {error}"));
        self.notices.show_passing(window, error.label());
        true
    }

    /// Makes the host's step that loaded another timeframe on `chart` again, as `opened` says, but
    /// with a [name](CHANGED) for the undo, and without making `chart` the owner of a source that
    /// belonged to no chart, such as the workspace's sample. An owned source goes with its chart, and
    /// a linked chart has to find each symbol in the source it owns.
    ///
    /// The host's own step is taken back for it, so it has to be the last one. If it isn't, or can't
    /// be made again, it stays.
    fn name_timeframe_step(
        &mut self,
        host: &mut Host,
        (window, chart): (WindowKey, ChartId),
        old: &str,
        opened: &OpenedEntry,
    ) {
        let named = |host: &Host| host.graph().chart(chart).map(|it| it.timeframe.clone());
        let Some(timeframe) = named(host).filter(|_| host.graph().undo_label().is_none()) else {
            return;
        };
        if !matches!(
            walk_once(host, Walk::Undo),
            Ok(achart_core::Walked::Step { .. })
        ) {
            return;
        }
        let is_unowned = |host: &Host| {
            let graph = host.graph();
            graph.description(opened.node).is_some() && graph.owner(opened.node).is_none()
        };
        let was_unowned = is_unowned(host);
        let made = named(host).is_some_and(|name| name == old) && {
            host.graph_mut().begin_group_with_label(CHANGED);
            let set = self.windows.set_timeframe(host, window, chart, &timeframe);
            let mut is_made = matches!(set, Ok(TimeframeOutcome::Loaded { .. }));
            if is_made && was_unowned {
                is_made = host.set_owner(Subject::Node(opened.node), None).is_ok();
            }
            if is_made {
                host.graph_mut().end_group();
            } else {
                charts::abandon(host, &mut self.windows);
            }
            is_made
        };
        if !made && let Err(error) = walk_once(host, Walk::Redo) {
            report(&format!("couldn't show {timeframe} again: {error}"));
        }
    }
}

#[cfg(test)]
mod tests;
