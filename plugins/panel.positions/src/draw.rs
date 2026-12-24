//! How the tabs and the tables look, in the rectangles `achart-ui` gives them.
//!
//! `achart-ui` lays the tabs, the headings and the rows out, scrolls and sorts, and takes the input.
//! The panel draws them itself, since the library's table can't look like the design: its cells are
//! all at the left and in one colour, and nothing in a cell but text.

use std::cell::RefCell;
use std::collections::BTreeMap;

use achart_sdk::draw::semantic::{Node, Role};
use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight, shadow};
use achart_ui::Key;

use crate::table::{Cell, Head, Ink, Shape, Sorted, Table};

/// What a text too long for its place ends with.
const ELLIPSIS: &str = "\u{2026}";
/// The width of a bar in a cell and its height, in sizes of its text: 44 by 4 px for 12 px.
const BAR_WIDTH: f32 = 44.0 / 12.0;
const BAR_HEIGHT: f32 = 4.0 / 12.0;
/// The space before the first column in times of `space.medium`, 14 px for 8.
const FIRST: f32 = 1.75;
/// The least space between two columns in times of `space.medium`, 16 px for 8.
const BETWEEN: f32 = 2.0;
/// How much wider than its place a text may be, in pixels, for what adding widths up rounds away.
const ROUNDING: f32 = 0.01;
/// The width of the mark that says how a column is sorted, in sizes of its text.
const SORT_MARK: f32 = 0.5;

/// The sizes of the texts measured so far. In a plugin each measure is a call to the host, and a
/// View has 16 ms, so a View measures only what the last one didn't.
#[derive(Debug, Default)]
pub(crate) struct Measured {
    /// Each text's size by its style, and the View that last used it.
    sizes: BTreeMap<(Style, String), (Size, u64)>,
    /// The text sizes and the measurer's generation the sizes hold for.
    of: Option<([f32; 2], u64)>,
    view: u64,
}

/// The two ways the panel writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Style {
    /// The tables, at `size.text-sm`.
    Table,
    /// What the user must see in a table.
    Strong,
    /// A tab, and what stands in place of the rows, at `size.text-md`.
    Tab,
    /// The chosen tab.
    Chosen,
}

impl Style {
    /// How a cell in `ink` is written.
    const fn of(ink: Ink) -> Self {
        match ink {
            Ink::Warning => Self::Strong,
            Ink::Text | Ink::Muted | Ink::Up | Ink::Down => Self::Table,
        }
    }

    const fn size(self) -> LengthToken {
        match self {
            Self::Table | Self::Strong => LengthToken::TextSm,
            Self::Tab | Self::Chosen => LengthToken::TextMd,
        }
    }

    const fn weight(self) -> WeightToken {
        match self {
            Self::Table | Self::Tab => WeightToken::Text,
            Self::Strong => WeightToken::Strong,
            Self::Chosen => WeightToken::Selected,
        }
    }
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
        let sizes = [LengthToken::TextSm, LengthToken::TextMd].map(|token| lengths.length(token));
        let of = Some((sizes, measure.generation()));
        if self.of != of {
            self.sizes.clear();
            self.of = of;
        }
        self.view = self.view.wrapping_add(1);
    }

    /// How many sizes it holds.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.sizes.len()
    }

    /// Ends a View: forgets the sizes it didn't use, such as an old price's.
    pub(crate) fn end(&mut self) {
        let view = self.view;
        self.sizes.retain(|_, (_, used)| *used == view);
    }
}

/// How the panel measures and writes.
#[derive(Clone, Copy)]
pub(crate) struct Pen<'a> {
    pub(crate) lengths: &'a Lengths,
    pub(crate) measure: &'a dyn Measure,
    pub(crate) measured: &'a RefCell<Measured>,
}

impl Pen<'_> {
    fn length(&self, token: LengthToken) -> f32 {
        self.lengths.length(token)
    }

    fn run(&self, content: &str, style: Style) -> Metrics {
        self.measure.measure(&Run {
            content,
            size: self.length(style.size()),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(style.weight()),
        })
    }

    fn size(&self, content: &str, style: Style) -> Size {
        let mut measured = self.measured.borrow_mut();
        let view = measured.view;
        let key = (style, content.to_owned());
        if let Some((size, used)) = measured.sizes.get_mut(&key) {
            *used = view;
            return *size;
        }
        let metrics = self.run(content, style);
        let size = Size {
            advance: metrics.advance,
            ascent: metrics.ascent,
            height: metrics.height(),
        };
        measured.sizes.insert(key, (size, view));
        size
    }

    pub(crate) fn advance(&self, content: &str, style: Style) -> f32 {
        self.size(content, style).advance
    }

    /// `content`, cut short with an ellipsis if it is wider than `width`, or nothing if not even that
    /// fits.
    fn fitted(&self, content: &str, width: f32) -> String {
        if self.advance(content, Style::Table) <= width + ROUNDING {
            return content.to_owned();
        }
        let room = width - self.advance(ELLIPSIS, Style::Table);
        let metrics = self.run(content, Style::Table);
        let fitting = metrics.boundaries.iter().filter(|end| end.x <= room);
        let cut = fitting
            .map(|end| end.offset)
            .max()
            .and_then(|offset| content.get(..offset))
            .unwrap_or_default()
            .trim_end();
        if cut.is_empty() {
            String::new()
        } else {
            format!("{cut}{ELLIPSIS}")
        }
    }

    /// `content` from `left`, centred down `place`.
    fn write(&self, content: &str, left: f32, place: Rect, how: (Style, ColorToken)) -> Command {
        let (style, color) = how;
        let size = self.size(content, style);
        let top = place.y + (place.height - size.height) / 2.0;
        Command::Text {
            origin: Point::new(left, top + size.ascent),
            content: content.to_owned(),
            size: Length::Token(style.size()),
            color: color.into(),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(style.weight()),
        }
    }

    /// The height of a line of the tabs' text.
    pub(crate) fn line(&self) -> f32 {
        self.size("", Style::Tab).height
    }

    /// The space between two columns.
    fn between(&self) -> f32 {
        BETWEEN * self.length(LengthToken::MediumSpace)
    }

    /// The width a cell of `shape` takes, with its bar if it has one and `with_bar`. What follows its
    /// text is apart.
    fn cell(&self, shape: &Shape, with_bar: bool) -> f32 {
        self.bar(shape.has_bar && with_bar) + self.advance(&shape.text, Style::of(shape.ink))
    }

    /// The width a bar takes with the space behind it, if there is one.
    fn bar(&self, has_bar: bool) -> f32 {
        if has_bar {
            self.bar_width() + self.length(LengthToken::SmallSpace)
        } else {
            0.0
        }
    }

    fn bar_width(&self) -> f32 {
        BAR_WIDTH * self.length(LengthToken::TextSm)
    }
}

/// A column on show: which of the table's, and from where to where its texts may stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub(crate) column: usize,
    pub(crate) left: f32,
    pub(crate) width: f32,
    /// Whether its cells have room for their bars.
    pub(crate) has_bars: bool,
}

/// Where the columns of `table` stand in a panel `width` wide: each as wide as its widest text, with
/// the rest between them. Where they don't fit, columns and bars go in their turn, for every row
/// alike, since a number without its end reads as another one. Where not even the last one fits,
/// there is none.
pub(crate) fn places(table: &Table, width: f32, pen: Pen<'_>) -> Vec<Place> {
    let medium = pen.length(LengthToken::MediumSpace);
    let first = FIRST * medium;
    let room = width - first - medium;
    let heads = table.columns.iter().map(|column| column.head);
    let turns = heads.flat_map(|head| [head.goes, head.bars_go]).flatten();
    // How many turns have gone: none, or up to and with each.
    let steps = turns.max().map_or(0, |last| last.saturating_add(1));
    let mut shown = Vec::new();
    let mut spare = 0.0;
    for gone in 0..=steps {
        shown = least_places(table, gone, pen);
        let gaps = shown.iter().skip(1).map(|_| pen.between()).sum::<f32>();
        spare = room - gaps - shown.iter().map(|place| place.width).sum::<f32>();
        if spare >= 0.0 {
            break;
        }
    }
    if spare < 0.0 {
        return Vec::new();
    }
    spread(&mut shown, table, spare, pen);
    let mut left = first;
    for place in &mut shown {
        place.left = left;
        left += place.width + pen.between();
    }
    shown
}

/// The columns left after `gone` turns, each as wide as its widest text.
fn least_places(table: &Table, gone: u8, pen: Pen<'_>) -> Vec<Place> {
    let stays = |turn: Option<u8>| turn.is_none_or(|turn| turn >= gone);
    let columns = table.columns.iter().enumerate();
    columns
        .filter(|(_, column)| stays(column.head.goes))
        .map(|(index, column)| {
            let has_bars = stays(column.head.bars_go);
            let widths = column.shapes.iter().map(|shape| pen.cell(shape, has_bars));
            let title = if column.head.shows_title {
                pen.advance(column.head.title, Style::Table)
            } else {
                0.0
            };
            Place {
                column: index,
                left: 0.0,
                width: widths.fold(title, f32::max),
                has_bars,
            }
        })
        .collect()
}

/// Shares out the `spare` width: first to the last column, for what follows its texts, and the rest
/// between the columns alike. A column at the right gets its share before its text, and one at the
/// left after it.
fn spread(places: &mut [Place], table: &Table, spare: f32, pen: Pen<'_>) {
    let mut spare = spare;
    if let Some(last) = places.last_mut()
        && let Some(column) = table.columns.get(last.column)
    {
        let mut more = 0.0_f32;
        for shape in &column.shapes {
            let follows = pen.advance(&shape.follows, Style::Table);
            more = more.max(pen.cell(shape, last.has_bars) + follows - last.width);
            if more >= spare {
                more = spare;
                break;
            }
        }
        last.width += more;
        spare -= more;
    }
    let count: f32 = places.iter().map(|_| 1.0).sum();
    for place in places {
        place.width += spare / count;
    }
}

/// What a table's drawing needs besides its rows.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub(crate) places: &'a [Place],
    pub(crate) sorted: Option<Sorted>,
    /// The keyboard's row, which has the focus ring while the table has the focus.
    pub(crate) marked: Option<Key>,
    /// The row or the heading under the pointer.
    pub(crate) lit: Option<Key>,
    /// The panel's height.
    pub(crate) height: f32,
}

/// Draws `table` in the rectangles of `node`, its semantic node.
pub(crate) fn table(node: &Node, table: &Table, around: Around<'_>, pen: Pen<'_>) -> Vec<Command> {
    let has_focus = node.states.focused;
    let mut nodes = node.children.iter();
    let Some(heading) = nodes.next() else {
        return Vec::new();
    };
    let mut commands = headings(heading, table, around, pen);
    let top = heading.rect.y + heading.rect.height;
    // A row that has only half its room at the panel's foot shows that half.
    let below = Rect {
        y: top,
        height: (around.height - top).max(0.0),
        ..node.rect
    };
    let mut body = Vec::new();
    let mut rules = Vec::new();
    // The ring is around the rows when the keyboard's is scrolled away.
    let mut ringed = below;
    for node in nodes {
        let Some(line) = table.lines.iter().find(|line| line.key.0 == node.id) else {
            continue;
        };
        let ground = node.rect;
        rules.push([
            Point::new(ground.x, ground.y),
            Point::new(ground.x + ground.width, ground.y),
        ]);
        let is_lit = around.lit == Some(line.key);
        if is_lit {
            body.push(fill(ground, ColorToken::Hover));
        }
        for place in around.places {
            let cell = line.cells.get(place.column);
            if let Some((cell, column)) = cell.zip(table.columns.get(place.column)) {
                body.extend(draw_cell(cell, column.head, (*place, ground, is_lit), pen));
            }
        }
        let middle = ground.y + ground.height / 2.0;
        if around.marked == Some(line.key) && middle > top && middle < around.height {
            ringed = ground;
        }
    }
    body.push(Command::Segments {
        stroke: Stroke {
            color: ColorToken::Divider.into(),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: Dash::SOLID,
        },
        segments: rules,
    });
    if has_focus {
        body.push(focus_ring(ringed, pen.lengths));
    }
    commands.push(Command::Clip {
        offset: Point::new(0.0, 0.0),
        rect: below,
        commands: body,
    });
    commands
}

/// The columns' titles in the rectangles of `heading`, with the mark of the one the rows are sorted by.
fn headings(heading: &Node, table: &Table, around: Around<'_>, pen: Pen<'_>) -> Vec<Command> {
    let mut commands = Vec::new();
    // As in the design, the titles stand a line's width above the middle.
    let raised = Rect {
        y: heading.rect.y - pen.length(LengthToken::ThinLineWidth),
        ..heading.rect
    };
    for (place, node) in around.places.iter().zip(&heading.children) {
        let Some(head) = table.columns.get(place.column).map(|column| column.head) else {
            continue;
        };
        let width = if head.shows_title {
            pen.advance(head.title, Style::Table)
        } else {
            0.0
        };
        let left = if head.is_right {
            place.left + place.width - width
        } else {
            place.left
        };
        let is_lit = around.lit == Some(Key(node.id)) || node.states.focused;
        let sorted = around.sorted.filter(|sorted| sorted.column == place.column);
        let color = if is_lit || sorted.is_some() {
            ColorToken::Text
        } else {
            ColorToken::TextMuted
        };
        if head.shows_title {
            commands.push(pen.write(head.title, left, raised, (Style::Table, color)));
        }
        if let Some(sorted) = sorted {
            // It stands in the space beside the column, so sorting moves nothing.
            let side = SORT_MARK * pen.length(LengthToken::TextSm);
            let gap = pen.length(LengthToken::SmallSpace);
            let x = if head.is_right {
                left - gap - side
            } else {
                left + width + gap
            };
            commands.push(sort_mark(x, side, raised, sorted.descends));
        }
        if node.states.focused {
            commands.push(focus_ring(node.rect, pen.lengths));
        }
    }
    commands
}

/// An arrowhead `side` wide at `x`, centred down `place`.
fn sort_mark(x: f32, side: f32, place: Rect, points_down: bool) -> Command {
    let middle = place.y + place.height / 2.0;
    let (tip, base) = if points_down {
        (middle + side / 3.0, middle - side / 3.0)
    } else {
        (middle - side / 3.0, middle + side / 3.0)
    };
    Command::FillTriangles {
        color: ColorToken::Text.into(),
        triangles: vec![[
            Point::new(x, base),
            Point::new(x + side, base),
            Point::new(x + side / 2.0, tip),
        ]],
    }
}

/// A cell in its column's place in the row `ground`, which may be lit.
fn draw_cell(cell: &Cell, head: Head, at: (Place, Rect, bool), pen: Pen<'_>) -> Vec<Command> {
    let (place, ground, is_lit) = at;
    let ink = match cell.ink {
        Ink::Text => ColorToken::Text,
        Ink::Muted => ColorToken::TextMuted,
        Ink::Up => ColorToken::UpText,
        Ink::Down => ColorToken::DownText,
        Ink::Warning => ColorToken::Warning,
    };
    let share = cell.bar.filter(|_| place.has_bars);
    let style = Style::of(cell.ink);
    let muted = (Style::Table, ColorToken::TextMuted);
    let own = pen.advance(&cell.text, style);
    let before = pen.bar(share.is_some()) + own;
    let room = place.width - before;
    let whole = cell.follows();
    let follows = if pen.advance(&whole, Style::Table) <= room + ROUNDING {
        whole
    } else {
        pen.fitted(&cell.follows_in_short(), room)
    };
    let width = before + pen.advance(&follows, Style::Table);
    let mut left = if head.is_right {
        place.left + place.width - width
    } else {
        place.left
    };
    let mut commands = Vec::new();
    if let Some(share) = share {
        // On a lit row a divider's colour hardly shows.
        let empty = if is_lit {
            ColorToken::Border
        } else {
            ColorToken::Divider
        };
        let [whole, filled] = bar(left, share, ground, pen);
        commands.extend([fill(whole, empty), fill(filled, ColorToken::Text)]);
    }
    left += pen.bar(share.is_some());
    commands.push(pen.write(&cell.text, left, ground, (style, ink)));
    if !follows.is_empty() {
        commands.push(pen.write(&follows, left + own, ground, muted));
    }
    commands
}

/// A bar at `left`, and the `share` of it that is filled.
fn bar(left: f32, share: f32, ground: Rect, pen: Pen<'_>) -> [Rect; 2] {
    let height = BAR_HEIGHT * pen.length(LengthToken::TextSm);
    let whole = Rect {
        x: left,
        y: ground.y + (ground.height - height) / 2.0,
        width: pen.bar_width(),
        height,
    };
    let filled = Rect {
        width: whole.width * share.clamp(0.0, 1.0),
        ..whole
    };
    [whole, filled]
}

/// One tab: its name, how many rows it has, and whether it is the chosen one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TabLabel<'a> {
    pub(crate) name: &'a str,
    pub(crate) count: Option<usize>,
    pub(crate) is_chosen: bool,
    /// Whether it has the focus ring.
    pub(crate) is_ringed: bool,
}

/// The tab `label` in `rect`, which takes half of the space beside and above it.
pub(crate) fn tab(rect: Rect, label: TabLabel<'_>, is_lit: bool, pen: Pen<'_>) -> Vec<Command> {
    let small = pen.length(LengthToken::SmallSpace);
    let gap = small / 2.0;
    let place = Rect {
        x: rect.x + gap / 2.0,
        y: rect.y + small,
        width: (rect.width - gap).max(0.0),
        height: (rect.height - 2.0 * small).max(0.0),
    };
    let mut commands = Vec::new();
    if label.is_chosen {
        commands.extend(chosen_ground(place, pen.lengths));
    } else if is_lit {
        commands.push(fill_round(place, ColorToken::Hover, pen.lengths));
    }
    let (style, ink) = if label.is_chosen {
        (Style::Chosen, ColorToken::SelectedOptionText)
    } else if is_lit {
        (Style::Tab, ColorToken::Text)
    } else {
        (Style::Tab, ColorToken::TextMuted)
    };
    let count = label.count.map(|count| count.to_string());
    let name = pen.advance(label.name, style);
    let space = 1.5 * pen.length(LengthToken::SmallSpace);
    let counted = count
        .as_deref()
        .map_or(0.0, |count| space + pen.advance(count, Style::Tab));
    let left = place.x + (place.width - name - counted) / 2.0;
    commands.push(pen.write(label.name, left, place, (style, ink)));
    if let Some(count) = count {
        let muted = (Style::Tab, ColorToken::TextMuted);
        commands.push(pen.write(&count, left + name + space, place, muted));
    }
    if label.is_ringed {
        commands.push(focus_ring(place, pen.lengths));
    }
    commands
}

/// What the theme puts under the chosen tab: a line along its foot, or else a fill with an outline.
fn chosen_ground(place: Rect, lengths: &Lengths) -> Vec<Command> {
    let line = lengths.length(LengthToken::SelectedOptionUnderlineWidth);
    if line > 0.0 {
        let foot = Rect {
            y: place.y + place.height - line,
            height: line,
            ..place
        };
        return vec![fill(foot, ColorToken::SelectedOptionUnderline)];
    }
    let edge = lengths.length(LengthToken::ThinLineWidth);
    let radius = lengths.length(LengthToken::SmallRadius);
    vec![
        fill_round(place, ColorToken::SelectedOption, lengths),
        frame(place, (edge, radius), ColorToken::SelectedOptionEdge),
    ]
}

/// `text` in the middle of `place`, muted, in place of rows.
pub(crate) fn note(text: &str, place: Rect, pen: Pen<'_>) -> Command {
    let left = place.x + (place.width - pen.advance(text, Style::Tab)) / 2.0;
    pen.write(text, left, place, (Style::Tab, ColorToken::TextMuted))
}

fn fill(rect: Rect, color: ColorToken) -> Command {
    Command::FillRects {
        color: color.into(),
        rects: vec![rect],
    }
}

/// `place` filled, with the round corners of a control.
fn fill_round(place: Rect, color: ColorToken, lengths: &Lengths) -> Command {
    let outline = shadow::rounded_outline(place, lengths.length(LengthToken::SmallRadius));
    let corner = Point::new(place.x, place.y);
    // The outline has no dent, so the triangles can start from any point of it.
    let start = outline.first().copied().unwrap_or(corner);
    Command::FillTriangles {
        color: color.into(),
        triangles: shadow::fan(start, &outline),
    }
}

/// The focus ring just inside the edge of `place`.
fn focus_ring(place: Rect, lengths: &Lengths) -> Command {
    let width = lengths.length(LengthToken::FocusWidth);
    let radius = lengths.length(LengthToken::SmallRadius);
    frame(place, (width, radius), ColorToken::Focus)
}

/// A line inside the edge of `place`, as thick and with corners as round as `(width, radius)` says.
fn frame(place: Rect, (width, radius): (f32, f32), color: ColorToken) -> Command {
    let inner = Rect {
        x: place.x + width,
        y: place.y + width,
        width: (place.width - 2.0 * width).max(0.0),
        height: (place.height - 2.0 * width).max(0.0),
    };
    let outside = shadow::rounded_outline(place, radius);
    let inside = shadow::rounded_outline(inner, (radius - width).max(0.0));
    let edges = outside.iter().zip(&inside);
    let next = edges.clone().cycle().skip(1);
    Command::FillTriangles {
        color: Paint::Token(color),
        triangles: edges
            .zip(next)
            .flat_map(|((&a, &b), (&c, &d))| [[a, c, d], [a, d, b]])
            .collect(),
    }
}

/// Moves `node` and all in it by `by` pixels right and down.
pub(crate) fn shift(node: &mut Node, by: f32) {
    node.rect.x += by;
    node.rect.y += by;
    for child in &mut node.children {
        shift(child, by);
    }
}

/// The first node of `role` in `tree`.
pub(crate) fn find(tree: &Node, role: Role) -> Option<&Node> {
    if tree.role == role {
        return Some(tree);
    }
    tree.children.iter().find_map(|child| find(child, role))
}

/// The id of the node of `role` in `tree` whose rectangle has `point` in it.
pub(crate) fn at(tree: &Node, role: Role, point: Point) -> Option<u64> {
    let rect = tree.rect;
    let is_in = (rect.x..rect.x + rect.width).contains(&point.x)
        && (rect.y..rect.y + rect.height).contains(&point.y);
    if tree.role == role && is_in {
        return Some(tree.id);
    }
    tree.children
        .iter()
        .find_map(|child| at(child, role, point))
}
