//! Chart context menu for `shell.default`, opened on secondary click over a chart.
//!
//! Looks as `achart-ui`'s own menus do (engine ADR 0103), and clamps inside the window content area so
//! rows never clip off-screen.

use achart_sdk::commands::MenuContext;
use achart_sdk::core::ChartId;
use achart_sdk::draw::input::{
    Button, Input, Key, KeyState, NamedKey, PointerAction, PointerEvent, TextEvent,
};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Length, Paint, Point, Rect, Stroke, Weight, shadow};
use achart_sdk::panel::{Cursor, Event, Handled};
use achart_sdk::shell::{Installed, InstalledCommand, Item, WindowView};

use crate::chrome::{BASELINE_RATIO, OVERLAY_STEP, text_command};
use crate::layout::{Metrics, contains, text_width};
use crate::rail::rounded;
use crate::surface::{self, Env};

/// What a toggle command's row starts with while it is on.
const ON_MARK: &str = "\u{2713} ";

/// Minimum menu width in `size.text-md` ems so short labels still give an easy click target.
const MIN_MENU_EM_WIDTH: f32 = 8.0;

/// One row of the chart context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextEntry {
    pub(crate) label: String,
    pub(crate) action: ContextAction,
}

/// What picking one row of the chart context menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ContextAction {
    Command { plugin: Option<String>, id: String },
    SplitRight(ChartId),
    SplitBelow(ChartId),
    CloseChart(ChartId),
}

/// An open chart context menu anchored at `at` in window pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContextMenu {
    pub(crate) chart: ChartId,
    pub(crate) at: Point,
    pub(crate) hovered: Option<usize>,
}

impl ContextMenu {
    /// Opens a fresh context menu for `chart` anchored at `at`.
    pub(crate) const fn open(chart: ChartId, at: Point) -> Self {
        Self {
            chart,
            at,
            hovered: None,
        }
    }
}

/// Computed rectangles of an open chart context menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContextLayout {
    pub(crate) bounds: Rect,
    pub(crate) rows: Vec<Rect>,
}

/// Result of routing an input event to an open chart context menu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ContextOutcome {
    pub(crate) handled: Handled,
    pub(crate) action: Option<ContextAction>,
    /// Menu closed during an acting event, so keyboard focus can return to the chart now.
    pub(crate) release_keyboard: bool,
    /// Menu closed on non-acting `FocusLost`, so keyboard focus must return on the next act.
    pub(crate) defer_keyboard_release: bool,
}

/// Context needed to lay out or hit-test an open chart context menu.
pub(crate) struct MenuView<'a> {
    pub(crate) installed: &'a Installed,
    pub(crate) view: &'a WindowView,
    pub(crate) bounds: Rect,
    pub(crate) metrics: &'a Metrics,
    pub(crate) env: Env<'a>,
}

/// Builds the rows for the chart context menu of `chart` in `view`.
pub(crate) fn entries(
    installed: &Installed,
    view: &WindowView,
    chart: ChartId,
) -> Vec<ContextEntry> {
    let mut rows: Vec<ContextEntry> = installed
        .commands
        .iter()
        .filter(|command| command.menus.contains(&MenuContext::Chart))
        .map(command_entry)
        .collect();
    rows.push(ContextEntry {
        label: "Split right".into(),
        action: ContextAction::SplitRight(chart),
    });
    rows.push(ContextEntry {
        label: "Split below".into(),
        action: ContextAction::SplitBelow(chart),
    });
    if view.charts.len() > 1 {
        rows.push(ContextEntry {
            label: "Close chart".into(),
            action: ContextAction::CloseChart(chart),
        });
    }
    rows
}

/// Lays out `menu` inside `bounds` so it never clips outside the window.
pub(crate) fn layout(
    menu: &ContextMenu,
    rows: &[ContextEntry],
    bounds: Rect,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> ContextLayout {
    let row_h = metrics.line_md + 2.0 * metrics.space_sm;
    let widest = rows
        .iter()
        .map(|entry| text_width(&entry.label, metrics.text_md, measure))
        .fold(MIN_MENU_EM_WIDTH * metrics.text_md, f32::max);
    let around = metrics.space_sm;
    let width = (widest + 2.0 * (metrics.space_md + around)).min(bounds.width.max(0.0));
    let height = rows_f32(rows.len()) * row_h + 2.0 * around;
    let max_x = (bounds.x + bounds.width - width).max(bounds.x);
    let max_y = (bounds.y + bounds.height - height).max(bounds.y);
    // `max` then `min` rather than `f32::clamp`: `max_x` and `max_y` are never below the lower
    // bound, so the result is the same, and `clamp`'s bounds check would link float formatting
    // into the module through its panic message (engine #732).
    let x = menu.at.x.max(bounds.x).min(max_x);
    let y = menu.at.y.max(bounds.y).min(max_y);
    let rects = (0..rows.len())
        .map(|index| Rect {
            x: x + around,
            y: y + around + rows_f32(index) * row_h,
            width: (width - 2.0 * around).max(0.0),
            height: row_h,
        })
        .collect();
    ContextLayout {
        bounds: Rect {
            x,
            y,
            width,
            height,
        },
        rows: rects,
    }
}

/// What lies under a menu in `rect`: its shadow, its surface and its edge, as under every other.
fn ground(rect: Rect, metrics: &Metrics, env: Env<'_>) -> [Command; 3] {
    let radius = env.lengths.length(LengthToken::LargeRadius).max(0.0);
    let half = metrics.thin / 2.0;
    let line = Rect {
        x: rect.x + half,
        y: rect.y + half,
        width: rect.width - metrics.thin,
        height: rect.height - metrics.thin,
    };
    let mut edge = shadow::rounded_outline(line, (radius - half).max(0.0));
    edge.extend(edge.first().copied());
    [
        Command::Shadow {
            rect,
            radius: Length::Token(LengthToken::LargeRadius),
            color: ColorToken::Shadow.into(),
            offset: Length::Token(LengthToken::ShadowOffset),
            blur: Length::Token(LengthToken::ShadowBlur),
        },
        rounded(rect, middle(rect), radius, Paint::Surface(0)),
        Command::Polyline {
            stroke: Stroke {
                color: ColorToken::Divider.into(),
                width: Length::Token(LengthToken::ThinLineWidth),
                dash: Dash::SOLID,
            },
            points: edge,
        },
    ]
}

fn middle(rect: Rect) -> Point {
    Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
}

/// `rect` moved onto whole pixels, as no frontend moves the triangles of a round shape there.
fn on_pixels(rect: Rect) -> Rect {
    let (x, y) = (rect.x.round(), rect.y.round());
    Rect {
        x,
        y,
        width: (rect.x + rect.width).round() - x,
        height: (rect.y + rect.height).round() - y,
    }
}

/// Builds the draw item for an open `menu`, on the surface of everything that floats.
pub(crate) fn item(menu: &ContextMenu, ctx: &MenuView<'_>) -> Item {
    let rows = entries(ctx.installed, ctx.view, menu.chart);
    let placed = layout(menu, &rows, ctx.bounds, ctx.metrics, ctx.env.measure);
    let mut commands = ground(on_pixels(placed.bounds), ctx.metrics, ctx.env).to_vec();
    if let Some(row) = menu
        .hovered
        .and_then(|index| placed.rows.get(index).copied())
    {
        let row = on_pixels(row);
        let color = ColorToken::Hover.into();
        commands.push(rounded(row, middle(row), ctx.metrics.radius, color));
    }
    for (row, entry) in placed.rows.iter().zip(&rows) {
        let baseline = row.y + ctx.metrics.space_sm + ctx.metrics.line_md * BASELINE_RATIO;
        commands.push(text_command(
            &entry.label,
            Point::new(row.x + ctx.metrics.space_md, baseline),
            Length::Token(LengthToken::TextMd),
            ColorToken::Text,
            Weight::Token(WeightToken::Text),
        ));
    }
    Item::Drawing {
        step: OVERLAY_STEP,
        commands,
        regions: vec![placed.bounds],
    }
}

/// Routes `event` to an open `menu`, returning `None` if no menu is open or the event isn't
/// consumed by it.
pub(crate) fn handle_input(
    menu: &mut Option<ContextMenu>,
    event: &Event,
    ctx: &MenuView<'_>,
) -> Option<ContextOutcome> {
    let open = menu.as_ref()?;
    match event {
        Event::Input(Input::Pointer(pointer)) => {
            let rows = entries(ctx.installed, ctx.view, open.chart);
            let placed = layout(open, &rows, ctx.bounds, ctx.metrics, ctx.env.measure);
            Some(handle_pointer(menu, pointer, &rows, &placed))
        }
        Event::Input(Input::Key(key))
            if key.state == KeyState::Pressed && key.key == Key::Named(NamedKey::Escape) =>
        {
            *menu = None;
            Some(ContextOutcome {
                handled: surface::redraw_used(Cursor::Arrow),
                action: None,
                release_keyboard: true,
                defer_keyboard_release: false,
            })
        }
        Event::Text(TextEvent::FocusLost) => {
            *menu = None;
            Some(ContextOutcome {
                handled: surface::redraw_used(Cursor::Arrow),
                action: None,
                release_keyboard: false,
                defer_keyboard_release: true,
            })
        }
        Event::Input(Input::Key(_) | Input::Wheel(_) | Input::Touch(_)) | Event::Text(_) => None,
    }
}

fn handle_pointer(
    menu: &mut Option<ContextMenu>,
    pointer: &PointerEvent,
    rows: &[ContextEntry],
    placed: &ContextLayout,
) -> ContextOutcome {
    match pointer.action {
        PointerAction::Moved => {
            let row = row_at(placed, pointer.point);
            let changed = set_hover(menu, row);
            let cursor = if row.is_some() {
                Cursor::Hand
            } else {
                Cursor::Arrow
            };
            ContextOutcome {
                handled: surface::from_ui(true, changed, cursor),
                action: None,
                release_keyboard: false,
                defer_keyboard_release: false,
            }
        }
        PointerAction::Left => {
            let changed = set_hover(menu, None);
            ContextOutcome {
                handled: surface::with_redraw(changed),
                action: None,
                release_keyboard: false,
                defer_keyboard_release: false,
            }
        }
        PointerAction::Pressed(Button::Primary) => {
            let action = row_at(placed, pointer.point)
                .and_then(|index| rows.get(index))
                .map(|entry| entry.action.clone());
            *menu = None;
            ContextOutcome {
                handled: surface::redraw_used(Cursor::Arrow),
                action,
                release_keyboard: true,
                defer_keyboard_release: false,
            }
        }
        PointerAction::Pressed(_) => {
            *menu = None;
            ContextOutcome {
                handled: surface::redraw_used(Cursor::Arrow),
                action: None,
                release_keyboard: true,
                defer_keyboard_release: false,
            }
        }
        PointerAction::Released(_) => ContextOutcome {
            handled: surface::used(Cursor::Arrow),
            action: None,
            release_keyboard: false,
            defer_keyboard_release: false,
        },
    }
}

fn set_hover(menu: &mut Option<ContextMenu>, row: Option<usize>) -> bool {
    menu.as_mut().is_some_and(|open| {
        let changed = open.hovered != row;
        open.hovered = row;
        changed
    })
}

/// Returns which row of `placed` holds `point`, if any.
pub(crate) fn row_at(placed: &ContextLayout, point: Point) -> Option<usize> {
    placed.rows.iter().position(|&row| contains(row, point))
}

/// Converts a menu row count or index to `f32`, saturating at `u16::MAX` (65,535 rows).
fn rows_f32(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

/// A row for `command`, with a leading check mark when it is a toggle that is on (ADR 0078), as
/// the command palette marks it.
fn command_entry(command: &InstalledCommand) -> ContextEntry {
    let label = if command.on == Some(true) {
        format!("{ON_MARK}{}", command.title)
    } else {
        command.title.clone()
    };
    ContextEntry {
        label,
        action: ContextAction::Command {
            plugin: command.plugin.clone(),
            id: command.id.clone(),
        },
    }
}
