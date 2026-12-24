//! The rows the app hands a watchlist panel, with the prices the host has (engine ADR 0102).
//!
//! The panel documents the layout of the data, in `rows.rs` of its crate. It is made for people to
//! read as it is: the app formats the numbers, so a row shows a price as the charts do.

use achart_core::Licence;
use achart_desktop::{Host, QuoteState, QuotesStatus};
use achart_host::panel::AppData;
use achart_host::quotes::{Quote, QuoteAnswer, QuoteSince};

use super::ListedSymbol;
use crate::numbers::{self, Trend};

/// The name of the data, which the panel knows its layout by.
pub(crate) const ROWS: &str = "watchlist.rows.1";

/// The tag of a connection that holds. The engine's crates for apps don't export the type of a
/// connection's state, only its values (achartengine#1006).
const CONNECTED: u64 = 0;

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
        let (mut price, mut change) = (String::new(), String::new());
        if let QuoteState::Answered(quoted) = host.quote(one.quoted_as())
            && let QuoteAnswer::Quote(quote) = quoted.answer
        {
            licence = licence.and(quoted.licence);
            price = numbers::price(quote.price, Some(quote.decimals));
            change = change_of(&quote, &mut letters);
            if !is_live(&host.quotes_status(&one.plugin)) {
                letters.push('o');
            }
        }
        let row = [&letters, one.symbol.as_str(), &price, &change];
        text.push_str(&row.join("\t"));
        text.push('\n');
    }
    let data = AppData {
        name: ROWS.to_owned(),
        data: text.into_bytes(),
    };
    (data, licence)
}

/// Whether prices of a source with quotes in `status` are of now. One that never reported a
/// connection may have none to lose.
fn is_live(status: &QuotesStatus) -> bool {
    match status {
        QuotesStatus::Running(state) => state.is_none_or(|state| state.tag() == CONNECTED),
        QuotesStatus::Unsupported | QuotesStatus::Idle | QuotesStatus::Failed { .. } => false,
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
