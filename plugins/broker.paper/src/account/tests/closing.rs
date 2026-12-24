//! Tests of sales: what they may sell, the stop of an order, and what is set aside.

use super::keeping::{hand, holding, moved, strategy};
use super::{Paper, bar, fills, limit, order, reasons, stop, stop_of, tick, why};
use crate::account::{OWN_IDS, Reason, Step};
use crate::{Name, Prices, Row, UNTIL_CANCELLED};

fn protected(row: Row, stop_loss: f64) -> Row {
    Row {
        stop_loss: Some(stop_loss),
        ..row
    }
}

pub(super) fn cancel(name: Name) -> Row {
    Row {
        id: Some(name.id),
        cancels: Some(name.time),
        ..Row::default()
    }
}

/// The orders that are set aside.
pub(super) fn aside(paper: &Paper) -> Vec<Name> {
    let open = paper.account.open_orders().into_iter();
    let aside = open.filter(|order| order.aside);
    aside.map(|order| order.name).collect()
}

/// An account that bought `size` at 100 by hand with a stop-loss at 90, and the name of that.
fn with_stop(size: f64) -> (Paper, Name) {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(protected(order(size), 90.0));
    paper.see(tick(0, 100.0));
    assert_eq!(paper.resting(), [(stop_of(name), -size)]);
    (paper, stop_of(name))
}

#[test]
fn a_sale_is_cut_down_to_what_is_held() {
    let mut paper = Paper::new();
    paper.hold(2.0, 100.0);
    let (name, answers) = paper.hand(order(-5.0));
    assert_eq!(answers[0].remaining, -2.0);
    assert_eq!(reasons(&answers), [(name, Reason::CutToFree)]);
    assert_eq!(fills(&paper.see(tick(0, 100.0))), [(name, -2.0, 100.0)]);
    assert_eq!(paper.position(), 0.0);
}

#[test]
fn a_sale_that_may_rest_takes_only_free_coins() {
    let (mut paper, stop_name) = with_stop(2.0);
    assert_eq!(
        why(&paper.hand(limit(-1.0, 120.0)).1),
        [Reason::NothingFree]
    );
    paper.hold(1.0, 100.0);
    assert_eq!(paper.account.standing().free_position, 1.0);
    let (name, answers) = paper.hand(limit(-2.0, 120.0));
    assert_eq!(why(&answers), [Reason::CutToFree]);
    assert_eq!(paper.resting(), [(stop_name, -2.0), (name, -1.0)]);
    assert_eq!(paper.account.standing().free_position, 0.0);
    // Less than the smallest order is left.
    paper.hold(0.01, 100.0);
    paper.hand(limit(-0.01, 120.0));
    assert_eq!(
        why(&paper.hand(limit(-0.01, 120.0)).1),
        [Reason::NothingFree]
    );
}

#[test]
fn the_stop_of_an_order_comes_with_its_fill() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(protected(limit(2.0, 95.0), 90.0));
    assert_eq!(paper.resting(), [(name, 2.0)], "no stop before that");
    // The bar reached the stop too, but maybe before the limit.
    let answers = paper.see(bar(10, [100.0, 100.0, 85.0, 96.0]));
    assert_eq!(fills(&answers), [(name, 2.0, 95.0)]);
    let [open] = paper.account.open_orders()[..] else {
        panic!("the stop");
    };
    assert_eq!((open.name, open.remaining), (stop_of(name), -2.0));
    assert_eq!((open.stop, open.limit), (Some(90.0), None));
    assert_eq!((open.until, open.closes), (Some(UNTIL_CANCELLED), true));
    assert_eq!(answers[1].name, open.name, "said in the same step");

    // In that bar only closing prices count.
    assert_eq!(fills(&paper.see(bar(10, [100.0, 100.0, 85.0, 91.0]))), []);
    let sold = paper.see(bar(20, [91.0, 91.0, 88.0, 89.0]));
    assert_eq!(fills(&sold), [(open.name, -2.0, 90.0)]);
}

#[test]
fn a_stop_the_price_is_past_already_closes_at_the_market() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(Row {
        id: Some(7),
        ..protected(limit(1.0, 95.0), 90.0)
    });
    let name = Name { id: 7, ..name };
    paper.see(bar(10, [100.0, 100.0, 85.0, 89.0]));
    assert_eq!(paper.position(), 1.0);
    // Even if the price came back.
    let sold = paper.see(bar(10, [100.0, 100.0, 85.0, 93.0]));
    assert_eq!(fills(&sold), [(stop_of(name), -1.0, 93.0)]);
}

#[test]
fn a_stop_at_the_price_it_is_placed_at_is_reached() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(protected(order(1.0), 90.0));
    paper.see(tick(0, 90.0));
    let sold = paper.see(tick(0, 91.0));
    assert_eq!(fills(&sold), [(stop_of(name), -1.0, 91.0)]);
}

#[test]
fn a_new_stop_waits_for_a_later_step() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(protected(order(1.0), 90.0));
    let twice = || super::live([tick(0, 95.0), tick(0, 80.0)]);
    assert_eq!(fills(&paper.step(twice())), [(name, 1.0, 95.0)]);
    let sold = paper.see(tick(0, 81.0));
    assert_eq!(fills(&sold), [(stop_of(name), -1.0, 81.0)]);

    // So does one that is put back.
    let (mut paper, stop_name) = with_stop(5.0);
    let (sale, _) = paper.hand(order(-2.0));
    assert_eq!(fills(&paper.step(twice())), [(sale, -2.0, 95.0)]);
    let sold = paper.see(tick(0, 82.0));
    assert_eq!(fills(&sold), [(stop_name, -3.0, 82.0)]);
}

#[test]
fn a_stop_that_is_put_back_forgets_the_low_from_before() {
    let (mut paper, stop_name) = with_stop(5.0);
    paper.see(tick(10, 100.0));
    paper.hand(order(-2.0));
    paper.see(bar(10, [100.0, 100.0, 85.0, 95.0]));
    assert_eq!(fills(&paper.see(bar(10, [100.0, 100.0, 85.0, 96.0]))), []);
    assert_eq!(paper.resting(), [(stop_name, -3.0)]);
}

#[test]
fn a_stop_is_put_back_down_to_the_smallest_order() {
    let (mut paper, stop_name) = with_stop(1.0);
    paper.hand(order(-0.99));
    paper.see(tick(0, 100.0));
    assert_eq!(paper.resting(), [(stop_name, -0.01)]);
}

#[test]
fn a_sale_at_the_market_that_becomes_a_limit_gives_the_stop_back() {
    let (mut paper, stop_name) = with_stop(4.0);
    paper.hold(1.0, 100.0);
    let (sale, _) = paper.hand(order(-2.0));
    let (name, _) = paper.hand(Row {
        replaces: Some(sale.time),
        ..limit(-1.0, 120.0)
    });
    assert_eq!(paper.resting(), [(stop_name, -4.0), (name, -1.0)]);
    assert!(!paper.account.open_orders()[0].aside);
}

#[test]
fn a_stop_that_is_moved_while_it_is_set_aside_keeps_its_size() {
    // A sale of a part, and one of all.
    for size in [-4.0, -10.0] {
        let mut paper = Paper::new();
        let (name, _) = paper.hand(protected(limit(10.0, 100.0), 90.0));
        paper.see(tick(0, 100.0));
        let stop_name = stop_of(name);
        let (sale, _) = paper.hand(order(size));
        let (moved, answers) = paper.hand(Row {
            id: Some(stop_name.id),
            replaces: Some(stop_name.time),
            ..stop(-10.0, 95.0)
        });
        let moved = Name {
            id: stop_name.id,
            ..moved
        };
        assert_eq!(reasons(&answers), [(stop_name, Reason::Replaced)]);
        let open = paper.account.open_orders();
        let of_stop = open.iter().find(|order| order.name == moved).unwrap();
        assert!(of_stop.aside, "the sale still has its coins");
        paper.hand(cancel(sale));
        assert_eq!(paper.resting(), [(moved, -10.0)], "{size}");
        // It is as large as what is held at most.
        paper.hand(order(size));
        let (larger, answers) = paper.hand(Row {
            id: Some(moved.id),
            replaces: Some(moved.time),
            ..limit(-12.0, 120.0)
        });
        let larger = Name {
            id: moved.id,
            ..larger
        };
        let expected = [(moved, Reason::Replaced), (larger, Reason::CutToFree)];
        assert_eq!(reasons(&answers), expected);
    }
}

#[test]
fn a_stop_that_becomes_a_sale_at_the_market_sells_at_the_next_price() {
    let (mut paper, stop_name) = with_stop(5.0);
    let (first, _) = paper.hand(order(-2.0));
    // What the first sale has it can't have.
    let (_, answers) = paper.hand(Row {
        id: Some(stop_name.id),
        replaces: Some(stop_name.time),
        ..order(-5.0)
    });
    assert_eq!(why(&answers), [Reason::Replaced, Reason::CutToFree]);
    let open = paper.account.open_orders();
    assert!(open.iter().all(|order| !order.aside));
    let filled = paper.see(tick(0, 100.0));
    // It has the place of the stop, which was there first.
    assert_eq!(fills(&filled)[0].1, -3.0);
    assert_eq!(fills(&filled)[1], (first, -2.0, 100.0));
}

#[test]
fn a_close_that_is_no_price_reaches_no_stop() {
    for close in [Some(0.0), Some(f64::NAN), Some(-5.0), None] {
        let mut paper = Paper::new();
        paper.hand(protected(limit(1.0, 95.0), 90.0));
        paper.see(crate::Bar {
            close,
            ..bar(10, [100.0, 100.0, 94.0, 96.0])
        });
        assert_eq!(paper.position(), 1.0);
        assert_eq!(fills(&paper.see(tick(10, 96.0))), [], "{close:?}");
    }
}

#[test]
fn a_replacement_cannot_take_the_name_of_a_stop() {
    let mut paper = Paper::new();
    let send = |paper: &mut Paper, time, id, row| {
        let row = Row {
            time,
            id: Some(id),
            ..row
        };
        paper.step(Step {
            strategy_rows: vec![row],
            ..Step::default()
        })
    };
    for time in [3, 5] {
        send(&mut paper, time, 0, protected(order(1.0), 90.0));
        paper.see(tick(10, 100.0));
    }
    let before = paper.resting();
    assert_eq!(before.len(), 2);
    let moved = Row {
        replaces: Some(3),
        ..stop(-1.0, 95.0)
    };
    assert_eq!(send(&mut paper, 5, 1 << 32, moved), []);
    assert_eq!(paper.resting(), before);
}

#[test]
fn a_stop_takes_the_next_free_name() {
    let (mut paper, first) = with_stop(1.0);
    let at = |time, id, row| Row {
        time,
        id: Some(id),
        ..row
    };
    let send = |paper: &mut Paper, hand_rows| {
        paper.step(Step {
            hand_rows,
            ..Step::default()
        })
    };
    // A stop that was moved in the row's own step has the name the order's stop would get.
    let moved = Row {
        replaces: Some(first.time),
        ..at(50, first.id, stop(-1.0, 85.0))
    };
    let buy = at(50, 0, protected(order(1.0), 70.0));
    send(&mut paper, vec![moved, buy]);
    // It ends, and another row comes, before the order fills. Its name stays taken.
    let end = Row {
        cancels: Some(50),
        ..at(60, first.id, Row::default())
    };
    let ended = send(&mut paper, vec![end, at(60, 0, limit(1.0, 1.0))]);
    assert_eq!(why(&ended), [Reason::Cancelled]);
    paper.see(tick(0, 100.0));
    let names = paper.resting().into_iter().map(|(name, _)| name);
    let ids: Vec<_> = names.map(|name| (name.time, name.id)).collect();
    assert_eq!(ids, [(60, 0), (50, 3 << 32)]);
}

#[test]
fn a_stop_takes_no_name_that_a_row_of_its_time_took() {
    let (mut paper, first) = with_stop(1.0);
    let rows = [
        (0, None, protected(limit(1.0, 95.0), 70.0)),
        (first.id, Some(first.time), stop(-1.0, 85.0)),
    ];
    // Each in a step of its own, so the name was free after the first.
    for (id, replaces, row) in rows {
        let row = Row {
            time: 50,
            id: Some(id),
            replaces,
            ..row
        };
        paper.step(Step {
            hand_rows: vec![row],
            ..Step::default()
        });
    }
    paper.see(tick(10, 95.0));
    let ids: Vec<_> = paper.resting().iter().map(|(name, _)| name.id).collect();
    assert_eq!(ids, [1 << 32, 3 << 32]);
}

#[test]
fn a_stop_gets_its_name_once_no_row_of_its_time_can_come() {
    for strategy in [true, false] {
        let mut paper = Paper::new();
        let send = |paper: &mut Paper, strategy: bool, time, ids: &[i64], stop_loss| {
            let rows = ids.iter().map(|&id| Row {
                time,
                id: Some(id),
                stop_loss,
                ..limit(1.0, 50.0)
            });
            let (mut strategy_rows, mut hand_rows) = (rows.collect(), Vec::new());
            if !strategy {
                std::mem::swap(&mut strategy_rows, &mut hand_rows);
            }
            paper.step(Step {
                strategy_rows,
                hand_rows,
                ..Step::default()
            });
            let names = paper.account.resting.iter();
            names.map(|order| order.stop_id).collect::<Vec<_>>()
        };
        send(&mut paper, strategy, 50, &[7], Some(40.0));
        // The name its stop would get first.
        let first = Name {
            strategy,
            time: 50,
            id: OWN_IDS + 7,
        };
        paper.account.seen(strategy).names.insert(first);
        // Another row of the same time could still take one, and one of the other input never does.
        assert_eq!(send(&mut paper, strategy, 50, &[8], None), [None; 2]);
        assert_eq!(send(&mut paper, !strategy, 60, &[9], None), [None; 3]);

        let id = Some(3 * OWN_IDS + 7);
        let expected = [id, None, None, None];
        assert_eq!(send(&mut paper, strategy, 51, &[10], None), expected);
        // It keeps that one, though the first is free by now.
        assert!(!paper.account.seen(strategy).names.contains(&first));
        assert_eq!(send(&mut paper, strategy, 52, &[], None), expected);
        assert_eq!(send(&mut paper, strategy, 52, &[11], None)[0], id);

        // The stop has it once the order fills, and a cancel finds it there.
        let stop_name = Name {
            id: 3 * OWN_IDS + 7,
            ..first
        };
        paper.see(tick(10, 45.0));
        let rests = |paper: &Paper| paper.resting().iter().any(|(name, _)| *name == stop_name);
        assert!(rests(&paper));
        let row = Row {
            time: 60,
            strategy,
            ..cancel(stop_name)
        };
        paper.hand(row);
        assert!(!rests(&paper));
    }
}

#[test]
fn a_stop_can_be_moved_or_replaced_by_a_limit() {
    let (mut paper, first) = with_stop(2.0);
    let change = |name: Name, row| Row {
        id: Some(name.id),
        replaces: Some(name.time),
        ..row
    };
    paper.hand(change(first, stop(-2.0, 95.0)));
    let [(moved, size)] = paper.resting()[..] else {
        panic!("one stop");
    };
    assert_eq!((moved.id, size), (first.id, -2.0));
    paper.hand(change(moved, limit(-2.0, 120.0)));
    let [open] = paper.account.open_orders()[..] else {
        panic!("one limit");
    };
    assert_eq!((open.limit, open.stop), (Some(120.0), None));
}

#[test]
fn a_sale_at_the_market_sets_the_stop_aside_and_puts_it_back() {
    let (mut paper, stop_name) = with_stop(5.0);
    let (sale, answers) = paper.hand(order(-2.0));
    assert_eq!(why(&answers), []);
    let aside: Vec<_> = paper
        .account
        .open_orders()
        .iter()
        .map(|order| order.aside)
        .collect();
    assert_eq!(aside, [true, false]);
    let answers = paper.see(tick(0, 80.0));
    assert_eq!(fills(&answers), [(sale, -2.0, 80.0)]);
    assert_eq!(reasons(&answers), [(stop_name, Reason::CutToFree)]);
    assert_eq!(answers.last().unwrap().remaining, -3.0);
    assert!(!paper.account.open_orders()[0].aside);
    // Put back, it is past the price and sells at the next one.
    assert_eq!(fills(&paper.see(tick(0, 81.0))), [(stop_name, -3.0, 81.0)]);
}

#[test]
fn a_sale_that_is_cancelled_or_expires_gives_the_whole_stop_back() {
    let (mut paper, stop_name) = with_stop(5.0);
    let (sale, _) = paper.hand(order(-5.0));
    assert_eq!(paper.account.standing().free_position, 0.0);
    let (_, answers) = paper.hand(cancel(sale));
    assert_eq!(reasons(&answers), [(sale, Reason::Cancelled)]);
    assert_eq!(paper.resting(), [(stop_name, -5.0)]);
    assert!(!paper.account.open_orders()[0].aside);

    paper.hand(Row {
        until: Some(9),
        ..order(-5.0)
    });
    assert_eq!(why(&paper.see(tick(10, 80.0))), [Reason::Expired]);
    assert_eq!(paper.position(), 5.0, "it waits for the next price");
    assert_eq!(fills(&paper.see(tick(10, 80.0))), [(stop_name, -5.0, 80.0)]);
}

#[test]
fn only_as_much_as_a_sale_lacks_is_set_aside() {
    let mut paper = Paper::new();
    paper.hold(6.0, 100.0);
    for size in [-1.0, -2.0, -2.0] {
        paper.hand(stop(size, 90.0));
    }
    paper.hand(order(-3.0));
    let aside: Vec<_> = paper
        .account
        .open_orders()
        .iter()
        .map(|order| order.aside)
        .collect();
    assert_eq!(
        aside,
        [false, false, true, false],
        "1 was free, the newest had 2"
    );
    // A second sale leaves the first its coins.
    let (_, answers) = paper.hand(order(-9.0));
    assert_eq!(answers[0].remaining, -3.0);
    paper.see(tick(0, 100.0));
    assert_eq!(
        (paper.position(), paper.account.open_orders().len()),
        (0.0, 0)
    );
}

#[test]
fn what_is_set_aside_waits_for_the_last_sale() {
    let (mut paper, stop_name) = with_stop(5.0);
    let (first, _) = paper.hand(order(-2.0));
    let (second, _) = paper.hand(order(-1.0));
    paper.hand(cancel(first));
    assert!(paper.account.open_orders()[0].aside);
    paper.hand(cancel(second));
    assert_eq!(paper.resting(), [(stop_name, -5.0)], "all of it");
}

#[test]
fn what_is_set_aside_comes_back_once_it_has_its_coins() {
    let with_sale = |mut paper: Paper| {
        let (sale, _) = hand(&mut paper, order(-10.0));
        (paper, sale)
    };
    // The sale gets smaller, and leaves just enough or not quite.
    for (left, is_back) in [(-5.0, true), (-5.001, false)] {
        let (mut paper, sale) = with_sale(with_stop(10.0).0);
        let stop = paper.account.open_orders()[0].name;
        let (stop, _) = hand(&mut paper, moved(stop, limit(-5.0, 120.0)));
        assert_eq!(aside(&paper), [stop]);
        let (_, answers) = hand(&mut paper, moved(sale, order(left)));
        assert_eq!(why(&answers), [Reason::Replaced]);
        assert_eq!(aside(&paper).is_empty(), is_back, "{left}");
    }

    // The stop comes first although it is newer, and the other order once it has its own.
    let mut paper = holding(10.0);
    let (other, _) = hand(&mut paper, limit(-4.0, 120.0));
    hand(&mut paper, stop(-4.0, 90.0));
    let (mut paper, sale) = with_sale(paper);
    assert_eq!(aside(&paper).len(), 2);
    let (sale, _) = hand(&mut paper, moved(sale, order(-5.0)));
    assert_eq!(aside(&paper), [other]);
    hand(&mut paper, moved(sale, order(-2.0)));
    assert_eq!(aside(&paper), []);

    // One that lacks coins keeps no smaller one back.
    let mut paper = holding(10.0);
    hand(&mut paper, limit(-3.0, 120.0));
    let (large, _) = hand(&mut paper, stop(-6.0, 90.0));
    let (mut paper, sale) = with_sale(paper);
    hand(&mut paper, moved(sale, order(-7.0)));
    assert_eq!(aside(&paper), [large]);

    // What the strategy placed is the last to be cut for a sale by hand, so it comes first.
    let mut paper = holding(10.0);
    let (by_hand, _) = hand(&mut paper, stop(-4.0, 90.0));
    strategy(&mut paper, (0, 0), limit(-4.0, 120.0));
    let (mut paper, sale) = with_sale(paper);
    hand(&mut paper, moved(sale, order(-5.0)));
    assert_eq!(aside(&paper), [by_hand]);
}

#[test]
fn what_replaces_an_order_that_is_set_aside_takes_no_other_coins() {
    let mut paper = holding(10.0);
    let (old, _) = strategy(&mut paper, (0, 0), stop(-10.0, 80.0));
    let (sale, _) = hand(&mut paper, order(-8.0));
    assert_eq!(aside(&paper), [old]);
    // It has its coins beside the sale now.
    let (small, _) = strategy(&mut paper, (1, 0), moved(old, stop(-1.0, 80.0)));
    assert_eq!(aside(&paper), []);
    let (by_hand, answers) = hand(&mut paper, limit(-1.0, 110.0));
    assert_eq!(why(&answers), []);
    let (new, answers) = strategy(&mut paper, (2, 0), moved(small, stop(-5.0, 80.0)));
    let expected = [(small, Reason::Replaced), (new, Reason::CutToFree)];
    assert_eq!(reasons(&answers), expected);
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(fills(&answers), [(sale, -8.0, 100.0)]);
    assert_eq!(reasons(&answers), []);
    assert_eq!(paper.resting(), [(new, -1.0), (by_hand, -1.0)]);

    // One that is still set aside keeps its size and gets no more.
    let mut paper = holding(10.0);
    let (old, _) = strategy(&mut paper, (0, 0), stop(-4.0, 80.0));
    let (sale, _) = hand(&mut paper, order(-8.0));
    let (new, answers) = strategy(&mut paper, (1, 0), moved(old, stop(-7.0, 85.0)));
    let expected = [(old, Reason::Replaced), (new, Reason::CutToFree)];
    assert_eq!(reasons(&answers), expected);
    assert_eq!(aside(&paper), [new]);
    hand(&mut paper, cancel(sale));
    assert_eq!(paper.resting(), [(new, -4.0)]);
}

#[test]
fn a_strategy_never_sets_aside_an_order_by_hand() {
    let (mut paper, stop_name) = with_stop(2.0);
    paper.hold(1.0, 100.0);
    let sells = |time, id, row| Step {
        strategy_rows: vec![Row {
            time,
            id: Some(id),
            ..row
        }],
        ..Step::default()
    };
    assert_eq!(why(&paper.step(sells(0, 0, stop(-1.0, 90.0)))), []);
    // It may set aside its own.
    let answers = paper.step(sells(0, 1, order(-3.0)));
    assert_eq!(
        (answers[0].remaining, why(&answers)),
        (-1.0, vec![Reason::CutToFree])
    );
    let aside: Vec<_> = paper
        .account
        .open_orders()
        .iter()
        .map(|order| order.aside)
        .collect();
    assert_eq!(aside, [false, true, false]);
    paper.see(tick(0, 100.0));
    assert_eq!(paper.resting(), [(stop_name, -2.0)]);

    // Nor does it take what a sale by hand set aside.
    paper.hand(order(-1.0));
    assert_eq!(
        why(&paper.step(sells(0, 2, order(-1.0)))),
        [Reason::NothingFree]
    );
}

#[test]
fn no_closing_order_outlives_the_position() {
    let (mut paper, stop_name) = with_stop(2.0);
    paper.hold(1.0, 100.0);
    let (other, _) = paper.hand(limit(-1.0, 120.0));
    let (buy, _) = paper.hand(limit(1.0, 50.0));
    let (sale, _) = paper.hand(order(-3.0));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(fills(&answers), [(sale, -3.0, 100.0)]);
    let ended = [(stop_name, Reason::Closed), (other, Reason::Closed)];
    assert_eq!(reasons(&answers), ended);
    assert_eq!(paper.resting(), [(buy, 1.0)]);
}

#[test]
fn a_rest_under_the_smallest_order_has_no_stop() {
    let (mut paper, stop_name) = with_stop(1.0);
    paper.hand(order(-0.995));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(reasons(&answers), [(stop_name, Reason::NothingFree)]);
    assert_eq!(why(&paper.hand(order(-1.0)).1), [Reason::TooSmall]);
}

#[test]
fn the_one_bar_of_an_order_passes_while_it_is_set_aside() {
    let mut paper = Paper::new();
    paper.hold(5.0, 100.0);
    let (one_bar, _) = paper.hand(Row {
        until: None,
        ..stop(-5.0, 50.0)
    });
    paper.hand(order(-2.0));
    // The sale fills in that bar, and what is left goes back for the rest of it.
    paper.see(tick(10, 100.0));
    assert_eq!(paper.resting(), [(one_bar, -3.0)]);
    let ended = paper.see(tick(20, 100.0));
    assert_eq!(reasons(&ended), [(one_bar, Reason::Expired)]);
}

#[test]
fn a_bar_without_the_prices_an_order_needs_is_not_its_one_bar() {
    let close_only = |time| crate::Bar {
        open: None,
        high: None,
        low: None,
        ..tick(time, 100.0)
    };
    // Set aside or not, it is counted by the same rule.
    for sells in [true, false] {
        let mut paper = Paper::new();
        paper.hold(5.0, 100.0);
        let (one_bar, _) = paper.hand(Row {
            until: None,
            ..stop(-5.0, 50.0)
        });
        if sells {
            paper.hand(order(-2.0));
        }
        paper.see(close_only(10));
        paper.see(crate::Bar {
            open: None,
            ..tick(10, 100.0)
        });
        let answers = paper.see(close_only(20));
        assert_eq!(reasons(&answers), [], "{sells}");
        let aside: Vec<_> = paper
            .account
            .open_orders()
            .iter()
            .map(|order| order.aside)
            .collect();
        assert_eq!(
            aside,
            if sells {
                vec![true, false]
            } else {
                vec![false]
            }
        );
        // It has them in the next one, so that is its bar.
        paper.see(tick(30, 100.0));
        let ended = paper.see(tick(40, 100.0));
        assert_eq!(reasons(&ended), [(one_bar, Reason::Expired)], "{sells}");
    }
}

#[test]
fn what_is_set_aside_still_expires() {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    let (timed, _) = paper.hand(Row {
        until: Some(5),
        ..stop(-1.0, 90.0)
    });
    paper.hand(order(-0.5));
    let answers = paper.step(Step {
        prices: Prices::Live(vec![tick(10, 100.0)]),
        ..Step::default()
    });
    assert_eq!(reasons(&answers), [(timed, Reason::Expired)]);
}
