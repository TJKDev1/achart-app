//! What became of an order, as the host and the broker's rows say.

use super::made::{Account, FILLS, ORDERS, data, time};
use super::{paper, read};
use crate::order::{Answer, News, Order, Sending};

fn on_its_way() -> Sending {
    Sending::Waiting(Order {
        size: 1.0,
        limit: None,
        stop: None,
        stop_loss: None,
        target: None,
    })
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
    assert_eq!(heard(News::Sent), on_its_way());
    assert_eq!(heard(News::Answered(name)), Sending::Answered(name));
    assert_eq!(heard(News::Unknown(name)), Sending::Unknown(name));
    let not_sent = |word: &str| heard(News::NotSent(word.to_owned()));
    assert_eq!(not_sent("late"), Sending::NotSent("late".to_owned()));
    // The user took it back themselves, or let the question go.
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
        let answers = [Sending::Answered(name), Sending::Unknown(name)];
        answers.map(|sending| sending.answer(&books))
    };
    let both = |answer: Answer| [Some(answer.clone()), Some(answer)];
    let waits = [Some(Answer::Sending), Some(Answer::Unknown)];
    assert_eq!(of(&[], &[]), waits);
    assert_eq!(
        of(&["9/13:03 7 0.05 0 95400 - - -"], &[]),
        both(Answer::Placed)
    );
    // An order of another time or id is another one.
    let others = [
        "9/13:02 7 0.05 0 95400 - - -",
        "9/13:03 8 0.05 0 95400 - - -",
    ];
    assert_eq!(of(&others, &[]), waits);
    let row = |rest: &str| format!("9/13:03 9/13:03 7 {rest}");
    let one = |rest: &str| of(&[], &[&row(rest)]);
    assert_eq!(one("0.05 0 0.05 95400 - - - -"), both(Answer::Placed));
    assert_eq!(one("0.02 0.03 0.05 95400 - - - -"), both(Answer::Placed));
    let refused = |why: &str| both(Answer::Refused(why.to_owned()));
    assert_eq!(one("0 0 0.05 - - - no-cash -"), refused("Too little cash"));
    // The exchange's own words say more than ours.
    let own = one("0 0 0.05 - - - exchange Funds_low");
    assert_eq!(own, refused("Funds low"));
    let ended = both(Answer::Ended("Cancelled".to_owned()));
    assert_eq!(one("0 0 0.05 - - - cancelled -"), ended);
    // The rows of another order say nothing of it.
    let other = "9/13:03 9/13:03 8 0 0 0.05 - - - no-cash -";
    assert_eq!(of(&[], &[other]), waits);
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

#[test]
fn an_answer_of_a_broker_without_rows_leaves_it_unknown() {
    let name = (1, 7);
    let mut account = paper();
    account.orders = data("time", &[]);
    account.fills = data("time", &[]);
    account.hand_fills = data("time", &[]);
    let answer = Sending::Answered(name).answer(&read(&account));
    assert_eq!(answer, Some(Answer::Unknown));
    // One of the two is enough to wait for.
    account.orders = data(ORDERS, &[]);
    let answer = Sending::Answered(name).answer(&read(&account));
    assert_eq!(answer, Some(Answer::Sending));
}
