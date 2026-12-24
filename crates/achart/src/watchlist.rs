//! The watchlist's symbols (ADR 0006).
//!
//! The list belongs to the workspace, which keeps it as undoable state of the app's ([`saved`]). So an
//! edit is one step of the undo history, a save writes it, and it outlasts closing the panel. Each
//! symbol is a [`ListedSymbol`]: the catalog entry the user picked, which opens it on a chart and
//! names it to its source.
//!
//! The prices never touch the graph. The host asks the sources for the entries of the lists on
//! show, and the app hands each panel its rows ([`rows`]).

use achart_core::{Graph, NodeId};
use achart_desktop::Host;
use achart_host::catalog::Entry;

pub(crate) use self::listed::ListedSymbol;
use crate::bundled::WATCHLIST;

mod listed;
pub(crate) mod rows;
mod saved;

/// Why an edit of the list wasn't made. The list is as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotEdited {
    /// The entry is a file or a metric, or its symbol can't be a row.
    NotASymbol,
    /// The symbol is on the list, from this source or another.
    AlreadyListed,
    /// The workspace can't keep a longer list.
    Full,
    /// A newer app wrote the list, or it is damaged, so this app leaves it as it is.
    Unreadable,
}

impl NotEdited {
    /// A few words for the picker to show.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::NotASymbol => "Not a symbol",
            Self::AlreadyListed => "Already listed",
            Self::Full => "Watchlist full",
            Self::Unreadable => "Watchlist unreadable",
        }
    }
}

/// Where a symbol moves in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Up,
    Down,
}

/// Puts `entry` of `plugin` at the end of the list, as one undo step.
///
/// # Errors
///
/// Why it didn't join.
pub(crate) fn add(host: &mut Host, plugin: &str, entry: &Entry) -> Result<(), NotEdited> {
    let new = ListedSymbol::new(plugin, entry).ok_or(NotEdited::NotASymbol)?;
    let mut list = saved::read(host)?;
    if place_of(&list, &new.symbol).is_some() {
        return Err(NotEdited::AlreadyListed);
    }
    let label = format!("{} added", new.symbol);
    list.push(new);
    write(host, &list, &label)
}

/// Takes `symbol` off the list, as one undo step. Returns whether it was on it.
///
/// # Errors
///
/// If this app can't read the list.
pub(crate) fn remove(host: &mut Host, symbol: &str) -> Result<bool, NotEdited> {
    let mut list = saved::read(host)?;
    let Some(place) = place_of(&list, symbol) else {
        return Ok(false);
    };
    let _gone = list.remove(place);
    write(host, &list, &format!("{symbol} removed"))?;
    Ok(true)
}

/// Swaps `symbol` with the one above or below it, as one undo step. Returns whether there was one.
///
/// # Errors
///
/// If this app can't read the list.
pub(crate) fn shift(
    host: &mut Host,
    symbol: &str,
    direction: Direction,
) -> Result<bool, NotEdited> {
    let mut list = saved::read(host)?;
    let Some(place) = place_of(&list, symbol) else {
        return Ok(false);
    };
    let other = match direction {
        Direction::Up => place.checked_sub(1),
        Direction::Down => Some(place + 1).filter(|&below| below < list.len()),
    };
    let Some(other) = other else {
        return Ok(false);
    };
    list.swap(place, other);
    write(host, &list, &format!("{symbol} moved"))?;
    Ok(true)
}

fn place_of(list: &[ListedSymbol], symbol: &str) -> Option<usize> {
    list.iter().position(|one| one.symbol == symbol)
}

/// Keeps `list` in the workspace, as an undo step named `label`.
fn write(host: &mut Host, list: &[ListedSymbol], label: &str) -> Result<(), NotEdited> {
    host.graph_mut().begin_group_with_label(label);
    let written = saved::write(host, list);
    host.graph_mut().end_group();
    written
}

/// The symbols on the list, in order. None if the list doesn't read.
pub(crate) fn symbols(host: &Host) -> Vec<ListedSymbol> {
    saved::read(host).unwrap_or_default()
}

/// Whether this app can read the list the workspace holds.
pub(crate) fn is_readable(host: &Host) -> bool {
    saved::read(host).is_ok()
}

/// Whether `node` is a watchlist panel. One whose plugin isn't loaded isn't in the graph.
pub(crate) fn is_panel(graph: &Graph, node: NodeId) -> bool {
    graph
        .description(node)
        .is_some_and(|description| description.kind == WATCHLIST)
}

#[cfg(test)]
pub(crate) mod tests;
