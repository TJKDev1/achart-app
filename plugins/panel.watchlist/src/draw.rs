//! How the rows look: the symbol at the left, the price and the change in columns at the right.
//!
//! An `achart-ui` list lays the rows out, scrolls them and takes the input, and the panel draws them
//! itself in the rectangles the list's semantic tree gives them. The list's own rows, with the
//! `row-parts` feature too, can't look like the design:
//!
//! - what stands at a row's end is muted or a coloured change, never a price in `color.text`;
//! - the ends of different rows share no columns;
//! - the text is always `size.text-md`, and one too long is cut without an ellipsis;
//! - a row's fill is square and reaches the panel's edges;
//! - the selected row is also where the keyboard is, and here the charted symbol keeps its mark while
//!   the arrow keys go elsewhere.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;

use achart_sdk::draw::semantic::{Node, Role};
use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight, shadow};

use crate::rows::{Row, Trend, row_with};

/// What a symbol too long for its row ends with.
const ELLIPSIS: &str = "\u{2026}";
/// The width of the changes' column in sizes of its text, 58 px for 12 px. A wider change widens it.
const CHANGE_WIDTH: f32 = 58.0 / 12.0;
/// The theme's name for a row's height, which it sets as `"plugin/panel.watchlist/row-height"`.
pub(crate) const ROW_HEIGHT_TOKEN: &str = "row-height";

/// How tall a row is: the theme's own token for it, or a little more than a control.
pub(crate) fn row_height(lengths: &Lengths) -> f32 {
    lengths
        .plugin_length(ROW_HEIGHT_TOKEN)
        .unwrap_or_else(|| {
            lengths.length(LengthToken::ControlHeight)
                + lengths.length(LengthToken::SmallSpace) / 2.0
        })
        .max(1.0)
}

/// The sizes of the texts measured so far. In a plugin each measure is a call to the host, and a
/// View has 16 ms, so a View measures only what the last one didn't.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    /// Each text's size, and the View that last used it.
    sizes: BTreeMap<String, (Size, u64)>,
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
        let of = Some((lengths.length(LengthToken::TextSm), measure.generation()));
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

/// How a row's text measures and draws: in `font.ui` at `size.text-sm`, with digits of one width.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub(crate) lengths: &'a Lengths,
    pub(crate) measure: &'a dyn Measure,
    pub(crate) measured: &'a RefCell<Measured>,
}

impl Text<'_> {
    fn run(&self, content: &str) -> Metrics {
        self.measure.measure(&Run {
            content,
            size: self.lengths.length(LengthToken::TextSm),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(WeightToken::Text),
        })
    }

    fn size(&self, content: &str) -> Size {
        let mut measured = self.measured.borrow_mut();
        let view = measured.view;
        if let Some((size, used)) = measured.sizes.get_mut(content) {
            *used = view;
            return *size;
        }
        let metrics = self.run(content);
        let size = Size {
            advance: metrics.advance,
            ascent: metrics.ascent,
            height: metrics.height(),
        };
        measured.sizes.insert(content.to_owned(), (size, view));
        size
    }

    /// `sizes` times the size of the text.
    fn ems(&self, sizes: f32) -> f32 {
        sizes * self.lengths.length(LengthToken::TextSm)
    }

    fn advance(&self, content: &str) -> f32 {
        self.size(content).advance
    }

    /// The space at a row's ends and between its columns.
    fn gap(&self) -> f32 {
        self.lengths.length(LengthToken::MediumSpace)
    }

    /// `content`, cut short with an ellipsis if it is wider than `width`.
    pub(crate) fn fitted(&self, content: &str, width: f32) -> String {
        if self.advance(content) <= width {
            return content.to_owned();
        }
        let room = width - self.advance(ELLIPSIS);
        if room < 0.0 {
            return String::new();
        }
        let cut = self
            .run(content)
            .boundaries
            .iter()
            .filter(|boundary| boundary.x <= room)
            .map(|boundary| boundary.offset)
            .max()
            .and_then(|offset| content.get(..offset))
            .unwrap_or_default();
        format!("{}{ELLIPSIS}", cut.trim_end())
    }

    /// `content` from `left`, centred in `row`.
    fn at(&self, content: String, left: f32, row: Rect, color: Paint) -> Command {
        let size = self.size(&content);
        let top = row.y + (row.height - size.height) / 2.0;
        Command::Text {
            origin: Point::new(left, top + size.ascent),
            content,
            size: Length::Token(LengthToken::TextSm),
            color,
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(WeightToken::Text),
        }
    }

    /// `content` ending at `right`, centred in `row`.
    fn ending(&self, content: &str, right: f32, row: Rect, color: Paint) -> Command {
        let left = right - self.advance(content);
        self.at(content.to_owned(), left, row, color)
    }
}

/// What every row of a list shows beside its price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Columns {
    /// The width of the changes' column, if the rows show their changes.
    pub(crate) change: Option<f32>,
    /// Whether the symbols leave out their quote currency ([`without_quote`]).
    pub(crate) short_symbols: bool,
}

impl Columns {
    /// The roomiest columns in which every price of `rows` is whole beside its symbol, in rows with
    /// `width` for their text. It's one choice for the whole list, so the columns stay in line.
    ///
    /// The changes' column is as wide as the design's, also while no row has a change, so the prices
    /// stay where they are. Where that doesn't fit, it is only as wide as the widest change. Then the
    /// symbols leave out their quote currency, and at last the changes go.
    pub(crate) fn of(rows: &[Row], width: f32, text: Text<'_>) -> Self {
        let widest = |of: &dyn Fn(&Row) -> f32| rows.iter().map(of).fold(0.0, f32::max);
        let change = widest(&|row| text.advance(&row.change));
        let named = |short: bool| {
            widest(&|row| {
                let price = text.advance(row.price_or_dash());
                text.advance(&shown_symbol(row, short)) + text.gap() + price
            })
        };
        let (whole, short) = (named(false), named(true));
        let least = Some(change).filter(|change| *change > 0.0);
        let wide = Some(change.max(text.ems(CHANGE_WIDTH)));
        let choices = [(wide, false), (least, false), (least, true), (None, false)];
        choices
            .into_iter()
            .find(|&(change, short_symbols)| {
                let taken = change.map_or(0.0, |change| change + text.gap());
                let named = if short_symbols { short } else { whole };
                named + taken <= width
            })
            .map_or(
                Self {
                    change: None,
                    short_symbols: true,
                },
                |(change, short_symbols)| Self {
                    change,
                    short_symbols,
                },
            )
    }
}

/// `symbol` with an ellipsis for its quote currency, as in `BTC/…`. One without a quote
/// currency stays whole.
fn without_quote(symbol: &str) -> Cow<'_, str> {
    match symbol.split_once('/') {
        Some((base, _)) => format!("{base}/{ELLIPSIS}").into(),
        None => symbol.into(),
    }
}

/// The symbol of `row` as the list shows it.
fn shown_symbol(row: &Row, short: bool) -> Cow<'_, str> {
    if short {
        without_quote(&row.symbol)
    } else {
        Cow::Borrowed(&row.symbol)
    }
}

/// The row the keyboard is on and the one under the pointer, by symbol.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pointed<'a> {
    /// The row with the focus ring.
    pub(crate) ringed: Option<&'a str>,
    /// The row that is lit up as under the pointer.
    pub(crate) lit_up: Option<&'a str>,
}

/// Draws those of `rows` that `list`, the list's semantic node, shows, and says whether they have room
/// for their changes.
pub(crate) fn rows(
    list: &Node,
    rows: &[Row],
    pointed: Pointed<'_>,
    text: Text<'_>,
) -> (Command, bool) {
    // The list lies a focus ring's reach inside the panel, and a row's ground a small space.
    let inset = (text.lengths.length(LengthToken::SmallSpace)
        - text.lengths.length(LengthToken::FocusWidth))
    .max(0.0);
    let width = list.rect.width - 2.0 * (inset + text.gap());
    let columns = Columns::of(rows, width, text);
    let mut commands = Vec::new();
    let mut rules = Vec::new();
    let mut ring = None;
    for node in &list.children {
        let Some(row) = row_with(rows, node.id) else {
            continue;
        };
        let ground = Rect {
            x: node.rect.x + inset,
            width: (node.rect.width - 2.0 * inset).max(0.0),
            ..node.rect
        };
        let is = |symbol: Option<&str>| symbol == Some(row.symbol.as_str());
        commands.extend(draw_ground(
            ground,
            row.is_active,
            is(pointed.lit_up),
            text.lengths,
        ));
        commands.extend(draw_texts(row, ground, columns, text));
        if is(pointed.ringed) {
            ring = Some(focus_ring(ground, text.lengths));
        }
        let foot = ground.y + ground.height;
        rules.push([
            Point::new(ground.x, foot),
            Point::new(ground.x + ground.width, foot),
        ]);
    }
    commands.push(Command::Segments {
        stroke: Stroke {
            color: Paint::Token(ColorToken::ListRule),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: Dash::SOLID,
        },
        segments: rules,
    });
    // Over the rules, which would cut its foot.
    commands.extend(ring);
    let drawn = Command::Clip {
        offset: Point::new(0.0, 0.0),
        rect: list.rect,
        commands,
    };
    (drawn, columns.change.is_some())
}

/// The focus ring just inside the edge of `ground`, whose round corners it follows.
fn focus_ring(ground: Rect, lengths: &Lengths) -> Command {
    let width = lengths.length(LengthToken::FocusWidth);
    let radius = lengths.length(LengthToken::MediumRadius);
    let inner = Rect {
        x: ground.x + width,
        y: ground.y + width,
        width: (ground.width - 2.0 * width).max(0.0),
        height: (ground.height - 2.0 * width).max(0.0),
    };
    let outside = shadow::rounded_outline(ground, radius);
    let inside = shadow::rounded_outline(inner, radius - width);
    let edges = outside.iter().zip(&inside);
    let next = edges.clone().cycle().skip(1);
    Command::FillTriangles {
        color: Paint::Token(ColorToken::Focus),
        triangles: edges
            .zip(next)
            .flat_map(|((&a, &b), (&c, &d))| [[a, c, d], [a, d, b]])
            .collect(),
    }
}

/// A row's fill in `ground`: the charted symbol's with its mark, the hover's, or none.
fn draw_ground(ground: Rect, active: bool, hovered: bool, lengths: &Lengths) -> Vec<Command> {
    let color = match (active, hovered) {
        (true, _) => ColorToken::SelectedRow,
        (false, true) => ColorToken::Hover,
        (false, false) => return Vec::new(),
    };
    let outline = shadow::rounded_outline(ground, lengths.length(LengthToken::MediumRadius));
    let centre = middle(ground);
    let mut commands = vec![Command::FillTriangles {
        color: Paint::Token(color),
        triangles: shadow::fan(centre, &outline),
    }];
    let mark = lengths.length(LengthToken::SelectedRowMarkWidth);
    if active && mark > 0.0 {
        commands.push(Command::FillTriangles {
            color: Paint::Token(ColorToken::SelectedRowMark),
            triangles: left_edge(&outline, centre.x, mark),
        });
    }
    commands
}

/// A band `width` wide inside the left edge of `outline`, whose middle is at `middle`. It follows
/// the round corners.
fn left_edge(outline: &[Point], middle: f32, width: f32) -> Vec<[Point; 3]> {
    let next = outline.iter().cycle().skip(1);
    outline
        .iter()
        .zip(next)
        .filter(|(from, to)| from.x <= middle && to.x <= middle)
        .flat_map(|(&from, &to)| {
            let inside = |point: Point| Point::new(point.x + width, point.y);
            [[from, to, inside(to)], [from, inside(to), inside(from)]]
        })
        .collect()
}

/// A row's symbol, price and change in the list's `columns`. A price is whole or not there, since one
/// without its end reads as another price. Where it leaves its symbol no room, the symbol is cut short.
fn draw_texts(row: &Row, ground: Rect, columns: Columns, text: Text<'_>) -> Vec<Command> {
    let mut commands = Vec::new();
    let left = ground.x + text.gap();
    let mut right = ground.x + ground.width - text.gap();
    if let Some(width) = columns.change {
        if !row.change.is_empty() {
            commands.push(text.ending(&row.change, right, ground, change_color(row)));
        }
        right -= width + text.gap();
    }
    let price = row.price_or_dash();
    let price_left = right - text.advance(price);
    let symbol_end = if price_left >= left {
        commands.push(text.ending(price, right, ground, price_color(row)));
        price_left - text.gap()
    } else {
        right
    };
    let ink = if row.is_active {
        ColorToken::SelectedRowText
    } else {
        ColorToken::Text
    };
    let shown = shown_symbol(row, columns.short_symbols);
    let symbol = text.fitted(&shown, symbol_end - left);
    commands.push(text.at(symbol, left, ground, ink.into()));
    commands
}

/// A price's colour, muted while the price is old. On the charted symbol's row the app says which
/// colour is muted there and still reads on the theme's fill.
fn price_color(row: &Row) -> Paint {
    if row.is_active {
        let old = row.old_ink.filter(|_| row.is_old());
        old.map_or(ColorToken::SelectedRowText.into(), Paint::Color)
    } else if row.is_old() || row.price.is_empty() {
        ColorToken::TextMuted.into()
    } else {
        ColorToken::Text.into()
    }
}

/// The colour of a change, which is written as its price is while that is old.
fn change_color(row: &Row) -> Paint {
    if row.is_old() {
        return price_color(row);
    }
    let token = match (row.trend, row.is_active) {
        (Trend::Up, false) => ColorToken::UpText,
        (Trend::Up, true) => ColorToken::SelectedRowUp,
        (Trend::Down, false) => ColorToken::DownText,
        (Trend::Down, true) => ColorToken::SelectedRowDown,
        (Trend::Flat, false) => ColorToken::TextMuted,
        (Trend::Flat, true) => ColorToken::SelectedRowText,
    };
    token.into()
}

/// The first node of `role` in `tree`.
pub(crate) fn find(tree: &Node, role: Role) -> Option<&Node> {
    if tree.role == role {
        return Some(tree);
    }
    tree.children.iter().find_map(|child| find(child, role))
}

pub(crate) fn middle(rect: Rect) -> Point {
    Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

pub(crate) fn within(rect: Rect, point: Point) -> bool {
    (rect.x..rect.x + rect.width).contains(&point.x)
        && (rect.y..rect.y + rect.height).contains(&point.y)
}

#[cfg(test)]
mod tests;
