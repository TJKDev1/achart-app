//! Tests that a position keeps its stop: when it is moved, when a part is sold, and when other
//! orders end.

use super::closing::{aside, cancel};
use super::{Paper, bar, decided, fills, limit, live, order, reasons, stop, stop_of, tick, why};
use crate::account::{Answer, Reason, Step};
use crate::{Name, Row, UNTIL_CANCELLED};

/// `row` in the place of the order called `old`.
pub(super) fn moved(old: Name, row: Row) -> Row {
    Row {
        id: Some(old.id),
        replaces: Some(old.time),
        ..row
    }
}

pub(super) fn until(until: Option<i64>, row: Row) -> Row {
    Row { until, ..row }
}

/// Sends `row` by hand and returns the name of its order, which has the row's id.
pub(super) fn hand(paper: &mut Paper, row: Row) -> (Name, Vec<Answer>) {
    let (name, answers) = paper.hand(row);
    let id = row.id.unwrap_or(0);
    (Name { id, ..name }, answers)
}

/// Sends `row` as a strategy that decided at `time`, before any price.
pub(super) fn strategy(paper: &mut Paper, (time, id): (i64, i64), row: Row) -> (Name, Vec<Answer>) {
    let answers = paper.step(Step {
        strategy_rows: vec![decided(time, id, row)],
        ..Step::default()
    });
    let name = Name {
        strategy: true,
        time,
        id,
    };
    (name, answers)
}

/// An account that holds `size`.
pub(super) fn holding(size: f64) -> Paper {
    let mut paper = Paper::new();
    paper.hold(size, 100.0);
    paper
}

/// The `until` of the only order that rests.
pub(super) fn lives_until(paper: &Paper) -> Option<i64> {
    let [open] = paper.account.open_orders()[..] else {
        panic!("one order: {:?}", paper.account.open_orders());
    };
    open.until
}

#[test]
fn a_stop_that_is_moved_without_an_until_keeps_its_own() {
    for lives in [UNTIL_CANCELLED, 25] {
        let mut paper = holding(1.0);
        let (first, _) = hand(&mut paper, until(Some(lives), stop(-1.0, 90.0)));
        let (second, answers) = hand(&mut paper, moved(first, until(None, stop(-1.0, 95.0))));
        assert_eq!(reasons(&answers), [(first, Reason::Replaced)]);
        assert_eq!(lives_until(&paper), Some(lives));
        // Also as an order without a stop price.
        let (third, _) = hand(&mut paper, moved(second, until(None, limit(-1.0, 120.0))));
        assert_eq!(lives_until(&paper), Some(lives));
        paper.see(tick(10, 100.0));
        paper.see(tick(20, 100.0));
        assert_eq!(paper.resting(), [(third, -1.0)], "past the next bar");
        let ended = lives == 25;
        assert_eq!(why(&paper.see(tick(30, 100.0))).len(), usize::from(ended));
    }
}

#[test]
fn a_moved_stop_has_the_until_of_its_row() {
    let mut paper = holding(1.0);
    let (first, _) = hand(&mut paper, stop(-1.0, 90.0));
    hand(&mut paper, moved(first, until(Some(15), stop(-1.0, 95.0))));
    assert_eq!(lives_until(&paper), Some(15));
}

#[test]
fn any_other_order_that_is_moved_without_an_until_lives_one_bar() {
    // A buy with a stop price is no stop, and a stop for one bar gets the next one.
    let orders = [
        limit(1.0, 50.0),
        stop(1.0, 150.0),
        limit(-1.0, 150.0),
        until(None, stop(-1.0, 50.0)),
    ];
    for row in orders {
        let mut paper = holding(1.0);
        let (first, _) = hand(&mut paper, row);
        paper.see(tick(10, 100.0));
        let (second, _) = hand(&mut paper, moved(first, until(None, row)));
        assert_eq!(lives_until(&paper), None);
        assert_eq!(why(&paper.see(tick(20, 100.0))), []);
        let ended = paper.see(tick(30, 100.0));
        assert_eq!(reasons(&ended), [(second, Reason::Expired)]);
    }
}

#[test]
fn a_strategy_can_move_its_stop_for_one_bar_at_every_bar() {
    let mut paper = holding(1.0);
    let row = until(None, stop(-1.0, 50.0));
    let (mut name, _) = strategy(&mut paper, (0, 0), row);
    paper.see(tick(10, 100.0));
    for time in [20, 30, 40] {
        // The row comes with the bar that ends the old one.
        let answers = paper.step(Step {
            strategy_rows: vec![decided(time - 10, 0, moved(name, row))],
            ..live([tick(time, 100.0)])
        });
        assert_eq!(reasons(&answers), [(name, Reason::Replaced)]);
        name.time = time - 10;
        assert_eq!(paper.resting(), [(name, -1.0)]);
    }
}

#[test]
fn a_stop_is_not_moved_to_a_time_that_has_passed() {
    let mut paper = holding(1.0);
    let (first, _) = hand(&mut paper, stop(-1.0, 90.0));
    paper.see(tick(20, 100.0));
    // The bar shown is the last one it could rest in.
    let (second, answers) = hand(&mut paper, moved(first, until(Some(19), stop(-1.0, 95.0))));
    assert_eq!(reasons(&answers), [(second, Reason::Late)]);
    assert_eq!(paper.resting(), [(first, -1.0)]);
    let (second, answers) = hand(&mut paper, moved(first, until(Some(20), stop(-1.0, 95.0))));
    assert_eq!(reasons(&answers), [(first, Reason::Replaced)]);
    assert_eq!(paper.resting(), [(second, -1.0)]);
}

#[test]
fn an_order_by_hand_can_rest_in_the_bar_shown_whatever_the_clock_says() {
    // The bar at 20 is on, and the clock says 35.
    let mut paper = holding(1.0);
    let (first, _) = hand(&mut paper, until(Some(20), stop(-1.0, 90.0)));
    paper.see(tick(20, 100.0));
    paper.now = 34;
    let (second, answers) = hand(&mut paper, moved(first, until(None, stop(-1.0, 95.0))));
    assert_eq!(second.time, 35);
    assert_eq!(reasons(&answers), [(first, Reason::Replaced)]);
    let (third, answers) = hand(&mut paper, until(Some(20), limit(1.0, 50.0)));
    assert_eq!(why(&answers), []);
    let ended = paper.see(tick(40, 100.0));
    let expected = [(second, Reason::Expired), (third, Reason::Expired)];
    assert_eq!(reasons(&ended), expected);

    // After a gap it isn't known which bar is on, so the clock counts, and the old one stays.
    let mut paper = holding(1.0);
    let (first, _) = hand(&mut paper, stop(-1.0, 90.0));
    paper.account.jumps = true;
    paper.now = 34;
    let (second, answers) = hand(&mut paper, moved(first, until(Some(34), stop(-1.0, 95.0))));
    assert_eq!(reasons(&answers), [(second, Reason::Late)]);
    assert_eq!(paper.resting(), [(first, -1.0)]);
    let (_, answers) = hand(&mut paper, moved(first, until(Some(36), stop(-1.0, 95.0))));
    assert_eq!(reasons(&answers), [(first, Reason::Replaced)]);
}

#[test]
fn a_row_by_hand_counts_from_the_last_bar_of_its_step() {
    for (lives, expected) in [(19, Reason::Late), (20, Reason::Replaced)] {
        let mut paper = holding(1.0);
        let (first, _) = hand(&mut paper, stop(-1.0, 90.0));
        let row = moved(first, until(Some(lives), stop(-1.0, 95.0)));
        let answers = paper.step(Step {
            hand_rows: vec![Row { time: 9, ..row }],
            ..live([tick(10, 100.0), tick(20, 100.0)])
        });
        assert_eq!(why(&answers), [expected]);
    }
}

#[test]
fn a_strategys_row_counts_from_the_bar_it_comes_with() {
    for (lives, expected) in [(19, Reason::Late), (20, Reason::Replaced)] {
        let mut paper = holding(1.0);
        let (first, _) = strategy(&mut paper, (0, 0), stop(-1.0, 90.0));
        paper.see(tick(10, 100.0));
        // It decided on the bar at 10, and the one at 5 isn't shown any more. So the one at 20 is
        // the first it trades in.
        let row = moved(first, until(Some(lives), stop(-1.0, 95.0)));
        let answers = paper.step(Step {
            strategy_rows: vec![Row { time: 10, ..row }],
            ..live([tick(5, 100.0), tick(20, 100.0)])
        });
        assert_eq!(why(&answers), [expected]);
    }

    // Not from the last bar of its step.
    let mut paper = holding(1.0);
    let (first, _) = strategy(&mut paper, (0, 0), stop(-1.0, 90.0));
    let row = moved(first, until(Some(20), stop(-1.0, 95.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![Row { time: 10, ..row }],
        ..live([tick(20, 100.0), tick(30, 100.0)])
    });
    assert_eq!(why(&answers), [Reason::Replaced, Reason::Expired]);
}

#[test]
fn a_stop_whose_time_is_over_is_not_moved_without_an_until() {
    let mut paper = holding(1.0);
    let (first, _) = strategy(&mut paper, (0, 0), until(Some(5), stop(-1.0, 90.0)));
    let row = moved(first, until(None, stop(-1.0, 95.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![Row { time: 1, ..row }],
        ..live([tick(10, 100.0)])
    });
    assert_eq!(why(&answers), [Reason::Late, Reason::Expired]);
}

#[test]
fn a_sale_of_a_part_takes_from_what_has_no_stop_first() {
    // Whichever came first, and also while both wait for the sale.
    for stop_first in [true, false] {
        let mut paper = holding(10.0);
        let mut rows = [limit(-5.0, 120.0), stop(-5.0, 90.0)];
        if stop_first {
            rows.reverse();
        }
        let names = rows.map(|row| hand(&mut paper, row).0);
        let [limit_name, stop_name] = if stop_first {
            [names[1], names[0]]
        } else {
            names
        };
        let (sale, _) = hand(&mut paper, order(-5.0));
        let aside = |name| {
            let open = paper.account.open_orders();
            open.iter().find(|order| order.name == name).unwrap().aside
        };
        assert_eq!([aside(limit_name), aside(stop_name)], [true, false]);
        let answers = paper.see(tick(0, 100.0));
        assert_eq!(fills(&answers), [(sale, -5.0, 100.0)]);
        assert_eq!(reasons(&answers), [(limit_name, Reason::NothingFree)]);
        assert_eq!(paper.resting(), [(stop_name, -5.0)]);
    }
}

#[test]
fn a_sale_takes_from_the_input_it_came_from_first() {
    // Each time 5 of 10 are sold, and the other input has a sale of the other 5.
    let mut paper = holding(10.0);
    hand(&mut paper, stop(-5.0, 90.0));
    let (kept, _) = strategy(&mut paper, (0, 0), limit(-5.0, 120.0));
    hand(&mut paper, order(-5.0));
    paper.see(tick(0, 100.0));
    assert_eq!(paper.resting(), [(kept, -5.0)], "what they bought is sold");

    let mut paper = holding(10.0);
    let (own, _) = strategy(&mut paper, (0, 0), stop(-5.0, 90.0));
    let (kept, _) = hand(&mut paper, limit(-5.0, 120.0));
    strategy(&mut paper, (0, 1), order(-5.0));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(reasons(&answers), [(own, Reason::NothingFree)]);
    assert_eq!(paper.resting(), [(kept, -5.0)]);

    // Only once nothing of its own is left does a sale by hand take from the strategy.
    let mut paper = holding(10.0);
    let (limits, _) = strategy(&mut paper, (0, 0), limit(-3.0, 120.0));
    let (stops, _) = strategy(&mut paper, (0, 1), stop(-3.0, 90.0));
    let (own, _) = hand(&mut paper, stop(-4.0, 90.0));
    hand(&mut paper, order(-8.0));
    let answers = paper.see(tick(0, 100.0));
    let expected = [
        (own, Reason::NothingFree),
        (limits, Reason::NothingFree),
        (stops, Reason::CutToFree),
    ];
    assert_eq!(reasons(&answers), expected);
    assert_eq!(paper.resting(), [(stops, -2.0)]);
}

#[test]
fn a_moved_stop_is_as_old_as_the_one_before_it() {
    let mut paper = holding(2.0);
    let (first, _) = hand(&mut paper, stop(-1.0, 80.0));
    let (newer, _) = hand(&mut paper, stop(-1.0, 85.0));
    let (first, _) = hand(&mut paper, moved(first, stop(-1.0, 90.0)));
    hand(&mut paper, order(-1.0));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(reasons(&answers), [(newer, Reason::NothingFree)]);
    assert_eq!(paper.resting(), [(first, -1.0)]);
}

#[test]
fn each_sale_cuts_what_is_set_aside_to_what_it_leaves() {
    let mut paper = holding(10.0);
    let (stop_name, _) = hand(&mut paper, stop(-10.0, 90.0));
    hand(&mut paper, order(-4.0));
    hand(&mut paper, order(-3.0));
    let answers = paper.see(tick(0, 100.0));
    let left: Vec<_> = answers.iter().map(|answer| answer.remaining).collect();
    assert_eq!(left, [0.0, -6.0, 0.0, -3.0]);
    assert_eq!(reasons(&answers), [(stop_name, Reason::CutToFree); 2]);
}

#[test]
fn a_sale_by_hand_leaves_a_reached_stop_its_coins() {
    let mut paper = holding(5.0);
    let (own, _) = hand(&mut paper, stop(-5.0, 70.0));
    let buy = Row {
        stop_loss: Some(90.0),
        ..limit(1.0, 95.0)
    };
    let (buy, _) = strategy(&mut paper, (0, 0), buy);
    hand(&mut paper, order(-2.0));
    // The strategy buys below its stop, which then waits for the next price.
    let answers = paper.see(tick(0, 80.0));
    assert_eq!(fills(&answers).len(), 2);
    assert_eq!(paper.resting(), [(own, -3.0), (stop_of(buy), -1.0)]);
    assert!(
        !paper.account.open_orders()[0].aside,
        "nothing needs its coins"
    );
    let answers = paper.see(tick(0, 81.0));
    assert_eq!(fills(&answers), [(stop_of(buy), -1.0, 81.0)]);
    assert_eq!(paper.resting(), [(own, -3.0)]);
}

#[test]
fn a_stop_that_is_moved_while_it_is_set_aside_leaves_a_reached_one_its_coins() {
    let mut paper = holding(5.0);
    let (own, _) = hand(&mut paper, stop(-5.0, 70.0));
    let buy = Row {
        stop_loss: Some(90.0),
        ..limit(1.0, 95.0)
    };
    let (buy, _) = strategy(&mut paper, (0, 0), buy);
    paper.see(tick(0, 80.0));
    hand(&mut paper, order(-2.0));
    assert!(paper.account.open_orders()[0].aside);
    let (own, answers) = hand(&mut paper, moved(own, stop(-9.0, 75.0)));
    assert_eq!(answers[1].remaining, -5.0);
    let answers = paper.see(tick(0, 81.0));
    assert_eq!(fills(&answers).len(), 2);
    assert_eq!(fills(&answers)[1].0, stop_of(buy));
    assert_eq!(paper.resting(), [(own, -3.0)]);
}

#[test]
fn a_sale_of_a_strategy_leaves_what_orders_by_hand_claim_by_then() {
    // The user makes their stop larger while the strategy's sale waits.
    let mut paper = holding(10.0);
    let (own, _) = hand(&mut paper, stop(-5.0, 90.0));
    let (sale, _) = strategy(&mut paper, (0, 0), order(-5.0));
    hand(&mut paper, order(-1.0));
    let (own, _) = hand(&mut paper, moved(own, stop(-10.0, 90.0)));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(reasons(&answers), [(sale, Reason::NothingFree)]);
    assert_eq!(paper.resting(), [(own, -9.0)]);

    // Or they sell more by hand than they did when the strategy's sale came, which had 2 left.
    for (size, sold) in [(-4.0, vec![-4.0, -1.0]), (-8.0, vec![-8.0])] {
        let mut paper = holding(10.0);
        hand(&mut paper, stop(-5.0, 90.0));
        let (first, _) = hand(&mut paper, order(-3.0));
        let (sale, _) = strategy(&mut paper, (0, 0), order(-2.0));
        hand(&mut paper, moved(first, order(size)));
        let answers = paper.see(tick(0, 100.0));
        let sizes: Vec<_> = fills(&answers).iter().map(|fill| fill.1).collect();
        assert_eq!(sizes, sold);
        let why = answers.iter().find(|answer| answer.name == sale);
        let expected = if sold.len() == 2 {
            Reason::CutToFree
        } else {
            Reason::NothingFree
        };
        assert_eq!(why.unwrap().reason, Some(expected));
        assert_eq!(
            paper.resting()[0].1,
            -paper.position(),
            "the stop has it all"
        );
    }
}

#[test]
fn a_sale_never_takes_the_place_of_a_buy() {
    // What replaces an order trades the same way (engine ADR 0105). On a spot market each sale closes
    // and each buy opens, so a closing order has no opening one to replace.
    let mut paper = holding(1.0);
    let (buy, _) = hand(&mut paper, limit(2.0, 90.0));
    for row in [order(-1.0), limit(-1.0, 120.0), stop(-1.0, 80.0)] {
        let (sale, answers) = hand(&mut paper, moved(buy, row));
        assert_eq!(reasons(&answers), [(sale, Reason::Invalid)]);
        assert_eq!(paper.resting(), [(buy, 2.0)]);
    }
}

#[test]
fn an_order_at_the_market_ends_if_its_first_price_comes_after_its_until() {
    for size in [1.0, -1.0] {
        for (time, expected) in [(15, None), (16, Some(Reason::Expired))] {
            let mut paper = holding(2.0);
            hand(&mut paper, until(Some(15), order(size)));
            strategy(&mut paper, (10, 0), until(Some(15), order(size / 2.0)));
            let answers = paper.see(tick(time, 100.0));
            let whys: Vec<_> = answers.iter().map(|answer| answer.reason).collect();
            assert_eq!(whys, [expected; 2], "{size} at {time}");
            assert_eq!(
                fills(&answers).len(),
                if expected.is_some() { 0 } else { 2 }
            );
        }
    }
}

#[test]
fn a_new_stop_is_not_set_aside_for_a_sale_that_waits() {
    let mut paper = holding(1.0);
    let row = Row {
        stop_loss: Some(80.0),
        ..limit(2.0, 95.0)
    };
    let (buy, _) = hand(&mut paper, row);
    paper.see(tick(10, 100.0));
    hand(&mut paper, order(-1.0));
    // The low reaches the limit, and there is no closing price yet that the sale could have.
    let answers = paper.see(crate::Bar {
        close: None,
        ..bar(10, [100.0, 100.0, 90.0, 100.0])
    });
    assert_eq!(fills(&answers), [(buy, 2.0, 95.0)]);
    let open = paper.account.open_orders();
    let new = open.iter().find(|order| order.name == stop_of(buy));
    assert!(!new.unwrap().aside);
    assert_eq!(paper.account.standing().free_position, 0.0);
}

#[test]
fn what_replaces_a_sale_only_closes_whatever_its_row_says() {
    let mut paper = holding(1.0);
    let row = Row {
        closes: true,
        ..stop(-1.0, 90.0)
    };
    let (first, _) = hand(&mut paper, row);
    let (second, _) = hand(&mut paper, moved(first, stop(-3.0, 95.0)));
    let [open] = paper.account.open_orders()[..] else {
        panic!("the stop");
    };
    assert_eq!(
        (open.name, open.remaining, open.closes),
        (second, -1.0, true)
    );
    // It can't become one that opens.
    let (_, answers) = hand(&mut paper, moved(second, stop(1.0, 110.0)));
    assert_eq!(why(&answers), [Reason::Invalid]);
    assert_eq!(paper.resting(), [(second, -1.0)]);
}

#[test]
fn a_sale_at_the_market_in_the_place_of_a_stop_has_no_time_of_it() {
    let mut paper = holding(1.0);
    let (first, _) = hand(&mut paper, stop(-1.0, 90.0));
    let (sale, _) = hand(&mut paper, moved(first, until(None, order(-1.0))));
    assert_eq!(lives_until(&paper), None);
    assert_eq!(fills(&paper.see(tick(0, 100.0))), [(sale, -1.0, 100.0)]);

    // So a stop that has only until 5 can be sold at the market later.
    let mut paper = holding(1.0);
    let (first, _) = strategy(&mut paper, (0, 0), until(Some(5), stop(-1.0, 90.0)));
    let row = moved(first, until(None, order(-1.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![Row { time: 1, ..row }],
        ..live([tick(10, 100.0)])
    });
    assert_eq!(fills(&answers).len(), 1);
}

#[test]
fn an_order_whose_time_is_over_claims_nothing_in_the_bar_that_ends_it() {
    // The cash of a buy that came later in the list.
    let mut paper = Paper::new();
    let (buy, _) = hand(&mut paper, order(5.0));
    hand(&mut paper, until(Some(9), limit(5.0, 100.0)));
    let answers = paper.see(tick(10, 150.0));
    assert_eq!(fills(&answers), [(buy, 5.0, 150.0)], "all of it");

    // The cash and the coins, for rows that come with that bar.
    let mut paper = holding(5.0);
    hand(&mut paper, until(Some(9), limit(-5.0, 120.0)));
    hand(&mut paper, until(Some(9), limit(5.0, 90.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![
            decided(0, 0, stop(-5.0, 90.0)),
            decided(0, 1, limit(5.0, 80.0)),
        ],
        ..live([tick(10, 100.0)])
    });
    assert_eq!(why(&answers), [Reason::Expired, Reason::Expired]);
    let sizes: Vec<_> = paper.resting().iter().map(|(_, size)| *size).collect();
    assert_eq!(sizes, [-5.0, 5.0]);
    // In a bar that is no later than its time it still does.
    let mut paper = holding(5.0);
    hand(&mut paper, until(Some(10), limit(-5.0, 120.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![decided(0, 0, stop(-5.0, 90.0))],
        ..live([tick(10, 100.0)])
    });
    assert_eq!(why(&answers), [Reason::NothingFree]);
}

#[test]
fn a_sale_at_the_market_sets_no_order_aside_whose_time_is_over() {
    let mut paper = holding(5.0);
    let (kept, _) = strategy(&mut paper, (0, 0), stop(-2.0, 90.0));
    strategy(&mut paper, (0, 1), until(Some(9), limit(-3.0, 120.0)));
    let answers = paper.step(Step {
        strategy_rows: vec![decided(0, 2, order(-3.0))],
        ..live([bar(10, [100.0, 100.0, 80.0, 85.0])])
    });
    // The stop wasn't in the way, so it sells in the same bar.
    assert_eq!(why(&answers), [Reason::Expired]);
    let filled: Vec<_> = fills(&answers).iter().map(|fill| fill.0).collect();
    assert!(filled.contains(&kept), "{filled:?}");
}

#[test]
fn buying_more_cuts_no_sale() {
    let mut paper = holding(4.0);
    let (limit_name, _) = hand(&mut paper, limit(-2.0, 120.0));
    let (stop_name, _) = hand(&mut paper, stop(-2.0, 90.0));
    let (buy, _) = hand(
        &mut paper,
        Row {
            stop_loss: Some(80.0),
            ..order(3.0)
        },
    );
    assert_eq!(why(&paper.see(tick(0, 100.0))), []);
    let expected = [(limit_name, -2.0), (stop_name, -2.0), (stop_of(buy), -3.0)];
    assert_eq!(paper.resting(), expected);
}

/// What a strategy sells at once may count on the same coins as an order by hand, also when both come
/// back in one step and the strategy's is first.
#[test]
fn a_stop_by_hand_comes_back_beside_a_strategys_sale_for_one_bar() {
    let mut paper = holding(10.0);
    let (theirs, _) = strategy(&mut paper, (10, 0), until(None, stop(-8.0, 80.0)));
    let (mine, _) = hand(&mut paper, stop(-4.0, 95.0));
    let (sale, _) = hand(&mut paper, order(-8.0));
    assert_eq!(aside(&paper), [theirs, mine]);
    hand(&mut paper, cancel(sale));
    assert_eq!(aside(&paper), []);
    let answers = paper.see(tick(0, 90.0));
    assert_eq!(fills(&answers), [(mine, -4.0, 90.0)]);
    assert_eq!(paper.position(), 6.0);
}
