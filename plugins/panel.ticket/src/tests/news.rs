//! What became of an order, as the host and the broker's rows say.

use super::made::{Account, FILLS, ORDERS, data, time};
use super::{paper, read};
use crate::order::{Answer, Asked, News, Order, Sending};
use achart_sdk::core::Timestamp;
use achart_sdk::host::order::{NewOrder, OrderName, OrderNews};
use achart_sdk::host::{ErrorKind, HostError};

fn on_its_way() -> Sending {
    Sending::Waiting(None)
}

/// The account with these rows and no other orders.
fn rows(orders: &[&str], fills: &[&str]) -> Account {
    let mut account = paper();
    account.orders = data(ORDERS, orders);
    account.hand_fills = data(FILLS, fills);
    account
}

#[test]
fn the_hosts_news_say_where_the_order_is() {
    let name = (time("9/13:03").0, 7);
    let heard = |news: News| {
        let mut sending = on_its_way();
        sending.hear(news);
        sending
    };
    assert_eq!(heard(News::Sent(name)), Sending::Waiting(Some(name)));
    assert_eq!(heard(News::Answered(name)), Sending::Unknown(name));
    assert_eq!(heard(News::Unknown(name)), Sending::Unknown(name));
    let not_sent = |word: &str| heard(News::NotSent(word.to_owned()));
    assert_eq!(not_sent("late"), Sending::NotSent("late".to_owned()));
    // The user took it back themselves, or let the question go.
    assert_eq!(not_sent("withdrawn"), Sending::Nothing);
    assert_eq!(not_sent("kept"), Sending::Nothing);
    assert_eq!(not_sent("not-answered"), Sending::Nothing);
}

#[test]
fn an_order_that_never_went_out_says_why() {
    let words = [
        ("not-connected", "No connection"),
        ("not-ready", "Broker not ready"),
        ("invalid", "Not valid"),
        ("no-such-order", "Order gone"),
        ("strategy", "A strategy's order"),
        ("nothing-held", "Nothing to sell"),
        ("unsure", "Outcome unknown"),
        ("too-many", "Too many orders"),
        ("late", "Too late"),
        ("broker-changed", "Broker changed"),
        ("a-new-one", ""),
    ];
    let books = read(&paper());
    for (word, why) in words {
        let answer = Sending::NotSent(word.to_owned()).answer(&books);
        assert_eq!(answer, Some(Answer::NotSent(why.to_owned())), "{word}");
    }
    assert_eq!(Sending::Nothing.answer(&books), None);
    assert_eq!(on_its_way().answer(&books), Some(Answer::Sending));
}

#[test]
fn the_brokers_rows_say_what_became_of_it() {
    let name = (time("9/13:03").0, 7);
    let of = |orders: &[&str], fills: &[&str]| {
        let books = read(&rows(orders, fills));
        Sending::Unknown(name).answer(&books)
    };
    // Also after the broker's answer, whose row is there before it.
    let unknown = Some(Answer::Unknown);
    let placed = Some(Answer::Placed);
    assert_eq!(of(&[], &[]), unknown);
    assert_eq!(of(&["9/13:03 7 0.05 0 95400 - - -"], &[]), placed);
    // An order of another time or id is another one.
    let others = [
        "9/13:02 7 0.05 0 95400 - - -",
        "9/13:03 8 0.05 0 95400 - - -",
    ];
    assert_eq!(of(&others, &[]), unknown);
    let row = |rest: &str| format!("9/13:03 9/13:03 7 {rest}");
    let one = |rest: &str| of(&[], &[&row(rest)]);
    assert_eq!(one("0.05 0 0.05 95400 - - - -"), placed);
    assert_eq!(one("0.02 0.03 0.05 95400 - - - -"), placed);
    let refused = |why: &str| Some(Answer::Refused(why.to_owned()));
    assert_eq!(one("0 0 0.05 - - - no-cash -"), refused("Too little cash"));
    // The exchange's own words say more than ours.
    let own = one("0 0 0.05 - - - exchange Funds_low");
    assert_eq!(own, refused("Funds low"));
    let ended = Some(Answer::Ended("Cancelled".to_owned()));
    assert_eq!(one("0 0 0.05 - - - cancelled -"), ended);
    // The rows of another order say nothing of it.
    let other = "9/13:03 9/13:03 8 0 0 0.05 - - - no-cash -";
    assert_eq!(of(&[], &[other]), unknown);
}

#[test]
fn a_strategys_row_is_never_the_users_order() {
    let name = (time("9/13:03").0, 7);
    let mut account = rows(&[], &[]);
    account.fills = data(FILLS, &["9/13:03 9/13:03 7 0.05 0 0.05 95400 - - - -"]);
    account.orders = data(
        "time id remaining filled limit stop closes of strategy",
        &["9/13:03 7 0.05 0 95400 - - - yes"],
    );
    let answer = Sending::Unknown(name).answer(&read(&account));
    assert_eq!(answer, Some(Answer::Unknown));
}

/// A broker can keep the row of a refusal that it took back.
#[test]
fn an_order_that_rests_is_placed_whatever_an_older_row_says() {
    let name = (time("9/13:03").0, 7);
    let rests = "9/13:03 7 0.05 0 95400 - - -";
    for rest in [
        "0 0 0.05 - - - no-cash -",
        "0 0 0.05 - - - cancelled -",
        "- - 0.05 - - - - -",
    ] {
        let row = format!("9/13:03 9/13:03 7 {rest}");
        let both = read(&rows(&[rests], &[&row]));
        let gone = read(&rows(&[], &[&row]));
        let unknown = Sending::Unknown(name);
        assert_eq!(unknown.answer(&both), Some(Answer::Placed), "{rest}");
        assert_eq!(unknown.told(&both), None, "nothing to keep");
        assert_ne!(unknown.answer(&gone), Some(Answer::Placed), "{rest}");
        // Also once the ticket keeps what the row said.
        if let Some(told) = unknown.told(&gone) {
            assert_eq!(told.answer(&both), Some(Answer::Placed), "{rest}");
        }
    }
}

/// A broker doesn't save the refusals it makes itself, so the row is gone once it starts over.
#[test]
fn what_a_row_said_of_an_order_that_isnt_placed_stays() {
    let name = (time("9/13:03").0, 7);
    let row = |rest: &str| rows(&[], &[&format!("9/13:03 9/13:03 7 {rest}")]);
    let none = read(&rows(&[], &[]));
    let sent = Sending::Unknown(name);
    for (rest, answer) in [
        (
            "0 0 0.05 - - - no-cash -",
            Answer::Refused("Too little cash".to_owned()),
        ),
        (
            "0 0 0.05 - - - cancelled -",
            Answer::Ended("Cancelled".to_owned()),
        ),
    ] {
        let mut told = sent.told(&read(&row(rest))).expect(rest);
        assert_eq!(told, Sending::Told(name, answer.clone()));
        assert_eq!(told.name(), Some(name));
        // Neither other rows nor late news change it.
        for news in [News::Unknown(name), News::Answered(name), News::Lost] {
            told.hear(news);
            assert_eq!(told.answer(&none), Some(answer.clone()));
        }
    }
    // One that is placed goes on, and of one that no row names there is nothing to keep.
    assert_eq!(sent.told(&read(&row("0.05 0 0.05 95400 - - - -"))), None);
    assert_eq!(sent.told(&none), None);
    assert_eq!(on_its_way().told(&none), None);
}

fn error(kind: ErrorKind) -> HostError {
    HostError {
        kind,
        message: "why".to_owned(),
    }
}

#[test]
fn the_engines_news_become_the_tickets() {
    let order = OrderName {
        strategy: false,
        time: Timestamp(5),
        id: 7,
    };
    let of = |news| News::of(Ok(news));
    assert_eq!(of(OrderNews::Sent(order)), Some(News::Sent((5, 7))));
    assert_eq!(of(OrderNews::Answered(order)), Some(News::Answered((5, 7))));
    assert_eq!(of(OrderNews::Unknown(order)), Some(News::Unknown((5, 7))));
    let late = OrderNews::NotSent("late".to_owned());
    assert_eq!(of(late), Some(News::NotSent("late".to_owned())));
    // A new order is never asked about.
    assert_eq!(of(OrderNews::Asking), None);
    // What says nothing of where the order is isn't taken for a word that it never went out.
    assert_eq!(of(OrderNews::AlreadyEnded), Some(News::Lost));
    for kind in [ErrorKind::TooLarge, ErrorKind::Malformed, ErrorKind::Failed] {
        assert_eq!(News::of(Err(error(kind))), Some(News::Lost), "{kind:?}");
    }
}

#[test]
fn an_order_without_news_is_unknown_and_never_not_sent() {
    let name = (time("9/13:03").0, 7);
    let books = read(&paper());
    for (before, after) in [
        (Sending::Waiting(None), Sending::Lost),
        (Sending::Waiting(Some(name)), Sending::Unknown(name)),
        (Sending::Unknown(name), Sending::Unknown(name)),
    ] {
        let mut sending = before;
        sending.hear(News::Lost);
        assert_eq!(sending, after);
        assert_eq!(sending.answer(&books), Some(Answer::Unknown));
    }
    assert_eq!(Sending::Lost.name(), None);
}

#[test]
fn a_refusal_for_want_of_a_press_isnt_one_of_the_order() {
    assert!(matches!(Asked::of(ErrorKind::Denied), Asked::Denied));
    for kind in [
        ErrorKind::UnknownCall,
        ErrorKind::TooLarge,
        ErrorKind::Malformed,
        ErrorKind::Failed,
    ] {
        assert!(matches!(Asked::of(kind), Asked::Refused), "{kind:?}");
    }
}

#[test]
fn an_order_with_a_price_rests_until_it_is_cancelled() {
    let market = Order {
        size: -0.05,
        limit: None,
        stop: None,
        stop_loss: Some(94_000.0),
        target: Some(97_000.0),
    };
    let request = NewOrder {
        stop_loss: Some(94_000.0),
        take_profit: Some(97_000.0),
        ..NewOrder::market(-0.05)
    };
    assert_eq!(market.request(), request);
    assert_eq!(request.until, None, "one at the market has the next bar");
    let limit = Order {
        limit: Some(95_400.0),
        ..market.clone()
    };
    let rests = NewOrder {
        until: Some(NewOrder::UNTIL_CANCELLED),
        ..request
    };
    let expected = NewOrder {
        limit: Some(95_400.0),
        ..rests
    };
    assert_eq!(limit.request(), expected);
    let stop = Order {
        stop: Some(95_400.0),
        ..market
    };
    let expected = NewOrder {
        stop: Some(95_400.0),
        ..rests
    };
    assert_eq!(stop.request(), expected);
}
