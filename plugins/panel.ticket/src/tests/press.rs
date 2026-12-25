//! When an order goes: once for a press, and only as the user has seen it.

use achart_sdk::core::Timestamp;
use achart_sdk::draw::Point;
use achart_sdk::draw::input::{Button, KeyState, Modifiers, NamedKey, PointerAction, TextEvent};
use achart_sdk::draw::theme::ColorToken;
use achart_sdk::panel::Event;

use super::made::{FILLS, LIVE, ORDERS, data, time};
use super::screen::{PAPER, REAL, Screen, key, pointer};
use super::{TERMS, paper};
use crate::order::{News, Order, Sending};
use crate::ticket::{EXIT, SEND, key_of};
use crate::{Field, Kind, Side};

/// What the design's buy asks for.
pub(super) fn the_buy() -> Order {
    Order {
        size: 0.05,
        limit: Some(95_400.0),
        stop: None,
        stop_loss: None,
        target: None,
    }
}

/// A way to press the button.
type Way = fn(&mut Screen);

/// The ways that press it at once, from a field the user is still in.
const AT_ONCE: [(&str, Way); 3] = [
    ("a click", |screen| screen.press(SEND)),
    ("a finger", |screen| screen.touch(SEND)),
    ("Enter", |screen| {
        screen.key(NamedKey::Enter);
    }),
];

#[test]
fn a_press_sends_the_order_that_is_on_show() {
    for (way, press) in AT_ONCE {
        let mut screen = Screen::with_buy();
        assert_eq!(screen.sent(), None);
        press(&mut screen);
        assert_eq!(screen.sent(), Some(the_buy()), "{way}");
        assert!(screen.shows("Sending\u{2026}"));
    }
}

#[test]
fn a_double_click_and_a_held_enter_make_one_order() {
    let mut screen = Screen::with_buy();
    screen.key_with(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE);
    for _ in 0..3 {
        screen.key_with(NamedKey::Enter, KeyState::Repeated, Modifiers::NONE);
    }
    assert_eq!(screen.sent(), Some(the_buy()));
    // A refusal lets the user press again. The held key does nothing: it is a new order.
    screen.hear(News::NotSent("late".to_owned()));
    screen.key_with(NamedKey::Enter, KeyState::Repeated, Modifiers::NONE);
    assert_eq!(screen.sent(), None);

    // Between two Views the second press finds no order that was shown.
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    let click = |screen: &mut Screen| {
        for action in [
            PointerAction::Pressed(Button::Primary),
            PointerAction::Released(Button::Primary),
        ] {
            screen.blindly(&Event::Input(pointer(action, point)));
        }
    };
    click(&mut screen);
    assert_eq!(screen.sent(), Some(the_buy()));
    screen.ticket.hear(1, News::NotSent("late".to_owned()));
    click(&mut screen);
    assert_eq!(screen.sent(), None);
    screen.look();
    click(&mut screen);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_that_writes_a_number_out_sends_nothing() {
    // What is typed, what the field makes of it, and the price that goes then.
    let typed = [
        ("95400,5", "95,400.5", 95_400.5),
        ("95,400", "95,400.0", 95_400.0),
        ("95.400", "95.4", 95.4),
        ("95.4k", "95,400.0", 95_400.0),
        ("95400.04", "95,400.0", 95_400.0),
    ];
    for (typed, written, price) in typed {
        for (way, press) in AT_ONCE {
            let mut screen = Screen::with_buy();
            screen.fill(Field::Price, typed);
            press(&mut screen);
            assert_eq!(screen.sent(), None, "{typed} with {way}");
            assert_eq!(screen.text(Field::Price), written);
            assert!(screen.shows(written) && !screen.shows("Sending\u{2026}"));
            press(&mut screen);
            let limit = screen.sent().and_then(|order| order.limit);
            assert_eq!(limit, Some(price), "{typed} with {way} again");
        }
    }
}

#[test]
fn a_tab_to_the_button_shows_the_number_so_the_next_enter_sends() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    // The units and the exits come before it.
    for _ in 0..3 {
        screen.key(NamedKey::Tab);
        assert_eq!(screen.text(Field::Amount), "0.0500");
    }
    assert_eq!(screen.ticket.ui.focus(), Some(SEND));
    assert_eq!(screen.sent(), None);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));

    // Without a View between them nobody has seen the number.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    let tab = key(NamedKey::Tab, KeyState::Pressed, Modifiers::NONE);
    let enter = key(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE);
    for event in [&tab, &tab, &tab, &enter] {
        screen.blindly(&Event::Input(event.clone()));
    }
    assert_eq!(screen.text(Field::Amount), "0.0500");
    assert_eq!(screen.sent(), None);
}

#[test]
fn a_paste_is_held_and_a_text_of_the_fields_own_is_not() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "95,300.0");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent().and_then(|order| order.limit), Some(95_300.0));

    // The field wrote this one, so putting the same in its place changes nothing.
    let mut screen = Screen::with_buy();
    assert_eq!(screen.text(Field::Price), "95,400.0");
    screen.fill(Field::Price, "95,400.0");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));

    // It's exactly how this market writes the number.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "95400.0");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_press_that_starts_elsewhere_or_ends_elsewhere_sends_nothing() {
    let mut screen = Screen::with_buy();
    let (button, side) = (screen.middle(SEND), Point::new(4.0, 300.0));
    for (from, to) in [(button, side), (side, button)] {
        screen.pointer(PointerAction::Pressed(Button::Primary), from);
        screen.pointer(PointerAction::Moved, to);
        screen.pointer(PointerAction::Released(Button::Primary), to);
        assert_eq!(screen.sent(), None);
    }
    screen.pointer(PointerAction::Pressed(Button::Secondary), button);
    screen.pointer(PointerAction::Released(Button::Secondary), button);
    assert_eq!(screen.sent(), None);
}

#[test]
fn an_order_that_was_never_on_show_doesnt_go() {
    let mut screen = Screen::with_buy();
    screen.blindly(&Event::Text(TextEvent::Commit("1".into())));
    let enter = Event::Input(key(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE));
    screen.blindly(&enter);
    assert_eq!(screen.sent(), None);
    assert_eq!(screen.text(Field::Amount), "0.0510");
    screen.look();
    screen.blindly(&enter);
    assert_eq!(screen.sent().map(|order| order.size), Some(0.051));

    // Nor does another side, another type or another unit.
    for part in ["ticket.side", "ticket.kind", "ticket.unit"] {
        let mut screen = Screen::with_buy();
        let option = achart_ui::Key::named(part);
        let option = option.child(if part == "ticket.side" { 1 } else { 2 });
        let points = [screen.middle(option), screen.middle(SEND)];
        for point in points {
            for action in [
                PointerAction::Pressed(Button::Primary),
                PointerAction::Released(Button::Primary),
            ] {
                screen.blindly(&Event::Input(pointer(action, point)));
            }
        }
        assert_eq!(screen.sent(), None, "{part}");
    }
}

#[test]
fn a_press_on_what_isnt_right_shows_where_that_is() {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Buy, Kind::Stop);
    screen.fill(Field::Price, "97200");
    let muted = screen.find("Enter size");
    assert_eq!(muted.color, ColorToken::TextMuted.into());
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
    assert_eq!(screen.ticket.ui.focus(), Some(key_of(Field::Amount)));
    assert_eq!(screen.find("Enter size").color, ColorToken::Danger.into());
    // The keyboard is there already.
    screen.write("0.05");
    assert_eq!(screen.text(Field::Amount), "0.05");
    screen.key(NamedKey::Enter);
    let stop = screen.sent().map(|order| (order.limit, order.stop));
    assert_eq!(stop, Some((None, Some(97_200.0))));
    assert!(!screen.ticket.was_tried, "the next one starts anew");

    // At the market nobody can type a price, so nothing gets the keyboard.
    let mut lost = paper();
    lost.bars = data("time close", &[]);
    let mut screen = Screen::of(&lost, &LIVE, &PAPER);
    screen.choose(Side::Buy, Kind::Market);
    screen.press(SEND);
    assert_ne!(screen.ticket.ui.focus(), Some(key_of(Field::Price)));
    assert_eq!(screen.sent(), None);
}

#[test]
fn an_order_carries_what_the_user_chose() {
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    screen.fill(Field::Stop, "94700");
    screen.press(SEND);
    let with_stop = Order {
        stop_loss: Some(94_700.0),
        ..the_buy()
    };
    assert_eq!(screen.sent(), Some(with_stop));

    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(2));
    screen.fill(Field::Target, "96800");
    screen.press(SEND);
    let with_target = Order {
        target: Some(96_800.0),
        ..the_buy()
    };
    assert_eq!(screen.sent(), Some(with_target));

    // A sale has a size below 0, and at the market no price.
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    screen.fill(Field::Amount, "0.05");
    screen.press(SEND);
    let sale = Order {
        size: -0.05,
        limit: None,
        ..the_buy()
    };
    assert_eq!(screen.sent(), Some(sale));
}

/// The ticket after its order went out and the broker answered, as the broker's rows say with `orders`
/// and `fills`.
fn answered(orders: &[&str], fills: &[&str]) -> Screen {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let name = (time("9/13:03").0, 7);
    screen.hear(News::Sent(name));
    assert!(screen.sent().is_some());
    screen.hear(News::Answered(name));
    assert!(screen.shows("Outcome unknown"), "no row says so");
    let mut account = paper();
    account.orders = data(ORDERS, orders);
    account.hand_fills = data(FILLS, fills);
    account.give(&mut screen.ticket);
    screen.look();
    screen
}

#[test]
fn an_order_is_placed_once_the_brokers_rows_say_so() {
    let rests = answered(&["9/13:03 7 0.05 0 95400 - - -"], &[]);
    let filled = answered(&[], &["9/13:03 9/13:03 7 0.05 0 0.05 95400 95400 - - -"]);
    for mut screen in [rests, filled] {
        assert_eq!(screen.ticket.sending, Sending::Nothing);
        // The next one starts at the same price without a size.
        assert_eq!(screen.text(Field::Price), "95,400.0");
        assert_eq!(screen.text(Field::Amount), "");
        assert_eq!(screen.ticket.draft.kind, Kind::Limit);
        assert!(screen.shows("Paper buy") && screen.shows("Enter size"));
        screen.press(SEND);
        assert_eq!(screen.sent(), None);
    }
    // Another order's row says nothing of it.
    let other = answered(&["9/13:03 8 0.05 0 95400 - - -"], &[]);
    assert!(other.shows("Outcome unknown") && !other.shows("Sending\u{2026}"));
}

#[test]
fn an_answer_can_be_a_refusal() {
    let refused = "9/13:03 9/13:03 7 0 0 0.05 - 95400 - no-cash -";
    let mut screen = answered(&[], &[refused]);
    assert!(screen.shows("Paper refused") && !screen.shows("Sending\u{2026}"));
    assert_eq!(screen.text(Field::Amount), "0.0500", "the order stays");
    // The broker starts over and has forgotten it, and the user goes away and comes back.
    let later = Timestamp(time("9/13:04").0);
    paper().give_at(later, &mut screen.ticket, true);
    screen.look();
    assert!(screen.shows("Paper refused"));
    screen.switch(&["account|other", "paper"], &LIVE);
    assert!(!screen.shows("Paper refused"));
    screen.switch(&PAPER, &LIVE);
    assert!(screen.shows("Paper refused") && !screen.shows("Sending\u{2026}"));
    // The note goes with the first change.
    screen.fill(Field::Amount, "0.04");
    assert!(!screen.shows("Paper refused"));
    screen.press(SEND);
    assert_eq!(screen.sent().map(|order| order.size), Some(0.04));
}

#[test]
fn a_refused_order_that_the_broker_lists_after_all_is_placed_for_good() {
    let refused = "9/13:03 9/13:03 7 0 0 0.05 - 95400 - no-cash -";
    let rests = "9/13:03 7 0.05 0 95400 - - -";
    let start_over = |screen: &mut Screen, minute: &str, orders: &[&str], fills: &[&str]| {
        let mut account = paper();
        account.orders = data(ORDERS, orders);
        account.hand_fills = data(FILLS, fills);
        account.give_at(Timestamp(time(minute).0), &mut screen.ticket, true);
        screen.look();
    };
    // A broker forgets the refusal, or keeps its row as history.
    for history in [&[][..], &[refused]] {
        let mut screen = answered(&[], &[refused]);
        start_over(&mut screen, "9/13:04", &[], history);
        assert!(screen.shows("Paper refused"));
        start_over(&mut screen, "9/13:05", &[rests], history);
        assert!(!screen.shows("Paper refused"));
        assert_eq!(screen.text(Field::Amount), "", "it isn't sent again");
        screen.press(SEND);
        assert_eq!(screen.sent(), None);
        // It fills or ends, and its row goes.
        start_over(&mut screen, "9/13:06", &[], history);
        assert!(!screen.shows("Paper refused"));
        assert_eq!(screen.ticket.sending, Sending::Nothing);
    }
    // The ticket reads both rows in one step.
    let mut screen = answered(&[rests], &[refused]);
    assert!(!screen.shows("Paper refused"));
    assert_eq!(screen.text(Field::Amount), "");
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
}

#[test]
fn a_refusal_in_the_rows_of_another_account_isnt_kept() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let name = (time("9/13:03").0, 7);
    screen.hear(News::Answered(name));
    // The app has connected this account anew, and the rows are still those of another one, which has
    // an order of the same name.
    let later = Timestamp(time("9/13:04").0);
    screen.since = later.0;
    screen.switch(&PAPER, &LIVE);
    let mut other = paper();
    let refused = "9/13:03 9/13:03 7 0 0 0.05 - 95400 - no-cash -";
    other.hand_fills = data(FILLS, &[refused]);
    other.give(&mut screen.ticket);
    screen.look();
    assert_eq!(screen.ticket.sending, Sending::Unknown(name));
    // Its own rows come, and none of them names it.
    paper().give_at(later, &mut screen.ticket, true);
    screen.look();
    assert!(screen.shows("Outcome unknown") && !screen.shows("Paper refused"));
}

#[test]
fn while_nobody_knows_nothing_can_be_sent() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let name = (time("9/13:03").0, 7);
    screen.hear(News::Unknown(name));
    assert!(screen.shows("Outcome unknown"));
    let parts = &screen.ticket.seen.parts.all;
    assert!(parts.iter().all(|part| part.key != SEND));
    // Nor changed.
    screen.fill(Field::Amount, "0.04");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    assert_eq!(screen.ticket.sending, Sending::Unknown(name));
    // It turns up.
    let mut account = paper();
    account.orders = data(ORDERS, &["9/13:03 7 0.05 0 95400 - - -"]);
    account.give(&mut screen.ticket);
    screen.look();
    assert_eq!(screen.ticket.sending, Sending::Nothing);
}

#[test]
fn an_order_never_goes_to_another_account_or_market() {
    type Change = fn(&mut Screen);
    let changes: [(&str, Change); 3] = [
        ("another name", |screen| {
            let other = ["account|other", "paper"];
            screen.tell_account(&other);
        }),
        ("real money", |screen| {
            let other = ["account|paper", "live"];
            screen.tell_account(&other);
        }),
        ("another market", |screen| {
            let other = ["symbol|ETH/USD|ETH|USD", "connected"];
            screen.tell_market(&other);
        }),
    ];
    let enter = Event::Input(key(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE));
    for (what, change) in changes {
        let mut screen = Screen::with_buy();
        change(&mut screen);
        screen.blindly(&enter);
        assert_eq!(screen.sent(), None, "{what}");
        assert_eq!(screen.text(Field::Amount), "", "{what}");
        // The news of the one before belong to that account.
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        change(&mut screen);
        assert_eq!(screen.ticket.sending, Sending::Nothing, "{what}");
    }
    // The same ones again change nothing.
    let mut screen = Screen::with_buy();
    screen.tell_account(&PAPER);
    screen.tell_market(&LIVE);
    assert_eq!(screen.text(Field::Amount), "0.05");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn a_shut_button_sends_nothing() {
    let closed: &[&str] = &["account|k", "live", "closed|Opens 06:00 UTC"];
    let locked: &[&str] = &["account|k", "live", "locked"];
    for app in [closed, locked] {
        let mut screen = Screen::with_buy();
        screen.tell_account(app);
        // The other account has its own draft.
        screen.look();
        if app == closed {
            screen.fill(Field::Price, "95400");
            screen.fill(Field::Amount, "0.05");
            screen.press(SEND);
        }
        screen.key(NamedKey::Enter);
        assert_eq!(screen.sent(), None, "{app:?}");
    }
    // Without a live price only a limit can go.
    let mut screen = Screen::of(&paper(), &LIVE[..1], &REAL);
    screen.choose(Side::Buy, Kind::Market);
    screen.fill(Field::Amount, "0.05");
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
    screen.choose(Side::Buy, Kind::Limit);
    screen.fill(Field::Price, "95400");
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn the_press_after_one_that_wrote_a_number_out_sends() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn exits_are_there_if_the_broker_takes_one_or_the_order_has_one() {
    let takes = |exits: u8| {
        let mut account = paper();
        let terms = format!("1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 {exits}");
        account.terms = data(TERMS, &[&terms]);
        account
    };
    let has = |screen: &Screen| {
        let mut parts = screen.ticket.seen.parts.all.iter();
        parts.any(|part| part.key == EXIT.child(0))
    };
    let mut screen = Screen::of(&takes(1), &LIVE, &PAPER);
    screen.choose(Side::Buy, Kind::Limit);
    assert!(has(&screen));
    takes(0).give(&mut screen.ticket);
    screen.look();
    assert!(!has(&screen));
    for exit in [1, 2] {
        let mut screen = Screen::of(&takes(1), &LIVE, &PAPER);
        screen.choose(Side::Buy, Kind::Limit);
        screen.press(EXIT.child(exit));
        takes(0).give(&mut screen.ticket);
        screen.look();
        assert!(has(&screen), "the user can take it off");
        screen.press(EXIT.child(0));
        assert!(!has(&screen));
    }
}
