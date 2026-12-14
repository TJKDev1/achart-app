//! How the source picker looks: a popover near the top of the window, with a tab for each
//! source, the search field, the entries and a status line, in the theme's tokens (DESIGN-SYSTEM
//! §3, §4).
//!
//! It reads only a [`View`], so it can move to an `achart-ui` panel once panels exist (engine
//! #300, #303).

use achart_desktop::PhysicalSize;
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Theme, WeightToken};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke};

use super::{Aside, Row, Shown, Tab, View};

/// The widest the picker gets, in pixels.
const MAX_WIDTH: f32 = 560.0;
/// The most entries the picker shows at once.
const MAX_ROWS: usize = 12;
/// The height of a line of text, as a multiple of its font size.
const LINE_HEIGHT: f32 = 1.5;
/// How wide a character is on average, as a share of the font size, as the engine's trust
/// screens estimate it: the draw list can't measure text.
pub(crate) const CHAR_WIDTH: f32 = 0.6;
/// The text that stands for what a cut line leaves out.
const ELLIPSIS: char = '\u{2026}';
/// The label of the status line's control that opens the review of a source's grants.
const REVIEW: &str = "Review";
/// What the status line says in place of [`REVIEW`] once the user changed the source's grants.
const RESTART: &str = "Restart to apply";

/// The picker as drawn: its commands, and what a click can hit.
#[derive(Debug, Default)]
pub(crate) struct Drawn {
    pub(crate) commands: Vec<Command>,
    /// Each area a click can hit, the topmost last.
    pub(crate) hits: Vec<(Rect, Hit)>,
}

/// What a click hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// Anywhere on the picker that isn't a control.
    Panel,
    /// The tab of a source, by its index.
    Source(usize),
    /// An entry, by its index in the list.
    Row(usize),
    /// The status line's Review control, which opens the review of the source's grants.
    Review,
}

impl Drawn {
    /// What a click at `point` hits, or `None` outside the picker.
    pub(crate) fn hit(&self, point: Point) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(rect, _)| contains(*rect, point))
            .map(|&(_, hit)| hit)
    }
}

/// The height of an entry's row.
pub(crate) fn row_height(theme: &Theme) -> f32 {
    line_height(theme) + theme.length(LengthToken::MediumSpace)
}

/// How many entries the picker shows in a window of `size`: [`MAX_ROWS`], or fewer if the
/// window is short.
pub(crate) fn rows_that_fit(theme: &Theme, size: PhysicalSize<u32>) -> usize {
    let frame = Frame::new(theme, size);
    let room = frame.bottom_limit - frame.rows_top(theme) - footer(theme);
    let fit = (room / row_height(theme)).floor();
    if fit <= 0.0 {
        return 0;
    }
    // A count of rows, far below where `f32` loses whole numbers.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive whole count of rows"
    )]
    let fit = fit as usize;
    fit.min(MAX_ROWS)
}

/// The first row to show so that `highlight` is among the `fit` rows shown, moving the list as
/// little as it can from `top`.
pub(crate) fn top_for(top: usize, highlight: usize, fit: usize) -> usize {
    if fit == 0 {
        return top;
    }
    top.min(highlight).max((highlight + 1).saturating_sub(fit))
}

/// A window the picker draws in: the theme it draws with and its size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface<'t> {
    pub(crate) theme: &'t Theme,
    pub(crate) size: PhysicalSize<u32>,
}

/// The picker of `view` on `surface`.
pub(crate) fn draw(view: &View<'_>, surface: Surface<'_>) -> Drawn {
    let theme = surface.theme;
    let frame = Frame::new(theme, surface.size);
    let fit = rows_that_fit(theme, surface.size);
    let rows_top = frame.rows_top(theme);
    let rows_bottom = rows_top + row_height(theme) * as_f32(fit);
    let panel = Rect {
        x: frame.left,
        y: frame.top,
        width: frame.width,
        height: rows_bottom - frame.top + footer(theme),
    };
    let mut painter = Painter::new(theme, panel);
    painter.tabs(view.tabs, view.pinned, view.source);
    painter.search_field(view.query);
    let top = top_for(view.top, view.highlight, fit);
    for (offset, (index, row)) in view.rows.iter().enumerate().skip(top).take(fit).enumerate() {
        let y = rows_top + row_height(theme) * as_f32(offset);
        if offset > 0 {
            painter.list_rule(y);
        }
        painter.entry_row(index, row, index == view.highlight, y);
    }
    if let Some(status) = &view.status {
        painter.status(status, rows_bottom, view.aside);
    }
    painter.drawn
}

/// Draws the parts of the picker into its panel.
struct Painter<'t> {
    theme: &'t Theme,
    panel: Rect,
    /// The gap between controls, and the panel's padding.
    space: f32,
    padding: f32,
    drawn: Drawn,
}

impl<'t> Painter<'t> {
    /// A painter that has drawn `panel`, the picker's background.
    fn new(theme: &'t Theme, panel: Rect) -> Self {
        Self {
            theme,
            panel,
            space: theme.length(LengthToken::MediumSpace),
            padding: theme.length(LengthToken::LargeSpace),
            drawn: Drawn {
                commands: vec![
                    fill(panel, ColorToken::Surface2),
                    outline(panel, ColorToken::Border, LengthToken::ThinLineWidth),
                ],
                hits: vec![(panel, Hit::Panel)],
            },
        }
    }

    /// The left edge and the width of the panel inside its padding.
    fn inner(&self) -> (f32, f32) {
        (
            self.panel.x + self.padding,
            (self.panel.width - 2.0 * self.padding).max(0.0),
        )
    }

    fn push(&mut self, command: Command) {
        self.drawn.commands.push(command);
    }

    /// A tab for each of `tabs`, as a segmented control on its track, `selected` chosen, and
    /// the first `pinned` marked as pinned ([`pin_mark`](Self::pin_mark)). When they don't all fit
    /// the panel's width, the strip starts as far left as it can while `selected` still shows,
    /// and the tabs past its end are left out.
    fn tabs(&mut self, tabs: &[Tab], pinned: usize, selected: usize) {
        let (left, width) = self.inner();
        let top = self.panel.y + self.padding;
        let height = line_height(self.theme) + self.space;
        let widths: Vec<f32> = tabs
            .iter()
            .map(|tab| text_width(&tab.plugin, self.theme) + 2.0 * self.space)
            .collect();
        let mut x = left;
        let mut shown = Vec::new();
        let first = first_tab(&widths, selected, width);
        for ((index, tab), &tab_width) in tabs.iter().enumerate().zip(&widths).skip(first) {
            if x + tab_width > left + width {
                break;
            }
            let rect = Rect {
                x,
                y: top,
                width: tab_width,
                height,
            };
            shown.push((index, tab.plugin.as_str(), rect));
            x += tab_width;
        }
        if let Some(&(_, _, first)) = shown.first() {
            let track = Rect {
                width: x - first.x,
                ..first
            };
            self.push(fill(track, ColorToken::Track));
        }
        for (index, source, rect) in shown {
            let (color, weight) = if index == selected {
                self.push(fill(rect, ColorToken::SelectedOption));
                self.push(outline(
                    rect,
                    ColorToken::SelectedOptionEdge,
                    LengthToken::ThinLineWidth,
                ));
                (ColorToken::SelectedOptionText, WeightToken::Selected)
            } else {
                (ColorToken::TextMuted, WeightToken::Text)
            };
            let origin = Point::new(rect.x + self.space, rect.y + self.space / 2.0);
            self.push(text(origin, source.to_owned(), self.theme, color, weight));
            if index < pinned {
                self.pin_mark(rect);
            }
            self.drawn.hits.push((rect, Hit::Source(index)));
        }
    }

    /// The mark of a pinned tab: a small square in the accent colour, inset in the top right
    /// corner of the tab at `rect`.
    fn pin_mark(&mut self, rect: Rect) {
        let side = self.theme.length(LengthToken::SmallSpace);
        let inset = self.theme.length(LengthToken::ThinLineWidth) * 2.0;
        let mark = Rect {
            x: rect.x + rect.width - side - inset,
            y: rect.y + inset,
            width: side,
            height: side,
        };
        self.push(fill(mark, ColorToken::Accent));
    }

    /// The search field under the tabs, with what the user typed and a caret after it, or a
    /// placeholder.
    fn search_field(&mut self, query: &str) {
        let (left, width) = self.inner();
        let line = line_height(self.theme);
        let field = Rect {
            x: left,
            y: self.panel.y + self.padding + line + 2.0 * self.space,
            width,
            height: line + self.space,
        };
        self.push(fill(field, ColorToken::Surface3));
        // The field always has the keyboard, so it always has the focus ring.
        self.push(outline(field, ColorToken::Focus, LengthToken::FocusWidth));
        let origin = Point::new(field.x + self.space, field.y + self.space / 2.0);
        let typed = cut_start(query, field.width - 2.0 * self.space, self.theme);
        let typed_width = text_width(&typed, self.theme);
        let (shown, color) = if query.is_empty() {
            ("Search".to_owned(), ColorToken::TextMuted)
        } else {
            (typed, ColorToken::Text)
        };
        self.push(text(origin, shown, self.theme, color, WeightToken::Text));
        let caret = Rect {
            x: origin.x + typed_width,
            y: origin.y,
            width: self.theme.length(LengthToken::ThinLineWidth),
            height: line,
        };
        self.push(fill(caret, ColorToken::Text));
    }

    /// The rule between two rows, at `y`, as the theme draws one between list rows. Most themes
    /// leave it transparent; Swiss draws it.
    fn list_rule(&mut self, y: f32) {
        let (left, width) = self.inner();
        let rule = rule(
            Point::new(left, y),
            Point::new(left + width, y),
            ColorToken::ListRule,
        );
        self.push(rule);
    }

    /// The entry `row`, number `index` of the list, in the row whose top is at `y`: its title
    /// and detail on the left, its timeframes on the right, the chosen one strong. The
    /// highlighted row is filled and marked as the theme's selected rows are.
    fn entry_row(&mut self, index: usize, row: &Row, highlighted: bool, y: f32) {
        let rect = Rect {
            x: self.panel.x,
            y,
            width: self.panel.width,
            height: row_height(self.theme),
        };
        if highlighted {
            self.push(fill(rect, ColorToken::SelectedRow));
            let mark = Rect {
                width: self.theme.length(LengthToken::SelectedRowMarkWidth),
                ..rect
            };
            self.push(fill(mark, ColorToken::SelectedRowMark));
        }
        let color = match (row.invalid, highlighted) {
            (true, _) => ColorToken::TextFaint,
            (false, true) => ColorToken::SelectedRowText,
            (false, false) => ColorToken::Text,
        };
        let (left, width) = self.inner();
        let text_top = y + self.space / 2.0;
        let timeframes = self.timeframes(row, highlighted.then_some(color), left + width, text_top);
        let room = (width - timeframes).max(0.0);
        let title = cut(&row.entry.title, room, self.theme);
        let title_width = text_width(&title, self.theme);
        let origin = Point::new(left, text_top);
        self.push(text(origin, title, self.theme, color, WeightToken::Text));
        let detail_room = room - title_width - self.space;
        if !row.entry.detail.is_empty() && chars_in(detail_room, self.theme) > 0 {
            let origin = Point::new(left + title_width + self.space, text_top);
            let detail = cut(&row.entry.detail, detail_room, self.theme);
            self.push(text(
                origin,
                detail,
                self.theme,
                ColorToken::TextMuted,
                WeightToken::Text,
            ));
        }
        self.drawn.hits.push((rect, Hit::Row(index)));
    }

    /// `row`'s timeframes, ending at `right` on the line whose top is `y`, the chosen one in
    /// `chosen`'s colour and strong if the row is highlighted. Returns how wide they are, with
    /// the gap before them.
    fn timeframes(&mut self, row: &Row, chosen: Option<ColorToken>, right: f32, y: f32) -> f32 {
        let labels: Vec<String> = row
            .entry
            .timeframes
            .iter()
            .map(achart_host::catalog::Timeframe::chart_timeframe)
            .collect();
        let widths: f32 = labels
            .iter()
            .map(|label| text_width(label, self.theme) + self.space)
            .sum();
        let mut x = right - widths + self.space;
        for (index, label) in labels.into_iter().enumerate() {
            let width = text_width(&label, self.theme);
            let (color, weight) = match chosen {
                Some(color) if index == row.timeframe => (color, WeightToken::Selected),
                Some(_) | None => (ColorToken::TextMuted, WeightToken::Text),
            };
            self.push(text(Point::new(x, y), label, self.theme, color, weight));
            x += width + self.space;
        }
        widths
    }

    /// The status line, whose top is `y`: a strong label and the words that came with it,
    /// and `aside` at its right end. The words are clipped where `aside` starts, so a message
    /// whose characters are wider than the estimate can't draw over it.
    fn status(&mut self, status: &Shown, y: f32, aside: Option<Aside>) {
        let (left, width) = self.inner();
        let right = match aside {
            Some(aside) => self.aside(aside, y) - self.space,
            None => left + width,
        };
        let top = y;
        let y = y + self.space / 2.0;
        let label_width = text_width(status.label, self.theme);
        let origin = Point::new(left, y);
        let label = status.label.to_owned();
        self.push(text(
            origin,
            label,
            self.theme,
            ColorToken::Text,
            WeightToken::Strong,
        ));
        if !status.detail.is_empty() {
            let start = left + label_width + self.space;
            let detail = cut(&status.detail, right - start, self.theme);
            let words = text(
                Point::new(start, y),
                detail,
                self.theme,
                ColorToken::TextMuted,
                WeightToken::Text,
            );
            self.push(Command::Clip {
                offset: Point::new(0.0, 0.0),
                rect: Rect {
                    x: start,
                    y: top,
                    width: (right - start).max(0.0),
                    height: line_height(self.theme) + self.space,
                },
                commands: vec![words],
            });
        }
    }

    /// `aside` at the right end of the status line whose top is `y`: the Review control in the
    /// accent colour, which a click hits, or Restart to apply in muted text. Returns where it
    /// starts.
    fn aside(&mut self, aside: Aside, y: f32) -> f32 {
        let (left, width) = self.inner();
        let (label, color, weight) = match aside {
            Aside::Review => (REVIEW, ColorToken::Accent, WeightToken::Strong),
            Aside::Restart => (RESTART, ColorToken::TextMuted, WeightToken::Text),
        };
        let label_width = text_width(label, self.theme);
        let rect = Rect {
            x: left + width - label_width - self.space,
            y,
            width: label_width + 2.0 * self.space,
            height: line_height(self.theme) + self.space,
        };
        let origin = Point::new(rect.x + self.space, y + self.space / 2.0);
        self.push(text(origin, label.to_owned(), self.theme, color, weight));
        match aside {
            Aside::Review => self.drawn.hits.push((rect, Hit::Review)),
            Aside::Restart => {}
        }
        rect.x
    }
}

/// Where the picker sits in a window.
struct Frame {
    left: f32,
    top: f32,
    width: f32,
    /// The lowest the picker may reach.
    bottom_limit: f32,
}

impl Frame {
    fn new(theme: &Theme, size: PhysicalSize<u32>) -> Self {
        let margin = theme.length(LengthToken::LargeSpace);
        // Window sizes are far below where `f32` loses whole pixels.
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (window_width, window_height) = (size.width as f32, size.height as f32);
        let width = (window_width - 2.0 * margin).clamp(0.0, MAX_WIDTH);
        Self {
            left: (window_width - width) / 2.0,
            top: margin.max(window_height / 8.0),
            width,
            bottom_limit: window_height - margin,
        }
    }

    /// Where the first row starts: under the tabs and the search field.
    fn rows_top(&self, theme: &Theme) -> f32 {
        let space = theme.length(LengthToken::MediumSpace);
        let padding = theme.length(LengthToken::LargeSpace);
        let line = line_height(theme);
        self.top + padding + (line + space) * 2.0 + space * 2.0
    }
}

/// The height of the status line and the padding under it.
fn footer(theme: &Theme) -> f32 {
    line_height(theme)
        + theme.length(LengthToken::MediumSpace)
        + theme.length(LengthToken::LargeSpace)
}

fn line_height(theme: &Theme) -> f32 {
    theme.length(LengthToken::TextMd) * LINE_HEIGHT
}

/// The estimated width of `text` in the picker's text size, which the toasts share.
pub(crate) fn text_width(text: &str, theme: &Theme) -> f32 {
    as_f32(text.chars().count()) * theme.length(LengthToken::TextMd) * CHAR_WIDTH
}

/// How many characters fit in `width`.
fn chars_in(width: f32, theme: &Theme) -> usize {
    let per_char = theme.length(LengthToken::TextMd) * CHAR_WIDTH;
    // Saturates: a negative width gives 0, and text of no size fits without end.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count of characters, rounded down and saturated"
    )]
    let fit = (width / per_char) as usize;
    fit
}

/// `text`, cut at the end with an ellipsis if it's wider than `width`.
fn cut(text: &str, width: f32, theme: &Theme) -> String {
    let fit = chars_in(width, theme);
    if text.chars().count() <= fit {
        return text.into();
    }
    let mut cut: String = text.chars().take(fit.saturating_sub(1)).collect();
    cut.push(ELLIPSIS);
    cut
}

/// `text`, cut at the start with an ellipsis if it's wider than `width`, so the end, where the
/// user types, stays in view.
fn cut_start(text: &str, width: f32, theme: &Theme) -> String {
    let fit = chars_in(width, theme);
    let count = text.chars().count();
    if count <= fit {
        return text.into();
    }
    let mut cut = String::from(ELLIPSIS);
    cut.extend(text.chars().skip(count + 1 - fit.max(1)));
    cut
}

/// Text in the picker's size whose line's top left corner is `top_left`.
fn text(
    top_left: Point,
    content: String,
    theme: &Theme,
    color: ColorToken,
    weight: WeightToken,
) -> Command {
    let size = theme.length(LengthToken::TextMd);
    // The baseline sits about a font size below the top of a line of 1.5 font sizes, as on
    // the engine's trust screens.
    let baseline = top_left.y + size * (LINE_HEIGHT + 1.0) / 2.0 - size * 0.25;
    Command::Text {
        origin: Point::new(top_left.x, baseline),
        content,
        size: Length::Token(LengthToken::TextMd),
        color: Paint::Token(color),
        font: FontToken::Ui.into(),
        weight: weight.into(),
    }
}

/// Whether `rect` holds `point`: its top and left edges do, its bottom and right edges don't.
pub(crate) fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.x < rect.x + rect.width
        && point.y >= rect.y
        && point.y < rect.y + rect.height
}

/// `n` as an `f32`, for a count of rows or characters.
fn as_f32(n: usize) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "counts of rows or characters")]
    let n = n as f32;
    n
}

/// `rect` filled with `color`.
pub(crate) fn fill(rect: Rect, color: ColorToken) -> Command {
    Command::FillRects {
        color: Paint::Token(color),
        rects: vec![rect],
    }
}

/// The first of the tabs `widths` wide to show in `room`: the leftmost from which every tab up
/// to `selected` fits, or `selected` if not even the tabs before it fit.
fn first_tab(widths: &[f32], selected: usize, room: f32) -> usize {
    let Some(&selected_width) = widths.get(selected) else {
        return 0;
    };
    let mut first = selected;
    let mut used = selected_width;
    while let Some(&before) = first.checked_sub(1).and_then(|index| widths.get(index)) {
        if used + before > room {
            break;
        }
        used += before;
        first -= 1;
    }
    first
}

/// A line from `from` to `to`, `color`, one thin line wide.
fn rule(from: Point, to: Point, color: ColorToken) -> Command {
    Command::Polyline {
        stroke: Stroke {
            color: Paint::Token(color),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: Dash::SOLID,
        },
        points: vec![from, to],
    }
}

fn outline(rect: Rect, color: ColorToken, width: LengthToken) -> Command {
    let (left, top) = (rect.x, rect.y);
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    let start = Point::new(left, top);
    Command::Polyline {
        stroke: Stroke {
            color: Paint::Token(color),
            width: Length::Token(width),
            dash: Dash::SOLID,
        },
        points: vec![
            start,
            Point::new(right, top),
            Point::new(right, bottom),
            Point::new(left, bottom),
            start,
        ],
    }
}

#[cfg(test)]
mod tests;
