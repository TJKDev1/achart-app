//! A symbol on the watchlist, and the fields the workspace keeps of it.

use std::collections::BTreeMap;

use achart_core::{ColumnType, Graph, NodeId, OutputPort, Setting, Settings};
use achart_desktop::Host;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

use super::is_kind;
use crate::bundled::{SAMPLE_SOURCE, SAMPLE_SYMBOL};
use crate::{charts, workspace};

/// One symbol's saved values, by the names below.
pub(crate) type Fields = BTreeMap<String, Setting>;

const PLUGIN: &str = "plugin";
const FEED: &str = "feed";
const SYMBOL: &str = "symbol";
const ID: &str = "id";
const TITLE: &str = "title";
/// Starts the name of each of the entry's source settings.
const SETTINGS: &str = "settings.";

/// A symbol on the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    /// The source plugin that brings its prices.
    pub(crate) plugin: String,
    /// The entry of the plugin's catalog, which opens the symbol on a chart too.
    pub(crate) entry: Entry,
    /// The node that brings its bars while a panel is open. The graph lacks it while the plugin
    /// isn't loaded. The sample source's is the workspace's own, and isn't kept here.
    pub(crate) feed: Option<NodeId>,
}

impl Listed {
    /// The entry `entry` of `plugin`, if it's a symbol a row can show.
    pub(crate) fn new(plugin: &str, entry: &Entry) -> Option<Self> {
        let listed = Self {
            plugin: plugin.to_owned(),
            entry: Entry {
                // The picker's second line, which the watchlist has no place for.
                detail: String::new(),
                ..entry.clone()
            },
            feed: None,
        };
        // A row is a line of the panel's setting.
        let shows = !listed.symbol().is_empty() && !listed.symbol().chars().any(char::is_control);
        shows.then_some(listed)
    }

    /// The bundled sample source, which has no catalog.
    pub(crate) fn sample() -> Self {
        Self {
            plugin: SAMPLE_SOURCE.into(),
            entry: Entry {
                id: SAMPLE_SYMBOL.into(),
                title: SAMPLE_SYMBOL.into(),
                detail: String::new(),
                kind: EntryKind::Symbol(SAMPLE_SYMBOL.into()),
                settings: Settings::new(),
                timeframes: Vec::new(),
            },
            feed: None,
        }
    }

    pub(crate) fn is_sample(&self) -> bool {
        self.plugin == SAMPLE_SOURCE
    }

    /// The symbol, or an empty text for an entry that isn't one, which the list never holds.
    pub(crate) fn symbol(&self) -> &str {
        match &self.entry.kind {
            EntryKind::Symbol(symbol) => symbol,
            EntryKind::File | EntryKind::Metric => "",
        }
    }

    /// The timeframe the prices come in, by its index: hours, or else days, or else the entry's
    /// first. The shorter the bars, the closer the change over a day is to 24 hours.
    pub(crate) fn timeframe(&self) -> Option<usize> {
        let at = |unit| {
            self.entry
                .timeframes
                .iter()
                .position(|frame| frame.count == 1 && frame.unit == unit)
        };
        at(TimeUnit::Hours).or_else(|| at(TimeUnit::Days))
    }

    /// The node that brings its bars, if the graph runs it.
    pub(crate) fn running(&self, graph: &Graph) -> Option<NodeId> {
        self.feed.filter(|&node| is_kind(graph, node, &self.plugin))
    }

    /// The output that brings its bars, if its source runs and has a close by time.
    pub(crate) fn bars(&self, host: &Host) -> Option<OutputPort> {
        let graph = host.graph();
        let node = if self.is_sample() {
            workspace::sample_node(host)?
        } else {
            self.running(graph)?
        };
        let port = charts::bars_port(graph, node);
        let schema = graph.output_schema(port)?;
        let has_close = schema
            .columns
            .iter()
            .any(|column| column.name == "close" && column.column_type == ColumnType::F64);
        (has_close && schema.key == Some(ColumnType::Timestamp)).then_some(port)
    }

    /// What the workspace keeps of it.
    pub(crate) fn to_fields(&self) -> Fields {
        let mut fields = Fields::new();
        let mut text = |name: &str, value: &str| {
            fields.insert(name.to_owned(), Setting::Str(value.to_owned()));
        };
        text(PLUGIN, &self.plugin);
        text(SYMBOL, self.symbol());
        text(ID, &self.entry.id);
        text(TITLE, &self.entry.title);
        if let Some(feed) = self.feed.and_then(|node| i64::try_from(node.index()).ok()) {
            fields.insert(FEED.to_owned(), Setting::Int(feed));
        }
        put_settings(&mut fields, SETTINGS, &self.entry.settings);
        for (index, frame) in self.entry.timeframes.iter().enumerate() {
            let at = frame_prefix(index);
            fields.insert(format!("{at}count"), Setting::Int(frame.count.into()));
            fields.insert(
                format!("{at}unit"),
                Setting::Str(unit_name(frame.unit).into()),
            );
            put_settings(&mut fields, &format!("{at}{SETTINGS}"), &frame.settings);
        }
        fields
    }

    /// Reads what [`to_fields`](Self::to_fields) gave, or `None` if a field is missing or
    /// doesn't make sense.
    pub(crate) fn from_fields(fields: &Fields) -> Option<Self> {
        let mut timeframes = Vec::new();
        loop {
            let at = frame_prefix(timeframes.len());
            let Some(count) = fields.get(&format!("{at}count")) else {
                break;
            };
            let Setting::Int(count) = count else {
                return None;
            };
            timeframes.push(Timeframe {
                count: u32::try_from(*count).ok().filter(|&count| count > 0)?,
                unit: unit_named(text(fields, &format!("{at}unit"))?)?,
                settings: take_settings(fields, &format!("{at}{SETTINGS}")),
            });
        }
        let entry = Entry {
            id: text(fields, ID)?.to_owned(),
            title: text(fields, TITLE)?.to_owned(),
            detail: String::new(),
            kind: EntryKind::Symbol(text(fields, SYMBOL)?.to_owned()),
            settings: take_settings(fields, SETTINGS),
            timeframes,
        };
        Some(Self {
            feed: feed_of(fields).map(|(node, _)| node),
            ..Self::new(text(fields, PLUGIN)?, &entry)?
        })
    }
}

/// The node `fields` names as the symbol's source, and its plugin, readable even when the rest
/// isn't.
pub(crate) fn feed_of(fields: &Fields) -> Option<(NodeId, &str)> {
    let Some(Setting::Int(feed)) = fields.get(FEED) else {
        return None;
    };
    let node = NodeId::from_index(usize::try_from(*feed).ok()?);
    Some((node, text(fields, PLUGIN)?))
}

fn text<'f>(fields: &'f Fields, name: &str) -> Option<&'f str> {
    match fields.get(name)? {
        Setting::Str(text) => Some(text),
        Setting::Bool(_) | Setting::Int(_) | Setting::F64(_) => None,
    }
}

/// Starts the name of each field of the timeframe at `index`.
fn frame_prefix(index: usize) -> String {
    format!("frame.{index:02}.")
}

fn put_settings(fields: &mut Fields, prefix: &str, settings: &Settings) {
    for (name, value) in settings.iter() {
        fields.insert(format!("{prefix}{name}"), value.clone());
    }
}

fn take_settings(fields: &Fields, prefix: &str) -> Settings {
    fields
        .iter()
        .filter_map(|(name, value)| Some((name.strip_prefix(prefix)?, value)))
        .fold(Settings::new(), |settings, (name, value)| {
            settings.with(name, value.clone())
        })
}

const UNITS: [TimeUnit; 7] = [
    TimeUnit::Ticks,
    TimeUnit::Seconds,
    TimeUnit::Minutes,
    TimeUnit::Hours,
    TimeUnit::Days,
    TimeUnit::Weeks,
    TimeUnit::Months,
];

const fn unit_name(unit: TimeUnit) -> &'static str {
    match unit {
        TimeUnit::Ticks => "ticks",
        TimeUnit::Seconds => "seconds",
        TimeUnit::Minutes => "minutes",
        TimeUnit::Hours => "hours",
        TimeUnit::Days => "days",
        TimeUnit::Weeks => "weeks",
        TimeUnit::Months => "months",
    }
}

fn unit_named(name: &str) -> Option<TimeUnit> {
    UNITS.into_iter().find(|&unit| unit_name(unit) == name)
}

#[cfg(test)]
mod tests;
