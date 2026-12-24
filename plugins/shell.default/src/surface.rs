//! `achart-ui` strip driving, surface drawing helpers and `Handled` constructors for
//! `shell.default`.

use achart_sdk::draw::input::{Input, PointerEvent, TouchEvent};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::draw::{Command, Point, Rect};
use achart_sdk::panel::{Cursor, Handled};
use achart_sdk::shell::{Item, WindowView};
use achart_ui::{Cursor as UiCursor, Frame, Popover, Response, Ui, Widget};

use crate::chrome::{
    Finish, KEY_SEARCH, KEY_TABS, Message, OVERLAY_STEP, divider_stroke, draw_strip,
};
use crate::layout::{DockGeometry, Metrics, Strip, local_point, rail_lengths, to_window_rect};
use crate::look::{Edge, Look, On, restyle, upright};
use crate::rail::Rail;
use crate::trade::KEY_TICKET;

/// Theme lengths and text measurer passed together through view and input paths.
#[derive(Clone, Copy)]
pub(crate) struct Env<'a> {
    pub(crate) lengths: &'a Lengths,
    pub(crate) measure: &'a dyn Measure,
}

/// Which edge of a chrome strip draws a divider line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StripEdge {
    Bottom,
    Right,
}

/// Lays out and draws one `achart-ui` strip into a [`Frame`].
pub(crate) fn view_strip(
    ui: &mut Ui,
    tree: &Widget<'_, Message>,
    strip: Strip,
    focused: bool,
    env: Env<'_>,
) -> Frame {
    ui.view(tree, strip.area(focused), env.lengths, env.measure)
}

/// Adds what the shell draws itself ([`Finish`]) to `top`, which `ui` drew of the top bar's `tree`.
pub(crate) fn finish_top_bar(
    top: &mut Frame,
    ui: &mut Ui,
    tree: &Widget<'_, Message>,
    finish: &Finish,
    env: Env<'_>,
) {
    let mut rect_of = |key| ui.rect_of(tree, key, env.lengths, env.measure);
    // The first place a drawing is in decides, so the active tab goes before the tabs.
    let tab = finish.active_tab.zip(rect_of(KEY_TABS)).map(|(tab, tabs)| {
        let rect = Rect {
            x: tabs.x + tab.x,
            width: tab.width,
            ..tabs
        };
        (rect, Look::Strong(rect.x + tab.label))
    });
    let of_keys = finish
        .looks
        .iter()
        .filter_map(|&(key, look)| Some((rect_of(key)?, look)));
    let looks: Vec<(Rect, Look)> = tab.into_iter().chain(of_keys).collect();
    let mut commands = std::mem::take(&mut top.commands);
    if let Some(button) = rect_of(KEY_TICKET) {
        upright(&mut commands, button);
    }
    top.commands = restyle(commands, &looks);
    let search = &finish.search;
    // In a narrow window Search is a square with an icon of its own.
    if let Some(field) = rect_of(KEY_SEARCH).filter(|field| field.width > 2.0 * field.height) {
        let area = achart_ui::Area {
            width: field.width - search.left - search.right,
            height: field.height,
            focused: false,
        };
        // The content takes no input, so nothing is kept from one View to the next.
        let frame = Ui::new().view(&search.content, area, env.lengths, env.measure);
        top.commands.push(Command::Clip {
            offset: Point::new(
                field.x + search.left,
                field.y + (field.height - frame.height) / 2.0,
            ),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: area.width,
                height: frame.height,
            },
            commands: frame.commands,
        });
    }
}

/// What `rail` draws in `strip`, with the button that is on as the theme shows what is chosen.
pub(crate) fn draw_rail(
    ui: &mut Ui,
    rail: &Rail,
    strip: Strip,
    metrics: &Metrics,
    env: Env<'_>,
) -> Vec<Command> {
    let look = Look::Toggle(On::of(env.lengths, Edge::Left));
    let lengths = rail_lengths(env.lengths, metrics);
    let env = Env {
        lengths: &lengths,
        ..env
    };
    let frame = view_strip(ui, &rail.tree, strip, false, env);
    let button = ui.rect_of(&rail.tree, rail.on, env.lengths, env.measure);
    let looks: Vec<(Rect, Look)> = button.map(|rect| (rect, look)).into_iter().collect();
    restyle(frame.commands, &looks)
}

/// Feeds one window-pixel input event into a strip's [`Ui`] and returns its [`Response`].
pub(crate) fn drive(
    ui: &mut Ui,
    tree: &Widget<'_, Message>,
    strip: Strip,
    input: &Input,
    env: Env<'_>,
) -> Response<Message> {
    let local = translate_input(strip.origin, input);
    // `Ui::input` hit-tests against the last laid-out frame, so lay out first in case geometry
    // or widget options changed since the previous `view`.
    drop(ui.view(tree, strip.area(true), env.lengths, env.measure));
    ui.input(tree, &local, env.lengths, env.measure)
}

/// Collects surface-1 draw commands and pointer regions for a window's chrome strips.
#[derive(Default)]
pub(crate) struct SurfaceCollector {
    pub(crate) commands: Vec<Command>,
    pub(crate) regions: Vec<Rect>,
}

impl SurfaceCollector {
    /// Appends a surface-1 strip (`top_bar` or `rail`), its divider edge and its hit region.
    pub(crate) fn append_strip(
        &mut self,
        strip: Strip,
        edge: StripEdge,
        border: f32,
        ui_commands: Vec<Command>,
    ) {
        let rect = strip.rect;
        let line = match edge {
            StripEdge::Bottom => {
                let y = rect.y + rect.height - border / 2.0;
                [Point::new(rect.x, y), Point::new(rect.x + rect.width, y)]
            }
            StripEdge::Right => {
                let x = rect.x + rect.width - border / 2.0;
                [Point::new(x, rect.y), Point::new(x, rect.y + rect.height)]
            }
        };
        self.commands
            .extend(draw_strip(strip, Some(line), ui_commands));
        self.regions.push(rect);
    }

    /// Appends the status bar's drawing and its hit region, so a click on it doesn't reach the
    /// chart.
    pub(crate) fn append_status(&mut self, rect: Rect, commands: Vec<Command>) {
        self.commands.extend(commands);
        self.regions.push(rect);
    }

    /// Appends the divider above the positions under the charts, if they show.
    pub(crate) fn append_positions(&mut self, positions: Option<Rect>, border: f32) {
        self.commands
            .extend(positions.map(|positions| Command::Segments {
                stroke: divider_stroke(),
                segments: vec![divider_above(positions, border)],
            }));
    }

    /// Appends the right panel dock's surface-1 header strip, its dividers, at the left and above a
    /// ticket below the panels, and the header's hit region. No line parts the header from the panel,
    /// whose heading it is.
    pub(crate) fn append_dock_frame(
        &mut self,
        dock: DockGeometry,
        border: f32,
        ui_commands: Vec<Command>,
    ) {
        let left_x = dock.frame.x + border / 2.0;
        let left = [
            Point::new(left_x, dock.frame.y),
            Point::new(left_x, dock.frame.y + dock.frame.height),
        ];
        // A ticket that fills the dock stands below the top bar's divider.
        let ticket = dock.ticket.filter(|ticket| ticket.y > dock.frame.y);
        let above = ticket.map(|ticket| divider_above(ticket, border));
        self.commands.push(Command::Segments {
            stroke: divider_stroke(),
            segments: [left].into_iter().chain(above).collect(),
        });
        self.commands
            .extend(draw_strip(dock.header, None, ui_commands));
        self.regions.push(dock.header.rect);
    }
}

/// The line of a divider `border` thick that ends where `area` starts.
fn divider_above(area: Rect, border: f32) -> [Point; 2] {
    let y = area.y - border / 2.0;
    [Point::new(area.x, y), Point::new(area.x + area.width, y)]
}

/// Wraps an open top-bar menu popover as a surface-2 draw item clipped to the window.
pub(crate) fn popover_item(origin: Point, view: &WindowView, popover: Popover) -> Item {
    Item::Drawing {
        step: OVERLAY_STEP,
        commands: vec![Command::Clip {
            offset: origin,
            rect: Rect {
                x: -origin.x,
                y: -origin.y,
                width: view.width,
                height: view.height,
            },
            commands: popover.commands,
        }],
        regions: vec![to_window_rect(origin, popover.rect)],
    }
}

/// Translates pointer and touch events from window pixels into a strip's local coordinates.
pub(crate) fn translate_input(origin: Point, input: &Input) -> Input {
    match input {
        Input::Pointer(pointer) => Input::Pointer(PointerEvent {
            point: local_point(origin, pointer.point),
            ..*pointer
        }),
        Input::Touch(touch) => Input::Touch(TouchEvent {
            point: local_point(origin, touch.point),
            ..*touch
        }),
        Input::Key(_) | Input::Wheel(_) => input.clone(),
    }
}

/// Maps an `achart-ui` cursor to the ABI panel cursor.
pub(crate) const fn map_cursor(cursor: UiCursor) -> Cursor {
    match cursor {
        UiCursor::Arrow => Cursor::Arrow,
        UiCursor::Hand => Cursor::Hand,
        UiCursor::Text => Cursor::Text,
        UiCursor::ResizeLeftRight => Cursor::ResizeLeftRight,
    }
}

/// Event ignored with no redraw.
pub(crate) const fn ignored() -> Handled {
    from_ui(false, false, Cursor::Arrow)
}

/// Event ignored, requesting a redraw when `redraw` is true (for example clearing hover on leave).
pub(crate) const fn with_redraw(redraw: bool) -> Handled {
    from_ui(false, redraw, Cursor::Arrow)
}

/// Event consumed without requesting a redraw.
pub(crate) const fn used(cursor: Cursor) -> Handled {
    from_ui(true, false, cursor)
}

/// Event consumed and requesting a redraw.
pub(crate) const fn redraw_used(cursor: Cursor) -> Handled {
    from_ui(true, true, cursor)
}

/// Builds a [`Handled`] answer for a shell event (`wake` is always `false`).
pub(crate) const fn from_ui(used: bool, redraw: bool, cursor: Cursor) -> Handled {
    Handled {
        used,
        redraw,
        wake: false,
        cursor,
    }
}
