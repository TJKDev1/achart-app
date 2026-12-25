//! The foot of the charts, where a toast or a notice floats over them: how wide one may be, where it
//! goes, and the line of text in it, which is measured rather than guessed.

use achart_draw::text::{Measure, Metrics, Run};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Theme, WeightToken};
use achart_draw::{Command, Length, Paint, Point, Rect};

/// The widest a toast or a notice gets, as in the design.
const MAX_WIDTH: f32 = 640.0;
/// What stands for the end of a line that is cut.
const ELLIPSIS: char = '\u{2026}';

/// Where a toast or a notice floats: at the lower edge of `area`.
#[derive(Clone, Copy)]
pub(crate) struct Foot<'w> {
    pub(crate) theme: &'w Theme,
    /// The part of the window it stands in, clear of what is under that.
    pub(crate) area: Rect,
    /// What it never covers, such as something on the chart to press.
    pub(crate) avoid: &'w [Rect],
    pub(crate) measure: &'w dyn Measure,
}

impl Foot<'_> {
    /// The widest a panel gets here.
    pub(crate) fn widest(self) -> f32 {
        let margin = self.theme.length(LengthToken::LargeSpace);
        (self.area.width - 2.0 * margin).clamp(0.0, MAX_WIDTH)
    }

    /// Where a panel of `width` goes, its corner on a whole pixel: in the lowest free place, in the
    /// middle or else at the left. Without a free one it goes to the foot, in the middle.
    pub(crate) fn place(self, width: f32) -> Rect {
        let Self { theme, area, .. } = self;
        let height = height(theme);
        let margin = theme.length(LengthToken::LargeSpace);
        let lowest = Rect {
            x: (area.x + (area.width - width) / 2.0).round(),
            y: self.lowest(),
            width,
            height,
        };
        let left = (area.x + margin).round();
        // The places just above each thing to avoid.
        let raised = self.avoid.iter().map(|busy| self.above(*busy).floor());
        let raised = raised.map(|y| y.min(lowest.y)).filter(|&y| y >= area.y);
        let mut tops: Vec<f32> = raised.chain([lowest.y]).collect();
        tops.sort_by(|a, b| b.total_cmp(a));
        let places = tops
            .into_iter()
            .flat_map(|y| [lowest.x, left].map(|x| Rect { x, y, ..lowest }));
        let mut free = places.filter(|place| self.is_free(*place));
        free.next().unwrap_or(lowest)
    }

    /// Where the top of a panel at the foot is.
    fn lowest(self) -> f32 {
        let margin = self.theme.length(LengthToken::LargeSpace);
        (self.area.y + self.area.height - height(self.theme) - margin).round()
    }

    /// The foot of the toast in `row`, counted from the lowest one, which is row 0. The rows are whole
    /// pixels apart, so each is as far from the next.
    pub(crate) fn raised(self, row: u16) -> Self {
        let apart = (height(self.theme) + self.apart()).ceil().max(1.0);
        let area = Rect {
            height: self.area.height - f32::from(row) * apart,
            ..self.area
        };
        Self { area, ..self }
    }

    /// How many rows of toasts fit in the area, and one in an area that is too low for any.
    pub(crate) fn rows(self) -> u16 {
        let mut over = 1..u16::MAX;
        over.find(|&row| self.raised(row).lowest() < self.area.y)
            .unwrap_or(1)
    }

    /// The space a panel keeps to what it avoids: as much as a toast has over its button.
    fn apart(self) -> f32 {
        1.5 * self.theme.length(LengthToken::SmallSpace)
    }

    /// Where a panel just above `busy` has its top.
    fn above(self, busy: Rect) -> f32 {
        busy.y - self.apart() - height(self.theme)
    }

    /// Whether a panel at `place` keeps its space to all it avoids.
    fn is_free(self, place: Rect) -> bool {
        let apart = self.apart();
        !self.avoid.iter().any(|&busy| {
            place.x < busy.x + busy.width + apart
                && place.x + place.width > busy.x - apart
                && place.y < busy.y + busy.height + apart
                && place.y > self.above(busy)
        })
    }

    /// `text` at `size.text-md`, cut to end in an ellipsis if it is wider than `room`.
    pub(crate) fn line(self, text: &str, weight: WeightToken, room: f32) -> Line {
        let size = self.theme.length(LengthToken::TextMd);
        let measured = |text: &str| {
            self.measure.measure(&Run {
                content: text,
                size,
                font: FontToken::Ui.into(),
                weight: weight.into(),
            })
        };
        let whole = measured(text);
        if whole.advance <= room {
            return Line::new(text.to_owned(), weight, size, &whole);
        }
        let left = room - measured(ELLIPSIS.encode_utf8(&mut [0; 4])).advance;
        // Between two characters as a reader sees them, so no accent or joined emoji is split.
        let fitting = whole.boundaries.iter().filter(|caret| caret.x <= left);
        let end = fitting.map(|caret| caret.offset).max().unwrap_or(0);
        let kept = text.get(..end).unwrap_or_default();
        let kept = kept.trim_end_matches(|last: char| last == ELLIPSIS || last.is_whitespace());
        let cut = format!("{kept}{ELLIPSIS}");
        let metrics = measured(&cut);
        Line::new(cut, weight, size, &metrics)
    }
}

/// The height of a toast and of a notice in `theme`: a control with 6 px above and below it, so
/// 40 px as in the design.
pub(crate) fn height(theme: &Theme) -> f32 {
    theme.length(LengthToken::ControlHeight) + 3.0 * theme.length(LengthToken::SmallSpace)
}

/// A measured line of text in the interface's font.
#[derive(Debug)]
pub(crate) struct Line {
    text: String,
    weight: WeightToken,
    size: f32,
    pub(crate) width: f32,
    ascent: f32,
    descent: f32,
}

impl Line {
    fn new(text: String, weight: WeightToken, size: f32, metrics: &Metrics) -> Self {
        Self {
            text,
            weight,
            size,
            width: metrics.advance,
            ascent: metrics.ascent,
            descent: metrics.descent,
        }
    }

    /// The line in `color`, starting at `x`, halfway up `row`.
    pub(crate) fn draw(self, x: f32, row: Rect, color: ColorToken) -> Command {
        let top = row.y + (row.height - self.ascent - self.descent) / 2.0;
        Command::Text {
            origin: Point::new(x, top + self.ascent),
            content: self.text,
            size: Length::Pixels(self.size),
            color: Paint::Token(color),
            font: FontToken::Ui.into(),
            weight: self.weight.into(),
        }
    }
}

#[cfg(test)]
mod tests;
