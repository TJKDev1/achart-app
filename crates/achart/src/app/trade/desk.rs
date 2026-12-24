//! What the panels for trading show: the paper account of the market on the chart in use.
//!
//! A panel gets that in three ways: the rows through its inputs, the names and the state of the account
//! as app data, and the broker that its orders go to. [`AChart::turn_to`] changes all three in one
//! call, so an order and the rows beside it never belong to two accounts. If one of the first two
//! fails, the panel says that the account can't be read. If the last one does, it shows the account and
//! can't order.
//!
//! The inputs are wires of the graph, so a change of them is a step in the history. It goes with the
//! step before it ([`TIDY`]), and drops what could be redone (TJKDev1/achartengine#1147). So nothing is
//! changed while the market stays the same, whatever chart the user clicks. On the way to a market
//! without an account the wires stay as they are, and coming back costs no step either.
//!
//! A panel that was there when the workspace opened shows its account, but can't order until the user
//! goes to another market, adds an account or chooses Trade: a workspace may come from somebody else.

use std::collections::BTreeMap;

use achart_core::{ChartId, Graph, Licence, NodeId, OutputPort, OutputVersion, Timestamp};
use achart_desktop::{BrokerChoice, ConnectionState, Host, Windows};
use achart_host::panel::AppData;

use super::{AChart, PANELS, TICKET};
use crate::broker::price::LivePrice;
use crate::bundled::PAPER_BROKER;
use crate::removal::sources::TIDY;
use crate::{broker, charts, report};

/// The names of the panels' data, each with the version of its layout. The plugins document the lines:
/// `account.rs` of the ticket, and `market.rs` of `account-view`.
const FOR_TICKET: &str = "ticket.account.1";
const FOR_POSITIONS: &str = "positions.market.1";
/// How long an account may load before the panels say so.
const LONG: i64 = 500_000_000;

/// What the app knows of the panels for trading and of the accounts they show.
#[derive(Debug)]
pub(crate) struct Desk {
    /// The time of the last step.
    now: Timestamp,
    /// The panels that the workspace opened with, which can't order yet.
    found: Vec<NodeId>,
    panels: BTreeMap<NodeId, Shown>,
    /// The broker each panel's inputs are connected to, and the time of the step in which they were.
    wired: BTreeMap<NodeId, (NodeId, Timestamp)>,
    prices: BTreeMap<NodeId, LivePrice<OutputVersion>>,
    /// Since when each broker has been loading its account.
    loading: BTreeMap<NodeId, Timestamp>,
}

/// What a panel shows.
#[derive(Debug, Default)]
struct Shown {
    /// The broker of the market on the chart in use, if that has one.
    broker: Option<NodeId>,
    /// From when on the panel's rows are that broker's. Without it the panel says that it loads.
    since: Option<Timestamp>,
    /// What connects its orders to the broker.
    choice: Option<BrokerChoice>,
    /// Whether the panel couldn't be given the account, which isn't tried again before the user goes to
    /// another market.
    is_broken: bool,
}

impl Desk {
    /// The desk of a workspace that has just opened, with `windows`.
    pub(crate) fn opened(graph: &Graph, windows: &Windows) -> Self {
        let found = panels_in(graph, windows);
        Self {
            now: Timestamp(0),
            found: found.into_iter().map(|(panel, _)| panel).collect(),
            panels: BTreeMap::new(),
            wired: BTreeMap::new(),
            prices: BTreeMap::new(),
            loading: BTreeMap::new(),
        }
    }

    /// Lets each of the `panels` that the workspace opened with order, as the user chose their account.
    pub(super) fn choose(&mut self, panels: &[NodeId]) {
        let chosen = self.found.extract_if(.., |found| panels.contains(found));
        for panel in chosen {
            // The next step gives it everything again.
            self.panels.remove(&panel);
        }
    }

    /// Forgets what is gone from the graph, and looks at the prices that the last step brought.
    fn look(&mut self, host: &Host, now: Timestamp) {
        self.now = now;
        let graph = host.graph();
        let is_there = |node: &NodeId| graph.description(*node).is_some();
        // A panel that is started again has nothing of what it was given.
        self.panels.retain(|panel, _| !has_stopped(host, *panel));
        self.wired.retain(|panel, _| is_there(panel));
        self.prices.retain(|broker, _| is_there(broker));
        self.loading.retain(|broker, _| is_there(broker));
        for broker in broker::brokers(host) {
            let source = broker::source_of(graph, broker);
            let bars = source.filter(|&port| {
                let rows = graph
                    .output(port)
                    .map_or(0, achart_core::Dataset::row_count);
                rows > 0
            });
            let bars = bars.and_then(|port| graph.output_version(port));
            let is_connected = source.is_some_and(|port| is_connected(host, port.node));
            let price = self.prices.entry(broker).or_default();
            price.see(bars, is_connected, now);
            if state_of(host, broker) == State::Loading {
                self.loading.entry(broker).or_insert(now);
            } else {
                self.loading.remove(&broker);
            }
        }
    }

    /// What the app tells `panel`, a line for each thing.
    fn lines(&self, host: &Host, panel: &Shown, is_ticket: bool) -> String {
        let mut lines = Vec::new();
        let broker = panel.broker.filter(|_| !panel.is_broken);
        let names = broker.and_then(|it| broker::Names::of(host, it));
        if is_ticket {
            // A ticket takes no data without an account's name, also to hear that there is none.
            let account = names.as_ref().map_or("-", |names| &names.account);
            lines.push(format!("account\t{account}"));
            lines.extend(["paper".to_owned(), "broker\tPaper".to_owned()]);
        }
        if panel.is_broken {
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
        lines.extend(panel.since.map(|since| format!("since\t{}", since.0)));
        let is_long = |since: &Timestamp| self.now.0.saturating_sub(since.0) > LONG;
        match state_of(host, broker) {
            State::Loading if self.loading.get(&broker).is_some_and(is_long) => {
                lines.push("loading\tlong".to_owned());
            }
            State::Loading => lines.push("loading".to_owned()),
            State::InUse => lines.push("in-use".to_owned()),
            State::Unreadable => lines.push("unreadable".to_owned()),
            State::Ready => {}
        }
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

/// How far the account of `broker` is, a node of [`PAPER_BROKER`]. That one reports it as a source
/// reports its connection, which is an agreement with this app alone. A plugin that stopped keeps its
/// last report, and its rows would look as if they were current.
fn state_of(host: &Host, broker: NodeId) -> State {
    State::of(
        host.logs().stopped(PAPER_BROKER).is_some(),
        host.connection_state(broker),
    )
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

/// Whether `source` says that it is connected, and its plugin still runs.
fn is_connected(host: &Host, source: NodeId) -> bool {
    !has_stopped(host, source) && host.connection_state(source) == Some(ConnectionState::Connected)
}

/// Whether `node` is gone or its plugin stopped.
fn has_stopped(host: &Host, node: NodeId) -> bool {
    let plugin = host.graph().description(node).map(|it| it.kind.as_str());
    plugin.is_none_or(|plugin| host.logs().stopped(plugin).is_some())
}

/// Whether `panel` is an order ticket.
fn is_ticket(graph: &Graph, panel: NodeId) -> bool {
    let description = graph.description(panel);
    description.is_some_and(|description| description.kind == TICKET)
}

/// The outputs that a panel for trading reads for `broker`, in the order of its inputs
/// (`books::inputs` of `account-view`).
fn outputs_of(host: &Host, broker: NodeId) -> Result<[OutputPort; 6], String> {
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

fn reads_broker(host: &Host, panel: NodeId, broker: Option<NodeId>) -> bool {
    let outputs = broker.and_then(|broker| outputs_of(host, broker).ok());
    outputs.is_some_and(|outputs| reads(host.graph(), panel, &outputs))
}

impl AChart {
    /// Has each panel for trading follow the market of the chart in use in its window, before the step
    /// at `now`.
    pub(in crate::app) fn follow_market(&mut self, host: &mut Host, now: Timestamp) {
        self.desk.look(host, now);
        // The market of a preview may be gone with it, and an edit would become a part of it.
        if self.palette.layer.is_previewing() {
            return;
        }
        for (panel, broker) in self.panels_and_brokers(host) {
            let known = self.desk.panels.get(&panel);
            if let Some(known) = known.filter(|known| known.broker == broker) {
                let is_right = broker.is_none()
                    || known.is_broken
                    || (known.since.is_some() && reads_broker(host, panel, broker));
                if is_right {
                    self.keep_connected(host, panel);
                    continue;
                }
            }
            // At first the market of a chart may not be known yet, which is no choice of the user's.
            if known.is_some_and(|known| known.broker.is_some()) {
                self.desk.found.retain(|&found| found != panel);
            }
            let may_order = !self.desk.found.contains(&panel);
            self.turn_to(host, panel, broker, may_order);
        }
    }

    /// Hands the panels for trading what the app says of their accounts. Returns whether one looks
    /// different, so the windows draw again.
    pub(in crate::app) fn show_accounts(&mut self, host: &mut Host) -> bool {
        let panels: Vec<_> = self.desk.panels.keys().copied().collect();
        let told = panels.into_iter().map(|panel| self.tell(host, panel));
        // Each of them, and not only up to the first that changed.
        told.filter(|told| *told == Ok(true)).count() > 0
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

    /// Connects the orders of `panel` again if that ended by itself, as when the panel was built anew.
    fn keep_connected(&mut self, host: &mut Host, panel: NodeId) {
        let Some(shown) = self.desk.panels.get_mut(&panel) else {
            return;
        };
        if let Some(choice) = &shown.choice
            && let Err(error) = host.connect_panel_to_broker(choice)
        {
            // The host connected it to none.
            report(&format!("a panel can't order any more: {error}"));
            shown.choice = None;
        }
    }

    /// Has `panel` show the account of `broker`, or none, and order there if it `may_order`.
    ///
    /// The orders are disconnected first and connected last. So whichever of these fails, the panel
    /// never orders at one broker beside the rows of another.
    fn turn_to(&mut self, host: &mut Host, panel: NodeId, broker: Option<NodeId>, may_order: bool) {
        host.disconnect_panel(panel);
        let shown = |since, is_broken| Shown {
            broker,
            since,
            choice: None,
            is_broken,
        };
        self.desk.panels.insert(panel, shown(None, false));
        let Some(broker) = broker else {
            let _told = self.tell(host, panel);
            return;
        };
        let told = self.wire(host, panel, broker).and_then(|since| {
            self.desk.panels.insert(panel, shown(Some(since), false));
            self.tell(host, panel)
        });
        if let Err(error) = told {
            report(&format!("a panel can't show its account: {error}"));
            // Without the names, which may be what is wrong. The old ones never stay.
            self.desk.panels.insert(panel, shown(None, true));
            let _told = self.tell(host, panel);
            return;
        }
        if !may_order {
            return;
        }
        let connected = host.choose_broker(panel, broker).and_then(|choice| {
            host.connect_panel_to_broker(&choice)?;
            Ok(choice)
        });
        match connected {
            Ok(choice) => {
                if let Some(shown) = self.desk.panels.get_mut(&panel) {
                    shown.choice = Some(choice);
                }
            }
            Err(error) => report(&format!("a panel can't order: {error}")),
        }
    }

    /// Connects the inputs of `panel` to `broker`, as a step that goes with the one before, unless they
    /// are already. Returns the time of the step from which on the panel's rows are that broker's.
    fn wire(
        &mut self,
        host: &mut Host,
        panel: NodeId,
        broker: NodeId,
    ) -> Result<Timestamp, String> {
        let now = self.desk.now;
        broker::Names::of(host, broker).ok_or("its names can't be shown")?;
        let outputs = outputs_of(host, broker)?;
        if reads(host.graph(), panel, &outputs) {
            // One that the workspace opened with, or that an undo brought back, starts in this step.
            let wired = self.desk.wired.get(&panel);
            let since = wired.filter(|(of, _)| *of == broker).map_or(now, |it| it.1);
            self.desk.wired.insert(panel, (broker, since));
            return Ok(since);
        }
        self.desk.wired.remove(&panel);
        let graph = host.graph_mut();
        graph.begin_group_with_label(TIDY);
        let connected = outputs
            .into_iter()
            .enumerate()
            .try_for_each(|(place, from)| {
                let input = panel.input(place);
                let _old = graph.disconnect(input);
                graph.connect(from, input)
            });
        if let Err(error) = connected {
            charts::abandon(host, &mut self.windows);
            return Err(error.to_string());
        }
        host.graph_mut().end_group();
        self.desk.wired.insert(panel, (broker, now));
        Ok(now)
    }

    /// Hands `panel` its data, and returns whether that is different from before.
    fn tell(&self, host: &mut Host, panel: NodeId) -> Result<bool, String> {
        let Some(shown) = self.desk.panels.get(&panel) else {
            return Ok(false);
        };
        let is_ticket = is_ticket(host.graph(), panel);
        let lines = self.desk.lines(host, shown, is_ticket);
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
