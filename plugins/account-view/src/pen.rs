//! How the trading panels measure and draw what the widget library can't: a text at a place of their
//! own, in any of the theme's sizes, and the fills and rings of a control.

use std::cell::RefCell;
use std::collections::BTreeMap;

use achart_sdk::draw::text::{Measure, Metrics, Run};
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Font, Length, Paint, Point, Rect, Weight, shadow};

/// What a text too long for its place ends with.
const ELLIPSIS: &str = "\u{2026}";
/// How much wider than its place a text may be, in pixels, for what adding widths up rounds away.
const ROUNDING: f32 = 0.01;
/// The sizes a panel writes in.
const SIZES: [LengthToken; 3] = [
    LengthToken::TextXs,
    LengthToken::TextSm,
    LengthToken::TextMd,
];

/// One way to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Style {
    /// One of the theme's sizes of text.
    pub size: LengthToken,
    /// One of its weights.
    pub weight: WeightToken,
}

/// The size of a line of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// How wide it is.
    pub advance: f32,
    /// How far its top is above the letters' foot.
    pub ascent: f32,
    /// How high it is.
    pub height: f32,
}

/// The sizes of the texts measured so far. In a plugin each measure is a call to the host, and a
/// View has 16 ms, so a View measures only what the last one didn't.
#[derive(Debug, Default)]
pub struct Measured {
    /// Each text's size by its style, and the View that last used it.
    sizes: BTreeMap<(Style, String), (Size, u64)>,
    /// The text sizes and the measurer's generation the sizes hold for.
    of: Option<([f32; SIZES.len()], u64)>,
    view: u64,
}

impl Measured {
    /// Starts a View: forgets every size if the theme or the fonts changed.
    pub fn begin(&mut self, lengths: &Lengths, measure: &dyn Measure) {
        let of = Some((
            SIZES.map(|token| lengths.length(token)),
            measure.generation(),
        ));
        if self.of != of {
            self.sizes.clear();
            self.of = of;
        }
        self.view = self.view.wrapping_add(1);
    }

    /// Ends a View: forgets the sizes it didn't use, such as an old price's.
    pub fn end(&mut self) {
        let view = self.view;
        self.sizes.retain(|_, (_, used)| *used == view);
    }

    /// How many sizes it holds.
    #[must_use]
    pub fn count(&self) -> usize {
        self.sizes.len()
    }
}

/// How a panel measures and writes.
#[derive(Clone, Copy)]
pub struct Pen<'a> {
    /// The theme's lengths.
    pub lengths: &'a Lengths,
    /// What measures a text.
    pub measure: &'a dyn Measure,
    /// The sizes it measured before.
    pub measured: &'a RefCell<Measured>,
}

impl std::fmt::Debug for Pen<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pen").finish_non_exhaustive()
    }
}

impl Pen<'_> {
    /// The theme's length `token`.
    #[must_use]
    pub fn length(&self, token: LengthToken) -> f32 {
        self.lengths.length(token)
    }

    /// `content` in `style` as the host measures it, with where each letter ends.
    fn run(&self, content: &str, style: Style) -> Metrics {
        self.measure.measure(&Run {
            content,
            size: self.length(style.size),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(style.weight),
        })
    }

    /// The size of `content` in `style`.
    #[must_use]
    pub fn size(&self, content: &str, style: Style) -> Size {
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

    /// How wide `content` is in `style`.
    #[must_use]
    pub fn advance(&self, content: &str, style: Style) -> f32 {
        self.size(content, style).advance
    }

    /// Whether `content` fits in `width`.
    #[must_use]
    pub fn fits(&self, content: &str, style: Style, width: f32) -> bool {
        self.advance(content, style) <= width + ROUNDING
    }

    /// `content`, cut short with an ellipsis if it is wider than `width`, or nothing if not even that
    /// fits. Never for a number, which without its end reads as another one.
    #[must_use]
    pub fn fitted(&self, content: &str, style: Style, width: f32) -> String {
        if self.fits(content, style, width) {
            return content.to_owned();
        }
        let room = width - self.advance(ELLIPSIS, style);
        let metrics = self.run(content, style);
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
    #[must_use]
    pub fn write(
        &self,
        content: &str,
        left: f32,
        place: Rect,
        ink: (Style, ColorToken),
    ) -> Command {
        Self::write_measured((content, self.size(content, ink.0)), left, place, ink)
    }

    /// The same for a text of which the size is known.
    #[must_use]
    pub fn write_measured(
        (content, size): (&str, Size),
        left: f32,
        place: Rect,
        (style, color): (Style, ColorToken),
    ) -> Command {
        let top = place.y + (place.height - size.height) / 2.0;
        Command::Text {
            origin: Point::new(left, top + size.ascent),
            content: content.to_owned(),
            size: Length::Token(style.size),
            color: color.into(),
            font: Font::Token(FontToken::Ui),
            weight: Weight::Token(style.weight),
        }
    }

    /// `content` in the middle of `place`.
    #[must_use]
    pub fn write_centred(
        &self,
        content: &str,
        place: Rect,
        (style, color): (Style, ColorToken),
    ) -> Command {
        let left = place.x + (place.width - self.advance(content, style)) / 2.0;
        self.write(content, left, place, (style, color))
    }

    /// `content` up to the right edge of `place`.
    #[must_use]
    pub fn write_right(
        &self,
        content: &str,
        place: Rect,
        (style, color): (Style, ColorToken),
    ) -> Command {
        let left = place.x + place.width - self.advance(content, style);
        self.write(content, left, place, (style, color))
    }
}

/// `rect` filled.
#[must_use]
pub fn fill(rect: Rect, color: ColorToken) -> Command {
    Command::FillRects {
        color: color.into(),
        rects: vec![rect],
    }
}

/// `place` filled, with the round corners of a control.
#[must_use]
pub fn fill_round(place: Rect, color: ColorToken, lengths: &Lengths) -> Command {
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
#[must_use]
pub fn focus_ring(place: Rect, lengths: &Lengths) -> Command {
    let width = lengths.length(LengthToken::FocusWidth);
    let radius = lengths.length(LengthToken::SmallRadius);
    frame(place, (width, radius), ColorToken::Focus)
}

/// A thin line inside the edge of `place`, with the round corners of a control.
#[must_use]
pub fn outline(place: Rect, color: ColorToken, lengths: &Lengths) -> Command {
    let width = lengths.length(LengthToken::ThinLineWidth);
    let radius = lengths.length(LengthToken::SmallRadius);
    frame(place, (width, radius), color)
}

/// A line inside the edge of `place`, as thick and with corners as round as `(width, radius)` says.
fn frame(place: Rect, (width, radius): (f32, f32), color: ColorToken) -> Command {
    let outside = shadow::rounded_outline(place, radius);
    let inside = shadow::rounded_outline(inset(place, width), (radius - width).max(0.0));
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

/// The lowest `height` of `place`, as for a line along its foot.
#[must_use]
pub fn foot(place: Rect, height: f32) -> Rect {
    Rect {
        y: place.y + place.height - height,
        height,
        ..place
    }
}

/// `place` with each edge moved in by `by`, or out if it is below 0.
#[must_use]
pub fn inset(place: Rect, by: f32) -> Rect {
    Rect {
        x: place.x + by,
        y: place.y + by,
        width: (place.width - 2.0 * by).max(0.0),
        height: (place.height - 2.0 * by).max(0.0),
    }
}

/// What the theme puts under a chosen option in `place`: a line along its foot, or else a fill with an
/// outline.
#[must_use]
pub fn chosen_ground(place: Rect, lengths: &Lengths) -> Vec<Command> {
    let line = lengths.length(LengthToken::SelectedOptionUnderlineWidth);
    if line > 0.0 {
        return vec![fill(foot(place, line), ColorToken::SelectedOptionUnderline)];
    }
    vec![
        fill_round(place, ColorToken::SelectedOption, lengths),
        outline(place, ColorToken::SelectedOptionEdge, lengths),
    ]
}
