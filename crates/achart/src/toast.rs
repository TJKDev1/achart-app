//! The toast after an undo or a redo: a few words and the button that walks the other way, at
//! the foot of the window where the user pressed the key (SETTINGS.md §6, §10).
//!
//! One shows at a time, for [`TOAST_FOR`] of the time the pointer isn't over it. A new toast
//! takes the place of the one before, in whichever window. It goes as soon as the graph's
//! revision moves on from the walk's, so its button never walks back an edit made after it.

use achart_core::Timestamp;
use achart_desktop::WindowKey;
use achart_draw::input::{Button, PointerAction, PointerEvent};
use achart_draw::text::{Measure, Run};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Theme, WeightToken};
use achart_draw::{Color, Command, Length, Paint, Point, Rect};

use crate::panel::{filled, rounded};
use crate::picker::draw::{Surface, contains};

/// How long a toast shows, in nanoseconds of the time the pointer isn't over it: six seconds.
pub(crate) const TOAST_FOR: i64 = 6_000_000_000;

/// A walk through the undo history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Walk {
    Undo,
    Redo,
}

impl Walk {
    /// The walk that takes this one back.
    pub(crate) fn back(self) -> Self {
        match self {
            Self::Undo => Self::Redo,
            Self::Redo => Self::Undo,
        }
    }

    /// The verb for this walk: "undo" or "redo".
    pub(crate) fn verb(self) -> &'static str {
        match self {
            Self::Undo => "undo",
            Self::Redo => "redo",
        }
    }

    /// The label of the button that makes this walk.
    fn button(self) -> &'static str {
        match self {
            Self::Undo => "Undo",
            Self::Redo => "Redo",
        }
    }
}

/// The toast on show.
#[derive(Debug)]
struct Shown {
    window: WindowKey,
    label: String,
    /// The walk its button makes, if it has one.
    button: Option<Walk>,
    /// How long it has shown with the pointer elsewhere, in nanoseconds.
    elapsed: i64,
    /// When the last step came, `None` until the first since it showed.
    last_step: Option<Timestamp>,
    /// Whether the pointer is over it, which stops its clock.
    hovered: bool,
    /// Whether the pointer is over its button.
    on_button: bool,
    /// The graph's revision after the walk it shows.
    revision: u64,
}

/// What a pointer event did to the toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pointed {
    /// It isn't on the toast, or ends a drag that started elsewhere, so the chart gets it.
    Passed,
    /// The pointer moved over the toast, which covers the chart, so the chart shows no crosshair.
    Over,
    /// A press on the toast, outside its button, which the chart doesn't get.
    Taken,
    /// A press on the toast's button, which makes this walk.
    Pressed(Walk),
}

/// The toast, if one shows.
#[derive(Debug, Default)]
pub(crate) struct Toasts {
    shown: Option<Shown>,
    /// Whether a toast came, went or changed since [`take_changed`](Self::take_changed).
    changed: bool,
    /// Whether a press beside the toast is still held, whose moves the chart gets over it too.
    is_dragging: bool,
}

impl Toasts {
    /// Shows in `window` that `walk` went through `step`, if it has a name, leaving the graph at
    /// `revision`: "Undone: symbol changed" with a Redo button, or "Redone" with an Undo button.
    pub(crate) fn walked(
        &mut self,
        window: WindowKey,
        walk: Walk,
        step: Option<&str>,
        revision: u64,
    ) {
        let walked = match walk {
            Walk::Undo => "Undone",
            Walk::Redo => "Redone",
        };
        let label = step.map_or_else(
            || walked.to_owned(),
            |step| format!("{walked}: {}", mid_sentence(step)),
        );
        self.show(window, label, Some(walk.back()), revision);
    }

    /// Shows in `window` that a live edit succeeded at `revision`, with an Undo button
    /// (`docs/SETTINGS.md` §1, §6).
    pub(crate) fn edited(&mut self, window: WindowKey, label: impl Into<String>, revision: u64) {
        self.show(window, label.into(), Some(Walk::Undo), revision);
    }

    /// Shows in `window` that `walk` failed, with the graph at `revision`.
    pub(crate) fn failed(&mut self, window: WindowKey, walk: Walk, revision: u64) {
        self.show(window, format!("Couldn't {}", walk.verb()), None, revision);
    }

    fn show(&mut self, window: WindowKey, label: String, button: Option<Walk>, revision: u64) {
        self.shown = Some(Shown {
            window,
            label,
            button,
            elapsed: 0,
            last_step: None,
            hovered: false,
            on_button: false,
            revision,
        });
        self.changed = true;
    }

    /// Takes the toast down if the graph's revision moved on to `revision` since its walk.
    pub(crate) fn follow(&mut self, revision: u64) {
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.revision != revision)
        {
            self.shown = None;
            self.changed = true;
        }
    }

    /// Counts the time since the last step at `now` towards [`TOAST_FOR`], unless the pointer
    /// is over the toast, and takes the toast down once it has shown that long, or once the
    /// graph's revision moved on to `revision` ([`follow`](Self::follow)).
    pub(crate) fn step(&mut self, now: Timestamp, revision: u64) {
        self.follow(revision);
        let Some(shown) = &mut self.shown else {
            return;
        };
        if let Some(last) = shown.last_step
            && !shown.hovered
        {
            shown.elapsed = shown.elapsed.saturating_add(now.0.saturating_sub(last.0));
        }
        shown.last_step = Some(now);
        if shown.elapsed >= TOAST_FOR {
            self.shown = None;
            self.changed = true;
        }
    }

    /// Whether a toast came, went or changed since the last call.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Takes the toast down if it shows in `window`, which closed.
    pub(crate) fn close(&mut self, window: WindowKey) {
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.window == window)
        {
            self.shown = None;
        }
    }

    /// Follows `event` in `window`, where the toast is drawn on `surface`, raised by `above`
    /// pixels (see [`draw`](Self::draw)). A press of the primary button on the toast is the
    /// toast's, and so is a move over it, unless it drags the chart. Every other event passes to
    /// the chart.
    pub(crate) fn pointer(
        &mut self,
        window: WindowKey,
        event: &PointerEvent,
        (surface, above): (Surface<'_>, f32),
        measure: &dyn Measure,
    ) -> Pointed {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.window == window) else {
            return Pointed::Passed;
        };
        let place = Place::new(shown, surface, above, measure);
        let left = event.action == PointerAction::Left;
        let hovered = !left && contains(place.toast, event.point);
        let on_button = !left
            && place
                .button
                .is_some_and(|(button, _)| contains(button, event.point));
        if (hovered, on_button) != (shown.hovered, shown.on_button) {
            shown.hovered = hovered;
            shown.on_button = on_button;
            self.changed = true;
        }
        match event.action {
            PointerAction::Pressed(_) if !hovered => self.is_dragging = true,
            PointerAction::Released(_) => self.is_dragging = false,
            PointerAction::Moved if hovered && !self.is_dragging => return Pointed::Over,
            PointerAction::Pressed(_) | PointerAction::Moved | PointerAction::Left => {}
        }
        if !hovered || event.action != PointerAction::Pressed(Button::Primary) {
            return Pointed::Passed;
        }
        match shown.button {
            Some(walk) if on_button => Pointed::Pressed(walk),
            _ => Pointed::Taken,
        }
    }

    /// The toast of `window`, drawn on `surface`, raised by `above` pixels: its label and button on
    /// the accent, so it stands out from the panels, centred above the window's foot and higher by
    /// `above`, so it clears what is drawn there. Empty if `window` has none.
    pub(crate) fn draw(
        &self,
        window: WindowKey,
        surface: Surface<'_>,
        above: f32,
        measure: &dyn Measure,
    ) -> Vec<Command> {
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.window == window) else {
            return Vec::new();
        };
        let theme = surface.theme;
        let place = Place::new(shown, surface, above, measure);
        let mut commands = filled(theme, place.toast, ColorToken::Accent.into());
        commands.push(place.label.draw(ColorToken::OnAccent));
        if let Some((rect, text)) = &place.button {
            if shown.on_button {
                let wash = Color {
                    a: HOVER_ALPHA,
                    ..theme.color(ColorToken::OnAccent)
                };
                let radius = theme.length(LengthToken::SmallRadius);
                commands.push(rounded(*rect, radius, Paint::Color(wash)));
            }
            commands.push(text.draw(ColorToken::OnAccent));
        }
        commands
    }
}

/// `label` as it goes on after a colon: its first letter small, unless it starts an abbreviation
/// such as `EMA`.
fn mid_sentence(label: &str) -> String {
    let mut letters = label.chars();
    match (letters.next(), letters.clone().next()) {
        (Some(first), Some(second)) if !second.is_uppercase() => {
            first.to_lowercase().chain(letters).collect()
        }
        _ => label.to_owned(),
    }
}

/// How strongly the button's wash of ink shows under the pointer, of 255: the design's 14%.
const HOVER_ALPHA: u8 = 36;
/// The widest a toast or a notice gets.
const MAX_WIDTH: f32 = 640.0;
/// What stands for the end of a label that is cut.
const ELLIPSIS: char = '\u{2026}';

/// Where a toast and its button go in a window.
struct Place {
    toast: Rect,
    label: Line,
    /// The button and its text.
    button: Option<(Rect, Line)>,
}

impl Place {
    /// Where `shown` goes on `surface`, `above` pixels higher than the window's foot allows.
    fn new(shown: &Shown, surface: Surface<'_>, above: f32, measure: &dyn Measure) -> Self {
        let theme = surface.theme;
        let (gap, large) = (
            theme.length(LengthToken::MediumSpace),
            theme.length(LengthToken::LargeSpace),
        );
        let height = toast_height(theme);
        let control = theme.length(LengthToken::ControlHeight);
        let rim = (height - control) / 2.0;
        let button = shown.button.map(|walk| {
            let line = Line::new(walk.button(), WeightToken::Strong, theme, measure);
            let width = line.width + 3.0 * gap;
            (line, width)
        });
        let after = button
            .as_ref()
            .map_or(large, |(_, width)| large + width + rim);
        let room = widest(surface) - large - after;
        let label = Line::new(&shown.label, WeightToken::Text, theme, measure).cut(room, measure);
        let toast = above_foot(large + label.width + after, surface, above);
        let button = button.map(|(line, width)| {
            let rect = Rect {
                x: toast.x + toast.width - rim - width,
                y: toast.y + rim,
                width,
                height: control,
            };
            let inside = Point::new(rect.x + 1.5 * gap, toast.y);
            (rect, line.at(inside, height))
        });
        Self {
            toast,
            label: label.at(Point::new(toast.x + large, toast.y), height),
            button,
        }
    }
}

/// The widest a toast or a notice gets on `surface`.
pub(crate) fn widest(surface: Surface<'_>) -> f32 {
    let margin = surface.theme.length(LengthToken::LargeSpace);
    // Window sizes are far below where `f32` loses whole pixels.
    #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
    let window = surface.size.width as f32;
    (window - 2.0 * margin).clamp(0.0, MAX_WIDTH)
}

/// Where a toast or a notice of `width` goes on `surface`: in the middle, `above` pixels higher
/// than the window's foot allows.
pub(crate) fn above_foot(width: f32, surface: Surface<'_>, above: f32) -> Rect {
    let Surface { theme, size } = surface;
    let height = toast_height(theme);
    #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
    let (window_width, window_height) = (size.width as f32, size.height as f32);
    Rect {
        x: ((window_width - width) / 2.0).round(),
        y: (window_height - height - theme.length(LengthToken::LargeSpace) - above).round(),
        width,
        height,
    }
}

/// The height of a toast, and of a notice, in `theme`: a control and the space around it.
pub(crate) fn toast_height(theme: &Theme) -> f32 {
    theme.length(LengthToken::ControlHeight) + 3.0 * theme.length(LengthToken::SmallSpace)
}

/// A line of measured text in the interface's font.
#[derive(Debug)]
pub(crate) struct Line {
    text: String,
    weight: WeightToken,
    size: f32,
    pub(crate) width: f32,
    /// How far the line reaches above and below its baseline.
    reach: (f32, f32),
    baseline: Point,
}

impl Line {
    /// `text` at `size.text-md`, not placed yet.
    pub(crate) fn new(
        text: &str,
        weight: WeightToken,
        theme: &Theme,
        measure: &dyn Measure,
    ) -> Self {
        Self::measured(text, weight, theme.length(LengthToken::TextMd), measure)
    }

    fn measured(text: &str, weight: WeightToken, size: f32, measure: &dyn Measure) -> Self {
        let metrics = measure.measure(&Run {
            content: text,
            size,
            font: FontToken::Ui.into(),
            weight: weight.into(),
        });
        Self {
            text: text.to_owned(),
            weight,
            size,
            width: metrics.advance,
            reach: (metrics.ascent, metrics.descent),
            baseline: Point::new(0.0, 0.0),
        }
    }

    /// The line, cut to end in an ellipsis if it is wider than `room`.
    pub(crate) fn cut(self, room: f32, measure: &dyn Measure) -> Self {
        let mut line = self;
        while line.width > room {
            let kept = line.text.trim_end_matches(ELLIPSIS);
            let Some((end, _)) = kept.char_indices().next_back() else {
                break;
            };
            let shorter = kept.get(..end).unwrap_or_default().trim_end();
            let text = format!("{shorter}{ELLIPSIS}");
            line = Self::measured(&text, line.weight, line.size, measure);
        }
        line
    }

    /// The line from `corner`, in the middle of a row of `height`.
    pub(crate) fn at(self, corner: Point, height: f32) -> Self {
        let (ascent, descent) = self.reach;
        let top = corner.y + (height - ascent - descent) / 2.0;
        Self {
            baseline: Point::new(corner.x, top + ascent),
            ..self
        }
    }

    pub(crate) fn draw(&self, color: ColorToken) -> Command {
        Command::Text {
            origin: self.baseline,
            content: self.text.clone(),
            size: Length::Pixels(self.size),
            color: Paint::Token(color),
            font: FontToken::Ui.into(),
            weight: self.weight.into(),
        }
    }
}

#[cfg(test)]
mod tests;
