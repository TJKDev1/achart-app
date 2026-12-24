//! Tests that orders by hand go before a strategy's, whichever came first (engine ADR 0105).

use super::closing::{aside, cancel};
use super::keeping::{hand, holding, moved, strategy};
use super::{Paper, decided, fills, limit, live, order, reasons, stop, stop_of, tick, why};
use crate::account::{Answer, Reason, Step};
use crate::{Bar, Name, Row};

/// The sizes that filled, in order, with whether each order was a strategy's.
fn sold(answers: &[Answer]) -> Vec<(bool, f64)> {
    let fills = fills(answers).into_iter();
    fills.map(|(name, size, _)| (name.strategy, size)).collect()
}

/// An account that held `size` when a strategy bought `more` below the stop of that purchase, which
/// now waits for the next price. With its name.
fn with_reached_stop(size: f64, more: f64, rows: Vec<Row>) -> (Paper, Name) {
    let mut paper = holding(size);
    let buy = Row {
        stop_loss: Some(90.0),
        ..limit(more, 95.0)
    };
    let (buy, _) = strategy(&mut paper, (0, 0), buy);
    paper.step(Step {
        strategy_rows: rows,
        ..live([tick(10, 80.0)])
    });
    assert!(paper.position() >= size + more);
    (paper, stop_of(buy))
}

#[test]
fn a_sale_by_hand_takes_what_a_strategys_sale_that_waits_would_sell() {
    for by_hand in [order(-5.0), limit(-5.0, 90.0), stop(-5.0, 110.0)] {
        let mut paper = holding(10.0);
        let (later, _) = strategy(&mut paper, (0, 0), order(-8.0));
        let (first, answers) = hand(&mut paper, by_hand);
        assert_eq!(why(&answers), [], "all of it: {by_hand:?}");
        assert_eq!(paper.resting(), [(later, -8.0), (first, -5.0)]);
        // Together they ask for more than there is.
        assert_eq!(paper.account.standing().free_position, 0.0);
        let answers = paper.see(tick(0, 100.0));
        assert_eq!(sold(&answers), [(false, -5.0), (true, -5.0)]);
        assert_eq!(reasons(&answers), [(later, Reason::CutToFree)]);
    }
}

#[test]
fn a_sale_that_waits_for_its_price_keeps_a_strategys_from_selling_all() {
    let mut paper = holding(10.0);
    strategy(&mut paper, (0, 0), order(-8.0));
    // It needs nothing else to be set aside, since the strategy's goes later.
    let (own, _) = hand(&mut paper, limit(-3.0, 120.0));
    assert_eq!(paper.account.standing().free_position, 0.0);
    hand(&mut paper, order(-5.0));
    assert!(paper.account.open_orders().iter().all(|open| !open.aside));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(sold(&answers), [(false, -5.0), (true, -2.0)]);
    assert_eq!(paper.resting(), [(own, -3.0)]);
}

#[test]
fn a_sale_by_hand_that_grows_leaves_a_strategys_the_rest() {
    let mut paper = holding(10.0);
    let (first, _) = hand(&mut paper, limit(-1.0, 200.0));
    let (later, _) = strategy(&mut paper, (0, 0), order(-5.0));
    let (own, _) = hand(&mut paper, stop(-4.0, 50.0));
    hand(&mut paper, moved(first, order(-5.0)));
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(sold(&answers), [(false, -5.0), (true, -1.0)]);
    assert_eq!(reasons(&answers), [(later, Reason::CutToFree)]);
    assert_eq!(paper.resting(), [(own, -4.0)]);
}

#[test]
fn orders_by_hand_trade_first_at_each_price() {
    for (row, price) in [
        (order(1.0), 100.0),
        (limit(1.0, 95.0), 90.0),
        (order(-1.0), 100.0),
        (limit(-1.0, 105.0), 110.0),
        (stop(-1.0, 95.0), 90.0),
    ] {
        let size = row.quantity.unwrap();
        let mut paper = holding(2.0);
        strategy(&mut paper, (0, 0), row);
        hand(&mut paper, row);
        let answers = paper.see(tick(0, price));
        assert_eq!(sold(&answers), [(false, size), (true, size)], "{row:?}");
    }
}

#[test]
fn a_strategys_buy_that_waits_keeps_its_cash() {
    let mut paper = Paper::new();
    strategy(&mut paper, (0, 0), order(8.0));
    assert_eq!(why(&hand(&mut paper, order(5.0)).1), [Reason::NoCash]);
    // Of those that both have their cash, the one by hand pays first if the price is worse.
    hand(&mut paper, order(2.0));
    let answers = paper.see(tick(0, 200.0));
    assert_eq!(sold(&answers)[0], (false, 1.0));
}

#[test]
fn a_strategys_stop_that_was_reached_gives_way_to_a_sale_by_hand_at_the_market() {
    let (mut paper, reached) = with_reached_stop(5.0, 3.0, vec![]);
    // Not to one that waits for its price.
    let (own, answers) = hand(&mut paper, limit(-7.0, 200.0));
    assert_eq!(reasons(&answers), [(own, Reason::CutToFree)]);
    assert_eq!(paper.resting(), [(reached, -3.0), (own, -5.0)]);
    hand(
        &mut paper,
        Row {
            cancels: Some(own.time),
            ..Row::default()
        },
    );

    let (_, answers) = hand(&mut paper, order(-7.0));
    assert_eq!(why(&answers), []);
    let answers = paper.see(tick(10, 81.0));
    assert_eq!(sold(&answers), [(false, -7.0), (true, -1.0)]);
    assert_eq!(reasons(&answers), [(reached, Reason::CutToFree)]);
}

#[test]
fn a_strategys_sale_leaves_its_own_reached_stop_its_coins() {
    // The sale is for all there was when it came, in the bar of the purchase.
    let sale = decided(10, 1, order(-5.0));
    let (mut paper, reached) = with_reached_stop(5.0, 1.0, vec![sale]);
    let (own, _) = hand(&mut paper, stop(-3.0, 50.0));
    let answers = paper.see(tick(10, 81.0));
    let sizes: Vec<_> = fills(&answers)
        .iter()
        .map(|fill| (fill.0.id, fill.1))
        .collect();
    assert_eq!(sizes, [(1, -2.0), (reached.id, -1.0)]);
    assert_eq!(paper.resting(), [(own, -3.0)]);
}

/// Brings a bar at 20 without any price, then has the user sell `size` at the market in it, and
/// brings the bar's opening price. An order from before the bar fills at that, and the user's waits
/// for a closing price.
fn sell_before_the_open(paper: &mut Paper, size: f64) -> Vec<Answer> {
    let empty = Bar {
        time: 20,
        ..Bar::default()
    };
    paper.see(empty);
    hand(paper, order(-size));
    paper.see(Bar {
        open: Some(81.0),
        ..empty
    })
}

#[test]
fn a_strategys_reached_stop_leaves_what_the_user_sells_at_the_market() {
    let (mut paper, reached) = with_reached_stop(1.0, 3.0, vec![]);
    let answers = sell_before_the_open(&mut paper, 2.0);
    assert_eq!(sold(&answers), [(true, -2.0)]);
    assert_eq!(reasons(&answers), [(reached, Reason::CutToFree)]);
    let answers = paper.see(tick(20, 82.0));
    assert_eq!(sold(&answers), [(false, -2.0)]);
}

#[test]
fn a_strategys_reached_stop_leaves_nothing_to_another_one() {
    let another = Row {
        stop_loss: Some(90.0),
        ..limit(2.0, 95.0)
    };
    let (mut paper, first) = with_reached_stop(1.0, 2.0, vec![decided(0, 1, another)]);
    let second = Name {
        id: first.id + 1,
        ..first
    };
    let answers = sell_before_the_open(&mut paper, 4.0);
    assert_eq!(fills(&answers), [(first, -1.0, 81.0)]);
    let expected = [(first, Reason::CutToFree), (second, Reason::NothingFree)];
    assert_eq!(reasons(&answers), expected);
}

#[test]
fn a_strategys_sale_at_the_market_leaves_nothing_to_another_one() {
    let mut paper = holding(10.0);
    let (first, _) = strategy(&mut paper, (5, 0), order(-5.0));
    let (second, _) = strategy(&mut paper, (5, 1), order(-5.0));
    hand(&mut paper, stop(-6.0, 50.0));
    let answers = paper.see(tick(5, 100.0));
    assert_eq!(fills(&answers), [(first, -4.0, 100.0)]);
    let expected = [(first, Reason::CutToFree), (second, Reason::NothingFree)];
    assert_eq!(reasons(&answers), expected);
}

#[test]
fn an_order_by_hand_is_taken_back_while_a_strategys_sale_waits() {
    for (row, price) in [(stop(-6.0, 95.0), 90.0), (limit(-6.0, 110.0), 115.0)] {
        let mut paper = holding(10.0);
        // Together with the order by hand it asks for more than there is.
        let (theirs, _) = strategy(&mut paper, (5, 0), order(-8.0));
        let (own, _) = hand(&mut paper, row);
        let (sale, _) = hand(&mut paper, order(-6.0));
        assert!(paper.account.open_orders()[1].aside, "for the sale by hand");
        let answers = hand(&mut paper, cancel(sale)).1;
        assert_eq!(reasons(&answers), [(sale, Reason::Cancelled)]);
        assert!(!paper.account.open_orders()[1].aside);
        let answers = paper.see(tick(5, price));
        assert_eq!(fills(&answers), [(own, -6.0, price), (theirs, -4.0, price)]);
    }
}

#[test]
fn a_strategys_stop_is_live_again_beside_its_own_sale_that_waits() {
    let mut paper = holding(10.0);
    let (stop, _) = strategy(&mut paper, (0, 0), stop(-6.0, 95.0));
    let (waits, _) = strategy(&mut paper, (5, 1), order(-4.0));
    assert_eq!(aside(&paper), [], "both have their coins");
    let (sale, _) = hand(&mut paper, order(-6.0));
    assert_eq!(aside(&paper), [stop]);
    hand(&mut paper, cancel(sale));
    assert_eq!(aside(&paper), []);
    let answers = paper.see(tick(1, 90.0));
    assert_eq!(fills(&answers), [(waits, -4.0, 90.0), (stop, -6.0, 90.0)]);
}

#[test]
fn a_strategys_order_is_taken_back_once_nobody_sells_at_the_market() {
    let mut paper = holding(10.0);
    strategy(&mut paper, (5, 0), stop(-6.0, 95.0));
    let (theirs, _) = strategy(&mut paper, (5, 1), order(-6.0));
    let (sale, _) = hand(&mut paper, order(-2.0));
    let is_aside = |paper: &Paper| paper.account.open_orders()[0].aside;
    hand(&mut paper, cancel(sale));
    assert!(is_aside(&paper), "for its own input's");
    let (sale, _) = hand(&mut paper, order(-6.0));
    hand(
        &mut paper,
        Row {
            strategy: true,
            ..cancel(theirs)
        },
    );
    assert!(is_aside(&paper), "for the one by hand");
    hand(&mut paper, cancel(sale));
    assert!(!is_aside(&paper));
}
