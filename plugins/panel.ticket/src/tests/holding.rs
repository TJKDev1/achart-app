//! A press takes time, and what it does is what the button said when it went down.

use achart_sdk::draw::Point;
use achart_sdk::draw::input::{Button, NamedKey, PointerAction, TextEvent, TouchPhase};
use achart_sdk::panel::Event;

use super::made::{LIVE, data};
use super::press::the_buy;
use super::screen::{PAPER, REAL, Screen, pointer};
use super::{TERMS, paper};
use crate::order::News;
use crate::ticket::{KIND, SEND, SIDE, UNIT, key_of};
use crate::{Field, Kind, Side};

const DOWN: PointerAction = PointerAction::Pressed(Button::Primary);
const UP: PointerAction = PointerAction::Released(Button::Primary);

/// Half of the cash at the market.
fn half() -> Screen {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Buy, Kind::Market);
    screen.press(UNIT.child(2));
    screen.fill(Field::Amount, "50");
    screen
}

/// The price of the market moves.
fn trade_at(screen: &mut Screen, price: &str) {
    let mut account = paper();
    account.bars = data("time close", &[&format!("9/13:04 {price}")]);
    account.give(&mut screen.ticket);
    screen.look();
}

#[test]
fn a_press_sends_what_the_button_said_when_it_went_down() {
    let mut screen = half();
    let point = screen.middle(SEND);
    let said = screen.shown();
    screen.pointer(DOWN, point);
    trade_at(&mut screen, "48000");
    assert_eq!(screen.shown(), said, "nothing moves under the press");
    screen.pointer(UP, point);
    let size = screen.sent().unwrap().size;
    let words = format!(
        "Paper buy {} BTC",
        crate::Step::new(Some(1e-8)).write_size(size)
    );
    assert!(said.contains(&words), "{words} {said:?}");

    // Without a press the numbers follow the price, and after one that ended elsewhere.
    let mut screen = half();
    screen.pointer(DOWN, point);
    trade_at(&mut screen, "48000");
    let away = Point::new(4.0, 300.0);
    screen.pointer(PointerAction::Moved, away);
    assert_eq!(screen.shown().last(), said.last());
    screen.pointer(UP, away);
    assert_eq!(screen.sent(), None);
    assert_ne!(screen.shown().last(), said.last());
    // A press on something else holds nothing.
    let mut screen = half();
    screen.pointer(DOWN, screen.middle(SIDE.child(0)));
    trade_at(&mut screen, "48000");
    assert_ne!(screen.shown().last(), said.last());
}

#[test]
fn a_press_sends_nothing_if_more_than_the_price_changed() {
    type Change = fn(&mut Screen);
    let changes: [(&str, Change); 6] = [
        ("the account", |screen| {
            screen.switch(&REAL, &LIVE);
            screen.switch(&PAPER, &LIVE);
        }),
        ("the market", |screen| {
            screen.switch(&PAPER, &["symbol|ETH/USD|ETH|USD", "connected"]);
        }),
        ("a lock", |screen| {
            screen.switch(&["account|paper", "paper", "locked"], &LIVE);
            screen.switch(&PAPER, &LIVE);
        }),
        ("the side", |screen| {
            screen.ticket.draft.side = Side::Sell;
        }),
        ("a key", |screen| {
            screen.key(NamedKey::ArrowUp);
        }),
        ("the size", |screen| {
            screen.write("1");
        }),
    ];
    for (what, change) in changes {
        let mut screen = Screen::with_buy();
        let point = screen.middle(SEND);
        screen.pointer(DOWN, point);
        // A press takes the keyboard to the button.
        screen.ticket.ui.set_focus(Some(key_of(Field::Amount)));
        change(&mut screen);
        screen.look();
        screen.pointer(UP, point);
        assert_eq!(screen.sent(), None, "{what}");
    }
    // The same ones again are no change.
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    screen.switch(&PAPER, &LIVE);
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_that_wrote_a_number_out_is_spent_until_all_are_up() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.finger(1, TouchPhase::Started, SEND);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    screen.finger(2, TouchPhase::Started, SEND);
    screen.finger(1, TouchPhase::Ended, SEND);
    screen.finger(2, TouchPhase::Ended, SEND);
    assert_eq!(screen.sent(), None);
    screen.touch(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));

    // The first finger stays where it is.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.finger(1, TouchPhase::Started, KIND.child(1));
    screen.touch_with(2, SEND);
    screen.press(SEND);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    screen.finger(1, TouchPhase::Cancelled, SEND);
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));

    // Another button of the mouse is a press too.
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.fill(Field::Amount, "0,05");
    screen.pointer(DOWN, point);
    screen.pointer(PointerAction::Pressed(Button::Secondary), point);
    screen.pointer(UP, point);
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
    screen.pointer(PointerAction::Released(Button::Secondary), point);
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_whose_end_got_lost_is_over_with_the_next() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.pointer(DOWN, screen.middle(SEND));
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_ends_what_the_input_method_composes_and_sends_nothing() {
    let compose = |screen: &mut Screen| {
        let text = TextEvent::Preedit {
            text: "1".into(),
            cursor: Some((1, 1)),
        };
        screen.blindly(&Event::Text(text));
        screen.look();
        assert!(screen.ticket.ui.is_composing());
    };
    for with_finger in [false, true] {
        let press = |screen: &mut Screen| {
            if with_finger {
                screen.touch(SEND);
            } else {
                screen.press(SEND);
            }
        };
        let mut screen = Screen::with_buy();
        compose(&mut screen);
        press(&mut screen);
        assert!(!screen.ticket.ui.is_composing());
        assert_eq!(screen.sent(), None);
        assert_eq!(screen.text(Field::Amount), "0.0500");
        press(&mut screen);
        assert_eq!(screen.sent(), Some(the_buy()));
    }
    // While it composes, Enter is its own key.
    let mut screen = Screen::with_buy();
    compose(&mut screen);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    screen.write("1");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent().map(|order| order.size), Some(0.051));
}

#[test]
fn a_locked_account_takes_no_press_that_was_down() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    let locked = ["account|paper", "paper", "locked"];
    screen.tell_account(&locked);
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
}

#[test]
fn a_press_is_over_when_the_window_loses_the_keyboard() {
    let lose = |screen: &mut Screen| {
        screen.blindly(&Event::Text(TextEvent::FocusLost));
        screen.look();
    };
    // Another button or a finger that was down can't tell its end any more.
    let downs: [fn(&mut Screen); 2] = [
        |screen| {
            let point = screen.middle(SEND);
            screen.pointer(PointerAction::Pressed(Button::Secondary), point);
        },
        |screen| screen.finger(3, TouchPhase::Started, SEND),
    ];
    for down in downs {
        let mut screen = Screen::with_buy();
        screen.fill(Field::Amount, "0,05");
        down(&mut screen);
        screen.press(SEND);
        assert_eq!(screen.sent(), None);
        lose(&mut screen);
        screen.press(SEND);
        assert_eq!(screen.sent(), Some(the_buy()));
    }
    // The numbers follow the price again, and a late end sends nothing.
    let mut screen = half();
    let point = screen.middle(SEND);
    let said = screen.shown();
    screen.pointer(DOWN, point);
    trade_at(&mut screen, "48000");
    assert_eq!(screen.shown(), said);
    lose(&mut screen);
    assert_ne!(screen.shown().last(), said.last());
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
    screen.press(SEND);
    assert!(screen.sent().is_some());
}

/// The cash changes, or the coins, as the row `standing` of the broker says.
fn holds(screen: &mut Screen, standing: &str) {
    super::holding(standing).give(&mut screen.ticket);
}

#[test]
fn a_press_sends_nothing_the_account_takes_no_more() {
    type Start = fn() -> Screen;
    type Change = fn(&mut Screen);
    let most: Change = |screen| {
        let lines = [PAPER[0], PAPER[1], PAPER[2], "most|1000"];
        screen.tell_account(&lines);
    };
    let poor: Change = |screen| holds(screen, "0.25 95060 0.1 1000 1000");
    let unsaid: Change = |screen| holds(screen, "0.25 95060 0.1 1000 -");
    let sold: Change = |screen| holds(screen, "0.01 95060 0.01 36342.18 31540.21");
    // The market now takes sizes only in steps that this one doesn't fit.
    let coarse: Change = |screen| {
        let mut account = paper();
        account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.04 0.1 1"]);
        account.give(&mut screen.ticket);
    };
    let sale = || {
        let mut screen = Screen::on_paper();
        screen.choose(Side::Sell, Kind::Market);
        screen.fill(Field::Amount, "0.05");
        screen
    };
    let cases: [(Start, Change, &str); 8] = [
        (Screen::with_buy, most, "Over $1,000 max"),
        (Screen::with_buy, poor, "Over free $1,000.00"),
        (Screen::with_buy, unsaid, "Not known"),
        (sale, sold, "Over 0.0100 max"),
        // Half of what is left now would be right, and isn't what the button said.
        (half, most, "Over $1,000 max"),
        (half, poor, ""),
        (Screen::with_buy, coarse, ""),
        // The field stays as it is, and the size that it came to is on no step any more.
        (half, coarse, ""),
    ];
    for (start, change, why) in cases {
        for with_key in [false, true] {
            let mut screen = start();
            let point = screen.middle(SEND);
            if with_key {
                screen.ticket.ui.set_focus(Some(key_of(Field::Amount)));
                // The rows came after the last View.
                change(&mut screen);
                screen.key(NamedKey::Enter);
            } else {
                screen.pointer(DOWN, point);
                change(&mut screen);
                screen.look();
                screen.pointer(UP, point);
            }
            assert_eq!(screen.sent(), None, "{why}");
            assert!(
                why.is_empty() || screen.shows(why),
                "{why}: {:?}",
                screen.shown()
            );
        }
    }
}

#[test]
fn a_press_counts_with_the_price_it_saw() {
    // All of the cash, which wouldn't pay for as many coins at the new price.
    let mut screen = half();
    screen.fill(Field::Amount, "100");
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    trade_at(&mut screen, "99000");
    screen.pointer(UP, point);
    let sent = screen.sent().unwrap().size;
    assert!(sent * 96_631.9 > 31_000.0, "{sent}");
}

#[test]
fn a_press_on_a_button_that_was_sending_sends_nothing() {
    let sending = || {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        assert!(screen.shows("Sending\u{2026}"));
        screen
    };
    let refused = |screen: &mut Screen| {
        let news = News::NotSent("late".to_owned());
        screen.ticket.hear(screen.ticket.call, news);
    };
    let mut screen = sending();
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    refused(&mut screen);
    screen.look();
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);

    // Nor does its end send what another press went down on.
    let mut screen = sending();
    screen.pointer(DOWN, point);
    refused(&mut screen);
    screen.look();
    screen.finger(1, TouchPhase::Started, SEND);
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
    screen.finger(1, TouchPhase::Ended, SEND);
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));

    // It is open again, and the user hasn't seen that.
    let mut screen = sending();
    refused(&mut screen);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    let mut screen = sending();
    refused(&mut screen);
    screen.press(SEND);
    assert_eq!(
        screen.sent(),
        Some(the_buy()),
        "it shows after the pointer moved"
    );
}

#[test]
fn a_press_is_over_when_the_pointer_leaves() {
    let mut screen = Screen::with_buy();
    let away = Point::new(4.0, 300.0);
    // The host doesn't say how the second button ends once the first one is up.
    let other = Button::Secondary;
    screen.pointer(DOWN, away);
    screen.pointer(PointerAction::Pressed(other), away);
    screen.pointer(UP, away);
    screen.pointer(PointerAction::Left, away);
    screen.fill(Field::Amount, "0,05");
    screen.press(SEND);
    assert_eq!(screen.sent(), None, "it writes the number out");
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));

    // One on the button sends nothing after that, and a finger goes on.
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    screen.pointer(PointerAction::Left, point);
    assert_eq!(screen.ticket.held, None);
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
    screen.finger(1, TouchPhase::Started, SEND);
    screen.pointer(PointerAction::Left, away);
    assert_eq!(screen.ticket.held, Some(SEND));
    screen.finger(1, TouchPhase::Ended, SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_that_wrote_a_number_out_is_forgotten_when_the_pointer_leaves() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    let point = screen.middle(SEND);
    screen.pointer(DOWN, point);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    screen.pointer(PointerAction::Left, point);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_on_a_button_that_is_shut_by_then_sends_nothing() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    // The host draws the ticket only after the press.
    screen.tell_account(&["account|paper", "paper", "locked"]);
    let press = pointer(DOWN, point);
    screen.blindly(&Event::Input(press));
    screen.tell_account(&PAPER);
    screen.look();
    // Not even with a finger on the button by then.
    screen.finger(1, TouchPhase::Started, SEND);
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
}
