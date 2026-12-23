//! Settings screen built on the engine's [`SettingsScreen`] forms and `achart-ui`
//! (`docs/SETTINGS.md`, #16).
//!
//! Opens either in Quick mode for one chart object (`ShellEffect::OpenSettings` with
//! [`View::Primary`]) or in Full mode (`primary+,` or "All settings"), showing navigation across
//! Search (with live in-place editing), Changed, App, This chart and All charts, plus "Why this
//! value?" provenance and an inline colour picker. Every change applies immediately via [`Action`],
//! which [`AChart`](crate::app::AChart) runs and pairs with an Undo toast.

pub(crate) mod appearance;
pub(crate) mod catalog;
mod layout;
pub(crate) mod search;
pub(crate) mod undo;
mod views;

use achart_core::{ChartId, Setting};
use achart_desktop::{
    Cursor, FormContext, FormEdit, FormFrame, Host, LayerTarget, LogicalSize, Preferences,
    SettingsScreen, Subject, TextArea, WindowKey,
};
use achart_draw::input::{Button, Input, Key, KeyState, NamedKey, PointerAction, TextEvent};
use achart_draw::theme::{LengthToken, Lengths, Theme};
use achart_draw::{Command, Point, Rect};
use achart_host::settings_schema::{FieldKind, SettingsSchema, ToSchema};
use achart_host::{SettingsForm, View};
use achart_ui::{Response, Ui, Widget};

use self::catalog::{
    bars_schema, changed_entries, chart_reset_plan, chart_subjects, default_target, display_name,
    input_schema, named_stack_labels, non_default_settings, plugin_schema, subject_title,
    why_entries,
};
use self::layout::{
    Layout, area_of, clipped_frame, contains, frame_commands, inset, local_input, to_cursor,
    translate_commands, translate_text_area,
};
use self::search::{Destination, search_fields};
use self::views::{
    ChromeMessage, FALLBACK_COLOUR_SETTING, HeaderMode, PluginEntry, SidebarData, changed_tree,
    colour_picker_tree, header_tree, search_tree, sidebar_tree, why_tree,
};

/// Which page the Settings screen currently shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    App,
    Changed,
    Plugin(String),
    Subject {
        subject: Subject,
        target: LayerTarget,
        view: View,
    },
}

/// Which setting a live edit or Reset acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditTarget {
    App { field: String },
    Plugin { plugin: String, field: String },
    Layer { target: LayerTarget, field: String },
}

/// Whether a live edit sets a new value or resets the setting.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    Set(Setting),
    Reset,
}

/// An action the Settings screen asks [`AChart`](crate::app::AChart) to carry out live.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Edit { target: EditTarget, change: Change },
    ResetChart(ChartId),
    Close,
}

/// Shared read-only context passed when drawing or routing events through [`SettingsUi`].
#[derive(Clone, Copy)]
pub(crate) struct SettingsEnv<'a> {
    pub(crate) host: &'a Host,
    pub(crate) preferences: &'a Preferences,
    pub(crate) theme: &'a Theme,
}

/// Parameters for opening Settings on one chart subject (`ShellEffect::OpenSettings`).
#[derive(Clone, Debug)]
pub(crate) struct SubjectOpen {
    pub(crate) window: WindowKey,
    pub(crate) subject: Subject,
    pub(crate) target: LayerTarget,
    pub(crate) view: View,
}

/// What one input or text event did to the Settings screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Outcome {
    pub(crate) actions: Vec<Action>,
    pub(crate) redraw: bool,
    pub(crate) used: bool,
}

impl Outcome {
    fn consumed(redraw: bool) -> Self {
        Self {
            actions: Vec::new(),
            redraw,
            used: true,
        }
    }
}

/// Which region of the Settings overlay owns keyboard and IME focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Form,
    Sidebar,
    Pane,
}

/// Single source of truth for what the right pane currently shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pane {
    App,
    Form,
    Colour(EditTarget),
    Search,
    Changed,
    Why(Subject),
}

/// Which hit region a pointer, wheel or touch event landed in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Region {
    Sidebar(Rect),
    Header(Rect),
    FormBody,
    ViewBody(Rect),
    DialogPadding,
}

/// The open Settings screen in one window.
#[derive(Debug)]
pub(crate) struct SettingsUi {
    /// Window hosting the overlay.
    pub(crate) window: WindowKey,
    /// Focused chart in `window` when Settings opened, if any.
    pub(crate) chart: Option<ChartId>,
    page: Page,
    /// Live search query typed in the sidebar.
    query: String,
    /// The text being typed in a field that commits on Enter, Done or losing the focus, such as a
    /// file name. Escape drops it.
    draft: Option<(EditTarget, String)>,
    /// Whether a chart subject shows "Why this value?" instead of its form.
    why: bool,
    /// Setting target whose inline colour picker is open, if any.
    colour_pick: Option<EditTarget>,
    /// Whether keyboard and IME text route to the engine [`SettingsScreen`] or the chrome.
    focus: Focus,
    screen: SettingsScreen,
    sidebar_ui: Ui,
    header_ui: Ui,
    pane_ui: Ui,
    layout: Layout,
    cursor: Cursor,
    text_area: Option<TextArea>,
}

impl SettingsUi {
    /// Opens Full Settings in `window`, starting on the App page.
    #[must_use]
    pub(crate) fn open_full(window: WindowKey, chart: Option<ChartId>) -> Self {
        Self::new(window, chart, Page::App)
    }

    /// Opens Full Settings in `window` on your defaults for `plugin`, its All charts page.
    #[must_use]
    pub(crate) fn open_plugin(window: WindowKey, chart: Option<ChartId>, plugin: &str) -> Self {
        Self::new(window, chart, Page::Plugin(plugin.to_owned()))
    }

    /// Opens Settings for `open.subject` at `open.target` in `open.view` (`View::Primary` opens in
    /// Quick mode; `View::Full` opens in Full mode).
    #[must_use]
    pub(crate) fn open_subject(open: SubjectOpen, chart: Option<ChartId>) -> Self {
        Self::new(
            open.window,
            chart,
            Page::Subject {
                subject: open.subject,
                target: open.target,
                view: open.view,
            },
        )
    }

    fn new(window: WindowKey, chart: Option<ChartId>, page: Page) -> Self {
        Self {
            window,
            chart,
            focus: if page == Page::App {
                Focus::Pane
            } else {
                Focus::Form
            },
            page,
            query: String::new(),
            draft: None,
            why: false,
            colour_pick: None,
            screen: SettingsScreen::new(),
            sidebar_ui: Ui::new(),
            header_ui: Ui::new(),
            pane_ui: Ui::new(),
            layout: Layout::default(),
            cursor: Cursor::Arrow,
            text_area: None,
        }
    }

    /// Current page shown by the screen.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn page(&self) -> &Page {
        &self.page
    }

    /// The columns the open form offers for `field`.
    #[cfg(test)]
    pub(crate) fn form_columns(&mut self, host: &Host, field: &str) -> Vec<String> {
        let preferences = crate::preferences::of(host);
        let columns = self.with_form_context(host, preferences, |_, context| {
            let mut entries = context
                .form
                .sections
                .iter()
                .flat_map(|section| &section.entries);
            let entry = entries.find(|entry| entry.field.name == field);
            entry.map(|entry| entry.columns.iter().map(|&name| name.to_owned()).collect())
        });
        columns.flatten().unwrap_or_default()
    }

    /// Whether the screen is in single-pane Quick mode (derived from `View::Primary`).
    #[must_use]
    pub(crate) fn is_quick(&self) -> bool {
        matches!(
            self.page,
            Page::Subject {
                view: View::Primary,
                ..
            }
        )
    }

    /// Current pointer cursor over the Settings screen.
    #[must_use]
    pub(crate) const fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Focused text field and caret in window pixels for IME positioning.
    #[must_use]
    pub(crate) fn text_area(&self) -> Option<TextArea> {
        self.text_area
    }

    /// Resolves which pane is currently active in precedence order.
    fn pane(&self) -> Pane {
        if let Some(target) = &self.colour_pick {
            return Pane::Colour(target.clone());
        }
        if !self.query.is_empty() {
            return Pane::Search;
        }
        match &self.page {
            Page::Changed => Pane::Changed,
            Page::Subject { subject, .. } if self.why => Pane::Why(*subject),
            Page::App => Pane::App,
            Page::Plugin(_) | Page::Subject { .. } => Pane::Form,
        }
    }

    fn shows_form(&self) -> bool {
        self.pane() == Pane::Form
    }

    /// Draws the Settings overlay in `size` with `env`.
    pub(crate) fn draw(&mut self, env: SettingsEnv<'_>, size: LogicalSize<u32>) -> Vec<Command> {
        self.layout = Layout::compute(env.theme, size, self.is_quick());
        let lengths = Lengths::from_theme(env.theme);
        let mut commands = frame_commands(self.layout);
        let mut text_area = self.draw_sidebar(env, &lengths, &mut commands);
        self.draw_header(env, &lengths, &mut commands);
        if let Some(body_area) = self.draw_body(env, &lengths, &mut commands) {
            text_area = Some(body_area);
        }
        self.text_area = text_area;
        commands
    }

    fn draw_sidebar(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Option<TextArea> {
        let side = self.layout.sidebar?;
        let tree = self.build_sidebar(env.host, env.preferences, side.height);
        let frame = self.sidebar_ui.view(
            &tree,
            area_of(side, self.focus == Focus::Sidebar),
            lengths,
            env.host.measurer(),
        );
        commands.extend(clipped_frame(side, frame.commands, frame.popover));
        (self.focus == Focus::Sidebar)
            .then_some(frame.text_area)
            .flatten()
            .map(|area| ui_text_area(area, side))
    }

    fn draw_header(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) {
        let header = self.layout.header;
        let tree = self.build_header(env.host);
        let frame =
            self.header_ui
                .view(&tree, area_of(header, false), lengths, env.host.measurer());
        commands.extend(clipped_frame(header, frame.commands, frame.popover));
    }

    fn draw_body(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Option<TextArea> {
        let pane = self.pane();
        if pane == Pane::Form {
            let form_frame = self.draw_form(env)?;
            let body = self.layout.body;
            commands.extend(translate_commands(form_frame.commands, body.x, body.y));
            return (self.focus == Focus::Form)
                .then_some(form_frame.text_area)
                .flatten()
                .map(|area| translate_text_area(area, body.x, body.y));
        }
        let area = self.view_body_rect(env.theme);
        let tree = self.build_pane_view(&pane, env.host, env.preferences, area.height);
        let frame = self.pane_ui.view(
            &tree,
            area_of(area, self.focus == Focus::Pane),
            lengths,
            env.host.measurer(),
        );
        commands.extend(clipped_frame(area, frame.commands, frame.popover));
        (self.focus == Focus::Pane)
            .then_some(frame.text_area)
            .flatten()
            .map(|text_area| ui_text_area(text_area, area))
    }

    /// Routes one input event (pointer, wheel, touch or key) through the Settings screen.
    pub(crate) fn input(
        &mut self,
        env: SettingsEnv<'_>,
        input: &Input,
        size: LogicalSize<u32>,
    ) -> Outcome {
        self.layout = Layout::compute(env.theme, size, self.is_quick());
        if is_escape(input) && self.draft.take().is_some() {
            return Outcome::consumed(true);
        }
        let (draft, field) = (self.draft.clone(), self.pane_ui.focus());
        let mut outcome = self.route_input(env, input);
        let left = self.focus != Focus::Pane
            || self.pane_ui.focus() != field
            || outcome.actions.contains(&Action::Close);
        // An input that sent the text or typed more of it changed the draft.
        if left && draft.is_some() && self.draft == draft {
            let committed = self.commit_draft(env.preferences);
            outcome.actions.splice(0..0, committed);
            outcome.redraw = true;
        }
        outcome
    }

    /// Takes the draft of a field that lost the focus, and returns its edit unless it holds the
    /// text already saved.
    fn commit_draft(&mut self, preferences: &Preferences) -> Option<Action> {
        let (target, text) = self.draft.take()?;
        // Sending Custom theme its own empty text would reset a bundled theme.
        if let EditTarget::App { field } = &target
            && let Some(Setting::Str(saved)) = appearance::app_fields(preferences).1.get(field)
            && saved == text.trim()
        {
            return None;
        }
        let change = Change::Set(Setting::Str(text));
        Some(Action::Edit { target, change })
    }

    fn route_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Outcome {
        if is_escape(input) && self.colour_pick.is_some() {
            self.colour_pick = None;
            return Outcome::consumed(true);
        }
        if let Input::Pointer(event) = input
            && is_primary_press(input)
            && !contains(self.layout.dialog, event.point)
        {
            return Outcome {
                actions: vec![Action::Close],
                redraw: true,
                used: true,
            };
        }
        if let Some(point) = event_point(input) {
            return self.pointed_input(env, input, point);
        }
        self.key_input(env, input)
    }

    /// Routes committed or preedit IME text to the focused field (engine form, active pane or
    /// sidebar search field).
    pub(crate) fn text(&mut self, env: SettingsEnv<'_>, event: &TextEvent) -> Outcome {
        if self.shows_form() && self.focus == Focus::Form {
            let mut outcome = Outcome::default();
            let edits = self.with_form_context(env.host, env.preferences, |screen, context| {
                let response = screen.text(context, event, env.theme, env.host.measurer());
                outcome.redraw = response.redraw;
                outcome.used = response.used;
                (response.cursor, response.edits)
            });
            if let Some((cursor, edits)) = edits {
                self.cursor = cursor;
                self.apply_form_edits(env.host, edits, &mut outcome);
            }
            return outcome;
        }
        let lengths = Lengths::from_theme(env.theme);
        if !self.shows_form() && self.focus == Focus::Pane {
            let pane = self.pane();
            let area = self.view_body_rect(env.theme);
            let tree = self.build_pane_view(&pane, env.host, env.preferences, area.height);
            let response = self
                .pane_ui
                .text(&tree, event, &lengths, env.host.measurer());
            return self.chrome_outcome(env.host, response);
        }
        let Some(side) = self.layout.sidebar else {
            return Outcome::default();
        };
        let tree = self.build_sidebar(env.host, env.preferences, side.height);
        let response = self
            .sidebar_ui
            .text(&tree, event, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn pointed_input(&mut self, env: SettingsEnv<'_>, input: &Input, point: Point) -> Outcome {
        let region = self.region_at(point, env.theme);
        if is_primary_press(input) {
            self.focus = match region {
                Region::FormBody => Focus::Form,
                Region::ViewBody(_) => Focus::Pane,
                Region::Sidebar(_) | Region::Header(_) | Region::DialogPadding => Focus::Sidebar,
            };
        }
        match region {
            Region::Sidebar(rect) => self.drive_sidebar(env, input, rect),
            Region::Header(rect) => self.drive_header(env, input, rect),
            Region::FormBody => self.drive_form_input(env, input),
            Region::ViewBody(rect) => self.drive_pane(env, input, rect),
            // Clicks on padding inside the dialog frame stay trapped in the overlay.
            Region::DialogPadding => Outcome::consumed(false),
        }
    }

    fn view_body_rect(&self, theme: &Theme) -> Rect {
        inset(self.layout.body, theme.length(LengthToken::MediumSpace))
    }

    fn region_at(&self, point: Point, theme: &Theme) -> Region {
        if let Some(side) = self.layout.sidebar
            && contains(side, point)
        {
            return Region::Sidebar(side);
        }
        if contains(self.layout.header, point) {
            return Region::Header(self.layout.header);
        }
        if contains(self.layout.body, point) {
            return if self.shows_form() {
                Region::FormBody
            } else {
                Region::ViewBody(self.view_body_rect(theme))
            };
        }
        Region::DialogPadding
    }

    fn key_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Outcome {
        if self.shows_form() && self.focus == Focus::Form {
            return self.drive_form_input(env, input);
        }
        let mut outcome = if !self.shows_form() && self.focus == Focus::Pane {
            let area = self.view_body_rect(env.theme);
            self.drive_pane(env, input, area)
        } else if let Some(side) = self.layout.sidebar {
            self.drive_sidebar(env, input, side)
        } else {
            Outcome::default()
        };
        if !outcome.used && is_escape(input) {
            if self.query.is_empty() {
                outcome.actions.push(Action::Close);
            } else {
                self.query.clear();
            }
            outcome.redraw = true;
            outcome.used = true;
        }
        outcome
    }

    fn drive_sidebar(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let tree = self.build_sidebar(env.host, env.preferences, rect.height);
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .sidebar_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn drive_header(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let tree = self.build_header(env.host);
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .header_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn drive_pane(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let pane = self.pane();
        let tree = self.build_pane_view(&pane, env.host, env.preferences, rect.height);
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .pane_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn chrome_outcome(&mut self, host: &Host, response: Response<ChromeMessage>) -> Outcome {
        self.cursor = to_cursor(response.cursor);
        let mut outcome = Outcome {
            redraw: response.redraw,
            used: response.used,
            ..Outcome::default()
        };
        self.apply_chrome_messages(host, response.messages, &mut outcome);
        outcome
    }

    fn drive_form_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Outcome {
        let local = local_input(input, self.layout.body.x, self.layout.body.y);
        let mut outcome = Outcome::default();
        let edits = self.with_form_context(env.host, env.preferences, |screen, context| {
            let response = screen.input(context, &local, env.theme, env.host.measurer());
            outcome.redraw = response.redraw;
            outcome.used = response.used;
            (response.cursor, response.edits)
        });
        if let Some((cursor, edits)) = edits {
            self.cursor = cursor;
            self.apply_form_edits(env.host, edits, &mut outcome);
        }
        outcome
    }

    fn draw_form(&mut self, env: SettingsEnv<'_>) -> Option<FormFrame> {
        let size = self.layout.body_size();
        self.with_form_context(env.host, env.preferences, |screen, context| {
            screen.draw(context, env.theme, size, env.host.measurer())
        })
    }

    fn with_form_context<R>(
        &mut self,
        host: &Host,
        preferences: &Preferences,
        run: impl FnOnce(&mut SettingsScreen, &FormContext<'_>) -> R,
    ) -> Option<R> {
        match &self.page {
            Page::Plugin(id) => {
                let schema = plugin_schema(host, id)?;
                let changed = non_default_settings(schema, &preferences.plugin(id, schema));
                let form = SettingsForm::new_for(
                    schema,
                    &changed,
                    bars_schema(host, self.chart),
                    Some(id),
                );
                let title = display_name(host, id);
                let context = FormContext {
                    form: &form,
                    title: &title,
                    targets: &[],
                    target: 0,
                };
                Some(run(&mut self.screen, &context))
            }
            Page::Subject {
                subject,
                target,
                view,
            } => {
                let stack = host.settings_stack(*subject).ok()?;
                let labels = named_stack_labels(host, &stack);
                let target_index = stack.iter().position(|entry| entry == target).unwrap_or(0);
                let active = stack.get(target_index)?;
                let input = input_schema(host, *subject);
                let form = host.settings_form(*subject, active, *view, input).ok()?;
                let title = subject_title(host, *subject);
                let context = FormContext {
                    form: &form,
                    title: &title,
                    targets: &labels,
                    target: target_index,
                };
                Some(run(&mut self.screen, &context))
            }
            Page::Changed | Page::App => None,
        }
    }

    fn apply_form_edits(&mut self, host: &Host, edits: Vec<FormEdit>, outcome: &mut Outcome) {
        for edit in edits {
            match edit {
                FormEdit::Set { field, value } => {
                    if let Some(target) = self.page_edit_target(field) {
                        outcome.actions.push(Action::Edit {
                            target,
                            change: Change::Set(value),
                        });
                        outcome.redraw = true;
                    }
                }
                FormEdit::Reset { field } => {
                    if let Some(target) = self.page_edit_target(field) {
                        outcome.actions.push(Action::Edit {
                            target,
                            change: Change::Reset,
                        });
                        outcome.redraw = true;
                    }
                }
                FormEdit::Target(index) => {
                    if let Page::Subject {
                        subject, target, ..
                    } = &mut self.page
                        && let Ok(stack) = host.settings_stack(*subject)
                        && let Some(chosen) = stack.get(index)
                    {
                        *target = chosen.clone();
                        outcome.redraw = true;
                    }
                }
                FormEdit::PickColour { field } => {
                    self.colour_pick = self.page_edit_target(field);
                    outcome.redraw = true;
                }
                FormEdit::Close => {
                    outcome.actions.push(Action::Close);
                    outcome.redraw = true;
                }
            }
        }
    }

    /// Maps a field name on the active form page to its [`EditTarget`]. Returns `None` on
    /// [`Page::Changed`], which has no form.
    fn page_edit_target(&self, field: String) -> Option<EditTarget> {
        match &self.page {
            Page::App => Some(EditTarget::App { field }),
            Page::Plugin(plugin) => Some(EditTarget::Plugin {
                plugin: plugin.clone(),
                field,
            }),
            Page::Subject { target, .. } => Some(EditTarget::Layer {
                target: target.clone(),
                field,
            }),
            Page::Changed => None,
        }
    }

    fn apply_chrome_messages(
        &mut self,
        host: &Host,
        messages: Vec<ChromeMessage>,
        outcome: &mut Outcome,
    ) {
        for message in messages {
            outcome.redraw = true;
            self.draft = None;
            match message {
                ChromeMessage::Draft { target, text } => self.draft = Some((target, text)),
                ChromeMessage::Search(query) => {
                    self.query = query;
                    self.colour_pick = None;
                }
                ChromeMessage::ClearSearch => self.query.clear(),
                ChromeMessage::UseNearest(term) => self.query = term,
                ChromeMessage::SelectChanged => self.switch_page(Page::Changed),
                ChromeMessage::Open(destination) => self.open_destination(host, destination),
                ChromeMessage::ExpandFull => {
                    if let Page::Subject { view, .. } = &mut self.page {
                        *view = View::Full;
                    }
                }
                ChromeMessage::SetWhy(why) => {
                    self.why = why;
                    self.colour_pick = None;
                }
                ChromeMessage::Reset(target) => outcome.actions.push(Action::Edit {
                    target,
                    change: Change::Reset,
                }),
                ChromeMessage::ResetChart(chart) => outcome.actions.push(Action::ResetChart(chart)),
                ChromeMessage::EditSearch { target, value } => {
                    outcome.actions.push(Action::Edit {
                        target,
                        change: Change::Set(value),
                    });
                }
                ChromeMessage::PickSearchColour { target } => self.colour_pick = Some(target),
                ChromeMessage::PickColourValue(value) => {
                    if let Some(target) = self.colour_pick.take() {
                        outcome.actions.push(Action::Edit {
                            target,
                            change: Change::Set(Setting::Str(value)),
                        });
                    }
                }
                ChromeMessage::CancelColour => self.colour_pick = None,
                ChromeMessage::Close => outcome.actions.push(Action::Close),
            }
        }
    }

    pub(crate) fn open_destination(&mut self, host: &Host, destination: Destination) {
        match destination {
            Destination::App => self.switch_page(Page::App),
            Destination::Plugin(plugin) => self.switch_page(Page::Plugin(plugin)),
            Destination::Subject(subject) => self.open_chart_subject(host, subject),
        }
    }

    fn switch_page(&mut self, page: Page) {
        self.page = page;
        self.query.clear();
        self.why = false;
        self.colour_pick = None;
        self.screen = SettingsScreen::new();
    }

    fn open_chart_subject(&mut self, host: &Host, subject: Subject) {
        if let Ok(stack) = host.settings_stack(subject)
            && let Some(target) = default_target(&stack, subject)
        {
            self.switch_page(Page::Subject {
                subject,
                target,
                view: View::Full,
            });
        }
    }

    fn build_sidebar(
        &self,
        host: &Host,
        preferences: &Preferences,
        height: f32,
    ) -> Widget<'static, ChromeMessage> {
        let subjects = self
            .chart
            .map_or_else(Vec::new, |chart| chart_subjects(host, chart));
        let plugins: Vec<PluginEntry> = host
            .settings_schemas()
            .map(|(id, _)| PluginEntry {
                id: id.to_owned(),
                name: display_name(host, id),
            })
            .collect();
        let changed_count = changed_entries(host, preferences, self.chart).total();
        sidebar_tree(&SidebarData {
            query: &self.query,
            changed_count,
            page: &self.page,
            subjects: &subjects,
            plugins: &plugins,
            height,
        })
    }

    fn build_header(&self, host: &Host) -> Widget<'static, ChromeMessage> {
        let mode = if self.is_quick() {
            HeaderMode::Quick
        } else {
            match self.pane() {
                Pane::Search => HeaderMode::Search,
                Pane::Changed => {
                    let resettable_chart = self
                        .chart
                        .filter(|&chart| !chart_reset_plan(host, chart).targets.is_empty());
                    HeaderMode::Changed { resettable_chart }
                }
                Pane::Why(_) => HeaderMode::Subject { why: true },
                Pane::App | Pane::Form | Pane::Colour(_) => match &self.page {
                    Page::Subject { .. } => HeaderMode::Subject { why: false },
                    Page::App | Page::Plugin(_) | Page::Changed => HeaderMode::Plain,
                },
            }
        };
        header_tree(mode)
    }

    fn build_pane_view(
        &self,
        pane: &Pane,
        host: &Host,
        preferences: &Preferences,
        height: f32,
    ) -> Widget<'static, ChromeMessage> {
        match pane {
            Pane::App => views::app_tree(preferences, height, self.draft.as_ref()),
            Pane::Colour(target) => {
                let (label, default_colour) = colour_field_info(host, target);
                colour_picker_tree(&label, &default_colour, height)
            }
            Pane::Search => {
                let results = search_fields(host, preferences, self.chart, &self.query);
                search_tree(&results, height, self.draft.as_ref())
            }
            Pane::Changed | Pane::Form => {
                let groups = changed_entries(host, preferences, self.chart);
                changed_tree(&groups, height)
            }
            Pane::Why(subject) => {
                let title = subject_title(host, *subject);
                let entries = why_entries(host, *subject);
                why_tree(&title, &entries, height)
            }
        }
    }
}

/// Label and default colour setting string for `target`.
fn colour_field_info(host: &Host, target: &EditTarget) -> (String, String) {
    let from_schema = |schema: &SettingsSchema, field_name: &str| {
        let field = schema.field(field_name)?;
        let default = match &field.kind {
            FieldKind::Colour { default } => default.clone(),
            FieldKind::Int { .. }
            | FieldKind::F64 { .. }
            | FieldKind::Bool { .. }
            | FieldKind::Text { .. }
            | FieldKind::Choice { .. }
            | FieldKind::LineStyle { .. }
            | FieldKind::Column { .. } => String::new(),
        };
        Some((field.label.clone(), default))
    };
    let (field_name, found) = match target {
        EditTarget::App { field } => (
            field.as_str(),
            from_schema(&crate::SETTINGS.to_schema(), field),
        ),
        EditTarget::Plugin { plugin, field } => (
            field.as_str(),
            plugin_schema(host, plugin).and_then(|schema| from_schema(schema, field)),
        ),
        EditTarget::Layer { target, field } => (
            field.as_str(),
            plugin_schema(host, &target.plugin).and_then(|schema| from_schema(schema, field)),
        ),
    };
    found.unwrap_or_else(|| (field_name.to_owned(), FALLBACK_COLOUR_SETTING.to_owned()))
}

fn ui_text_area(area: achart_ui::TextArea, origin: Rect) -> TextArea {
    translate_text_area(
        TextArea {
            field: area.field,
            caret: area.caret,
        },
        origin.x,
        origin.y,
    )
}

fn event_point(input: &Input) -> Option<Point> {
    match *input {
        Input::Pointer(event) => Some(event.point),
        Input::Wheel(event) => Some(event.point),
        Input::Touch(event) => Some(event.point),
        Input::Key(_) => None,
    }
}

fn is_escape(input: &Input) -> bool {
    matches!(
        input,
        Input::Key(event) if event.key == Key::Named(NamedKey::Escape)
            && event.state == KeyState::Pressed
    )
}

fn is_primary_press(input: &Input) -> bool {
    matches!(
        input,
        Input::Pointer(event) if event.action == PointerAction::Pressed(Button::Primary)
    )
}

#[cfg(test)]
mod tests;
