//! The watchlist panel in the app's windows: its commands, what the user does in it, and the
//! row it marks (ADR 0006). The list and its sources are [`crate::watchlist`]'s.

use achart_core::{ChartId, Graph, Timestamp, Walked};
use achart_desktop::{ChartWindow, Host, WindowKey};
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_host::{Listener, catalog::EntryKind};

use super::{AChart, SHOW_WATCHLIST, walk_once};
use crate::bundled::{WATCHLIST, WATCHLIST_ACTIVE_TOPIC, WATCHLIST_EDIT_TOPIC};
use crate::charts::{self, Picked};
use crate::report;
use crate::toast::Walk;
use crate::watchlist::{self, Listed};

/// The panel's message that asks for a symbol to add.
const ADD: &str = "add";
/// What the panel's message that asks to remove a symbol starts with.
const REMOVE: &str = "remove ";
/// The least time between two wakes of the sources: a little under the event loop's timer
/// ([`crate::STEP_EVERY`]), so a tick that comes early still wakes them.
///
/// Prices reach the panel over feedback edges, for which the loop steps again at once, with
/// `before_step`. Without this every price would wake every source.
const WAKE_EVERY: i64 = 200_000_000;
/// How often the panels look at the time, to mute a price that stopped coming.
const LOOK_EVERY: i64 = 60_000_000_000;

/// What the watchlist panel and the app tell each other.
#[derive(Debug)]
pub(crate) struct WatchlistLinks {
    /// The symbols plugins publish, among them those clicked in the watchlist.
    symbols: Listener,
    /// The adds and removes the panel asks for.
    edits: Listener,
    /// Whether the open picker adds to the watchlist rather than to a chart.
    pub(super) adding: bool,
    /// The active symbol the panels last heard, and the graph's revision then: an edit may
    /// build a panel again, which then has to hear it again.
    told: Option<(u64, String)>,
    /// The graph's revision when the list and its sources last matched.
    settled: Option<u64>,
    /// When the sources were last woken.
    woken: Option<Timestamp>,
    /// When the panels were last woken to look at the time.
    looked: Option<Timestamp>,
}

impl WatchlistLinks {
    pub(crate) fn new(host: &Host) -> Self {
        Self {
            symbols: host.bus().listen(SymbolChange::TOPIC),
            edits: host.bus().listen(WATCHLIST_EDIT_TOPIC),
            adding: false,
            told: None,
            settled: None,
            woken: None,
            looked: None,
        }
    }

    /// Forgets what it knew of the graph, as when another workspace takes its place.
    pub(crate) fn forget(&mut self) {
        self.told = None;
        self.settled = None;
    }
}

/// Whether `every` has passed at `now` since `last`, which then becomes `now`.
fn is_due(last: &mut Option<Timestamp>, now: Timestamp, every: i64) -> bool {
    let due = last.is_none_or(|last| now.0.saturating_sub(last.0) >= every);
    if due {
        *last = Some(now);
    }
    due
}

impl AChart {
    /// Wakes every source if a tick of the timer is due at `now`, so each decides whether it has
    /// something to do, such as a bar to add or a reconnect whose wait is over. Wakes the
    /// watchlists every minute, since a price that stops coming doesn't.
    pub(super) fn wake_sources(&mut self, host: &mut Host, now: Timestamp) {
        if is_due(&mut self.watchlist.woken, now, WAKE_EVERY) {
            for source in charts::sources(host.graph()) {
                host.graph_mut().wake(source);
            }
        }
        if is_due(&mut self.watchlist.looked, now, LOOK_EVERY) {
            for panel in watchlist::panels(host.graph()) {
                host.graph_mut().wake(panel);
            }
        }
    }

    /// Shows the watchlist in `window`, or hides it, and says whether the windows draw again.
    pub(super) fn toggle_watchlist(&mut self, host: &mut Host, window: WindowKey) -> bool {
        self.before_outside_edit(host);
        let done = if watchlist::panel_in(host, &self.windows, window).is_some() {
            watchlist::hide(host, &mut self.windows, window)
        } else {
            watchlist::show(host, &mut self.windows, window)
        };
        if let Err(error) = done {
            report(&format!("couldn't show or hide the watchlist: {error}"));
            self.notices.show_passing(window, "Watchlist unavailable");
        }
        self.watchlist.settled = Some(host.graph().revision());
        true
    }

    /// Sets whether the window with the keyboard shows the watchlist, for the menus to mark.
    pub(super) fn sync_watchlist_toggle(&self, host: &mut Host) {
        let shows = self
            .trust_window()
            .map(|window| watchlist::panel_in(host, &self.windows, window).is_some());
        if host.command_state(None, SHOW_WATCHLIST) != shows {
            host.set_app_command_state(SHOW_WATCHLIST, shows);
        }
    }

    /// Opens the source picker, whose next entry joins the watchlist instead of opening on the
    /// chart.
    pub(super) fn pick_for_watchlist(&mut self, host: &mut Host) -> bool {
        let opened = self.open_picker(host);
        self.watchlist.adding = opened;
        opened
    }

    /// Adds the entry the user picked to the watchlist and closes the picker, or says in the
    /// picker why it can't.
    pub(super) fn add_picked(&mut self, host: &mut Host, picked: &Picked) {
        let added = watchlist::add(host, &mut self.windows, &picked.plugin, &picked.entry);
        if let Err(error) = added {
            if let watchlist::NotAdded::Graph(error) = &error {
                report(&format!("couldn't add {}: {error}", picked.entry.id));
            }
            if let Some(picker) = &mut self.picker {
                picker.notice(error.label());
            }
            return;
        }
        self.close_picker(host);
        if let EntryKind::Symbol(symbol) = &picked.entry.kind {
            self.watchlist_edited(host, picked.window, format!("{symbol} added"));
        }
    }

    /// Takes the symbol of the chart with the keyboard in `window` off the watchlist.
    pub(super) fn unlist_active(&mut self, host: &mut Host, window: WindowKey) -> bool {
        self.active_symbol(host, window)
            .is_some_and(|symbol| self.unlist(host, window, &symbol))
    }

    fn unlist(&mut self, host: &mut Host, window: WindowKey, symbol: &str) -> bool {
        self.before_outside_edit(host);
        match watchlist::remove(host, &mut self.windows, symbol) {
            Ok(true) => self.watchlist_edited(host, window, format!("{symbol} removed")),
            Ok(false) => return false,
            Err(error) => {
                report(&format!("couldn't remove {symbol}: {error}"));
                self.notices.show_passing(window, "Couldn't remove");
            }
        }
        true
    }

    /// Offers to undo the edit of the list just made.
    fn watchlist_edited(&mut self, host: &Host, window: WindowKey, label: String) {
        let revision = host.graph().revision();
        self.watchlist.settled = Some(revision);
        self.toasts.edited(window, label, revision);
    }

    /// The symbol of the chart that has, or last had, the keyboard in `window`.
    fn active_symbol(&self, host: &Host, window: WindowKey) -> Option<String> {
        let chart = self.windows.window(window).and_then(ChartWindow::focus)?;
        let state = host.graph().chart(chart)?;
        Some(state.symbol.clone()).filter(|symbol| !symbol.is_empty())
    }

    /// Tells the open watchlists the active chart's symbol when it changed.
    pub(super) fn name_active_symbol(&mut self, host: &Host) {
        let now = (
            host.graph().revision(),
            self.trust_window()
                .and_then(|window| self.active_symbol(host, window))
                .unwrap_or_default(),
        );
        if self.watchlist.told.as_ref() == Some(&now) || watchlist::panels(host.graph()).is_empty()
        {
            return;
        }
        let message = now.1.clone().into_bytes();
        match host.bus().publish(WATCHLIST_ACTIVE_TOPIC, message) {
            Ok(()) => self.watchlist.told = Some(now),
            Err(error) => report(&format!("couldn't mark the watchlist's row: {error}")),
        }
    }

    /// Does what the user asked for in a watchlist: opens the symbol they clicked, or adds or
    /// removes one. Returns whether the windows draw again.
    pub(super) fn hear_watchlist(&mut self, host: &mut Host) -> bool {
        // The panel publishes as it takes an input, and the bus delivers right after it.
        let window = self
            .latest_input
            .map(|(window, _)| window)
            .filter(|&window| self.windows.window(window).is_some());
        let clicked: Vec<String> = self
            .watchlist
            .symbols
            .take()
            .iter()
            .filter_map(|delivered| SymbolChange::decode(&delivered.message).ok())
            .filter(|change| change.source == WATCHLIST && change.group.is_none())
            .map(|change| change.symbol)
            .collect();
        let edits = self.watchlist.edits.take();
        let Some(window) = window else {
            return false;
        };
        let mut redraw = false;
        // Only the last of several clicks between two deliveries counts.
        if let Some(symbol) = clicked.last() {
            self.open_listed(host, window, symbol);
            redraw = true;
        }
        for edit in &edits {
            let Ok(edit) = std::str::from_utf8(&edit.message) else {
                continue;
            };
            if edit == ADD {
                redraw |= self.pick_for_watchlist(host);
            } else if let Some(symbol) = edit.strip_prefix(REMOVE) {
                redraw |= self.unlist(host, window, symbol);
            }
        }
        redraw
    }

    /// Opens the listed `symbol` on the chart that has, or last had, the keyboard in `window`,
    /// and on the charts linked to it. The chart keeps its timeframe if the entry offers it.
    fn open_listed(&mut self, host: &mut Host, window: WindowKey, symbol: &str) {
        // The panel marked the row at the click, so it hears the active symbol again even if
        // the chart keeps its own.
        self.watchlist.told = None;
        let list = watchlist::symbols(host.graph());
        let Some(one) = list.iter().find(|one| one.symbol() == symbol) else {
            return;
        };
        let Some(chart) = self.windows.window(window).and_then(ChartWindow::focus) else {
            return;
        };
        if shows(host.graph(), chart, one) {
            return;
        }
        self.before_outside_edit(host);
        if one.is_sample() {
            let at = (window, chart);
            match charts::open_sample(host, &mut self.windows, &self.bars, at) {
                Ok(()) => {
                    self.show_undo_toast(host, window);
                }
                Err(error) => {
                    report(&format!("couldn't open {symbol}: {error}"));
                    self.notices.show_passing(window, "Couldn't open");
                }
            }
            return;
        }
        let shown = host
            .graph()
            .chart(chart)
            .map(|state| state.timeframe.clone());
        let frames = &one.entry.timeframes;
        let same = frames
            .iter()
            .position(|frame| Some(frame.chart_timeframe()) == shown);
        let picked = Picked {
            plugin: one.plugin.clone(),
            entry: one.entry.clone(),
            timeframe: same.or_else(|| (!frames.is_empty()).then_some(0)),
            window,
            chart,
        };
        self.open_picked(host, &picked);
    }

    /// Fits the watchlist's sources to its panels after an edit that wasn't the app's, such as
    /// the shell's button that closes a panel, and says whether it changed anything.
    ///
    /// The shell opens and closes a panel as a step of its own, without the sources. The app
    /// takes that step back and makes its own, so one undo walks both. Anything else gets a step
    /// after it, which a walk carries on through ([`walk_through`](super::walk_through)).
    ///
    /// Right after an undo it waits for the next edit, since a step of its own would leave
    /// nothing to redo, unless a source runs that no row shows.
    pub(super) fn settle_watchlist(&mut self, host: &mut Host) -> bool {
        let revision = host.graph().revision();
        if self.watchlist.settled == Some(revision) || self.palette.layer.is_previewing() {
            return false;
        }
        let waits = host.graph().can_redo() && !watchlist::fetches_unseen(host);
        let needed = !waits && watchlist::needs_fit(host);
        if needed && !self.remake_panel_step(host) {
            watchlist::settle(host, &mut self.windows);
        }
        self.watchlist.settled = Some(host.graph().revision());
        needed
    }

    /// Tries the sources that don't run once more, after a plugin loaded or got other grants,
    /// and stops those that came back with it for symbols no longer listed.
    pub(super) fn refit_watchlist(&mut self, host: &mut Host) {
        self.before_outside_edit(host);
        watchlist::settle(host, &mut self.windows);
        self.watchlist.settled = Some(host.graph().revision());
    }

    /// Makes the last step again with the watchlist's sources in it, if that step opened or
    /// closed one watchlist and no window. A second watchlist opened in a window stays taken
    /// back, since it would show the same list. Returns whether it did either.
    fn remake_panel_step(&mut self, host: &mut Host) -> bool {
        let shown = |app: &Self, host: &Host| -> Vec<WindowKey> {
            let mut keys = app.windows.keys();
            keys.retain(|&key| watchlist::panel_in(host, &app.windows, key).is_some());
            keys
        };
        let (keys, after) = (self.windows.keys(), shown(self, host));
        let panels = watchlist::panels(host.graph()).len();
        if !self.walk_quietly(host, Walk::Undo) {
            return false;
        }
        let before = shown(self, host);
        let opened = after.iter().find(|key| !before.contains(key)).copied();
        let closed = before.iter().find(|key| !after.contains(key)).copied();
        let same_windows = self.windows.keys() == keys;
        let remade = match (opened, closed) {
            (Some(window), None) if same_windows => {
                watchlist::show(host, &mut self.windows, window).is_ok()
            }
            (None, Some(window)) if same_windows => {
                watchlist::hide(host, &mut self.windows, window).is_ok()
            }
            // The same windows show a watchlist as before, but one had a second: leave that
            // one closed.
            (None, None) => watchlist::panels(host.graph()).len() < panels,
            _ => false,
        };
        if !remade {
            self.walk_quietly(host, Walk::Redo);
        }
        remade
    }

    /// Walks the history one step without a toast, and says whether there was one.
    fn walk_quietly(&mut self, host: &mut Host, walk: Walk) -> bool {
        match walk_once(host, walk) {
            Ok(Walked::Step { app_edits, .. }) => {
                self.lay_out(host, &app_edits);
                true
            }
            Ok(_) => false,
            Err(error) => {
                report(&format!("couldn't {}: {error}", walk.verb()));
                false
            }
        }
    }
}

/// Whether `chart` already shows `one`, from the same source.
fn shows(graph: &Graph, chart: ChartId, one: &Listed) -> bool {
    let source = charts::source_of(graph, chart).or_else(|| {
        let (_, candles) = charts::candles_of(graph, chart)?;
        Some(candles.inputs.first()?.node)
    });
    let kind = source.and_then(|node| graph.description(node));
    graph
        .chart(chart)
        .is_some_and(|state| state.symbol == one.symbol())
        && kind.is_some_and(|description| description.kind == one.plugin)
}

#[cfg(test)]
mod tests;
