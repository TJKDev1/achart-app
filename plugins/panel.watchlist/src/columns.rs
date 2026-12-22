//! The price and change columns, drawn over the rows of an `achart-ui` list.
//!
//! The list draws each row's ground, mark, hover and symbol, and takes the input. A list row
//! holds one text, so the two right-aligned columns are drawn here, in the rectangles the
//! list's semantic tree gives its rows.

use std::cell::RefCell;
use std::collections::BTreeMap;

use achart_sdk::draw::semantic::{Node, Role};
use achart_sdk::draw::text::{Measure, Run};
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Font, Length, Paint, Point, Rect, Weight};

use crate::quote::{NONE, Quote, Trend};

/// The caption under the change column: how far back a change looks.
const DAY: &str = "24h";
/// What a symbol too long for its row ends with.
const ELLIPSIS: char = '\u{2026}';

/// How wide each column is, from the widest text in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Columns {
    /// The room for the symbol.
    pub(crate) symbol: f32,
    /// The price, right-aligned in it.
    price: f32,
    /// The change, right-aligned at the row's end, or `None` in a panel too narrow for it.
    change: Option<f32>,
}

impl Columns {
    /// The columns of rows `width` wide with these `symbols` and `quotes`. A panel too narrow
    /// for all three drops the change, and then cuts the symbols short.
    pub(crate) fn fit<'a>(
        width: f32,
        symbols: impl Iterator<Item = &'a str>,
        quotes: &[Option<&Quote>],
        text: Text<'_>,
    ) -> Self {
        let widest = |texts: &mut dyn Iterator<Item = &str>| {
            texts
                .map(|content| text.advance(content))
                .fold(0.0, f32::max)
        };
        let pad = text.pad();
        let symbol = symbols
            .map(|symbol| text.symbol_advance(symbol))
            .fold(0.0, f32::max);
        let price = widest(&mut quotes.iter().map(|quote| price_of(*quote)));
        let change = widest(&mut quotes.iter().flatten().map(|quote| quote.change.as_str()));
        let room = width - 2.0 * pad;
        let change =
            (change > 0.0 && symbol + price + change + 2.0 * pad <= room).then_some(change);
        let end = price + pad + change.map_or(0.0, |change| change + pad);
        Self {
            symbol: (room - end).max(0.0),
            price,
            change,
        }
    }
}

fn price_of(quote: Option<&Quote>) -> &str {
    quote.map_or(NONE, |quote| quote.price.as_str())
}

/// The texts measured so far. In a plugin each measure is a call to the host, and a View has
/// 16 ms, so a View measures only what the last one didn't.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    /// Each text's size by its weight token and content, and the View that last used it.
    sizes: BTreeMap<(WeightToken, String), (Size, u64)>,
    /// The text size and the measurer's generation the sizes hold for.
    of: Option<(f32, u64)>,
    view: u64,
}

/// The size of a line of text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    advance: f32,
    ascent: f32,
    height: f32,
}

impl Measured {
    /// Starts a View: forgets every size if the theme or the fonts changed.
    pub(crate) fn begin(&mut self, lengths: &Lengths, measure: &dyn Measure) {
        let of = Some((lengths.length(LengthToken::TextMd), measure.generation()));
        if self.of != of {
            self.sizes.clear();
            self.of = of;
        }
        self.view = self.view.wrapping_add(1);
    }

    /// Ends a View: forgets the sizes it didn't use, such as an old price's.
    pub(crate) fn end(&mut self) {
        let view = self.view;
        self.sizes.retain(|_, (_, used)| *used == view);
    }
}

/// How the columns' text measures: in `font.ui` at `size.text-md`, as the list's symbols.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub(crate) lengths: &'a Lengths,
    pub(crate) measure: &'a dyn Measure,
    pub(crate) measured: &'a RefCell<Measured>,
}

impl Text<'_> {
    fn size(&self, content: &str, weight: WeightToken) -> Size {
        let mut measured = self.measured.borrow_mut();
        let view = measured.view;
        let key = (weight, content.to_owned());
        if let Some((size, used)) = measured.sizes.get_mut(&key) {
            *used = view;
            return *size;
        }
        let metrics = self.measure.measure(&Run {
            content,
            size: self.lengths.length(LengthToken::TextMd),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(weight),
        });
        let size = Size {
            advance: metrics.advance,
            ascent: metrics.ascent,
            height: metrics.height(),
        };
        measured.sizes.insert(key, (size, view));
        size
    }

    /// The symbol of the active row is drawn heavier, so every symbol is measured as that.
    fn symbol_advance(&self, content: &str) -> f32 {
        self.size(content, WeightToken::Selected).advance
    }

    fn advance(&self, content: &str) -> f32 {
        self.size(content, WeightToken::Text).advance
    }

    /// The space at a row's ends, as the list pads its text, and between two columns.
    fn pad(&self) -> f32 {
        self.lengths.length(LengthToken::MediumSpace)
    }

    /// `symbol`, cut short with an ellipsis if it is wider than `width`.
    pub(crate) fn fitted(&self, symbol: &str, width: f32) -> String {
        if self.symbol_advance(symbol) <= width {
            return symbol.to_owned();
        }
        let mut kept = symbol.to_owned();
        while kept.pop().is_some() {
            let cut = format!("{kept}{ELLIPSIS}");
            if self.symbol_advance(&cut) <= width {
                return cut;
            }
        }
        String::new()
    }

    /// `content` ending at `right`, centred in `row`.
    fn ending(&self, content: &str, right: f32, row: Rect, color: ColorToken) -> Command {
        let metrics = self.size(content, WeightToken::Text);
        let top = row.y + (row.height - metrics.height) / 2.0;
        Command::Text {
            origin: Point::new(right - metrics.advance, top + metrics.ascent),
            content: content.to_owned(),
            size: Length::Token(LengthToken::TextMd),
            color: Paint::Token(color),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(WeightToken::Text),
        }
    }
}

/// What a row shows beside its symbol.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown<'q> {
    pub(crate) quote: &'q Quote,
    /// Whether the price stopped coming, so it's muted.
    pub(crate) old: bool,
}

/// Draws the price and change of each row the list in `tree` shows, clipped to the list, and
/// under the changes how far back they look. `shown` gives a row's by the id the list gave its
/// semantic node.
pub(crate) fn draw<'q>(
    tree: &Node,
    columns: Columns,
    text: Text<'_>,
    shown: impl Fn(u64) -> Option<Shown<'q>>,
) -> Vec<Command> {
    let Some(list) = find(tree, Role::List) else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    let end = list.rect.x + list.rect.width - text.pad();
    for row in &list.children {
        let shown = shown(row.id);
        let selected = row.states.selected;
        let mut right = end;
        if let Some(width) = columns.change {
            if let Some(Shown { quote, old }) = shown {
                let color = change_color(quote.trend, selected, old);
                commands.push(text.ending(&quote.change, right, row.rect, color));
            }
            right -= width + text.pad();
        }
        let color = price_color(shown.is_some_and(|shown| !shown.old), selected);
        commands.push(text.ending(
            price_of(shown.map(|shown| shown.quote)),
            right,
            row.rect,
            color,
        ));
    }
    let rows = Command::Clip {
        offset: Point::new(0.0, 0.0),
        rect: list.rect,
        commands,
    };
    let caption = find(tree, Role::Button)
        .filter(|_| columns.change.is_some())
        .map(|button| text.ending(DAY, end, button.rect, ColorToken::TextMuted));
    std::iter::once(rows).chain(caption).collect()
}

/// A price's colour. On the marked row there is one text colour that reads on every theme's
/// fill, so an old price there loses only the colour of its change.
const fn price_color(current: bool, selected: bool) -> ColorToken {
    match (selected, current) {
        (true, _) => ColorToken::SelectedRowText,
        (false, true) => ColorToken::Text,
        (false, false) => ColorToken::TextMuted,
    }
}

const fn change_color(trend: Trend, selected: bool, old: bool) -> ColorToken {
    let trend = if old { Trend::Flat } else { trend };
    match (trend, selected) {
        (Trend::Up, false) => ColorToken::UpText,
        (Trend::Up, true) => ColorToken::SelectedRowUp,
        (Trend::Down, false) => ColorToken::DownText,
        (Trend::Down, true) => ColorToken::SelectedRowDown,
        (Trend::Flat, false) => ColorToken::TextMuted,
        (Trend::Flat, true) => ColorToken::SelectedRowText,
    }
}

/// The first node of `role` in `tree`.
pub(crate) fn find(tree: &Node, role: Role) -> Option<&Node> {
    if tree.role == role {
        return Some(tree);
    }
    tree.children.iter().find_map(|child| find(child, role))
}

#[cfg(test)]
mod tests;
