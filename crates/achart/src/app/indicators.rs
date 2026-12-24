//! Taking indicators off a chart (#176), from the search, a chart's menu or their settings page.

use achart_core::{ChartId, NodeId};
use achart_desktop::{ChartWindow, Host, WindowKey};
use achart_draw::input::TextEvent;
use achart_host::shell::KeyboardTarget;

use super::AChart;
use crate::indicators::{self, Indicator};
use crate::settings_ui::search::Destination;
use crate::{charts, report};

/// What a window shows in place of the search with nothing to remove.
pub(super) const NO_INDICATORS: &str = "No indicators";

impl AChart {
    /// Opens the search on the indicators of the chart in `window` whose menu has Remove indicator,
    /// and gives that chart the focus. The shell sends that for nothing else: a key goes to
    /// [`run_command`](Self::run_command).
    pub(super) fn removals_from_menu(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let pressed = self.windows.context_press(window).map(|press| press.chart);
        if let Some(chart) = pressed.filter(|&chart| host.graph().chart(chart).is_some()) {
            // The search is about the focused chart, the rows that add to it too.
            let target = KeyboardTarget::Chart(chart);
            if let Err(error) = self.windows.set_keyboard_target(host, window, target) {
                report(&format!("couldn't give {chart} the focus: {error}"));
            }
        }
        self.search_removals(host, window)
    }

    /// Opens the search in `window` on the rows that remove an indicator of the chart it focuses,
    /// or says that it has none.
    pub(super) fn search_removals(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        if chart.is_none_or(|chart| indicators::on(host, chart).is_empty()) {
            self.notices.show_passing(window, NO_INDICATORS);
            return true;
        }
        let opened = self.open_palette(host, window, None, None);
        let remove = TextEvent::Commit("remove ".into());
        let typed = self.route_text_to_palette(host, window, &remove);
        opened | typed.unwrap_or_default()
    }

    /// Removes the indicator the search in `window` listed whose node has the number `which`, or
    /// every one it listed if `which` is empty, with a toast. Returns whether the windows draw
    /// again.
    pub(super) fn remove_listed(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        which: &str,
    ) -> bool {
        // What the search shows on the chart isn't there to remove.
        self.before_outside_edit(host);
        let Some(chart) = self.windows.window(window).and_then(ChartWindow::focus) else {
            return false;
        };
        let listed = &self.palette.inputs.indicators;
        let mut wanted = indicators::on(host, chart);
        wanted.retain(|one| {
            let is_named = which.is_empty() || one.node.index().to_string() == which;
            is_named && listed.iter().any(|listed| listed.node == one.node)
        });
        self.take_off(host, window, (chart, &wanted))
    }

    /// Removes the indicator `node`, whose settings are open in `window`, and shows its plugin's
    /// page in their place.
    pub(super) fn remove_shown(&mut self, host: &mut Host, window: WindowKey, node: NodeId) {
        self.before_outside_edit(host);
        let chart = self.settings.as_ref().and_then(|settings| settings.chart);
        let Some(chart) = chart else {
            return;
        };
        let mut wanted = indicators::on(host, chart);
        wanted.retain(|one| one.node == node);
        let _there = self.take_off(host, window, (chart, &wanted));
        if host.graph().description(node).is_none()
            && let (Some(settings), Some(one)) = (&mut self.settings, wanted.pop())
        {
            settings.open_destination(host, Destination::Plugin(one.plugin));
        }
    }

    /// Takes `wanted` off `chart` as one undo step, whose toast shows in `window`, or says there that
    /// it couldn't. Returns whether there was one to take.
    fn take_off(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        (chart, wanted): (ChartId, &[Indicator]),
    ) -> bool {
        let (removed, couldnt) = match wanted {
            [] => return false,
            [one] => (one.removed_label(), format!("Couldn't remove {}", one.name)),
            several => (
                indicators::removed_label(several.len()),
                format!("Couldn't remove {} indicators", several.len()),
            ),
        };
        let from = charts::name_among(host, &self.windows, window, chart);
        let label = from.map_or_else(
            || removed.clone(),
            |chart| format!("{removed} from {chart}"),
        );
        let nodes: Vec<_> = wanted.iter().map(|one| one.node).collect();
        let done = self.with_kept(host, &[chart], |app, host| {
            indicators::remove(host, &mut app.windows, (chart, &nodes), &label)
        });
        if let Err(error) = done {
            report(&format!("{couldnt}: {error}"));
            self.notices.show_passing(window, &couldnt);
            return true;
        }
        self.show_undo_toast(host, window)
    }

    /// Tells the shell whether a chart's menu can remove an indicator, once that changes. One that
    /// the search only shows doesn't count.
    pub(super) fn sync_indicators(&mut self, host: &mut Host) {
        if self.palette.layer.is_previewing() {
            return;
        }
        let any = indicators::any(host);
        if any != self.told.has_indicators {
            self.told.has_indicators = any;
            self.rebuild_keymap(host);
        }
    }
}
