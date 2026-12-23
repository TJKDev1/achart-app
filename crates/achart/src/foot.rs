//! The foot of a window, where a toast or a notice floats over the chart: how wide one may be,
//! where it goes, and the line of text in it, which is measured rather than guessed.

use achart_draw::text::{Measure, Metrics, Run};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Theme, WeightToken};
use achart_draw::{Command, Length, Paint, Point, Rect};

use crate::picker::draw::Surface;

/// The widest a toast or a notice gets, as in the design.
const MAX_WIDTH: f32 = 640.0;
/// What stands for the end of a line that is cut.
const ELLIPSIS: char = '\u{2026}';

/// The foot of a window.
#[derive(Clone, Copy)]
pub(crate) struct Foot<'w> {
    pub(crate) surface: Surface<'w>,
    /// How far above the window's own foot it is, to clear what is drawn there.
    pub(crate) above: f32,
    pub(crate) measure: &'w dyn Measure,
}

impl Foot<'_> {
    /// The widest a panel gets here.
    pub(crate) fn widest(self) -> f32 {
        let margin = self.surface.theme.length(LengthToken::LargeSpace);
        // Window sizes are far below where `f32` loses whole pixels.
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let window = self.surface.size.width as f32;
        (window - 2.0 * margin).clamp(0.0, MAX_WIDTH)
    }

    /// Where a panel of `width` goes: in the middle, its corner on a whole pixel.
    pub(crate) fn place(self, width: f32) -> Rect {
        let Surface { theme, size } = self.surface;
        let height = height(theme);
        let margin = theme.length(LengthToken::LargeSpace);
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (window_width, window_height) = (size.width as f32, size.height as f32);
        Rect {
            x: ((window_width - width) / 2.0).round(),
            y: (window_height - height - margin - self.above).round(),
            width,
            height,
        }
    }

    /// `text` at `size.text-md`, cut to end in an ellipsis if it is wider than `room`.
    pub(crate) fn line(self, text: &str, weight: WeightToken, room: f32) -> Line {
        let size = self.surface.theme.length(LengthToken::TextMd);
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
