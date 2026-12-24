//! Layout geometry, coordinate translation and frame helpers for the Settings screen (#16).

use achart_desktop::{Cursor, LogicalSize, TextArea};
use achart_draw::input::{Input, PointerEvent, TouchEvent, WheelEvent};
use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke, shadow};
use achart_ui::{Area, Popover};

use crate::panel::{POPOVER_STEP, cast_shadow, inset};

/// The dialog's largest size in Full mode.
pub(crate) const MAX_FULL_WIDTH: f32 = 1160.0;
pub(crate) const MAX_FULL_HEIGHT: f32 = 820.0;
/// Maximum panel width in Quick mode, matching the engine's `SettingsScreen`.
pub(crate) const MAX_QUICK_WIDTH: f32 = 640.0;
/// The widest a page's column gets, so a control stays near its label in a wide dialog.
pub(crate) const MAX_PAGE_WIDTH: f32 = 680.0;
/// The preview's widths, the first that leaves the page enough room.
const PREVIEW_WIDTHS: [f32; 2] = [300.0, 260.0];
/// The narrowest a page gets beside a preview, its margins included.
const MIN_PAGE_WIDTH: f32 = 480.0;
/// How tall the preview's chart is, where the dialog has room.
const PREVIEW_HEIGHT: f32 = 300.0;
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

/// How much of a window's top and foot the shell's bars take, 0 for a bar it doesn't draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ShellBars {
    pub(crate) top: f32,
    pub(crate) foot: f32,
}

/// The window the dialog is in. The dialog goes between its bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub(crate) size: LogicalSize<u32>,
    pub(crate) bars: ShellBars,
}

impl From<LogicalSize<u32>> for Room {
    fn from(size: LogicalSize<u32>) -> Self {
        let bars = ShellBars::default();
        Self { size, bars }
    }
}

impl Room {
    fn window(self) -> Rect {
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (width, height) = (self.size.width as f32, self.size.height as f32);
        Rect {
            width,
            height,
            ..EMPTY
        }
    }

    /// Where the dialog of `shape` goes: `space.medium` from each bar, so it covers none of their
    /// labels, or with the margin it has at its sides where there is no bar.
    fn dialog(self, theme: &Theme, shape: Shape) -> Rect {
        let margin = theme.length(LengthToken::LargeSpace);
        let window = self.window();
        let beside = |bar: f32| {
            if bar > 0.0 {
                // On whole pixels its edges stay sharp.
                (bar + theme.length(LengthToken::MediumSpace)).ceil()
            } else {
                margin
            }
        };
        let top = beside(self.bars.top).min(window.height);
        // The line along its foot is drawn under its edge, and the one along its top inside it.
        let line = if self.bars.foot > 0.0 {
            theme.length(LengthToken::ThinLineWidth)
        } else {
            0.0
        };
        let free = (window.height - top - beside(self.bars.foot) - line).max(0.0);
        let (max_width, max_height) = match shape {
            Shape::Full | Shape::FullWithPreview => (MAX_FULL_WIDTH, MAX_FULL_HEIGHT),
            Shape::Quick { height } => (MAX_QUICK_WIDTH, height.unwrap_or(f32::INFINITY)),
        };
        let width = (window.width - 2.0 * margin).clamp(0.0, max_width);
        let height = free.min(max_height);
        Rect {
            x: (window.width - width) / 2.0,
            y: match shape {
                // The whole dialog hangs from the top bar.
                Shape::Full | Shape::FullWithPreview => top,
                // A panel as tall as its form is in the middle.
                Shape::Quick { .. } => (top + (free - height) / 2.0).floor(),
            },
            width,
            height,
        }
    }
}

/// Which of its two shapes the dialog has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    /// With the navigation beside the page.
    Full,
    /// As [`Full`](Self::Full), with a preview of the chart on the page's other side, if there is
    /// room for one.
    FullWithPreview,
    /// The page of one object alone, at most `height` tall, which is what its form needs.
    Quick { height: Option<f32> },
}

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
    /// The page's title and buttons.
    pub(crate) header: Rect,
    /// The row under the title that says whose values a page of settings changes.
    pub(crate) scopes: Rect,
    /// Where the content of a page without that row goes: under the header.
    pub(crate) pane: Rect,
    /// Where a page's fields go: under [`scopes`](Self::scopes).
    pub(crate) form: Rect,
    /// Where the fields of a page that draws them itself go, so that they end up in the same place:
    /// `achart-ui` insets a scrolled column by two focus rings' reach, which the engine's form
    /// makes up for.
    pub(crate) fields: Rect,
    /// Where a page's table goes, closer under [`scopes`](Self::scopes), since it starts with its
    /// headings.
    pub(crate) table: Rect,
    /// The surface of the preview, from the bar to the dialog's foot, if there is one.
    pub(crate) preview: Option<Rect>,
    /// The height of the line between [`scopes`](Self::scopes) and what is under them.
    rule: f32,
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
            header: EMPTY,
            scopes: EMPTY,
            pane: EMPTY,
            form: EMPTY,
            fields: EMPTY,
            table: EMPTY,
            preview: None,
            rule: 0.0,
            radius: 0.0,
        }
    }
}

impl Layout {
    /// Computes the dialog's regions in the window `room` in `theme`.
    #[must_use]
    pub(crate) fn compute(theme: &Theme, room: impl Into<Room>, shape: Shape) -> Self {
        let small = theme.length(LengthToken::SmallSpace);
        let margin = theme.length(LengthToken::LargeSpace);
        // `achart-ui` insets what it draws by a focus ring's reach.
        let ring = theme.length(LengthToken::FocusWidth);
        let control = theme.length(LengthToken::ControlHeight) + 2.0 * ring;
        let room = room.into();
        let dialog = room.dialog(theme, shape);
        let bar = Rect {
            height: (control + 2.0 * (small - ring)).min(dialog.height),
            ..dialog
        };
        let bar_content = Rect {
            x: bar.x + margin,
            y: bar.y + small - ring,
            width: (bar.width - margin - small).max(0.0),
            height: (bar.height - 2.0 * (small - ring)).max(0.0),
        };
        let under_bar = Rect {
            y: bar.y + bar.height,
            height: dialog.height - bar.height,
            ..dialog
        };
        let framed = Self {
            window: room.window(),
            dialog,
            bar,
            bar_content,
            radius: theme.length(LengthToken::LargeRadius),
            ..Self::default()
        };
        framed.with_columns(theme, shape, under_bar)
    }

    /// This layout with the columns of `under_bar`: a page, beside the navigation and the preview if
    /// `shape` has them.
    fn with_columns(self, theme: &Theme, shape: Shape, under_bar: Rect) -> Self {
        let has_nav = !matches!(shape, Shape::Quick { .. });
        let margin = theme.length(LengthToken::LargeSpace);
        let nav_width = if has_nav {
            (under_bar.width * SIDEBAR_RATIO)
                .clamp(MIN_SIDEBAR_WIDTH, SIDEBAR_WIDTH)
                .min(under_bar.width * MAX_SIDEBAR_RATIO)
        } else {
            0.0
        };
        let nav = Rect {
            width: nav_width,
            ..under_bar
        };
        // Twice the margin beside a page at its widest or by a preview, so its edge stays where it
        // is from page to page, and less where that would squeeze it.
        let mut room = under_bar.width - nav_width;
        let preview = (shape == Shape::FullWithPreview)
            .then(|| preview_width(room))
            .flatten()
            .map(|width| {
                room -= width;
                Rect {
                    x: nav.x + nav_width + room,
                    width,
                    ..under_bar
                }
            });
        let beside = if preview.is_some() {
            2.0 * margin
        } else {
            ((room - MAX_PAGE_WIDTH) / 2.0).clamp(margin, 2.0 * margin)
        };
        let page = Rect {
            x: nav.x + nav_width + beside,
            width: (room - 2.0 * beside).clamp(0.0, MAX_PAGE_WIDTH),
            ..under_bar
        };
        Self {
            nav: has_nav.then_some(nav),
            sidebar: has_nav.then(|| {
                let pad = theme.length(LengthToken::MediumSpace);
                // `achart-ui` insets a scrolled column by two rings' reach, so a row's fill starts
                // `pad` from the navigation's edges, and the search field has that around it.
                let reach = 2.0 * theme.length(LengthToken::FocusWidth);
                let rows = inset(nav, pad);
                let ring = theme.length(LengthToken::FocusWidth);
                let top = (theme.length(LengthToken::SmallSpace) - ring).max(0.0);
                Rect {
                    x: rows.x - reach,
                    y: nav.y + top,
                    width: rows.width + 2.0 * reach,
                    height: (nav.height - top - pad).max(0.0),
                }
            }),
            preview,
            ..self.with_rows(theme, has_nav, page)
        }
    }

    /// This layout with the parts of `page` under each other. A page beside the navigation has the
    /// design's room above its title and between its parts, and the panel of one object is tighter.
    fn with_rows(self, theme: &Theme, has_nav: bool, page: Rect) -> Self {
        let pad = theme.length(LengthToken::MediumSpace);
        let margin = theme.length(LengthToken::LargeSpace);
        let ring = theme.length(LengthToken::FocusWidth);
        let (above, between, slack) = if has_nav {
            (margin + pad, margin, ring)
        } else {
            (margin, pad, 0.0)
        };
        let row = |y: f32| Rect {
            y,
            height: theme.length(LengthToken::ControlHeight) + 2.0 * ring,
            ..page
        };
        let foot = page.y + page.height - pad;
        let below = |top: f32| Rect {
            y: top,
            height: (foot - top).max(0.0),
            ..page
        };
        let header = row(page.y + above + slack - ring);
        let under_header = header.y + header.height;
        let scopes = row(under_header + between + slack - 2.0 * ring);
        let rule = scopes.y + scopes.height + f32::midpoint(between, pad) - ring;
        let form = rule + between + 1.5 * slack;
        Self {
            header,
            scopes,
            rule,
            pane: below(under_header + between - ring),
            form: below(form),
            fields: Rect {
                x: page.x - 2.0 * ring,
                width: page.width + 4.0 * ring,
                ..below(form - 2.0 * ring)
            },
            table: below(rule + pad),
            ..self
        }
    }

    /// The line between a page's scopes and what is under them, as wide as the title and the views
    /// over it.
    pub(crate) fn scopes_rule(self, theme: &Theme) -> Command {
        let y = self.rule;
        // `achart-ui` insets what it draws by a focus ring's reach.
        let ring = theme.length(LengthToken::FocusWidth);
        let (left, right) = (
            self.header.x + ring,
            self.header.x + self.header.width - ring,
        );
        Command::Segments {
            stroke: Stroke {
                color: Paint::Token(ColorToken::Divider),
                width: Length::Token(LengthToken::ThinLineWidth),
                dash: Dash::SOLID,
            },
            segments: vec![[Point::new(left, y), Point::new(right, y)]],
        }
    }

    /// Where the preview's title and its chart go, if there is one.
    pub(crate) fn preview_parts(self, theme: &Theme) -> Option<(Rect, Rect)> {
        let inner = inset(self.preview?, theme.length(LengthToken::LargeSpace));
        let title = Rect {
            height: theme.length(LengthToken::ControlHeight),
            ..inner
        };
        let chart = Rect {
            y: title.y + title.height,
            height: (inner.height - title.height).min(PREVIEW_HEIGHT),
            ..inner
        };
        Some((title, chart))
    }

    /// The window in the pixels of the region `at`, where its lists may open.
    pub(crate) fn window_from(self, at: Rect) -> Rect {
        Rect {
            x: self.window.x - at.x,
            y: self.window.y - at.y,
            ..self.window
        }
    }
}

/// The width of a preview beside a page with `room` for both, or `None` if the page needs it.
fn preview_width(room: f32) -> Option<f32> {
    PREVIEW_WIDTHS
        .into_iter()
        .find(|width| room - width >= MIN_PAGE_WIDTH)
}

/// The line across a card that fills `rect` at `y`, from edge to edge, between what the card says
/// and what it offers.
pub(super) fn card_rule(theme: &Theme, rect: Rect, y: f32) -> Vec<Command> {
    let ends = [rect.x, rect.x + rect.width].map(|x| Point::new(x, y));
    let mut line = vec![Command::Segments {
        stroke: thin(ColorToken::Divider),
        segments: vec![ends],
    }];
    theme.resolve_tokens(&mut line, POPOVER_STEP);
    line
}

/// The track of the switch in `switch` drawn on to the end of `button` right after it, so the two
/// read as one control. The switch's own track has round corners there, which this fills up.
pub(super) fn track_end(theme: &Theme, switch: Rect, button: Rect) -> Vec<Command> {
    let radius = theme.length(LengthToken::SmallRadius);
    let after = switch.x + switch.width;
    let end = Rect {
        x: after,
        width: button.x + button.width - after,
        ..switch
    };
    let rounded = outline(end, [0.0, radius, radius, 0.0]);
    let mut triangles = rounded
        .first()
        .map_or_else(Vec::new, |&from| shadow::fan(from, &rounded));
    // The points go clockwise from the top left corner, as many on each corner's arc, so the arcs
    // at the switch's right end are the second and the third.
    let round = shadow::rounded_outline(switch, radius);
    let arc = round.len() / 4;
    let (top, foot) = (switch.y, switch.y + switch.height);
    for (corner, y) in [(1, top), (2, foot)] {
        let corner_arc: Vec<Point> = round.iter().copied().skip(corner * arc).take(arc).collect();
        let edges = corner_arc.windows(2);
        triangles.extend(edges.filter_map(|edge| {
            let [from, to] = edge else {
                return None;
            };
            Some([Point::new(after, y), *from, *to])
        }));
    }
    let mut commands = vec![Command::FillTriangles {
        color: Paint::Token(ColorToken::Track),
        triangles,
    }];
    theme.resolve_tokens(&mut commands, Theme::BACKGROUND_STEP);
    commands
}

/// A line of `color` and `width` round the control in `rect`, whose outer edge is `reach` outside
/// it, as `achart-ui` draws a control's outline and the ring round one.
pub(super) fn round_line(
    theme: &Theme,
    (color, width): (ColorToken, LengthToken),
    rect: Rect,
    reach: f32,
) -> Command {
    let middle = reach - theme.length(width) / 2.0;
    let radius = theme.length(LengthToken::SmallRadius) + reach;
    let mut points = outline(inset(rect, -middle), [radius; 4]);
    points.extend(points.first().copied());
    Command::Polyline {
        stroke: Stroke {
            color: Paint::Token(color),
            width: Length::Token(width),
            dash: Dash::SOLID,
        },
        points,
    }
}

/// The outline of `rect`, in the divider's colour.
pub(super) fn frame_line(rect: Rect) -> Command {
    Command::StrokeRects {
        stroke: thin(ColorToken::Divider),
        rects: vec![rect],
    }
}

/// A line of `color` as thin as the theme draws one.
fn thin(color: ColorToken) -> Stroke {
    Stroke {
        color: Paint::Token(color),
        width: Length::Token(LengthToken::ThinLineWidth),
        dash: Dash::SOLID,
    }
}

/// Draws the scrim, then the dialog: the page's surface with the bar's and the navigation's over
/// it, lines between them and an outline.
pub(crate) fn frame_commands(layout: Layout) -> Vec<Command> {
    let radius = layout.radius;
    let corners = |top: f32, bottom_left: f32| [top, top, 0.0, bottom_left];
    let mut commands = vec![
        fill(layout.window, ColorToken::Scrim),
        cast_shadow(layout.dialog, radius),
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
    if let Some(preview) = layout.preview {
        lines.push([
            Point::new(preview.x, preview.y),
            Point::new(preview.x, preview.y + preview.height),
        ]);
    }
    commands.push(Command::Segments {
        stroke: thin(ColorToken::Divider),
        segments: lines,
    });
    let mut outline = outline(layout.dialog, [radius; 4]);
    outline.extend(outline.first().copied());
    commands.push(Command::Polyline {
        stroke: thin(ColorToken::Divider),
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

/// Wraps `commands`, which `theme` draws on surface step `step`, in a clip positioned at `rect`,
/// followed by any unclipped `popover`, on the step of menus. Colours such as a selected row's are
/// relative to the surface under them, and the window resolves whatever is left as on the
/// background.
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
    if let Some(popover) = popover {
        let mut list = popover.commands;
        theme.resolve_tokens(&mut list, POPOVER_STEP);
        out.extend(translate_commands(list, rect.x, rect.y));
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

/// The rectangle around what `command` fills, if it is a fill.
pub(crate) fn filled(command: &Command) -> Option<Rect> {
    let points: Vec<Point> = match command {
        Command::FillRects { rects, .. } => return rects.first().copied(),
        Command::FillTriangles { triangles, .. } => triangles.iter().flatten().copied().collect(),
        Command::Shadow { .. }
        | Command::Segments { .. }
        | Command::Polyline { .. }
        | Command::StrokeRects { .. }
        | Command::Text { .. }
        | Command::Clip { .. } => return None,
    };
    let first = *points.first()?;
    let (least, most) = points.iter().fold((first, first), |(least, most), point| {
        (
            Point::new(least.x.min(point.x), least.y.min(point.y)),
            Point::new(most.x.max(point.x), most.y.max(point.y)),
        )
    });
    Some(Rect {
        x: least.x,
        y: least.y,
        width: most.x - least.x,
        height: most.y - least.y,
    })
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
