//! A press takes time, and what it does is what the button said when it went down.

use achart_sdk::Panel as _;
use achart_sdk::draw::Point;
use achart_sdk::draw::input::{Button, NamedKey, PointerAction, TextEvent, TouchPhase};
use achart_sdk::panel::Event;

use super::made::{LIVE, data};
use super::paper;
use super::press::the_buy;
use super::screen::{PAPER, REAL, Screen, account};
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
    assert_eq!(screen.sent(), Some(&the_buy()));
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
    assert_eq!(screen.sent(), Some(&the_buy()));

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
    assert_eq!(screen.sent(), Some(&the_buy()));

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
    assert_eq!(screen.sent(), Some(&the_buy()));
}

#[test]
fn a_press_whose_end_got_lost_is_over_with_the_next() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.pointer(DOWN, screen.middle(SEND));
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(&the_buy()));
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
        assert_eq!(screen.sent(), Some(&the_buy()));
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
    let locked = account(&["account|paper", "paper", "locked"]);
    screen.ticket.app_data(&locked).unwrap();
    screen.pointer(UP, point);
    assert_eq!(screen.sent(), None);
}
