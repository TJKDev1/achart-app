//! Tests of the order in which orders trade in one bar, which is that of the engine's
//! `BacktestBroker`, and of what is known later of sales in one bar.

use super::keeping::{hand, holding, moved, strategy};
use super::{
    Paper, bar, decided, fills, limit, order, reasons, stop, stop_of, target_of, tick, why,
};
use crate::account::{MAX_SOLD, Reason, Step};
use crate::{Name, Row};

fn with_exits(row: Row, stop_loss: f64, take_profit: f64) -> Row {
    Row {
        stop_loss: Some(stop_loss),
        take_profit: Some(take_profit),
        ..row
    }
}

/// `row` for the next bar alone.
fn for_one_bar(row: Row) -> Row {
    Row { until: None, ..row }
}

/// What the user sells at the market goes before a target that is older and that the bar reaches too.
#[test]
fn a_sale_at_the_market_goes_before_the_orders_that_wait_for_a_price() {
    for by_strategy in [false, true] {
        let mut paper = Paper::new();
        let mut send = |id, row| {
            if by_strategy {
                strategy(&mut paper, (0, id), row).0
            } else {
                hand(
                    &mut paper,
                    Row {
                        id: Some(id),
                        ..row
                    },
                )
                .0
            }
        };
        let target = Row {
            take_profit: Some(105.0),
            ..order(1.0)
        };
        let single = send(1, target);
        send(2, with_exits(order(4.0), 90.0, 120.0));
        paper.see(tick(1, 100.0));
        assert_eq!(paper.position(), 5.0);
        let (sale, _) = paper.hand(order(-3.0));
        let answers = paper.see(bar(10, [100.0, 106.0, 99.0, 104.0]));
        assert_eq!(fills(&answers), [(sale, -3.0, 100.0)], "{by_strategy}");
        let ended = (target_of(single, 1), Reason::NothingFree);
        assert!(reasons(&answers).contains(&ended), "{answers:?}");
        assert_eq!(paper.position(), 2.0);
    }
}

/// Each row is older than the ones it goes after, and the bar reaches all of them.
#[test]
fn sales_for_one_bar_go_first_then_the_others_as_they_came_and_targets_last() {
    let mut paper = holding(6.0);
    let (first, _) = paper.hand(limit(-1.0, 110.0));
    let (entry, _) = paper.hand(with_exits(order(1.0), 50.0, 108.0));
    paper.see(tick(0, 100.0));
    let (second, _) = paper.hand(stop(-1.0, 95.0));
    let (buy, _) = paper.hand(stop(1.0, 109.0));
    let (one_bar, _) = paper.hand(for_one_bar(limit(-1.0, 111.0)));
    let (market, _) = paper.hand(order(-1.0));
    // It came last now, though it is the oldest one still when sales are cut.
    let (first, _) = paper.hand(moved(first, limit(-1.0, 112.0)));
    let answers = paper.see(bar(100, [100.0, 120.0, 90.0, 100.0]));
    let order: Vec<_> = fills(&answers).iter().map(|fill| fill.0).collect();
    let target = target_of(entry, 1);
    assert_eq!(order, [one_bar, market, second, buy, first, target]);

    // And all of those by hand before any of a strategy.
    let mut paper = holding(6.0);
    let (theirs, _) = strategy(&mut paper, (0, 1), for_one_bar(limit(-1.0, 110.0)));
    let (own, _) = paper.hand(limit(-1.0, 110.0));
    let answers = paper.see(bar(100, [100.0, 120.0, 90.0, 100.0]));
    let order: Vec<_> = fills(&answers).iter().map(|fill| fill.0).collect();
    assert_eq!(order, [own, theirs]);
}

/// The user can have said more than there is.
#[test]
fn a_target_beside_a_stop_that_was_cut_asks_for_what_it_was_made_for() {
    let mut paper = holding(3.0);
    let (old, _) = paper.hand(stop(-3.0, 90.0));
    let row = Row {
        take_profit: Some(120.0),
        ..stop(-5.0, 91.0)
    };
    let (_, answers) = paper.hand(moved(old, row));
    let said: Vec<_> = answers.iter().map(|it| (it.asked, it.remaining)).collect();
    assert_eq!(
        said,
        [(Some(-3.0), 0.0), (Some(-5.0), -3.0), (Some(-3.0), -3.0)]
    );
}

/// An account that holds 50 coins without an order, and one position of a strategy for each of
/// `targets`: 2 coins with a stop for both and a target at that price for 1. With their names.
fn with_positions(targets: &[f64]) -> (Paper, Vec<Name>) {
    let mut paper = Paper::new();
    paper.see(tick(0, 1.0));
    paper.hold(50.0, 1.0);
    let ids = 0..i64::try_from(targets.len()).unwrap();
    let send = |paper: &mut Paper, rows: Vec<Row>| {
        paper.step(Step {
            strategy_rows: rows,
            ..Step::default()
        })
    };
    let buy = |id| decided(0, id, with_exits(order(2.0), 0.5, 2.0));
    send(&mut paper, ids.clone().map(buy).collect());
    paper.see(tick(1, 1.0));
    let names: Vec<_> = ids
        .map(|id| Name {
            strategy: true,
            time: 0,
            id,
        })
        .collect();
    let smaller = names.iter().zip(targets).map(|(&name, &price)| {
        let target = target_of(name, 1);
        decided(1, target.id, moved(target, limit(-1.0, price)))
    });
    let answers = send(&mut paper, smaller.collect());
    assert!(answers.iter().all(|it| it.reason != Some(Reason::Invalid)));
    (paper, names)
}

/// Moves the stop of the position called `name` by a row of the bar at `time` that still asks for 2.
fn move_stop(paper: &mut Paper, name: Name, time: i64) -> Vec<Reason> {
    let row = moved(stop_of(name), stop(-2.0, 0.6));
    why(&strategy(paper, (time, stop_of(name).id), row).1)
}

/// Each target sells 1 of the 2 in the same bar, which are more sales than the account remembers.
#[test]
fn a_stop_is_not_moved_by_a_row_from_before_a_sale_that_is_forgotten() {
    for restarts in [false, true] {
        let (mut paper, names) = with_positions(&[1.5; MAX_SOLD + 5]);
        paper.see(bar(10, [1.0, 1.5, 1.0, 1.4]));
        assert_eq!(paper.position(), 50.0 + 25.0);
        if restarts {
            paper.account = super::super::stored::tests::read_back(&paper.account);
            paper.jump(tick(10, 1.4));
        }
        for &name in &names {
            assert_eq!(move_stop(&mut paper, name, 10), [Reason::Late]);
        }
        // Each still has its stop, for what is left of it.
        paper.see(tick(11, 0.5));
        assert_eq!(paper.position(), 50.0);
        assert_eq!(paper.resting(), []);
    }
}

/// Only what could be from before such a sale is refused. Of the others the account knows what was
/// sold.
#[test]
fn the_newest_sales_are_the_ones_that_are_remembered() {
    let mut targets = vec![1.6; MAX_SOLD];
    targets.extend([1.5; 3]);
    let (mut paper, names) = with_positions(&targets);
    paper.see(bar(10, [1.0, 1.5, 1.0, 1.4]));
    paper.see(bar(11, [1.4, 1.6, 1.4, 1.4]));
    assert_eq!(paper.position(), 50.0 + 23.0);
    assert_eq!(move_stop(&mut paper, names[0], 10), [Reason::Late]);
    assert_eq!(move_stop(&mut paper, names[0], 11), [Reason::Replaced]);
    let moved = paper.account.open_orders();
    let moved = moved.iter().find(|order| order.stop == Some(0.6)).unwrap();
    assert_eq!(moved.remaining, -1.0);
}

/// The target sells after the bar in which the time of the stop ended, and a row from that bar still
/// moves it.
#[test]
fn a_sale_beside_a_stop_that_expired_is_remembered() {
    let mut paper = holding(3.0);
    let entry = with_exits(order(2.0), 90.0, 120.0);
    let (name, _) = strategy(&mut paper, (0, 7), entry);
    paper.see(tick(1, 100.0));
    let (old, target) = (stop_of(name), target_of(name, 1));
    let short = Row {
        until: Some(10),
        ..stop(-2.0, 95.0)
    };
    let (short, _) = strategy(&mut paper, (1, old.id), moved(old, short));
    strategy(
        &mut paper,
        (1, target.id),
        moved(target, limit(-1.0, 120.0)),
    );
    paper.see(tick(10, 100.0));
    let answers = paper.see(tick(11, 125.0));
    assert_eq!(why(&answers), [Reason::Expired]);
    assert_eq!(paper.position(), 4.0);
    strategy(&mut paper, (10, old.id), moved(short, stop(-2.0, 95.0)));
    assert_eq!(paper.resting()[0].1, -1.0);
}

/// Its stop sells at the next price itself, so only what the target has beyond that gives way. The
/// claim still goes after one without a stop.
#[test]
fn a_claim_whose_stop_was_reached_still_has_one() {
    let mut paper = holding(6.0);
    let (older, _) = paper.hand(limit(-2.0, 130.0));
    let entry = with_exits(limit(2.0, 95.0), 90.0, 120.0);
    let (name, _) = paper.hand(entry);
    paper.see(tick(10, 85.0));
    let target = target_of(name, 1);
    let (target, answers) = hand(&mut paper, moved(target, limit(-4.0, 120.0)));
    assert_eq!(why(&answers), [Reason::Replaced]);
    paper.hand(order(-4.0));
    let aside = super::closing::aside(&paper);
    assert_eq!(aside, [older], "and not {target:?}");
}

/// A purchase for one bar has its turn as it came too. Only such a sale goes first.
#[test]
fn an_order_that_a_refused_row_names_keeps_its_place() {
    let mut paper = holding(2.0);
    let (first, _) = paper.hand(limit(-1.0, 110.0));
    let (second, _) = paper.hand(limit(-1.0, 111.0));
    let (buy, _) = paper.hand(limit(1.0, 95.0));
    let (one_bar, _) = paper.hand(for_one_bar(limit(1.0, 96.0)));
    let (_, answers) = paper.hand(moved(first, limit(1.0, 97.0)));
    assert_eq!(answers.len(), 1, "{answers:?}");
    let answers = paper.see(bar(100, [100.0, 120.0, 90.0, 100.0]));
    let order: Vec<_> = fills(&answers).iter().map(|fill| fill.0).collect();
    assert_eq!(order, [first, second, buy, one_bar]);
}

/// Its target is newer than the other stop, and the stop that was moved came after both.
#[test]
fn a_stop_and_its_target_are_as_old_as_the_older_of_them() {
    let mut paper = holding(4.0);
    let (first, _) = paper.hand(stop(-2.0, 90.0));
    let (other, _) = paper.hand(stop(-2.0, 85.0));
    let row = Row {
        take_profit: Some(120.0),
        ..stop(-2.0, 91.0)
    };
    let (again, _) = paper.hand(moved(first, row));
    let (again, _) = paper.hand(moved(again, stop(-2.0, 92.0)));
    paper.hand(order(-2.0));
    let answers = paper.see(tick(1, 100.0));
    assert_eq!(reasons(&answers), [(other, Reason::NothingFree)]);
    assert_eq!(paper.resting()[0], (again, -2.0));
    assert_eq!(paper.resting().len(), 2);
}
