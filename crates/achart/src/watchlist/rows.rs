//! The rows the app hands a watchlist panel, with the prices the host has (engine ADR 0102).
//!
//! The panel documents the layout of the data, in `rows.rs` of its crate. The app formats the
//! numbers, so a row shows a price as the charts do.

use achart_core::Licence;
use achart_desktop::{Host, QuoteState, QuotesStatus};
use achart_host::panel::AppData;
use achart_host::quotes::{Quote, QuoteAnswer, QuoteSince};

use super::ListedSymbol;
use crate::numbers::{self, Trend};

/// The name of the data, which the panel knows its layout by.
pub(crate) const ROWS: &str = "watchlist.rows.1";

/// What the shell's status bar calls each state of a connection but the first, which holds, by the
/// state's tag. The engine's crates for apps don't export the type of the states, only its values
/// (achartengine#1006).
const LOST_STATES: [&str; 4] = ["Connecting", "Reconnecting", "Offline", FAILED];
/// What it calls a source that can't connect.
const FAILED: &str = "Failed";

/// The rows of `list` where `active` is the symbol of the active chart, and what the licences of
/// the prices in them allow together.
pub(crate) fn data(host: &Host, list: &[ListedSymbol], active: &str) -> (AppData, Licence) {
    let mut licence = Licence::default();
    let mut text = String::new();
    for one in list {
        let mut letters = String::new();
        if one.symbol == active {
            letters.push('a');
        }
        let (mut price, mut change, mut connection) = (String::new(), String::new(), "");
        if let QuoteState::Answered(quoted) = host.quote(one.quoted_as())
            && let QuoteAnswer::Quote(quote) = quoted.answer
        {
            licence = licence.and(quoted.licence);
            price = numbers::price(quote.price, Some(quote.decimals));
            change = change_of(&quote, &mut letters);
            connection = lost_connection(&host.quotes_status(&one.plugin));
        }
        let row = [&letters, one.symbol.as_str(), &price, &change, connection];
        text.push_str(&row.join("\t"));
        text.push('\n');
    }
    let data = AppData {
        name: ROWS.to_owned(),
        data: text.into_bytes(),
    };
    (data, licence)
}

/// What became of the connection of a source with quotes in `status`, or nothing while its prices
/// are of now. One that never reported a connection may have none to lose.
fn lost_connection(status: &QuotesStatus) -> &'static str {
    match status {
        QuotesStatus::Running(state) => state
            .and_then(|state| usize::try_from(state.tag()).ok()?.checked_sub(1))
            .map_or("", |lost| LOST_STATES.get(lost).copied().unwrap_or(FAILED)),
        QuotesStatus::Failed { .. } => FAILED,
        QuotesStatus::Unsupported | QuotesStatus::Idle => "Offline",
    }
}

/// How far `quote` moved in percent, empty without a change, with the letters of its way and of its
/// period put to `letters`.
fn change_of(quote: &Quote, letters: &mut String) -> String {
    let Some(percent) = quote.change_percent() else {
        return String::new();
    };
    let (text, trend) = numbers::change(percent);
    letters.extend(match trend {
        Trend::Up => Some('u'),
        Trend::Down => Some('d'),
        Trend::Flat => None,
    });
    if (quote.change).is_some_and(|change| change.since == QuoteSince::DayBefore) {
        letters.push('h');
    }
    text
}

#[cfg(test)]
mod tests;
