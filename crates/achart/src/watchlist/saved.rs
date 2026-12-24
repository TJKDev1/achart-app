//! The watchlist as the workspace keeps it: a state of the app's own, which the engine saves and
//! undoes without reading it (engine ADR 0097).
//!
//! The state is a map of settings. The symbol at place `n` has the fields of
//! [`ListedSymbol::to_fields`], each named `nnnn.<field>`. A source gives most of its symbols the
//! same timeframes, so those are kept once, as `timeframes.<set>.<field>` with the fields of
//! [`timeframe_fields`], and a symbol names its set in `nnnn.timeframes`. With each symbol they
//! would be most of the state's size, which the engine limits.
//!
//! A list reads whole or not at all (ADR 0006), so a change of this layout, a new field among
//! them, needs a higher [`VERSION`].

use std::collections::{BTreeMap, BTreeSet};

use achart_core::{Setting, Settings};
use achart_desktop::{AppStateError, Host};
use achart_host::SettingsCodec as _;

use super::NotEdited;
use super::listed::{Fields, ListedSymbol, SYMBOL, read_timeframes, text, timeframe_fields};

/// The state's name.
pub(super) const STATE: &str = "achart-app.watchlist";
/// The version of the layout above. The engine refuses to write over a higher one.
pub(super) const VERSION: u32 = 1;
/// Names a symbol's set of timeframes, and starts the names of the sets' fields.
const TIMEFRAMES: &str = "timeframes";

/// The list the workspace holds, empty if it never held one.
///
/// # Errors
///
/// [`NotEdited::Unreadable`] if a newer app wrote it or it is damaged, so nothing writes over it.
pub(super) fn read(host: &Host) -> Result<Vec<ListedSymbol>, NotEdited> {
    let Some(state) = host.app_state(STATE) else {
        return Ok(Vec::new());
    };
    if state.version > VERSION {
        return Err(NotEdited::Unreadable);
    }
    let values = Settings::decode(state.value).map_err(|_damaged| NotEdited::Unreadable)?;
    let list = from_settings(&values).ok_or(NotEdited::Unreadable)?;
    // What a write would drop or change didn't read.
    let is_whole = to_settings(&list).encode().ok() == values.encode().ok();
    is_whole.then_some(list).ok_or(NotEdited::Unreadable)
}

/// Keeps `list` in the workspace, as an edit of the undo group the caller has open.
///
/// # Errors
///
/// [`NotEdited::Full`] if it is larger than the engine keeps, and [`NotEdited::Unreadable`] if a
/// newer app wrote the one there. Nothing changes then.
pub(super) fn write(host: &mut Host, list: &[ListedSymbol]) -> Result<(), NotEdited> {
    let value = to_settings(list)
        .encode()
        .map_err(|_too_large| NotEdited::Full)?;
    host.set_app_state(STATE, VERSION, value)
        .map_err(|error| match error {
            AppStateError::Newer { .. } => NotEdited::Unreadable,
            // The name is a valid one, so only the size is left.
            AppStateError::TooLarge { .. } | AppStateError::Name(_) => NotEdited::Full,
        })
}

fn to_settings(list: &[ListedSymbol]) -> Settings {
    let mut timeframe_sets: Vec<Fields> = Vec::new();
    let mut settings = Settings::new();
    for (place, one) in list.iter().enumerate() {
        let mut fields = one.to_fields();
        if !one.timeframes().is_empty() {
            let wanted = timeframe_fields(one.timeframes());
            let known = timeframe_sets.iter().position(|set| *set == wanted);
            let set = known.unwrap_or_else(|| {
                timeframe_sets.push(wanted);
                timeframe_sets.len() - 1
            });
            fields.insert(TIMEFRAMES.to_owned(), Setting::Str(set.to_string()));
        }
        // Settings are in the order of their names, so the digits keep the list's.
        settings = with_fields(settings, &format!("{place:04}"), fields);
    }
    for (set, fields) in timeframe_sets.into_iter().enumerate() {
        settings = with_fields(settings, &format!("{TIMEFRAMES}.{set}"), fields);
    }
    settings
}

/// `settings` with `fields`, each under `start` and a dot.
fn with_fields(settings: Settings, start: &str, fields: Fields) -> Settings {
    fields
        .into_iter()
        .fold(settings, |settings, (field, value)| {
            settings.with(format!("{start}.{field}"), value)
        })
}

/// Reads what [`to_settings`] gave, or `None` if a field is missing or makes no sense, or a symbol
/// is there twice.
fn from_settings(values: &Settings) -> Option<Vec<ListedSymbol>> {
    let mut places: BTreeMap<&str, Fields> = BTreeMap::new();
    let mut timeframe_sets: BTreeMap<&str, Fields> = BTreeMap::new();
    for (name, value) in values.iter() {
        let (start, rest) = name.split_once('.')?;
        let (fields, field) = if start == TIMEFRAMES {
            let (set, field) = rest.split_once('.')?;
            (timeframe_sets.entry(set).or_default(), field)
        } else {
            (places.entry(start).or_default(), rest)
        };
        fields.insert(field.to_owned(), value.clone());
    }
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for fields in places.values() {
        let timeframes = match text(fields, TIMEFRAMES) {
            Some(set) => read_timeframes(timeframe_sets.get(set)?)?,
            None => Vec::new(),
        };
        if !seen.insert(text(fields, SYMBOL)?) {
            return None;
        }
        list.push(ListedSymbol::from_fields(fields, timeframes)?);
    }
    Some(list)
}

#[cfg(test)]
mod tests;
