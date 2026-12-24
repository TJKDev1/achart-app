//! A symbol on the watchlist, and the fields the workspace keeps of it.

use std::collections::BTreeMap;

use achart_core::{Setting, Settings};
use achart_desktop::EntryRef;
use achart_host::catalog::{Entry, EntryKind, TimeUnit, Timeframe};

/// Saved values, by the names below.
pub(crate) type Fields = BTreeMap<String, Setting>;

const PLUGIN: &str = "plugin";
pub(super) const SYMBOL: &str = "symbol";
/// The entry's id and title, which are left out where they're the symbol.
const ID: &str = "id";
const TITLE: &str = "title";
/// Starts the name of each setting of an entry or a timeframe.
const SETTINGS: &str = "settings.";

/// A symbol on the list: what a source's catalog said of it, which a click opens on a chart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListedSymbol {
    /// The source plugin whose catalog listed it.
    pub(crate) plugin: String,
    pub(crate) symbol: String,
    /// What the catalog names its entry by, and its title there.
    id: String,
    title: String,
    /// What the source needs to load it, and the timeframes it offers.
    settings: Settings,
    timeframes: Vec<Timeframe>,
}

impl ListedSymbol {
    /// The entry `entry` of `plugin`, if it's a symbol a row can show.
    pub(crate) fn new(plugin: &str, entry: &Entry) -> Option<Self> {
        let EntryKind::Symbol(symbol) = &entry.kind else {
            return None;
        };
        let listed = Self {
            plugin: plugin.to_owned(),
            symbol: symbol.clone(),
            id: entry.id.clone(),
            title: entry.title.clone(),
            settings: entry.settings.clone(),
            timeframes: entry.timeframes.clone(),
        };
        is_shown(symbol).then_some(listed)
    }

    /// The catalog's entry, without the second line the picker shows.
    pub(crate) fn entry(&self) -> Entry {
        Entry {
            id: self.id.clone(),
            title: self.title.clone(),
            detail: String::new(),
            kind: EntryKind::Symbol(self.symbol.clone()),
            settings: self.settings.clone(),
            timeframes: self.timeframes.clone(),
        }
    }

    /// What names it to its source for a quote.
    pub(crate) fn quoted_as(&self) -> EntryRef<'_> {
        EntryRef {
            plugin: &self.plugin,
            id: &self.id,
        }
    }

    pub(crate) fn timeframes(&self) -> &[Timeframe] {
        &self.timeframes
    }

    /// What the workspace keeps of it, but for its timeframes.
    pub(crate) fn to_fields(&self) -> Fields {
        let mut fields = Fields::new();
        let mut text = |name: &str, value: &str| {
            fields.insert(name.to_owned(), Setting::Str(value.to_owned()));
        };
        text(PLUGIN, &self.plugin);
        text(SYMBOL, &self.symbol);
        for (name, value) in [(ID, &self.id), (TITLE, &self.title)] {
            if *value != self.symbol {
                text(name, value);
            }
        }
        put_settings(&mut fields, SETTINGS, &self.settings);
        fields
    }

    /// Reads what [`to_fields`](Self::to_fields) gave, with `timeframes`, or `None` without a plugin
    /// or a symbol a row can show.
    pub(crate) fn from_fields(fields: &Fields, timeframes: Vec<Timeframe>) -> Option<Self> {
        let symbol = text(fields, SYMBOL).filter(|symbol| is_shown(symbol))?;
        let or_symbol = |name: &str| text(fields, name).unwrap_or(symbol).to_owned();
        Some(Self {
            plugin: text(fields, PLUGIN)?.to_owned(),
            symbol: symbol.to_owned(),
            id: or_symbol(ID),
            title: or_symbol(TITLE),
            settings: take_settings(fields, SETTINGS),
            timeframes,
        })
    }
}

/// Whether a row can show `symbol`: the panel gets a row as a line of fields with tabs between them.
fn is_shown(symbol: &str) -> bool {
    !symbol.is_empty() && !symbol.chars().any(char::is_control)
}

/// What the workspace keeps of an entry's `timeframes`.
pub(crate) fn timeframe_fields(timeframes: &[Timeframe]) -> Fields {
    let mut fields = Fields::new();
    for (index, timeframe) in timeframes.iter().enumerate() {
        let at = timeframe_prefix(index);
        fields.insert(format!("{at}count"), Setting::Int(timeframe.count.into()));
        fields.insert(
            format!("{at}unit"),
            Setting::Str(unit_name(timeframe.unit).into()),
        );
        put_settings(&mut fields, &format!("{at}{SETTINGS}"), &timeframe.settings);
    }
    fields
}

/// Reads what [`timeframe_fields`] gave, or `None` if a field doesn't make sense.
pub(crate) fn read_timeframes(fields: &Fields) -> Option<Vec<Timeframe>> {
    let mut timeframes = Vec::new();
    // Each timeframe has fields of its own, so there are never more of them than fields.
    for index in 0..fields.len() {
        let at = timeframe_prefix(index);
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
    Some(timeframes)
}

pub(crate) fn text<'f>(fields: &'f Fields, name: &str) -> Option<&'f str> {
    match fields.get(name)? {
        Setting::Str(text) => Some(text),
        Setting::Bool(_) | Setting::Int(_) | Setting::F64(_) => None,
    }
}

/// Starts the name of each field of the timeframe at `index`.
fn timeframe_prefix(index: usize) -> String {
    format!("{index:02}.")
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
