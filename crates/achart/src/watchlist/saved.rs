//! The watchlist as the workspace keeps it: a settings layer of the graph, which the engine
//! saves and undoes without reading it.
//!
//! Only [`read()`] and [`write()`] touch the layer, so an engine API for the app's own undoable state
//! (TJKDev1/achartengine#867) can take its place here.
//!
//! The layer is a map of settings. The symbol at place `n` has the fields of
//! [`Listed::to_fields`], each named `nnn.<field>`, and `dropped.<node>` names the plugin of a
//! source that has to stop once that plugin loads. What this app can't read it writes back as
//! it was.

use std::collections::BTreeMap;

use achart_core::{Graph, LayerScope, NodeId, Setting, Settings, SettingsLayer};
use achart_host::{MAX_LAYER_BYTES, SettingsCodec as _};

use super::NotAdded;
use super::listed::{Fields, Listed};

/// The key of the layer.
pub(super) const LAYER: &[u8] = b"achart.watchlist";
/// The version of the layout above. A layer of a higher one is never written over.
pub(super) const VERSION: u32 = 1;
/// Starts the name of a source to stop.
const DROPPED: &str = "dropped";
/// How many digits a symbol's place has.
const PLACE_DIGITS: usize = 3;

/// The list, with what this app couldn't read of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct List {
    pub(crate) items: Vec<Item>,
    /// The sources of removed symbols whose plugin wasn't loaded, with that plugin. The engine
    /// starts such a node again when the plugin loads, and then it has to go.
    pub(crate) dropped: BTreeMap<NodeId, String>,
    /// Settings that belong to no symbol this app knows.
    pub(crate) other: Fields,
}

/// A place on the list.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Listed(Listed),
    /// A symbol that doesn't read, or repeats one, kept as it is and not shown.
    Unread(Fields),
}

impl List {
    /// The symbols, in order.
    pub(crate) fn symbols(&self) -> impl Iterator<Item = &Listed> {
        self.items.iter().filter_map(|item| match item {
            Item::Listed(one) => Some(one),
            Item::Unread(_) => None,
        })
    }

    /// The symbols, in order, to change.
    pub(crate) fn symbols_mut(&mut self) -> impl Iterator<Item = &mut Listed> {
        self.items.iter_mut().filter_map(|item| match item {
            Item::Listed(one) => Some(one),
            Item::Unread(_) => None,
        })
    }

    /// Whether `symbol` is on the list.
    pub(crate) fn has(&self, symbol: &str) -> bool {
        self.symbols().any(|one| one.symbol() == symbol)
    }

    /// Takes `symbol` off the list.
    pub(crate) fn take(&mut self, symbol: &str) -> Option<Listed> {
        let at = self
            .items
            .iter()
            .position(|item| matches!(item, Item::Listed(one) if one.symbol() == symbol))?;
        match self.items.remove(at) {
            Item::Listed(one) => Some(one),
            Item::Unread(_) => None,
        }
    }
}

/// Whether the workspace ever had a list.
pub(super) fn exists(graph: &Graph) -> bool {
    graph.layer(LAYER).is_some()
}

/// The list the graph holds, empty if it never held one.
///
/// # Errors
///
/// [`NotAdded::Unreadable`] if a newer app wrote it or it isn't settings, so nothing writes over
/// it.
pub(super) fn read(graph: &Graph) -> Result<List, NotAdded> {
    let Some(layer) = graph.layer(LAYER) else {
        return Ok(List::default());
    };
    if layer.version > VERSION {
        return Err(NotAdded::Unreadable);
    }
    let values = Settings::decode(&layer.values).map_err(|_damaged| NotAdded::Unreadable)?;
    let mut places: BTreeMap<String, Fields> = BTreeMap::new();
    let mut list = List::default();
    for (name, value) in values.iter() {
        match name.split_once('.') {
            Some((place, field)) if is_place(place) => {
                let fields = places.entry(place.to_owned()).or_default();
                fields.insert(field.to_owned(), value.clone());
            }
            Some((DROPPED, node)) if let Some(dropped) = read_dropped(node, value) => {
                list.dropped.extend([dropped]);
            }
            _ => {
                list.other.insert(name.to_owned(), value.clone());
            }
        }
    }
    for fields in places.into_values() {
        let item = match Listed::from_fields(&fields) {
            Some(one) if !list.has(one.symbol()) => Item::Listed(one),
            Some(_) | None => Item::Unread(fields),
        };
        list.items.push(item);
    }
    Ok(list)
}

/// Keeps `list` in the graph, as an edit of the undo group the caller has open.
///
/// # Errors
///
/// [`NotAdded::Full`] if it is larger than a layer may be, and [`NotAdded::Graph`] if the graph
/// refuses it.
pub(super) fn write(graph: &mut Graph, list: &List) -> Result<(), NotAdded> {
    let mut values = Settings::new();
    for (name, value) in &list.other {
        values = values.with(name.as_str(), value.clone());
    }
    for (node, plugin) in &list.dropped {
        values = values.with(format!("{DROPPED}.{}", node.index()), plugin.as_str());
    }
    for (index, item) in list.items.iter().enumerate() {
        let fields = match item {
            Item::Listed(one) => &one.to_fields(),
            Item::Unread(fields) => fields,
        };
        // Settings are in the order of their names, so the digits keep the list's.
        for (field, value) in fields {
            values = values.with(format!("{index:0PLACE_DIGITS$}.{field}"), value.clone());
        }
    }
    let values = values
        .encode()
        .map_err(|error| NotAdded::Graph(error.to_string()))?;
    if !fits_a_layer(values.len()) {
        return Err(NotAdded::Full);
    }
    let layer = SettingsLayer {
        scope: LayerScope::Workspace,
        version: VERSION,
        values,
    };
    graph
        .set_layer(LAYER.to_vec(), layer)
        .map_err(|error| NotAdded::Graph(error.to_string()))
}

/// Whether the engine reads a layer of `bytes` bytes.
pub(super) const fn fits_a_layer(bytes: usize) -> bool {
    bytes <= MAX_LAYER_BYTES
}

fn is_place(text: &str) -> bool {
    text.len() == PLACE_DIGITS && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn read_dropped(node: &str, plugin: &Setting) -> Option<(NodeId, String)> {
    let Setting::Str(plugin) = plugin else {
        return None;
    };
    Some((NodeId::from_index(node.parse().ok()?), plugin.clone()))
}

#[cfg(test)]
mod tests;
