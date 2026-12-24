//! Orders that nobody has heard of yet, while the user goes on: in another market, or beside them.

use achart_sdk::Panel as _;
use achart_sdk::draw::input::{Button, Input, Key, KeyState, Modifiers, NamedKey, PointerAction};
use achart_sdk::panel::Event;

use super::made::{LIVE, ORDERS, data, time};
use super::paper;
use super::press::the_buy;
use super::screen::{PAPER, REAL, Screen, account, key, pointer};
use crate::order::{Asked, Host, News, OrderName, Sending};
use crate::ticket::{NEW_ORDER, SEND};
use crate::{Field, Kind, Side};

const ETHER: [&str; 2] = ["symbol|ETH/USD|ETH|USD", "connected"];
const NOTE: &str = "Outcome unknown";

/// The name of the design's buy.
fn name() -> OrderName {
    (time("9/13:03").0, 7)
}

/// The design's buy after a press, which nobody has heard of.
fn unknown() -> Screen {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    screen.hear(News::Unknown(name()));
    assert!(screen.shows(NOTE));
    screen
}

/// What the app says of paper once another order may start beside that one.
fn may_start() -> Vec<String> {
    let (time, id) = name();
    let line = format!("new-order|{time}|{id}");
    PAPER
        .iter()
        .map(|&line| line.to_owned())
        .chain([line])
        .collect()
}

/// What it says of the market while it lists the order `rest`: its id, size and prices.
fn listing(rest: &str) -> Vec<String> {
    let line = format!("unknown|{}|{rest}", name().0);
    LIVE.iter()
        .map(|&line| line.to_owned())
        .chain([line])
        .collect()
}

fn switch(screen: &mut Screen, app: &[String], lines: &[String]) {
    let strs = |lines: &[String]| lines.join("\n");
    let (app, lines) = (strs(app), strs(lines));
    let app: Vec<&str> = app.lines().collect();
    let lines: Vec<&str> = lines.lines().collect();
    screen.switch(&app, &lines);
}

#[test]
fn an_unknown_order_keeps_its_own_form_shut_wherever_the_user_was() {
    let elsewhere: [(&[&str], &[&str]); 3] = [
        (&PAPER, &ETHER),
        (&["account|other", "paper"], &LIVE),
        (&["account|paper", "live"], &LIVE),
    ];
    for (app, lines) in elsewhere {
        let mut screen = unknown();
        screen.switch(app, lines);
        assert!(!screen.shows(NOTE), "{app:?} {lines:?}");
        assert_eq!(screen.ticket.sending, Sending::Nothing);
        assert_eq!(screen.text(Field::Amount), "");
        screen.switch(&PAPER, &LIVE);
        assert!(screen.shows(NOTE), "{app:?} {lines:?}");
        assert_eq!(screen.ticket.sending, Sending::Unknown(name()));
        assert_eq!(screen.text(Field::Amount), "0.0500", "it is that order");
        screen.key(NamedKey::Enter);
        assert_eq!(screen.sent(), None);
    }
    // It turned up meanwhile.
    let mut screen = unknown();
    screen.switch(&PAPER, &ETHER);
    let mut account = paper();
    account.orders = data(ORDERS, &["9/13:03 7 0.05 0 95400 - - -"]);
    account.give(&mut screen.ticket);
    screen.switch(&PAPER, &LIVE);
    assert!(!screen.shows(NOTE));
    assert_eq!(screen.text(Field::Amount), "", "it isn't sent again");
}

#[test]
fn news_change_the_order_they_are_about() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let first = screen.ticket.call;
    screen.switch(&PAPER, &ETHER);
    screen.choose(Side::Buy, Kind::Limit);
    screen.fill(Field::Price, "3400");
    screen.fill(Field::Amount, "1");
    screen.press(SEND);
    let second = screen.ticket.call;
    assert_ne!(first, second);
    let waits = screen.ticket.sending.clone();
    screen.ticket.hear(first, News::NotSent("late".to_owned()));
    screen.look();
    assert_eq!(screen.ticket.sending, waits);
    assert!(!screen.shows("Not sent"));
    // It is there where it belongs.
    screen.switch(&PAPER, &LIVE);
    assert!(screen.shows("Not sent") && screen.shows("Too late"));
    screen.ticket.hear(second, News::Unknown((5, 8)));
    assert_eq!(
        screen.ticket.sending,
        Sending::NotSent("late".to_owned()),
        "the other's news"
    );
    screen.switch(&PAPER, &ETHER);
    assert_eq!(screen.ticket.sending, Sending::Unknown((5, 8)));
    // One the ticket is done with says nothing any more, nor does one it never made.
    let mut screen = Screen::on_paper();
    for call in [0, 1] {
        screen.ticket.hear(call, News::Unknown(name()));
        assert_eq!(screen.ticket.sending, Sending::Nothing);
    }
}

#[test]
fn an_order_the_app_lists_as_unknown_keeps_the_form_shut() {
    // As after a restart: the ticket knows nothing of it.
    let is_shut = |lines: &[String]| {
        let mut screen = Screen::with_buy();
        switch(&mut screen, &PAPER.map(str::to_owned), lines);
        assert_eq!(screen.text(Field::Amount), "0.05", "what was typed stays");
        screen.shows(NOTE)
    };
    assert!(!is_shut(&LIVE.map(str::to_owned)));
    assert!(is_shut(&listing("9|0.05|95400|")));
    assert!(is_shut(&listing("9|-0.05|98000|")));
    // A strategy goes on by itself, and the user doesn't order twice for it.
    assert!(!is_shut(&listing("9|0.05|95400||strategy")));
    // Of one the broker lists only a cancel or a change has no answer.
    let mut screen = Screen::with_buy();
    let mut account = paper();
    account.orders = data(ORDERS, &["9/13:03 9 0.05 0 95400 - - -"]);
    account.give(&mut screen.ticket);
    let lines = listing("9|0.05|95400|");
    switch(&mut screen, &PAPER.map(str::to_owned), &lines);
    assert!(!screen.shows(NOTE));
}

#[test]
fn another_order_starts_beside_one_nobody_knows() {
    let ways: [fn(&mut Screen); 2] = [
        |screen| screen.press(NEW_ORDER),
        |screen| {
            screen.key(NamedKey::Tab);
            screen.key(NamedKey::Enter);
        },
    ];
    for press in ways {
        let mut screen = unknown();
        assert!(!screen.shows("New order"));
        let lines = listing("7|0.05|95400|");
        switch(&mut screen, &PAPER.map(str::to_owned), &lines);
        assert!(!screen.shows("New order"), "the app hasn't said so");
        switch(&mut screen, &may_start(), &lines);
        assert!(screen.shows("New order") && screen.shows(NOTE));
        // It doesn't count against itself.
        assert!(screen.shows("Free $31,540.21"));
        assert_eq!(screen.text(Field::Amount), "0.0500", "it stays on show");

        press(&mut screen);
        assert_eq!(screen.ticket.sending, Sending::Nothing);
        assert_eq!(screen.text(Field::Amount), "");
        assert!(!screen.shows("New order") && !screen.shows(NOTE));
        assert!(
            screen.shows("Free $26,751.13"),
            "as if the first had filled"
        );
        // The next one goes as any other, and the app's word about the first isn't about it.
        screen.choose(Side::Buy, Kind::Limit);
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.04");
        screen.press(SEND);
        assert_eq!(screen.sent().map(|order| order.size), Some(0.04));
        assert!(screen.shows("Sending\u{2026}") && !screen.shows("New order"));
        screen.hear(News::Unknown((5, 8)));
        assert!(screen.shows(NOTE) && !screen.shows("New order"));
    }
}

#[test]
fn sending_ends_with_the_apps_word_if_no_news_come() {
    // The broker answered and gives no row of it, or it never answered.
    for answer in [true, false] {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        let call = screen.ticket.call;
        if answer {
            screen.hear(News::Answered(name()));
        }
        let lines = listing("7|0.05|95400|");
        switch(&mut screen, &PAPER.map(str::to_owned), &lines);
        assert!(screen.shows("Sending\u{2026}") && !screen.shows(NOTE));
        switch(&mut screen, &may_start(), &lines);
        assert!(screen.shows(NOTE) && screen.shows("New order"));
        assert!(screen.shows("Free $31,540.21"), "it is the one on show");
        screen.press(NEW_ORDER);
        assert!(!screen.shows(NOTE));
        // The old call goes on, and what it says doesn't shut the new form.
        screen.ticket.hear(call, News::Unknown(name()));
        switch(&mut screen, &PAPER.map(str::to_owned), &lines);
        assert!(!screen.shows(NOTE));
        assert_eq!(screen.ticket.sending, Sending::Nothing);
    }
}

#[test]
fn the_name_of_an_order_let_go_comes_with_its_news() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let call = screen.ticket.call;
    // The app lists another of the same numbers, beside which the user starts one.
    switch(&mut screen, &may_start(), &listing("7|0.05|95400|"));
    screen.press(NEW_ORDER);
    let other = listing("8|0.05|95400|");
    let plain = PAPER.map(str::to_owned);
    switch(&mut screen, &plain, &other);
    assert!(screen.shows(NOTE), "nobody said that this is the one");
    screen.ticket.hear(call, News::Sent);
    screen.ticket.hear(call, News::Unknown((name().0, 8)));
    screen.look();
    assert!(!screen.shows(NOTE));
    // Nor does it come back with its market.
    screen.switch(&PAPER, &ETHER);
    switch(&mut screen, &plain, &other);
    assert_eq!(screen.ticket.sending, Sending::Nothing);
    assert!(!screen.shows(NOTE));
}

#[test]
fn an_order_let_go_doesnt_come_back_with_its_market() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    switch(&mut screen, &may_start(), &listing("7|0.05|95400|"));
    screen.press(NEW_ORDER);
    screen.switch(&PAPER, &ETHER);
    screen.switch(&PAPER, &LIVE);
    assert_eq!(screen.ticket.sending, Sending::Nothing);
    assert_eq!(screen.text(Field::Amount), "");
}

#[test]
fn a_late_press_on_new_order_changes_nothing() {
    let mut screen = unknown();
    switch(&mut screen, &may_start(), &LIVE.map(str::to_owned));
    let point = screen.middle(NEW_ORDER);
    // The app takes it back before the ticket is drawn again.
    screen.ticket.app_data(&account(&PAPER)).unwrap();
    for action in [
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        screen.blindly(&Event::Input(pointer(action, point)));
    }
    assert_eq!(screen.ticket.sending, Sending::Unknown(name()));
    assert_eq!(screen.text(Field::Amount), "0.0500");
}

#[test]
fn a_press_the_host_didnt_see_leaves_the_form_as_it_was() {
    let mut screen = Screen::with_buy();
    let before = screen.shown();
    screen.ticket.host = Host(|_| Asked::NoPress);
    for _ in 0..2 {
        screen.press(SEND);
        assert_eq!(screen.sent(), None);
    }
    screen.key(NamedKey::Enter);
    assert_eq!(screen.ticket.sending, Sending::Nothing);
    let after = screen.shown();
    assert_eq!(after.last(), before.last());
    assert_eq!(after.len(), before.len(), "no note: {after:?}");
    screen.ticket.host = Host(|order| {
        assert_eq!(order, &the_buy());
        Asked::Taken
    });
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(&the_buy()));
}

#[test]
fn undo_doesnt_bring_back_the_size_of_another_account() {
    let undo = |screen: &mut Screen| {
        let control = Modifiers {
            control: true,
            ..Modifiers::NONE
        };
        let mut event = key(NamedKey::Enter, KeyState::Pressed, control);
        if let Input::Key(event) = &mut event {
            event.key = Key::Character("z".into());
            event.unmodified = Key::Character("z".into());
        }
        screen.input(event);
    };
    let mut screen = Screen::with_buy();
    undo(&mut screen);
    assert_ne!(screen.text(Field::Amount), "0.05", "undo works");
    for (app, lines) in [(&REAL, &LIVE), (&PAPER, &ETHER)] {
        let mut screen = Screen::with_buy();
        screen.switch(app, lines);
        assert_eq!(screen.text(Field::Amount), "");
        undo(&mut screen);
        assert_eq!(screen.text(Field::Amount), "");
        // The keyboard stays where it was.
        screen.write("3");
        assert_eq!(screen.text(Field::Amount), "3");
    }
}
