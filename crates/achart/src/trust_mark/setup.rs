//! First-start trust mark setup screen built on `achart-ui` and theme tokens (VISION §3, #31).
//!
//! Covers the active window above every plugin surface until the user chooses a symbol and
//! opaque colour and explicitly confirms (`SETTINGS.md` §1: trust screens confirm).

use achart_desktop::{Cursor, LogicalSize, TextArea, TrustMark};
use achart_draw::input::{
    Input, Key as InputKey, KeyState, NamedKey, PointerEvent, TextEvent, TouchEvent, WheelEvent,
};
use achart_draw::text::{Measure, Metrics, Run};
use achart_draw::theme::{ColorToken, FontToken, LengthToken, Lengths, Theme, WeightToken};
use achart_draw::{Color, Command, Length, Paint, Point, Rect};
use achart_ui::{
    Area, Axis, Button, ButtonIcon, ButtonKind, Choices, FieldLook, Gap, Grid, Handler, Key,
    RowHeight, Scroll, Stack, SwatchTile, TextField, TextStyle, Track, Ui, Widget,
};

use super::{format_hex_color, parse_hex_color};
use crate::panel::{SCREEN_STEP, floating, rounded};

/// Heading drawn beside the live trust mark badge preview.
const HEADING: &str = "Choose trust mark";

/// Maximum panel width in logical pixels, matching the engine's trust screen proportions.
const MAX_PANEL_WIDTH: f32 = 580.0;

/// Maximum panel height in logical pixels so controls stay compact on tall displays.
const MAX_PANEL_HEIGHT: f32 = 540.0;

/// Symbols offered at first start, each of them in the bundled Inter.
pub(crate) const SYMBOL_PRESETS: [&str; 8] = ["◆", "▲", "●", "★", "■", "♥", "☀", "❖"];

/// Curated opaque colours offered at first start, avoiding purple (`250°..=340°`).
pub(crate) const COLOR_PRESETS: [(&str, Color); 8] = [
    ("Teal", Color::rgb(11, 114, 133)),
    ("Crimson", Color::rgb(201, 42, 42)),
    ("Forest", Color::rgb(43, 138, 62)),
    ("Amber", Color::rgb(217, 119, 6)),
    ("Cobalt", Color::rgb(29, 78, 216)),
    ("Coral", Color::rgb(217, 72, 15)),
    ("Olive", Color::rgb(102, 168, 15)),
    ("Slate", Color::rgb(71, 85, 105)),
];

/// How wide a colour is with its name, in ems.
const COLOR_EMS: f32 = 7.0;
/// How wide the field for a symbol or colour of the user's own is, in ems: as narrow as a text
/// field gets.
const FIELD_EMS: f32 = 12.0;
/// The narrowest a body with presets and their field side by side is, in ems.
const NARROW_EMS: f32 = 42.0;

const SCROLL_KEY: Key = Key::named("trust_mark.setup.scroll");
const SYMBOL_KEYS: Key = Key::named("trust_mark.setup.symbol");
const SYMBOL_FIELD_KEY: Key = Key::named("trust_mark.setup.symbol_field");
const COLOR_KEYS: Key = Key::named("trust_mark.setup.color");
const COLOR_FIELD_KEY: Key = Key::named("trust_mark.setup.color_field");
const CONFIRM_KEY: Key = Key::named("trust_mark.setup.confirm");

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Symbol(String),
    PickColor(Color),
    EditColor(String),
    Confirm,
}

/// Short UI validation label for the current setup inputs (kept within 1-3 words per
/// `DESIGN-SYSTEM.md` §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkProblem {
    InvalidColour,
    InvalidSymbol,
}

impl MarkProblem {
    const fn label(self) -> &'static str {
        match self {
            Self::InvalidColour => "Invalid colour",
            Self::InvalidSymbol => "Invalid symbol",
        }
    }
}

/// Result of routing one input or IME text event through [`TrustMarkSetup`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SetupOutcome {
    /// Confirmed valid mark ready to persist, if the user clicked Save or pressed Enter.
    pub(crate) saved: Option<TrustMark>,
    /// Whether the window should redraw.
    pub(crate) redraw: bool,
}

/// Layout rectangles for the trust-mark setup dialog in window pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SetupLayout {
    window: Rect,
    panel: Rect,
    header_origin: Point,
    body: Rect,
}

impl Default for SetupLayout {
    fn default() -> Self {
        let zero = Rect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        Self {
            window: zero,
            panel: zero,
            header_origin: Point::new(0.0, 0.0),
            body: zero,
        }
    }
}

/// Interactive first-start screen for picking and confirming the user's [`TrustMark`].
#[derive(Debug)]
pub(crate) struct TrustMarkSetup {
    symbol: String,
    color_text: String,
    save_error: Option<&'static str>,
    ui: Ui,
    layout: SetupLayout,
    cursor: Cursor,
    text_area: Option<TextArea>,
}

impl TrustMarkSetup {
    /// Starts setup with the default curated symbol and colour selected.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self {
            symbol: SYMBOL_PRESETS[0].to_owned(),
            color_text: format_hex_color(COLOR_PRESETS[0].1),
            save_error: None,
            ui: Ui::new(),
            layout: SetupLayout::default(),
            cursor: Cursor::Arrow,
            text_area: None,
        }
    }

    /// Shows a short disk-write error label on the screen so the user can retry saving.
    pub(crate) fn set_save_failed(&mut self) {
        self.save_error = Some("Couldn't save");
    }

    /// Current pointer cursor over the setup screen.
    #[must_use]
    pub(crate) const fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Focused text field and caret in window pixels for IME positioning.
    #[must_use]
    pub(crate) fn text_area(&self) -> Option<TextArea> {
        self.text_area
    }

    /// Draws the setup screen over a window of `size`.
    pub(crate) fn draw(
        &mut self,
        theme: &Theme,
        size: LogicalSize<u32>,
        measure: &dyn Measure,
    ) -> Vec<Command> {
        let preview = self.current_mark();
        self.lay_out(theme, size, measure);
        let mut commands = Vec::new();
        draw_header(
            self.layout.header_origin,
            preview.as_ref().ok(),
            theme,
            measure,
            &mut commands,
        );
        let tree = self.build_tree(size_of(self.layout.body), theme);
        let lengths = Lengths::from_theme(theme);
        let frame = self.ui.view(
            &tree,
            Area {
                width: self.layout.body.width,
                height: self.layout.body.height,
                focused: true,
            },
            &lengths,
            measure,
        );
        commands.push(Command::Clip {
            offset: Point::new(self.layout.body.x, self.layout.body.y),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: self.layout.body.width,
                height: self.layout.body.height,
            },
            commands: frame.commands,
        });
        self.text_area = frame
            .text_area
            .map(|area| translate_text_area(area, self.layout.body.x, self.layout.body.y));
        let mut drawn = vec![fill(self.layout.window, ColorToken::Scrim)];
        drawn.extend(floating(theme, SCREEN_STEP, self.layout.panel, commands));
        drawn
    }

    /// Routes pointer, wheel, touch or key input into the setup screen.
    pub(crate) fn input(
        &mut self,
        input: &Input,
        theme: &Theme,
        size: LogicalSize<u32>,
        measure: &dyn Measure,
    ) -> SetupOutcome {
        self.lay_out(theme, size, measure);
        let tree = self.build_tree(size_of(self.layout.body), theme);
        let lengths = Lengths::from_theme(theme);
        let local = local_input(input, self.layout.body.x, self.layout.body.y);
        let response = self.ui.input(&tree, &local, &lengths, measure);
        self.cursor = to_cursor(response.cursor);
        let mut outcome = self.apply_messages(response.messages, response.redraw);
        // Handle Enter pressed while no text field holds focus (field Enter uses `on_submit`).
        if outcome.saved.is_none()
            && is_enter_press(input)
            && !response.used
            && let Some(mark) = self.confirm()
        {
            outcome.saved = Some(mark);
            outcome.redraw = true;
        }
        outcome
    }

    /// Routes IME text into the focused symbol or colour field, using the layout from the last
    /// [`draw`](Self::draw) or [`input`](Self::input).
    pub(crate) fn text(
        &mut self,
        event: &TextEvent,
        theme: &Theme,
        measure: &dyn Measure,
    ) -> SetupOutcome {
        let tree = self.build_tree(size_of(self.layout.body), theme);
        let lengths = Lengths::from_theme(theme);
        let response = self.ui.text(&tree, event, &lengths, measure);
        self.cursor = to_cursor(response.cursor);
        self.apply_messages(response.messages, response.redraw)
    }

    /// Places the panel in a window of `size`, as high as what it holds.
    fn lay_out(&mut self, theme: &Theme, size: LogicalSize<u32>, measure: &dyn Measure) {
        let preview = self.current_mark();
        let header = compute_header_height(preview.as_ref().ok(), theme, measure);
        let most = compute_layout(theme, size, header, f32::INFINITY);
        let tree = self.build_tree(size_of(most.body), theme);
        let area = Area {
            width: most.body.width,
            height: most.body.height,
            focused: true,
        };
        let lengths = Lengths::from_theme(theme);
        let content = self.ui.view(&tree, area, &lengths, measure).height;
        self.layout = compute_layout(theme, size, header, content.ceil());
    }

    fn current_mark(&self) -> Result<TrustMark, MarkProblem> {
        let color = parse_hex_color(&self.color_text).map_err(|_bad| MarkProblem::InvalidColour)?;
        TrustMark::new(self.symbol.clone(), color).map_err(|_bad| MarkProblem::InvalidSymbol)
    }

    fn confirm(&self) -> Option<TrustMark> {
        self.current_mark().ok()
    }

    fn apply_messages(&mut self, messages: Vec<Message>, mut redraw: bool) -> SetupOutcome {
        let mut saved = None;
        for message in messages {
            redraw = true;
            if message != Message::Confirm {
                self.save_error = None;
            }
            match message {
                Message::Symbol(symbol) => self.symbol = symbol,
                Message::PickColor(color) => self.color_text = format_hex_color(color),
                Message::EditColor(text) => self.color_text = text,
                Message::Confirm => saved = self.confirm(),
            }
        }
        SetupOutcome { saved, redraw }
    }

    /// The screen's widgets in a body of `width` and `height`.
    fn build_tree(&self, (width, height): (f32, f32), theme: &Theme) -> Widget<'static, Message> {
        let is_narrow = width < NARROW_EMS * theme.length(LengthToken::TextMd);
        let mark = self.current_mark();
        let problem = mark.as_ref().err().map(|problem| problem.label());
        Widget::Scroll(Scroll {
            key: SCROLL_KEY,
            height,
            child: Box::new(column(
                Gap::Large,
                vec![
                    self.symbol_section(is_narrow),
                    self.colour_section(mark.as_ref().ok(), theme, is_narrow),
                    footer(problem.or(self.save_error), problem.is_none()),
                ],
            )),
        })
    }

    /// The symbols to pick from, and at the end of their row a field for any other.
    fn symbol_section(&self, is_narrow: bool) -> Widget<'static, Message> {
        let chosen = SYMBOL_PRESETS.iter().position(|&one| one == self.symbol);
        let presets = Widget::Segmented(Choices {
            key: SYMBOL_KEYS,
            options: SYMBOL_PRESETS.map(Into::into).into(),
            selected: chosen.unwrap_or(SYMBOL_PRESETS.len()),
            sends_shown: false,
            label: "Symbol".into(),
            on_select: Some(Handler::new(|index: usize| {
                let picked = SYMBOL_PRESETS.get(index).copied();
                Message::Symbol(picked.unwrap_or_default().to_owned())
            })),
        });
        let field = text_field(SYMBOL_FIELD_KEY, &self.symbol, "Symbol", Message::Symbol);
        section("Symbol", presets, field, is_narrow)
    }

    /// The colours to pick from, with a tick on that of `mark`, and a field for any other.
    fn colour_section(
        &self,
        mark: Option<&TrustMark>,
        theme: &Theme,
        is_narrow: bool,
    ) -> Widget<'static, Message> {
        let children = COLOR_PRESETS
            .iter()
            .enumerate()
            .map(|(index, &(name, color))| {
                let chosen = mark.filter(|mark| mark.color() == color);
                Widget::SwatchTile(SwatchTile {
                    key: COLOR_KEYS.child(index as u64),
                    paint: Paint::Color(color),
                    name: name.into(),
                    shows_name: true,
                    tick: chosen.map(|mark| Paint::Color(mark.ink(theme))),
                    on_press: Message::PickColor(color),
                })
            })
            .collect();
        let columns = if is_narrow { 2 } else { 4 };
        let presets = Widget::Grid(Grid {
            columns,
            widths: vec![Track::Ems(COLOR_EMS); columns],
            rows: RowHeight::Fit,
            gap: Gap::Small,
            children,
        });
        let field = text_field(
            COLOR_FIELD_KEY,
            &self.color_text,
            "Colour",
            Message::EditColor,
        );
        section("Colour", presets, field, is_narrow)
    }
}

/// A group: its `name`, then `presets` with `field` at the end of their row, or under them if the
/// screen `is_narrow`.
fn section(
    name: &'static str,
    presets: Widget<'static, Message>,
    field: Widget<'static, Message>,
    is_narrow: bool,
) -> Widget<'static, Message> {
    let widths = if is_narrow {
        vec![Track::Fill]
    } else {
        vec![Track::Fill, Track::Ems(FIELD_EMS)]
    };
    let row = Widget::Grid(Grid {
        columns: widths.len(),
        widths,
        rows: RowHeight::Fit,
        gap: Gap::Medium,
        children: vec![presets, field],
    });
    // A text field's label is for screen readers only, so the heading names the group.
    column(
        Gap::Medium,
        vec![Widget::styled(name, TextStyle::Muted), row],
    )
}

fn size_of(rect: Rect) -> (f32, f32) {
    (rect.width, rect.height)
}

fn column(gap: Gap, children: Vec<Widget<'static, Message>>) -> Widget<'static, Message> {
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap,
        padding: Gap::None,
        children,
    })
}

fn text_field(
    key: Key,
    text: &str,
    label: &'static str,
    on_change: fn(String) -> Message,
) -> Widget<'static, Message> {
    Widget::TextField(TextField {
        key,
        text: text.to_owned().into(),
        label: label.into(),
        placeholder: "".into(),
        look: FieldLook::Box,
        on_change: Some(Handler::new(on_change)),
        on_submit: Some(Message::Confirm),
    })
}

/// Save at the right, off unless `enabled`, and `warning` on its line, so that one that comes or goes
/// moves nothing.
fn footer(warning: Option<&'static str>, enabled: bool) -> Widget<'static, Message> {
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Small,
        padding: Gap::None,
        children: vec![
            Widget::styled(warning.unwrap_or_default(), TextStyle::Warning),
            Widget::Fill,
            Widget::Button(Button {
                icon: ButtonIcon::None,
                key: CONFIRM_KEY,
                label: "Save trust mark".into(),
                kind: ButtonKind::Primary,
                on_press: enabled.then_some(Message::Confirm),
            }),
        ],
    })
}

fn measure_heading(text: &str, size: f32, measure: &dyn Measure) -> Metrics {
    measure.measure(&Run {
        content: text,
        size,
        font: FontToken::Ui.into(),
        weight: WeightToken::Strong.into(),
    })
}

/// The badge's `(width, height)` for `symbol`: a square for one about as wide as high, as in the
/// plugin manager's title, and wider for a long one.
fn badge_size(symbol: &Metrics, size: f32, badge_pad: f32) -> (f32, f32) {
    let height = symbol.height().max(size) + badge_pad;
    let width = (symbol.advance + 2.0 * badge_pad).max(height);
    (width, if width < 1.5 * height { width } else { height })
}

fn compute_header_height(mark: Option<&TrustMark>, theme: &Theme, measure: &dyn Measure) -> f32 {
    let size = theme.length(LengthToken::TextLg);
    let badge_pad = theme.length(LengthToken::SmallSpace);
    let heading_height = measure_heading(HEADING, size, measure).height();
    // A header without a badge keeps its room, so the screen stays still while a colour is typed.
    let symbol = mark.map_or(SYMBOL_PRESETS[0], TrustMark::symbol);
    let symbol = measure_heading(symbol, size, measure);
    let badge_height = badge_size(&symbol, size, badge_pad).1;
    badge_height.max(heading_height)
}

/// Draws `mark`'s badge at `origin` and returns `(badge_width, badge_height)`.
fn draw_badge(
    origin: Point,
    mark: &TrustMark,
    theme: &Theme,
    measure: &dyn Measure,
    commands: &mut Vec<Command>,
) -> (f32, f32) {
    let size = theme.length(LengthToken::TextLg);
    let badge_pad = theme.length(LengthToken::SmallSpace);
    let symbol = measure_heading(mark.symbol(), size, measure);
    let (width, height) = badge_size(&symbol, size, badge_pad);
    let rect = Rect {
        x: origin.x,
        y: origin.y,
        width,
        height,
    };
    let symbol_x = origin.x + (width - symbol.advance) / 2.0;
    let symbol_y = origin.y + (height - symbol.height()) / 2.0 + symbol.ascent;
    let radius = theme.length(LengthToken::SmallRadius);
    commands.push(rounded(rect, radius, Paint::Color(mark.color())));
    commands.push(Command::Text {
        origin: Point::new(symbol_x, symbol_y),
        content: mark.symbol().to_owned(),
        size: Length::Pixels(size),
        color: Paint::Color(mark.ink(theme)),
        font: FontToken::Ui.into(),
        weight: WeightToken::Strong.into(),
    });
    (width, height)
}

fn draw_header(
    origin: Point,
    mark: Option<&TrustMark>,
    theme: &Theme,
    measure: &dyn Measure,
    commands: &mut Vec<Command>,
) {
    let size = theme.length(LengthToken::TextLg);
    let gap = theme.length(LengthToken::MediumSpace);
    let heading = measure_heading(HEADING, size, measure);
    let (heading_x, text_top) = match mark {
        Some(mark) => {
            let (width, height) = draw_badge(origin, mark, theme, measure, commands);
            (
                origin.x + width + gap,
                origin.y + (height - heading.height()) / 2.0,
            )
        }
        None => (origin.x, origin.y),
    };
    commands.push(Command::Text {
        origin: Point::new(heading_x, text_top + heading.ascent),
        content: HEADING.into(),
        size: Length::Pixels(size),
        color: Paint::Token(ColorToken::Text),
        font: FontToken::Ui.into(),
        weight: WeightToken::Strong.into(),
    });
}

/// Computes the centred setup panel and body rectangles for `size`, with a body of `content` high
/// if the window has the room.
fn compute_layout(
    theme: &Theme,
    size: LogicalSize<u32>,
    header_height: f32,
    content: f32,
) -> SetupLayout {
    let margin = theme.length(LengthToken::LargeSpace);
    let gap = theme.length(LengthToken::LargeSpace);
    // The widgets keep room for a focus ring at the edges of the body, and again at those of its
    // scroll area, so the body is this much larger on each side and its text lines up with the
    // header.
    let ring = 2.0 * theme.length(LengthToken::FocusWidth).max(0.0);
    #[expect(clippy::cast_precision_loss, reason = "window dimensions fit in f32")]
    let (window_width, window_height) = (size.width as f32, size.height as f32);
    let window = Rect {
        x: 0.0,
        y: 0.0,
        width: window_width,
        height: window_height,
    };
    let panel_width = (window_width - 2.0 * margin).clamp(0.0, MAX_PANEL_WIDTH);
    let around = 2.0 * margin + header_height + gap - 2.0 * ring;
    let panel_height = (content + around)
        .min(MAX_PANEL_HEIGHT)
        .min(window_height - 2.0 * margin)
        .max(0.0);
    let panel = Rect {
        x: ((window_width - panel_width) / 2.0).round(),
        y: ((window_height - panel_height) / 2.0).round(),
        width: panel_width,
        height: panel_height,
    };
    let header_origin = Point::new(panel.x + margin, panel.y + margin);
    let body_top = header_origin.y + header_height + gap;
    let body = Rect {
        x: panel.x + margin - ring,
        y: body_top - ring,
        width: (panel.width - 2.0 * (margin - ring)).max(0.0),
        height: (panel.y + panel.height - margin + 2.0 * ring - body_top).max(0.0),
    };
    SetupLayout {
        window,
        panel,
        header_origin,
        body,
    }
}

fn fill(rect: Rect, color: ColorToken) -> Command {
    Command::FillRects {
        color: Paint::Token(color),
        rects: vec![rect],
    }
}

fn local_input(input: &Input, dx: f32, dy: f32) -> Input {
    let at = |p: Point| Point::new(p.x - dx, p.y - dy);
    match *input {
        Input::Pointer(event) => Input::Pointer(PointerEvent {
            point: at(event.point),
            ..event
        }),
        Input::Wheel(event) => Input::Wheel(WheelEvent {
            point: at(event.point),
            ..event
        }),
        Input::Touch(event) => Input::Touch(TouchEvent {
            point: at(event.point),
            ..event
        }),
        Input::Key(ref event) => Input::Key(event.clone()),
    }
}

fn translate_text_area(area: achart_ui::TextArea, dx: f32, dy: f32) -> TextArea {
    let shift = |r: Rect| Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    };
    TextArea {
        field: shift(area.field),
        caret: shift(area.caret),
    }
}

/// Maps `achart-ui`'s cursor type onto `achart-desktop`'s distinct `Cursor` enum.
const fn to_cursor(cursor: achart_ui::Cursor) -> Cursor {
    match cursor {
        achart_ui::Cursor::Arrow => Cursor::Arrow,
        achart_ui::Cursor::Hand => Cursor::Hand,
        achart_ui::Cursor::Text => Cursor::Text,
        achart_ui::Cursor::ResizeLeftRight => Cursor::ResizeLeftRight,
    }
}

fn is_enter_press(input: &Input) -> bool {
    matches!(
        input,
        Input::Key(event) if event.key == InputKey::Named(NamedKey::Enter)
            && event.state == KeyState::Pressed
    )
}

#[cfg(test)]
mod tests;
