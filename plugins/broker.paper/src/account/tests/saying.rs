//! Tests of what the account says about an order besides its size and price: why it ended, whether it
//! closes and which order its stop came with. And of the coins it says are free.

use super::closing::{aside, cancel};
use super::keeping::{hand, holding, moved, strategy, until};
use super::{Paper, by_hand_at, decided, limit, live, order, reasons, stop, stop_of, tick, why};
use crate::account::{Answer, OWN_IDS, Reason, Step};
use crate::{Name, Row, Time};

fn protected(row: Row) -> Row {
    Row {
        stop_loss: Some(50.0),
        ..row
    }
}

/// An account with 1 coin that was shown the bar at 10.
fn at_ten() -> Paper {
    let mut paper = holding(1.0);
    paper.see(tick(10, 100.0));
    paper
}

/// `row` once by hand and once from a strategy that decided at 10.
fn from_both(row: Row) -> [Step; 2] {
    let row = decided(10, 0, row);
    let by_hand = Step {
        hand_rows: vec![row],
        ..Step::default()
    };
    let by_strategy = Step {
        strategy_rows: vec![row],
        ..Step::default()
    };
    [by_hand, by_strategy]
}

/// Whether the last answer says that its order closes, and what its stop came with.
fn last(answers: &[Answer]) -> (bool, Option<Time>) {
    let answer = answers.last().unwrap();
    (answer.closes, answer.of)
}

#[test]
fn a_new_order_whose_time_is_over_expires_in_its_first_answer() {
    let too_small = 0.001;
    for row in [
        order(1.0),
        order(-1.0),
        limit(1.0, 90.0),
        stop(-1.0, 90.0),
        order(too_small),
        limit(too_small, 90.0),
    ] {
        for step in from_both(until(Some(9), row)) {
            let mut paper = at_ten();
            let answers = paper.step(step);
            assert_eq!(why(&answers), [Reason::Expired], "{row:?}");
            assert_eq!((answers[0].quantity, answers[0].remaining), (0.0, 0.0));
            assert_eq!(answers[0].asked, row.quantity);
            assert_eq!(paper.resting(), []);
        }
        // The bar shown is one it can still trade in.
        for step in from_both(until(Some(10), row)) {
            let why = why(&at_ten().step(step));
            assert!(!why.contains(&Reason::Expired), "{row:?}: {why:?}");
        }
    }
}

#[test]
fn a_replacement_whose_time_is_over_is_late_and_the_old_order_stays() {
    for row in [stop(-1.0, 95.0), order(-1.0), order(-0.001)] {
        let mut paper = at_ten();
        let (old, _) = hand(&mut paper, stop(-1.0, 90.0));
        let (new, answers) = hand(&mut paper, moved(old, until(Some(9), row)));
        assert_eq!(reasons(&answers), [(new, Reason::Late)], "{row:?}");
        assert_eq!(paper.resting(), [(old, -1.0)]);
    }
}

#[test]
fn a_reset_says_of_an_order_whose_time_is_over_that_it_expired() {
    for (lives, expected) in [(10, Reason::Expired), (20, Reason::Reset)] {
        let mut paper = at_ten();
        let (name, _) = strategy(&mut paper, (10, 0), until(Some(lives), limit(1.0, 50.0)));
        let answers = paper.step(Step {
            strategy_reset: true,
            ..live([tick(20, 100.0)])
        });
        assert_eq!(reasons(&answers), [(name, expected)]);
    }
}

#[test]
fn the_stop_of_an_order_names_it_and_so_does_what_takes_its_place() {
    let mut paper = Paper::new();
    let (buy, answers) = hand(&mut paper, protected(order(1.0)));
    assert_eq!(last(&answers), (false, None));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(answers[0].of, None, "the buy itself");
    assert_eq!(answers[1].name, stop_of(buy));
    assert_eq!(last(&answers), (true, Some(buy.time)));

    let (second, answers) = hand(&mut paper, moved(stop_of(buy), stop(-1.0, 60.0)));
    let given: Vec<_> = answers.iter().map(|answer| answer.of).collect();
    assert_eq!(given, [Some(buy.time); 2], "the old one and the new one");
    // Also what isn't a stop any more, and a stop after that.
    let (third, answers) = hand(&mut paper, moved(second, limit(-1.0, 120.0)));
    assert_eq!(last(&answers), (true, Some(buy.time)));
    let (fourth, answers) = hand(&mut paper, moved(third, stop(-1.0, 60.0)));
    assert_eq!(last(&answers), (true, Some(buy.time)));
    assert_eq!(paper.account.open_orders()[0].of, Some(buy.time));
    let (_, answers) = hand(&mut paper, cancel(fourth));
    assert_eq!(why(&answers), [Reason::Cancelled]);
    assert_eq!(last(&answers), (true, Some(buy.time)));
}

#[test]
fn a_stop_placed_alone_has_its_own_time_and_other_orders_none() {
    let mut paper = holding(1.0);
    let (name, answers) = hand(&mut paper, stop(-1.0, 90.0));
    assert_eq!(last(&answers), (true, Some(name.time)));
    let answers = paper.see(tick(0, 80.0));
    assert_eq!(answers[0].price, Some(80.0));
    assert_eq!(last(&answers), (true, Some(name.time)), "its fill too");

    // One that is refused says so too. Without it nobody could tell that it was to be a stop.
    let mut paper = Paper::new();
    for (row, is_stop) in [
        (stop(-1.0, 90.0), true),
        (stop(-1.0, f64::NAN), true),
        (limit(-1.0, 120.0), false),
        (stop(1.0, f64::NAN), false),
    ] {
        let (name, answers) = hand(&mut paper, row);
        assert_eq!(answers.len(), 1);
        assert!(answers[0].reason.is_some());
        let expected = (row.quantity < Some(0.0), is_stop.then_some(name.time));
        assert_eq!(last(&answers), expected, "{row:?}");
    }

    let mut paper = holding(1.0);
    let (first, answers) = hand(&mut paper, limit(-1.0, 120.0));
    assert_eq!(last(&answers), (true, None));
    // It has none to keep, so the stop in its place is one placed alone.
    let (second, answers) = hand(&mut paper, moved(first, stop(-1.0, 90.0)));
    assert_eq!(last(&answers), (true, Some(second.time)));
    let (_, answers) = hand(&mut paper, stop(1.0, 110.0));
    assert_eq!(last(&answers), (false, None), "a buy above the price");
}

#[test]
fn a_refused_replacement_says_what_the_old_order_is() {
    // Whatever the row asks for.
    for row in [stop(1.0, 90.0), stop(f64::NAN, 90.0)] {
        let mut paper = Paper::new();
        let (buy, _) = hand(&mut paper, protected(order(1.0)));
        paper.see(tick(0, 100.0));
        let old = stop_of(buy);
        let (new, answers) = hand(&mut paper, moved(old, row));
        assert_eq!(reasons(&answers), [(new, Reason::Invalid)], "{row:?}");
        assert_eq!(last(&answers), (true, Some(buy.time)));
    }

    let mut paper = holding(1.0);
    let (buy, _) = hand(&mut paper, limit(1.0, 50.0));
    let (_, answers) = hand(&mut paper, moved(buy, limit(-1.0, 50.0)));
    assert_eq!(why(&answers), [Reason::Invalid]);
    assert_eq!(last(&answers), (false, None));
}

#[test]
fn a_refused_replacement_of_an_order_that_ended_says_what_is_known() {
    let mut paper = holding(1.0);
    let (old, _) = hand(&mut paper, until(Some(0), stop(-1.0, 90.0)));
    assert_eq!(why(&paper.see(tick(10, 100.0))), [Reason::Expired]);
    let (_, answers) = hand(&mut paper, moved(old, stop(1.0, 90.0)));
    assert!(!why(&answers).is_empty());
    assert_eq!(last(&answers), (true, Some(old.time)));

    // One that was never there. Then there is only the row to go by.
    let unknown = by_hand_at(-5);
    for (quantity, closes) in [(-1.0, true), (1.0, false)] {
        let (_, answers) = hand(&mut paper, moved(unknown, stop(quantity, 90.0)));
        assert_eq!(why(&answers), [Reason::Gone]);
        assert_eq!(last(&answers), (closes, None));
    }
    let row = Row {
        closes: true,
        ..order(1.0)
    };
    let (_, answers) = hand(&mut paper, row);
    assert_eq!(why(&answers), [Reason::Invalid]);
    assert_eq!(last(&answers), (true, None));
}

#[test]
fn free_coins_are_those_that_no_open_order_is_there_to_sell() {
    let free = |paper: &Paper| paper.account.standing().free_position;
    let mut paper = holding(3.0);
    let (stop_name, _) = hand(&mut paper, stop(-2.0, 90.0));
    assert_eq!(free(&paper), 1.0);
    // Set aside, the stop is still there to sell them.
    let (sale, _) = hand(&mut paper, order(-2.0));
    assert_eq!(aside(&paper), [stop_name]);
    assert_eq!(free(&paper), 0.0, "never below that");
    hand(&mut paper, cancel(sale));
    assert_eq!(free(&paper), 1.0);

    // A strategy's sale that waits for a price counts too.
    let mut paper = holding(3.0);
    strategy(&mut paper, (0, 0), order(-1.0));
    assert_eq!(free(&paper), 2.0);
    // A buy doesn't.
    hand(&mut paper, limit(1.0, 50.0));
    assert_eq!(free(&paper), 2.0);
}

#[test]
fn the_name_of_a_stop_is_not_what_it_came_with() {
    // Only the time is, and the id is that of the order.
    let mut paper = Paper::new();
    let row = Row {
        id: Some(7),
        ..protected(order(1.0))
    };
    let (buy, _) = hand(&mut paper, row);
    let answers = paper.see(tick(0, 100.0));
    let expected = Name {
        id: 7 + OWN_IDS,
        ..buy
    };
    assert_eq!(answers[1].name, expected);
    assert_eq!(answers[1].of, Some(buy.time));
}

#[test]
fn an_order_that_waited_too_long_is_late_and_a_cancel_is_not() {
    let waited = |row: Row| Row { late: true, ..row };
    for row in [order(1.0), limit(1.0, 90.0), stop(-1.0, 90.0)] {
        let mut paper = holding(1.0);
        let (name, answers) = hand(&mut paper, waited(row));
        assert_eq!(reasons(&answers), [(name, Reason::Late)]);
        assert_eq!(answers[0].asked, row.quantity);
        assert_eq!(paper.resting(), []);
    }
    let mut paper = holding(1.0);
    let (name, _) = hand(&mut paper, stop(-1.0, 90.0));
    let (_, answers) = hand(&mut paper, waited(moved(name, stop(-1.0, 95.0))));
    assert_eq!(why(&answers), [Reason::Late]);
    assert_eq!(paper.resting(), [(name, -1.0)], "the old one stays");
    let (_, answers) = hand(&mut paper, waited(cancel(name)));
    assert_eq!(reasons(&answers), [(name, Reason::Cancelled)]);
}
