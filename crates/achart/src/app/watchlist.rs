//! The watchlist panel in the app's windows: its commands, what the user does in it, its prices and
//! the row it marks (ADR 0006). The list is [`crate::watchlist`]'s.

use achart_core::{Graph, NodeId, Settings, Timestamp};
use achart_desktop::{ChartWindow, Host, WindowKey};
use achart_draw::Color;
use achart_host::catalog::EntryKind;
use achart_host::topics::{SymbolChange, TopicMessage as _};
use achart_host::{Listener, SettingsCodec as _};

use super::AChart;
use crate::bundled::{SHELL_DEFAULT, WATCHLIST, WATCHLIST_EDIT_TOPIC};
use crate::charts::{self, Picked};
use crate::report;
use crate::watchlist::{self, Direction, ListedSymbol, NotEdited};

/// The least time between two sets of new prices, a little under the event loop's timer
/// ([`crate::STEP_EVERY`]), so a tick that comes early still shows them. Prices come many times a
/// second on a long list, faster than anyone reads, and each set draws the whole window again.
const PRICES_EVERY: i64 = 200_000_000;

/// Two steps of the timer less than this apart mean that the computer's clock went back. Until it
/// catches up, the engine puts every step a nanosecond after the one before it, those the network
/// wakes too, which come between the timer's and which the app isn't told of.
const CLOCK_IS_BEHIND: i64 = 1_000;

/// The bundled shell's command that brings the watchlist to the front of a window's dock.
const SHOW_PANEL: &str = "show-panel.panel.watchlist";

/// What the source picker's next entry is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickFor {
    /// It opens on a chart.
    Chart,
    /// It joins the watchlist.
    Watchlist,
}

/// What the app knows of the watchlist panels. It starts anew with each workspace.
#[derive(Debug)]
pub(crate) struct WatchlistState {
    /// The symbols plugins publish, among them those clicked in the watchlist.
    symbols: Listener,
    /// The edits the panel asks for.
    edits: Listener,
    list: Option<ListRead>,
    shown: Option<Shown>,
    /// When the panels last got their rows, in the steps' time.
    shown_at: Timestamp,
    /// Whether prices came that no panel has got.
    has_new_prices: bool,
    /// The time of the last step of the timer. A step that the network wakes shares it, so the
    /// prices of several of those can go to the panels together.
    now: Timestamp,
}

/// The list as the graph held it at `revision`.
#[derive(Debug)]
struct ListRead {
    revision: u64,
    list: Vec<ListedSymbol>,
}

/// What the panels' rows were made of, but for the prices.
#[derive(Debug, PartialEq)]
struct Shown {
    /// The graph's revision, so the list's.
    revision: u64,
    panels: Vec<PanelMark>,
    /// The colour of an old price on the charted row, which changes with the theme.
    old_ink: Color,
}

/// The symbol a panel marks as its window's charted one, empty without one.
#[derive(Debug, PartialEq)]
struct PanelMark {
    panel: NodeId,
    active: String,
}

impl WatchlistState {
    pub(crate) fn new(host: &Host) -> Self {
        Self {
            symbols: host.bus().listen(SymbolChange::TOPIC),
            edits: host.bus().listen(WATCHLIST_EDIT_TOPIC),
            list: None,
            shown: None,
            shown_at: Timestamp(i64::MIN),
            has_new_prices: false,
            now: Timestamp(0),
        }
    }

    /// Notes the time of a step of the timer. While the clock is behind, the steps' time almost
    /// stands still ([`achart_desktop::step_time`]), so the wait for the next prices would last until
    /// it caught up. Each step of the timer shows them instead. This can go once the app builds on an
    /// engine with achartengine#1057, whose steps go on at their own pace.
    fn step(&mut self, now: Timestamp) {
        if now.0.saturating_sub(self.now.0) < CLOCK_IS_BEHIND {
            self.shown_at = Timestamp(i64::MIN);
        }
        self.now = now;
    }

    /// Whether prices came and the last ones showed long enough.
    fn prices_are_due(&self) -> bool {
        self.has_new_prices && self.now.0.saturating_sub(self.shown_at.0) >= PRICES_EVERY
    }

    /// The list the graph holds, read again only once the graph changed.
    fn list(&mut self, host: &Host) -> &[ListedSymbol] {
        let revision = host.graph().revision();
        let read = self.list.take().filter(|read| read.revision == revision);
        let read = read.unwrap_or_else(|| ListRead {
            revision,
            list: watchlist::symbols(host),
        });
        &self.list.insert(read).list
    }
}

/// What the panel asks for on [`WATCHLIST_EDIT_TOPIC`].
#[derive(Debug, PartialEq, Eq)]
enum Edit {
    /// To pick a symbol to add.
    Add,
    Remove(String),
    Move(String, Direction),
}

impl Edit {
    /// Reads the panel's message: `add`, or `remove`, `up` or `down`, a space and the symbol.
    fn parse(message: &[u8]) -> Option<Self> {
        let message = std::str::from_utf8(message).ok()?;
        if message == "add" {
            return Some(Self::Add);
        }
        let (verb, symbol) = message.split_once(' ')?;
        let symbol = symbol.to_owned();
        match verb {
            "remove" => Some(Self::Remove(symbol)),
            "up" => Some(Self::Move(symbol, Direction::Up)),
            "down" => Some(Self::Move(symbol, Direction::Down)),
            _ => None,
        }
    }
}

impl AChart {
    /// The open watchlist panels, each with its window.
    fn watchlists(&self, graph: &Graph) -> Vec<(WindowKey, NodeId)> {
        let mut open = Vec::new();
        for key in self.windows.keys() {
            let panels = self.windows.window(key).map(ChartWindow::panels);
            for &node in panels.unwrap_or_default() {
                if watchlist::is_panel(graph, node) {
                    open.push((key, node));
                }
            }
        }
        open
    }

    /// The watchlist open in `window`, if it has one, whether or not it's on screen.
    pub(crate) fn watchlist_in(&self, graph: &Graph, window: WindowKey) -> Option<NodeId> {
        self.watchlists(graph)
            .into_iter()
            .find(|&(key, _)| key == window)
            .map(|(_, node)| node)
    }

    /// Whether `window` last drew a watchlist. The shell leaves an open one out with its panels
    /// hidden, behind another panel, or in a narrow window. The engine tells an app only of unseen
    /// panels that hold a permission, as the watchlist does for its topics.
    fn has_watchlist_on_screen(&self, host: &Host, window: WindowKey) -> bool {
        self.watchlist_in(host.graph(), window).is_some_and(|node| {
            let unseen = self.windows.hidden_privileged_panels(host, window);
            unseen.iter().all(|panel| panel.node != node)
        })
    }

    /// Asks the sources, before the step at `now`, for the prices of every listed symbol while a
    /// watchlist is on screen, and for none otherwise, which closes their connections. A source hears
    /// of no other symbol.
    pub(super) fn quote_watchlist(&mut self, host: &mut Host, now: Timestamp) {
        self.watchlist.step(now);
        let windows = self.windows.keys();
        if windows
            .into_iter()
            .any(|window| self.has_watchlist_on_screen(host, window))
        {
            let list = self.watchlist.list(host);
            host.set_quoted_entries(list.iter().map(ListedSymbol::quoted_as));
        } else {
            host.set_quoted_entries([]);
        }
    }

    /// Hands each open watchlist its rows, at once if the list or the active chart changed, and
    /// every [`PRICES_EVERY`] if a price did. Returns whether one looks different, so the windows
    /// draw again.
    pub(super) fn show_quotes(&mut self, host: &mut Host) -> bool {
        self.watchlist.has_new_prices |= host.take_quotes_changed();
        let panels = self.watchlists(host.graph()).into_iter();
        let shown = Shown {
            revision: host.graph().revision(),
            panels: panels
                .map(|(window, panel)| PanelMark {
                    panel,
                    active: self.active_symbol(host, window).unwrap_or_default(),
                })
                .collect(),
            old_ink: watchlist::rows::old_price_ink(&self.theme),
        };
        if !self.watchlist.prices_are_due() && self.watchlist.shown.as_ref() == Some(&shown) {
            return false;
        }
        let mut changed = false;
        for PanelMark { panel, active } in &shown.panels {
            let list = self.watchlist.list(host);
            let (data, licence) = watchlist::rows::data(host, list, active, shown.old_ink);
            match host.set_panel_data(*panel, data, licence) {
                Ok(different) => changed |= different,
                Err(error) => report(&format!("couldn't show the watchlist's rows: {error}")),
            }
        }
        self.watchlist.shown = Some(shown);
        self.watchlist.shown_at = self.watchlist.now;
        self.watchlist.has_new_prices = false;
        changed
    }

    /// Shows the watchlist in `window`, or hides it if it's on screen, and says whether the windows
    /// draw again. Opening the panel and closing it are undo steps. One the shell left out only
    /// comes back to the dock, which is a choice of view like "Toggle panels" and no step.
    pub(super) fn toggle_watchlist(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let hides = self.has_watchlist_on_screen(host, window);
        if !hides {
            let is_shown = self.windows.shell_command(host, window, SHOW_PANEL);
            let is_open = self.watchlist_in(host.graph(), window).is_some();
            if !is_shown && has_bundled_shell(host) {
                // It refuses only for want of room.
                self.notices.show_passing(window, "Window too narrow");
                return true;
            }
            if is_open {
                if !is_shown {
                    self.notices.show_passing(window, "Watchlist unavailable");
                }
                return true;
            }
        }
        self.before_outside_edit(host);
        let before = self.windows.keys();
        if let Err(error) = self.open_or_close(host, window) {
            report(&format!("couldn't show or hide the watchlist: {error}"));
            self.notices.show_passing(window, "Watchlist unavailable");
        }
        // A window that held the panel alone closes with it.
        self.forget_gone(host, &before);
        true
    }

    /// Closes the watchlist open in `window`, or opens one, as one undo step.
    fn open_or_close(&mut self, host: &mut Host, window: WindowKey) -> Result<(), String> {
        let open = self.watchlist_in(host.graph(), window);
        let label = if open.is_some() {
            "Watchlist hidden"
        } else {
            "Watchlist shown"
        };
        host.graph_mut().begin_group_with_label(label);
        let made = match open {
            Some(panel) => {
                let closed = self.windows.close_panel(host, window, panel);
                closed.map(drop).map_err(|error| error.to_string())
            }
            None => open_panel(host, &mut self.windows, window),
        };
        host.graph_mut().end_group();
        made
    }

    /// Whether the window with the keyboard shows the watchlist, for the menus to mark.
    pub(super) fn shows_watchlist(&self, host: &Host) -> Option<bool> {
        let window = self.trust_window()?;
        Some(self.has_watchlist_on_screen(host, window))
    }

    /// Opens the source picker, whose next entry joins the watchlist instead of opening on the
    /// chart.
    pub(super) fn pick_for_watchlist(&mut self, host: &mut Host) -> bool {
        let opened = self.open_picker(host);
        if opened {
            self.pick_for = PickFor::Watchlist;
        }
        opened
    }

    /// Adds the entry the user picked to the watchlist and closes the picker, or says in the
    /// picker why it can't.
    pub(super) fn add_picked(&mut self, host: &mut Host, picked: &Picked) {
        self.before_outside_edit(host);
        if let Err(error) = watchlist::add(host, &picked.plugin, &picked.entry) {
            if let Some(picker) = &mut self.picker {
                picker.notice(error.label());
            }
            return;
        }
        self.close_picker(host);
        if let EntryKind::Symbol(symbol) = &picked.entry.kind {
            self.offer_undo(host, picked.window, format!("{symbol} added"));
        }
    }

    /// Takes the symbol of the chart with the keyboard in `window` off the watchlist.
    pub(super) fn unlist_active(&mut self, host: &mut Host, window: WindowKey) -> bool {
        self.active_symbol(host, window)
            .is_some_and(|symbol| self.unlist(host, window, &symbol))
    }

    /// Takes `symbol` off the watchlist, offers in `window` to undo it, and says whether the windows
    /// draw again.
    fn unlist(&mut self, host: &mut Host, window: WindowKey, symbol: &str) -> bool {
        self.before_outside_edit(host);
        let removed = watchlist::remove(host, symbol);
        if removed == Ok(true) {
            self.offer_undo(host, window, format!("{symbol} removed"));
        }
        self.edited_or_notice(window, removed)
    }

    /// Shows a toast in `window` that says what `label` did, with a button to undo it.
    fn offer_undo(&mut self, host: &Host, window: WindowKey, label: String) {
        let revision = self.content_revision(host);
        self.toasts.edited(window, label, revision);
    }

    /// Whether the windows draw again after an edit of the list: it changed, or a notice in `window`
    /// says why it couldn't.
    fn edited_or_notice(&mut self, window: WindowKey, edited: Result<bool, NotEdited>) -> bool {
        edited.unwrap_or_else(|error| {
            self.notices.show_passing(window, error.label());
            true
        })
    }

    /// The symbol of the chart that has, or last had, the keyboard in `window`.
    fn active_symbol(&self, host: &Host, window: WindowKey) -> Option<String> {
        let chart = self.windows.window(window).and_then(ChartWindow::focus)?;
        let state = host.graph().chart(chart)?;
        Some(state.symbol.clone()).filter(|symbol| !symbol.is_empty())
    }

    /// Does what the user asked for in a watchlist: opens the symbol they clicked, or edits the
    /// list. Returns whether the windows draw again.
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
        // Only the last of several clicks between two deliveries counts.
        let mut redraw = clicked
            .last()
            .is_some_and(|symbol| self.open_listed(host, window, symbol));
        for edit in edits.iter().filter_map(|edit| Edit::parse(&edit.message)) {
            redraw |= match edit {
                Edit::Add => self.pick_for_watchlist(host),
                Edit::Remove(symbol) => self.unlist(host, window, &symbol),
                Edit::Move(symbol, direction) => {
                    self.before_outside_edit(host);
                    let moved = watchlist::shift(host, &symbol, direction);
                    self.edited_or_notice(window, moved)
                }
            };
        }
        redraw
    }

    /// Opens the listed `symbol` on the chart that has, or last had, the keyboard in `window`,
    /// and on the charts linked to it. The chart keeps its timeframe if the entry offers it.
    fn open_listed(&mut self, host: &mut Host, window: WindowKey, symbol: &str) -> bool {
        let list = self.watchlist.list(host);
        let Some(one) = list.iter().find(|one| one.symbol == symbol).cloned() else {
            return false;
        };
        let Some(chart) = self.chart_or_notice(window) else {
            return true;
        };
        self.before_outside_edit(host);
        let shown = host.graph().chart(chart).map(|state| &state.timeframe);
        let same = shown.and_then(|shown| charts::timeframe_like(one.timeframes(), shown));
        let picked = Picked {
            plugin: one.plugin.clone(),
            timeframe: same.or_else(|| one.timeframes().first().map(|_shortest| 0)),
            entry: one.entry(),
            window,
            chart,
        };
        self.open_picked(host, &picked)
    }
}

/// Whether `shell.default` runs, whose commands the app knows.
pub(super) fn has_bundled_shell(host: &Host) -> bool {
    host.shell() == Some(SHELL_DEFAULT) && host.shell_failure().is_none()
}

/// Opens a watchlist in `window`.
pub(crate) fn open_panel(
    host: &mut Host,
    windows: &mut achart_desktop::Windows,
    window: WindowKey,
) -> Result<(), String> {
    let settings = Settings::new()
        .encode()
        .map_err(|error| error.to_string())?;
    windows
        .open_panel(host, window, WATCHLIST, settings)
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
