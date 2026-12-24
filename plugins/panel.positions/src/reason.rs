//! What the history says of a fill or an order's end.

use achart_plugin_account_view::books::{News, Outcome};
use achart_plugin_account_view::reason::{What, is_refusal, known, one_line};

use crate::table::{Cell, Ink, NONE};

/// What the history says of `news`: what became of the order, why it was refused or cut down, and the
/// exchange's own words.
pub(crate) fn result(news: &News) -> Cell {
    let known_reason = known(news.reason.as_deref());
    let cut = known(news.cut.as_deref()).map_or("", |(_, why)| why);
    let (text, ink) = match (news.outcome, known_reason) {
        (Outcome::Untold, _) => (NONE, Ink::Muted),
        (Outcome::Filled, _) => ("Filled", Ink::Text),
        (Outcome::PartlyFilled, _) => ("Partly filled", Ink::Text),
        (Outcome::Ended | Outcome::EndedAtOnce, Some((What::Ended, how))) => (how, Ink::Muted),
        (Outcome::EndedAtOnce, _) if is_refusal(news) => ("Refused", Ink::Down),
        (Outcome::Ended | Outcome::EndedAtOnce, _) => ("Ended", Ink::Muted),
    };
    let why = known_reason.map_or("", |(_, why)| why);
    let mut cell = Cell::text(text).inked(ink);
    cell.reason = if why.is_empty() || why == text {
        cut
    } else {
        why
    };
    cell.message = news.message.as_deref().map(one_line).unwrap_or_default();
    cell
}
