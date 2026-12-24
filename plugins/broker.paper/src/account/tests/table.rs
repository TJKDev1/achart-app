//! Tests of where and when an order fills.

use super::{Paper, bar, fills, limit, live, order, stop, tick, why};
use crate::account::{Account, Reason, Step};
use crate::{Bar, Costs, Market, Name, Prices, Row, UNTIL_CANCELLED};

/// The size a sale can sell in the tests of the table.
const HELD: f64 = 5.0;

/// Where `row`, placed by hand in the bar at 0, fills in the bar at 10.
fn filled_in_next(row: Row, next: Bar) -> Option<f64> {
    let mut paper = Paper::new();
    paper.hold(HELD, 100.0);
    let (name, _) = paper.hand(row);
    let answers = paper.see(next);
    let filled = fills(&answers).into_iter().find(|fill| fill.0 == name);
    filled.map(|(_, _, price)| price)
}

#[test]
fn an_order_fills_by_the_table_in_the_bars_after_its_own() {
    let next = bar(10, [100.0, 104.0, 96.0, 101.0]);
    let stop_limit = |quantity, at, worst| Row {
        limit: Some(worst),
        ..stop(quantity, at)
    };
    let cases = [
        ("market buy", order(1.0), Some(100.0)),
        ("market sale", order(-1.0), Some(100.0)),
        ("limit over the open", limit(1.0, 102.0), Some(100.0)),
        ("limit at the low", limit(1.0, 96.0), Some(96.0)),
        ("limit under the low", limit(1.0, 95.99), None),
        ("sale limit under the open", limit(-1.0, 98.0), Some(100.0)),
        ("sale limit at the high", limit(-1.0, 104.0), Some(104.0)),
        ("sale limit over the high", limit(-1.0, 104.01), None),
        ("stop the open is past", stop(1.0, 99.0), Some(100.0)),
        ("stop at the high", stop(1.0, 104.0), Some(104.0)),
        ("stop over the high", stop(1.0, 104.01), None),
        ("sale stop the open is past", stop(-1.0, 101.0), Some(100.0)),
        ("sale stop at the low", stop(-1.0, 96.0), Some(96.0)),
        ("sale stop under the low", stop(-1.0, 95.99), None),
        (
            "stop-limit past at the open",
            stop_limit(1.0, 99.0, 97.0),
            Some(97.0),
        ),
        (
            "stop-limit that allows its stop",
            stop_limit(1.0, 103.0, 103.0),
            Some(103.0),
        ),
        (
            "stop-limit that doesn't",
            stop_limit(1.0, 103.0, 98.0),
            None,
        ),
        (
            "sale stop-limit that allows it",
            stop_limit(-1.0, 97.0, 97.0),
            Some(97.0),
        ),
        (
            "sale stop-limit that doesn't",
            stop_limit(-1.0, 97.0, 103.0),
            None,
        ),
    ];
    for (name, row, expected) in cases {
        assert_eq!(filled_in_next(row, next), expected, "{name}");
    }
}

#[test]
fn a_bar_without_a_price_an_order_needs_is_not_one_of_its_bars() {
    let full = bar(10, [100.0, 104.0, 96.0, 101.0]);
    let no_open = Bar { open: None, ..full };
    let no_low = Bar { low: None, ..full };
    let zero_high = Bar {
        high: Some(0.0),
        ..full
    };
    assert_eq!(filled_in_next(order(1.0), no_open), None);
    assert_eq!(filled_in_next(order(1.0), no_low), Some(100.0));
    for lacks in [no_open, no_low, zero_high] {
        assert_eq!(filled_in_next(limit(1.0, 98.0), lacks), None, "{lacks:?}");
    }

    // An order for one bar waits for the first that has them.
    let mut paper = Paper::new();
    let one_bar = Row {
        until: None,
        ..limit(1.0, 97.0)
    };
    let (name, _) = paper.hand(one_bar);
    paper.see(no_low);
    paper.see(tick(20, 98.0));
    assert_eq!(paper.resting(), [(name, 1.0)]);
    assert_eq!(why(&paper.see(tick(30, 90.0))), [Reason::Expired]);
}

#[test]
fn during_its_own_bar_an_order_fills_only_at_a_later_closing_price() {
    let mut paper = Paper::new();
    // The bar reached 90 before the order, and its step brings a price it could fill at.
    paper.see(bar(0, [100.0, 110.0, 90.0, 100.0]));
    let mut step = live([bar(0, [100.0, 110.0, 90.0, 94.0])]);
    step.hand_rows = vec![Row {
        time: 5,
        id: Some(0),
        ..limit(1.0, 95.0)
    }];
    assert_eq!(fills(&paper.step(step)), []);
    assert_eq!(fills(&paper.see(bar(0, [100.0, 110.0, 90.0, 95.01]))), []);
    let filled = paper.see(bar(0, [100.0, 110.0, 90.0, 94.5]));
    assert_eq!(filled[0].price, Some(94.5), "at the price that came");
}

#[test]
fn a_stop_in_its_own_bar_fills_at_the_closing_price_past_it() {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    paper.hand(stop(-1.0, 95.0));
    paper.see(bar(0, [100.0, 100.0, 80.0, 95.01]));
    assert_eq!(paper.position(), 1.0);
    let filled = paper.see(bar(0, [100.0, 100.0, 80.0, 93.0]));
    assert_eq!(fills(&filled)[0].2, 93.0);
}

#[test]
fn the_end_of_a_bar_and_the_next_one_can_come_in_one_step() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(limit(1.0, 95.0));
    let answers = paper.step(live([
        bar(0, [100.0, 100.0, 80.0, 97.0]),
        bar(10, [97.0, 97.0, 94.0, 96.0]),
    ]));
    assert_eq!(fills(&answers), [(name, 1.0, 95.0)]);
}

#[test]
fn a_stop_limit_reached_inside_a_bar_then_takes_only_closing_prices_there() {
    let mut paper = Paper::new();
    let row = Row {
        limit: Some(98.0),
        ..stop(1.0, 103.0)
    };
    let (name, _) = paper.hand(row);
    paper.see(bar(10, [100.0, 100.0, 97.0, 100.0]));
    paper.see(bar(10, [100.0, 104.0, 97.0, 104.0]));
    // The low of 97 is from before the stop.
    assert_eq!(fills(&paper.see(bar(10, [100.0, 104.0, 97.0, 99.0]))), []);
    let filled = paper.see(bar(10, [100.0, 104.0, 97.0, 97.5]));
    assert_eq!(fills(&filled), [(name, 1.0, 97.5)]);

    // Or by the table in the next bar.
    let (name, _) = paper.hand(row);
    paper.see(bar(20, [100.0, 104.0, 99.0, 104.0]));
    let filled = paper.see(bar(30, [100.0, 101.0, 97.0, 101.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 98.0)]);
}

#[test]
fn after_a_gap_it_goes_on_from_the_first_new_closing_price() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(limit(1.0, 95.0));
    // The bars came again with a low from the gap.
    assert_eq!(paper.jump(bar(50, [100.0, 100.0, 90.0, 99.0])), []);
    assert_eq!(fills(&paper.see(bar(50, [100.0, 100.0, 90.0, 96.0]))), []);
    let filled = paper.see(bar(50, [100.0, 100.0, 90.0, 94.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 94.0)]);

    // The price the gap ended with counts, and the table does again from the next bar.
    let (name, _) = paper.hand(limit(1.0, 90.0));
    let filled = paper.jump(bar(80, [94.0, 95.0, 85.0, 89.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 89.0)]);
    let (name, _) = paper.hand(limit(1.0, 80.0));
    paper.jump(tick(90, 89.0));
    let filled = paper.see(bar(100, [89.0, 89.0, 79.0, 88.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 80.0)]);
}

#[test]
fn a_revised_bar_fills_nothing_at_a_price_seen_before() {
    let mut paper = Paper::new();
    paper.see(tick(10, 94.0));
    paper.hand(limit(1.0, 95.0));
    paper.hand(order(1.0));
    // The newest bar as it was, then older ones.
    for old in [bar(10, [99.0, 99.0, 80.0, 94.0]), tick(0, 90.0)] {
        assert_eq!(paper.jump(old), [], "{old:?}");
    }
    assert_eq!(paper.jump(tick(10, 94.0)), [], "from before the orders");
    assert_eq!(paper.jump(tick(10, 93.0)).len(), 2);
}

#[test]
fn the_first_bar_an_account_sees_counts_only_with_its_closing_price() {
    let market = Market::new(2, 3, None).unwrap();
    let mut account = Account::new(market, Costs::default(), 1_000.0).unwrap();
    let step = |now, prices, hand_rows| Step {
        now,
        prices: Prices::Live(prices),
        hand_rows,
        ..Step::default()
    };
    let row = Row {
        time: 1,
        id: Some(0),
        ..limit(1.0, 95.0)
    };
    account.step(&step(1, Vec::new(), vec![row]));
    let mut other = account.clone();
    let closes_lower = step(2, vec![tick(10, 94.0)], Vec::new());
    assert_eq!(fills(&other.step(&closes_lower))[0].2, 94.0);
    let first = bar(10, [100.0, 100.0, 90.0, 97.0]);
    assert_eq!(account.step(&step(2, vec![first], Vec::new())), []);
    let next = bar(20, [97.0, 97.0, 95.0, 96.0]);
    let filled = account.step(&step(3, vec![next], Vec::new()));
    assert_eq!(fills(&filled)[0].2, 95.0);
}

#[test]
fn a_price_between_two_steps_is_against_the_user() {
    let next = bar(10, [100.005; 4]);
    assert_eq!(filled_in_next(order(1.0), next), Some(100.01));
    assert_eq!(filled_in_next(order(-1.0), next), Some(100.0));
    // Less than a step is no price.
    for quantity in [1.0, -1.0] {
        assert_eq!(filled_in_next(order(quantity), tick(10, 0.004)), None);
    }

    // What an order asks for goes to the step that is no worse than asked.
    let mut paper = Paper::new();
    paper.hold(HELD, 50.0);
    let protected = Row {
        stop_loss: Some(89.999),
        ..limit(1.0, 94.999)
    };
    for row in [
        protected,
        stop(1.0, 105.001),
        limit(-1.0, 105.001),
        stop(-1.0, 94.999),
    ] {
        paper.hand(row);
    }
    let open = paper.account.open_orders();
    let prices: Vec<_> = open
        .iter()
        .map(|order| order.limit.or(order.stop))
        .collect();
    assert_eq!(prices, [94.99, 105.01, 105.01, 94.99].map(Some));
    assert_eq!(open[0].stop_loss, Some(89.99));
}

#[test]
fn a_stop_limit_past_its_stop_at_the_open_is_a_limit_from_then_on() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(Row {
        limit: Some(90.0),
        ..stop(1.0, 99.0)
    });
    assert_eq!(fills(&paper.see(bar(10, [100.0, 100.0, 96.0, 96.0]))), []);
    let filled = paper.see(bar(20, [95.0, 95.0, 89.0, 91.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 90.0)]);
}

#[test]
fn a_bar_that_comes_again_after_an_older_one_is_no_new_bar() {
    let mut paper = Paper::new();
    let seen = bar(11, [100.0, 120.0, 50.0, 100.0]);
    paper.see(seen);
    paper.jump(tick(10, 100.0));
    let (name, _) = paper.hand(limit(1.0, 60.0));
    assert_eq!(paper.see(seen), [], "50 is from before the order");
    // Nor is its closing price new in a jump, and one that differs is.
    let (above, _) = paper.hand(limit(1.0, 101.0));
    paper.jump(tick(10, 102.0));
    assert_eq!(paper.jump(seen), []);
    let filled = paper.jump(bar(11, [100.0, 120.0, 50.0, 99.0]));
    assert_eq!(fills(&filled), [(above, 1.0, 99.0)]);
    let filled = paper.see(bar(12, [99.0, 99.0, 55.0, 90.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 60.0)]);
}

#[test]
fn a_jump_compares_with_the_last_closing_price_of_the_newest_bar() {
    let mut paper = Paper::new();
    paper.see(tick(10, 100.0));
    paper.see(tick(10, 94.0));
    paper.hand(limit(1.0, 95.0));
    assert_eq!(paper.jump(tick(10, 94.0)), []);
}

#[test]
fn a_bar_that_comes_without_its_closing_price_keeps_the_one_it_had() {
    for close in [None, Some(0.0)] {
        let mut paper = Paper::new();
        paper.see(tick(10, 100.0));
        paper.hand(order(1.0));
        paper.see(Bar {
            close,
            ..tick(10, 100.0)
        });
        assert_eq!(paper.jump(tick(10, 100.0)), [], "{close:?}");
        assert_eq!(paper.jump(tick(10, 101.0)).len(), 1, "{close:?}");
        // A new bar has none of the last one's, so its first closing price is new.
        paper.hand(order(1.0));
        paper.see(Bar {
            time: 11,
            close,
            ..Bar::default()
        });
        assert_eq!(paper.jump(tick(11, 101.0)).len(), 1, "{close:?}");
    }
}

#[test]
fn an_order_for_one_bar_goes_by_the_bars_that_are_shown() {
    let one_bar = Row {
        until: None,
        ..limit(1.0, 50.0)
    };
    // Placed after a jump back, and before one.
    for before in [true, false] {
        let mut paper = Paper::new();
        paper.jump(tick(100, 100.0));
        if before {
            paper.hand(one_bar);
        }
        paper.jump(tick(10, 100.0));
        if !before {
            paper.hand(one_bar);
        }
        paper.see(tick(10, 101.0));
        paper.see(tick(11, 100.0));
        paper.see(tick(11, 101.0));
        assert_eq!(paper.resting().len(), 1, "its bar is on");
        assert_eq!(why(&paper.see(tick(12, 100.0))), [Reason::Expired]);
    }
    // Its bar had come before the jump back, so the next one ends it.
    let mut paper = Paper::new();
    paper.hand(one_bar);
    paper.see(tick(100, 100.0));
    paper.jump(tick(10, 100.0));
    assert_eq!(why(&paper.see(tick(11, 100.0))), [Reason::Expired]);
    // One of a strategy that comes with its bar, or with one that has no price for it.
    for close in [Some(100.0), None] {
        let mut paper = Paper::new();
        paper.jump(tick(100, 100.0));
        paper.jump(tick(10, 100.0));
        let bar = Bar {
            close,
            ..tick(11, 100.0)
        };
        paper.step(Step {
            strategy_rows: vec![decided(10, 0, one_bar)],
            ..live([bar])
        });
        let next = why(&paper.see(tick(12, 100.0)));
        assert_eq!(next.is_empty(), close.is_none(), "{close:?}");
        paper.see(tick(13, 100.0));
        assert_eq!(paper.resting(), []);
    }
}

#[test]
fn a_new_bar_that_a_jump_goes_on_at_is_the_one_bar_of_an_order() {
    let one_bar = Row {
        until: None,
        ..limit(1.0, 50.0)
    };
    // Placed in bar 0, it has 20, whether the next one comes live or after a gap as well.
    for jumps in [false, true] {
        let mut paper = Paper::new();
        paper.hand(one_bar);
        assert_eq!(paper.jump(tick(20, 100.0)), []);
        assert_eq!(paper.see(tick(20, 99.0)), [], "its bar is on");
        let next = tick(21, 100.0);
        let ended = if jumps {
            paper.jump(next)
        } else {
            paper.see(next)
        };
        assert_eq!(why(&ended), [Reason::Expired], "{jumps}");
    }
    // One that was seen before brings nothing new, so it isn't the order's.
    let mut paper = Paper::new();
    paper.see(tick(20, 100.0));
    paper.jump(tick(10, 100.0));
    paper.hand(one_bar);
    paper.jump(tick(20, 100.0));
    assert_eq!(paper.see(tick(21, 100.0)), []);
    assert_eq!(why(&paper.see(tick(22, 100.0))), [Reason::Expired]);
}

#[test]
fn an_order_placed_in_a_gap_has_the_first_bar_after_it_as_its_own() {
    let one_bar = Row {
        until: None,
        ..limit(1.0, 95.0)
    };
    for strategy in [true, false] {
        let mut paper = Paper::new();
        paper.see(tick(10, 100.0));
        // As the app starts again.
        paper.account.jumps = true;
        if strategy {
            paper.step(Step {
                strategy_rows: vec![decided(10, 0, one_bar)],
                ..Step::default()
            });
        } else {
            paper.hand(one_bar);
        }
        assert_eq!(paper.see(tick(20, 100.0)), []);
        assert_eq!(paper.see(tick(20, 99.0)), []);
        let filled = paper.see(bar(21, [100.0, 100.0, 94.0, 100.0]));
        assert_eq!(fills(&filled)[0].2, 95.0, "bar 21 is its one bar");
    }
}

/// What fills in bars 11 and 12 of `asked`, an order for one bar that a strategy decided on at 11.
/// Its row comes one step before its bar, with it, or one step after.
fn decided_at_eleven(asked: Row) -> [Vec<f64>; 3] {
    [0, 1, 2].map(|when| {
        let row = Row {
            until: None,
            ..decided(11, 0, asked)
        };
        let mut paper = Paper::new();
        paper.see(tick(10, 100.0));
        let mut filled = Vec::new();
        for step in 0..3 {
            let rows = if step == when { vec![row] } else { Vec::new() };
            let bars = if step == 1 {
                vec![tick(11, 100.0)]
            } else {
                Vec::new()
            };
            filled.extend(paper.step(Step {
                strategy_rows: rows,
                prices: Prices::Live(bars),
                ..Step::default()
            }));
        }
        filled.extend(paper.see(bar(12, [101.0, 101.0, 94.0, 101.0])));
        fills(&filled).iter().map(|fill| fill.2).collect()
    })
}

#[test]
fn an_order_for_one_bar_counts_from_the_bar_its_strategy_decided_on() {
    // Only bar 12 reaches the limit.
    assert_eq!(decided_at_eleven(limit(1.0, 95.0)), [[95.0]; 3]);
    // Sent before its bar, the closing price of that comes in a later step.
    let at_market = decided_at_eleven(order(1.0));
    assert_eq!(at_market, [[100.0], [101.0], [101.0]]);
}

#[test]
fn a_jump_back_leaves_a_strategys_order_the_bar_after_its_own() {
    let one_bar = Row {
        until: None,
        ..limit(1.0, 95.0)
    };
    let mut paper = Paper::new();
    paper.see(tick(11, 100.0));
    paper.step(Step {
        strategy_rows: vec![decided(11, 0, one_bar)],
        ..Step::default()
    });
    paper.jump(tick(10, 100.0));
    paper.see(tick(11, 100.0));
    assert_eq!(paper.resting().len(), 1, "its own bar came again");
    let filled = paper.see(bar(12, [100.0, 100.0, 94.0, 100.0]));
    assert_eq!(fills(&filled)[0].2, 95.0);
}

#[test]
fn the_older_bar_shown_now_still_brings_closing_prices() {
    let mut paper = Paper::new();
    paper.see(tick(11, 100.0));
    paper.jump(tick(10, 100.0));
    let (name, _) = paper.hand(limit(1.0, 95.0));
    let filled = paper.see(bar(10, [100.0, 100.0, 80.0, 94.0]));
    assert_eq!(fills(&filled), [(name, 1.0, 94.0)]);
    assert_eq!(paper.see(tick(9, 50.0)), []);
}

#[test]
fn a_strategys_order_waits_for_the_end_of_a_bar_that_has_not_arrived() {
    let mut paper = Paper::new();
    paper.step(Step {
        strategy_rows: vec![decided(10, 0, limit(1.0, 95.0))],
        ..Step::default()
    });
    assert_eq!(paper.see(bar(10, [94.0, 100.0, 90.0, 96.0])), []);
    let filled = paper.see(bar(20, [96.0, 96.0, 94.0, 96.0]));
    assert_eq!(fills(&filled)[0].2, 95.0);
}

#[test]
fn an_older_bar_never_counts_as_live() {
    let mut paper = Paper::new();
    paper.see(tick(10, 100.0));
    paper.hand(order(1.0));
    assert_eq!(paper.see(tick(5, 50.0)), []);
    assert_eq!(paper.account.standing().pnl, Some(0.0));
}

#[test]
fn an_order_lives_for_one_bar_or_until_its_time() {
    let mut paper = Paper::new();
    let one_bar = Row {
        until: None,
        ..limit(1.0, 50.0)
    };
    let (one, _) = paper.hand(one_bar);
    let until = Row {
        until: Some(20),
        ..limit(1.0, 50.0)
    };
    let (timed, _) = paper.hand(until);
    paper.see(tick(0, 100.0));
    paper.see(tick(10, 100.0));
    paper.see(tick(10, 99.0));
    assert_eq!(paper.resting().len(), 2, "the bar isn't over");
    // Neither trades in the bar that ends it.
    let ended = paper.see(tick(20, 49.0));
    assert_eq!(super::reasons(&ended), [(one, Reason::Expired)]);
    assert_eq!(fills(&ended), [(timed, 1.0, 49.0)]);
    paper.hand(until);
    assert_eq!(why(&paper.jump(tick(21, 40.0))), [Reason::Expired]);
}

/// The row of a strategy that decided at `time`.
fn decided(time: i64, id: i64, row: Row) -> Row {
    Row {
        time,
        id: Some(id),
        ..row
    }
}

#[test]
fn a_strategys_order_fills_at_the_open_of_the_bar_after_it_decided() {
    let mut paper = Paper::new();
    let answers = paper.step(Step {
        strategy_rows: vec![decided(0, 3, order(1.0))],
        ..live([bar(10, [101.0, 102.0, 99.0, 102.0])])
    });
    let name = Name {
        strategy: true,
        time: 0,
        id: 3,
    };
    assert_eq!(fills(&answers), [(name, 1.0, 101.0)]);
    assert_eq!(answers.last().unwrap().time, 10, "dated by the bar");

    // Decided on the bar that still forms, it waits for a later step.
    let mut step = live([bar(10, [101.0, 102.0, 99.0, 98.0])]);
    step.strategy_rows = vec![decided(10, 0, order(1.0))];
    assert_eq!(fills(&paper.step(step)), []);
    assert_eq!(fills(&paper.see(tick(10, 97.0)))[0].2, 97.0);

    // One that comes late isn't filled at an open from before it.
    paper.see(tick(20, 90.0));
    paper.step(Step {
        strategy_rows: vec![decided(10, 1, order(1.0))],
        ..Step::default()
    });
    let filled = paper.see(bar(20, [90.0, 96.0, 90.0, 96.0]));
    assert_eq!(fills(&filled)[0].2, 96.0);
}

#[test]
fn a_reset_of_orders_cancels_what_a_strategy_would_buy() {
    let mut paper = Paper::new();
    paper.hold(2.0, 100.0);
    paper.hand(limit(1.0, 50.0));
    paper.step(Step {
        strategy_rows: vec![
            decided(0, 0, limit(1.0, 60.0)),
            decided(0, 1, stop(-1.0, 70.0)),
        ],
        ..Step::default()
    });
    let answers = paper.step(Step {
        strategy_reset: true,
        prices: Prices::Live(vec![tick(10, 40.0)]),
        ..Step::default()
    });
    assert_eq!(why(&answers), [Reason::Reset]);
    let sizes: Vec<_> = fills(&answers).iter().map(|fill| fill.1).collect();
    assert_eq!(sizes, [1.0, -1.0], "the one by hand and the stop");
    assert_eq!(paper.account.open_orders(), []);
}

#[test]
fn an_order_that_rests_until_cancelled_outlives_any_bar() {
    let mut paper = Paper::new();
    paper.hand(limit(1.0, 50.0));
    paper.see(tick(UNTIL_CANCELLED, 100.0));
    assert_eq!(paper.resting().len(), 1);
}
