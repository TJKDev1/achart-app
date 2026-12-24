//! The toast after an undo or a redo: a few words and the button that walks the other way, at
//! the foot of the window where the user pressed the key (SETTINGS.md §6, §10).
//!
//! One shows at a time, for [`TOAST_FOR`] of the time the pointer isn't over it. A new toast
//! takes the place of the one before, in whichever window. It goes as soon as the graph's
//! revision moves on from the walk's, so its button never walks back an edit made after it.

use achart_core::Timestamp;
use achart_desktop::WindowKey;
use achart_draw::input::{Button, PointerAction, PointerEvent};
use achart_draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_draw::{Command, Rect};

use crate::foot::{self, Foot, Line};
use crate::panel::{filled, rounded};
use crate::picker::draw::contains;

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
    /// Whether it says what became of a press in the plugin manager, which covers the others.
    from_manager: bool,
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

    /// Takes the button off the toast on show, for a walk that left no step to walk back.
    pub(crate) fn drop_button(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.button = None;
        }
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

    /// Shows in `window`, over the plugin manager, that a copy failed, with the graph at `revision`.
    pub(crate) fn copy_failed(&mut self, window: WindowKey, revision: u64) {
        self.show(window, "Copy failed".to_owned(), None, revision);
        if let Some(shown) = &mut self.shown {
            shown.from_manager = true;
        }
    }

    /// Whether the toast on show goes over the plugin manager.
    pub(crate) fn is_over_manager(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.from_manager)
    }

    fn show(&mut self, window: WindowKey, label: String, button: Option<Walk>, revision: u64) {
        self.shown = Some(Shown {
            window,
            label,
            button,
            from_manager: false,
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

    /// Follows `event` in `window`, where the toast is at `foot`. A press of the primary button on
    /// the toast is the toast's, and so is a move over it, unless it drags the chart. Every other
    /// event passes to the chart.
    pub(crate) fn pointer(
        &mut self,
        window: WindowKey,
        event: &PointerEvent,
        foot: Foot<'_>,
    ) -> Pointed {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.window == window) else {
            return Pointed::Passed;
        };
        let place = Place::new(shown, foot);
        let left = event.action == PointerAction::Left;
        let hovered = !left && contains(place.toast, event.point);
        let on_button = !left
            && place
                .button
                .is_some_and(|(button, ..)| contains(button, event.point));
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

    /// The toast of `window` at `foot`: its label and button on the accent, so it stands out from
    /// the panels. Empty if `window` has none.
    pub(crate) fn draw(&self, window: WindowKey, foot: Foot<'_>) -> Vec<Command> {
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.window == window) else {
            return Vec::new();
        };
        let theme = foot.surface.theme;
        let Place {
            toast,
            label: (label_x, label),
            button,
        } = Place::new(shown, foot);
        let mut commands = filled(theme, toast, ColorToken::Accent.into());
        commands.push(label.draw(label_x, toast, ColorToken::OnAccent));
        if let Some((rect, text_x, text)) = button {
            if shown.on_button {
                let radius = theme.length(LengthToken::SmallRadius);
                // Every theme keeps text readable on this one, which a wash of ink wouldn't.
                commands.push(rounded(rect, radius, ColorToken::AccentHover.into()));
            }
            commands.push(text.draw(text_x, rect, ColorToken::OnAccent));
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

/// Where a toast and its button go in a window.
struct Place {
    toast: Rect,
    /// The label, and where it starts.
    label: (f32, Line),
    /// The button, and its text and where that starts.
    button: Option<(Rect, f32, Line)>,
}

impl Place {
    /// Where `shown` goes at `foot`. The label may be cut, but the button always shows whole.
    fn new(shown: &Shown, foot: Foot<'_>) -> Self {
        let theme = foot.surface.theme;
        let padding = theme.length(LengthToken::LargeSpace);
        let button_padding = 1.5 * theme.length(LengthToken::MediumSpace);
        let button_height = theme.length(LengthToken::ControlHeight);
        // As far from the toast's right edge as from its top and bottom.
        let button_margin = (foot::height(theme) - button_height) / 2.0;
        let button = shown
            .button
            .map(|walk| foot.line(walk.button(), WeightToken::Strong, f32::INFINITY));
        let button_width = button
            .as_ref()
            .map_or(0.0, |line| line.width + 2.0 * button_padding);
        let right_of_label = match button {
            Some(_) => padding + button_width + button_margin,
            None => padding,
        };
        let room = foot.widest() - padding - right_of_label;
        let label = foot.line(&shown.label, WeightToken::Text, room);
        let toast = foot.place(padding + label.width + right_of_label);
        let button = button.map(|line| {
            let rect = Rect {
                x: toast.x + toast.width - button_margin - button_width,
                y: toast.y + button_margin,
                width: button_width,
                height: button_height,
            };
            (rect, rect.x + button_padding, line)
        });
        Self {
            toast,
            label: (toast.x + padding, label),
            button,
        }
    }
}

#[cfg(test)]
mod tests;
