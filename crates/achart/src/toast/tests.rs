use achart_core::Timestamp;
use achart_desktop::WindowKey;
use achart_draw::input::{Button, Modifiers, PointerAction, PointerEvent};
use achart_draw::theme::{ColorToken, Mode, Theme};
use achart_draw::{Command, Point, Rect};

use super::{Pointed, TOAST_FOR, Toasts, Walk};
use crate::foot::Foot;
use crate::test_support::{HalfEm, panel_of, token_of};

const WINDOW: WindowKey = WindowKey(3);
/// The graph's revision after each walk the tests show.
const REVISION: u64 = 7;

fn theme() -> Theme {
    Theme::new(Mode::Dark)
}

/// The foot of a window of 800 by 600, `above` pixels up.
fn foot(theme: &Theme, above: f32) -> Foot<'_> {
    Foot {
        theme,
        area: Rect {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 600.0 - above,
        },
        avoid: &[],
        measure: &HalfEm,
    }
}

/// The texts `toasts` draw in `window`, and where each starts.
fn texts(toasts: &Toasts, window: WindowKey) -> Vec<(String, Point)> {
    let theme = theme();
    toasts
        .draw(window, foot(&theme, 0.0))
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
    toasts.pointer(WINDOW, &event, foot(&theme, 0.0))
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
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["Undone", "Redo"]);
    assert!(
        labels(&toasts, WindowKey(4)).is_empty(),
        "in its window only"
    );
    toasts.walked(WINDOW, Walk::Redo, None, REVISION);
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
        toasts.walked(WINDOW, walk, None, REVISION);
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
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    toasts.step(seconds(10), REVISION);
    toasts.step(seconds(13), REVISION);
    let (_, label) = texts(&toasts, WINDOW)[0];
    assert_eq!(
        pointer(&mut toasts, PointerAction::Moved, label),
        Pointed::Over,
        "it covers the chart"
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
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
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
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let fills = |toasts: &Toasts| {
        toasts
            .draw(WINDOW, foot(&theme, 0.0))
            .iter()
            .filter(|command| matches!(command, Command::FillTriangles { .. }))
            .count()
    };
    assert_eq!(fills(&toasts), 1, "the toast");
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
fn the_hovered_buttons_text_reads_on_its_fill() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let (_, button) = texts(&toasts, WINDOW)[1];
    pointer(&mut toasts, PointerAction::Moved, button);
    let commands = toasts.draw(WINDOW, foot(&theme, 0.0));
    // The shadow, the toast and its label come first, and the text goes on the fill.
    let [Command::FillTriangles { color, .. }, Command::Text { .. }] = &commands[3..] else {
        panic!("the button's fill, then its text: {commands:?}");
    };
    // The engine checks this pair's contrast in every theme.
    assert_eq!(*color, ColorToken::AccentHover.into());
}

#[test]
fn a_toast_sits_above_the_windows_foot_and_clears_what_is_below() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let top = |above: f32| {
        let commands = toasts.draw(WINDOW, foot(&theme, above));
        panel_of(&commands).y
    };
    assert!(top(0.0) < 600.0, "inside the window");
    assert!((top(0.0) - top(40.0) - 40.0).abs() < 0.001, "40 px higher");
}

#[test]
fn the_toast_sits_centred_around_its_label_and_button() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let commands = toasts.draw(WINDOW, foot(&theme, 0.0));
    let [
        Command::Shadow { rect, .. },
        Command::FillTriangles { .. },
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
        panic!("a panel, the label and the button: {commands:?}");
    };
    // Lengths of the base theme: a control is 28, its small space 4, medium 8 and large 16, and
    // text 12 high, so a character is 6 wide.
    let button_width = 4.0 * 6.0 + 2.0 * 12.0;
    let checks = [
        (rect.height, 40.0, "a control with 6 above and below"),
        (
            rect.width,
            16.0 + 6.0 * 6.0 + 16.0 + button_width + 6.0,
            "around \"Undone\" and \"Redo\"",
        ),
        (rect.x + rect.width / 2.0, 400.0, "centred"),
        (rect.y + rect.height, 600.0 - 16.0, "above the foot"),
        (label.x, rect.x + 16.0, "the label inside the padding"),
        (
            button.x,
            rect.x + rect.width - 6.0 - button_width + 12.0,
            "the button's text inside it",
        ),
        (label.y, rect.y + 14.0 + 12.0 * 0.8, "a line in the middle"),
        (button.y, label.y, "on the same line"),
    ];
    for (got, want, what) in checks {
        assert!((got - want).abs() < 0.01, "{what}: {got} for {want}");
    }
    assert_ne!(label_weight, button_weight, "the button stands out");
}

#[test]
fn a_toast_is_on_the_accent_with_text_that_reads_on_it() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let commands = toasts.draw(WINDOW, foot(&theme, 0.0));
    let Command::FillTriangles { color, .. } = &commands[1] else {
        panic!("the fill after the shadow: {commands:?}");
    };
    assert_eq!(*color, ColorToken::Accent.into());
    let inks: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            Command::Text { color, .. } => token_of(*color),
            Command::Shadow { .. }
            | Command::FillRects { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. }
            | Command::Clip { .. } => None,
        })
        .collect();
    assert_eq!(inks, [ColorToken::OnAccent; 2]);
}

#[test]
fn a_long_label_is_cut_and_leaves_the_button_its_room() {
    let theme = theme();
    let mut toasts = Toasts::default();
    toasts.edited(WINDOW, "word ".repeat(60), REVISION);
    let [(label, at), (button, undo)] = &texts(&toasts, WINDOW)[..] else {
        panic!("a label and a button");
    };
    assert!(label.ends_with('\u{2026}'), "{label}");
    assert_eq!(button, "Undo");
    #[expect(clippy::cast_precision_loss, reason = "about 90 characters")]
    let end = at.x + label.chars().count() as f32 * 6.0;
    // The label's space and the button's padding are between them.
    assert!(end <= undo.x - 28.0, "{end} runs into {}", undo.x);
    let width = panel_of(&toasts.draw(WINDOW, foot(&theme, 0.0))).width;
    assert!(width <= 640.0 && width > 630.0, "{width}");
}

#[test]
fn an_edit_after_the_walk_takes_the_toast_down() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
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

#[test]
fn a_walk_names_its_step_in_the_middle_of_a_sentence() {
    let mut toasts = Toasts::default();
    for (step, said) in [
        (Some("Symbol changed"), "Undone: symbol changed"),
        (Some("EMA 20 removed"), "Undone: EMA 20 removed"),
        (Some("X"), "Undone: X"),
        (Some(""), "Undone: "),
        (None, "Undone"),
    ] {
        toasts.walked(WINDOW, Walk::Undo, step, REVISION);
        assert_eq!(labels(&toasts, WINDOW)[0], said);
    }
    toasts.walked(WINDOW, Walk::Redo, Some("Symbol changed"), REVISION);
    assert_eq!(labels(&toasts, WINDOW)[0], "Redone: symbol changed");
}

#[test]
fn a_drag_of_the_chart_goes_on_over_the_toast() {
    let mut toasts = Toasts::default();
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    let (_, label) = texts(&toasts, WINDOW)[0];
    let beside = Point::new(5.0, 5.0);
    let press = PointerAction::Pressed(Button::Primary);
    assert_eq!(pointer(&mut toasts, press, beside), Pointed::Passed);
    let over = pointer(&mut toasts, PointerAction::Moved, label);
    assert_eq!(over, Pointed::Passed, "the chart follows the drag");
    let release = PointerAction::Released(Button::Primary);
    assert_eq!(pointer(&mut toasts, release, label), Pointed::Passed);
    let over = pointer(&mut toasts, PointerAction::Moved, label);
    assert_eq!(over, Pointed::Over, "the drag is over");
    let elsewhere = pointer(&mut toasts, PointerAction::Moved, beside);
    assert_eq!(elsewhere, Pointed::Passed);
    assert_eq!(pointer(&mut toasts, press, label), Pointed::Taken);
    let over = pointer(&mut toasts, PointerAction::Moved, label);
    assert_eq!(over, Pointed::Over, "a press on the toast drags nothing");
}
