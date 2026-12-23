//! Layout geometry, coordinate translation and frame helpers for the Settings screen (#16).

use achart_desktop::{Cursor, LogicalSize, TextArea};
use achart_draw::input::{Input, PointerEvent, TouchEvent, WheelEvent};
use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke, shadow};
use achart_ui::{Area, Popover};

/// The dialog's largest size in Full mode.
pub(crate) const MAX_FULL_WIDTH: f32 = 1160.0;
pub(crate) const MAX_FULL_HEIGHT: f32 = 820.0;
/// Maximum panel width in Quick mode, matching the engine's `SettingsScreen`.
pub(crate) const MAX_QUICK_WIDTH: f32 = 640.0;
/// The widest a page's column gets, so a control stays near its label in a wide dialog.
pub(crate) const MAX_PAGE_WIDTH: f32 = 680.0;
/// Navigation width in Full mode on wide windows.
const SIDEBAR_WIDTH: f32 = 232.0;
/// Sidebar floor, unless 45% of the dialog is narrower.
const MIN_SIDEBAR_WIDTH: f32 = 150.0;
/// Target fraction of the dialog width given to the sidebar before clamping.
const SIDEBAR_RATIO: f32 = 0.28;
/// Maximum fraction of the dialog width given to the sidebar on narrow windows.
const MAX_SIDEBAR_RATIO: f32 = 0.45;

const EMPTY: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 0.0,
    height: 0.0,
};

/// Regions of the Settings overlay in window pixels, recomputed on draw and input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    /// Whole window area (for the background scrim).
    pub(crate) window: Rect,
    /// Outer dialog frame.
    pub(crate) dialog: Rect,
    /// The bar across the dialog's top.
    pub(crate) bar: Rect,
    /// Where the bar's title and buttons go.
    pub(crate) bar_content: Rect,
    /// The navigation's surface, from the bar to the dialog's foot. `None` in Quick mode.
    pub(crate) nav: Option<Rect>,
    /// The padded area inside [`nav`](Self::nav).
    pub(crate) sidebar: Option<Rect>,
    /// The page's title and buttons, above [`body`](Self::body). `None` in Quick mode.
    pub(crate) header: Option<Rect>,
    /// Main content area, where `SettingsScreen` draws a form.
    pub(crate) body: Rect,
    /// The part of [`body`](Self::body) the app's own pages draw in. A form keeps its own margin,
    /// so only the Quick panel, whose body reaches the dialog's edges, has these apart.
    pub(crate) pane: Rect,
    /// The radius of the dialog's corners, 0 for square ones.
    radius: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            window: EMPTY,
            dialog: EMPTY,
            bar: EMPTY,
            bar_content: EMPTY,
            nav: None,
            sidebar: None,
            header: None,
            body: EMPTY,
            pane: EMPTY,
            radius: 0.0,
        }
    }
}

impl Layout {
    /// Computes the dialog's regions for a window of `size` in `theme`.
    #[must_use]
    pub(crate) fn compute(theme: &Theme, size: LogicalSize<u32>, quick: bool) -> Self {
        let small = theme.length(LengthToken::SmallSpace);
        let margin = theme.length(LengthToken::LargeSpace);
        // `achart-ui` insets what it draws by a focus ring's reach.
        let ring = theme.length(LengthToken::FocusWidth);
        let control = theme.length(LengthToken::ControlHeight) + 2.0 * ring;
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (win_w, win_h) = (size.width as f32, size.height as f32);
        let window = Rect {
            width: win_w,
            height: win_h,
            ..EMPTY
        };
        let (max_w, max_h) = if quick {
            (MAX_QUICK_WIDTH, f32::INFINITY)
        } else {
            (MAX_FULL_WIDTH, MAX_FULL_HEIGHT)
        };
        let width = (win_w - 2.0 * margin).clamp(0.0, max_w);
        let height = (win_h - 2.0 * margin).clamp(0.0, max_h);
        let dialog = Rect {
            x: (win_w - width) / 2.0,
            y: (win_h - height) / 2.0,
            width,
            height,
        };
        let bar = Rect {
            height: (control + 2.0 * (small - ring)).min(height),
            ..dialog
        };
        let bar_content = Rect {
            x: bar.x + margin,
            y: bar.y + small - ring,
            width: (width - margin - small).max(0.0),
            height: (bar.height - 2.0 * (small - ring)).max(0.0),
        };
        let under_bar = Rect {
            y: bar.y + bar.height,
            height: height - bar.height,
            ..dialog
        };
        let framed = Self {
            window,
            dialog,
            bar,
            bar_content,
            nav: None,
            sidebar: None,
            header: None,
            body: under_bar,
            pane: inset(under_bar, margin),
            radius: theme.length(LengthToken::LargeRadius),
        };
        if quick {
            return framed;
        }
        framed.with_page(theme)
    }

    /// This layout with the navigation and a page's column in place of its whole body.
    fn with_page(self, theme: &Theme) -> Self {
        let pad = theme.length(LengthToken::MediumSpace);
        let margin = theme.length(LengthToken::LargeSpace);
        let ring = theme.length(LengthToken::FocusWidth);
        let under_bar = self.body;
        let nav_width = (under_bar.width * SIDEBAR_RATIO)
            .clamp(MIN_SIDEBAR_WIDTH, SIDEBAR_WIDTH)
            .min(under_bar.width * MAX_SIDEBAR_RATIO);
        let nav = Rect {
            width: nav_width,
            ..under_bar
        };
        // Twice the margin beside a page at its widest, less where that would squeeze it.
        let room = under_bar.width - nav_width;
        let beside = ((room - MAX_PAGE_WIDTH) / 2.0).clamp(margin, 2.0 * margin);
        let header = Rect {
            x: nav.x + nav_width + beside,
            y: under_bar.y + margin - ring,
            width: (room - 2.0 * beside).clamp(0.0, MAX_PAGE_WIDTH),
            height: theme.length(LengthToken::ControlHeight) + 2.0 * ring,
        };
        let top = header.y + header.height + pad - ring;
        let foot = under_bar.y + under_bar.height - pad;
        let body = Rect {
            y: top,
            height: (foot - top).max(0.0),
            ..header
        };
        Self {
            nav: Some(nav),
            sidebar: Some(inset(nav, pad)),
            header: Some(header),
            body,
            pane: body,
            ..self
        }
    }

    /// The window in the pixels of [`pane`](Self::pane), where a dropdown may open.
    pub(crate) fn window_from_pane(self) -> Rect {
        Rect {
            x: self.window.x - self.pane.x,
            y: self.window.y - self.pane.y,
            ..self.window
        }
    }

    /// Logical size of [`body`](Self::body) for [`achart_desktop::SettingsScreen::draw`].
    #[must_use]
    pub(crate) fn body_size(self) -> LogicalSize<u32> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "non-negative window dimensions fit in u32"
        )]
        LogicalSize::new(
            self.body.width.max(0.0).round() as u32,
            self.body.height.max(0.0).round() as u32,
        )
    }
}

/// Draws the scrim, then the dialog: the page's surface with the bar's and the navigation's over
/// it, lines between them and an outline.
pub(crate) fn frame_commands(layout: Layout) -> Vec<Command> {
    let radius = layout.radius;
    let corners = |top: f32, bottom_left: f32| [top, top, 0.0, bottom_left];
    let mut commands = vec![
        fill(layout.window, ColorToken::Scrim),
        Command::Shadow {
            rect: layout.dialog,
            radius: Length::Pixels(radius),
            color: Paint::Token(ColorToken::Shadow),
            offset: Length::Token(LengthToken::ShadowOffset),
            blur: Length::Token(LengthToken::ShadowBlur),
        },
        surface(layout.dialog, [radius; 4], ColorToken::Background),
        surface(layout.bar, corners(radius, 0.0), ColorToken::Chrome),
    ];
    let foot = layout.bar.y + layout.bar.height;
    let mut lines = vec![[
        Point::new(layout.dialog.x, foot),
        Point::new(layout.dialog.x + layout.dialog.width, foot),
    ]];
    if let Some(nav) = layout.nav {
        commands.push(surface(nav, corners(0.0, radius), ColorToken::Surface1));
        let right = nav.x + nav.width;
        lines.push([
            Point::new(right, nav.y),
            Point::new(right, nav.y + nav.height),
        ]);
    }
    let thin = |color| Stroke {
        color: Paint::Token(color),
        width: Length::Token(LengthToken::ThinLineWidth),
        dash: Dash::SOLID,
    };
    commands.push(Command::Segments {
        stroke: thin(ColorToken::Divider),
        segments: lines,
    });
    let mut outline = outline(layout.dialog, [radius; 4]);
    outline.extend(outline.first().copied());
    commands.push(Command::Polyline {
        stroke: thin(ColorToken::Border),
        points: outline,
    });
    commands
}

/// `rect` filled with `color`, its corners of `radii`, clockwise from the top left.
fn surface(rect: Rect, radii: [f32; 4], color: ColorToken) -> Command {
    let outline = outline(rect, radii);
    // The shape is convex, so triangles from any one of its points fill it.
    let from = outline.first().copied();
    Command::FillTriangles {
        color: Paint::Token(color),
        triangles: from.map_or_else(Vec::new, |from| shadow::fan(from, &outline)),
    }
}

/// The outline of `rect` with corners of `radii`, clockwise from the top left. The engine rounds
/// all four corners alike, so each comes from an outline of its own radius.
fn outline(rect: Rect, radii: [f32; 4]) -> Vec<Point> {
    let mut points = Vec::new();
    for (corner, radius) in radii.into_iter().enumerate() {
        let round = shadow::rounded_outline(rect, radius);
        let arc = round.len() / radii.len();
        points.extend(round.into_iter().skip(corner * arc).take(arc));
    }
    points
}

/// Builds an `achart-ui` layout [`Area`] from `rect` and `focused`.
pub(crate) fn area_of(rect: Rect, focused: bool) -> Area {
    Area {
        width: rect.width,
        height: rect.height,
        focused,
    }
}

/// Shrinks `rect` inward on every edge by `pad`, clamping dimensions to zero.
pub(crate) fn inset(rect: Rect, pad: f32) -> Rect {
    Rect {
        x: rect.x + pad,
        y: rect.y + pad,
        width: (rect.width - 2.0 * pad).max(0.0),
        height: (rect.height - 2.0 * pad).max(0.0),
    }
}

/// Wraps `commands`, which `theme` draws on surface step `step`, in a clip positioned at `rect`,
/// followed by any unclipped `popover`, on step 2. Colours such as a selected row's are relative
/// to the surface under them, and the window resolves whatever is left as on the background.
pub(crate) fn clipped_frame(
    theme: &Theme,
    step: u8,
    rect: Rect,
    mut commands: Vec<Command>,
    popover: Option<Popover>,
) -> Vec<Command> {
    theme.resolve_tokens(&mut commands, step);
    let mut out = vec![Command::Clip {
        offset: Point::new(rect.x, rect.y),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: rect.width,
            height: rect.height,
        },
        commands,
    }];
    if let Some(mut popover) = popover {
        theme.resolve_tokens(&mut popover.commands, 2);
        out.extend(translate_commands(popover.commands, rect.x, rect.y));
    }
    out
}

/// Converts an `achart-ui` cursor to a desktop [`Cursor`].
pub(crate) const fn to_cursor(cursor: achart_ui::Cursor) -> Cursor {
    match cursor {
        achart_ui::Cursor::Arrow => Cursor::Arrow,
        achart_ui::Cursor::Hand => Cursor::Hand,
        achart_ui::Cursor::Text => Cursor::Text,
        achart_ui::Cursor::ResizeLeftRight => Cursor::ResizeLeftRight,
    }
}

/// Shifts draw commands by `(dx, dy)`.
///
/// For [`Command::Clip`], only `offset` shifts; `rect` and inner commands stay clip-local on
/// purpose so child draw lists don't shift twice.
pub(crate) fn translate_commands(mut commands: Vec<Command>, dx: f32, dy: f32) -> Vec<Command> {
    let point = |p: &mut Point| {
        p.x += dx;
        p.y += dy;
    };
    let rect = |r: &mut Rect| {
        r.x += dx;
        r.y += dy;
    };
    for command in &mut commands {
        match command {
            Command::FillRects { rects, .. } | Command::StrokeRects { rects, .. } => {
                rects.iter_mut().for_each(rect);
            }
            Command::Shadow { rect: surface, .. } => rect(surface),
            Command::FillTriangles { triangles, .. } => {
                triangles.iter_mut().flatten().for_each(point);
            }
            Command::Segments { segments, .. } => segments.iter_mut().flatten().for_each(point),
            Command::Polyline { points, .. } => points.iter_mut().for_each(point),
            Command::Text { origin, .. } => point(origin),
            Command::Clip { offset, .. } => point(offset),
        }
    }
    commands
}

/// Shifts pointer, wheel and touch coordinates of `input` into a pane whose top-left is `(dx, dy)`.
pub(crate) fn local_input(input: &Input, dx: f32, dy: f32) -> Input {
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

/// Shifts an IME [`TextArea`] from pane-local coordinates into window pixels.
pub(crate) fn translate_text_area(area: TextArea, dx: f32, dy: f32) -> TextArea {
    let move_rect = |r: Rect| Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    };
    TextArea {
        field: move_rect(area.field),
        caret: move_rect(area.caret),
    }
}

/// Whether `point` lies inside `rect` (half-open on the right and bottom edges so adjacent
/// regions don't overlap on a shared boundary).
pub(crate) fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.x < rect.x + rect.width
        && point.y >= rect.y
        && point.y < rect.y + rect.height
}

fn fill(rect: Rect, color: ColorToken) -> Command {
    Command::FillRects {
        color: Paint::Token(color),
        rects: vec![rect],
    }
}
