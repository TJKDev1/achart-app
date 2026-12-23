//! The look of a panel the app floats over a window, such as the source picker or a notice. It is
//! the engine's own for menus and dialogs (engine ADR 0103): rounded corners, a soft shadow and a
//! faint edge, on a surface that is lighter than the window in light mode too, unless the window is
//! white.

use achart_draw::theme::{ColorToken, LengthToken, Theme};
use achart_draw::{Command, Dash, Length, Paint, Point, Rect, Stroke, raise, shadow};

/// The step of the ladder of surfaces a menu, a picker or a notice is on, in both modes.
pub(crate) const POPOVER_STEP: u8 = 2;
/// The step a screen over the window is on in dark mode, as the engine's trust screens are.
pub(crate) const SCREEN_STEP: u8 = 1;

/// A panel that fills `rect` and holds `contents`, on the surface `theme` gives a panel that is on
/// `dark_step` in dark mode.
pub(crate) fn floating(
    theme: &Theme,
    dark_step: u8,
    rect: Rect,
    contents: Vec<Command>,
) -> Vec<Command> {
    let mut commands = filled(theme, rect, Paint::Surface(0));
    let radius = theme.length(LengthToken::LargeRadius);
    let mut edge = shadow::rounded_outline(rect, radius);
    edge.extend(edge.first().copied());
    commands.push(Command::Polyline {
        stroke: Stroke {
            color: Paint::Token(ColorToken::Divider),
            width: Length::Token(LengthToken::ThinLineWidth),
            dash: Dash::SOLID,
        },
        points: edge,
    });
    commands.extend(contents);
    raise(&mut commands, theme.raised_step(dark_step));
    commands
}

/// A panel at `rect` filled with `color`, and its shadow.
pub(crate) fn filled(theme: &Theme, rect: Rect, color: Paint) -> Vec<Command> {
    let radius = theme.length(LengthToken::LargeRadius);
    vec![cast_shadow(rect, radius), rounded(rect, radius, color)]
}

/// `rect` filled with `color`, its corners of `radius`.
pub(crate) fn rounded(rect: Rect, radius: f32, color: Paint) -> Command {
    let centre = Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    Command::FillTriangles {
        color,
        triangles: shadow::fan(centre, &shadow::rounded_outline(rect, radius)),
    }
}

/// The shadow under a panel that fills `rect`, with corners of `radius`.
pub(crate) fn cast_shadow(rect: Rect, radius: f32) -> Command {
    Command::Shadow {
        rect,
        radius: Length::Pixels(radius),
        color: Paint::Token(ColorToken::Shadow),
        offset: Length::Token(LengthToken::ShadowOffset),
        blur: Length::Token(LengthToken::ShadowBlur),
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

#[cfg(test)]
mod tests;
