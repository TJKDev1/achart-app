//! How the controls of the bar and the rail look where the design differs from `achart-ui`'s own:
//! labels that shouldn't draw the eye are muted, and a button that is on is filled, not outlined.
//!
//! `achart-ui` draws both with theme tokens, so this swaps the tokens in what it drew and leaves
//! every size and position as it is.

use achart_sdk::draw::theme::ColorToken;
use achart_sdk::draw::{Command, Paint, Point, Rect};

use crate::layout::contains;

/// How the control in a place looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// Its labels are muted. One that is chosen keeps its own colour.
    Quiet,
    /// Filled with `color.track` while it's on, with no outline. A theme's line under it becomes
    /// the fill.
    Filled,
    /// Without its label, which only a screen reader gets: the shell draws what shows there.
    Unlabelled,
}

/// `commands` with each drawing that starts in one of `places` in that place's look.
pub(crate) fn restyle(commands: Vec<Command>, places: &[(Rect, Look)]) -> Vec<Command> {
    commands
        .into_iter()
        .filter_map(|command| {
            let at = start(&command);
            let place = places
                .iter()
                .find(|(rect, _)| at.is_some_and(|point| contains(*rect, point)));
            match place {
                Some((rect, look)) => apply(*look, *rect, command),
                None => Some(command),
            }
        })
        .collect()
}

/// `command` of the control in `rect` in `look`, or `None` for one it leaves out.
fn apply(look: Look, rect: Rect, mut command: Command) -> Option<Command> {
    let is = |paint: &Paint, token: ColorToken| *paint == Paint::Token(token);
    match look {
        Look::Unlabelled => {
            if matches!(command, Command::Text { .. }) {
                return None;
            }
        }
        Look::Quiet => {
            if let Some(paint) = paint_mut(&mut command)
                && is(paint, ColorToken::Text)
            {
                *paint = ColorToken::TextMuted.into();
            }
        }
        Look::Filled => {
            let paint = paint_mut(&mut command)?;
            if is(paint, ColorToken::SelectedOptionEdge) {
                return None;
            }
            if is(paint, ColorToken::SelectedOptionUnderline) {
                return Some(Command::FillRects {
                    color: ColorToken::Track.into(),
                    rects: vec![rect],
                });
            }
            if is(paint, ColorToken::SelectedOption) {
                *paint = ColorToken::Track.into();
            }
        }
    }
    Some(command)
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
