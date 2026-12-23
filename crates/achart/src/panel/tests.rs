use achart_draw::theme::{ColorToken, LengthToken, Mode, Theme};
use achart_draw::{Command, Paint, Point, Rect};

use super::{POPOVER_STEP, SCREEN_STEP, floating, on_step};

/// Where the panel at the start of `commands` is.
pub(crate) fn panel_of(commands: &[Command]) -> Rect {
    match commands {
        [Command::Shadow { rect, .. }, ..] => *rect,
        _ => panic!("a panel starts with its shadow: {commands:?}"),
    }
}

/// The token of `paint`, on whichever step of the ladder of surfaces it is.
pub(crate) const fn token_of(paint: Paint) -> Option<ColorToken> {
    match paint {
        Paint::Token(token) | Paint::Raised(token, _) => Some(token),
        Paint::Color(_) | Paint::Surface(_) => None,
    }
}

const PANEL: Rect = Rect {
    x: 100.0,
    y: 50.0,
    width: 300.0,
    height: 200.0,
};

/// The least and the greatest coordinates of `points`.
fn bounds(points: &[Point]) -> [f32; 4] {
    let of = |pick: fn(f32, f32) -> f32, axis: fn(&Point) -> f32| {
        points.iter().map(axis).reduce(pick).unwrap()
    };
    [
        of(f32::min, |point| point.x),
        of(f32::min, |point| point.y),
        of(f32::max, |point| point.x),
        of(f32::max, |point| point.y),
    ]
}

#[test]
fn a_panel_fills_its_place_with_round_corners_and_a_closed_edge() {
    let theme = Theme::new(Mode::Dark);
    let commands = floating(&theme, PANEL);
    assert_eq!(panel_of(&commands), PANEL);
    let [
        _,
        Command::FillTriangles { triangles, .. },
        Command::Polyline { points, stroke },
    ] = &commands[..]
    else {
        panic!("a shadow, a surface and an edge: {commands:?}");
    };
    for drawn in [triangles.as_flattened(), points] {
        let place = [100.0, 50.0, 400.0, 250.0];
        for (at, want) in bounds(drawn).into_iter().zip(place) {
            assert!((at - want).abs() < 0.001, "{at} for {want}");
        }
    }
    assert_eq!(points.first(), points.last(), "the edge is closed");
    assert_eq!(token_of(stroke.color), Some(ColorToken::Divider));
    assert!(theme.length(LengthToken::LargeRadius) > 0.0);
    let corner = Point::new(PANEL.x, PANEL.y);
    assert!(!points.contains(&corner), "the corner is round");
    // Every triangle starts at the middle, so together they cover the panel.
    let middle = Point::new(250.0, 150.0);
    assert!(triangles.iter().all(|triangle| triangle[0] == middle));
}

#[test]
fn a_panel_goes_up_the_ladder_in_dark_mode_and_onto_the_raised_surface_in_light() {
    for (mode, step, on) in [
        (Mode::Dark, SCREEN_STEP, 1),
        (Mode::Dark, POPOVER_STEP, 2),
        (Mode::Light, SCREEN_STEP, 2),
        (Mode::Light, POPOVER_STEP, 2),
    ] {
        let theme = Theme::new(mode);
        let commands = on_step(&theme, step, floating(&theme, PANEL));
        let [
            Command::Shadow { color: shadow, .. },
            Command::FillTriangles { color: fill, .. },
            Command::Polyline { stroke, .. },
        ] = &commands[..]
        else {
            panic!("a shadow, a surface and an edge: {commands:?}");
        };
        assert_eq!(*shadow, Paint::Raised(ColorToken::Shadow, on));
        assert_eq!(*fill, Paint::Surface(on), "{mode:?}, step {step}");
        assert_eq!(stroke.color, Paint::Raised(ColorToken::Divider, on));
    }
}
