use achart_core::Timestamp;
use achart_desktop::WindowKey;
use achart_draw::input::{Button, Modifiers, PointerAction, PointerEvent};
use achart_draw::theme::{ColorToken, Mode, Theme};
use achart_draw::{Command, Point, Rect};

use super::{OrderToast, Pointed, TOAST_FOR, Toasts, Walk};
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

/// What a toast with a Cancel button says.
fn cancellable(text: &str) -> OrderToast {
    OrderToast {
        text: text.to_owned(),
        button: Some("Cancel"),
        stays: false,
    }
}

/// What a toast without a button says.
fn plain(text: &str, stays: bool) -> OrderToast {
    OrderToast {
        text: text.to_owned(),
        button: None,
        stays,
    }
}

/// The top of the toast that says `text`, if it shows.
fn top(toasts: &Toasts, text: &str) -> Option<f32> {
    let found = texts(toasts, WINDOW).into_iter();
    let mut found = found.filter(|(said, _)| said == text);
    // The text's baseline is 23.6 under the toast's top.
    found.next().map(|(_, origin)| (origin.y - 23.6).round())
}

/// Where to press the button of the toast that says `text`.
fn button_of(toasts: &Toasts, text: &str) -> Point {
    let drawn = texts(toasts, WINDOW);
    let label = drawn.iter().position(|(said, _)| said == text).unwrap();
    let (_, at) = drawn[label + 1];
    Point::new(at.x + 1.0, at.y - 2.0)
}

const PRESS: PointerAction = PointerAction::Pressed(Button::Primary);
const RELEASE: PointerAction = PointerAction::Released(Button::Primary);

#[test]
fn toasts_of_orders_stand_above_each_other_and_each_keeps_its_row() {
    let mut toasts = Toasts::default();
    for key in ["a", "b", "c"] {
        toasts.tell(WINDOW, key, cancellable(key));
    }
    // 600 less 16 and 40, and 46 for each row.
    let tops = |toasts: &Toasts| ["a", "b", "c", "d"].map(|key| top(toasts, key));
    assert_eq!(tops(&toasts), [Some(544.0), Some(498.0), Some(452.0), None]);
    toasts.take_down("b");
    assert_eq!(tops(&toasts), [Some(544.0), None, Some(452.0), None]);
}

/// A press meant for the order that was there must not cancel another.
#[test]
fn a_row_rests_for_a_second_before_another_toast_has_it() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", cancellable("a"));
    toasts.take_down("a");
    toasts.tell(WINDOW, "b", cancellable("b"));
    assert_eq!(top(&toasts, "b"), Some(498.0), "above the empty row");
    toasts.tell(WindowKey(4), "other", cancellable("other"));
    let other = texts(&toasts, WindowKey(4))[0].1.y - 23.6;
    assert!((other - 544.0).abs() < 0.01, "no matter for another window");

    toasts.step(seconds(10), REVISION);
    toasts.step(Timestamp(seconds(11).0 - 1), REVISION);
    toasts.tell(WINDOW, "c", cancellable("c"));
    assert_eq!(top(&toasts, "c"), Some(452.0), "still at rest");
    toasts.step(seconds(11), REVISION);
    toasts.tell(WINDOW, "d", cancellable("d"));
    assert_eq!(top(&toasts, "d"), Some(544.0), "a second after");
}

#[test]
fn a_press_counts_once_it_ends_on_the_button_where_it_began() {
    let mut toasts = Toasts::default();
    for key in ["a", "b"] {
        toasts.tell(WINDOW, key, cancellable(key));
    }
    let [a, b] = ["a", "b"].map(|key| button_of(&toasts, key));
    let mut send = |action, at| pointer(&mut toasts, action, at);
    assert_eq!(send(PRESS, a), Pointed::Taken, "not yet");
    assert_eq!(send(RELEASE, a), Pointed::Order("a".to_owned()));
    assert_eq!(send(RELEASE, a), Pointed::Passed, "once");
    assert_eq!(send(PRESS, b), Pointed::Taken);
    assert_eq!(send(RELEASE, a), Pointed::Passed, "on another button");
    assert_eq!(send(RELEASE, b), Pointed::Passed, "which ended it");
    let beside = Point::new(a.x - 40.0, a.y);
    assert_eq!(send(PRESS, a), Pointed::Taken);
    assert_eq!(send(RELEASE, beside), Pointed::Passed, "beside the button");
    assert_eq!(send(PRESS, beside), Pointed::Taken);
    assert_eq!(send(RELEASE, a), Pointed::Passed, "began beside it");
    assert_eq!(send(PRESS, a), Pointed::Taken);
    let other = PointerAction::Released(Button::Secondary);
    assert_eq!(send(other, a), Pointed::Passed, "another button");
}

#[test]
fn a_press_that_began_before_the_button_changed_does_nothing() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", cancellable("Sent"));
    let mut press_then = |change: &dyn Fn(&mut Toasts)| {
        let at = button_of(&toasts, "Sent");
        assert_eq!(pointer(&mut toasts, PRESS, at), Pointed::Taken);
        change(&mut toasts);
        let ended = pointer(&mut toasts, RELEASE, at);
        toasts.tell(WINDOW, "a", cancellable("Sent"));
        ended
    };
    let pressed = Pointed::Order("a".to_owned());
    let another = || OrderToast {
        button: Some("Cancer"),
        ..cancellable("Sent")
    };
    assert_eq!(press_then(&|_| {}), pressed);
    let change = |toasts: &mut Toasts| toasts.tell(WINDOW, "a", another());
    assert_eq!(press_then(&change), Pointed::Passed, "another word");
    let and_back = |toasts: &mut Toasts| {
        toasts.tell(WINDOW, "a", another());
        toasts.tell(WINDOW, "a", cancellable("Sent"));
    };
    assert_eq!(press_then(&and_back), Pointed::Passed, "and back");
    let same = |toasts: &mut Toasts| toasts.tell(WINDOW, "a", cancellable("Rest"));
    assert_eq!(press_then(&same), pressed, "the same word");
    let elsewhere = |toasts: &mut Toasts| toasts.tell(WINDOW, "b", another());
    assert_eq!(press_then(&elsewhere), pressed, "another toast");
    let again = |toasts: &mut Toasts| {
        toasts.take_down("a");
        toasts.step(seconds(1), REVISION);
        toasts.step(seconds(2), REVISION);
        toasts.tell(WINDOW, "a", cancellable("Sent"));
    };
    assert_eq!(press_then(&again), Pointed::Passed, "another toast there");
}

#[test]
fn a_new_word_for_a_key_takes_the_place_of_the_old_one() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", cancellable("Buy placed"));
    toasts.tell(WINDOW, "b", cancellable("Sell placed"));
    toasts.step(seconds(0), REVISION);
    toasts.step(seconds(5), REVISION);
    toasts.take_changed();
    toasts.tell(WINDOW, "a", plain("Cancelled", false));
    assert!(toasts.take_changed());
    assert_eq!(
        labels(&toasts, WINDOW),
        ["Cancelled", "Sell placed", "Cancel"]
    );
    assert_eq!(top(&toasts, "Cancelled"), Some(544.0), "in its row");
    toasts.step(seconds(6), REVISION);
    assert_eq!(
        labels(&toasts, WINDOW),
        ["Cancelled"],
        "its time starts again"
    );
    toasts.step(seconds(11), REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["Cancelled"]);
    toasts.step(seconds(12), REVISION);
    assert!(labels(&toasts, WINDOW).is_empty());

    toasts.tell(WINDOW, "a", plain("No answer", true));
    toasts.tell(WindowKey(4), "a", plain("Cancelled", false));
    assert!(labels(&toasts, WINDOW).is_empty(), "one for each key");
    assert_eq!(labels(&toasts, WindowKey(4)), ["Cancelled"]);
}

#[test]
fn a_toast_of_an_order_outlives_an_edit_and_no_answer_stays() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", plain("No answer", true));
    toasts.tell(WINDOW, "b", cancellable("Buy placed"));
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    toasts.follow(REVISION + 1);
    assert_eq!(
        labels(&toasts, WINDOW),
        ["No answer", "Buy placed", "Cancel"]
    );
    toasts.step(seconds(0), REVISION);
    toasts.step(seconds(6), REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["No answer"]);
    toasts.step(seconds(600), REVISION);
    assert_eq!(labels(&toasts, WINDOW), ["No answer"]);
    toasts.take_changed();
    toasts.take_down("b");
    assert!(!toasts.take_changed(), "it went already");
    toasts.take_down("a");
    assert!(labels(&toasts, WINDOW).is_empty());
    assert!(toasts.take_changed());
}

#[test]
fn an_undo_toast_takes_the_place_of_the_last_one_alone() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", cancellable("Buy placed"));
    toasts.walked(WINDOW, Walk::Undo, None, REVISION);
    toasts.walked(WINDOW, Walk::Redo, None, REVISION);
    assert_eq!(
        labels(&toasts, WINDOW),
        ["Buy placed", "Cancel", "Redone", "Undo"]
    );
    assert_eq!(top(&toasts, "Redone"), Some(498.0), "at once in its row");
    toasts.drop_button();
    assert_eq!(labels(&toasts, WINDOW), ["Buy placed", "Cancel", "Redone"]);
    toasts.close(WINDOW);
    assert!(labels(&toasts, WINDOW).is_empty());
    toasts.tell(WINDOW, "b", cancellable("b"));
    assert_eq!(top(&toasts, "b"), Some(544.0), "a window opened anew");
}

/// With two rows: the oldest toast without a button goes for a new one, and one with a button or that
/// stays never does.
#[test]
fn toasts_that_have_no_row_wait_for_one() {
    let mut toasts = Toasts::default();
    toasts.tell(WINDOW, "a", plain("Bought", false));
    toasts.tell(WINDOW, "b", plain("Sold", false));
    toasts.tell(WINDOW, "c", cancellable("Buy placed"));
    toasts.arrange(WINDOW, 2);
    assert_eq!(labels(&toasts, WINDOW), ["Sold"], "the oldest went");
    toasts.arrange(WINDOW, 2);
    assert_eq!(labels(&toasts, WINDOW), ["Sold"], "and only that one");
    toasts.step(seconds(0), REVISION);
    toasts.take_changed();
    toasts.step(seconds(1), REVISION);
    assert!(toasts.take_changed(), "its row is free");
    toasts.arrange(WINDOW, 2);
    assert_eq!(top(&toasts, "Buy placed"), Some(544.0));

    toasts.tell(WINDOW, "b", plain("No answer", true));
    toasts.tell(WINDOW, "d", cancellable("Sell placed"));
    toasts.arrange(WINDOW, 2);
    let full = ["Buy placed", "Cancel", "No answer"];
    assert_eq!(labels(&toasts, WINDOW), full, "it waits");
    // The time of the one with a button counts from the first step after it got its row.
    toasts.step(seconds(2), REVISION);
    toasts.step(Timestamp(seconds(8).0 - 1), REVISION);
    toasts.arrange(WINDOW, 2);
    assert_eq!(labels(&toasts, WINDOW), full);
    toasts.step(seconds(8), REVISION);
    toasts.arrange(WINDOW, 2);
    assert_eq!(labels(&toasts, WINDOW), ["No answer"], "its row rests");
    toasts.step(seconds(9), REVISION);
    toasts.arrange(WINDOW, 2);
    assert_eq!(
        labels(&toasts, WINDOW),
        ["Sell placed", "Cancel", "No answer"]
    );
    toasts.step(seconds(10), REVISION);
    toasts.step(seconds(15), REVISION);
    assert_eq!(labels(&toasts, WINDOW).len(), 3, "its time began just now");
}

#[test]
fn a_lower_chart_keeps_the_lowest_toasts() {
    let mut toasts = Toasts::default();
    for key in ["a", "b", "c"] {
        toasts.tell(WINDOW, key, cancellable(key));
    }
    toasts.tell(WindowKey(4), "d", cancellable("d"));
    toasts.arrange(WindowKey(4), 1);
    assert_eq!(top(&toasts, "c"), Some(452.0), "another window's");
    toasts.arrange(WINDOW, 1);
    assert_eq!(labels(&toasts, WINDOW), ["a", "Cancel"]);
    toasts.arrange(WINDOW, 3);
    assert_eq!(top(&toasts, "b"), Some(498.0));
    assert_eq!(top(&toasts, "c"), Some(452.0));
}
