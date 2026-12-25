//! The workspace's paper accounts: a broker for each market that the user trades on paper.
//!
//! A broker counts with the prices of a source of its own, a copy of the chart's, which it owns. The
//! chart's own goes to another market when the user opens another symbol, and the broker would then
//! fill its orders at that market's prices. With the copy a stop also works on once the chart shows
//! something else, or is closed.
//!
//! The copy always has bars of 15 minutes, or the nearest the source has, whatever the chart shows.
//!
//! # What must never reach it
//!
//! A change of the chart's timeframe or symbol ends no connection of an account's and changes no order:
//!
//! - The broker has no owner, and its source belongs to it. The settings of a chart or a window, and
//!   those for one symbol or timeframe, don't reach what a node owns (engine ADR 0098).
//! - Both have each of their settings on themselves ([`hold_settings`]), so a default that changes
//!   later doesn't reach them either.
//! - No chart draws the source, since a chart changes in place what it draws. A rule for whoever draws
//!   the broker's outputs, which nothing here can hold them to: such a series gets no legend and never
//!   comes first on a chart, since the engine finds the chart's source from the first series with one.
//!
//! # Which account
//!
//! A market has one account in a workspace, whose stores are its own. A broker that is undone and set
//! up again goes on with what it had. The account's id has the market in it, but nothing reads that:
//! the broker saves the market beside it.

use std::fmt;

use achart_core::{
    ChartId, ColumnType, ColumnValues, Dataset, Graph, NodeId, OutputPort, Owner, Schema, Settings,
};
use achart_desktop::{Host, LayerTarget, Subject, TargetScope, Variant};
use achart_host::catalog::TimeUnit;
use achart_host::settings_schema::{Field, FieldKind};
use achart_host::{MAX_CLAIMS_PER_PLUGIN, SettingsCodec as _};

use crate::bundled::{PAPER_BROKER, SAMPLE_SOURCE};
use crate::settings_ui::catalog::plugin_schema;
use crate::{charts, preferences};

/// How long the bars of a broker's source are, in seconds.
const BARS: u64 = 15 * 60;
/// The columns in which a source names its market. The output that has them has its terms too.
const MARKET: &str = "market";
const CURRENCY: &str = "currency";
/// The places of the broker's inputs.
const BARS_INPUT: usize = 0;
const TERMS_INPUT: usize = 3;

/// How many paper accounts there can be. Each broker claims its account by a name, and the engine lets
/// the nodes of one plugin hold only so many in the whole app. One more would find that its account
/// can't be claimed. The app has one workspace open at a time, so all of them are in its graph.
pub(crate) const MOST_ACCOUNTS: usize = MAX_CLAIMS_PER_PLUGIN;

/// The name of the step that adds an account.
pub(crate) const STEP: &str = "Paper account";

/// Why a market got no account.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoAccount {
    /// There are as many as there can be.
    TooMany,
    /// What went wrong, for the log.
    Failed(String),
}

impl NoAccount {
    /// What the window says.
    pub(crate) fn notice(&self) -> &'static str {
        match self {
            Self::TooMany => "Too many paper accounts",
            Self::Failed(_) => "Couldn't add paper",
        }
    }
}

impl fmt::Display for NoAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany => write!(f, "there are {MOST_ACCOUNTS} already"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The settings that say which account a broker keeps.
mod setting {
    pub(super) const ACCOUNT: &str = "account";
    pub(super) const MARKET: &str = "market";
    /// Whether the source says the market's steps, so a new account waits for them.
    pub(super) const MARKET_TERMS: &str = "market_terms";
    /// How often the account was started over.
    pub(super) const RESETS: &str = "resets";
}

/// The output of `source` that names its market, if it has one.
fn market_port(graph: &Graph, source: NodeId) -> Option<OutputPort> {
    let has_text = |schema: &Schema, name: &str| {
        let mut columns = schema.columns.iter();
        columns.any(|column| column.name == name && column.column_type == ColumnType::Str)
    };
    let mut outputs = graph.outputs(source)?.iter();
    let place = outputs.position(|it| has_text(it, MARKET) && has_text(it, CURRENCY));
    place.map(|place| source.output(place))
}

/// What tells the market that `chart` shows from every other: the plugin of its source and the
/// symbol, such as `src.kraken:BTC/USD`. The source says it itself if it can, once it ran. Otherwise
/// the chart's symbol counts.
///
/// `None` for a chart without a source or a symbol, and for the sample: each copy of it makes up
/// prices of its own, so its broker's would be others than the chart's.
pub(crate) fn market_of(host: &Host, chart: ChartId) -> Option<String> {
    let graph = host.graph();
    let source = charts::bars_of(graph, chart)?.node;
    let plugin = &graph.description(source)?.kind;
    if plugin == SAMPLE_SOURCE {
        return None;
    }
    let told = market_port(graph, source).and_then(|port| {
        let ColumnValues::Str(names) = &graph.output(port)?.column(MARKET)?.values else {
            return None;
        };
        names.get(0).map(str::to_owned)
    });
    let symbol = &graph.chart(chart)?.symbol;
    told.or_else(|| (!symbol.is_empty()).then(|| format!("{plugin}:{symbol}")))
}

/// The broker of the workspace for `market`, as [`market_of`] names it.
pub(crate) fn broker_of(host: &Host, market: &str) -> Option<NodeId> {
    brokers(host).find(|&broker| {
        let settings = host.graph().description(broker);
        let settings = settings.and_then(|it| Settings::decode(&it.settings).ok());
        settings.is_some_and(|settings| settings.str(setting::MARKET) == Ok(market))
    })
}

/// Every broker of the workspace.
pub(crate) fn brokers(host: &Host) -> impl Iterator<Item = NodeId> + '_ {
    let nodes = host.graph().descriptions();
    nodes
        .filter(|(_, description)| description.kind == PAPER_BROKER)
        .map(|(node, _)| node)
}

/// The brokers of the workspace, each with how many orders rest there, or `None` before it says so.
pub(crate) fn resting(host: &Host) -> Vec<(NodeId, Option<usize>)> {
    let count = |broker| {
        let ports = host.broker_ports(broker).ok()?;
        host.graph()
            .output(ports.open_orders)
            .map(Dataset::row_count)
    };
    let brokers = brokers(host);
    brokers.map(|broker| (broker, count(broker))).collect()
}

/// What a walk through the history says: `label`, the name of its step, and that an account of the
/// `before` ones is paused, if the step took one away. Its orders wait until it is added again.
pub(crate) fn walked(
    host: &Host,
    label: Option<String>,
    before: &[(NodeId, Option<usize>)],
) -> Option<String> {
    let graph = host.graph();
    let is_gone = |(broker, _): &&(NodeId, Option<usize>)| graph.description(*broker).is_none();
    let mut gone = before.iter().filter(is_gone).peekable();
    if gone.peek().is_none() {
        return label;
    }
    // A number would be wrong as soon as one of them hasn't said its own.
    let orders: Option<usize> = gone.map(|&(_, orders)| orders).sum();
    let paused = match orders {
        None | Some(0) if label.as_deref() == Some(STEP) => return label,
        None | Some(0) => "account paused".to_owned(),
        Some(1) => "1 order paused".to_owned(),
        Some(orders) => format!("{orders} orders paused"),
    };
    Some(match label {
        Some(label) => format!("{label} · {paused}"),
        None => paused,
    })
}

/// What the panels say of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Names {
    /// What tells it from every other.
    pub(crate) account: String,
    /// The market's symbol, such as `BTC/USD`, and its two currencies.
    pub(crate) symbol: String,
    pub(crate) base: String,
    pub(crate) quote: String,
}

impl Names {
    /// Those of the account that `broker` keeps. `None` if one is empty or has a tab or a line break
    /// in it. What a panel gets about the account has a line for each fact, so the name of a market,
    /// which its source gives, could add some of its own.
    pub(crate) fn of(host: &Host, broker: NodeId) -> Option<Self> {
        let settings = &host.graph().description(broker)?.settings;
        let settings = Settings::decode(settings).ok()?;
        let name = |key| {
            let name = settings.str(key).ok();
            name.filter(|it| !it.is_empty() && !it.contains(char::is_control))
        };
        let (account, market) = (name(setting::ACCOUNT)?, name(setting::MARKET)?);
        let symbol = market.split_once(':').map_or(market, |(_, symbol)| symbol);
        let (base, quote) = symbol.split_once('/').unwrap_or((symbol, ""));
        Some(Self {
            account: account.to_owned(),
            symbol: symbol.to_owned(),
            base: base.to_owned(),
            quote: quote.to_owned(),
        })
    }
}

/// The bars that `broker` counts with, from its own source.
pub(crate) fn source_of(graph: &Graph, broker: NodeId) -> Option<OutputPort> {
    let wires = graph.connections(broker);
    let bars = wires
        .iter()
        .find(|wire| wire.to == broker.input(BARS_INPUT));
    bars.map(|wire| wire.from)
}

/// Lets each broker of a workspace take orders placed by hand, which one from an earlier version
/// doesn't, and returns how many it changed.
pub(crate) fn connect_all(host: &mut Host) -> usize {
    let mut changed = 0;
    for broker in brokers(host).collect::<Vec<_>>() {
        let revision = host.graph().revision();
        match host.connect_hand_orders(broker) {
            Ok(_) => changed += usize::from(host.graph().revision() != revision),
            Err(error) => crate::report(&format!("{broker} takes no orders by hand: {error}")),
        }
    }
    changed
}

/// Gives the market that `chart` shows its paper account, unless it has one, and returns the broker,
/// or `None` if the chart shows [no market](market_of). All of it is one undo step, or a part of the
/// one the caller has open.
///
/// # Errors
///
/// Why the market has none. The caller takes back what was done until then.
pub(crate) fn set_up(host: &mut Host, chart: ChartId) -> Result<Option<NodeId>, NoAccount> {
    let shown = charts::bars_of(host.graph(), chart);
    let Some((shown, market)) = shown.zip(market_of(host, chart)) else {
        return Ok(None);
    };
    if let Some(broker) = broker_of(host, &market) {
        return Ok(Some(broker));
    }
    if brokers(host).count() >= MOST_ACCOUNTS {
        return Err(NoAccount::TooMany);
    }
    host.graph_mut().begin_group_with_label(STEP);
    let added = add(host, shown.node, &market);
    host.graph_mut().end_group();
    added.map(Some).map_err(NoAccount::Failed)
}

/// Adds a broker for `market` with a copy of `source`.
fn add(host: &mut Host, source: NodeId, market: &str) -> Result<NodeId, String> {
    let (plugin, settings) = own_source(host, source)?;
    let own = add_node(host, &plugin, &settings)?;
    let terms = market_port(host.graph(), own);

    let schema = plugin_schema(host, PAPER_BROKER).ok_or("the paper broker isn't loaded")?;
    let settings = preferences::of(host)
        .plugin(PAPER_BROKER, schema)
        .with(setting::ACCOUNT, format!("paper:{market}"))
        .with(setting::MARKET, market)
        .with(setting::MARKET_TERMS, terms.is_some())
        // A user's default would start an account over that was undone and is added again.
        .with(setting::RESETS, 0_i64);
    let broker = add_node(host, PAPER_BROKER, &settings)?;

    let bars = charts::bars_port(host.graph(), own);
    let wires = [Some((bars, BARS_INPUT)), terms.map(|it| (it, TERMS_INPUT))];
    for (from, input) in wires.into_iter().flatten() {
        let connected = host.graph_mut().connect(from, broker.input(input));
        connected.map_err(|error| error.to_string())?;
    }
    host.set_owner(Subject::Node(own), Some(Owner::Node(broker)))
        .map_err(|error| error.to_string())?;
    host.connect_hand_orders(broker)
        .map_err(|error| error.to_string())?;
    hold_settings(host, own)?;
    hold_settings(host, broker)?;
    if Names::of(host, broker).is_none() {
        // The host drops a text that is too long, so the account would be one of no market. And one
        // with a line break can't be shown.
        return Err("the broker can't keep the market's name".to_owned());
    }
    Ok(broker)
}

/// Writes every setting that `node` runs with on the node itself, also those that are a default now.
/// Else it would follow the user's or the workspace's next value for them.
fn hold_settings(host: &mut Host, node: NodeId) -> Result<(), String> {
    let plugin = host.graph().description(node).map(|it| it.kind.clone());
    let plugin = plugin.ok_or("the node is gone")?;
    if plugin_schema(host, &plugin).is_none() {
        // Nothing gives it values but its description.
        return Ok(());
    }
    let resolved = host.resolve_settings(Subject::Node(node));
    let settings = resolved.map_err(|error| error.to_string())?.settings;
    let own = LayerTarget {
        plugin,
        scope: TargetScope::Node(node),
        variant: Variant::All,
    };
    host.set_settings_layer(&own, &settings)
        .map_err(|error| error.to_string())
}

fn add_node(host: &mut Host, plugin: &str, settings: &Settings) -> Result<NodeId, String> {
    let settings = settings.encode().map_err(|error| error.to_string())?;
    let yours = charts::your_defaults(host, plugin);
    host.add_node(plugin, settings, yours.as_your_defaults())
        .map_err(|error| error.to_string())
}

/// The plugin and the settings of a broker's copy of `source`: the same market in bars of about
/// [`BARS`].
fn own_source(host: &Host, source: NodeId) -> Result<(String, Settings), String> {
    let description = host.graph().description(source);
    let description = description.ok_or("the chart's source is gone")?;
    let settings = Settings::decode(&description.settings).map_err(|error| error.to_string())?;
    let bars = charts::timeframe_field(host, source).and_then(|(_, field)| {
        let nearest = nearest_timeframe(field)?;
        Some((field.name.clone(), nearest.to_owned()))
    });
    let settings = match bars {
        Some((field, timeframe)) => settings.with(&field, timeframe),
        None => settings,
    };
    Ok((description.kind.clone(), settings))
}

/// The option of `field`, a source's timeframes, whose bars are nearest to [`BARS`], and the shorter
/// of two that are as near.
fn nearest_timeframe(field: &Field) -> Option<&str> {
    let FieldKind::Choice { options, .. } = &field.kind else {
        return None;
    };
    let seconds = |timeframe: &str| match charts::length(timeframe)? {
        (seconds, TimeUnit::Seconds) => Some(seconds),
        _ => None,
    };
    options
        .iter()
        .filter_map(|option| Some((seconds(&option.value)?, &*option.value)))
        .min_by_key(|&(seconds, _)| (seconds.abs_diff(BARS), seconds))
        .map(|(_, timeframe)| timeframe)
}

pub(crate) mod price;
#[cfg(test)]
mod tests;
