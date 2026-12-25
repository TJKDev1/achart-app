//! Orders that nobody has heard of yet, while the user goes on: in another market, or beside them.

use achart_sdk::Panel as _;
use achart_sdk::core::{Node as _, Timestamp};
use achart_sdk::draw::input::{
    Button, Input, Key, KeyState, Modifiers, NamedKey, PointerAction, TextEvent,
};
use achart_sdk::host::order::{OrderName as HostName, OrderNews};
use achart_sdk::panel::Event;

use achart_plugin_account_view::books::Books;

use super::made::{Account, FILLS, LIVE, ORDERS, data, time};
use super::press::the_buy;
use super::screen::{PAPER, REAL, Screen, account, key, line, pointer, take};
use super::{holding, paper};
use crate::account::Press;
use crate::order::{Asked, News, OrderName, Sending};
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
        screen.hear(News::Sent(name()));
        if answer {
            screen.hear(News::Answered(name()));
        }
        let lines = listing("7|0.05|95400|");
        switch(&mut screen, &PAPER.map(str::to_owned), &lines);
        assert_eq!(screen.shows("Sending\u{2026}"), !answer);
        assert_eq!(screen.shows(NOTE), answer);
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
fn an_order_let_go_doesnt_come_back_with_its_market() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    screen.hear(News::Sent(name()));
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
    screen.tell_account(&PAPER);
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
    screen.ticket.host.ask = |_| Asked::Denied;
    for _ in 0..2 {
        screen.press(SEND);
        assert_eq!(screen.sent(), None);
    }
    screen.key(NamedKey::Enter);
    assert_eq!(screen.ticket.sending, Sending::Nothing);
    let after = screen.shown();
    assert_eq!(after.last(), before.last());
    assert_eq!(after.len(), before.len(), "no note: {after:?}");
    screen.ticket.host.ask = |order| {
        assert_eq!(order, &the_buy());
        take(order)
    };
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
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

#[test]
fn every_call_has_a_number_of_its_own() {
    let send = |screen: &mut Screen| {
        screen.choose(Side::Buy, Kind::Limit);
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.05");
        screen.press(SEND);
        assert!(screen.sent().is_some());
        screen.ticket.call
    };
    let mut screen = Screen::of(&paper(), &LIVE, &REAL);
    let live = send(&mut screen);
    screen.switch(&PAPER, &LIVE);
    let on_paper = send(&mut screen);
    screen.switch(&REAL, &LIVE);
    screen.hear(News::NotSent("late".to_owned()));
    let again = send(&mut screen);
    assert!(live < on_paper && on_paper < again);
    let refused = News::NotSent("late".to_owned());
    screen.ticket.hear(on_paper, refused.clone());
    assert!(screen.sent().is_some(), "that was the order on paper");
    screen.ticket.hear(again, refused.clone());
    assert_eq!(screen.sent(), None);
}

/// What the app says of paper once another order may start beside the one with this `id`.
fn beside(id: i64) -> Vec<String> {
    let line = format!("new-order|{}|{id}", name().0);
    let paper = PAPER.iter().map(|&line| line.to_owned());
    paper.chain([line]).collect()
}

/// What it says of the market while it lists these orders.
fn listing_all(rests: &[&str]) -> Vec<String> {
    let mut lines = LIVE.map(str::to_owned).to_vec();
    lines.extend(
        rests
            .iter()
            .map(|rest| format!("unknown|{}|{rest}", name().0)),
    );
    lines
}

#[test]
fn new_order_lets_go_of_the_one_it_names_and_of_no_other() {
    let mut screen = Screen::on_paper();
    let lines = listing_all(&["8|-0.2|98000|", "9|0.05|95400|"]);
    let more = |order: &str| format!("{order} BTC \u{b7} nothing sent again");
    switch(&mut screen, &beside(8), &lines);
    assert!(screen.shows(NOTE) && screen.shows(&more("Sell 0.2000")));
    screen.press(NEW_ORDER);
    assert!(screen.shows(NOTE) && screen.shows(&more("Buy 0.0500")));
    assert!(!screen.shows("New order"), "the app named the first");
    switch(&mut screen, &beside(9), &lines);
    screen.press(NEW_ORDER);
    assert!(!screen.shows(NOTE));

    // One of its own that is on its way stays, and so does one that nobody knows.
    for news in [None, Some(News::Unknown(name()))] {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        if let Some(news) = news.clone() {
            screen.hear(news);
        }
        let own = screen.ticket.sending.clone();
        switch(&mut screen, &beside(8), &listing("8|-0.2|98000|"));
        assert!(screen.shows(NOTE) && screen.shows(&more("Sell 0.2000")));
        screen.press(NEW_ORDER);
        assert_eq!(screen.ticket.sending, own);
        assert_eq!(screen.text(Field::Amount), "0.0500");
        assert!(!screen.shows("New order"));
        assert_eq!(screen.shows("Sending\u{2026}"), news.is_none());
        let own_note = screen.shows("Checking \u{b7} nothing sent again");
        assert_eq!(own_note, news.is_some());
        screen.key(NamedKey::Enter);
        assert_eq!(screen.ticket.sending, own);
    }
}

/// The design's buy after the broker refused it.
fn refused() -> Screen {
    let mut screen = unknown();
    let mut account = paper();
    account.hand_fills = data(FILLS, &["9/13:03 9/13:03 7 0 0 0.05 - 95400 - no-cash -"]);
    account.give(&mut screen.ticket);
    screen.look();
    assert!(screen.shows("Paper refused"));
    screen
}

#[test]
fn a_word_on_an_order_that_is_over_opens_nothing() {
    // The app says it of the refused one still, while nobody knows about another.
    let mut screen = refused();
    switch(&mut screen, &may_start(), &listing("8|-0.2|98000|"));
    assert!(screen.shows(NOTE));
    let other = "Sell 0.2000 BTC \u{b7} nothing sent again";
    assert!(screen.shows(other), "{:?}", screen.shown());
    assert!(!screen.shows("New order"), "it would do nothing");
}

#[test]
fn new_order_empties_the_form_of_one_that_is_over() {
    let mut screen = refused();
    switch(&mut screen, &beside(8), &listing("8|-0.2|98000|"));
    screen.press(NEW_ORDER);
    assert!(!screen.shows(NOTE) && !screen.shows("Paper refused"));
    assert_eq!(screen.text(Field::Amount), "");
    assert_eq!(screen.ticket.sending, Sending::Nothing);
}

#[test]
fn an_order_is_let_go_in_its_own_account_and_market() {
    let lines = listing("7|0.05|95400|");
    let ether = |screen: &mut Screen| {
        let mut lines = lines.clone();
        lines[0] = ETHER[0].to_owned();
        switch(screen, &PAPER.map(str::to_owned), &lines);
    };
    let live = |screen: &mut Screen| switch(screen, &REAL.map(str::to_owned), &lines);
    for news in [News::Sent(name()), News::Unknown(name())] {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        let call = screen.ticket.call;
        screen.hear(news);
        switch(&mut screen, &may_start(), &lines);
        screen.press(NEW_ORDER);
        assert!(!screen.shows(NOTE));
        ether(&mut screen);
        assert!(screen.shows(NOTE), "another market's of the same name");
        screen.ticket.hear(call, News::Unknown(name()));
        screen.look();
        assert!(screen.shows(NOTE));
        live(&mut screen);
        assert!(screen.shows(NOTE), "another account's");
        switch(&mut screen, &PAPER.map(str::to_owned), &lines);
        assert!(!screen.shows(NOTE));
    }
}

/// Another account in the same market, whose rows the app connects in the step at this time.
fn connect_other(screen: &mut Screen, since: Timestamp) {
    screen.since = since.0;
    screen.switch(&["account|other", "paper"], &LIVE);
}

#[test]
fn after_a_switch_the_form_is_shut_until_the_accounts_own_rows_come() {
    let at = |later: i64| Timestamp(time("9/13:03").0 + later);
    let is_shut = |screen: &Screen| {
        let is_shut = screen.shows("Loading");
        assert_eq!(
            screen.shows("Free \u{2013}"),
            is_shut,
            "{:?}",
            screen.shown()
        );
        let parts = &screen.ticket.seen.parts.all;
        assert_eq!(parts.iter().all(|part| part.key != SEND), is_shut);
        is_shut
    };
    let mut screen = Screen::with_buy();
    assert!(!is_shut(&screen));
    connect_other(&mut screen, at(500));
    assert!(is_shut(&screen));
    // More from the account before it.
    paper().give_at(at(501), &mut screen.ticket, false);
    screen.look();
    assert!(is_shut(&screen));
    paper().give_at(at(502), &mut screen.ticket, true);
    screen.look();
    assert!(!is_shut(&screen));

    // The rows first.
    let mut screen = Screen::with_buy();
    paper().give_at(at(500), &mut screen.ticket, true);
    connect_other(&mut screen, at(500));
    assert!(!is_shut(&screen));
    // A new connection of the same account shuts it too, and keeps what was typed.
    screen.choose(Side::Buy, Kind::Limit);
    screen.fill(Field::Amount, "0.05");
    let point = screen.middle(SEND);
    connect_other(&mut screen, at(501));
    assert!(is_shut(&screen));
    for action in [
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        screen.pointer(action, point);
    }
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    paper().give_at(at(501), &mut screen.ticket, true);
    screen.look();
    assert!(!is_shut(&screen));
    assert_eq!(screen.text(Field::Amount), "0.05");
}

#[test]
fn nothing_can_be_sent_before_the_broker_has_said_what_is_checked() {
    for index in 0..6 {
        let mut screen = Screen::with_buy();
        let button = screen.middle(SEND);
        paper().without(index).give(&mut screen.ticket);
        screen.look();
        let is_needed = [0, 1, 4].contains(&index);
        assert_eq!(screen.shows("Loading"), is_needed, "{index}");
        assert_eq!(screen.shows("Free \u{2013}"), is_needed, "{index}");
        screen.click(button);
        screen.key(NamedKey::Enter);
        assert_eq!(screen.sent().is_some(), !is_needed, "{index}");
    }
}

#[test]
fn a_ticket_that_is_moved_keeps_nothing_of_the_account_before() {
    let filled = |account: &Account| {
        let mut screen = Screen::of(account, &LIVE, &PAPER);
        screen.choose(Side::Buy, Kind::Limit);
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.05");
        screen
    };
    let other = holding("0.5 90000 0.5 7000 6000");
    let mut screen = filled(&paper());
    let button = screen.middle(SEND);
    Account::unsaid().give(&mut screen.ticket);
    screen.look();
    let mut from_other = filled(&other);
    Account::unsaid().give(&mut from_other.ticket);
    from_other.look();
    assert_eq!(screen.shown(), from_other.shown());
    assert_eq!(*screen.ticket.books(), Books::default());
    // The other account's, one after the other.
    for index in [5, 4, 2, 0, 3, 1] {
        assert!(screen.shows("Loading") && screen.shows("Free \u{2013}"));
        screen.click(button);
        screen.key(NamedKey::Enter);
        assert_eq!(screen.sent(), None, "{index}");
        other.give_only(index, &mut screen.ticket);
        screen.look();
    }
    assert!(screen.shows("Free $6,000.00"), "{:?}", screen.shown());
    assert_eq!(screen.shown(), filled(&other).shown());
    screen.press(SEND);
    assert!(screen.sent().is_some());
}

#[test]
fn none_of_the_inputs_is_needed_to_start() {
    let ticket = Screen::on_paper().ticket;
    let ports = 0..ticket.inputs().len();
    assert_eq!(
        ports.filter(|&port| ticket.input_is_optional(port)).count(),
        6
    );
}

#[test]
fn rows_that_come_before_their_names_say_nothing_of_the_account_on_show() {
    let mut screen = unknown();
    // The other account has an order of the same name.
    let mut other = paper();
    other.orders = data(ORDERS, &["9/13:03 7 0.05 0 95400 - - -"]);
    let since = Timestamp(time("9/13:03").0);
    other.give_at(since, &mut screen.ticket, true);
    connect_other(&mut screen, since);
    assert!(!screen.shows(NOTE));
    // Nobody knows more of the first one.
    let since = Timestamp(since.0 + 1);
    paper().give_at(since, &mut screen.ticket, true);
    screen.since = since.0;
    screen.switch(&PAPER, &LIVE);
    assert!(screen.shows(NOTE));
    assert_eq!(screen.ticket.sending, Sending::Unknown(name()));
}

#[test]
fn nothing_goes_after_data_that_cant_be_read() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.pointer(PointerAction::Pressed(Button::Primary), point);
    let damaged = account(&["account|other"]);
    assert!(screen.ticket.app_data(&damaged).is_err());
    screen.pointer(PointerAction::Released(Button::Primary), point);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    assert!(!screen.shows("Paper buy 0.0500 BTC"));
    // It could be about another account, whose money this isn't.
    assert!(screen.shows("Account unreadable"));
    assert_eq!(screen.shown()[0], "Order | Free \u{2013}");
    screen.switch(&PAPER, &LIVE);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    assert!(screen.shows("Paper buy 0.0500 BTC"));
}

#[test]
fn a_number_waits_for_its_market_to_be_written_out() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "95400");
    let later = Timestamp(time("9/13:03").0);
    screen.since = later.0;
    screen.switch(&PAPER, &LIVE);
    screen.blindly(&Event::Text(TextEvent::FocusLost));
    assert_eq!(screen.text(Field::Price), "95400");
    paper().give_at(later, &mut screen.ticket, true);
    screen.look();
    screen.press(SEND);
    assert_eq!(screen.text(Field::Price), "95,400.0");
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn an_order_the_app_never_listed_is_let_go_and_still_counts() {
    let not_yet = [
        News::Sent(name()),
        News::Answered(name()),
        News::Unknown(name()),
    ];
    for news in not_yet {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        screen.hear(news.clone());
        // Only the word that another may start, and no line on the order.
        switch(&mut screen, &may_start(), &LIVE.map(str::to_owned));
        assert!(screen.shows(NOTE) && screen.shows("New order"), "{news:?}");
        screen.press(NEW_ORDER);
        let free = "Free $26,751.13";
        assert!(screen.shows(free), "{news:?}: {:?}", screen.shown());
        // The app's data comes again, and the user goes away and comes back.
        switch(&mut screen, &may_start(), &LIVE.map(str::to_owned));
        assert!(screen.shows(free) && !screen.shows(NOTE));
        screen.switch(&PAPER, &ETHER);
        assert!(screen.shows("Free $31,540.21"), "of another market");
        screen.switch(&PAPER, &LIVE);
        assert!(screen.shows(free));
        // Listed after all, it counts once.
        switch(&mut screen, &may_start(), &listing("7|0.05|95400|"));
        assert!(screen.shows(free) && !screen.shows(NOTE));
        // And no more once the app takes it off the list.
        screen.switch(&PAPER, &LIVE);
        assert!(screen.shows("Free $31,540.21"));
    }
}

#[test]
fn a_sale_that_is_let_go_keeps_its_coins() {
    let mut screen = Screen::on_paper();
    screen.choose(Side::Sell, Kind::Market);
    assert!(screen.shows("Max 0.2500 BTC"));
    screen.fill(Field::Amount, "0.0500");
    screen.press(SEND);
    screen.hear(News::Sent(name()));
    switch(&mut screen, &may_start(), &LIVE.map(str::to_owned));
    screen.press(NEW_ORDER);
    screen.choose(Side::Sell, Kind::Market);
    assert!(screen.shows("Max 0.2000 BTC"), "{:?}", screen.shown());
}

#[test]
fn a_host_that_takes_no_orders_says_not_sent() {
    let mut screen = Screen::with_buy();
    screen.ticket.host.ask = |_| Asked::Refused;
    screen.press(SEND);
    assert_eq!(screen.sent(), None);
    assert!(screen.shows("Not sent"));
    // Nothing is on its way, so the next press may try again.
    screen.ticket.host.ask = take;
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

/// Whether the button takes a press.
fn is_live(screen: &Screen) -> bool {
    screen.ticket.now().gate.press == Press::Open
}

#[test]
fn without_a_broker_the_button_is_shut_and_the_form_stays() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0.0500");
    assert!(is_live(&screen));
    screen.ticket.host.can_order = || false;
    screen.look();
    assert!(!is_live(&screen));
    let before = screen.shown();
    screen.press(SEND);
    screen.key(NamedKey::Enter);
    assert_eq!(screen.sent(), None);
    assert_eq!(screen.shown(), before, "it says nothing");
    screen.fill(Field::Amount, "0.06");
    assert_eq!(screen.text(Field::Amount), "0.06");
    screen.ticket.host.can_order = || true;
    screen.look();
    screen.press(SEND);
    assert_eq!(screen.sent().map(|order| order.size), Some(0.06));
}

#[test]
fn a_press_that_was_down_without_a_broker_sends_nothing() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    screen.pointer(PointerAction::Pressed(Button::Primary), point);
    screen.ticket.host.can_order = || false;
    screen.look();
    screen.ticket.host.can_order = || true;
    screen.look();
    screen.pointer(PointerAction::Released(Button::Primary), point);
    assert_eq!(screen.sent(), None, "the user may have had another in view");
    screen.press(SEND);
    assert_eq!(screen.sent(), Some(the_buy()));
}

#[test]
fn an_order_without_a_name_keeps_the_form_shut_until_the_app_names_it() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    screen.hear(News::Lost);
    assert!(screen.shows(NOTE) && !screen.shows("Not sent"));
    screen.key(NamedKey::Enter);
    assert_eq!(screen.ticket.sending, Sending::Lost, "nothing goes again");
    // Orders of another side, size or price are others. The user may let them go, and this one stays.
    let others = [
        "7|-0.05|95400|",
        "7|0.0501|95400|",
        "7|0.05|95400.1|",
        "7|0.05||95400",
        "7|0.05||",
        "7|0.05|95400|95400",
    ];
    for other in others {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        screen.hear(News::Lost);
        switch(&mut screen, &may_start(), &listing(other));
        assert_eq!(screen.ticket.sending, Sending::Lost, "{other}");
        assert!(screen.shows("New order"));
        screen.press(NEW_ORDER);
        assert_eq!(screen.ticket.sending, Sending::Lost, "{other}");
        assert!(screen.shows(NOTE) && !screen.shows("New order"));
        assert_eq!(screen.text(Field::Amount), "0.0500");
    }
    let lines = listing("7|0.05|95400|");
    switch(&mut screen, &PAPER.map(str::to_owned), &lines);
    assert_eq!(screen.ticket.sending, Sending::Unknown(name()));
    switch(&mut screen, &may_start(), &lines);
    screen.press(NEW_ORDER);
    assert_eq!(screen.ticket.sending, Sending::Nothing);
    assert_eq!(screen.text(Field::Amount), "");
    // It counts once, as the app has it.
    assert!(screen.shows("Free $26,751.13"));
}

/// The name of an order as the engine gives it.
fn named((time, id): OrderName) -> HostName {
    HostName {
        strategy: false,
        time: Timestamp(time),
        id,
    }
}

#[test]
fn each_update_reads_all_the_news_of_every_order() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let line = line(0);
    line.say(OrderNews::Sent(named(name())));
    line.say(OrderNews::NotSent("late".to_owned()));
    paper().give(&mut screen.ticket);
    screen.look();
    assert!(screen.shows("Not sent") && screen.shows("Too late"));
    assert!(!line.is_held(), "both are read");
}

#[test]
fn an_order_is_heard_of_until_the_last_news() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let line = line(0);
    let news = [
        OrderNews::Sent(named(name())),
        OrderNews::Unknown(named(name())),
    ];
    for news in news {
        line.say(news);
        paper().give(&mut screen.ticket);
        assert!(line.is_held(), "more may come");
    }
    line.say(OrderNews::Answered(named(name())));
    paper().give(&mut screen.ticket);
    assert!(!line.is_held());
}

#[test]
fn news_that_fail_are_the_last() {
    let mut screen = Screen::with_buy();
    screen.press(SEND);
    let line = line(0);
    line.say(OrderNews::Asking);
    paper().give(&mut screen.ticket);
    assert!(line.is_held() && screen.ticket.sending == Sending::Waiting(None));
    line.fail();
    paper().give(&mut screen.ticket);
    assert!(!line.is_held());
    assert_eq!(screen.ticket.sending, Sending::Lost);
}

#[test]
fn the_news_of_two_markets_change_their_own_order() {
    // Whichever of the two is on show, and whichever hears first.
    for (is_first_on_show, told) in [(true, 0), (true, 1), (false, 0), (false, 1)] {
        let mut screen = Screen::with_buy();
        screen.press(SEND);
        screen.switch(&PAPER, &ETHER);
        screen.choose(Side::Buy, Kind::Limit);
        screen.fill(Field::Price, "3400");
        screen.fill(Field::Amount, "1");
        screen.press(SEND);
        if is_first_on_show {
            screen.switch(&PAPER, &LIVE);
        }
        line(told).say(OrderNews::NotSent("late".to_owned()));
        paper().give(&mut screen.ticket);
        for (at, lines) in [(0, &LIVE), (1, &ETHER)] {
            screen.switch(&PAPER, lines);
            let is_told = at == told;
            assert_eq!(screen.shows("Not sent"), is_told, "{at} of {told}");
            assert_eq!(screen.shows("Sending\u{2026}"), !is_told, "{at} of {told}");
        }
    }
}
