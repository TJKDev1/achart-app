//! Tab through the parts of the dialog: the bar, the navigation, the header, the row of scopes, the
//! page and More settings, then round to the bar again (`docs/SETTINGS.md` §3).
//!
//! Each part has widgets of its own, and Tab goes round inside them without a word when it passes
//! the last. So a part is left when Tab takes the focus where it goes from no focus at all: to the
//! first widget, or to the last with Shift.

use achart_desktop::Platform;
use achart_draw::Rect;
use achart_draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
};
use achart_draw::theme::Lengths;
use achart_ui::{Ui, Widget};

use super::views::ChromeMessage;
use super::{Action, Focus, NOWHERE, Outcome, Rings, SettingsEnv, SettingsUi, pages};

/// Which way `input` moves the focus: `Some(true)` for Shift+Tab, or `None` for any other input.
pub(super) fn direction(input: &Input) -> Option<bool> {
    let Input::Key(KeyEvent {
        key: Key::Named(NamedKey::Tab),
        modifiers,
        state: KeyState::Pressed | KeyState::Repeated,
        ..
    }) = input
    else {
        return None;
    };
    let is_plain = !(modifiers.control || modifiers.alt || modifiers.meta);
    is_plain.then_some(modifiers.shift)
}

/// A pointer that does `action` away from every widget.
pub(super) fn elsewhere(action: PointerAction) -> Input {
    Input::Pointer(PointerEvent {
        action,
        point: NOWHERE,
        modifiers: Modifiers::default(),
    })
}

/// A press of Tab, or of Shift+Tab to go `back`.
fn tab_key(back: bool) -> Input {
    let tab = Key::Named(NamedKey::Tab);
    Input::Key(KeyEvent {
        key: tab.clone(),
        unmodified: tab,
        modifiers: Modifiers {
            shift: back,
            ..Modifiers::default()
        },
        state: KeyState::Pressed,
    })
}

/// A press of the key that selects all of a field's text.
fn select_all() -> Input {
    let a = Key::Character("a".into());
    let is_mac = Platform::current() == Platform::MacOs;
    Input::Key(KeyEvent {
        key: a.clone(),
        unmodified: a,
        modifiers: Modifiers {
            meta: is_mac,
            control: !is_mac,
            ..Modifiers::default()
        },
        state: KeyState::Pressed,
    })
}

/// The most widgets a page is searched for the nearest one.
const MOST_WIDGETS: usize = 1_000;

/// What the focus does once the edits of an input are made, since it goes by what they change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Follow {
    /// It selects the text of the field it went to, so typing takes the place of the new value.
    Select,
    /// It goes to the page that opened.
    Enter,
    /// It goes to the widget of the page nearest to this height, unless the one it was on stayed.
    Near(f32),
}

/// A press away from every widget, which sends what is typed in a field and takes its focus.
const PRESS: PointerAction = PointerAction::Pressed(Button::Primary);

impl SettingsUi {
    /// The parts the dialog shows now, in the order Tab goes through them.
    pub(super) fn parts(&self, env: SettingsEnv<'_>) -> Vec<Focus> {
        let has_form = self.shows_form();
        // Words alone have nothing to focus.
        let has_scopes = self
            .scopes(env)
            .is_some_and(|scopes| !scopes.is_only_words());
        let has_more = has_form && pages::advanced_fields(env.host, &self.page) > 0;
        let parts = [
            (true, Focus::Bar),
            (self.layout.sidebar.is_some(), Focus::Sidebar),
            (true, Focus::Header),
            (has_scopes, Focus::Scopes),
            (has_form, Focus::Form),
            (!has_form, Focus::Pane),
            (has_more, Focus::More),
        ];
        let shown = parts.into_iter().filter(|&(is_shown, _)| is_shown);
        shown.map(|(_, part)| part).collect()
    }

    /// Moves the focus with `input`, a Tab that goes `back` or not: on inside its part, or past the
    /// part's end to the next one with something to focus.
    ///
    /// While text is being composed the key is the input method's: moving the focus would throw
    /// away what isn't committed yet.
    pub(super) fn tab(&mut self, env: SettingsEnv<'_>, input: &Input, back: bool) -> Outcome {
        // The pointer stays where it is, whatever the inputs on the way say of it.
        let cursor = self.cursor;
        let outcome = self.tab_on(env, input, back);
        self.cursor = cursor;
        outcome
    }

    fn tab_on(&mut self, env: SettingsEnv<'_>, input: &Input, back: bool) -> Outcome {
        if self.is_composing() {
            return Outcome::consumed(false);
        }
        let (mut outcome, is_left) = self.tab_inside(env, input);
        if outcome.used && !is_left {
            return outcome;
        }
        // A lone field has nowhere inside its part to go, in the form too, so only this sends what
        // was typed in it.
        outcome.actions.extend(self.leave(env, self.focus));
        let mut parts = self.parts(env);
        if back {
            parts.reverse();
        }
        // From the part after this one, round to this one again.
        let here = parts.iter().position(|&part| part == self.focus);
        let (before, after) = parts.split_at(here.map_or(0, |here| here + 1));
        for &part in after.iter().chain(before) {
            outcome.actions.extend(self.leave(env, part));
            let entered = self.drive_part(env, input, part);
            outcome.actions.extend(entered.actions);
            if entered.used {
                self.focus = part;
                break;
            }
        }
        // Even with nothing to focus, Tab is no key for the window under the dialog.
        outcome.used = true;
        outcome.redraw = true;
        outcome
    }

    /// Does what the focus still has to do after the last input, now that its edits are made.
    pub(super) fn follow(&mut self, env: SettingsEnv<'_>) {
        match self.follow.take() {
            Some(Follow::Select) => self.select_text(env),
            Some(Follow::Enter) => {
                // The engine's form learns that it is part of a page when it first draws. Before
                // that a key would go to a title it doesn't show.
                drop(self.draw_form(env));
                self.enter_page(env);
            }
            Some(Follow::Near(y)) => self.go_near(env, y),
            None => {}
        }
    }

    /// Selects the text of the field with the focus, if it is one.
    pub(super) fn select_text(&mut self, env: SettingsEnv<'_>) {
        let cursor = self.cursor;
        let _selected = self.drive_part(env, &select_all(), self.focus);
        self.cursor = cursor;
    }

    /// Goes to the first widget of the page that is at `y` or lower, or to the last one above it. With
    /// none left the page has only words, so the focus goes to the header.
    fn go_near(&mut self, env: SettingsEnv<'_>, y: f32) {
        let tree = self.build_pane_view(&self.pane(), env, self.pane_area().height);
        if self.focused_at(env, &tree).is_some() {
            return;
        }
        let lengths = Lengths::from_theme(env.theme);
        self.pane_ui.set_focus(None);
        // Every widget with its height, as Tab goes through them once.
        let mut stops: Vec<(achart_ui::Key, f32)> = Vec::new();
        for _ in 0..MOST_WIDGETS {
            let tab = tab_key(false);
            drop(
                self.pane_ui
                    .input(&tree, &tab, &lengths, env.host.measurer()),
            );
            let at = self.focused_at(env, &tree);
            let Some(stop) = self.pane_ui.focus().zip(at.map(|at| at.y)) else {
                break;
            };
            if stops.iter().any(|(key, _)| *key == stop.0) {
                break;
            }
            stops.push(stop);
        }
        let below = stops.iter().find(|(_, height)| *height >= y);
        let nearest = below.or(stops.last()).map(|(key, _)| *key);
        self.pane_ui.set_focus(nearest);
        if !self.by_key() {
            self.rings = Rings::None;
        }
        if nearest.is_none() {
            self.focus = Focus::Header;
            self.header_ui.set_focus(None);
            self.step_on(env);
        }
    }

    /// Where the page's widget with the focus is in `tree`, or `None` if it isn't there.
    pub(super) fn focused_at(
        &mut self,
        env: SettingsEnv<'_>,
        tree: &Widget<'_, ChromeMessage>,
    ) -> Option<Rect> {
        let lengths = Lengths::from_theme(env.theme);
        let focus = self.pane_ui.focus()?;
        self.pane_ui
            .rect_of(tree, focus, &lengths, env.host.measurer())
    }

    /// Leaves the row of scopes, which has nothing to focus any more, for the page under it.
    pub(super) fn leave_scopes(&mut self, env: SettingsEnv<'_>) {
        self.scopes_ui.set_focus(None);
        self.enter_page(env);
    }

    /// Goes to the page: after a key to its first widget as Tab does, and after a press without a
    /// ring on it.
    fn enter_page(&mut self, env: SettingsEnv<'_>) {
        self.focus = if self.shows_form() {
            Focus::Form
        } else {
            Focus::Pane
        };
        if self.by_key() {
            self.step_on(env);
        }
    }

    /// Goes on to the next widget of the part with the focus, as Tab does inside it. Nothing is
    /// typed there, so there is nothing to send.
    pub(super) fn step_on(&mut self, env: SettingsEnv<'_>) {
        let step = tab_key(false);
        let cursor = self.cursor;
        let _stepped = self.drive_part(env, &step, self.focus);
        self.cursor = cursor;
    }

    /// Gives the Tab `input` to the part with the focus. Says what it did, and whether it went past
    /// the part's last widget, or its first with Shift.
    fn tab_inside(&mut self, env: SettingsEnv<'_>, input: &Input) -> (Outcome, bool) {
        let part = self.focus;
        let Some(ui) = self.ui_of(part) else {
            return self.tab_in_form(env, input);
        };
        let before = ui.clone();
        ui.set_focus(None);
        drop(self.drive_part(env, input, part));
        let end = self.focused_in(part);
        if let Some(ui) = self.ui_of(part) {
            *ui = before.clone();
        }
        let outcome = self.drive_part(env, input, part);
        let is_left = before.focus().is_some() && self.focused_in(part) == end;
        (outcome, is_left)
    }

    /// [`tab_inside`](Self::tab_inside) for the engine's form, which doesn't say which of its
    /// widgets has the focus. Two forms in the same state have it on the same one, so this never
    /// leaves the form too early. A Tab that changes nothing had only its one widget to go to, whose
    /// caret and typed text tell it from a form just entered.
    fn tab_in_form(&mut self, env: SettingsEnv<'_>, input: &Input) -> (Outcome, bool) {
        let before = self.screen.clone();
        // The pointer may be over a widget, which says nothing about the focus.
        let settle = elsewhere(PointerAction::Moved);
        drop(self.drive_form_input(env, &settle));
        let as_it_was = self.screen.clone();
        let _typed = self.leave(env, Focus::Form);
        drop(self.drive_form_input(env, &settle));
        let had_focus = self.screen != as_it_was;
        drop(self.drive_form_input(env, input));
        let end = std::mem::replace(&mut self.screen, before);

        let outcome = self.drive_form_input(env, input);
        let after = self.screen.clone();
        drop(self.drive_form_input(env, &settle));
        let is_left = had_focus
            && (self.screen == end || self.screen == as_it_was || self.is_at_end(env, input));
        self.screen = after;
        (outcome, is_left)
    }

    /// Whether the form's focus is where the Tab `input` takes it from no focus at all, as far as
    /// the form is now. A value refused on the way left a note under its field, which moved what
    /// a form that scrolls shows, so its copy from before the note is no match.
    fn is_at_end(&mut self, env: SettingsEnv<'_>, input: &Input) -> bool {
        let settle = elsewhere(PointerAction::Moved);
        let now = self.screen.clone();
        let _left = self.leave(env, Focus::Form);
        drop(self.drive_form_input(env, input));
        drop(self.drive_form_input(env, &settle));
        let end = std::mem::replace(&mut self.screen, now);
        // There and back, which scrolls to it in the form with the note.
        let back = direction(input).unwrap_or_default();
        drop(self.drive_form_input(env, &tab_key(!back)));
        drop(self.drive_form_input(env, input));
        drop(self.drive_form_input(env, &settle));
        self.screen == end
    }

    /// Takes the focus from the widgets of `part`, and returns the edits of what was typed there.
    pub(super) fn leave(&mut self, env: SettingsEnv<'_>, part: Focus) -> Vec<Action> {
        let mut actions = self.drive_part(env, &elsewhere(PRESS), part).actions;
        if let Some(ui) = self.ui_of(part) {
            ui.set_focus(None);
        } else {
            // The first press only closes an open list.
            actions.extend(self.drive_part(env, &elsewhere(PRESS), part).actions);
        }
        actions
    }

    /// Gives `input` to `part` where it was last drawn.
    pub(super) fn drive_part(
        &mut self,
        env: SettingsEnv<'_>,
        input: &Input,
        part: Focus,
    ) -> Outcome {
        let layout = self.layout;
        match part {
            Focus::Bar => self.drive_bar(env, input, layout.bar_content),
            Focus::Sidebar => layout.sidebar.map_or_else(Outcome::default, |side| {
                self.drive_sidebar(env, input, side)
            }),
            Focus::Header => self.drive_header(env, input, layout.header),
            Focus::Scopes => self.drive_scopes(env, input, layout.scopes),
            Focus::Form => self.drive_form_input(env, input),
            Focus::Pane => self.drive_pane(env, input, self.pane_area()),
            Focus::More => self
                .more_at
                .map_or_else(Outcome::default, |at| self.drive_more(env, input, at)),
        }
    }

    /// The widgets of `part`, or `None` for the form, which keeps its own.
    fn ui_of(&mut self, part: Focus) -> Option<&mut Ui> {
        match part {
            Focus::Bar => Some(&mut self.bar_ui),
            Focus::Sidebar => Some(&mut self.sidebar_ui),
            Focus::Header => Some(&mut self.header_ui),
            Focus::Scopes => Some(&mut self.scopes_ui),
            Focus::Form => None,
            Focus::Pane => Some(&mut self.pane_ui),
            Focus::More => Some(&mut self.more_ui),
        }
    }

    /// Whether text is being composed in the part with the focus.
    pub(super) fn is_composing(&mut self) -> bool {
        let in_form = self.form_composing;
        self.ui_of(self.focus)
            .map_or(in_form, |ui| ui.is_composing())
    }

    fn focused_in(&mut self, part: Focus) -> Option<achart_ui::Key> {
        self.ui_of(part).and_then(|ui| ui.focus())
    }
}
