//! The navigation at the dialog's left: the search field with its shortcut, and the pages under it
//! (`docs/SETTINGS.md` §7).

use achart_desktop::{Platform, TextArea};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, TextEvent};
use achart_draw::text::{Measure, Run};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_draw::{Command, Font, Rect, Weight};
use achart_ui::{Roles, Ui, Widget};

use super::layout::{area_of, clipped_frame, local_input, round_line, translate_commands};
use super::views::{
    CLEAR_FIELD, ChromeMessage, NavSection, SEARCH_FIELD, search_keys, sidebar_tree,
};
use super::{
    Focus, Outcome, SettingsEnv, SettingsUi, changed_entries, pages, search_fields, ui_text_area,
};

/// A text field's line height in multiples of its text size: at least what the engine measures
/// for the bundled fonts, so the navigation under it is never too tall for its room.
const FIELD_LINE: f32 = 1.5;
/// What the empty search field says, the longest that fits.
const PLACEHOLDERS: [&str; 2] = ["Search settings", "Search"];

/// The theme's lengths for the navigation, whose rows are half of `space.small` taller than a
/// control.
pub(super) fn nav_lengths(lengths: &Lengths) -> Lengths {
    let mut nav = lengths.clone();
    let half = lengths.length(LengthToken::SmallSpace) / 2.0;
    let row = lengths.length(LengthToken::ControlHeight) + half;
    nav.set_length(LengthToken::PaletteRowHeight, row);
    nav
}

/// The navigation's widgets, which draw with [`nav_lengths`].
pub(super) fn nav_ui() -> Ui {
    let mut ui = Ui::new();
    ui.set_roles(Roles {
        row_height: Some(LengthToken::PaletteRowHeight),
        ..Roles::default()
    });
    ui
}

/// The height the navigation's pages get in `side`: what the search field above them and the space
/// around it leave.
pub(super) fn nav_height(side: Rect, lengths: &Lengths) -> f32 {
    let text = lengths.length(LengthToken::TextMd) * FIELD_LINE;
    let field = (text + 2.0 * lengths.length(LengthToken::SmallSpace))
        .max(lengths.length(LengthToken::ControlHeight));
    let around = 2.0 * lengths.length(LengthToken::MediumSpace);
    // `achart-ui` leaves room for a focus ring at both ends.
    let rings = 2.0 * lengths.length(LengthToken::FocusWidth);
    (side.height - field - around - rings).max(0.0)
}

/// The keys that go to the search from anywhere in the dialog, as `platform` names them.
pub(super) fn find_keys(platform: Platform) -> [&'static str; 2] {
    match platform {
        Platform::MacOs => ["\u{2318}", "F"],
        Platform::Windows | Platform::Other => ["Ctrl", "F"],
    }
}

/// Whether `input` presses [`find_keys`].
pub(super) fn is_find(input: &Input, platform: Platform) -> bool {
    let Input::Key(event) = input else {
        return false;
    };
    let held = event.modifiers;
    let (primary, other) = match platform {
        Platform::MacOs => (held.meta, held.control),
        Platform::Windows | Platform::Other => (held.control, held.meta),
    };
    let is_f = matches!(&event.unmodified, Key::Character(key) if key.eq_ignore_ascii_case("f"));
    is_f && event.state == KeyState::Pressed && primary && !(other || held.alt || held.shift)
}

/// How wide `text` is in `size`.
pub(super) fn width_of(
    text: &str,
    size: LengthToken,
    (lengths, measure): (&Lengths, &dyn Measure),
) -> f32 {
    let run = Run {
        content: text,
        size: lengths.length(size),
        font: Font::Token(FontToken::Ui),
        weight: Weight::Token(WeightToken::Text),
    };
    measure.measure(&run).advance
}

/// What an empty search field `width` wide says, and whether `keys` fit after it.
pub(super) fn search_words(
    width: f32,
    keys: [&str; 2],
    sizes: (&Lengths, &dyn Measure),
) -> (&'static str, bool) {
    let lengths = sizes.0;
    let small = lengths.length(LengthToken::SmallSpace);
    let medium = lengths.length(LengthToken::MediumSpace);
    let line = lengths.length(LengthToken::TextMd) * FIELD_LINE;
    // The padding, the magnifier and a gap before the words, and the padding after them.
    let around = 2.0 * medium + line + medium;
    let room = |text: &str| around + width_of(text, LengthToken::TextMd, sizes);
    let [long, short] = PLACEHOLDERS;
    let shown = if room(long) <= width { long } else { short };
    // Each key is in a cap at least as wide as a line is high, with a small space after it.
    let caps = keys.map(|key| {
        let label = width_of(key, LengthToken::TextXs, sizes);
        (label + 2.0 * small).max(line) + small
    });
    let fits = room(long) + caps.iter().sum::<f32>() <= width;
    (shown, fits)
}

impl SettingsUi {
    pub(super) fn draw_sidebar(
        &mut self,
        env: SettingsEnv<'_>,
        lengths: &Lengths,
        commands: &mut Vec<Command>,
    ) -> Option<TextArea> {
        let side = self.layout.sidebar?;
        let measure = env.host.measurer();
        let nav = self.nav_sections(env);
        let tree = self.sidebar(&nav, side, (lengths, measure));
        let is_searching = self.sidebar_ui.focus() == Some(SEARCH_FIELD);
        let has_focus = self.focus == Focus::Sidebar;
        let rings = self.by_key || is_searching;
        let lengths = nav_lengths(lengths);
        let mut frame =
            self.sidebar_ui
                .view(&tree, area_of(side, has_focus && rings), &lengths, measure);
        if let Some(field) = self
            .sidebar_ui
            .rect_of(&tree, SEARCH_FIELD, &lengths, measure)
        {
            // With Clear beside it, the field is narrower than its outline.
            let outline = Rect {
                width: side.width - 2.0 * field.x,
                ..field
            };
            frame.commands.push(round_line(
                env.theme,
                (ColorToken::Border, LengthToken::ThinLineWidth),
                outline,
                0.0,
            ));
            if has_focus && is_searching {
                let ring = lengths.length(LengthToken::FocusWidth);
                frame.commands.push(round_line(
                    env.theme,
                    (ColorToken::Focus, LengthToken::FocusWidth),
                    outline,
                    ring,
                ));
            }
            frame
                .commands
                .extend(self.search_hint(outline, (&lengths, measure)));
        }
        commands.extend(clipped_frame(
            env.theme,
            1,
            side,
            frame.commands,
            frame.popover,
        ));
        has_focus
            .then_some(frame.text_area)
            .flatten()
            .map(|area| ui_text_area(area, side))
    }

    /// The keys that go to the search, at the right in its `field` while that is empty, if they fit.
    fn search_hint(&self, field: Rect, sizes: (&Lengths, &dyn Measure)) -> Vec<Command> {
        let keys = find_keys(Platform::current());
        if !self.query.is_empty() || !search_words(field.width, keys, sizes).1 {
            return Vec::new();
        }
        let hint: Widget<'_, ChromeMessage> = search_keys(keys);
        let (lengths, measure) = sizes;
        let frame = Ui::new().view(&hint, area_of(field, false), lengths, measure);
        let y = field.y + (field.height - frame.height) / 2.0;
        translate_commands(frame.commands, field.x, y)
    }

    /// The navigation's widgets in `side`.
    fn sidebar<'a>(
        &self,
        nav: &'a [NavSection],
        side: Rect,
        (lengths, measure): (&Lengths, &dyn Measure),
    ) -> Widget<'a, ChromeMessage> {
        let ring = lengths.length(LengthToken::FocusWidth);
        let pad = lengths.length(LengthToken::MediumSpace);
        let width = side.width - 2.0 * (ring + pad);
        let keys = find_keys(Platform::current());
        let (words, _) = search_words(width, keys, (lengths, measure));
        sidebar_tree(&self.query, words, nav, nav_height(side, lengths))
    }

    pub(super) fn drive_sidebar(
        &mut self,
        env: SettingsEnv<'_>,
        input: &Input,
        rect: Rect,
    ) -> Outcome {
        let lengths = Lengths::from_theme(env.theme);
        let measure = env.host.measurer();
        let nav = self.nav_sections(env);
        let tree = self.sidebar(&nav, rect, (&lengths, measure));
        let local = local_input(input, rect.x, rect.y);
        let lengths = nav_lengths(&lengths);
        let response = self.sidebar_ui.input(&tree, &local, &lengths, measure);
        self.chrome_outcome(env.host, response)
    }

    /// Gives text to the search field.
    pub(super) fn type_in_sidebar(
        &mut self,
        env: SettingsEnv<'_>,
        event: &TextEvent,
        side: Rect,
    ) -> Outcome {
        let lengths = Lengths::from_theme(env.theme);
        let measure = env.host.measurer();
        let nav = self.nav_sections(env);
        let tree = self.sidebar(&nav, side, (&lengths, measure));
        let lengths = nav_lengths(&lengths);
        let response = self.sidebar_ui.text(&tree, event, &lengths, measure);
        self.chrome_outcome(env.host, response)
    }

    /// Whether `input` is the shortcut to the search, and there is one.
    pub(super) fn finds(&self, input: &Input) -> bool {
        self.layout.sidebar.is_some() && is_find(input, Platform::current())
    }

    /// Ends the search on Escape. Its results and the button that ends it go with it, and leave the
    /// focus in the field as a press on the button does.
    pub(super) fn escape_search(&mut self) {
        self.query.clear();
        let on_clear = self.sidebar_ui.focus() == Some(CLEAR_FIELD);
        if self.focus == Focus::Pane || (self.focus == Focus::Sidebar && on_clear) {
            self.focus_search();
        }
    }

    /// Goes to the search field on `shortcut`, and sends what was typed where the focus was. What
    /// the field has is selected, so typing starts a new search.
    pub(super) fn find(&mut self, env: SettingsEnv<'_>, shortcut: &Input) -> Outcome {
        let actions = self.leave(env, self.focus);
        self.focus_search();
        if let Input::Key(event) = shortcut {
            let a = Key::Character("a".into());
            let select_all = Input::Key(KeyEvent {
                key: a.clone(),
                unmodified: a,
                ..event.clone()
            });
            let _selected = self.drive_part(env, &select_all, Focus::Sidebar);
        }
        Outcome {
            actions,
            redraw: true,
            used: true,
        }
    }

    /// Puts the focus in the search field.
    pub(super) fn focus_search(&mut self) {
        self.focus = Focus::Sidebar;
        self.sidebar_ui.set_focus(Some(SEARCH_FIELD));
    }

    /// The navigation's pages, with a dot on those that Changed lists something of. While a search
    /// shows, none is active and those it found nothing on are dim.
    pub(super) fn nav_sections(&self, env: SettingsEnv<'_>) -> Vec<NavSection> {
        let SettingsEnv {
            host, preferences, ..
        } = env;
        let changed = changed_entries(host, preferences, self.chart);
        let mut sections = pages::nav_sections(host, self.chart, &self.page, changed.total());
        pages::mark_changed(host, self.chart, &mut sections, &changed);
        if !self.query.is_empty() {
            for item in sections.iter_mut().flat_map(|section| &mut section.items) {
                item.active = false;
            }
            let results = search_fields(env, self.chart, &self.query);
            pages::dim_unmatched(host, self.chart, &mut sections, &results);
        }
        sections
    }
}
