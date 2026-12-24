//! `shell.default`, AChart's bundled shell plugin with the Workstation layout (engine ADR 0064,
//! `docs/DESIGN-SYSTEM.md` §2 and §4).
//!
//! Workstation frames the chart area with collapsible chrome strips built on `achart-ui`: a top
//! bar with the symbol, chart tabs, timeframes, the chart type, Indicators and link at the left
//! and Search, Layout, the light or dark switch and Settings at the right; a left rail that holds
//! a pointer and the drawing tools, and hides while no tool plugin is loaded; a right panel dock,
//! the watchlist's slot, that collapses completely when a window has no panels so the chart keeps
//! the space; and a status bar with the source, its connection and the time zone. Over a single
//! chart, a pointer-transparent top-left price readout draws with theme tokens;
//! secondary-clicking a chart opens a surface-2 context menu.
//!
//! Modules:
//! - `state`: versioned binary layout persistence (`Save` / `Start`)
//! - `layout`: theme-scaled metrics and responsive strip geometry
//! - `chrome`: `achart-ui` widget trees for the top bar and the dock header
//! - `look`: how the bar's and the rail's controls look where the design differs from `achart-ui`
//! - `rail`: the drawing-tools rail and its tooltips
//! - `trade`: Trade mode, with the places of the order ticket and the positions and the controls that
//!   show them
//! - `readout`: the corner price readout
//! - `status`: the status bar
//! - `context`: chart context menu state, layout, drawing and input
//! - `surface`: `achart-ui` strip driving, surface drawing helpers and `Handled` constructors

mod chrome;
mod context;
mod layout;
mod look;
mod marks;
mod rail;
mod readout;
mod state;
mod status;
mod surface;
#[cfg(test)]
mod tests;
mod trade;

use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::Shell;
use achart_sdk::commands::{
    Chord, Command as DeclaredCommand, Commands, Key as ChordKey, Keybinding,
};
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::{
    Button, Input, Modifiers, PointerAction, PointerEvent, TextEvent, TouchPhase,
};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::host::command::Availability;
use achart_sdk::host::{ErrorKind, HostError};
use achart_sdk::palette::Scope;
use achart_sdk::panel::{Event, Handled, TextArea};
use achart_sdk::shell::{
    CommandName, Installed, Item, KeyboardTarget, ShellCall, ShellCallAnswer, ShellCommand,
    ShellInput, ShellViewed, WindowChart, WindowView,
};
use achart_sdk::view::{Direction, Place};
use achart_ui::Ui;

use chrome::{
    CHROME_STEP, CommandRef, Finish, Fit, Message, PALETTE_COMMAND, REMOVED_COMMAND, Tab, TopBar,
    active_tab, dock_header_tree, dock_title, has_app_command, price_is_removed, top_bar_tree,
    with_name_room,
};
use context::{ContextAction, ContextMenu, MenuView};
use layout::{
    Docked, Geometry, Metrics, Wanted, close_strip, contains, rail_lengths, to_window_rect,
};
use rail::{Rail, Tool, active_key, rail_tree, tip_after, tip_item, tools, written_labels};
use readout::{HeaderRoom, readout_item};
use state::LayoutState;
use status::{Mark, RightEnd, removed_mark, status_commands};
use surface::{
    Env, StripEdge, SurfaceCollector, draw_rail, drive, finish_top_bar, from_ui, ignored,
    map_cursor, popover_item, redraw_used, view_strip, with_redraw,
};
use trade::{MODE_COMMAND, Part, TradeBar, without_parts};

/// The app command id that opens the source picker when present in `Installed`.
const OPEN_COMMAND: &str = "open";

/// The app's commands that say in the window why the host refused a timeframe: the chart's source
/// doesn't offer it, or couldn't load it.
const TIMEFRAME_NOT_OFFERED: &str = "chart.timeframe.not-offered";
const TIMEFRAME_NOT_LOADED: &str = "chart.timeframe.not-loaded";

/// The shell's command that shows or hides the drawing tools' rail, titled "Toggle tools".
/// The id is still `toggle-toolbar`, so keymaps saved with it keep working.
pub(crate) const TOGGLE_TOOLS_COMMAND: &str = "toggle-toolbar";
/// The start of the command that shows the dock with the panel of the plugin whose id follows it. The
/// app sends it for a command of its own, so it isn't declared, and no menu has it.
const SHOW_PANEL_COMMAND: &str = "show-panel.";
/// Gives the keyboard to the chart its window shows alone, if another chart has it, which the app sends
/// after a window's first View. The manifest doesn't declare it, so nothing lists it.
const CLAIM_KEYBOARD_COMMAND: &str = "claim-keyboard";

/// Says that the command's window has closed, which the app sends since a shell isn't told. What the
/// window showed is no longer saved, and comes back if an undo opens the window again. The manifest
/// doesn't declare it, so nothing lists it.
const FORGET_WINDOW_COMMAND: &str = "forget-window";

/// Commands declared by `shell.default` and exposed in the keymap and command palette.
const COMMANDS: Commands = Commands {
    commands: &[
        DeclaredCommand::new("new-window", "New window"),
        DeclaredCommand::new("split-right", "Split chart right"),
        DeclaredCommand::new("split-below", "Split chart below"),
        DeclaredCommand::new("close-chart", "Close chart"),
        DeclaredCommand::new("toggle-toolbar", "Toggle tools"),
        DeclaredCommand::new("toggle-panels", "Toggle panels"),
        DeclaredCommand::new("show-all-charts", "Show all charts"),
        DeclaredCommand::new(MODE_COMMAND, "Trade mode"),
        DeclaredCommand::new(Part::Ticket.command(), Part::Ticket.name()),
        DeclaredCommand::new(Part::Positions.command(), Part::Positions.name()),
    ],
    keybindings: &[
        Keybinding {
            chord: Chord {
                modifiers: Modifiers::SHIFT,
                primary: true,
                key: ChordKey::Character("n"),
            },
            command: "new-window",
        },
        Keybinding {
            chord: Chord {
                modifiers: Modifiers::NONE,
                primary: false,
                key: ChordKey::Character("p"),
            },
            command: Part::Positions.command(),
        },
    ],
    menu: &[],
};

/// Dispatches shell host calls; tests substitute a recorder to run natively.
pub(crate) trait Actions {
    fn act(&mut self, call: ShellCall<'_>) -> Result<ShellCallAnswer, HostError>;

    /// Tells the host whether the user can see and run the shell's command `command`.
    fn set_availability(
        &mut self,
        command: &str,
        availability: Availability,
    ) -> Result<(), HostError>;
}

/// Host-call dispatcher backed by `achart_sdk::host::shell::call`.
#[derive(Debug, Default)]
struct HostActions;

impl Actions for HostActions {
    fn act(&mut self, call: ShellCall<'_>) -> Result<ShellCallAnswer, HostError> {
        achart_sdk::host::shell::call(call)
    }

    fn set_availability(
        &mut self,
        command: &str,
        availability: Availability,
    ) -> Result<(), HostError> {
        achart_sdk::host::command::set_availability(command, availability)
    }
}

/// Per-window UI state kept between `View` and `Input` requests.
#[derive(Debug)]
struct WindowChrome {
    /// Snapshot from the last `View` request for this window, less the panels in a [`Part`]'s
    /// place.
    view: WindowView,
    /// Layout rectangles computed during the last `View`.
    geometry: Geometry,
    /// Resolved theme metrics from the last `View`.
    metrics: Metrics,
    /// Widget state for the top bar and its dropdown menus.
    top_ui: Ui,
    /// Widget state for the left drawing-tools rail.
    rail_ui: Ui,
    /// Widget state for the right panel dock header.
    dock_ui: Ui,
    /// Widget state for the button that closes each part of Trade mode.
    part_uis: BTreeMap<Part, Ui>,
    /// Bounds of an open top-bar menu popover in window pixels, if any.
    top_popover: Option<Rect>,
    /// The status bar's mark while a plugin the app needs is removed.
    mark: Option<Mark>,
    /// Open chart context menu in this window, if any.
    context_menu: Option<ContextMenu>,
    /// The rail button whose tooltip shows, as `rail` numbers them.
    rail_tip: Option<usize>,
    /// The room the corner readout takes, while there is one.
    header_room: Option<HeaderRoom>,
    /// Which chrome strip last held the pointer, so moving out clears its hover state.
    pointer_zone: Option<Zone>,
    /// Set when a non-acting `FocusLost` closed an open menu/popover; the next acting event hands
    /// keyboard focus back to the active chart because `FocusLost` cannot make shell calls.
    release_keyboard_on_act: bool,
}

/// Which chrome surface the pointer was last over in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    TopBar,
    Rail,
    DockHeader,
    /// The button that closes a part of Trade mode, which has the rest of its area.
    ClosePart(Part),
    Mark,
    ContextMenu,
}

/// Workstation shell plugin state.
#[derive(Debug)]
pub(crate) struct Workstation<A = HostActions> {
    state: LayoutState,
    installed: Installed,
    windows: BTreeMap<WindowId, WindowChrome>,
    /// The node of the panel open for each part of Trade mode in each window, on show or not.
    parts: BTreeMap<(WindowId, Part), u64>,
    /// The windows the app is opening panels for parts in, until their next View lists them.
    opening: BTreeSet<WindowId>,
    actions: A,
    /// What the shell last told the host about each command that has nothing to show or hide while
    /// its plugins aren't installed.
    told: BTreeMap<&'static str, Availability>,
}

impl<A: Default> Default for Workstation<A> {
    fn default() -> Self {
        Self::with_actions(LayoutState::default(), A::default())
    }
}

impl<A> Workstation<A> {
    /// Builds a Workstation shell from `state` and an action backend.
    pub(crate) fn with_actions(state: LayoutState, actions: A) -> Self {
        Self {
            state,
            installed: Installed::default(),
            windows: BTreeMap::new(),
            parts: BTreeMap::new(),
            opening: BTreeSet::new(),
            actions,
            told: BTreeMap::new(),
        }
    }

    /// Other viewed windows besides `current`, in id order.
    ///
    /// The shell ABI sends per-window `View` requests and no `WindowClosed` event, so a closed
    /// destination is pruned if `MoveChart` rejects it.
    fn other_windows(&self, current: WindowId) -> Vec<WindowId> {
        self.windows
            .keys()
            .copied()
            .filter(|&id| id != current)
            .collect()
    }

    /// The drawing tools for the left rail, from the last `Installed` message.
    fn tools(&self) -> Vec<Tool> {
        tools(&self.installed)
    }

    /// Whether a window other than `current` has a chart, as last viewed.
    fn other_charts(&self, current: WindowId) -> bool {
        self.windows
            .iter()
            .any(|(&id, chrome)| id != current && !chrome.view.charts.is_empty())
    }

    /// The top bar's widget tree for `view`, fitted to `fit`, with the controls `trade` for trading.
    fn top_tree(
        &self,
        view: &WindowView,
        trade: Option<TradeBar>,
        fit: Fit<'_>,
    ) -> achart_ui::Widget<'static, Message> {
        let other = self.other_windows(view.window);
        top_bar_tree(
            view,
            &self.state,
            &TopBar {
                installed: &self.installed,
                other_windows: &other,
                other_charts: self.other_charts(view.window),
                has_tools: !self.tools().is_empty(),
                trade,
                fit,
            },
        )
    }

    fn active_chart_id(&self, window: WindowId) -> Option<ChartId> {
        let chrome = self.windows.get(&window)?;
        self.state.active_chart(&chrome.view).map(|chart| chart.id)
    }

    /// Inserts or updates the cached `View` snapshot, geometry and metrics for `view.window`.
    fn refresh_chrome(
        &mut self,
        view: &WindowView,
        geometry: Geometry,
        metrics: Metrics,
    ) -> &mut WindowChrome {
        let chrome = self
            .windows
            .entry(view.window)
            .or_insert_with(|| WindowChrome {
                view: view.clone(),
                geometry,
                metrics,
                top_ui: Ui::new(),
                rail_ui: Ui::new(),
                dock_ui: Ui::new(),
                part_uis: BTreeMap::new(),
                top_popover: None,
                mark: None,
                context_menu: None,
                rail_tip: None,
                header_room: None,
                pointer_zone: None,
                release_keyboard_on_act: false,
            });
        chrome.view = view.clone();
        chrome.geometry = geometry;
        chrome.metrics = metrics;
        chrome
    }

    /// The charts of `view` where `geometry` has them, with the corner readout whenever one chart
    /// fills that place, and where the readout's price is. Multi-chart split layouts
    /// (`chart: None`) don't expose per-pane rectangles in `WindowView`, so omitting the readout
    /// avoids drawing one chart's price across another pane.
    fn charts(
        &mut self,
        view: &WindowView,
        geometry: Geometry,
        metrics: &Metrics,
        measure: &dyn Measure,
    ) -> Vec<Item> {
        let area = geometry.charts;
        if area.width <= 0.0 || area.height <= 0.0 {
            return Vec::new();
        }
        let isolated = self.state.isolated_in(view);
        let single = isolated.or_else(|| view.charts.first().filter(|_| view.charts.len() == 1));
        let single = single.cloned().map(|chart| WindowChart {
            readout: chart.readout.filter(|_| !price_is_removed(&self.installed)),
            ..chart
        });
        let readout = single.and_then(|chart| {
            let readout = readout_item(&chart, area, metrics, measure)?;
            Some((chart, readout))
        });
        let header_width = self.windows.get_mut(&view.window).and_then(|chrome| {
            let (chart, readout) = readout.as_ref()?;
            let before = chrome.header_room.take();
            let room = HeaderRoom::after(before, chart, metrics, readout.width);
            Some(chrome.header_room.insert(room).width())
        });
        let readout = readout.map(|(_, readout)| readout);
        let mut items = vec![Item::Charts {
            area,
            chart: isolated.map(|chart| chart.id),
            legend: readout.as_ref().map(|readout| readout.legend),
            header_width,
        }];
        items.extend(readout.map(|readout| readout.item));
        items
    }

    /// The tooltip of the button under the pointer of the rail in `strip` of `window`.
    fn rail_tip(
        &self,
        window: WindowId,
        strip: layout::Strip,
        metrics: &Metrics,
        env: Env<'_>,
    ) -> Option<Item> {
        let index = self.windows.get(&window)?.rail_tip?;
        tip_item(index, &self.installed, strip, metrics, env)
    }

    /// Returns which chrome surface holds `point` in `window`, giving overlays priority over
    /// strips.
    fn zone_at(&self, window: WindowId, point: Point) -> Option<Zone> {
        let chrome = self.windows.get(&window)?;
        if chrome.context_menu.is_some() {
            return Some(Zone::ContextMenu);
        }
        if chrome.top_popover.is_some_and(|rect| contains(rect, point))
            || contains(chrome.geometry.top_bar.rect, point)
        {
            return Some(Zone::TopBar);
        }
        if chrome
            .geometry
            .rail
            .is_some_and(|strip| contains(strip.rect, point))
        {
            return Some(Zone::Rail);
        }
        if chrome
            .geometry
            .dock
            .is_some_and(|dock| contains(dock.header.rect, point))
        {
            return Some(Zone::DockHeader);
        }
        let is_on_close = |&part: &Part| {
            let place = chrome.geometry.part(part);
            place.is_some_and(|area| contains(close_strip(area, &chrome.metrics).rect, point))
        };
        if let Some(part) = Part::ALL.into_iter().find(is_on_close) {
            return Some(Zone::ClosePart(part));
        }
        if chrome
            .mark
            .as_ref()
            .is_some_and(|mark| contains(mark.rect, point))
        {
            return Some(Zone::Mark);
        }
        None
    }
}

impl<A: Actions> Workstation<A> {
    /// Sends a shell host call.
    ///
    /// Benign call errors (for example a chart or window that closed concurrently) are ignored at
    /// call sites because the next `View` refreshes the shell's snapshot.
    fn call(&mut self, call: ShellCall<'_>) -> Result<ShellCallAnswer, HostError> {
        self.actions.act(call)
    }

    /// Applies one UI message in `window` and dispatches any corresponding host calls.
    fn apply_message(&mut self, window: WindowId, message: Message) {
        match message {
            Message::OpenSource => self.open_source(window),
            Message::Search => self.search(window),
            Message::Run(command) => self.run_command(window, &command),
            Message::UsePointer => {
                drop(self.call(ShellCall::SetActiveTool(None)));
            }
            Message::SelectTab(tab) => self.select_tab(window, tab),
            Message::SetTimeframe(timeframe) => self.set_timeframe(window, &timeframe),
            Message::SetChartType(kind) => {
                if let Some(chart) = self.active_chart_id(window) {
                    drop(self.call(ShellCall::SetChartType { chart, kind: &kind }));
                }
            }
            Message::SetLink(group) => {
                if let Some(chart) = self.active_chart_id(window) {
                    drop(self.call(ShellCall::SetLinkGroup { chart, group }));
                }
            }
            Message::SplitRight => {
                if let Some(chart) = self.active_chart_id(window) {
                    self.split(window, chart, Direction::LeftToRight);
                }
            }
            Message::SplitBelow => {
                if let Some(chart) = self.active_chart_id(window) {
                    self.split(window, chart, Direction::TopToBottom);
                }
            }
            Message::CloseChart => self.close_active_chart(window),
            Message::NewWindow => {
                drop(self.call(ShellCall::OpenWindow));
            }
            Message::MoveChartTo(target) => self.move_chart_to(window, target),
            Message::ToggleRail => self.state.show_rail = !self.state.show_rail,
            Message::TogglePanels => self.state.show_panels = !self.state.show_panels,
            Message::OpenPanel(plugin) => self.open_panel(window, &plugin),
            Message::SelectPanel(index) => self.select_panel(window, index),
            Message::ClosePanel(node) => {
                drop(self.call(ShellCall::ClosePanel { node }));
            }
            Message::SetTrade(on) => self.set_trade(window, on),
            Message::TogglePart(part) => {
                let _shown = self.toggle_part(window, part);
            }
        }
    }

    /// Sets the timeframe of the chart in use. The host tells the app nothing of a call it refuses,
    /// so the app hears from here why the press did nothing, and shows it.
    fn set_timeframe(&mut self, window: WindowId, timeframe: &str) {
        let Some(chart) = self.active_chart_id(window) else {
            return;
        };
        if let Err(error) = self.call(ShellCall::SetTimeframe { chart, timeframe }) {
            let command = if error.kind == ErrorKind::Malformed {
                TIMEFRAME_NOT_OFFERED
            } else {
                TIMEFRAME_NOT_LOADED
            };
            self.run_command(window, &CommandRef::app(command));
        }
    }

    fn run_command(&mut self, window: WindowId, command: &CommandRef) {
        drop(self.call(ShellCall::RunCommand {
            window,
            command: CommandName {
                plugin: command.plugin.as_deref(),
                id: &command.id,
            },
            node: None,
        }));
    }

    /// Opens the palette through the app's `palette` command, so the app's own palette state
    /// applies, or the host's palette at the top centre when the app has none.
    fn search(&mut self, window: WindowId) {
        if has_app_command(&self.installed, PALETTE_COMMAND) {
            self.run_command(window, &CommandRef::app(PALETTE_COMMAND));
        } else {
            drop(self.call(ShellCall::OpenPalette {
                window,
                scope: None,
                anchor: None,
            }));
        }
    }

    fn split(&mut self, window: WindowId, chart: ChartId, direction: Direction) {
        drop(self.call(ShellCall::SplitChart {
            chart,
            direction,
            place: Place::After,
        }));
        self.state.isolated.remove(&window);
    }

    fn remove_chart(&mut self, window: WindowId, chart: ChartId) {
        if self.call(ShellCall::RemoveChart(chart)).is_ok() {
            self.forget_chart(window, chart);
        }
        if self.state.isolated.get(&window) == Some(&chart) {
            self.state.isolated.remove(&window);
        }
    }

    /// Takes `chart` out of what `window` was last viewed with, so that a menu that closes after it
    /// doesn't give the keyboard to a chart that is gone.
    fn forget_chart(&mut self, window: WindowId, chart: ChartId) {
        if let Some(chrome) = self.windows.get_mut(&window) {
            chrome.view.charts.retain(|shown| shown.id != chart);
        }
    }

    fn close_active_chart(&mut self, window: WindowId) {
        let can_close = self
            .windows
            .get(&window)
            .is_some_and(|chrome| chrome.view.charts.len() > 1);
        if can_close && let Some(chart) = self.active_chart_id(window) {
            self.remove_chart(window, chart);
        }
    }

    fn move_chart_to(&mut self, window: WindowId, target: WindowId) {
        let Some(chart) = self.active_chart_id(window) else {
            return;
        };
        if self
            .call(ShellCall::MoveChart {
                chart,
                window: target,
            })
            .is_err()
        {
            // Target window closed since it was last viewed; prune its cached chrome.
            self.forget_window(target);
            self.state.isolated.remove(&target);
            self.state.active_panel.remove(&target);
            self.state.trade.remove(&target);
            self.state.last_chart.remove(&target);
        } else {
            self.forget_chart(window, chart);
        }
    }

    /// Opens a panel of `plugin` in `window`, or shows the one the window has: a second would show
    /// the same. In a window with no room for the dock it does neither. The app's command for the
    /// panel, if it has one named after the plugin, then says so. A part of Trade mode opens in
    /// its own place, which takes the window to Trade mode.
    fn open_panel(&mut self, window: WindowId, plugin: &str) {
        if !self.fits_panel(window, plugin) {
            if has_app_command(&self.installed, plugin) {
                self.run_command(window, &CommandRef::app(plugin));
            }
            return;
        }
        if let Some(part) = Part::of(plugin, &self.installed) {
            let _node = self.show_part(window, part);
            return;
        }
        if self.show_open_panel(window, plugin) {
            return;
        }
        if let Ok(ShellCallAnswer::Node(node)) = self.call(ShellCall::OpenPanel { window, plugin })
        {
            self.state.show_panels = true;
            self.state.active_panel.insert(window, node);
        }
    }

    /// Drops what was seen of `window`, which has closed.
    fn forget_window(&mut self, window: WindowId) {
        self.windows.remove(&window);
        self.parts.retain(|&(other, _), _| other != window);
    }

    /// Shows the dock on the panel of `plugin` that `window` has, and says whether it has one.
    fn show_open_panel(&mut self, window: WindowId, plugin: &str) -> bool {
        let open = self.windows.get(&window).and_then(|chrome| {
            let mut panels = chrome.view.panels.iter();
            Some(panels.find(|panel| panel.plugin == plugin)?.node)
        });
        if let Some(node) = open {
            self.state.show_panels = true;
            self.state.active_panel.insert(window, node);
        }
        open.is_some()
    }

    /// Shows the dock in `window` on the panel of `plugin`, if the window has one, and does nothing
    /// else otherwise: the panel may be about to open.
    ///
    /// # Errors
    ///
    /// If the window has no room for the dock.
    fn show_panel(&mut self, window: WindowId, plugin: &str) -> Result<(), String> {
        if !self.fits_panel(window, plugin) {
            return Err("the window has no room for its panels".into());
        }
        if let Some(part) = Part::of(plugin, &self.installed) {
            if self.parts.contains_key(&(window, part)) {
                let _node = self.show_part(window, part);
            }
            return Ok(());
        }
        let _is_open = self.show_open_panel(window, plugin);
        Ok(())
    }

    /// Shows the dock, on the new panel, when `view` has one the window hadn't, such as one the app
    /// opened with a command, so a dock hidden earlier doesn't hide it. A window seen for the first
    /// time keeps the saved choice.
    fn show_opened_panel(&mut self, view: &WindowView) {
        let Some(chrome) = self.windows.get(&view.window) else {
            return;
        };
        let had = |node: u64| chrome.view.panels.iter().any(|panel| panel.node == node);
        if let Some(opened) = view.panels.iter().find(|panel| !had(panel.node)) {
            self.state.show_panels = true;
            self.state.active_panel.insert(view.window, opened.node);
        }
    }

    /// Whether the pointer is over the dock's header in `window`, which shows its buttons then.
    fn is_on_dock_header(&self, window: WindowId) -> bool {
        self.windows
            .get(&window)
            .is_some_and(|chrome| chrome.pointer_zone == Some(Zone::DockHeader))
    }

    fn select_panel(&mut self, window: WindowId, index: usize) {
        if let Some(panel) = self
            .windows
            .get(&window)
            .and_then(|chrome| chrome.view.panels.get(index))
        {
            self.state.active_panel.insert(window, panel.node);
        }
    }

    fn open_source(&mut self, window: WindowId) {
        if has_app_command(&self.installed, OPEN_COMMAND) {
            self.run_command(window, &CommandRef::app(OPEN_COMMAND));
            return;
        }
        let anchor = self
            .windows
            .get(&window)
            .map(|chrome| chrome.geometry.top_bar.rect);
        drop(self.call(ShellCall::OpenPalette {
            window,
            scope: Some(Scope::Symbols),
            anchor,
        }));
    }

    fn select_tab(&mut self, window: WindowId, tab: Tab) {
        match tab {
            Tab::All => {
                self.state.isolated.remove(&window);
            }
            Tab::Chart(index) => {
                if let Some(chart) = self
                    .windows
                    .get(&window)
                    .and_then(|chrome| chrome.view.charts.get(index))
                    .map(|chart| chart.id)
                {
                    self.state.isolated.insert(window, chart);
                    // The app's commands act on the chart with the keyboard, so it goes along.
                    self.give_keyboard_to_chart(window, chart);
                }
            }
        }
    }

    fn give_keyboard_to_chart(&mut self, window: WindowId, chart: ChartId) {
        drop(self.call(ShellCall::KeyboardTarget {
            window,
            target: KeyboardTarget::Chart(chart),
        }));
    }

    fn give_keyboard_to_shell(&mut self, window: WindowId) {
        if let Some(chrome) = self.windows.get_mut(&window) {
            chrome.release_keyboard_on_act = false;
        }
        drop(self.call(ShellCall::KeyboardTarget {
            window,
            target: KeyboardTarget::Shell,
        }));
    }

    fn release_keyboard(&mut self, window: WindowId) {
        if let Some(chrome) = self.windows.get_mut(&window) {
            chrome.release_keyboard_on_act = false;
        }
        if let Some(chart) = self.active_chart_id(window) {
            self.give_keyboard_to_chart(window, chart);
        }
    }

    fn run_context_action(&mut self, window: WindowId, action: ContextAction) {
        match action {
            ContextAction::Command { plugin, id } => {
                drop(self.call(ShellCall::RunCommand {
                    window,
                    command: CommandName {
                        plugin: plugin.as_deref(),
                        id: &id,
                    },
                    node: None,
                }));
            }
            ContextAction::SplitRight(chart) => self.split(window, chart, Direction::LeftToRight),
            ContextAction::SplitBelow(chart) => self.split(window, chart, Direction::TopToBottom),
            ContextAction::CloseChart(chart) => self.remove_chart(window, chart),
        }
    }

    fn handle_context_input(
        &mut self,
        window: WindowId,
        event: &Event,
        env: Env<'_>,
    ) -> Option<Handled> {
        let (view, bounds, metrics) = self.windows.get(&window).and_then(|chrome| {
            chrome.context_menu.as_ref()?;
            Some((chrome.view.clone(), chrome.geometry.content, chrome.metrics))
        })?;
        let ctx = MenuView {
            installed: &self.installed,
            view: &view,
            bounds,
            metrics: &metrics,
            env,
        };
        let outcome = {
            let chrome = self.windows.get_mut(&window)?;
            context::handle_input(&mut chrome.context_menu, event, &ctx)?
        };
        if let Some(action) = outcome.action {
            self.run_context_action(window, action);
        }
        if outcome.release_keyboard {
            self.release_keyboard(window);
        } else if outcome.defer_keyboard_release
            && let Some(chrome) = self.windows.get_mut(&window)
        {
            chrome.release_keyboard_on_act = true;
        }
        Some(outcome.handled)
    }

    fn handle_top_bar_input(&mut self, window: WindowId, input: &Input, env: Env<'_>) -> Handled {
        let Some((tree, strip, was_open, lengths)) = self.windows.get(&window).map(|chrome| {
            let sizes = (&chrome.metrics, env.lengths);
            let (metrics, lengths) = with_name_room(&chrome.view, &self.state, sizes, env.measure);
            let fit = Fit {
                width: chrome.geometry.top_bar.inner_width(metrics.ring),
                metrics: &metrics,
                measure: env.measure,
            };
            let trade = self.trade_bar(window, &chrome.geometry);
            (
                self.top_tree(&chrome.view, trade, fit),
                chrome.geometry.top_bar,
                chrome.top_popover.is_some(),
                lengths,
            )
        }) else {
            return ignored();
        };
        let env = Env {
            lengths: &lengths,
            ..env
        };
        let Some(chrome) = self.windows.get_mut(&window) else {
            return ignored();
        };
        chrome
            .top_ui
            .set_popover_bounds(Some(window_bounds(&chrome.view, strip)));
        let response = drive(&mut chrome.top_ui, &tree, strip, input, env);
        let frame = view_strip(&mut chrome.top_ui, &tree, strip, true, env);
        chrome.top_popover = frame
            .popover
            .as_ref()
            .map(|popover| to_window_rect(strip.origin, popover.rect));
        let is_open = chrome.top_popover.is_some();
        for message in response.messages {
            self.apply_message(window, message);
        }
        if is_open && !was_open {
            self.give_keyboard_to_shell(window);
        } else if !is_open && was_open {
            self.release_keyboard(window);
        }
        from_ui(
            response.used || is_open,
            response.redraw || is_open != was_open,
            map_cursor(response.cursor),
        )
    }

    fn handle_rail_input(&mut self, window: WindowId, input: &Input, env: Env<'_>) -> Handled {
        let tools = self.tools();
        let Some((tree, strip)) = self.windows.get(&window).and_then(|chrome| {
            let strip = chrome.geometry.rail?;
            Some((rail_tree(&tools, &chrome.metrics, env.measure), strip))
        }) else {
            return ignored();
        };
        let Some(chrome) = self.windows.get_mut(&window) else {
            return ignored();
        };
        let tip = tip_after(input, chrome.rail_tip, strip, &chrome.metrics, &tools);
        let tip_changed = std::mem::replace(&mut chrome.rail_tip, tip) != tip;
        let lengths = rail_lengths(env.lengths, &chrome.metrics);
        let rail_env = Env {
            lengths: &lengths,
            ..env
        };
        let response = drive(&mut chrome.rail_ui, &tree, strip, input, rail_env);
        for message in response.messages {
            self.apply_message(window, message);
        }
        from_ui(
            response.used,
            response.redraw || tip_changed,
            map_cursor(response.cursor),
        )
    }

    fn handle_dock_header_input(
        &mut self,
        window: WindowId,
        input: &Input,
        env: Env<'_>,
    ) -> Handled {
        let Some((tree, strip)) = self.windows.get(&window).and_then(|chrome| {
            let dock = chrome.geometry.dock?;
            let panel = self.state.active_panel_in(&chrome.view)?;
            let is_pointed_at = self.is_on_dock_header(window);
            let tree = dock_header_tree(&chrome.view, panel, &self.installed, is_pointed_at);
            Some((tree, dock.header))
        }) else {
            return ignored();
        };
        let Some(chrome) = self.windows.get_mut(&window) else {
            return ignored();
        };
        let response = drive(&mut chrome.dock_ui, &tree, strip, input, env);
        for message in response.messages {
            self.apply_message(window, message);
        }
        from_ui(response.used, response.redraw, map_cursor(response.cursor))
    }

    /// Opens the plugin manager when `input` presses the status bar's mark.
    fn handle_mark_input(&mut self, window: WindowId, input: &Input) -> Handled {
        let pressed = match input {
            Input::Pointer(pointer) => pointer.action == PointerAction::Pressed(Button::Primary),
            Input::Touch(touch) => touch.phase == TouchPhase::Started,
            Input::Key(_) | Input::Wheel(_) => false,
        };
        if pressed {
            self.run_command(window, &CommandRef::app(REMOVED_COMMAND));
        }
        from_ui(pressed, false, achart_sdk::panel::Cursor::Hand)
    }

    /// Routes pointer events to the active chrome strip and sends a synthetic `Left` to any strip
    /// the pointer just exited so hover highlights clear cleanly.
    fn route_pointer(
        &mut self,
        window: WindowId,
        event: &Input,
        pointer: &PointerEvent,
        env: Env<'_>,
    ) -> Handled {
        if pointer.action == PointerAction::Left {
            let prior = self
                .windows
                .get_mut(&window)
                .and_then(|chrome| chrome.pointer_zone.take());
            let redraw = prior.is_some_and(|zone| self.leave_zone(window, zone, env));
            return with_redraw(redraw);
        }
        let next_zone = self.zone_at(window, pointer.point);
        let prev_zone = self
            .windows
            .get_mut(&window)
            .and_then(|chrome| std::mem::replace(&mut chrome.pointer_zone, next_zone));
        let left_redraw = prev_zone
            .filter(|&prev| Some(prev) != next_zone)
            .is_some_and(|prev| self.leave_zone(window, prev, env));
        let mut outcome = self.dispatch_zone_input(window, next_zone, event, env);
        // The header's buttons show while the pointer is over it.
        let entered_header = next_zone == Some(Zone::DockHeader) && prev_zone != next_zone;
        outcome.redraw |= left_redraw || entered_header;
        outcome
    }

    /// Sends a synthetic pointer-leave event to `zone` so its `Ui` drops hover state.
    fn leave_zone(&mut self, window: WindowId, zone: Zone, env: Env<'_>) -> bool {
        let leave = Input::Pointer(PointerEvent {
            action: PointerAction::Left,
            point: Point::new(0.0, 0.0),
            modifiers: Modifiers::NONE,
        });
        match zone {
            Zone::TopBar => self.handle_top_bar_input(window, &leave, env).redraw,
            Zone::Rail => self.handle_rail_input(window, &leave, env).redraw,
            Zone::DockHeader => {
                // Its buttons go, whether or not the pointer was on one.
                let _left = self.handle_dock_header_input(window, &leave, env);
                true
            }
            Zone::ClosePart(part) => self.handle_close_input((window, part), &leave, env).redraw,
            // The mark looks the same under the pointer.
            Zone::Mark => false,
            Zone::ContextMenu => self
                .windows
                .get_mut(&window)
                .and_then(|chrome| chrome.context_menu.as_mut())
                .is_some_and(|menu| menu.hovered.take().is_some()),
        }
    }

    /// Whether a touch in `zone` only shows the buttons of the dock's header, as the pointer does by
    /// moving there. The next touch can press one.
    fn reveals_dock_buttons(
        &mut self,
        window: WindowId,
        zone: Option<Zone>,
        phase: TouchPhase,
    ) -> bool {
        let is_new = phase == TouchPhase::Started && zone == Some(Zone::DockHeader);
        if !is_new || self.is_on_dock_header(window) {
            return false;
        }
        if let Some(chrome) = self.windows.get_mut(&window) {
            chrome.pointer_zone = zone;
        }
        true
    }

    /// Dispatches `event` to the strip identified by `zone`.
    fn dispatch_zone_input(
        &mut self,
        window: WindowId,
        zone: Option<Zone>,
        event: &Input,
        env: Env<'_>,
    ) -> Handled {
        match zone {
            Some(Zone::TopBar) => self.handle_top_bar_input(window, event, env),
            Some(Zone::Rail) => self.handle_rail_input(window, event, env),
            Some(Zone::DockHeader) => self.handle_dock_header_input(window, event, env),
            Some(Zone::ClosePart(part)) => self.handle_close_input((window, part), event, env),
            Some(Zone::Mark) => self.handle_mark_input(window, event),
            Some(Zone::ContextMenu) | None => ignored(),
        }
    }

    fn open_context_menu(&mut self, window: WindowId, chart: ChartId, point: Point) -> Handled {
        if let Some(chrome) = self.windows.get_mut(&window) {
            chrome.top_ui.set_focus(None);
            chrome.top_popover = None;
            chrome.context_menu = Some(ContextMenu::open(chart, point));
            // While the shell has the keyboard this would take it away, and with it the menu.
            if chrome.view.keyboard != KeyboardTarget::Shell {
                self.give_keyboard_to_chart(window, chart);
            }
        }
        // The next View only says that the shell has the keyboard.
        self.state.last_chart.insert(window, chart);
        self.give_keyboard_to_shell(window);
        redraw_used(achart_sdk::panel::Cursor::Arrow)
    }

    /// Has the app's [`CLAIM_KEYBOARD_COMMAND`], or else the next acting event, give the keyboard to the
    /// active chart if another chart of `view` has it. That is so in a reopened window whose tab
    /// isolates another chart than the first, and a View can't make shell calls.
    fn claim_keyboard(&mut self, view: &WindowView) {
        let active = self.state.active_chart(view).map(|chart| chart.id);
        if let KeyboardTarget::Chart(chart) = view.keyboard
            && active != Some(chart)
            && let Some(chrome) = self.windows.get_mut(&view.window)
        {
            chrome.release_keyboard_on_act = true;
        }
    }

    /// The status bar of `view`, if `geometry` has room for one: its area and drawing, and its
    /// mark.
    fn status_bar(
        &self,
        view: &WindowView,
        geometry: Geometry,
        metrics: &Metrics,
        env: Env<'_>,
    ) -> (Option<(Rect, Vec<Command>)>, Option<Mark>) {
        let Some(rect) = geometry.status else {
            return (None, None);
        };
        let mark = removed_mark(rect, &self.installed, &view.zone, metrics, env.measure);
        let end = RightEnd {
            mark: mark.as_ref(),
            zone: &view.zone,
        };
        let chart = self.state.active_chart(view);
        let commands = status_commands(rect, chart, end, metrics, env.measure);
        (Some((rect, commands)), mark)
    }

    /// The widgets of the dock's header and the title drawn beside them, if the dock shows a panel.
    fn dock_header(
        &self,
        view: &WindowView,
        geometry: Geometry,
        metrics: &Metrics,
        env: Env<'_>,
    ) -> Option<(achart_ui::Widget<'static, Message>, Option<Command>)> {
        let strip = geometry.dock?.header;
        let panel = self.state.active_panel_in(view)?;
        let is_pointed_at = self.is_on_dock_header(view.window);
        let tree = dock_header_tree(view, panel, &self.installed, is_pointed_at);
        let place = (strip, is_pointed_at);
        let title = dock_title(view, &self.installed, place, metrics, env.measure);
        Some((tree, title))
    }

    /// The rail's widgets, and which of them is on.
    fn rail(&self, metrics: &Metrics, measure: &dyn Measure) -> Rail {
        let tools = self.tools();
        Rail {
            tree: rail_tree(&tools, metrics, measure),
            on: active_key(&tools),
        }
    }

    fn build_chrome_surface(
        &mut self,
        view: &WindowView,
        geometry: Geometry,
        metrics: Metrics,
        env: Env<'_>,
    ) -> (Item, Option<achart_ui::Popover>, Option<TextArea>) {
        let sizes = (&metrics, env.lengths);
        let (bar_metrics, bar_lengths) = with_name_room(view, &self.state, sizes, env.measure);
        let bar_env = Env {
            lengths: &bar_lengths,
            ..env
        };
        let fit = Fit {
            width: geometry.top_bar.inner_width(metrics.ring),
            metrics: &bar_metrics,
            measure: env.measure,
        };
        let trade = self.trade_bar(view.window, &geometry);
        let top_tree = self.top_tree(view, trade, fit);
        let tab = active_tab(view, &self.state, fit);
        let finish = Finish::of(&self.installed, tab, fit, env.lengths);
        let rail = self.rail(&metrics, env.measure);
        let dock_header = self.dock_header(view, geometry, &metrics, env);
        let focused = view.keyboard == KeyboardTarget::Shell;
        let (status, mark) = self.status_bar(view, geometry, &metrics, env);
        let chrome = self.refresh_chrome(view, geometry, metrics);
        chrome.mark = mark;
        let ui = &mut chrome.top_ui;
        // Menus open below the bar, anywhere in the window, not over their own buttons.
        ui.set_popover_bounds(Some(window_bounds(view, geometry.top_bar)));
        let mut top = view_strip(ui, &top_tree, geometry.top_bar, focused, bar_env);
        finish_top_bar(&mut top, ui, &top_tree, &finish, bar_env);
        let popover = top.popover.as_ref();
        chrome.top_popover =
            popover.map(|popover| to_window_rect(geometry.top_bar.origin, popover.rect));

        let mut surface = SurfaceCollector::default();
        surface.append_strip(
            geometry.top_bar,
            StripEdge::Bottom,
            metrics.border,
            top.commands,
        );
        if let Some(strip) = geometry.rail {
            let commands = draw_rail(&mut chrome.rail_ui, &rail, strip, &metrics, env);
            surface.append_strip(strip, StripEdge::Right, metrics.border, commands);
        }
        if let Some(dock) = geometry.dock {
            let header = dock_header.map(|(tree, title)| {
                let frame = view_strip(&mut chrome.dock_ui, &tree, dock.header, false, env);
                title.into_iter().chain(frame.commands).collect()
            });
            surface.append_dock_frame(dock, metrics.border, header.unwrap_or_default());
        }
        surface.append_positions(geometry.positions, metrics.border);
        if let Some((rect, commands)) = status {
            surface.append_status(rect, commands);
        }
        let text_area = top.text_area.map(|area| TextArea {
            field: to_window_rect(geometry.top_bar.origin, area.field),
            caret: to_window_rect(geometry.top_bar.origin, area.caret),
        });
        let item = Item::Drawing {
            step: CHROME_STEP,
            commands: surface.commands,
            regions: surface.regions,
        };
        (item, top.popover, text_area)
    }

    /// Hides "Toggle tools" while no tool plugin is installed and the commands of Trade mode while
    /// no panel for them is, and shows them again once one is, telling the host only when that changes. A
    /// refused report is tried again with the next Installed.
    fn sync_availability(&mut self) {
        let parts = Part::ALL.map(|part| (part.command(), part.is_in(&self.installed)));
        let others = [
            (TOGGLE_TOOLS_COMMAND, !self.installed.tools.is_empty()),
            (MODE_COMMAND, trade::is_offered(&self.installed)),
        ];
        for (command, has_use) in others.into_iter().chain(parts) {
            let wanted = if has_use {
                Availability::Enabled
            } else {
                Availability::Hidden
            };
            if self.told.get(command) != Some(&wanted)
                && self.actions.set_availability(command, wanted).is_ok()
            {
                self.told.insert(command, wanted);
            }
        }
    }

    fn flush_deferred_keyboard_release(&mut self, window: WindowId, acting: bool) {
        if !acting {
            return;
        }
        let should_release = self
            .windows
            .get(&window)
            .is_some_and(|chrome| chrome.release_keyboard_on_act);
        if should_release {
            self.release_keyboard(window);
        }
    }
}

impl<A: Actions> Shell for Workstation<A> {
    fn installed(&mut self, installed: Installed) -> Result<(), String> {
        self.installed = installed;
        self.sync_availability();
        Ok(())
    }

    fn view(
        &mut self,
        view: &WindowView,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<ShellViewed, String> {
        self.follow_parts(view);
        let view = &without_parts(view);
        self.show_opened_panel(view);
        self.state.follow_keyboard(view);
        let has_ticket = self.wants_part(view.window, Part::Ticket);
        let docked = Docked::of(!view.panels.is_empty(), has_ticket);
        let env = Env { lengths, measure };
        let tools = self.tools();
        let metrics = Metrics::of(lengths, measure, &written_labels(&tools));
        let mut geometry = Geometry::compute(
            view.content,
            &metrics,
            Wanted {
                rail: self.state.show_rail && !tools.is_empty(),
                dock: docked.filter(|_| self.state.show_panels),
                positions: self.wants_part(view.window, Part::Positions),
                status: self.state.active_chart(view).is_some(),
            },
        );
        let docked = geometry.dock.zip(self.state.active_panel_in(view));
        let shown = docked.map(|(_, panel)| panel.node);
        let parts = self.shown_parts(view.window, &geometry);
        // A hidden part has no room kept for a mark: the bar would move whenever it opens or closes.
        if let Some(end) = marks::controls_end(view, shown, &metrics, measure) {
            geometry.top_bar.end_at(end, metrics.ring);
        }
        let (surface, popover, text_area) = self.build_chrome_surface(view, geometry, metrics, env);
        self.claim_keyboard(view);

        let mut items = vec![surface];
        items.extend(self.charts(view, geometry, &metrics, measure));
        let docked = geometry.dock.zip(shown);
        items.extend(docked.map(|(dock, node)| panel_item(node, dock.panel)));
        items.extend(self.part_items(view.window, parts, env));
        if let Some(popover) = popover {
            items.push(popover_item(geometry.top_bar.origin, view, popover));
        }
        if let Some(strip) = geometry.rail {
            items.extend(self.rail_tip(view.window, strip, &metrics, env));
        }
        if let Some(menu) = self
            .windows
            .get(&view.window)
            .and_then(|chrome| chrome.context_menu.clone())
        {
            let ctx = MenuView {
                installed: &self.installed,
                view,
                bounds: geometry.content,
                metrics: &metrics,
                env,
            };
            items.push(context::item(&menu, &ctx));
        }
        Ok(ShellViewed { items, text_area })
    }

    /// Routes window input in strict overlay priority:
    /// 1. Secondary click on a chart opens its context menu.
    /// 2. An open context menu consumes pointer, Escape and focus-loss events.
    /// 3. An open top-bar popover takes pointer, touch and key events so menus stay interactive.
    /// 4. Otherwise pointer and touch events dispatch to the strip under the pointer.
    /// 5. `FocusLost` closes any top-bar popover and flags a deferred keyboard release for the
    ///    next acting event (the host refuses `ShellCall`s during `FocusLost`).
    fn input(
        &mut self,
        input: &ShellInput,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Handled, String> {
        let env = Env { lengths, measure };
        let window = input.window;
        if let Some(chart) = input.chart
            && let Event::Input(Input::Pointer(pointer)) = &input.event
            && pointer.action == PointerAction::Pressed(Button::Secondary)
        {
            return Ok(self.open_context_menu(window, chart, pointer.point));
        }
        if let Some(result) = self.handle_context_input(window, &input.event, env) {
            return Ok(result);
        }
        let has_popover = self
            .windows
            .get(&window)
            .is_some_and(|chrome| chrome.top_popover.is_some());
        let result = match &input.event {
            Event::Input(event @ Input::Pointer(_)) if has_popover => {
                self.handle_top_bar_input(window, event, env)
            }
            Event::Input(event @ Input::Pointer(pointer)) => {
                self.route_pointer(window, event, pointer, env)
            }
            Event::Input(event @ Input::Touch(touch)) => {
                let zone = if has_popover {
                    Some(Zone::TopBar)
                } else {
                    self.zone_at(window, touch.point)
                };
                if self.reveals_dock_buttons(window, zone, touch.phase) {
                    redraw_used(achart_sdk::panel::Cursor::Arrow)
                } else {
                    self.dispatch_zone_input(window, zone, event, env)
                }
            }
            Event::Input(event @ Input::Key(_)) if has_popover => {
                self.handle_top_bar_input(window, event, env)
            }
            Event::Text(TextEvent::FocusLost) => {
                if let Some(chrome) = self.windows.get_mut(&window) {
                    chrome.top_ui.set_focus(None);
                    chrome.top_popover = None;
                    if has_popover {
                        chrome.release_keyboard_on_act = true;
                    }
                }
                with_redraw(has_popover)
            }
            Event::Input(Input::Key(_) | Input::Wheel(_)) | Event::Text(_) => ignored(),
        };
        self.flush_deferred_keyboard_release(window, input.acts());
        Ok(result)
    }

    fn command(&mut self, command: &ShellCommand) -> Result<(), String> {
        if let Some(plugin) = command.command.strip_prefix(SHOW_PANEL_COMMAND) {
            return self.show_panel(command.window, plugin);
        }
        let mut parts = Part::ALL.into_iter();
        if let Some(part) = parts.find(|part| part.command() == command.command) {
            return self.run_part_command(command.window, part);
        }
        match command.command.as_str() {
            "new-window" => self.apply_message(command.window, Message::NewWindow),
            "split-right" => self.apply_message(command.window, Message::SplitRight),
            "split-below" => self.apply_message(command.window, Message::SplitBelow),
            "close-chart" => self.apply_message(command.window, Message::CloseChart),
            TOGGLE_TOOLS_COMMAND => self.apply_message(command.window, Message::ToggleRail),
            FORGET_WINDOW_COMMAND => self.forget_window(command.window),
            CLAIM_KEYBOARD_COMMAND => self.flush_deferred_keyboard_release(command.window, true),
            MODE_COMMAND if trade::is_offered(&self.installed) => {
                let on = !self.is_trading(command.window);
                self.set_trade(command.window, on);
            }
            "toggle-panels" => self.apply_message(command.window, Message::TogglePanels),
            "show-all-charts" => {
                self.state.isolated.remove(&command.window);
            }
            unknown => return Err(format!("unknown shell command `{unknown}`")),
        }
        Ok(())
    }

    fn save(&self) -> Result<Vec<u8>, String> {
        let live: BTreeSet<WindowId> = self.windows.keys().copied().collect();
        let filter = (!live.is_empty()).then_some(&live);
        Ok(self.state.encode(filter))
    }
}

/// The panel `node` in `area`, on the step of the strips around it.
const fn panel_item(node: u64, area: Rect) -> Item {
    Item::Panel {
        node,
        area,
        step: CHROME_STEP,
    }
}

/// The whole window in the pixels of the `achart-ui` area of `strip`, where its popovers may
/// open.
pub(crate) fn window_bounds(view: &WindowView, strip: layout::Strip) -> Rect {
    Rect {
        x: -strip.origin.x,
        y: -strip.origin.y,
        width: view.width,
        height: view.height,
    }
}

/// Builds `shell.default` from its saved workspace state, or default Workstation layout when none.
fn build(state: Option<&[u8]>) -> Result<Workstation, String> {
    let layout = match state {
        Some(bytes) => LayoutState::decode(bytes).map_err(|error| error.to_string())?,
        None => LayoutState::default(),
    };
    Ok(Workstation::with_actions(layout, HostActions))
}

achart_sdk::shell_plugin!(
    build,
    id = "shell.default",
    name = "Workstation",
    commands = COMMANDS,
);
