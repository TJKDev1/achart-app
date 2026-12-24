//! Tests of targets, beyond the engine's table of what comes of them (`cases`): what the account
//! refuses, says and saves, and what it does with prices that arrive one by one.

use super::closing::{aside, cancel};
use super::keeping::{holding, moved, strategy};
use super::{
    Paper, bar, decided, fills, limit, live, order, reasons, stop, stop_of, target_of, tick, why,
};
use crate::account::{Account, MAX_AT_ONE_TIME, MAX_RESTING, ROOM_TO_SELL, Reason, Seen, Step};
use crate::amounts::Side;
use crate::orders::{Kind, Life, Order};
use crate::{Costs, Market, Name, Row, UNTIL_CANCELLED};

fn with_exits(row: Row, stop_loss: Option<f64>, take_profit: Option<f64>) -> Row {
    Row {
        stop_loss,
        take_profit,
        ..row
    }
}

/// An account that bought `size` at 100 by hand with a stop at 90 and a target at 120, and the name
/// of that order.
fn with_both(size: f64) -> (Paper, Name) {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(with_exits(order(size), Some(90.0), Some(120.0)));
    paper.see(tick(0, 100.0));
    let both = [(stop_of(name), -size), (target_of(name, 1), -size)];
    assert_eq!(paper.resting(), both);
    (paper, name)
}

#[test]
fn a_target_is_said_once_and_sells_the_same_coins_as_its_stop() {
    let mut paper = Paper::new();
    let entry = with_exits(limit(2.0, 95.0), Some(90.0), Some(120.0));
    let (name, _) = paper.hand(entry);
    let open = paper.account.open_orders();
    assert_eq!(
        (open[0].stop_loss, open[0].take_profit),
        (Some(90.0), Some(120.0))
    );

    let answers = paper.see(tick(10, 95.0));
    let said: Vec<_> = answers
        .iter()
        .map(|answer| {
            (
                answer.name,
                answer.remaining,
                answer.limit,
                answer.stop,
                answer.of,
            )
        })
        .collect();
    let of = Some(name.time);
    assert_eq!(
        said,
        [
            (name, 0.0, Some(95.0), None, None),
            (stop_of(name), -2.0, None, Some(90.0), of),
            (target_of(name, 1), -2.0, Some(120.0), None, of),
        ]
    );
    let open = paper.account.open_orders();
    let target = open.last().unwrap();
    assert_eq!(
        (target.limit, target.until),
        (Some(120.0), Some(UNTIL_CANCELLED))
    );
    assert!(target.closes && target.take_profit.is_none());
    // Both count on the coins once, and the last one can still be sold.
    paper.hand(order(1.0));
    paper.see(tick(10, 95.0));
    assert_eq!(paper.account.standing().free_position, 1.0);
    assert_eq!(why(&paper.hand(limit(-1.0, 130.0)).1), []);

    let answers = paper.see(tick(10, 120.0));
    assert_eq!(fills(&answers), [(target_of(name, 1), -2.0, 120.0)]);
    assert_eq!(reasons(&answers), [(stop_of(name), Reason::PartnerFilled)]);
    assert_eq!(paper.position(), 1.0);
}

#[test]
fn a_target_on_the_wrong_side_is_refused() {
    let mut paper = Paper::new();
    paper.hold(4.0, 100.0);
    let refused = |paper: &mut Paper, row| why(&paper.hand(row).1) == [Reason::Invalid];
    for (row, stop_loss, take_profit, is_wrong) in [
        // Above the price that the order counts with.
        (order(1.0), None, 100.0, true),
        (order(1.0), None, 100.01, false),
        (limit(1.0, 90.0), None, 90.0, true),
        (limit(1.0, 90.0), None, 90.01, false),
        (stop(1.0, 110.0), None, 110.0, true),
        (stop(1.0, 110.0), None, 110.01, false),
        (limit(1.0, 90.0), Some(80.0), f64::NAN, true),
        (limit(1.0, 90.0), Some(80.0), -1.0, true),
        // A sale has one only as a stop, which isn't past it and that the market hasn't reached.
        (order(-1.0), None, 120.0, true),
        (limit(-1.0, 110.0), None, 120.0, true),
        (stop(-1.0, 90.0), None, 100.0, true),
        (stop(-1.0, 90.0), None, 100.01, false),
        (stop(-1.0, 110.0), None, 110.0, true),
        (stop(-1.0, 110.0), None, 110.01, false),
    ] {
        let row = with_exits(row, stop_loss, Some(take_profit));
        assert_eq!(refused(&mut paper, row), is_wrong, "{row:?}");
    }
    // Before the first price there is only the stop to compare it with.
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    let mut new = Account::new(market, Costs::new(0, 0).unwrap(), 1_000.0).unwrap();
    for (time, take_profit, reason) in [(1, 90.0, Reason::Invalid), (2, 90.01, Reason::NoPrice)] {
        let row = with_exits(order(1.0), Some(90.0), Some(take_profit));
        let answers = new.step(&Step {
            now: time,
            hand_rows: vec![Row {
                time,
                id: Some(0),
                ..row
            }],
            ..Step::default()
        });
        assert_eq!(why(&answers), [reason]);
    }
}

/// Its target would outlive it.
#[test]
fn a_stop_for_one_bar_has_no_target() {
    let (mut paper, name) = with_both(2.0);
    let one_bar = Row {
        until: None,
        ..stop(-1.0, 80.0)
    };
    paper.hold(1.0, 100.0);
    let row = with_exits(one_bar, None, Some(130.0));
    assert_eq!(why(&paper.hand(row).1), [Reason::Invalid]);
    // In the place of one that rests it lives as long.
    let row = moved(stop_of(name), row);
    assert_eq!(why(&paper.hand(row).1), [Reason::Replaced]);
}

#[test]
fn an_order_has_no_more_exits_than_its_market_takes() {
    let (one, both) = ((Some(90.0), None), (Some(90.0), Some(120.0)));
    let target = (None, Some(120.0));
    let refused = |exits: u8, row: Row, (stop_loss, take_profit): (Option<f64>, Option<f64>)| {
        let mut paper = Paper::new();
        paper.hold(2.0, 100.0);
        paper.account.market = paper.account.market.with_exits(exits);
        let row = with_exits(row, stop_loss, take_profit);
        why(&paper.hand(row).1) == [Reason::Invalid]
    };
    for exits in 0..4 {
        for (row, has, count) in [
            (order(1.0), one, 1),
            (order(1.0), target, 1),
            (order(1.0), both, 2),
            (order(1.0), (None, None), 0),
            // The stop of a buy is no exit.
            (stop(1.0, 110.0), target, 1),
            (stop(1.0, 110.0), both, 2),
            // A stop is one itself. Alone it is only a sale, which every market takes.
            (stop(-1.0, 90.0), target, 2),
            (stop(-1.0, 90.0), (None, None), 0),
        ] {
            assert_eq!(
                refused(exits, row, has),
                exits < count,
                "{exits}: {row:?} {has:?}"
            );
        }
    }
}

/// Everything of both, compared with what they should be, since some of it shows only much later: the
/// costs in the fee, and the age in the order in which sales are cut.
#[test]
fn the_exits_of_an_order_have_nothing_of_it_that_isnt_theirs() {
    let mut paper = Paper::new();
    let entry = Row {
        limit: Some(105.0),
        ..stop(2.0, 101.0)
    };
    let (name, _) = paper.hand(with_exits(entry, Some(90.0), Some(120.0)));
    let placed = paper.now;
    // No row of the order's time can come after this one, so the ids of its exits are known.
    paper.hand(limit(0.1, 50.0));
    paper.account.set_costs(Costs::new(4_000, 300).unwrap());
    // The price is past the stop and over the limit, so the order rests as a limit order.
    assert_eq!(paper.see(tick(1, 106.0)), []);
    let entry = &paper.account.resting[0];
    assert!(entry.reached && entry.stop_id.is_some() && entry.target_id.is_some());
    assert_eq!(fills(&paper.see(tick(1, 104.0))), [(name, 2.0, 104.0)]);

    let stop = Order {
        name: stop_of(name),
        age: 2,
        side: Side::Sell,
        size: 2_000,
        asked: 2_000,
        limit: None,
        stop: Some(9_000),
        reached: false,
        life: Life::Until(UNTIL_CANCELLED),
        stop_loss: None,
        stop_id: None,
        take_profit: None,
        target_id: Some(target_of(name, 2).id),
        worst: 1,
        costs: Costs::new(4_000, 300).unwrap(),
        after: placed,
        fresh: true,
        aside: false,
        of: Some(name.time),
        kind: Kind::Other,
    };
    let target = Order {
        name: target_of(name, 1),
        age: 3,
        limit: Some(12_000),
        stop: None,
        kind: Kind::Target,
        ..stop.clone()
    };
    assert_eq!(paper.account.resting[1..], [stop, target]);
    // The new fee: 0.4 % of 2 at 120.
    let sold = paper.see(tick(1, 120.0));
    assert_eq!((sold[0].name, sold[0].fee), (target_of(name, 1), 0.96));
}

#[test]
fn a_target_that_a_stop_moves_waits_for_the_next_price() {
    let (mut paper, name) = with_both(2.0);
    paper.see(bar(10, [100.0, 119.0, 100.0, 104.0]));
    let row = with_exits(stop(-2.0, 95.0), None, Some(110.0));
    let (_, answers) = paper.hand(moved(stop_of(name), row));
    let said: Vec<_> = answers
        .iter()
        .map(|answer| (answer.name.id, answer.limit))
        .collect();
    let (stop_id, target_id) = (stop_of(name).id, target_of(name, 1).id);
    assert_eq!(
        said,
        [(stop_id, None), (stop_id, None), (target_id, Some(110.0))]
    );
    assert_eq!(answers[2].remaining, -2.0);
    // The bar was there before.
    assert_eq!(paper.see(bar(10, [100.0, 119.0, 100.0, 109.0])), []);
    let filled = paper.see(bar(10, [100.0, 119.0, 100.0, 112.0]));
    assert_eq!(fills(&filled), [(target_of(name, 1), -2.0, 112.0)]);
}

#[test]
fn a_target_keeps_out_of_the_bar_that_reached_its_stop() {
    let (mut paper, name) = with_both(2.0);
    // Its limit lets it sell only above the target.
    let row = Row {
        limit: Some(125.0),
        ..stop(-2.0, 90.0)
    };
    let (new, _) = paper.hand(moved(stop_of(name), row));
    // Whether the price was at 121 before or after 89 isn't known, nor is it later in the bar.
    assert_eq!(paper.see(bar(10, [100.0, 121.0, 89.0, 121.0])), []);
    assert_eq!(paper.see(bar(10, [100.0, 121.0, 89.0, 119.0])), []);
    // It is once a price comes after both.
    let filled = paper.see(bar(10, [100.0, 121.0, 89.0, 120.5]));
    assert_eq!(fills(&filled), [(target_of(name, 1), -2.0, 120.5)]);
    let new = Name {
        id: stop_of(name).id,
        ..new
    };
    assert_eq!(reasons(&filled), [(new, Reason::PartnerFilled)]);
}

/// Only the target beside that stop can't tell which came first.
#[test]
fn a_stop_that_was_reached_keeps_no_other_target_out_of_the_bar() {
    let (mut paper, name) = with_both(2.0);
    let (other, _) = paper.hand(with_exits(order(1.0), Some(80.0), Some(110.0)));
    paper.see(tick(0, 100.0));
    let row = Row {
        limit: Some(125.0),
        ..stop(-2.0, 90.0)
    };
    paper.hand(moved(stop_of(name), row));
    let filled = paper.see(bar(10, [100.0, 121.0, 89.0, 100.0]));
    assert_eq!(fills(&filled), [(target_of(other, 1), -1.0, 110.0)]);
}

/// One that is set aside for nothing comes back in the same step. But it counts as placed then, so it
/// would lose the prices of a bar that is on.
#[test]
fn a_sale_at_the_market_sets_aside_no_more_than_it_needs() {
    let after = |paper: &Paper, name: Name| {
        let mut resting = paper.account.resting.iter();
        resting.find(|order| order.name == name).unwrap().after
    };
    // The first needs 1 of the newer limit, which is out of the way as a whole. The second has room.
    let mut paper = holding(10.0);
    let (older, _) = paper.hand(limit(-4.0, 130.0));
    let (newer, _) = paper.hand(limit(-4.0, 131.0));
    let before = after(&paper, older);
    paper.hand(order(-3.0));
    assert_eq!(aside(&paper), [newer]);
    paper.hand(order(-2.0));
    assert_eq!(aside(&paper), [newer]);
    assert_eq!(after(&paper, older), before);

    // A strategy's sale at the market gets what the user leaves, so it takes no room from that.
    let mut paper = holding(10.0);
    let (limited, _) = paper.hand(limit(-4.0, 130.0));
    let before = after(&paper, limited);
    strategy(&mut paper, (1, 7), order(-5.0));
    paper.hand(order(-6.0));
    assert_eq!(aside(&paper), []);
    assert_eq!(after(&paper, limited), before);
}

#[test]
fn a_sale_of_a_part_sets_both_aside_and_leaves_both_for_the_rest() {
    let (mut paper, name) = with_both(3.0);
    let (sale, _) = paper.hand(order(-1.0));
    let both = [stop_of(name), target_of(name, 1)];
    assert_eq!(aside(&paper), both);
    // Neither sells while they are, and both come back if the sale goes.
    paper.hand(cancel(sale));
    assert_eq!(aside(&paper), []);
    let (sale, _) = paper.hand(order(-1.0));
    let answers = paper.see(tick(0, 125.0));
    assert_eq!(fills(&answers), [(sale, -1.0, 125.0)]);
    let cut = both.map(|name| (name, Reason::CutToFree));
    assert_eq!(reasons(&answers), cut);
    assert_eq!(paper.resting(), both.map(|name| (name, -2.0)));
    assert_eq!(aside(&paper), []);
    assert_eq!(fills(&paper.see(tick(0, 125.0))), [(both[1], -2.0, 125.0)]);
}

/// A sale in the place of the stop and another one together sell everything, so the target has to
/// give up what it has beyond the first.
#[test]
fn a_target_beside_a_sale_at_the_market_gives_way_to_another_for_the_rest() {
    let (mut paper, name) = with_both(3.0);
    paper.hold(1.0, 100.0);
    paper.hand(moved(stop_of(name), order(-2.0)));
    assert_eq!(aside(&paper), []);
    let (second, answers) = paper.hand(order(-5.0));
    assert_eq!(answers[0].remaining, -2.0);
    assert_eq!(aside(&paper), [target_of(name, 1)]);
    let answers = paper.see(tick(0, 100.0));
    assert_eq!(fills(&answers).last(), Some(&(second, -2.0, 100.0)));
    assert_eq!(paper.position(), 0.0);
    assert_eq!(paper.resting(), []);
}

/// Only what the target has beyond the sale beside it can be had, so the rest comes from the next.
#[test]
fn a_target_beside_a_sale_at_the_market_gives_up_no_more_than_it_has_beyond_that() {
    for (sale, gives_way) in [(-3.0, false), (-2.0, true)] {
        let mut paper = holding(2.0);
        let (older, _) = paper.hand(limit(-2.0, 130.0));
        let (name, _) = paper.hand(with_exits(order(3.0), Some(90.0), Some(120.0)));
        paper.see(tick(0, 100.0));
        paper.hand(moved(stop_of(name), order(sale)));
        let target = |paper: &Paper| {
            let mut resting = paper.account.resting.iter();
            resting
                .find(|order| order.name == target_of(name, 1))
                .cloned()
        };
        let before = target(&paper).unwrap();
        let (_, answers) = paper.hand(order(-5.0));
        assert_eq!(answers[0].remaining, -5.0 - sale);
        let now = target(&paper).unwrap();
        assert_eq!(now.aside, gives_way);
        assert!(aside(&paper).contains(&older));
        if !gives_way {
            // Set aside for nothing, it would lose the prices of a bar that is on.
            assert_eq!((now.after, now.fresh), (before.after, false));
        }
    }
}

/// The stop was past its price when the order filled, so both would sell at the next one.
#[test]
fn a_sale_in_the_place_of_a_target_goes_before_a_stop_that_was_reached() {
    let mut paper = Paper::new();
    let entry = with_exits(order(3.0), Some(90.0), Some(120.0));
    let (name, _) = strategy(&mut paper, (0, 7), entry);
    paper.see(tick(1, 85.0));
    let target = target_of(name, 1);
    let (sale, _) = strategy(&mut paper, (1, target.id), moved(target, order(-3.0)));
    let answers = paper.see(tick(1, 86.0));
    assert_eq!(fills(&answers), [(sale, -3.0, 86.0)]);
    assert_eq!(reasons(&answers), [(stop_of(name), Reason::PartnerFilled)]);
}

/// The price of the step that brings the row is from before it.
#[test]
fn a_target_that_a_strategy_moves_waits_for_the_next_price_too() {
    let mut paper = Paper::new();
    let entry = with_exits(order(2.0), Some(90.0), Some(120.0));
    let (name, _) = strategy(&mut paper, (0, 7), entry);
    paper.see(tick(10, 100.0));
    let row = moved(
        stop_of(name),
        with_exits(stop(-2.0, 90.0), None, Some(110.0)),
    );
    let answers = paper.step(Step {
        strategy_rows: vec![decided(10, stop_of(name).id, row)],
        ..live([tick(10, 112.0)])
    });
    assert_eq!(fills(&answers), []);
    let answers = paper.see(tick(10, 112.0));
    assert_eq!(fills(&answers), [(target_of(name, 1), -2.0, 112.0)]);
}

/// What comes back once the sale is gone is the whole claim, so either of its orders may ask for that.
#[test]
fn a_stop_that_is_set_aside_can_be_as_large_as_the_target_beside_it() {
    let (mut paper, name) = with_both(3.0);
    let (small, _) = paper.hand(moved(stop_of(name), stop(-1.0, 90.0)));
    let small = Name {
        id: stop_of(name).id,
        ..small
    };
    paper.hand(order(-3.0));
    assert_eq!(aside(&paper).len(), 2);
    let (_, answers) = paper.hand(moved(small, stop(-5.0, 90.0)));
    assert_eq!(answers[1].remaining, -3.0);
    assert_eq!(answers[1].reason, Some(Reason::CutToFree));
}

/// The target became the stop once the old one's time was over, and a late row still names that one.
#[test]
fn a_stop_whose_time_is_over_cant_become_a_limit_order_beside_its_successor() {
    let mut paper = Paper::new();
    let entry = with_exits(order(3.0), Some(90.0), Some(120.0));
    let (name, _) = strategy(&mut paper, (0, 7), entry);
    paper.see(tick(1, 100.0));
    let short = Row {
        until: Some(10),
        ..stop(-3.0, 95.0)
    };
    let (old, target) = (stop_of(name), target_of(name, 1));
    let (short, _) = strategy(&mut paper, (1, old.id), moved(old, short));
    paper.see(tick(10, 100.0));
    assert_eq!(
        reasons(&paper.see(tick(11, 100.0))),
        [(short, Reason::Expired)]
    );
    let (next, _) = strategy(&mut paper, (10, target.id), moved(target, stop(-3.0, 96.0)));
    let (_, answers) = strategy(&mut paper, (10, old.id), moved(short, limit(-3.0, 130.0)));
    assert_eq!(why(&answers), [Reason::Invalid]);
    assert_eq!(paper.resting(), [(next, -3.0)]);
}

/// Its time was over in the bar in which the target sold all of it, and other coins are left.
#[test]
fn a_late_row_for_a_stop_whose_target_sold_everything_finds_it_gone() {
    let mut paper = holding(2.0);
    let entry = with_exits(order(3.0), Some(90.0), Some(120.0));
    let (name, _) = strategy(&mut paper, (0, 7), entry);
    paper.see(tick(1, 100.0));
    let old = stop_of(name);
    let short = Row {
        until: Some(10),
        ..stop(-3.0, 95.0)
    };
    let (short, _) = strategy(&mut paper, (1, old.id), moved(old, short));
    paper.see(tick(10, 100.0));
    let answers = paper.see(tick(11, 125.0));
    assert_eq!(fills(&answers), [(target_of(name, 1), -3.0, 125.0)]);
    assert_eq!(paper.position(), 2.0);
    let (_, answers) = strategy(&mut paper, (10, old.id), moved(short, stop(-3.0, 96.0)));
    assert_eq!(why(&answers), [Reason::Gone]);
    // One that asks for less than a step isn't about something that is gone.
    assert_eq!(why(&paper.hand(stop(-0.0004, 96.0)).1), [Reason::TooSmall]);
}

/// Only a sale beside another one can make that one smaller, so no other is remembered.
#[test]
fn a_sale_by_itself_is_forgotten() {
    let (mut paper, name) = with_both(2.0);
    paper.hand(order(-1.0));
    paper.see(tick(0, 100.0));
    assert_eq!(paper.account.sold, []);
    paper.hand(moved(stop_of(name), stop(-0.5, 95.0)));
    paper.see(tick(0, 95.0));
    assert_eq!(paper.account.sold.len(), 1);
}

/// The clock says nothing to a strategy, which dates its rows by the bars.
#[test]
fn a_strategy_that_decides_on_the_next_bar_knows_what_was_sold() {
    for (decided_on, left) in [(10, -4.0), (11, -5.0)] {
        let mut paper = holding(2.0);
        paper.now = 1_000;
        let entry = with_exits(order(5.0), Some(90.0), Some(120.0));
        let (name, _) = strategy(&mut paper, (0, 7), entry);
        paper.see(tick(1, 100.0));
        let small = moved(stop_of(name), stop(-1.0, 95.0));
        strategy(&mut paper, (1, stop_of(name).id), small);
        assert_eq!(fills(&paper.see(tick(10, 95.0))).len(), 1);
        assert_eq!(paper.position(), 6.0);
        // As many as the target had before the stop sold 1 of them.
        let target = target_of(name, 1);
        let row = moved(target, limit(-5.0, 130.0));
        strategy(&mut paper, (decided_on, target.id), row);
        let rests = paper.account.open_orders();
        assert_eq!((rests[0].limit, rests[0].remaining), (Some(130.0), left));
    }
}

#[test]
fn a_moved_order_has_only_what_its_partner_left_since_its_row() {
    // The stop is for 1 of the 3, and sells while the user decides.
    for (before, asked, left) in [(1, 3.0, 2.0), (1, 1.5, 1.5), (0, 3.0, 2.0), (-1, 3.0, 3.0)] {
        let (mut paper, name) = with_both(3.0);
        paper.hold(2.0, 100.0);
        paper.hand(moved(stop_of(name), stop(-1.0, 95.0)));
        assert_eq!(fills(&paper.see(tick(0, 95.0))).len(), 1);
        let sold_at = paper.now;
        let row = Row {
            time: sold_at - before,
            ..moved(target_of(name, 1), limit(-asked, 130.0))
        };
        paper.step(Step {
            hand_rows: vec![row],
            ..Step::default()
        });
        let open = paper.account.open_orders();
        assert_eq!(open[0].remaining, -left, "{before}");
        assert_eq!(open[0].limit, Some(130.0));
    }
}

#[test]
fn every_new_target_has_a_name_of_its_own() {
    let (mut paper, name) = with_both(2.0);
    let mut stop_name = stop_of(name);
    for n in 1..5 {
        assert_eq!(paper.resting().last().unwrap().0, target_of(name, n));
        paper.hand(cancel(target_of(name, n)));
        assert_eq!(paper.resting(), [(stop_name, -2.0)]);
        let row = with_exits(stop(-2.0, 90.0), None, Some(120.0));
        let (new, _) = paper.hand(moved(stop_name, row));
        stop_name = Name {
            id: stop_name.id,
            ..new
        };
        paper.account = super::super::stored::tests::read_back(&paper.account);
        paper.jump(tick(n, 100.0));
    }
}

/// The order had only a stop, and no row of its time can come any more.
#[test]
fn a_target_that_comes_late_has_the_first_name_of_a_target() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(with_exits(order(2.0), Some(90.0), None));
    paper.see(tick(0, 100.0));
    let (other, _) = paper.hand(limit(0.1, 50.0));
    paper.hand(cancel(other));
    let row = with_exits(stop(-2.0, 90.0), None, Some(120.0));
    paper.hand(moved(stop_of(name), row));
    let last = paper.resting().last().copied();
    assert_eq!(last, Some((target_of(name, 1), -2.0)));
}

#[test]
fn a_buy_with_two_exits_takes_the_place_of_two() {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    let both = with_exits(limit(0.01, 1.0), Some(0.5), Some(120.0));
    for _ in 0..MAX_RESTING / 2 - 1 {
        assert_eq!(why(&paper.hand(both).1), []);
    }
    let (single, _) = paper.hand(limit(0.01, 1.0));
    assert_eq!(why(&paper.hand(both).1), [Reason::TooMany]);
    // One more fits, and then none, not even an exit for one that is there.
    let (last, answers) = paper.hand(limit(0.01, 1.0));
    assert_eq!(why(&answers), []);
    assert_eq!(why(&paper.hand(moved(single, both)).1), [Reason::TooMany]);
    paper.hand(cancel(last));
    assert_eq!(why(&paper.hand(moved(single, both)).1), [Reason::Replaced]);
}

/// A new target beside a stop takes a place too. For sales there are 50 more.
#[test]
fn a_stop_with_a_new_target_needs_two_places() {
    let mut paper = holding(4.0);
    for exits in [(Some(0.5), None), (None, Some(120.0))] {
        for _ in 0..MAX_RESTING / 2 {
            let row = with_exits(limit(0.01, 1.0), exits.0, exits.1);
            assert_eq!(why(&paper.hand(row).1), [], "one exit takes one place");
        }
    }
    for _ in 0..ROOM_TO_SELL - 2 {
        assert_eq!(why(&paper.hand(limit(-0.01, 200.0)).1), []);
    }
    let with_target = with_exits(stop(-0.01, 90.0), None, Some(120.0));
    let (name, answers) = paper.hand(with_target);
    assert_eq!(why(&answers), []);
    assert_eq!(paper.resting().len(), MAX_RESTING + ROOM_TO_SELL);
    // One place is left.
    paper.hand(cancel(target_of(name, 1)));
    assert_eq!(why(&paper.hand(with_target).1), [Reason::TooMany]);
    assert_eq!(why(&paper.hand(stop(-0.01, 90.0)).1), []);
    assert_eq!(why(&paper.hand(stop(-0.01, 90.0)).1), [Reason::TooMany]);
}

/// Nothing is taken here, so a wrong id would be taken for a free one.
#[test]
fn the_first_names_of_exits_are_free() {
    let entry = Name {
        strategy: true,
        time: 5,
        id: 7,
    };
    let seen = Seen::default();
    assert_eq!(seen.stop_id(entry), Some(4_294_967_303));
    assert_eq!(seen.target_id(entry, None), Some(8_589_934_599));
    assert_eq!(
        seen.target_id(entry, Some(17_179_869_191)),
        Some(17_179_869_191)
    );
}

/// The stops and targets have names of the orders' time, and an input has only so many of one time.
#[test]
fn many_orders_with_both_exits_leave_no_name_for_another_row_of_their_time() {
    let buys = i64::try_from(MAX_AT_ONE_TIME.div_ceil(3)).unwrap();
    let send = |paper: &mut Paper, rows| {
        paper.step(Step {
            strategy_rows: rows,
            ..Step::default()
        })
    };
    for (buys, reasons) in [(buys - 1, vec![]), (buys, vec![Reason::TooMany])] {
        let mut paper = Paper::new();
        let buy = with_exits(order(0.01), Some(90.0), Some(120.0));
        let rows = (0..buys).map(|id| decided(0, id, buy)).collect();
        assert_eq!(send(&mut paper, rows).len(), paper.resting().len());
        paper.see(tick(1, 100.0));
        assert!(paper.position() > 0.6);
        let everything = order(-paper.position());
        let answers = send(&mut paper, vec![decided(0, buys, everything)]);
        assert_eq!(why(&answers), reasons);
        // The bar after it has room again.
        let answers = send(&mut paper, vec![decided(1, 0, everything)]);
        assert!(!why(&answers).contains(&Reason::TooMany));
    }
}
