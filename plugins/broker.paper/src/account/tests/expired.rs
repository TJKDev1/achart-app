//! Tests that a row can still replace a sale that ended only because its time was over, if it was
//! decided on before that.

use super::closing::{aside, cancel};
use super::keeping::{hand, holding, lives_until, moved, strategy, until};
use super::{Paper, decided, fills, limit, live, order, reasons, stop, tick, why};
use crate::account::{MAX_EXPIRED, Reason, Step};
use crate::{Account, Bar, Name, Row};

/// A strategy's order `row` from the bar at 0 and its name, in an account with 1 coin that has seen
/// the bar at 10.
fn placed(row: Row) -> (Paper, Name) {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    let (name, _) = strategy(&mut paper, (0, 0), row);
    paper.see(tick(10, 100.0));
    (paper, name)
}

/// The same, once the bar at 20 has ended it.
fn expired(row: Row) -> (Paper, Name) {
    let (mut paper, name) = placed(row);
    let ended = paper.see(tick(20, 100.0));
    assert_eq!(reasons(&ended), [(name, Reason::Expired)]);
    (paper, name)
}

fn one_bar_stop() -> Row {
    until(None, stop(-1.0, 50.0))
}

#[test]
fn a_sale_is_replaced_in_the_step_that_ends_it_by_a_row_from_before() {
    for row in [stop(-1.0, 50.0), limit(-1.0, 150.0)] {
        for lives in [None, Some(10)] {
            // Its last bar is the one at 10.
            for (time, expected) in [
                (10, vec![Reason::Replaced]),
                (11, vec![Reason::Gone, Reason::Expired]),
            ] {
                let (mut paper, old) = placed(until(lives, row));
                let answers = paper.step(Step {
                    strategy_rows: vec![decided(time, 0, moved(old, until(Some(40), row)))],
                    ..live([tick(20, 100.0)])
                });
                assert_eq!(why(&answers), expected, "{row:?} {lives:?} {time}");
            }
        }
    }
}

#[test]
fn a_sale_is_replaced_after_its_end_by_a_row_from_before() {
    for row in [one_bar_stop(), until(None, limit(-1.0, 150.0))] {
        for bars in [0, 1, 3] {
            let (mut paper, old) = expired(row);
            for bar in 0..bars {
                paper.see(tick(30 + bar * 10, 100.0));
            }
            let (new, answers) = strategy(&mut paper, (10, 0), moved(old, row));
            // The end of the old one was told already.
            assert_eq!(why(&answers), []);
            assert_eq!(paper.resting(), [(new, -1.0)]);
            // One bar again, from the one shown.
            assert_eq!(lives_until(&paper), None);
            assert_eq!(why(&paper.see(tick(100, 100.0))), []);
            let ended = paper.see(tick(110, 100.0));
            assert_eq!(reasons(&ended), [(new, Reason::Expired)]);
        }
    }
}

#[test]
fn a_row_from_after_the_last_bar_of_a_sale_comes_too_late() {
    let (mut paper, old) = expired(one_bar_stop());
    let (new, answers) = strategy(&mut paper, (11, 0), moved(old, one_bar_stop()));
    assert_eq!(reasons(&answers), [(new, Reason::Gone)]);
    assert_eq!(paper.resting(), []);
}

#[test]
fn a_user_can_replace_it_too() {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    paper.now = 9;
    let (old, _) = paper.hand(until(Some(15), stop(-1.0, 50.0)));
    paper.see(tick(20, 100.0));
    let row = moved(old, until(Some(40), stop(-1.0, 60.0)));
    let answers = paper.step(Step {
        hand_rows: vec![Row { time: 15, ..row }],
        ..Step::default()
    });
    assert_eq!(why(&answers), []);
    assert_eq!(lives_until(&paper), Some(40));
}

#[test]
fn a_user_can_replace_it_until_its_last_bar_ended() {
    // The bar at 10 went on until the one at 20 began, and the row comes with that one.
    for (time, expected) in [(19, vec![]), (20, vec![Reason::Gone])] {
        let mut paper = Paper::new();
        paper.hold(1.0, 100.0);
        let (old, _) = paper.hand(until(Some(10), stop(-1.0, 50.0)));
        paper.see(tick(10, 100.0));
        let row = moved(old, until(Some(40), stop(-1.0, 60.0)));
        let answers = paper.step(Step {
            hand_rows: vec![Row { time, ..row }],
            ..live([tick(20, 100.0)])
        });
        assert_eq!(why(&answers), [vec![Reason::Expired], expected].concat());
    }

    // After a gap nobody knows when it ended.
    for (time, expected) in [(10, vec![]), (11, vec![Reason::Gone])] {
        let mut paper = Paper::new();
        paper.hold(1.0, 100.0);
        let (old, _) = paper.hand(until(Some(10), stop(-1.0, 50.0)));
        paper.jump(tick(20, 100.0));
        let row = moved(old, until(Some(40), stop(-1.0, 60.0)));
        let answers = paper.step(Step {
            hand_rows: vec![Row { time, ..row }],
            ..Step::default()
        });
        assert_eq!(why(&answers), expected);
    }
}

#[test]
fn a_buy_whose_time_is_over_is_never_replaced() {
    for row in [limit(1.0, 50.0), stop(1.0, 150.0)] {
        for lives in [None, Some(10)] {
            let new = until(Some(40), row);
            let (mut paper, old) = placed(until(lives, row));
            let answers = paper.step(Step {
                strategy_rows: vec![decided(10, 0, moved(old, new))],
                ..live([tick(20, 100.0)])
            });
            assert_eq!(why(&answers), [Reason::Gone, Reason::Expired]);

            let (mut paper, old) = expired(until(lives, row));
            let (_, answers) = strategy(&mut paper, (10, 0), moved(old, new));
            assert_eq!(why(&answers), [Reason::Gone]);
            assert_eq!(paper.resting(), []);
        }
    }
}

#[test]
fn an_expired_stop_with_an_until_needs_a_new_one() {
    let (mut paper, old) = expired(until(Some(15), stop(-1.0, 50.0)));
    let row = moved(old, until(None, stop(-1.0, 60.0)));
    let (_, answers) = strategy(&mut paper, (9, 0), row);
    assert_eq!(why(&answers), [Reason::Late]);
    // A refused row leaves it as it was.
    let row = moved(old, until(None, stop(1.0, 160.0)));
    let (_, answers) = strategy(&mut paper, (10, 0), row);
    assert_eq!(why(&answers), [Reason::Invalid]);
    let row = moved(old, until(Some(20), stop(-1.0, 60.0)));
    let (new, answers) = strategy(&mut paper, (11, 0), row);
    assert_eq!(why(&answers), []);
    assert_eq!(paper.resting(), [(new, -1.0)]);
    assert_eq!(lives_until(&paper), Some(20));
}

#[test]
fn an_order_that_ended_otherwise_is_never_replaced() {
    let row = one_bar_stop();
    // It filled.
    let (mut paper, old) = placed(until(None, stop(-0.5, 95.0)));
    assert_eq!(fills(&paper.see(tick(10, 90.0))).len(), 1);
    let (_, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(why(&answers), [Reason::Gone]);

    // It was cancelled before its time was over.
    let (mut paper, old) = placed(row);
    strategy(&mut paper, (10, 0), cancel(old));
    let (_, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(why(&answers), [Reason::Gone]);

    // Another order took its place, before its time was over or after.
    for (paper, old) in [placed(row), expired(row)] {
        let mut paper = paper;
        let (new, _) = strategy(&mut paper, (9, 0), moved(old, row));
        let (_, answers) = strategy(&mut paper, (10, 0), moved(old, row));
        assert_eq!(why(&answers), [Reason::Gone]);
        assert_eq!(paper.resting(), [(new, -1.0)]);
    }
}

#[test]
fn a_cancel_after_the_end_of_a_sale_changes_nothing() {
    let row = one_bar_stop();
    let (mut paper, old) = expired(row);
    let before = paper.account.clone();
    let (_, answers) = strategy(&mut paper, (10, 0), cancel(old));
    assert_eq!(answers, []);
    let by_hand = Row {
        strategy: true,
        ..cancel(old)
    };
    assert_eq!(hand(&mut paper, by_hand).1, []);
    assert_eq!(paper.account, before);
    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(why(&answers), []);
    assert_eq!(paper.resting(), [(new, -1.0)]);
}

#[test]
fn a_cancel_in_the_step_that_ends_an_order_leaves_it_to_its_time() {
    let row = one_bar_stop();
    let ends_with = |paper: &mut Paper, rows| {
        let step = Step {
            strategy_rows: rows,
            ..live([tick(20, 100.0)])
        };
        reasons(&paper.step(step))
    };
    let (mut paper, old) = placed(row);
    let rows = vec![decided(10, 0, cancel(old))];
    assert_eq!(ends_with(&mut paper, rows), [(old, Reason::Expired)]);

    // A later row of the step still moves the stop.
    let (mut paper, old) = placed(row);
    let rows = vec![
        decided(10, 0, cancel(old)),
        decided(10, 0, moved(old, until(Some(40), row))),
    ];
    assert_eq!(ends_with(&mut paper, rows), [(old, Reason::Replaced)]);
    assert_eq!(lives_until(&paper), Some(40));

    // One that is only one of several, and a buy.
    let (mut paper, stays) = placed(stop(-1.0, 50.0));
    let (buy, _) = strategy(&mut paper, (0, 1), until(Some(10), limit(1.0, 50.0)));
    let rows = vec![decided(10, 1, cancel(buy)), decided(10, 0, cancel(stays))];
    let expected = [(stays, Reason::Cancelled), (buy, Reason::Expired)];
    assert_eq!(ends_with(&mut paper, rows), expected);
}

#[test]
fn a_stop_that_expired_while_it_was_set_aside_comes_back_for_what_is_there() {
    let row = until(Some(10), stop(-10.0, 50.0));
    let mut paper = holding(10.0);
    let (old, _) = strategy(&mut paper, (0, 0), row);
    paper.see(tick(10, 100.0));
    let (sale, _) = hand(&mut paper, order(-6.0));
    // The sale waits for a price, which this bar has none of.
    let silent = Bar {
        open: None,
        close: None,
        ..tick(20, 100.0)
    };
    assert_eq!(reasons(&paper.see(silent)), [(old, Reason::Expired)]);
    let (smaller, _) = strategy(&mut paper, (9, 1), stop(-3.0, 60.0));
    let again = until(Some(40), stop(-10.0, 50.0));
    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, again));
    assert_eq!(reasons(&answers), [(new, Reason::CutToFree)]);
    // It is as old as the one it replaces.
    let expected = [(new, -7.0), (sale, -6.0), (smaller, -3.0)];
    assert_eq!(paper.resting(), expected);
    assert_eq!(aside(&paper), [new]);

    // Without the sale it can be larger than it was.
    let mut paper = holding(10.0);
    let (old, _) = strategy(&mut paper, (0, 0), until(Some(10), stop(-4.0, 50.0)));
    paper.see(tick(10, 100.0));
    let (sale, _) = hand(&mut paper, order(-8.0));
    paper.see(silent);
    hand(&mut paper, cancel(sale));
    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, again));
    assert_eq!(why(&answers), []);
    assert_eq!(paper.resting(), [(new, -10.0)]);
    assert_eq!(aside(&paper), []);
}

#[test]
fn an_expired_stop_never_comes_back_beside_its_successor() {
    let row = one_bar_stop();
    // Once it has ended, and in the step that ends it.
    let (mut paper, old) = expired(row);
    let (successor, _) = strategy(&mut paper, (10, 1), row);
    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(reasons(&answers), [(new, Reason::NothingFree)]);
    assert_eq!(paper.resting(), [(successor, -1.0)]);

    let (mut paper, old) = placed(row);
    let rows = vec![decided(10, 1, row), decided(10, 0, moved(old, row))];
    let answers = paper.step(Step {
        strategy_rows: rows,
        ..live([tick(20, 100.0)])
    });
    let expected = [(new, Reason::NothingFree), (old, Reason::Expired)];
    assert_eq!(reasons(&answers), expected);
    assert_eq!(paper.resting(), [(successor, -1.0)]);

    // It gets what a smaller one leaves.
    let (mut paper, old) = expired(row);
    let smaller = until(None, stop(-0.25, 60.0));
    let (successor, _) = strategy(&mut paper, (10, 1), smaller);
    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(reasons(&answers), [(new, Reason::CutToFree)]);
    // It is as old as the one it replaces, so it goes before those placed since.
    assert_eq!(paper.resting(), [(new, -0.75), (successor, -0.25)]);
}

#[test]
fn what_replaced_an_expired_stop_is_its_only_successor() {
    // Also if it is smaller and leaves coins free, which a stop placed by itself would.
    let row = one_bar_stop();
    let (mut paper, old) = expired(row);
    let smaller = until(None, stop(-0.25, 60.0));
    let (successor, _) = strategy(&mut paper, (9, 0), moved(old, smaller));
    // A second row of that time has the same name, since both have the id of the old one.
    let (same, answers) = strategy(&mut paper, (9, 0), moved(old, row));
    assert_eq!(same, successor);
    assert_eq!(answers, []);
    assert_eq!(paper.resting(), [(successor, -0.25)]);

    let (new, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(reasons(&answers), [(new, Reason::Gone)]);
    assert_eq!(paper.resting(), [(successor, -0.25)]);
}

#[test]
fn an_expired_stop_doesnt_come_back_for_another_position() {
    let row = one_bar_stop();
    let (mut paper, old) = expired(row);
    paper.hand(order(-1.0));
    paper.see(tick(20, 100.0));
    paper.hand(order(1.0));
    paper.see(tick(20, 100.0));
    assert_eq!(paper.position(), 1.0);
    let (_, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(why(&answers), [Reason::Gone]);

    // Nor after the account started over.
    let (mut paper, old) = expired(row);
    let (market, costs) = (paper.account.market, paper.account.costs);
    let fresh = Account::new(market, costs, 1_000.0).unwrap();
    paper.account.start_over(100, fresh);
    paper.hand(order(1.0));
    paper.see(tick(20, 100.0));
    let (_, answers) = strategy(&mut paper, (10, 0), moved(old, row));
    assert_eq!(why(&answers), [Reason::Gone]);
}

#[test]
fn an_expired_sale_is_forgotten_once_no_row_can_replace_it() {
    let (mut paper, _) = expired(one_bar_stop());
    // A row by hand says nothing about the strategy's.
    paper.hand(limit(1.0, 50.0));
    strategy(&mut paper, (10, 0), limit(1.0, 50.0));
    assert_eq!(paper.account.expired.len(), 1);
    strategy(&mut paper, (11, 0), limit(1.0, 50.0));
    assert_eq!(paper.account.expired, []);

    // The newest of many are kept.
    let row = until(None, stop(-0.01, 50.0));
    let many = i64::try_from(MAX_EXPIRED).unwrap() + 1;
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    paper.step(Step {
        strategy_rows: (0..many).map(|id| decided(0, id, row)).collect(),
        ..Step::default()
    });
    paper.see(tick(10, 100.0));
    assert_eq!(paper.see(tick(20, 100.0)).len(), MAX_EXPIRED + 1);
    for (id, expected) in [(0, vec![Reason::Gone]), (1, vec![])] {
        let old = Name {
            strategy: true,
            time: 0,
            id,
        };
        let (_, answers) = strategy(&mut paper, (10, id), moved(old, row));
        assert_eq!(why(&answers), expected);
    }
}
