//! Layout geometry, coordinate translation and frame helpers for the Settings screen (#16).

use achart_desktop::{Cursor, LogicalSize, TextArea};
use achart_draw::input::{Input, PointerEvent, TouchEvent, WheelEvent};
use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke};
use achart_ui::{Area, Popover};

/// Maximum dialog width in Full mode (220 px sidebar + 640 px form pane).
pub(crate) const MAX_FULL_WIDTH: f32 = 860.0;
/// Maximum panel width in Quick mode, matching the engine's `SettingsScreen`.
pub(crate) const MAX_QUICK_WIDTH: f32 = 640.0;
/// Sidebar width in Full mode on wide windows.
const SIDEBAR_WIDTH: f32 = 220.0;
/// Sidebar floor, unless 45% of the dialog is narrower.
const MIN_SIDEBAR_WIDTH: f32 = 150.0;
/// Target fraction of the dialog width given to the sidebar before clamping.
const SIDEBAR_RATIO: f32 = 0.28;
/// Maximum fraction of the dialog width given to the sidebar on narrow windows.
const MAX_SIDEBAR_RATIO: f32 = 0.45;
/// Header vertical padding budget in multiples of `MediumSpace` (top/bottom margins plus button
/// vertical inset).
const HEADER_PADDING_UNITS: f32 = 4.0;

/// Regions of the Settings overlay in window pixels, recomputed on draw and input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Layout {
    /// Whole window area (for the background scrim).
    pub(crate) window: Rect,
    /// Outer dialog frame.
    pub(crate) dialog: Rect,
    /// Left navigation sidebar (inner padded area), `None` in Quick mode.
    pub(crate) sidebar: Option<Rect>,
    /// Vertical divider x-coordinate between sidebar and right pane.
    pub(crate) divider_x: Option<f32>,
    /// Right-pane header (or Quick-mode top bar), inner padded area.
    pub(crate) header: Rect,
    /// Main right-pane content area where `SettingsScreen` or another view draws.
    pub(crate) body: Rect,
}

impl Default for Layout {
    fn default() -> Self {
        let zero = Rect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        Self {
            window: zero,
            dialog: zero,
            sidebar: None,
            divider_x: None,
            header: zero,
            body: zero,
        }
    }
}

/// Horizontal split of the dialog between optional sidebar and right pane.
struct Split {
    sidebar: Option<Rect>,
    divider_x: Option<f32>,
    right_x: f32,
    right_width: f32,
}

impl Layout {
    /// Computes dialog, sidebar, header and body rectangles for `size` in `theme`.
    #[must_use]
    pub(crate) fn compute(theme: &Theme, size: LogicalSize<u32>, quick: bool) -> Self {
        let margin = theme.length(LengthToken::LargeSpace);
        let pad = theme.length(LengthToken::MediumSpace);
        #[expect(clippy::cast_precision_loss, reason = "window sizes fit in f32")]
        let (win_w, win_h) = (size.width as f32, size.height as f32);
        let window = Rect {
            x: 0.0,
            y: 0.0,
            width: win_w,
            height: win_h,
        };
        let max_w = if quick {
            MAX_QUICK_WIDTH
        } else {
            MAX_FULL_WIDTH
        };
        let dialog_w = (win_w - 2.0 * margin).clamp(0.0, max_w);
        let dialog_h = (win_h - 2.0 * margin).max(0.0);
        let dialog = Rect {
            x: (win_w - dialog_w) / 2.0,
            y: margin,
            width: dialog_w,
            height: dialog_h,
        };
        let header_h = theme.length(LengthToken::TextMd) + HEADER_PADDING_UNITS * pad;
        let split = split_dialog(dialog, pad, quick);
        let header = Rect {
            x: split.right_x + pad,
            y: dialog.y + pad,
            width: (split.right_width - 2.0 * pad).max(0.0),
            height: (header_h - pad).max(0.0),
        };
        let body_top = dialog.y + header_h;
        let body = Rect {
            x: split.right_x,
            y: body_top,
            width: split.right_width,
            height: (dialog.y + dialog.height - body_top).max(0.0),
        };
        Self {
            window,
            dialog,
            sidebar: split.sidebar,
            divider_x: split.divider_x,
            header,
            body,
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

fn split_dialog(dialog: Rect, pad: f32, quick: bool) -> Split {
    if quick {
        return Split {
            sidebar: None,
            divider_x: None,
            right_x: dialog.x,
            right_width: dialog.width,
        };
    }
    let rail_w = (dialog.width * SIDEBAR_RATIO)
        .clamp(MIN_SIDEBAR_WIDTH, SIDEBAR_WIDTH)
        .min((dialog.width * MAX_SIDEBAR_RATIO).max(0.0));
    let rail = Rect {
        x: dialog.x + pad,
        y: dialog.y + pad,
        width: (rail_w - 2.0 * pad).max(0.0),
        height: (dialog.height - 2.0 * pad).max(0.0),
    };
    Split {
        sidebar: Some(rail),
        divider_x: Some(dialog.x + rail_w),
        right_x: dialog.x + rail_w,
        right_width: (dialog.width - rail_w).max(0.0),
    }
}

/// Draws the background scrim, dialog container and optional sidebar divider.
pub(crate) fn frame_commands(layout: Layout) -> Vec<Command> {
    let mut commands = vec![
        fill(layout.window, ColorToken::Scrim),
        fill(layout.dialog, ColorToken::Surface1),
        outline(layout.dialog, ColorToken::Border),
    ];
    if let Some(x) = layout.divider_x {
        commands.push(Command::Segments {
            stroke: Stroke {
                color: Paint::Token(ColorToken::Divider),
                width: Length::Token(LengthToken::ThinLineWidth),
                dash: Dash::SOLID,
            },
            segments: vec![[
                Point::new(x, layout.dialog.y),
                Point::new(x, layout.dialog.y + layout.dialog.height),
            ]],
        });
    }
    commands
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

/// Wraps `commands` in a clip positioned at `rect`, followed by any unclipped `popover`.
pub(crate) fn clipped_frame(
    rect: Rect,
    commands: Vec<Command>,
    popover: Option<Popover>,
) -> Vec<Command> {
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
pub(crate) fn translate_commands(commands: Vec<Command>, dx: f32, dy: f32) -> Vec<Command> {
    let point = |p: Point| Point::new(p.x + dx, p.y + dy);
    let rect = |r: Rect| Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    };
    commands
        .into_iter()
        .map(|command| match command {
            Command::FillRects { color, rects } => Command::FillRects {
                color,
                rects: rects.into_iter().map(rect).collect(),
            },
            Command::FillTriangles { color, triangles } => Command::FillTriangles {
                color,
                triangles: triangles
                    .into_iter()
                    .map(|corners| corners.map(point))
                    .collect(),
            },
            Command::Segments { stroke, segments } => Command::Segments {
                stroke,
                segments: segments.into_iter().map(|ends| ends.map(point)).collect(),
            },
            Command::Polyline { stroke, points } => Command::Polyline {
                stroke,
                points: points.into_iter().map(point).collect(),
            },
            Command::StrokeRects { stroke, rects } => Command::StrokeRects {
                stroke,
                rects: rects.into_iter().map(rect).collect(),
            },
            Command::Text {
                origin,
                content,
                size,
                color,
                font,
                weight,
            } => Command::Text {
                origin: point(origin),
                content,
                size,
                color,
                font,
                weight,
            },
            Command::Clip {
                offset,
                rect,
                commands,
            } => Command::Clip {
                offset: point(offset),
                rect,
                commands,
            },
        })
        .collect()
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

fn outline(rect: Rect, color: ColorToken) -> Command {
    Command::StrokeRects {
        stroke: Stroke {
            color: Paint::Token(color),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: Dash::SOLID,
        },
        rects: vec![rect],
    }
}
