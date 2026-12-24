//! Settings screen built on the engine's [`SettingsScreen`] forms and `achart-ui`
//! (`docs/SETTINGS.md`, #16).
//!
//! Opens either in Quick mode for one chart object (`ShellEffect::OpenSettings` with
//! [`View::Primary`]) or in Full mode (`primary+,` or "All settings"), whose navigation has
//! Search (with live in-place editing), Changed, Appearance and a page for each plugin, plus "Why
//! this value?" provenance and the engine's colour picker. Every change applies immediately via [`Action`],
//! which [`AChart`](crate::app::AChart) runs and pairs with an Undo toast.

pub(crate) mod appearance;
pub(crate) mod catalog;
mod layout;
mod origin;
pub(crate) mod pages;
mod preview;
pub(crate) mod search;
mod sidebar;
mod tab;
pub(crate) mod undo;
mod views;

use achart_chart::{ChartError, ChartView};
use achart_core::{ChartId, NodeId, Setting};
use achart_desktop::{
    ColourPicker, Cursor, FormContext, FormEdit, FormFrame, Host, LayerTarget, LogicalSize,
    PickerColours, PickerResponse, Preferences, SettingsScreen, Subject, TextArea, WindowKey,
};
use achart_draw::input::{Button, Input, Key, KeyState, NamedKey, PointerAction, TextEvent};
use achart_draw::theme::{LengthToken, Lengths, Theme};
use achart_draw::{Command, Point, Rect};
use achart_host::{SettingsForm, View};
use achart_ui::{CardPlace, Response, Ui, Widget};
use achart_view::Chart;

use self::appearance::{AppChoices, app_fields};
use self::catalog::{
    ChangedIn, bars_schema, changed_entries, chart_reset_plan, default_target, display_name,
    input_schema, non_default_settings, plugin_schema, subject_title,
};
pub(crate) use self::layout::ShellBars;
use self::layout::{
    Layout, Room, Shape, area_of, clipped_frame, contains, filled, frame_commands, local_input,
    to_cursor, track_end, translate_text_area,
};
pub(crate) use self::origin::Move;
use self::origin::{ObjectPage, Origin, OriginCard};
use self::pages::Scopes;
use self::preview::Preview;
use self::search::{Destination, SearchHit, search_fields};
use self::sidebar::nav_ui;
use self::tab::Follow;
use self::views::{
    CHANGED_FILTER, ChromeMessage, HeaderMode, REMOVE_BUTTON, RESET_CHART_BUTTON, RESET_PAGE,
    SCOPE_MENU, SCOPE_SWITCH, app_dot, bar_tree, changed_tree, done_key, header_tree, more_tree,
    origin_tree, preview_title, scopes_tree, search_control_key, search_tree, why_tree,
};

/// The name of the app's own page.
const APP_PAGE: &str = "Appearance";
/// A point that is on no part of any window.
const NOWHERE: Point = Point {
    x: f32::MIN,
    y: f32::MIN,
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

impl Page {
    /// The plugin whose settings the page shows, if it is about one.
    fn plugin(&self) -> Option<&str> {
        match self {
            Self::App | Self::Changed => None,
            Self::Plugin(plugin) => Some(plugin),
            Self::Subject { target, .. } => Some(&target.plugin),
        }
    }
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
    Edit {
        target: EditTarget,
        change: Change,
    },
    /// Moves a value to other charts, from its dot's card.
    Move(Move),
    ResetChart(ChartId),
    /// Empties a layer: every value a page changes.
    ResetLayer(LayerTarget),
    /// Takes an indicator off the chart, with those that read it.
    RemoveIndicator(NodeId),
    Close,
}

/// Shared read-only context passed when drawing or routing events through [`SettingsUi`].
#[derive(Clone, Copy)]
pub(crate) struct SettingsEnv<'a> {
    pub(crate) host: &'a Host,
    pub(crate) preferences: &'a Preferences,
    pub(crate) theme: &'a Theme,
    pub(crate) choices: &'a AppChoices,
    /// The shell's bars in the window.
    pub(crate) bars: ShellBars,
}

impl<'a> SettingsEnv<'a> {
    /// What the screen reads from `host`, with the preferences it holds.
    pub(crate) fn new(
        host: &'a Host,
        theme: &'a Theme,
        choices: &'a AppChoices,
        bars: ShellBars,
    ) -> Self {
        Self {
            host,
            preferences: crate::preferences::of(host),
            theme,
            choices,
            bars,
        }
    }

    /// The window of `size` the dialog is in.
    fn room(self, size: LogicalSize<u32>) -> Room {
        Room {
            size,
            bars: self.bars,
        }
    }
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
    Bar,
    Header,
    Form,
    /// The row that says whose values a plugin's page changes.
    Scopes,
    /// The button that shows the advanced fields.
    More,
    Sidebar,
    Pane,
}

/// Single source of truth for what the right pane currently shows.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pane {
    App,
    Form,
    Search,
    Changed,
    Why,
}

/// Where the focus shows its ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rings {
    /// In every part, after a key.
    All,
    /// After a press, in the form, the search field and the pages without a form. The other parts
    /// already show what the press did.
    Pressed,
    /// Nowhere, after a press that left the focus on a control it wasn't on.
    None,
}

/// Which hit region a pointer, wheel or touch event landed in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Region {
    Bar(Rect),
    Sidebar(Rect),
    Header(Rect),
    Scopes(Rect),
    More(Rect),
    FormBody,
    ViewBody(Rect),
    DialogPadding,
}

impl Region {
    /// The part of the dialog it is, if it's one.
    fn part(self) -> Option<Focus> {
        match self {
            Self::Bar(_) => Some(Focus::Bar),
            Self::Sidebar(_) => Some(Focus::Sidebar),
            Self::Header(_) => Some(Focus::Header),
            Self::Scopes(_) => Some(Focus::Scopes),
            Self::More(_) => Some(Focus::More),
            Self::FormBody => Some(Focus::Form),
            Self::ViewBody(_) => Some(Focus::Pane),
            Self::DialogPadding => None,
        }
    }
}

/// The open Settings screen in one window.
#[derive(Debug)]
pub(crate) struct SettingsUi {
    /// Window hosting the overlay.
    pub(crate) window: WindowKey,
    /// Focused chart in `window` when Settings opened, if any.
    pub(crate) chart: Option<ChartId>,
    page: Page,
    /// The object whose page this one was opened from, which This chart leads back to.
    from: Option<Subject>,
    /// Live search query typed in the sidebar.
    query: String,
    /// The text being typed in a field that commits on Enter, Done or losing the focus, such as a
    /// file name. Escape drops it.
    draft: Option<(EditTarget, String)>,
    /// Whether a chart subject shows "Why this value?" instead of its form.
    why: bool,
    /// The field whose "Why this value?" row is open, if any.
    why_open: Option<String>,
    /// What Changed shows, or `None` for everything.
    changed_only: Option<ChangedIn>,
    /// The colour picker of a setting in Search, while it's open. It takes every event.
    colour_pick: Option<(EditTarget, ColourPicker)>,
    /// The card that says where a value was set, while it's open. It takes every event.
    origin: Option<OriginCard>,
    /// Whether keyboard and IME text route to the engine [`SettingsScreen`] or the chrome.
    focus: Focus,
    screen: SettingsScreen,
    bar_ui: Ui,
    sidebar_ui: Ui,
    header_ui: Ui,
    scopes_ui: Ui,
    more_ui: Ui,
    /// The height the Quick panel's form took when last drawn, which the panel fits.
    form_height: Option<f32>,
    pane_ui: Ui,
    /// The preview's chart, once it was drawn.
    preview: Option<Preview>,
    preview_ui: Ui,
    layout: Layout,
    cursor: Cursor,
    text_area: Option<TextArea>,
    /// Where the pane's open dropdown is, in the window. It may reach past the dialog.
    popover: Option<Rect>,
    /// Where the menu of rules is while it's open, in the window. It may reach past the dialog.
    scopes_list: Option<Rect>,
    /// Where the button that shows the advanced fields was last drawn, under a form that has any.
    more_at: Option<Rect>,
    /// The part of the dialog the pointer is on.
    pointed: Option<Focus>,
    /// Where the focus shows, after the last input.
    rings: Rings,
    /// Whether an input method is composing text in the form, whose widgets are the engine's. A
    /// press and another page end that without a text event.
    form_composing: bool,
    /// What the focus does once the edits of the last input are made.
    follow: Option<Follow>,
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
            from: None,
            query: String::new(),
            draft: None,
            why: false,
            why_open: None,
            changed_only: None,
            colour_pick: None,
            origin: None,
            screen: SettingsScreen::new(),
            bar_ui: Ui::new(),
            sidebar_ui: nav_ui(),
            header_ui: Ui::new(),
            scopes_ui: Ui::new(),
            more_ui: Ui::new(),
            form_height: None,
            pane_ui: Ui::new(),
            preview: None,
            preview_ui: Ui::new(),
            layout: Layout::default(),
            cursor: Cursor::Arrow,
            text_area: None,
            popover: None,
            scopes_list: None,
            more_at: None,
            pointed: None,
            rings: Rings::Pressed,
            form_composing: false,
            follow: None,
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
        if !self.query.is_empty() {
            return Pane::Search;
        }
        match &self.page {
            Page::Changed => Pane::Changed,
            Page::Plugin(_) | Page::Subject { .. } if self.why => Pane::Why,
            Page::App => Pane::App,
            Page::Plugin(_) | Page::Subject { .. } => Pane::Form,
        }
    }

    fn shows_form(&self) -> bool {
        self.pane() == Pane::Form
    }

    /// Where the page's content goes when it isn't a form.
    fn pane_area(&self) -> Rect {
        match self.pane() {
            Pane::App | Pane::Form => self.layout.fields,
            Pane::Why => self.layout.table,
            Pane::Search | Pane::Changed => self.layout.pane,
        }
    }

    /// The chart the page's preview draws and where in a window of `size`, if it has one.
    pub(crate) fn preview(
        &self,
        env: SettingsEnv<'_>,
        size: LogicalSize<u32>,
    ) -> Option<(ChartId, Rect)> {
        let layout = Layout::compute(env.theme, env.room(size), self.shape(env));
        let (_, chart) = layout.preview_parts(env.theme)?;
        Some((self.chart?, chart))
    }

    /// Draws `chart` in `rect` of the window, as [`preview`](Self::preview) says, for the next
    /// [`draw`](Self::draw) to show. `view` is the window's own view of the chart.
    pub(crate) fn draw_preview(
        &mut self,
        host: &mut Host,
        (view, id, chart): (&ChartView, ChartId, &Chart),
        rect: Rect,
        theme: &Theme,
    ) -> Result<(), ChartError> {
        let preview = self.preview.get_or_insert_with(|| Preview::new(view));
        preview.draw(host, (id, chart), rect, theme)
    }

    /// Draws the Settings overlay in `size` with `env`.
    pub(crate) fn draw(&mut self, env: SettingsEnv<'_>, size: LogicalSize<u32>) -> Vec<Command> {
        self.layout = Layout::compute(env.theme, env.room(size), self.shape(env));
        self.follow(env);
        if self.is_quick() {
            self.fit_form(env, size);
        }
        let lengths = Lengths::from_theme(env.theme);
        let mut commands = frame_commands(self.layout);
        self.draw_preview_column(env, &lengths, &mut commands);
        self.draw_bar(env, &lengths, &mut commands);
        let mut text_area = self.draw_sidebar(env, &lengths, &mut commands);
        self.draw_header(env, &lengths, &mut commands);
        if let Some(body_area) = self.draw_body(env, &lengths, &mut commands) {
            text_area = Some(body_area);
        }
        self.draw_origin(env, &lengths, &mut commands);
        if self.colour_pick.is_some() {
            text_area = self.draw_colour_pick(env, &lengths, &mut commands);
        }
        self.text_area = text_area;
        commands
    }

    /// Draws the card of a changed value over everything else. It closes once nothing
    /// sets the value any more.
    fn draw_origin(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) {
        let origin = self.origin_of_card(env);
        let Some((open, origin)) = self.origin.as_mut().zip(origin) else {
            self.origin = None;
            return;
        };
        let measure = env.host.measurer();
        commands.extend(open.draw(&origin, self.layout.window, env.theme, (lengths, measure)));
    }

    /// What the open card says, or `None` if no card is open or its value is the default now.
    fn origin_of_card(&mut self, env: SettingsEnv<'_>) -> Option<Origin> {
        let field = self.origin.as_ref()?.field.clone();
        let (page, chart) = (self.page.clone(), self.chart);
        let of = |_: &mut SettingsScreen, context: &FormContext<'_>| {
            let sections = &context.form.sections;
            let mut entries = sections.iter().flat_map(|section| &section.entries);
            let entry = entries.find(|entry| entry.field.name == field)?;
            match &page {
                Page::Plugin(plugin) => origin::of_defaults(env.host, chart, plugin, entry),
                Page::Subject { subject, .. } => {
                    let stack = env.host.settings_stack(*subject).ok()?;
                    let page = ObjectPage {
                        host: env.host,
                        chart,
                        subject: *subject,
                        stack: &stack,
                        target: context.target,
                    };
                    origin::of_subject(page, entry)
                }
                Page::App | Page::Changed => None,
            }
        };
        if self.page == Page::App {
            let (schema, values) = app_fields(env.preferences, env.choices);
            return origin::of_app(schema.field(&field)?, &values);
        }
        self.with_form_context(env.host, env.preferences, of)
            .flatten()
    }

    /// Gives `input` to the open card, or returns `None` if none is open.
    fn origin_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Option<Outcome> {
        let origin = self.origin_of_card(env)?;
        let mut open = self.origin.take()?;
        let lengths = Lengths::from_theme(env.theme);
        let tree = origin_tree(&origin);
        let heard = open.card.input(&tree, input, &lengths, env.host.measurer());
        // Every action in the card closes it.
        if heard.closed.is_none() && heard.response.messages.is_empty() {
            self.origin = Some(open);
        } else if !heard.response.messages.is_empty() {
            // The dot goes with its value, and the setting's control is right after it. Its text
            // is another one once the value is.
            self.step_on(env);
            self.follow = Some(Follow::Select);
            self.rings = if matches!(input, Input::Key(_)) {
                Rings::All
            } else {
                Rings::None
            };
        }
        Some(self.chrome_outcome(env.host, heard.response))
    }

    fn open_colour_pick(&mut self, target: EditTarget, value: &str, default: &str, held: bool) {
        let picker = ColourPicker::new(PickerColours {
            value,
            default,
            held,
        });
        // The picker takes the release of the press that opened it.
        self.pane_ui.cancel_press();
        self.colour_pick = Some((target, picker));
    }

    /// The result of the search whose colour picker is open, with its place among them.
    fn picked_hit(&self, env: SettingsEnv<'_>) -> Option<(usize, SearchHit)> {
        let (target, _) = self.colour_pick.as_ref()?;
        let results = search_fields(env, self.chart, &self.query);
        let mut hits = results.hits.into_iter().enumerate();
        hits.find(|(_, hit)| hit.edit_target == *target)
    }

    /// Draws the colour picker of a result beside its colour, and returns the text field it has
    /// the focus in. It goes with its result.
    fn draw_colour_pick(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Option<TextArea> {
        let hit = self.picked_hit(env);
        let (_, mut picker) = self.colour_pick.take()?;
        let (index, hit) = hit?;
        let colours = picker_colours(&hit)?;
        let (measure, pane) = (env.host.measurer(), self.layout.pane);
        let tree = self.build_pane_view(&Pane::Search, env, pane.height);
        let key = search_control_key(index);
        let field = self.pane_ui.rect_of(&tree, key, lengths, measure)?;
        let place = CardPlace {
            anchor: in_window(field, pane),
            room: self.layout.window,
        };
        let frame = picker.view(colours, env.theme, place, measure);
        commands.extend(frame.commands);
        self.colour_pick = Some((hit.edit_target, picker));
        frame.text_area
    }

    /// Gives an event to the open colour picker of a result, or returns `None` if none is open.
    fn colour_pick_event(
        &mut self,
        env: SettingsEnv<'_>,
        event: impl FnOnce(&mut ColourPicker, PickerColours<'_>) -> PickerResponse,
    ) -> Option<Outcome> {
        let (_, hit) = self.picked_hit(env)?;
        let (target, mut picker) = self.colour_pick.take()?;
        let did = event(&mut picker, picker_colours(&hit)?);
        if !did.closed {
            self.colour_pick = Some((target.clone(), picker));
        }
        self.cursor = did.cursor;
        let edit = did.picked.map(|value| Action::Edit {
            target,
            change: Change::Set(Setting::Str(value)),
        });
        Some(Outcome {
            actions: edit.into_iter().collect(),
            redraw: did.redraw || did.closed,
            used: true,
        })
    }

    /// The dialog's shape: the Quick panel is as tall as its form needs, once that was drawn.
    fn shape(&self, env: SettingsEnv<'_>) -> Shape {
        if self.is_quick() {
            let fits = self.shows_form().then_some(self.form_height).flatten();
            Shape::Quick { height: fits }
        } else if self.has_preview(env.host) {
            Shape::FullWithPreview
        } else {
            Shape::Full
        }
    }

    /// Whether the page is about something the chart draws, so a preview shows its changes.
    fn has_preview(&self, host: &Host) -> bool {
        self.pane() != Pane::Search
            && self
                .chart
                .zip(self.page.plugin())
                .is_some_and(|(chart, plugin)| pages::draws_on(host, chart, plugin))
    }

    /// Draws the preview's chart, and over it "Preview" and which chart it is.
    fn draw_preview_column(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) {
        let Some((at, _)) = self.layout.preview_parts(env.theme) else {
            return;
        };
        commands.extend(self.preview.iter_mut().flat_map(Preview::take));
        let state = self.chart.and_then(|chart| env.host.graph().chart(chart));
        let of = state.map_or_else(String::new, |state| {
            format!("{} {}", state.symbol, state.timeframe)
        });
        // A source without timeframes gives none.
        let tree = preview_title(of.trim_end().to_owned());
        let frame = self
            .preview_ui
            .view(&tree, area_of(at, false), lengths, env.host.measurer());
        commands.extend(clipped_frame(
            env.theme,
            0,
            at,
            frame.commands,
            frame.popover,
        ));
    }

    /// Lays the Quick panel out as tall as its form needs in `size`.
    fn fit_form(&mut self, env: SettingsEnv<'_>, size: LogicalSize<u32>) {
        self.form_height = None;
        if !self.shows_form() {
            return;
        }
        self.layout = Layout::compute(env.theme, env.room(size), self.shape(env));
        let area = self.form_area(env);
        let Some(form) = self.draw_form(env) else {
            return;
        };
        let around = self.layout.dialog.height - area.height;
        self.form_height = Some((around + form.height).ceil());
        self.layout = Layout::compute(env.theme, env.room(size), self.shape(env));
    }

    fn draw_bar(&mut self, env: SettingsEnv<'_>, lengths: &Lengths, commands: &mut Vec<Command>) {
        let bar = self.layout.bar_content;
        let tree = bar_tree(self.is_quick());
        let focused = self.focus == Focus::Bar && self.by_key();
        let measure = env.host.measurer();
        let frame = self
            .bar_ui
            .view(&tree, area_of(bar, focused), lengths, measure);
        commands.extend(clipped_frame(
            env.theme,
            0,
            bar,
            frame.commands,
            frame.popover,
        ));
    }

    fn draw_header(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) {
        let header = self.layout.header;
        let tree = self.build_header(env);
        self.header_ui.set_compact(self.has_compact_header());
        let focused = self.focus == Focus::Header && self.by_key();
        let measure = env.host.measurer();
        // Reset chart goes with the last value it took back.
        if self.header_ui.focus() == Some(RESET_CHART_BUTTON) {
            let button = self
                .header_ui
                .rect_of(&tree, RESET_CHART_BUTTON, lengths, measure);
            if button.is_none() {
                self.header_ui.set_focus(Some(CHANGED_FILTER));
            }
        }
        let frame = self
            .header_ui
            .view(&tree, area_of(header, focused), lengths, measure);
        // A title alone is lower than a control, and sits where it would beside one.
        let header = Rect {
            y: header.y + ((header.height - frame.height) / 2.0).max(0.0),
            ..header
        };
        commands.extend(clipped_frame(
            env.theme,
            0,
            header,
            frame.commands,
            frame.popover,
        ));
    }

    /// What the row under the page's title holds, if it is a page of settings.
    fn scopes(&self, env: SettingsEnv<'_>) -> Option<Scopes> {
        if matches!(self.pane(), Pane::Search | Pane::Changed) {
            return None;
        }
        let page = (&self.page, self.from);
        pages::scopes(env.host, env.preferences, self.chart, page)
    }

    /// The row under the page's title, if the page has one.
    fn build_scopes(
        &self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
    ) -> Option<Widget<'static, ChromeMessage>> {
        let scopes = self.scopes(env)?;
        let width = self.layout.scopes.width;
        let measure = env.host.measurer();
        Some(scopes_tree(&scopes, width, (lengths, measure)))
    }

    /// Where the form goes: under the row of scopes and over More settings.
    fn form_area(&self, env: SettingsEnv<'_>) -> Rect {
        let area = self.layout.form;
        if pages::advanced_fields(env.host, &self.page) == 0 {
            return area;
        }
        let taken = env.theme.length(LengthToken::MediumSpace)
            + env.theme.length(LengthToken::ControlHeight);
        Rect {
            height: (area.height - taken).max(0.0),
            ..area
        }
    }

    /// Draws the button that shows the advanced fields, if the plugin has any, right under a form
    /// that took `height`.
    fn draw_more(
        &mut self,
        env: SettingsEnv<'_>,
        height: f32,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) {
        let count = pages::advanced_fields(env.host, &self.page);
        if count == 0 {
            return;
        }
        let form = self.form_area(env);
        let ring = lengths.length(LengthToken::FocusWidth);
        // Its padding starts before the labels, which the form's column of dots sets in, so its
        // chevron is under them.
        let indent = lengths.length(LengthToken::IconSize)
            + lengths.length(LengthToken::SmallSpace)
            - lengths.length(LengthToken::MediumSpace);
        let at = Rect {
            x: form.x + indent - ring,
            y: form.y + height + lengths.length(LengthToken::MediumSpace) - ring,
            width: (form.width - indent + ring).max(0.0),
            height: lengths.length(LengthToken::ControlHeight) + 2.0 * ring,
        };
        self.more_at = Some(at);
        let focused = self.focus == Focus::More && self.by_key();
        let tree = more_tree(count, self.screen.advanced());
        let measure = env.host.measurer();
        let frame = self
            .more_ui
            .view(&tree, area_of(at, focused), lengths, measure);
        commands.extend(clipped_frame(
            env.theme,
            0,
            at,
            frame.commands,
            frame.popover,
        ));
    }

    fn drive_more(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let count = pages::advanced_fields(env.host, &self.page);
        let tree = more_tree(count, self.screen.advanced());
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let measure = env.host.measurer();
        let response = self.more_ui.input(&tree, &local, &lengths, measure);
        self.chrome_outcome(env.host, response)
    }

    /// Draws the row that says whose values the page changes, and returns its open list, which goes
    /// over the form under it.
    fn draw_scopes(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Vec<Command> {
        let Some(scopes) = self.scopes(env) else {
            return Vec::new();
        };
        // A Reset goes with the last value it took back, and leaves the focus to what is beside it,
        // or with nothing there to what is under it.
        if self.scopes_ui.focus() == Some(RESET_PAGE) && scopes.reset.is_none() {
            if scopes.is_only_words() {
                self.leave_scopes(env);
            } else {
                self.scopes_ui.set_focus(Some(SCOPE_SWITCH));
            }
        }
        let Some(tree) = self.build_scopes(env, lengths) else {
            return Vec::new();
        };
        let at = self.layout.scopes;
        self.scopes_ui
            .set_popover_bounds(Some(self.layout.window_from(at)));
        // A press shows no ring, as in the navigation, but the menu needs the focus to be open.
        let shows = self.by_key() || self.scopes_ui.focus() == Some(SCOPE_MENU);
        let focused = self.focus == Focus::Scopes && shows;
        let frame = self
            .scopes_ui
            .view(&tree, area_of(at, focused), lengths, env.host.measurer());
        self.scopes_list = frame.popover.as_ref().map(|list| in_window(list.rect, at));
        commands.push(self.layout.scopes_rule(env.theme));
        let mut place = |key| {
            self.scopes_ui
                .rect_of(&tree, key, lengths, env.host.measurer())
        };
        if let Some((switch, menu)) = place(SCOPE_SWITCH).zip(place(SCOPE_MENU)) {
            let (switch, menu) = (in_window(switch, at), in_window(menu, at));
            commands.extend(track_end(env.theme, switch, menu));
        }
        // Words alone are lower than a control, and sit where they would beside one.
        let at = Rect {
            y: at.y + ((at.height - frame.height) / 2.0).max(0.0),
            ..at
        };
        let mut row = clipped_frame(env.theme, 0, at, frame.commands, frame.popover);
        // The first command is the row's clip, and the rest are the list.
        let list = row.split_off(1);
        commands.extend(row);
        list
    }

    fn draw_body(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Option<TextArea> {
        let pane = self.pane();
        self.popover = None;
        self.scopes_list = None;
        self.more_at = None;
        let scopes_list = self.draw_scopes(env, lengths, commands);
        if pane == Pane::Form {
            let frame = self.draw_form(env)?;
            // Under an open list of the form.
            self.draw_more(env, frame.height, lengths, commands);
            // An open dropdown's list or colour picker comes after the form, and a picker's shadow
            // before what it fills. The engine has raised it onto a menu's surface.
            self.popover = frame.commands.iter().skip(1).find_map(filled);
            commands.extend(frame.commands);
            commands.extend(scopes_list);
            return (self.focus == Focus::Form)
                .then_some(frame.text_area)
                .flatten();
        }
        let area = self.pane_area();
        let tree = self.build_pane_view(&pane, env, area.height);
        // A dropdown has the whole window to open in.
        self.pane_ui
            .set_popover_bounds(Some(self.layout.window_from(area)));
        let frame = self.pane_ui.view(
            &tree,
            area_of(
                area,
                self.focus == Focus::Pane
                    && self.colour_pick.is_none()
                    && self.rings != Rings::None,
            ),
            lengths,
            env.host.measurer(),
        );
        self.popover = frame
            .popover
            .as_ref()
            .map(|list| in_window(list.rect, area));
        commands.extend(clipped_frame(
            env.theme,
            0,
            area,
            frame.commands,
            frame.popover,
        ));
        commands.extend(scopes_list);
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
        self.layout = Layout::compute(env.theme, env.room(size), self.shape(env));
        self.follow(env);
        if self.finds(input) {
            // They take every key while they are open.
            self.origin = None;
            self.colour_pick = None;
        }
        if let Some(outcome) = self.origin_input(env, input) {
            return outcome;
        }
        let measure = env.host.measurer();
        let picked = self.colour_pick_event(env, |picker, colours| {
            picker.input(colours, input, env.theme, measure)
        });
        if let Some(outcome) = picked {
            return outcome;
        }
        if is_escape(input) && self.draft.take().is_some() {
            return Outcome::consumed(true);
        }
        match input {
            Input::Key(_) => {
                self.rings = Rings::All;
            }
            Input::Pointer(_) if is_primary_press(input) => {
                self.rings = Rings::Pressed;
                self.form_composing = false;
            }
            Input::Touch(_) => {
                self.rings = Rings::Pressed;
                self.form_composing = false;
            }
            Input::Pointer(_) | Input::Wheel(_) => {}
        }
        let (draft, field) = (self.draft.clone(), self.pane_ui.focus());
        let mut outcome = self.route_input(env, input);
        let left = self.focus != Focus::Pane
            || self.pane_ui.focus() != field
            || outcome.actions.contains(&Action::Close);
        // An input that sent the text or typed more of it changed the draft.
        if left && draft.is_some() && self.draft == draft {
            let committed = self.commit_draft();
            outcome.actions.splice(0..0, committed);
            outcome.redraw = true;
            outcome.actions.extend(self.leave_done(env, input));
        }
        outcome
    }

    /// Moves the focus on from Done, which goes with what was typed: Tab to what comes after it, and
    /// a press on it back to its field.
    fn leave_done(&mut self, env: SettingsEnv<'_>, input: &Input) -> Vec<Action> {
        if self.pane() != Pane::Search {
            return Vec::new();
        }
        let results = search_fields(env, self.chart, &self.query).hits.len();
        let mut fields = (0..results).map(search_control_key);
        let left = fields.find(|&field| self.pane_ui.focus() == Some(done_key(field)));
        if left.is_none() {
            return Vec::new();
        }
        self.pane_ui.set_focus(left);
        match tab::direction(input) {
            Some(back) => self.tab(env, input, back).actions,
            None => Vec::new(),
        }
    }

    /// Takes the draft of a field that lost the focus, and returns its edit.
    fn commit_draft(&mut self) -> Option<Action> {
        let (target, text) = self.draft.take()?;
        let change = Change::Set(Setting::Str(text));
        Some(Action::Edit { target, change })
    }

    fn route_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Outcome {
        // The form's open list or colour picker hears of everything first: a press beside it only
        // closes it. Tab may go on past the form's end from there, which `tab` sees to, and the
        // shortcut to the search leaves the form.
        let leaves = tab::direction(input).is_some() || self.finds(input);
        if self.shows_form() && self.popover.is_some() && !leaves {
            let outcome = self.drive_form_input(env, input);
            if outcome.used {
                self.focus = Focus::Form;
                return outcome;
            }
        }
        if let Input::Pointer(event) = input
            && is_primary_press(input)
            && !contains(self.layout.dialog, event.point)
            && !self.is_on_list(event.point)
        {
            let mut actions = self.leave_form(env).actions;
            actions.push(Action::Close);
            return Outcome {
                actions,
                redraw: true,
                used: true,
            };
        }
        if let Some(point) = event_point(input) {
            return self.pointed_input(env, input, point);
        }
        self.key_input(env, input)
    }

    /// Whether `point` is on an open list, which may reach past the dialog.
    fn is_on_list(&self, point: Point) -> bool {
        let lists = [self.popover, self.scopes_list];
        lists
            .into_iter()
            .flatten()
            .any(|list| contains(list, point))
    }

    /// Takes the focus from the form's field being typed in, which then sends its value. The form
    /// gets a press on no part of it, since something else may lie over the field that is where
    /// the pointer is.
    fn leave_form(&mut self, env: SettingsEnv<'_>) -> Outcome {
        if !self.shows_form() {
            return Outcome::default();
        }
        let press = tab::elsewhere(PointerAction::Pressed(Button::Primary));
        self.drive_form_input(env, &press)
    }

    /// Routes committed or preedit IME text to the focused field (engine form, active pane or
    /// sidebar search field).
    pub(crate) fn text(&mut self, env: SettingsEnv<'_>, event: &TextEvent) -> Outcome {
        self.follow(env);
        if self.rings == Rings::None {
            self.rings = Rings::Pressed;
        }
        let measure = env.host.measurer();
        let picked = self.colour_pick_event(env, |picker, colours| {
            picker.text(colours, event, env.theme, measure)
        });
        if let Some(outcome) = picked {
            return outcome;
        }
        // The open card has no text field.
        if self.origin.is_some() {
            return Outcome::consumed(false);
        }
        if self.shows_form() && self.focus == Focus::Form {
            self.form_composing =
                matches!(event, TextEvent::Preedit { text, .. } if !text.is_empty());
            let mut outcome = Outcome::default();
            let edits = self.with_form_context(env.host, env.preferences, |screen, context| {
                let response = screen.text(context, event, env.theme, env.host.measurer());
                outcome.redraw = response.redraw;
                outcome.used = response.used;
                (response.cursor, response.edits)
            });
            if let Some((cursor, edits)) = edits {
                self.cursor = cursor;
                self.apply_form_edits(edits, &mut outcome);
            }
            return outcome;
        }
        let lengths = Lengths::from_theme(env.theme);
        if !self.shows_form() && self.focus == Focus::Pane {
            let pane = self.pane();
            let area = self.pane_area();
            let tree = self.build_pane_view(&pane, env, area.height);
            let response = self
                .pane_ui
                .text(&tree, event, &lengths, env.host.measurer());
            return self.chrome_outcome(env.host, response);
        }
        // The other parts have no text field, and typing there mustn't reach the search.
        let is_elsewhere = matches!(
            self.focus,
            Focus::Bar | Focus::Header | Focus::Scopes | Focus::More
        );
        let Some(side) = self.layout.sidebar.filter(|_| !is_elsewhere) else {
            return Outcome::default();
        };
        self.type_in_sidebar(env, event, side)
    }

    fn pointed_input(&mut self, env: SettingsEnv<'_>, input: &Input, point: Point) -> Outcome {
        let region = self.region_at(env, point);
        if is_primary_press(input) {
            self.focus = region.part().unwrap_or(Focus::Sidebar);
        }
        let was_left = self.point_at(env, region.part());
        let left = if is_primary_press(input) && region != Region::FormBody {
            self.leave_form(env)
        } else {
            Outcome::default()
        };
        let mut outcome = self.drive_region(env, input, region);
        outcome.actions.splice(0..0, left.actions);
        outcome.redraw |= left.redraw || was_left;
        outcome
    }

    /// Tells the part that the pointer was on that it left, once it is on another, and returns
    /// whether that part draws again. Each part hears only of the pointer over it, and would show
    /// it for good.
    fn point_at(&mut self, env: SettingsEnv<'_>, part: Option<Focus>) -> bool {
        let before = std::mem::replace(&mut self.pointed, part);
        let left = before.filter(|_| before != part);
        left.is_some_and(|left| {
            let input = tab::elsewhere(PointerAction::Left);
            self.drive_part(env, &input, left).redraw
        })
    }

    fn drive_region(&mut self, env: SettingsEnv<'_>, input: &Input, region: Region) -> Outcome {
        match region {
            Region::Bar(rect) => self.drive_bar(env, input, rect),
            Region::Sidebar(rect) => self.drive_sidebar(env, input, rect),
            Region::Header(rect) => self.drive_header(env, input, rect),
            Region::Scopes(rect) => self.drive_scopes(env, input, rect),
            Region::More(rect) => self.drive_more(env, input, rect),
            Region::FormBody => self.drive_form_input(env, input),
            Region::ViewBody(rect) => self.drive_pane(env, input, rect),
            // Clicks on padding inside the dialog frame stay trapped in the overlay.
            Region::DialogPadding => Outcome::consumed(false),
        }
    }

    fn region_at(&self, env: SettingsEnv<'_>, point: Point) -> Region {
        let Layout {
            bar_content,
            sidebar,
            header,
            scopes,
            ..
        } = self.layout;
        let pane = self.pane_area();
        let is_form = self.shows_form();
        let has_scopes = self.scopes(env).is_some();
        // An open list is above everything else.
        if self.popover.is_some_and(|open| contains(open, point)) {
            return if is_form {
                Region::FormBody
            } else {
                Region::ViewBody(pane)
            };
        }
        let at = |rect: Rect| contains(rect, point).then_some(rect);
        if has_scopes && (self.scopes_list.is_some() || at(scopes).is_some()) {
            return Region::Scopes(scopes);
        }
        if let Some(bar) = at(bar_content) {
            return Region::Bar(bar);
        }
        if let Some(side) = sidebar.and_then(at) {
            return Region::Sidebar(side);
        }
        if let Some(header) = at(header) {
            return Region::Header(header);
        }
        if is_form && let Some(more) = self.more_at.and_then(at) {
            return Region::More(more);
        }
        // The form hears of every pointer that is nobody else's, so it can end a hover or a drag.
        if is_form {
            return if at(self.layout.dialog).is_some() {
                Region::FormBody
            } else {
                Region::DialogPadding
            };
        }
        at(pane).map_or(Region::DialogPadding, Region::ViewBody)
    }

    /// The part that hears of keys: the one with the focus, or another once a page without it opened.
    fn focused_part(&self, env: SettingsEnv<'_>) -> Focus {
        if self.parts(env).contains(&self.focus) {
            return self.focus;
        }
        // The row of scopes went with its page, and the navigation chose the next.
        if self.focus == Focus::Scopes && self.layout.sidebar.is_some() {
            Focus::Sidebar
        } else if self.shows_form() {
            Focus::Form
        } else {
            Focus::Pane
        }
    }

    fn key_input(&mut self, env: SettingsEnv<'_>, input: &Input) -> Outcome {
        self.focus = self.focused_part(env);
        if self.finds(input) && !self.is_composing() {
            return self.find(env);
        }
        // The form of an object that is gone uses no key, so Escape still closes Settings.
        let mut outcome = match tab::direction(input) {
            Some(back) => self.tab(env, input, back),
            None => self.drive_part(env, input, self.focus),
        };
        if !outcome.used && is_escape(input) {
            if self.query.is_empty() {
                outcome.actions.push(Action::Close);
            } else {
                self.escape_search();
            }
            outcome.redraw = true;
            outcome.used = true;
        }
        outcome
    }

    fn drive_bar(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let tree = bar_tree(self.is_quick());
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .bar_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn drive_header(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let tree = self.build_header(env);
        self.header_ui.set_compact(self.has_compact_header());
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .header_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn drive_scopes(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let lengths = Lengths::from_theme(env.theme);
        let Some(tree) = self.build_scopes(env, &lengths) else {
            return Outcome::default();
        };
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .scopes_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        self.chrome_outcome(env.host, response)
    }

    fn drive_pane(&mut self, env: SettingsEnv<'_>, input: &Input, rect: Rect) -> Outcome {
        let pane = self.pane();
        let tree = self.build_pane_view(&pane, env, rect.height);
        let lengths = Lengths::from_theme(env.theme);
        let local = local_input(input, rect.x, rect.y);
        let response = self
            .pane_ui
            .input(&tree, &local, &lengths, env.host.measurer());
        let opens = |message: &ChromeMessage| matches!(message, ChromeMessage::Open(_));
        if response.messages.iter().any(opens) {
            self.follow = Some(Follow::Enter);
        } else if matches!(pane, Pane::Changed | Pane::Why) && !response.messages.is_empty() {
            // A Reset there can go with its row. Without a message every row stays, and the page isn't
            // searched each time the pointer moves.
            let stops = self.page_stops(env, &tree);
            let focus = self.pane_ui.focus();
            let place = stops.iter().position(|&key| Some(key) == focus);
            self.follow = place.map(Follow::Near);
        }
        let pressed = response.messages.iter().find_map(|message| {
            if let ChromeMessage::OpenOrigin(field) = message {
                Some(field.clone())
            } else {
                None
            }
        });
        let outcome = self.chrome_outcome(env.host, response);
        if let Some(field) = pressed {
            let key = app_dot(&field);
            let dot = self
                .pane_ui
                .rect_of(&tree, key, &lengths, env.host.measurer());
            self.origin =
                dot.map(|dot| OriginCard::new(field, in_window(dot, rect), self.by_key()));
        }
        outcome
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
        let mut outcome = Outcome::default();
        let edits = self.with_form_context(env.host, env.preferences, |screen, context| {
            let response = screen.input(context, input, env.theme, env.host.measurer());
            outcome.redraw = response.redraw;
            outcome.used = response.used;
            (response.cursor, response.edits)
        });
        if let Some((cursor, edits)) = edits {
            self.cursor = cursor;
            self.apply_form_edits(edits, &mut outcome);
        }
        outcome
    }

    /// Whether the last input was a key rather than a press.
    fn by_key(&self) -> bool {
        self.rings == Rings::All
    }

    fn draw_form(&mut self, env: SettingsEnv<'_>) -> Option<FormFrame> {
        let area = self.form_area(env);
        // The engine's form always shows its focus, so a quiet one draws without it.
        let with_focus = (self.rings == Rings::None).then(|| self.screen.clone());
        if self.rings == Rings::None {
            let _nothing_typed = self.leave(env, Focus::Form);
        }
        let frame = self.with_form_context(env.host, env.preferences, |screen, context| {
            screen.draw_in(context, env.theme, area, env.host.measurer())
        });
        if let Some(screen) = with_focus {
            self.screen = screen;
        }
        frame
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
                let context = FormContext {
                    form: &form,
                    title: "",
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
                let target_index = stack.iter().position(|entry| entry == target).unwrap_or(0);
                let active = stack.get(target_index)?;
                let input = input_schema(host, *subject);
                let form = host.settings_form(*subject, active, *view, input).ok()?;
                let context = FormContext {
                    form: &form,
                    title: "",
                    targets: &[],
                    target: target_index,
                };
                Some(run(&mut self.screen, &context))
            }
            Page::Changed | Page::App => None,
        }
    }

    fn apply_form_edits(&mut self, edits: Vec<FormEdit>, outcome: &mut Outcome) {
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
                FormEdit::Origin { field, anchor } => {
                    // A press shows no ring, as in the navigation.
                    self.origin = Some(OriginCard::new(field, anchor, self.by_key()));
                    outcome.redraw = true;
                }
                // The page has its own control for whose values it changes.
                FormEdit::Target(_) => {}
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
            // A page opened from the navigation takes the focus from the field being typed in.
            let opens = matches!(
                message,
                ChromeMessage::SelectChanged
                    | ChromeMessage::Open(_)
                    | ChromeMessage::OpenPlace(_)
                    | ChromeMessage::ChangeFor { .. }
            );
            if opens {
                outcome.actions.extend(self.commit_draft());
            }
            self.draft = None;
            match message {
                ChromeMessage::Draft {
                    target,
                    text,
                    changed,
                } => self.draft = changed.then_some((target, text)),
                ChromeMessage::Search(query) => {
                    self.query = query;
                    self.colour_pick = None;
                }
                ChromeMessage::ClearSearch => {
                    self.query.clear();
                    // The buttons that clear it go with it.
                    self.focus_search();
                }
                // `drive_pane` knows where the dot is.
                ChromeMessage::OpenOrigin(_) => {}
                ChromeMessage::UseNearest(term) => {
                    self.query = term;
                    // Its button goes with the page that found nothing.
                    self.focus_search();
                }
                ChromeMessage::SelectChanged => self.switch_page(Page::Changed),
                ChromeMessage::Open(destination) => self.open_destination(host, destination),
                ChromeMessage::OpenPlace(destination) => {
                    self.keep_view(|ui| ui.open_destination(host, destination));
                }
                ChromeMessage::ExpandFull => {
                    if let Page::Subject { view, .. } = &mut self.page {
                        *view = View::Full;
                    }
                }
                ChromeMessage::SetWhy(why) => {
                    self.why = why;
                    self.colour_pick = None;
                }
                ChromeMessage::OpenWhy(field) => self.why_open = field,
                ChromeMessage::FilterChanged(only) => self.changed_only = only,
                ChromeMessage::ChangeFor { subject, target } => self.change_for(subject, target),
                ChromeMessage::ShowMore(shown) => self.screen.set_advanced(shown),
                ChromeMessage::PickColour {
                    target,
                    value,
                    default,
                    held,
                } => self.open_colour_pick(target, &value, &default, held),
                ChromeMessage::Act(action) => outcome.actions.push(action),
            }
        }
    }

    /// Opens the page that changes `target` of `subject`, in the shape and the view on show.
    fn change_for(&mut self, subject: Subject, target: LayerTarget) {
        let view = if self.is_quick() {
            View::Primary
        } else {
            View::Full
        };
        let page = Page::Subject {
            subject,
            target,
            view,
        };
        self.keep_view(|ui| ui.switch_page(page));
    }

    /// Opens the page of the rule that `moved` put a value in, if the page changed your defaults for
    /// all charts. They no longer hold the value, so there it would look lost.
    pub(crate) fn follow_move(&mut self, host: &Host, moved: &Move) {
        let rule = match &self.page {
            Page::Plugin(plugin) if *plugin == moved.from.plugin => {
                pages::rule_page(host, self.chart, (plugin, self.from), moved.to.clone())
            }
            Page::Subject {
                subject,
                target,
                view,
            } if *target == pages::your_defaults(&moved.from.plugin) => Some(Page::Subject {
                subject: *subject,
                target: LayerTarget {
                    variant: moved.to.clone(),
                    ..target.clone()
                },
                view: *view,
            }),
            Page::Plugin(_) | Page::Subject { .. } | Page::App | Page::Changed => None,
        };
        if let Some(rule) = rule {
            self.switch_page(rule);
        }
    }

    pub(crate) fn open_destination(&mut self, host: &Host, destination: Destination) {
        match destination {
            Destination::App => self.switch_page(Page::App),
            Destination::Plugin(plugin) => self.switch_page(Page::Plugin(plugin)),
            Destination::Subject(subject) => self.open_chart_subject(host, subject),
        }
    }

    /// Opens another page with `open`, and keeps "Why this value?" on show with its open row.
    fn keep_view(&mut self, open: impl FnOnce(&mut Self)) {
        let (why, why_open) = (self.why, self.why_open.take());
        open(self);
        self.why = why;
        self.why_open = why_open;
    }

    fn switch_page(&mut self, page: Page) {
        self.from = match (&self.page, &page) {
            (Page::Subject { subject, .. }, Page::Plugin(_)) => Some(*subject),
            (Page::Plugin(before), Page::Plugin(after)) if before == after => self.from,
            _ => None,
        };
        let more = self.screen.advanced() && self.page.plugin() == page.plugin();
        self.page = page;
        self.form_composing = false;
        self.query.clear();
        self.why = false;
        self.why_open = None;
        self.colour_pick = None;
        self.origin = None;
        self.screen = SettingsScreen::new();
        self.screen.set_advanced(more);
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

    /// Whether the header's buttons are small and muted, as Remove is beside the views.
    fn has_compact_header(&self) -> bool {
        matches!(self.pane(), Pane::Form | Pane::Why)
    }

    fn build_header(&self, env: SettingsEnv<'_>) -> Widget<'static, ChromeMessage> {
        let host = env.host;
        let pane = self.pane();
        let title = match &pane {
            Pane::Search => search_title(&self.query),
            Pane::Changed => "Changed".to_owned(),
            Pane::App | Pane::Form | Pane::Why => self.page_title(host),
        };
        let mode = match pane {
            Pane::Search => {
                HeaderMode::Search(search_fields(env, self.chart, &self.query).hits.len())
            }
            Pane::Changed => HeaderMode::Changed {
                only: self.changed_only,
                resettable_chart: self.chart.filter(|&chart| {
                    let changed = changed_entries(host, crate::preferences::of(host), Some(chart));
                    changed.any_in(&chart_reset_plan(host, chart).targets)
                }),
            },
            Pane::Form | Pane::Why => match &self.page {
                Page::Subject { subject, .. } if !self.is_quick() => {
                    let (views, shown) = pages::views(host, self.chart, *subject, self.why);
                    let is_focused = self.focus == Focus::Header && self.by_key();
                    let on = [
                        self.header_ui.hovered(),
                        self.header_ui.focus().filter(|_| is_focused),
                    ];
                    let is_on = on.contains(&Some(REMOVE_BUTTON));
                    let indicator = pages::indicator_of(host, self.chart, *subject);
                    let remove = indicator.map(|indicator| (indicator, is_on));
                    HeaderMode::Views {
                        views,
                        shown,
                        remove,
                    }
                }
                Page::Plugin(_) => {
                    let (views, shown) = pages::plugin_views(self.why);
                    HeaderMode::Views {
                        views,
                        shown,
                        remove: None,
                    }
                }
                Page::Subject { .. } | Page::App | Page::Changed => HeaderMode::Plain,
            },
            Pane::App => HeaderMode::Plain,
        };
        let lengths = Lengths::from_theme(env.theme);
        let width = self.layout.header.width;
        header_tree(&title, mode, width, (&lengths, host.measurer()))
    }

    fn page_title(&self, host: &Host) -> String {
        match &self.page {
            Page::App => APP_PAGE.to_owned(),
            Page::Changed => "Changed".to_owned(),
            Page::Plugin(id) => display_name(host, id),
            Page::Subject { subject, .. } => subject_title(host, pages::object_of(host, *subject)),
        }
    }

    fn build_pane_view(
        &self,
        pane: &Pane,
        env: SettingsEnv<'_>,
        height: f32,
    ) -> Widget<'static, ChromeMessage> {
        let SettingsEnv {
            host, preferences, ..
        } = env;
        match pane {
            Pane::App => views::app_tree(app_fields(preferences, env.choices), height),
            Pane::Search => {
                let results = search_fields(env, self.chart, &self.query);
                search_tree(&results, height, self.draft.as_ref())
            }
            Pane::Changed | Pane::Form => {
                let groups = changed_entries(host, preferences, self.chart);
                let groups = match self.changed_only {
                    Some(only) => groups.only(only),
                    None => groups,
                };
                changed_tree(&groups, height)
            }
            Pane::Why => {
                let entries = pages::why_on(host, preferences, self.chart, &self.page);
                why_tree(&entries, self.why_open.as_deref(), height)
            }
        }
    }
}

/// The title of a search for `query`: what was typed, in quotes. A long one is cut, so it stays on
/// one line beside the number of results.
fn search_title(query: &str) -> String {
    const LONGEST: usize = 32;
    let query = query.trim();
    let mut shown: String = query.chars().take(LONGEST).collect();
    if shown.len() < query.len() {
        shown.push('\u{2026}');
    }
    format!("\u{201c}{shown}\u{201d}")
}

/// The colours a picker for `hit` shows.
fn picker_colours(hit: &SearchHit) -> Option<PickerColours<'_>> {
    let (value, default) = hit.colours()?;
    Some(PickerColours {
        value,
        default,
        held: hit.held,
    })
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

/// `rect`, in the pixels of the region `at`, in the window's.
fn in_window(rect: Rect, at: Rect) -> Rect {
    Rect {
        x: rect.x + at.x,
        y: rect.y + at.y,
        ..rect
    }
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
