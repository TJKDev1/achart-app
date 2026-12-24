//! How the controls of the bar and the rail look where the design differs from `achart-ui`'s own:
//! labels that don't say what is chosen are muted, a button that is on is filled and marked as a
//! theme's selected rows are, and the search field draws its own content.
//!
//! `achart-ui` draws controls with theme tokens. This works on the commands it returned: it swaps
//! some tokens, leaves out some outlines and labels, and adds the mark. Every size and position
//! stays as `achart-ui` laid it out. Remove this once engine #1048 lands, whose controls look this
//! way by themselves.

use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Paint, Point, Rect, Weight};

use crate::layout::contains;

/// How the control in a place looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Look {
    /// Its labels are muted, except a strong one, which says what is chosen, and a chosen
    /// segment's, which has a colour of its own.
    Quiet,
    /// A button that can be on: then as the theme shows what is chosen, and quiet while it's off.
    Toggle(On),
    /// Without its label, which only a screen reader gets: the shell draws what shows there.
    Unlabelled,
    /// A tab whose label is strong and starts at this place, in the pixels of the bar, for the active
    /// chart's among muted ones.
    Strong(f32),
}

/// How a theme shows the button that is on. Each way sets it apart from the others by 3 to 1
/// (DESIGN-SYSTEM §3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum On {
    /// Filled, with this mark in `color.selected-row-mark`: a theme that marks its selected rows.
    Marked(Mark),
    /// Filled, over the line `achart-ui` draws at its foot: a theme that underlines options.
    Underlined,
    /// Raised and outlined as `achart-ui` draws it: a theme that does neither.
    Outlined,
}

/// The mark of a button that is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    pub(crate) edge: Edge,
    /// How thick it is.
    pub(crate) width: f32,
    /// How far it ends from the button's corners.
    pub(crate) inset: f32,
}

/// The edge of a button its mark is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Left,
    Bottom,
}

impl On {
    /// How the theme of `lengths` shows a button that is on, with a mark on its `edge`.
    pub(crate) fn of(lengths: &Lengths, edge: Edge) -> Self {
        let width = lengths.length(LengthToken::SelectedRowMarkWidth);
        if lengths.length(LengthToken::SelectedOptionUnderlineWidth) > 0.0 {
            Self::Underlined
        } else if width > 0.0 {
            Self::Marked(Mark {
                edge,
                width,
                inset: lengths.length(LengthToken::MediumSpace),
            })
        } else {
            Self::Outlined
        }
    }
}

impl Mark {
    /// The mark on the button in `rect`.
    fn draw(self, rect: Rect) -> Command {
        let bar = match self.edge {
            Edge::Left => Rect {
                y: rect.y + self.inset,
                width: self.width,
                height: (rect.height - 2.0 * self.inset).max(0.0),
                ..rect
            },
            Edge::Bottom => Rect {
                x: rect.x + self.inset,
                y: rect.y + rect.height - self.width,
                width: (rect.width - 2.0 * self.inset).max(0.0),
                height: self.width,
            },
        };
        fill(ColorToken::SelectedRowMark, bar)
    }
}

/// `commands` with each drawing that starts in one of `places` in that place's look.
pub(crate) fn restyle(commands: Vec<Command>, places: &[(Rect, Look)]) -> Vec<Command> {
    commands
        .into_iter()
        .flat_map(|command| {
            let at = start(&command);
            let place = places
                .iter()
                .find(|(rect, _)| at.is_some_and(|point| contains(*rect, point)));
            match place {
                Some((rect, look)) => apply(*look, *rect, command),
                None => vec![command],
            }
        })
        .collect()
}

/// What draws `command` of the control in `rect` in `look`: nothing for one it leaves out.
fn apply(look: Look, rect: Rect, mut command: Command) -> Vec<Command> {
    let paint = paint_mut(&mut command).map(|paint| *paint);
    let is = |token: ColorToken| paint == Some(Paint::Token(token));
    match look {
        Look::Unlabelled if matches!(command, Command::Text { .. }) => return Vec::new(),
        Look::Strong(left) => {
            if let Command::Text { origin, weight, .. } = &mut command {
                origin.x = left;
                *weight = Weight::Token(WeightToken::Strong);
            }
        }
        Look::Quiet | Look::Toggle(_) if is(ColorToken::Text) && !is_strong(&command) => {
            repaint(&mut command, ColorToken::TextMuted);
        }
        // The label and icon of a button that is on, which that token's fill isn't under any more.
        Look::Toggle(On::Marked(_) | On::Underlined) if is(ColorToken::SelectedOptionText) => {
            repaint(&mut command, ColorToken::PaletteText);
        }
        Look::Toggle(On::Marked(_)) if is(ColorToken::SelectedOptionEdge) => return Vec::new(),
        Look::Toggle(On::Marked(mark)) if is(ColorToken::SelectedOption) => {
            repaint(&mut command, ColorToken::PaletteSelectedRow);
            return vec![command, mark.draw(rect)];
        }
        // `achart-ui` fills nothing under this line.
        Look::Toggle(On::Underlined) if is(ColorToken::SelectedOptionUnderline) => {
            return vec![fill(ColorToken::PaletteSelectedRow, rect), command];
        }
        Look::Unlabelled | Look::Quiet | Look::Toggle(_) => {}
    }
    vec![command]
}

/// Turns the icon of a pane, in the button `rect` of `commands`, into one of a panel at the right: the
/// line across it becomes one down it, right of the middle. `achart-ui` has no such icon.
pub(crate) fn upright(commands: &mut [Command], rect: Rect) {
    let mut frame: Option<(Point, Point)> = None;
    for command in commands {
        let Command::Polyline { points, .. } = command else {
            continue;
        };
        match points.as_mut_slice() {
            [from, to] => {
                if let Some((top, bottom)) = frame.take() {
                    let x = top.x + (bottom.x - top.x) * 2.0 / 3.0;
                    (*from, *to) = (Point::new(x, top.y), Point::new(x, bottom.y));
                }
            }
            // The outline starts at the top left, and its third corner is the opposite one.
            [top, _, bottom, ..] if contains(rect, *top) => frame = Some((*top, *bottom)),
            _ => frame = None,
        }
    }
}

/// `commands` all in `color`, as on a fill of its opposite.
pub(crate) fn inked(mut commands: Vec<Command>, color: ColorToken) -> Vec<Command> {
    for command in &mut commands {
        repaint(command, color);
    }
    commands
}

/// Whether `command` is a label in `weight.strong`.
fn is_strong(command: &Command) -> bool {
    let strong = Weight::Token(WeightToken::Strong);
    matches!(command, Command::Text { weight, .. } if *weight == strong)
}

/// `rect` filled with `color`.
fn fill(color: ColorToken, rect: Rect) -> Command {
    Command::FillRects {
        color: color.into(),
        rects: vec![rect],
    }
}

/// Draws `command` in `color` instead of its own.
fn repaint(command: &mut Command, color: ColorToken) {
    if let Some(paint) = paint_mut(command) {
        *paint = color.into();
    }
}

/// The colour `command` draws in. A clip has none.
const fn paint_mut(command: &mut Command) -> Option<&mut Paint> {
    match command {
        Command::FillRects { color, .. }
        | Command::FillTriangles { color, .. }
        | Command::Text { color, .. }
        | Command::Shadow { color, .. } => Some(color),
        Command::Segments { stroke, .. }
        | Command::Polyline { stroke, .. }
        | Command::StrokeRects { stroke, .. } => Some(&mut stroke.color),
        Command::Clip { .. } => None,
    }
}

/// A point `command` draws at, which tells the control it belongs to.
fn start(command: &Command) -> Option<Point> {
    let corner = |rect: &Rect| Point::new(rect.x, rect.y);
    match command {
        Command::FillRects { rects, .. } | Command::StrokeRects { rects, .. } => {
            rects.first().map(corner)
        }
        Command::FillTriangles { triangles, .. } => triangles.first().map(|[first, ..]| *first),
        Command::Segments { segments, .. } => segments.first().map(|[first, _]| *first),
        Command::Polyline { points, .. } => points.first().copied(),
        Command::Text { origin, .. } => Some(*origin),
        Command::Shadow { rect, .. } | Command::Clip { rect, .. } => Some(corner(rect)),
    }
}

#[cfg(test)]
mod tests;
