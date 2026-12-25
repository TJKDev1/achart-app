//! What the panels for trading show: the paper account of the market on the chart in use.
//!
//! A panel gets that in three ways: the rows through its inputs, the names and the state of the account
//! as app data, and the broker that its orders go to. [`AChart::turn_to`] changes all three in one
//! call, so an order and the rows beside it never belong to two accounts. If one of the first two
//! fails, the panel says that the account can't be read. If the last one does, it shows the account and
//! can't order.
//!
//! The inputs are view wires, which the history doesn't know and a workspace doesn't save (engine ADR
//! 0108). An undo makes none and leaves them alone, but one of the user's edits can take one away. So
//! they are looked at before each step, and only there: between two steps nothing on the screen changes
//! to another account.
//!
//! A panel whose update failed goes on drawing the rows it had, which may be another account's. So it
//! can't order until an update works again ([`AChart::hold_failed`]).
//!
//! A panel shows its account at once, but can't order before the user chose that: they opened the panel
//! or chose Trade, clicked another chart, picked a symbol or added an account. A workspace may come from
//! somebody else, and an undo can bring back a panel that it had. Another market or another chart in use
//! alone doesn't count, as a source can call itself what it likes and a shell can change the chart. A
//! new version of the panel's plugin starts without a choice too.

use std::collections::{BTreeMap, BTreeSet};

use achart_core::{ChartId, Graph, Licence, NodeId, OutputPort, RunError, Timestamp};
use achart_desktop::{
    BrokerChoice, ChartWindow, ConnectionState, DesktopError, Host, PanelOrder, WindowKey, Windows,
};
use achart_draw::input::{Input, KeyState, PointerAction, TouchPhase};
use achart_host::StopSlot;
use achart_host::panel::AppData;

use super::orders::Orders;
use super::{AChart, PANELS, TICKET};
use crate::broker::price::{LastBar, LivePrice};
use crate::installed::is_bundled;
use crate::{broker, report};

/// The names of the panels' data, each with the version of its layout. The plugins document the lines:
/// `account.rs` of the ticket, and `market.rs` of `account-view`.
const FOR_TICKET: &str = "ticket.account.1";
const FOR_POSITIONS: &str = "positions.market.1";
/// How many inputs a panel for trading has.
const INPUTS: usize = 6;
/// How long an account may load before the panels say so.
pub(super) const LONG: i64 = 500_000_000;

/// What the app knows of the panels for trading and of the accounts they show.
#[derive(Debug)]
pub(crate) struct Desk {
    /// The time of the last step.
    now: Timestamp,
    /// The panels that the user let order since the workspace opened, each as it was then.
    chosen: BTreeMap<NodeId, Build>,
    panels: BTreeMap<NodeId, Shown>,
    /// The panels whose last update failed.
    failed: BTreeSet<NodeId>,
    /// The panels that show another account than on the screen, since their window hasn't drawn again.
    undrawn: BTreeSet<NodeId>,
    prices: BTreeMap<NodeId, LivePrice<LastBar>>,
    /// Since when each broker has been loading its account.
    loading: BTreeMap<NodeId, Timestamp>,
    pub(super) orders: Orders,
}

/// The plugin that a panel runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Build {
    plugin: String,
    version: String,
}

/// What a panel shows.
#[derive(Debug, Default)]
struct Shown {
    /// The broker of the market on the chart in use, if that has one.
    broker: Option<NodeId>,
    /// The step from which on the panel's rows are that broker's. Without it the panel says that it
    /// loads.
    since: Option<Timestamp>,
    /// Since when the panel knows what it asked for there: that step, or a later one in which it was built
    /// anew.
    started: Option<Timestamp>,
    /// What connects its orders to the broker.
    choice: Option<BrokerChoice>,
    /// Whether the panel couldn't be given the account, which isn't tried again before the user goes to
    /// another market.
    is_broken: bool,
}

impl Build {
    /// That of `panel`, if its plugin is loaded.
    fn of(host: &Host, panel: NodeId) -> Option<Self> {
        let plugin = &host.graph().description(panel)?.kind;
        let manifest = host.manifest(plugin)?;
        Some(Self {
            plugin: plugin.clone(),
            version: manifest.version.clone(),
        })
    }
}

impl Desk {
    /// The desk of a workspace that has just opened.
    pub(crate) fn opened() -> Self {
        Self {
            now: Timestamp(0),
            chosen: BTreeMap::new(),
            panels: BTreeMap::new(),
            failed: BTreeSet::new(),
            undrawn: BTreeSet::new(),
            prices: BTreeMap::new(),
            loading: BTreeMap::new(),
            orders: Orders::default(),
        }
    }

    /// Lets the `panels` order, as the user chose the account of their market. The next step gives each
    /// that can't yet everything again, also one whose account couldn't be shown. One that can stays
    /// connected, or an order that is on its way would end.
    pub(in crate::app) fn choose(&mut self, host: &Host, panels: &[NodeId]) {
        let builds = panels.iter().map(|&panel| (panel, Build::of(host, panel)));
        let loaded = builds.filter_map(|(panel, build)| Some((panel, build?)));
        self.chosen.extend(loaded);
        self.panels
            .retain(|panel, shown| shown.choice.is_some() || !panels.contains(panel));
    }

    /// The time of the last step.
    pub(super) fn now(&self) -> Timestamp {
        self.now
    }

    /// The panels for trading that show an account, or that there is none.
    pub(super) fn panels(&self) -> impl Iterator<Item = NodeId> {
        self.panels.keys().copied()
    }

    /// Since when `panel` shows the account of `broker`, if it does, or since it was built anew there.
    pub(super) fn shown_since(&self, panel: NodeId, broker: NodeId) -> Option<Timestamp> {
        let shown = self.panels.get(&panel)?;
        let is_shown = shown.broker == Some(broker) && !shown.is_broken;
        shown
            .started
            .filter(|_| is_shown && !self.failed.contains(&panel))
    }

    /// Whether `broker` has been loading its account for so long that the panels say so.
    fn loads_long(&self, broker: NodeId) -> bool {
        let is_long = |since: &Timestamp| self.now.0.saturating_sub(since.0) > LONG;
        self.loading.get(&broker).is_some_and(is_long)
    }

    /// Whether a panel can say what became of an order at `broker`. While the account can't be read it
    /// says that instead. The moment that an account takes to load is too short for the user to miss a
    /// word.
    pub(super) fn is_readable(&self, host: &Host, broker: NodeId) -> bool {
        match state_of(host, broker) {
            State::Ready => true,
            State::Loading => !self.loads_long(broker),
            State::InUse | State::Unreadable => false,
        }
    }

    /// Forgets what is gone from the graph, and looks at the prices that the last step brought.
    fn look(&mut self, host: &Host, now: Timestamp) {
        self.now = now;
        let graph = host.graph();
        let is_there = |node: &NodeId| graph.description(*node).is_some();
        self.prices.retain(|broker, _| is_there(broker));
        self.loading.retain(|broker, _| is_there(broker));
        for broker in broker::brokers(host) {
            let source = broker::source_of(graph, broker);
            let bar = source
                .and_then(|port| graph.output(port))
                .and_then(LastBar::of);
            let is_connected = source.is_some_and(|port| is_connected(host, port.node));
            let price = self.prices.entry(broker).or_default();
            price.see(bar, is_connected, now);
            if state_of(host, broker) == State::Loading {
                self.loading.entry(broker).or_insert(now);
            } else {
                self.loading.remove(&broker);
            }
        }
    }

    /// What the app tells `panel`, a line for each thing.
    fn lines(&self, host: &Host, panel: NodeId, is_ticket: bool) -> String {
        let mut lines = Vec::new();
        let is_broken = |shown: &&Shown| shown.is_broken || self.failed.contains(&panel);
        let shown = self.panels.get(&panel);
        let is_broken = shown.is_some_and(|shown| is_broken(&shown));
        let broker = shown.and_then(|it| it.broker).filter(|_| !is_broken);
        let names = broker.and_then(|it| broker::Names::of(host, it));
        if is_ticket {
            // A ticket takes no data without an account's name, also to hear that there is none.
            let account = names.as_ref().map_or("-", |names| &names.account);
            lines.push(format!("account\t{account}"));
            lines.extend(["paper".to_owned(), "broker\tPaper".to_owned()]);
        }
        if is_broken {
            // Without a market there would be no broker.
            lines.extend(["symbol".to_owned(), "unreadable".to_owned()]);
        }
        let (Some(broker), Some(names)) = (broker, names) else {
            return lines.join("\n");
        };
        lines.push(format!(
            "symbol\t{}\t{}\t{}",
            names.symbol, names.base, names.quote
        ));
        let since = shown.and_then(|it| it.since);
        lines.extend(since.map(|since| format!("since\t{}", since.0)));
        match state_of(host, broker) {
            State::Loading if self.loads_long(broker) => {
                lines.push("loading\tlong".to_owned());
            }
            State::Loading => lines.push("loading".to_owned()),
            State::InUse => lines.push("in-use".to_owned()),
            State::Unreadable => lines.push("unreadable".to_owned()),
            State::Ready => {}
        }
        lines.extend(self.orders.lines(host, (panel, broker), self, is_ticket));
        let price = self.prices.get(&broker).copied().unwrap_or_default();
        if price.is_live(self.now) {
            lines.push("connected".to_owned());
        } else if is_ticket {
            lines.push(format!("last\t{}", price.age(self.now)));
        }
        lines.join("\n")
    }
}

/// How far a paper broker's account is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Loading,
    Ready,
    InUse,
    Unreadable,
}

/// How far the account of `broker` is, a node of the paper broker. That one reports it as a source
/// reports its connection, which is an agreement with this app alone. A broker that stopped keeps its
/// last report, and its rows would look as if they were current.
fn state_of(host: &Host, broker: NodeId) -> State {
    State::of(has_stopped(host, broker), host.connection_state(broker))
}

impl State {
    fn of(has_stopped: bool, reported: Option<ConnectionState>) -> Self {
        match reported {
            _ if has_stopped => Self::Unreadable,
            None | Some(ConnectionState::Connecting | ConnectionState::Reconnecting) => {
                Self::Loading
            }
            Some(ConnectionState::Connected) => Self::Ready,
            Some(ConnectionState::Offline) => Self::InUse,
            Some(ConnectionState::Error) => Self::Unreadable,
        }
    }
}

/// Whether `source` says that it is connected, and still runs.
fn is_connected(host: &Host, source: NodeId) -> bool {
    !has_stopped(host, source) && host.connection_state(source) == Some(ConnectionState::Connected)
}

/// Whether `node` has stopped. Another node of its plugin may still run.
fn has_stopped(host: &Host, node: NodeId) -> bool {
    let mut stops = host.logs().stops().into_iter();
    stops.any(|it| it.slot == StopSlot::Node(node))
}

/// Whether `panel` is an order ticket.
fn is_ticket(graph: &Graph, panel: NodeId) -> bool {
    let description = graph.description(panel);
    description.is_some_and(|description| description.kind == TICKET)
}

/// Whether the user lets the plugin of `panel` order.
fn may_order(host: &Host, panel: NodeId) -> bool {
    let description = host.graph().description(panel);
    let grants = description.and_then(|it| host.grants(&it.kind));
    grants.is_some_and(|grants| grants.orders().is_some())
}

/// Whether the user pressed or let go of something, and didn't only move or turn the wheel.
fn is_press(input: &Input) -> bool {
    match input {
        Input::Pointer(event) => matches!(
            event.action,
            PointerAction::Pressed(_) | PointerAction::Released(_)
        ),
        Input::Touch(event) => matches!(event.phase, TouchPhase::Started | TouchPhase::Ended),
        Input::Key(event) => event.state == KeyState::Pressed,
        Input::Wheel(_) => false,
    }
}

/// The outputs that a panel for trading reads for `broker`, in the order of its inputs
/// (`books::inputs` of `account-view`).
fn outputs_of(host: &Host, broker: NodeId) -> Result<[OutputPort; INPUTS], String> {
    let graph = host.graph();
    let ports = host
        .broker_ports(broker)
        .map_err(|error| error.to_string())?;
    let mut outputs = graph.outputs(broker).unwrap_or_default().iter();
    let has_fee = |schema: &achart_core::Schema| {
        let mut columns = schema.columns.iter();
        columns.any(|column| column.name == "taker_fee")
    };
    let terms = outputs.position(has_fee).map(|port| broker.output(port));
    let bars = broker::source_of(graph, broker);
    Ok([
        ports
            .positions
            .ok_or("the broker says nothing of what it holds")?,
        ports.open_orders,
        ports.fills,
        ports.hand_fills,
        terms.ok_or("the broker says nothing of its terms")?,
        bars.ok_or("the broker has no prices")?,
    ])
}

/// Whether the inputs of `panel` read `outputs`, each its own.
fn reads(graph: &Graph, panel: NodeId, outputs: &[OutputPort]) -> bool {
    let wires = graph.connections(panel);
    let mut each = outputs.iter().enumerate();
    each.all(|(place, &from)| {
        let to = panel.input(place);
        wires.iter().any(|wire| wire.to == to && wire.from == from)
    })
}

/// The panels for trading in `windows`, each with the chart in use in its window.
fn panels_in(graph: &Graph, windows: &Windows) -> Vec<(NodeId, Option<ChartId>)> {
    let is_ours = |panel: &NodeId| {
        let description = graph.description(*panel);
        description.is_some_and(|it| PANELS.contains(&it.kind.as_str()))
    };
    let keys = windows.keys().into_iter();
    let open = keys.filter_map(|window| windows.window(window));
    let panels = open.flat_map(|open| {
        let panels = open.panels().iter().copied().filter(is_ours);
        panels.map(|panel| (panel, open.focus()))
    });
    panels.collect()
}

fn reads_broker(host: &Host, panel: NodeId, broker: NodeId) -> bool {
    let outputs = outputs_of(host, broker);
    outputs.is_ok_and(|outputs| reads(host.graph(), panel, &outputs))
}

/// Connects the inputs of `panel` to `broker`. If they are already, nothing changes. After an error some
/// of them may be. An input that the user's own wire goes into can't be connected.
fn wire(host: &mut Host, panel: NodeId, broker: NodeId) -> Result<(), String> {
    let outputs = outputs_of(host, broker)?;
    let graph = host.graph_mut();
    let mut wires = outputs.into_iter().enumerate();
    wires
        .try_for_each(|(place, from)| graph.connect_view(from, panel.input(place)))
        .map_err(|error| error.to_string())
}

/// Takes from `panel` everything that [`wire`] gave it. The next step empties it.
fn unwire(host: &mut Host, panel: NodeId) {
    for place in 0..INPUTS {
        host.graph_mut().disconnect_view(panel.input(place));
    }
}

impl AChart {
    /// Has each panel for trading follow the market of the chart in use in its window, before the step
    /// at `now`.
    pub(in crate::app) fn follow_market(&mut self, host: &mut Host, now: Timestamp) {
        self.desk.look(host, now);
        self.leave_gone(host);
        // The market of a preview may be gone with it.
        if self.palette.layer.is_previewing() {
            return;
        }
        for (panel, broker) in self.panels_and_brokers(host) {
            let known = self.desk.panels.get(&panel);
            if let Some(known) = known.filter(|known| known.broker == broker) {
                let is_right = known.is_broken
                    || broker.is_none_or(|broker| {
                        reads_broker(host, panel, broker) && wire(host, panel, broker).is_ok()
                    });
                if is_right {
                    self.keep_connected(host, panel);
                    continue;
                }
            }
            let may_order = self.is_chosen(host, panel) && may_order(host, panel);
            self.turn_to(host, panel, broker, may_order);
        }
    }

    /// Forgets each panel that stopped or that no window has any more. Once it is back it gets everything
    /// again. The host has ended its orders.
    fn leave_gone(&mut self, host: &Host) {
        let mut followed = BTreeSet::new();
        followed.extend(self.panels_and_brokers(host).into_iter().map(|it| it.0));
        self.desk.panels.retain(|panel, _| followed.contains(panel));
    }

    /// Whether the user let `panel` order with the plugin that it runs now. A new version of one that
    /// ships with the app is the app's own.
    fn is_chosen(&self, host: &Host, panel: NodeId) -> bool {
        let chosen = self.desk.chosen.get(&panel);
        chosen.zip(Build::of(host, panel)).is_some_and(|(was, is)| {
            let ships = is_bundled(&is.plugin, self.trust.bundled());
            is.plugin == was.plugin && (is.version == was.version || ships)
        })
    }

    /// Lets the panels in `window` order if the user's `input` put another chart in use there than the
    /// one `before`. A chart that comes into use as that one closes is nobody's choice.
    pub(in crate::app) fn see_press(
        &mut self,
        host: &Host,
        window: WindowKey,
        input: &Input,
        before: Option<ChartId>,
    ) {
        let is_other = self.windows.window(window).is_some_and(|open| {
            let is_open = |chart| open.view(chart).is_some();
            let is_other = open.focus().is_some_and(|chart| Some(chart) != before);
            is_other && before.is_some_and(is_open)
        });
        if is_press(input) && is_other {
            self.choose_account(host, window);
        }
    }

    /// Has the user's `input` order nothing if a panel in `window` shows another account than on the
    /// screen. The row or the button that the user meant was the one before's. The app calls it before
    /// anything acts on the input.
    pub(in crate::app) fn hold_undrawn(&self, host: &mut Host, window: WindowKey, input: &Input) {
        let shows = |open: &ChartWindow| {
            let mut panels = open.panels().iter();
            panels.any(|panel| self.desk.undrawn.contains(panel))
        };
        if is_press(input) && self.windows.window(window).is_some_and(shows) {
            host.end_presses();
        }
    }

    /// Notes that `window` has drawn its panels as they are now.
    pub(in crate::app) fn note_drawn(&mut self, window: WindowKey) {
        if let Some(open) = self.windows.window(window) {
            for panel in open.panels() {
                self.desk.undrawn.remove(panel);
            }
        }
    }

    /// Notes which panels for trading `error` names, whose update failed.
    pub(in crate::app) fn note_failed(&mut self, error: &DesktopError) {
        if let DesktopError::Step(errors) = error {
            let failed = errors.iter().map(RunError::node);
            let desk = &mut self.desk;
            let is_ours = |panel: &NodeId| desk.panels.contains_key(panel);
            desk.failed.extend(failed.filter(is_ours));
        }
    }

    /// Ends the orders of each panel whose update failed, for as long as none has worked since. The app
    /// calls it after every step, before anything the panel requested goes out.
    ///
    /// The engine doesn't do that itself. This can go once it does (TJKDev1/achartengine#1176).
    pub(in crate::app) fn hold_failed(&mut self, host: &mut Host) {
        // The graph starts a node over until an update has worked.
        let graph = host.graph();
        let failed = &mut self.desk.failed;
        failed.retain(|&panel| graph.will_start_over(panel) == Some(true));
        for &panel in &self.desk.failed {
            host.disconnect_panel(panel);
        }
    }

    /// Hands the panels for trading what the app says of their accounts. Returns whether one looks
    /// different, so the windows draw again.
    pub(in crate::app) fn show_accounts(&mut self, host: &mut Host) -> bool {
        let panels: Vec<_> = self.desk.panels().collect();
        let told = panels.into_iter().map(|panel| self.tell(host, panel));
        // Each of them, and not only up to the first that changed.
        told.filter(|told| *told == Ok(true)).count() > 0
    }

    /// Whether the panel of `order` is a ticket that runs, and the user sees it. A window still has a
    /// panel that the user hid.
    pub(super) fn shows_as_ticket(&self, host: &Host, order: &PanelOrder) -> bool {
        let is_seen = self.windows.panel_anchor(order).is_some();
        is_seen && is_ticket(host.graph(), order.panel) && !has_stopped(host, order.panel)
    }

    /// The panels for trading, each with the broker of the market on the chart in use in its window, if
    /// that has one.
    fn panels_and_brokers(&self, host: &Host) -> Vec<(NodeId, Option<NodeId>)> {
        let panels = panels_in(host.graph(), &self.windows).into_iter();
        let run = panels.filter(|&(panel, _)| !has_stopped(host, panel));
        let with_broker = run.map(|(panel, chart)| {
            let market = chart.and_then(|chart| broker::market_of(host, chart));
            (panel, market.and_then(|it| broker::broker_of(host, &it)))
        });
        with_broker.collect()
    }

    /// Connects the orders of `panel` to the broker that was chosen for it, also after that ended by
    /// itself, as when the panel was built anew.
    fn keep_connected(&mut self, host: &mut Host, panel: NodeId) {
        if self.desk.failed.contains(&panel) {
            return;
        }
        let Some(shown) = self.desk.panels.get_mut(&panel) else {
            return;
        };
        let Some(choice) = &shown.choice else {
            return;
        };
        let has_ended = host.panel_broker(panel) != shown.broker;
        match host.connect_panel_to_broker(choice) {
            // Nothing has changed at the broker, so it is the panel that is another one now.
            Ok(_) if has_ended => shown.started = Some(self.desk.now),
            Ok(_) => {}
            Err(error) => {
                // The host connected it to none.
                report(&format!("a panel can't order: {error}"));
                shown.choice = None;
            }
        }
    }

    /// Has `panel` show the account of `broker`, or none, and order there if it `may_order`.
    ///
    /// The orders are disconnected first and connected last. So whichever of these fails, the panel
    /// never orders at one broker beside the rows of another. The panel starts over either way, which is
    /// how it knows that its rows are this account's.
    fn turn_to(&mut self, host: &mut Host, panel: NodeId, broker: Option<NodeId>, may_order: bool) {
        host.disconnect_panel(panel);
        unwire(host, panel);
        self.desk.undrawn.insert(panel);
        // What the user holds down began on what the panel showed before.
        host.end_presses();
        let shown = |since, is_broken| Shown {
            broker,
            since,
            started: since,
            choice: None,
            is_broken,
        };
        self.desk.panels.insert(panel, shown(None, false));
        let Some(broker) = broker else {
            let _told = self.tell(host, panel);
            return;
        };
        let told = wire(host, panel, broker).and_then(|()| {
            broker::Names::of(host, broker).ok_or("its names can't be shown")?;
            let now = self.desk.now;
            self.desk.panels.insert(panel, shown(Some(now), false));
            self.tell(host, panel)
        });
        if let Err(error) = told {
            report(&format!("a panel can't show its account: {error}"));
            unwire(host, panel);
            // Without the names, which may be what is wrong. The old ones never stay.
            self.desk.panels.insert(panel, shown(None, true));
            let _told = self.tell(host, panel);
            return;
        }
        if !may_order {
            return;
        }
        match host.choose_broker(panel, broker) {
            Ok(choice) => {
                if let Some(shown) = self.desk.panels.get_mut(&panel) {
                    shown.choice = Some(choice);
                }
                self.keep_connected(host, panel);
            }
            Err(error) => report(&format!("a panel can't order: {error}")),
        }
    }

    /// Hands `panel` its data, and returns whether that is different from before.
    fn tell(&self, host: &mut Host, panel: NodeId) -> Result<bool, String> {
        let is_ticket = is_ticket(host.graph(), panel);
        let lines = self.desk.lines(host, panel, is_ticket);
        let name = if is_ticket { FOR_TICKET } else { FOR_POSITIONS };
        let data = AppData {
            name: name.to_owned(),
            data: lines.into_bytes(),
        };
        let told = host.set_panel_data(panel, data, Licence::default());
        told.map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
