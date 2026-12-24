//! The rows the app hands the panel, whose layout is the app's own (engine ADR 0102).
//!
//! The data named [`ROWS`] is UTF-8 text with a line for each row, in the list's order. A line
//! holds these fields with a tab between them, of which the last may be missing:
//!
//! 1. letters for what is true of the row, in any order: `a` it's the active chart's symbol, `u` the
//!    price rose or `d` it fell, and `h` the change is over 24 hours;
//! 2. the symbol;
//! 3. the last price as the row shows it, such as `96,631.9`, or nothing without one;
//! 4. the change in percent, such as `+1.92%`, or nothing without one;
//! 5. what became of the source's connection, such as `Reconnecting`, if the price is old because of
//!    it, or nothing;
//! 6. the colour of an old price on the active chart's row, such as `#4a5557`, or nothing. A panel
//!    doesn't know the theme's colours, and no token names one that reads on every theme's fill.
//!
//! The panel draws the texts unchanged. A reader skips letters it doesn't know, and the fields after
//! the sixth.

use achart_sdk::draw::Color;
use achart_sdk::panel::AppData;
use achart_ui::Key;

/// The name of the data, which ends in the version of its layout.
pub(crate) const ROWS: &str = "watchlist.rows.1";

/// What stands for a price there is none of.
const NONE: &str = "\u{2013}";

/// Which way a price went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trend {
    Up,
    Down,
    Flat,
}

/// One listed symbol and what the app knows of its price.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) symbol: String,
    /// The last price, or empty without one.
    pub(crate) price: String,
    /// The change in percent, or empty without one.
    pub(crate) change: String,
    pub(crate) trend: Trend,
    /// Whether the change is over 24 hours.
    pub(crate) is_over_a_day: bool,
    /// Whether it's the active chart's symbol.
    pub(crate) is_active: bool,
    /// What became of the source's connection while the price is old, or empty.
    pub(crate) lost: String,
    /// What an old price is written in on the active chart's row, if the app said.
    pub(crate) old_ink: Option<Color>,
}

impl Row {
    /// The price, or a dash without one.
    pub(crate) fn price_or_dash(&self) -> &str {
        if self.price.is_empty() {
            NONE
        } else {
            &self.price
        }
    }

    /// Whether the price stopped coming, so it and the change are muted.
    pub(crate) const fn is_old(&self) -> bool {
        !self.lost.is_empty()
    }
}

/// The row whose semantic node has `id`.
pub(crate) fn row_with(rows: &[Row], id: u64) -> Option<&Row> {
    rows.iter().find(|row| Key::named(&row.symbol).0 == id)
}

/// The rows in `data`, or `None` if it's for another panel. A line with fewer than four fields is
/// left out.
///
/// # Errors
///
/// If the rows aren't text.
pub(crate) fn read(data: &AppData) -> Result<Option<Vec<Row>>, String> {
    if data.name != ROWS {
        return Ok(None);
    }
    let text = std::str::from_utf8(&data.data).map_err(|error| error.to_string())?;
    Ok(Some(text.lines().filter_map(read_row).collect()))
}

fn read_row(line: &str) -> Option<Row> {
    let mut fields = line.split('\t');
    let letters = fields.next()?;
    let mut field = || fields.next().map(str::to_owned);
    Some(Row {
        symbol: field()?,
        price: field()?,
        change: field()?,
        lost: field().unwrap_or_default(),
        old_ink: field().and_then(|ink| Color::parse(&ink)),
        trend: if letters.contains('u') {
            Trend::Up
        } else if letters.contains('d') {
            Trend::Down
        } else {
            Trend::Flat
        },
        is_over_a_day: letters.contains('h'),
        is_active: letters.contains('a'),
    })
}

#[cfg(test)]
mod tests;
