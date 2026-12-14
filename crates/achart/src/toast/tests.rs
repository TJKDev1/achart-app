use achart_core::Timestamp;
use achart_desktop::{PhysicalSize, WindowKey};
use achart_draw::input::{Button, Modifiers, PointerAction, PointerEvent};
use achart_draw::theme::{LengthToken, Mode, Theme};
use achart_draw::{Command, Point, Rect};

use super::{Pointed, TOAST_FOR, Toasts, Walk};
use crate::picker::draw::Surface;

const WINDOW: WindowKey = WindowKey(3);
/// The graph's revision after each walk the tests show.
const REVISION: u64 = 7;

fn theme() -> Theme {
    Theme::new(Mode::Dark)
}

fn surface(theme: &Theme) -> Surface<'_> {
    Surface {
        theme,
        size: PhysicalSize::new(800, 600),
    }
}

/// The texts `toasts` draw in `window`, and where each starts.
fn texts(toasts: &Toasts, window: WindowKey) -> Vec<(String, Point)> {
    let theme = theme();
    toasts
        .draw(window, surface(&theme), 0.0)
        .into_iter()
        .filter_map(|command| {
            let Command::Text {
                content, origin, ..
            } = command
            else {
                return None;
            };
            Some((content, origin))
        })
        .collect()
}

fn labels(toasts: &Toasts, window: WindowKey) -> Vec<String> {
    texts(toasts, window)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

fn pointer(toasts: &mut Toasts, action: PointerAction, point: Point) -> Pointed {
    let theme = theme();
    let event = PointerEvent {
        action,
        point,
        modifiers: Modifiers::default(),
    };
    toasts.pointer(WINDOW, &event, surface(&theme), 0.0)
}

fn seconds(count: i64) -> Timestamp {
    Timestamp(count * 1_000_000_000)
}

#[test]
fn a_toast_shows_for_six_seconds() {
    assert_eq!(TOAST_FOR, seconds(6).0);
}

#[test]
fn an_undo_shows_undone_with_redo_and_a_redo_the_reverse() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["Undone", "Redo"]);
    assert!(
        labels(&toasts, WindowKey(4)).is_empty(),
        "in its window only"
    );
    toasts.walked(WINDOW, Walk::Redo, REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["Redone", "Undo"], "one at a time");
    toasts.failed(WINDOW, Walk::Undo, REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["Couldn't undo"], "with no button");
    assert!(toasts.take_changed());
    assert!(!toasts.take_changed(), "until the next change");
}

#[test]
fn every_label_is_a_few_words() {
    let mut toasts = Toasts::default();
    for walk in [Walk::Undo, Walk::Redo] {
        toasts.walked(WINDOW, walk, REVISION);
        let mut all = labels(&toasts, WINDOW);
        toasts.failed(WINDOW, walk, REVISION);
        all.extend(labels(&toasts, WINDOW));
        for label in all {
            assert!(label.split(' ').count() <= 3, "{label}");
        }
    }
}

#[test]
fn a_toast_goes_after_six_seconds_not_counting_the_hover() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    toasts.step(seconds(10), REVISION);
    toasts.step(seconds(13), REVISION);
    let (_, label) = texts(&toasts, WINDOW)[0];
    assert_eq!(
        pointer(&mut toasts, PointerAction::Moved, label),
        Pointed::Passed,
        "a move reaches the chart too"
    );
    toasts.step(seconds(30), REVISION);
    assert!(!labels(&toasts, WINDOW).is_empty(), "paused while hovered");
    pointer(&mut toasts, PointerAction::Left, label);
    toasts.step(seconds(32), REVISION);
    assert!(!labels(&toasts, WINDOW).is_empty(), "five seconds shown");
    toasts.take_changed();
    toasts.step(seconds(33), REVISION);
    assert!(labels(&toasts, WINDOW).is_empty(), "six seconds shown");
    assert!(toasts.take_changed(), "the window draws again");
}

#[test]
fn a_press_on_the_button_walks_and_one_beside_it_is_kept() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    let drawn = texts(&toasts, WINDOW);
    let (_, label) = drawn[0];
    let (_, button) = drawn[1];
    let press = PointerAction::Pressed(Button::Primary);
    let on = |point: Point| Point::new(point.x + 1.0, point.y - 2.0);
    assert_eq!(
        pointer(&mut toasts, press, on(button)),
        Pointed::Pressed(Walk::Redo)
    );
    assert_eq!(pointer(&mut toasts, press, on(label)), Pointed::Taken);
    assert_eq!(
        pointer(&mut toasts, press, Point::new(5.0, 5.0)),
        Pointed::Passed,
        "away from the toast"
    );
    toasts.failed(WINDOW, Walk::Undo, REVISION);
    let (_, label) = texts(&toasts, WINDOW)[0];
    assert_eq!(
        pointer(&mut toasts, press, on(label)),
        Pointed::Taken,
        "a toast without a button walks nothing"
    );
}

#[test]
fn the_hovered_button_is_filled_and_a_closed_window_drops_its_toast() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    let fills = |toasts: &Toasts| {
        toasts
            .draw(WINDOW, surface(&theme), 0.0)
            .iter()
            .filter(|command| matches!(command, Command::FillRects { .. }))
            .count()
    };
    assert_eq!(fills(&toasts), 1, "the surface");
    let (_, button) = texts(&toasts, WINDOW)[1];
    pointer(
        &mut toasts,
        PointerAction::Moved,
        Point::new(button.x + 1.0, button.y - 2.0),
    );
    assert_eq!(fills(&toasts), 2, "and the button's hover");
    toasts.close(WindowKey(4));
    assert!(!labels(&toasts, WINDOW).is_empty(), "another window closed");
    toasts.close(WINDOW);
    assert!(labels(&toasts, WINDOW).is_empty());
}

#[test]
fn a_toast_sits_above_the_windows_foot_and_clears_what_is_below() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    let top = |above: f32| {
        toasts
            .draw(WINDOW, surface(&theme), above)
            .into_iter()
            .find_map(|command| {
                let Command::FillRects { rects, .. } = command else {
                    return None;
                };
                rects.first().map(|rect| rect.y)
            })
            .unwrap()
    };
    assert!(top(0.0) < 600.0, "inside the window");
    assert!((top(0.0) - top(40.0) - 40.0).abs() < 0.001, "40 px higher");
}

#[test]
fn the_toast_sits_centred_around_its_label_and_button() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    let commands = toasts.draw(WINDOW, surface(&theme), 0.0);
    let [
        Command::FillRects { rects, .. },
        Command::Polyline { .. },
        Command::Text {
            origin: label,
            weight: label_weight,
            ..
        },
        Command::Text {
            origin: button,
            weight: button_weight,
            ..
        },
    ] = &commands[..]
    else {
        panic!("a surface, its border, the label and the button: {commands:?}");
    };
    let [rect] = rects[..] else {
        panic!("one surface: {rects:?}");
    };
    let font = theme.length(LengthToken::TextMd);
    let padding = theme.length(LengthToken::MediumSpace);
    let width = |chars: f32| chars * font * 0.6 + 2.0 * padding;
    let checks = [
        (
            rect.width,
            width(6.0) + width(4.0),
            "around \"Undone\" and \"Redo\"",
        ),
        (rect.height, font + 2.0 * padding, "a line high"),
        (rect.x + rect.width / 2.0, 400.0, "centred"),
        (
            rect.y + rect.height,
            600.0 - theme.length(LengthToken::LargeSpace),
            "above the foot",
        ),
        (label.x, rect.x + padding, "the label inside the padding"),
        (
            button.x,
            rect.x + width(6.0) + padding,
            "the button after it",
        ),
        (
            label.y,
            rect.y + rect.height - padding - font * 0.25,
            "on its baseline",
        ),
        (button.y, label.y, "on the same line"),
    ];
    for (got, want, what) in checks {
        assert!((got - want).abs() < 0.01, "{what}: {got} for {want}");
    }
    assert_ne!(label_weight, button_weight, "the button stands out");
}

#[test]
fn the_border_goes_round_the_toast() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Redo, REVISION);
    let commands = toasts.draw(WINDOW, surface(&theme), 0.0);
    let [
        Command::FillRects { rects, .. },
        Command::Polyline { points, .. },
        ..,
    ] = &commands[..]
    else {
        panic!("a surface and its border first: {commands:?}");
    };
    assert_eq!(corners(points), corners_of(rects[0]));
}

/// Each of `points` as its coordinates.
fn corners(points: &[Point]) -> Vec<(f32, f32)> {
    points.iter().map(|point| (point.x, point.y)).collect()
}

/// The corners of `rect` clockwise from the top left, back to it.
fn corners_of(rect: Rect) -> Vec<(f32, f32)> {
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    vec![
        (rect.x, rect.y),
        (right, rect.y),
        (right, bottom),
        (rect.x, bottom),
        (rect.x, rect.y),
    ]
}

#[test]
fn an_edit_after_the_walk_takes_the_toast_down() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, REVISION);
    toasts.follow(REVISION);
    assert!(
        !labels(&toasts, WINDOW).is_empty(),
        "nothing since the walk"
    );
    toasts.take_changed();
    toasts.follow(REVISION + 1);
    assert!(labels(&toasts, WINDOW).is_empty(), "an edit followed it");
    assert!(toasts.take_changed(), "the window draws again");
    toasts.failed(WINDOW, Walk::Redo, REVISION);
    toasts.step(seconds(1), REVISION + 1);
    assert!(labels(&toasts, WINDOW).is_empty(), "a step sees it too");
}
