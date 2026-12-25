//! Toasts: a few words, and if wanted a button, at the foot of the charts (SETTINGS.md §6, §10).
//!
//! After an undo or a redo one shows in the window where the user pressed the key, with the button that
//! walks the other way. A new one of these takes the place of the one before, in whichever window. It
//! goes as soon as the graph's revision moves on from the walk's, so its button never walks back an edit
//! made after it.
//!
//! The toasts of orders stand above each other, and none takes the place of another, so the button that
//! cancels an order never goes while it could be needed. Each keeps its row until it goes, and an empty
//! row rests for [`REST_FOR`], so a press never reaches the button of another order. If the rows run
//! out, the oldest without a button goes first, and without one of these a new toast waits.
//!
//! A toast shows for [`TOAST_FOR`] of the time the pointer isn't over it, unless it stays.

use achart_core::Timestamp;
use achart_desktop::WindowKey;
use achart_draw::input::{Button, PointerAction, PointerEvent};
use achart_draw::theme::{ColorToken, LengthToken, Theme, WeightToken};
use achart_draw::{Command, Rect};

use crate::foot::{self, Foot, Line};
use crate::panel::{filled, rounded};
use crate::picker::draw::contains;

/// How long a toast shows, in nanoseconds of the time the pointer isn't over it: six seconds.
pub(crate) const TOAST_FOR: i64 = 6_000_000_000;
/// How long the row of a toast that went stays empty, in nanoseconds: one second.
const REST_FOR: i64 = 1_000_000_000;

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

/// What the toast of an order says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OrderToast {
    pub(crate) text: String,
    /// The word on its button, such as "Cancel", if it has one.
    pub(crate) button: Option<&'static str>,
    /// Whether it shows until [`Toasts::take_down`], as "No answer" does.
    pub(crate) stays: bool,
}

/// What a toast is about.
#[derive(Debug)]
enum About {
    /// A step of the undo history.
    Step {
        /// The walk its button makes, if it has one.
        button: Option<Walk>,
        /// Whether it says what became of a press in the plugin manager, which covers the others.
        from_manager: bool,
        /// The graph's revision after the walk it shows.
        revision: u64,
    },
    /// The order, or whatever else its caller names with `key`.
    Order {
        key: String,
        button: Option<&'static str>,
        stays: bool,
    },
}

/// A toast on show, or one that waits for a row.
#[derive(Debug)]
struct Shown {
    window: WindowKey,
    label: String,
    about: About,
    /// Its row, counted from the foot. `None` while it waits for one.
    row: Option<u16>,
    /// How long it has shown with the pointer elsewhere, in nanoseconds.
    elapsed: i64,
    /// When the last step came, `None` until the first since it showed.
    last_step: Option<Timestamp>,
    /// Whether the pointer is over it, which stops its clock.
    hovered: bool,
    /// Whether the pointer is over its button.
    on_button: bool,
}

impl Shown {
    /// The word on its button, if it has one.
    fn button(&self) -> Option<&'static str> {
        match self.about {
            About::Step { button, .. } => button.map(Walk::button),
            About::Order { button, .. } => button,
        }
    }

    fn key(&self) -> Option<&str> {
        match &self.about {
            About::Step { .. } => None,
            About::Order { key, .. } => Some(key),
        }
    }

    /// Whether it may go for a newer one: it has nothing to press for an order, and doesn't stay.
    fn gives_way(&self) -> bool {
        matches!(
            self.about,
            About::Step { .. }
                | About::Order {
                    button: None,
                    stays: false,
                    ..
                }
        )
    }

    fn stays(&self) -> bool {
        matches!(self.about, About::Order { stays: true, .. })
    }
}

/// The row of a toast that went.
#[derive(Debug)]
struct Resting {
    window: WindowKey,
    row: u16,
    /// The first step since it went, `None` until then.
    since: Option<Timestamp>,
}

/// What a pointer event did to the toasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pointed {
    /// It isn't on a toast, or ends a drag that started elsewhere, so the chart gets it.
    Passed,
    /// The pointer moved over a toast, which covers the chart, so the chart shows no crosshair.
    Over,
    /// A press on a toast, which the chart doesn't get.
    Taken,
    /// A press on the toast's button, which makes this walk.
    Pressed(Walk),
    /// A press on the button of an order's toast, which started and ended on it while it had the same
    /// word. It names the toast's key. The toast stays as it is, and the rest is the caller's.
    Order(String),
}

/// The toasts of every window.
#[derive(Debug, Default)]
pub(crate) struct Toasts {
    /// From the oldest to the newest.
    shown: Vec<Shown>,
    resting: Vec<Resting>,
    /// Whether a toast came, went or changed since [`take_changed`](Self::take_changed).
    changed: bool,
    /// Whether a press beside the toasts is still held, whose moves the chart gets over them too.
    is_dragging: bool,
    /// The key of the order's toast whose button is held down.
    held: Option<String>,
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

    /// Takes the button off the toast of the last walk, for one that left no step to walk back.
    pub(crate) fn drop_button(&mut self) {
        for shown in &mut self.shown {
            if let About::Step { button, .. } = &mut shown.about {
                *button = None;
            }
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
        for shown in &mut self.shown {
            if let About::Step { from_manager, .. } = &mut shown.about {
                *from_manager = true;
            }
        }
    }

    /// Whether a toast on show goes over the plugin manager.
    pub(crate) fn is_over_manager(&self) -> bool {
        self.shown.iter().any(is_from_manager)
    }

    /// Shows a toast about a step in place of the one before.
    fn show(&mut self, window: WindowKey, label: String, button: Option<Walk>, revision: u64) {
        let is_step = |shown: &Shown| shown.key().is_none();
        let before = self.shown.iter().find(|shown| is_step(shown));
        let row = before.filter(|before| before.window == window);
        let row = row.and_then(|before| before.row);
        self.take_out(is_step);
        // The new one goes on in the same row, which needs no rest.
        self.resting
            .retain(|resting| (resting.window, Some(resting.row)) != (window, row));
        let about = About::Step {
            button,
            from_manager: false,
            revision,
        };
        self.add(window, label, about, row);
    }

    /// Shows `toast` in `window` for `key`, or puts it in the place of what the toast of `key` says,
    /// whose time starts again. An edit of the graph doesn't take it down.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the desk for orders comes with #202")
    )]
    pub(crate) fn tell(&mut self, window: WindowKey, key: &str, toast: OrderToast) {
        let OrderToast {
            text,
            button,
            stays,
        } = toast;
        let is_same = |shown: &Shown| shown.key() == Some(key);
        // A press that began on another word doesn't count.
        let before = self.shown.iter().find(|shown| is_same(shown));
        if before.is_some_and(|before| before.button() != button) {
            self.let_go(key);
        }
        let about = About::Order {
            key: key.to_owned(),
            button,
            stays,
        };
        self.take_out(|shown| is_same(shown) && shown.window != window);
        if let Some(shown) = self.shown.iter_mut().find(|shown| is_same(shown)) {
            shown.label = text;
            shown.about = about;
            shown.elapsed = 0;
            shown.last_step = None;
            self.changed = true;
        } else {
            self.add(window, text, about, None);
        }
    }

    /// Takes down the toast of `key`, if there is one.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the desk for orders comes with #202")
    )]
    pub(crate) fn take_down(&mut self, key: &str) {
        self.take_out(|shown| shown.key() == Some(key));
    }

    /// Forgets a press on the button of the toast of `key`.
    fn let_go(&mut self, key: &str) {
        self.held = self.held.take().filter(|held| held != key);
    }

    /// Adds a toast in `row`, or in the lowest that is free.
    fn add(&mut self, window: WindowKey, label: String, about: About, row: Option<u16>) {
        let row = row.or_else(|| self.free_row(window));
        self.shown.push(Shown {
            window,
            label,
            about,
            row,
            elapsed: 0,
            last_step: None,
            hovered: false,
            on_button: false,
        });
        self.changed = true;
    }

    /// Takes down every toast that `goes`, and lets its row rest.
    fn take_out(&mut self, goes: impl Fn(&Shown) -> bool) {
        let (gone, kept): (Vec<_>, Vec<_>) = self.shown.drain(..).partition(|shown| goes(shown));
        self.shown = kept;
        self.changed |= !gone.is_empty();
        for gone in gone {
            if let Some(key) = gone.key() {
                self.let_go(key);
            }
            self.resting.extend(gone.row.map(|row| Resting {
                window: gone.window,
                row,
                since: None,
            }));
        }
    }

    /// The lowest row of `window` that no toast has and that doesn't rest.
    fn free_row(&self, window: WindowKey) -> Option<u16> {
        let shown = self.shown.iter();
        let shown = shown.filter_map(|shown| Some((shown.window, shown.row?)));
        let resting = self.resting.iter().map(|gone| (gone.window, gone.row));
        let taken: Vec<_> = shown.chain(resting).collect();
        (0..u16::MAX).find(|&row| !taken.contains(&(window, row)))
    }

    /// Gives each toast of `window` one of `rows`. If they don't do, the oldest that may go does, and
    /// the others wait.
    pub(crate) fn arrange(&mut self, window: WindowKey, rows: u16) {
        self.resting
            .retain(|gone| gone.window != window || gone.row < rows);
        for shown in self.shown.iter_mut().filter(|shown| shown.window == window) {
            shown.row = shown.row.filter(|&row| row < rows);
        }
        while let Some(row) = self.free_row(window).filter(|&row| row < rows) {
            let mut waiting = self.shown.iter_mut();
            let waiting = waiting.find(|shown| shown.window == window && shown.row.is_none());
            let Some(waiting) = waiting else {
                return;
            };
            waiting.row = Some(row);
        }
        let in_window = self.shown.iter().filter(|shown| shown.window == window);
        let waiting = in_window.filter(|shown| shown.row.is_none()).count();
        let resting = self.resting.iter().filter(|gone| gone.window == window);
        for _ in resting.count()..waiting {
            let gives_way =
                |shown: &Shown| shown.window == window && shown.row.is_some() && shown.gives_way();
            let row = self.shown.iter().find(|shown| gives_way(shown));
            let Some(row) = row.map(|oldest| oldest.row) else {
                return;
            };
            self.take_out(|shown| shown.window == window && shown.row == row);
        }
    }

    /// Takes down the toast of a walk if the graph's revision moved on to `now` since.
    pub(crate) fn follow(&mut self, now: u64) {
        self.take_out(
            |shown| matches!(shown.about, About::Step { revision, .. } if revision != now),
        );
    }

    /// Counts the time since the last step at `now` towards [`TOAST_FOR`] for each toast without the
    /// pointer over it, and takes down those that have shown that long, and that of a walk once the
    /// graph's revision moved on to `revision` ([`follow`](Self::follow)).
    pub(crate) fn step(&mut self, now: Timestamp, revision: u64) {
        self.follow(revision);
        for shown in self.shown.iter_mut().filter(|shown| shown.row.is_some()) {
            if let Some(last) = shown.last_step
                && !shown.hovered
            {
                shown.elapsed = shown.elapsed.saturating_add(now.0.saturating_sub(last.0));
            }
            shown.last_step = Some(now);
        }
        self.take_out(|shown| shown.elapsed >= TOAST_FOR && !shown.stays());
        let before = self.resting.len();
        self.resting.retain_mut(|gone| {
            let since = *gone.since.get_or_insert(now);
            now.0.saturating_sub(since.0) < REST_FOR
        });
        // A toast that waits may have a row now.
        self.changed |=
            self.resting.len() < before && self.shown.iter().any(|shown| shown.row.is_none());
    }

    /// Whether a toast came, went or changed since the last call.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Takes down the toasts of `window`, which closed.
    pub(crate) fn close(&mut self, window: WindowKey) {
        self.take_out(|shown| shown.window == window);
        self.resting.retain(|gone| gone.window != window);
    }

    /// Follows `event` in `window`, whose toasts are at `foot`. A press of the primary button on
    /// a toast is the toast's, and so is a move over it, unless it drags the chart. Every other
    /// event passes to the chart.
    pub(crate) fn pointer(
        &mut self,
        window: WindowKey,
        event: &PointerEvent,
        foot: Foot<'_>,
    ) -> Pointed {
        let places = self.places(window, foot);
        if places.is_empty() {
            return Pointed::Passed;
        }
        let is_in = |rect: Rect| event.action != PointerAction::Left && contains(rect, event.point);
        for (index, place) in places {
            let Some(shown) = self.shown.get_mut(index) else {
                continue;
            };
            let hovered = is_in(place.toast);
            let on_button = place.button.is_some_and(|(button, ..)| is_in(button));
            if (hovered, on_button) != (shown.hovered, shown.on_button) {
                shown.hovered = hovered;
                shown.on_button = on_button;
                self.changed = true;
            }
        }
        let mut shown = self.shown.iter().filter(|shown| shown.window == window);
        let under = shown.find(|shown| shown.hovered);
        match event.action {
            PointerAction::Pressed(_) if under.is_none() => self.is_dragging = true,
            PointerAction::Released(button) => {
                self.is_dragging = false;
                let held = self.held.take().filter(|_| button == Button::Primary);
                let pressed = under.filter(|under| under.on_button);
                let pressed = pressed.and_then(Shown::key).map(str::to_owned);
                if let Some(key) = pressed.filter(|key| held.as_ref() == Some(key)) {
                    return Pointed::Order(key);
                }
            }
            PointerAction::Moved if under.is_some() && !self.is_dragging => return Pointed::Over,
            PointerAction::Pressed(_) | PointerAction::Moved | PointerAction::Left => {}
        }
        let Some(under) = under.filter(|_| event.action == PointerAction::Pressed(Button::Primary))
        else {
            return Pointed::Passed;
        };
        match &under.about {
            About::Step {
                button: Some(walk), ..
            } if under.on_button => Pointed::Pressed(*walk),
            About::Order { key, .. } if under.on_button => {
                self.held = Some(key.clone());
                Pointed::Taken
            }
            About::Step { .. } | About::Order { .. } => Pointed::Taken,
        }
    }

    /// Where each toast of `window` that has a row goes at `foot`, by its place in `shown`, from the
    /// lowest row up.
    fn places(&self, window: WindowKey, foot: Foot<'_>) -> Vec<(usize, Place)> {
        let shown = self.shown.iter().enumerate();
        let mut rows: Vec<_> = shown
            .filter(|(_, shown)| shown.window == window)
            .filter_map(|(index, shown)| Some((shown.row?, index, shown)))
            .collect();
        rows.sort_by_key(|&(row, ..)| row);
        let mut avoid = foot.avoid.to_vec();
        let mut places = Vec::new();
        for (row, index, shown) in rows {
            let foot = Foot {
                avoid: &avoid,
                ..foot.raised(row)
            };
            let place = Place::new(shown, foot);
            avoid.push(place.toast);
            places.push((index, place));
        }
        places
    }

    /// The toasts of `window` at `foot`: each label and button on the accent, so it stands out from
    /// the panels. Empty if `window` has none.
    pub(crate) fn draw(&self, window: WindowKey, foot: Foot<'_>) -> Vec<Command> {
        self.draw_those(window, foot, |_| true)
    }

    /// The toast of `window` that goes over the plugin manager.
    pub(crate) fn draw_over_manager(&self, window: WindowKey, foot: Foot<'_>) -> Vec<Command> {
        self.draw_those(window, foot, is_from_manager)
    }

    fn draw_those(
        &self,
        window: WindowKey,
        foot: Foot<'_>,
        shows: impl Fn(&Shown) -> bool,
    ) -> Vec<Command> {
        let places = self.places(window, foot).into_iter();
        let places = places.filter_map(|(index, place)| Some((self.shown.get(index)?, place)));
        places
            .filter(|(shown, _)| shows(shown))
            .flat_map(|(shown, place)| place.draw(shown, foot.theme))
            .collect()
    }
}

/// Whether `shown` says what became of a press in the plugin manager.
fn is_from_manager(shown: &Shown) -> bool {
    matches!(
        shown.about,
        About::Step {
            from_manager: true,
            ..
        }
    )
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
        let theme = foot.theme;
        let padding = theme.length(LengthToken::LargeSpace);
        let button_padding = 1.5 * theme.length(LengthToken::MediumSpace);
        let button_height = theme.length(LengthToken::ControlHeight);
        // As far from the toast's right edge as from its top and bottom.
        let button_margin = (foot::height(theme) - button_height) / 2.0;
        let button = shown
            .button()
            .map(|word| foot.line(word, WeightToken::Strong, f32::INFINITY));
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

    /// The commands that draw `shown` here.
    fn draw(self, shown: &Shown, theme: &Theme) -> Vec<Command> {
        let Self {
            toast,
            label: (label_x, label),
            button,
        } = self;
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

#[cfg(test)]
mod tests;
