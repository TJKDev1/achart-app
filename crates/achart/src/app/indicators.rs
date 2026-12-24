//! Taking indicators off a chart (#176), from the search, a chart's menu or their settings page.

use achart_core::{ChartId, NodeId};
use achart_desktop::{Host, WindowKey};
use achart_draw::input::TextEvent;

use super::AChart;
use crate::indicators::{self, Indicator};
use crate::report;
use crate::settings_ui::search::Destination;

impl AChart {
    /// Opens the search on the indicators of the chart in `window` whose menu has Remove indicator,
    /// which may not have the focus. The shell sends that for nothing else: a key goes to
    /// [`run_command`](Self::run_command).
    pub(super) fn removals_from_menu(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let pressed = self.windows.context_press(window).map(|press| press.chart);
        let pressed = pressed.filter(|&chart| host.graph().chart(chart).is_some());
        let chart = pressed.or_else(|| self.windows.window(window)?.focus());
        self.search_removals(host, window, chart)
    }

    /// Opens the search in `window` on the rows that remove an indicator of `chart`, or says that it
    /// has none.
    pub(super) fn search_removals(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        chart: Option<ChartId>,
    ) -> bool {
        if chart.is_none_or(|chart| indicators::on(host, chart).is_empty()) {
            self.notices.show_passing(window, "No indicators");
            return true;
        }
        let opened = self.open_palette(host, window, None, None);
        self.list_removals(host, chart);
        let remove = TextEvent::Commit("remove ".into());
        let typed = self.route_text_to_palette(host, window, &remove);
        opened | typed.unwrap_or_default()
    }

    /// Removes the indicators that `which` names ([`indicators::named`]), with a toast in `window`.
    /// Returns whether they are there.
    pub(super) fn remove_indicators(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        which: &str,
    ) -> bool {
        // What the search shows on the chart isn't there to remove.
        self.before_outside_edit(host);
        let named = indicators::named(host, which);
        named.is_some_and(|(chart, wanted)| self.take_off(host, window, (chart, &wanted)))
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

    /// Takes `wanted` off `chart` as one undo step, whose toast shows in `window`. Returns whether
    /// there was one.
    fn take_off(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        (chart, wanted): (ChartId, &[Indicator]),
    ) -> bool {
        let label = match wanted {
            [] => return false,
            [one] => one.removed_label(),
            _ => indicators::removed_label(wanted.len()),
        };
        let nodes: Vec<_> = wanted.iter().map(|one| one.node).collect();
        let removed = self.with_kept(host, &[chart], |app, host| {
            indicators::remove(host, &mut app.windows, (chart, &nodes), &label)
        });
        if let Err(error) = removed {
            report(&format!("couldn't remove from {chart}: {error}"));
            self.notices.show_passing(window, "Couldn't remove it");
            return true;
        }
        self.show_undo_toast(host, window)
    }

    /// Tells the shell whether a chart's menu can remove an indicator, once that changes.
    pub(super) fn sync_indicators(&mut self, host: &mut Host) {
        let any = indicators::any(host);
        if any != self.told.has_indicators {
            self.told.has_indicators = any;
            self.rebuild_keymap(host);
        }
    }
}
