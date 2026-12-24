//! Tests of placing, replacing and cancelling, and of the cash.

use super::{
    MAX_AT_ONE_TIME, MAX_RESTING, Paper, ROOM_TO_SELL, by_hand_at, fills, limit, order, reasons,
    stop, stop_of, tick, why,
};
use crate::account::{Account, Reason, Step};
use crate::{Costs, Market, Name, Row};

#[test]
fn a_row_by_hand_is_answered_in_its_step() {
    let mut paper = Paper::new();
    let (name, answers) = paper.hand(limit(2.0, 90.0));
    let [answer] = answers[..] else {
        panic!("one answer: {answers:?}");
    };
    assert_eq!((answer.name, answer.time), (name, paper.now));
    assert_eq!((answer.quantity, answer.remaining), (0.0, 2.0));
    assert_eq!((answer.price, answer.reason), (None, None));

    let cancel = Row {
        cancels: Some(name.time),
        ..Row::default()
    };
    let (_, answers) = paper.hand(cancel);
    assert_eq!(reasons(&answers), [(name, Reason::Cancelled)]);
    assert_eq!(answers[0].remaining, 0.0);
    assert_eq!(paper.hand(cancel).1, [], "it doesn't rest any more");
}

#[test]
fn a_row_that_cannot_be_an_order_is_refused_with_the_reason() {
    let nan = Some(f64::NAN);
    let cases = [
        ("no number", order(f64::NAN), Reason::Invalid),
        ("endless", order(f64::INFINITY), Reason::Invalid),
        ("limit of 0", limit(1.0, 0.0), Reason::Invalid),
        ("limit under a step", limit(1.0, 0.001), Reason::Invalid),
        ("stop below 0", stop(1.0, -5.0), Reason::Invalid),
        (
            "stop-loss that isn't one",
            Row {
                stop_loss: nan,
                ..order(1.0)
            },
            Reason::Invalid,
        ),
        (
            "a buy that closes",
            Row {
                closes: true,
                ..order(1.0)
            },
            Reason::Invalid,
        ),
        (
            "an id of the broker's",
            Row {
                id: Some(1 << 32),
                ..order(1.0)
            },
            Reason::Invalid,
        ),
        (
            "an id below 0",
            Row {
                id: Some(-1),
                ..order(1.0)
            },
            Reason::Invalid,
        ),
        ("too small", order(0.0099), Reason::TooSmall),
        ("too large", limit(8e12, 0.01), Reason::NoCash),
        ("too dear", limit(10.001, 100.0), Reason::NoCash),
        ("nothing held", order(-1.0), Reason::NothingFree),
        (
            "nothing to replace",
            Row {
                replaces: Some(77),
                ..order(1.0)
            },
            Reason::Gone,
        ),
    ];
    for (case, row, reason) in cases {
        let mut paper = Paper::new();
        let (_, answers) = paper.hand(row);
        assert_eq!(why(&answers), [reason], "{case}");
        assert_eq!((answers[0].quantity, answers[0].remaining), (0.0, 0.0));
        assert_eq!(paper.account.open_orders(), [], "{case}");
        assert_eq!(paper.account.standing().free_cash, 1_000.0, "{case}");
    }
}

#[test]
fn a_stop_loss_is_for_a_buy_and_below_its_price() {
    let cases = [
        ("below the limit", limit(1.0, 90.0), 89.99, true),
        ("at the limit", limit(1.0, 90.0), 90.0, false),
        ("below the stop", stop(1.0, 110.0), 109.0, true),
        ("over the stop", stop(1.0, 110.0), 111.0, false),
        ("of a market order", order(1.0), 99.99, true),
        (
            "of a market order at the last price",
            order(1.0),
            100.0,
            false,
        ),
        ("of a market order over it", order(1.0), 200.0, false),
        ("of a sale", order(-1.0), 80.0, false),
    ];
    for (case, row, stop_loss, is_taken) in cases {
        let mut paper = Paper::new();
        paper.hold(1.0, 100.0);
        let row = Row {
            stop_loss: Some(stop_loss),
            ..row
        };
        let refused = why(&paper.hand(row).1) == [Reason::Invalid];
        assert_eq!(refused, !is_taken, "{case}");
    }
}

#[test]
fn a_row_without_an_id_or_a_size_is_no_order() {
    let mut paper = Paper::new();
    for quantity in [None, Some(0.0)] {
        let row = Row {
            quantity,
            ..order(1.0)
        };
        assert_eq!(paper.hand(row).1, []);
    }
    let step = Step {
        hand_rows: vec![order(1.0)],
        ..Step::default()
    };
    assert_eq!(paper.step(step), []);
}

/// Rows in one step.
fn rows(rows: Vec<Row>) -> Step {
    Step {
        hand_rows: rows,
        ..Step::default()
    }
}

#[test]
fn a_name_seen_before_is_skipped_and_an_earlier_row_is_refused() {
    let mut paper = Paper::new();
    let at = |time, id| Row {
        time,
        id: Some(id),
        ..limit(1.0, 90.0)
    };
    let answers = paper.step(rows(vec![at(50, 0), at(50, 0), at(50, 1)]));
    assert_eq!((answers.len(), why(&answers)), (2, vec![]));
    let answers = paper.step(rows(vec![at(50, 1), at(49, 0), at(51, 0)]));
    assert_eq!(reasons(&answers), [(by_hand_at(49), Reason::Late)]);
    assert_eq!(paper.resting().len(), 3);
    // The same name from a strategy is another order.
    let step = Step {
        strategy_rows: vec![at(50, 0)],
        ..Step::default()
    };
    assert_eq!(why(&paper.step(step)), []);
}

#[test]
fn an_old_row_never_ends_an_order_that_rests() {
    let mut paper = Paper::new();
    let send = |paper: &mut Paper, time| {
        let row = Row {
            time,
            id: Some(1),
            ..limit(1.0, 90.0)
        };
        let step = Step {
            strategy_rows: vec![row],
            ..Step::default()
        };
        why(&paper.step(step))
    };
    assert_eq!(send(&mut paper, 1), []);
    assert_eq!(send(&mut paper, 2), []);
    assert_eq!(send(&mut paper, 1), [], "it rests, so nothing is said");
    assert_eq!(paper.resting().len(), 2);
    assert_eq!(send(&mut paper, 0), [Reason::Late], "a strategy's too");
}

#[test]
fn a_strategy_cancels_only_its_own() {
    let mut paper = Paper::new();
    let (hand, _) = paper.hand(limit(1.0, 90.0));
    let row = |cancels| Row {
        time: hand.time,
        id: Some(0),
        cancels,
        ..limit(1.0, 80.0)
    };
    let step = |row| Step {
        strategy_rows: vec![row],
        ..Step::default()
    };
    assert_eq!(why(&paper.step(step(row(Some(hand.time))))), []);
    assert_eq!(why(&paper.step(step(row(None)))), []);
    assert_eq!(paper.resting().len(), 2);
    // Whatever the column says that only rows by hand have.
    let cancelled = paper.step(step(row(Some(hand.time))));
    assert_eq!(why(&cancelled), [Reason::Cancelled]);
    assert!(cancelled[0].name.strategy);
    assert_eq!(paper.resting(), [(hand, 1.0)]);
}

#[test]
fn a_limit_filled_at_its_own_price_has_no_slippage() {
    let mut paper = Paper::with(0, 100_000);
    let (buy, _) = paper.hand(limit(1.0, 95.0));
    let filled = paper.see(super::bar(10, [100.0, 100.0, 94.0, 100.0]));
    assert_eq!(fills(&filled), [(buy, 1.0, 95.0)]);
    let (sale, _) = paper.hand(limit(-1.0, 104.0));
    let filled = paper.see(super::bar(20, [100.0, 105.0, 100.0, 100.0]));
    assert_eq!(fills(&filled), [(sale, -1.0, 104.0)]);
}

#[test]
fn getting_out_works_when_no_more_orders_to_buy_may_rest() {
    let mut paper = Paper::new();
    paper.hold(5.0, 100.0);
    let mut last = Vec::new();
    for _ in 0..=MAX_RESTING {
        last = why(&paper.hand(limit(0.01, 1.0)).1);
    }
    assert_eq!(last, [Reason::TooMany]);
    // A replacement adds none, so it needs no room.
    paper.hand(limit(-0.01, 200.0));
    let replacing = Row {
        replaces: Some(paper.resting()[0].0.time),
        ..limit(0.01, 2.0)
    };
    assert_eq!(why(&paper.hand(replacing).1), [Reason::Replaced]);
    let sale = paper.resting()[MAX_RESTING - 1];
    paper.hand(Row {
        cancels: Some(sale.0.time),
        ..Row::default()
    });
    assert_eq!(sale.1, -0.01);
    // Sales that may rest have room of their own, and one at the market has more.
    let mut taken = 0;
    for _ in 0..=ROOM_TO_SELL {
        last = why(&paper.hand(limit(-0.01, 200.0)).1);
        taken += usize::from(last.is_empty());
    }
    assert_eq!(last, [Reason::TooMany]);
    assert_eq!(taken, ROOM_TO_SELL);
    let mut taken = 0;
    for _ in 0..=ROOM_TO_SELL {
        last = why(&paper.hand(order(-0.09)).1);
        taken += usize::from(last.is_empty());
    }
    assert_eq!(last, [Reason::TooMany]);
    assert_eq!(taken, ROOM_TO_SELL);
    paper.see(tick(0, 100.0));
    let (sale, answers) = paper.hand(order(-5.0));
    assert_eq!(why(&answers), [Reason::CutToFree]);
    assert_eq!(fills(&paper.see(tick(0, 100.0))), [(sale, -0.5, 100.0)]);
}

#[test]
fn as_many_orders_rest_as_a_saved_account_has_room_for() {
    let mut paper = Paper::new();
    for _ in 0..MAX_RESTING {
        assert_eq!(why(&paper.hand(limit(0.01, 1.0)).1), []);
    }
    assert_eq!(why(&paper.hand(limit(0.01, 1.0)).1), [Reason::TooMany]);
    let replacing = Row {
        replaces: Some(paper.resting()[0].0.time),
        ..limit(0.01, 2.0)
    };
    assert_eq!(why(&paper.hand(replacing).1), [Reason::Replaced]);

    // Nor are more names of one time kept, and a later time has room again.
    let mut paper = Paper::new();
    let at = |time, id| Row {
        time,
        id: Some(id),
        ..order(0.001)
    };
    let many = i64::try_from(MAX_AT_ONE_TIME).unwrap();
    let answers = paper.step(rows((0..=many).map(|id| at(50, id)).collect()));
    assert_eq!(
        why(&answers)[MAX_AT_ONE_TIME - 1..],
        [Reason::TooSmall, Reason::TooMany]
    );
    assert_eq!(why(&paper.step(rows(vec![at(51, 0)]))), [Reason::TooSmall]);
}

#[test]
fn a_replacement_takes_the_place_of_a_resting_order_in_one_step() {
    let mut paper = Paper::new();
    let (old, _) = paper.hand(limit(10.0, 100.0));
    let row = Row {
        replaces: Some(old.time),
        ..limit(11.0, 90.0)
    };
    let (new, answers) = paper.hand(row);
    assert_eq!(reasons(&answers), [(old, Reason::Replaced)]);
    assert_eq!((answers[0].name, answers[1].name), (old, new));
    assert_eq!(
        paper.resting(),
        [(new, 11.0)],
        "the cash of the old one is free"
    );
}

#[test]
fn a_replacement_that_is_refused_leaves_the_old_order_where_it_was() {
    let mut paper = Paper::new();
    paper.hold(1.0, 100.0);
    let (old, _) = paper.hand(limit(5.0, 90.0));
    let (other, _) = paper.hand(limit(1.0, 80.0));
    let before = paper.account.open_orders();
    let change = |row| Row {
        replaces: Some(old.time),
        ..row
    };
    let cases = [
        (change(limit(50.0, 90.0)), Reason::NoCash),
        (change(limit(-1.0, 120.0)), Reason::Invalid),
        (change(limit(0.001, 90.0)), Reason::TooSmall),
    ];
    for (row, reason) in cases {
        let (name, answers) = paper.hand(row);
        assert_eq!(reasons(&answers), [(name, reason)]);
        assert_eq!(paper.account.open_orders(), before);
    }
    assert_eq!(paper.resting()[1].0, other);
}

#[test]
fn an_order_that_ended_cannot_be_replaced() {
    let mut paper = Paper::new();
    let (name, _) = paper.hand(order(1.0));
    paper.see(tick(0, 100.0));
    let row = Row {
        replaces: Some(name.time),
        ..limit(1.0, 90.0)
    };
    assert_eq!(why(&paper.hand(row).1), [Reason::Gone]);
    assert_eq!(paper.position(), 1.0, "nothing more is bought");
}

#[test]
fn a_strategys_order_can_be_cancelled_by_hand_and_not_replaced() {
    let mut paper = Paper::new();
    let step = Step {
        strategy_rows: vec![Row {
            time: 3,
            id: Some(4),
            ..limit(1.0, 90.0)
        }],
        ..Step::default()
    };
    paper.step(step);
    let row = Row {
        id: Some(4),
        strategy: true,
        ..Row::default()
    };
    let replacing = Row {
        replaces: Some(3),
        ..limit(1.0, 80.0)
    };
    assert_eq!(
        why(&paper
            .hand(Row {
                id: Some(4),
                ..replacing
            })
            .1),
        [Reason::Gone]
    );
    let (_, answers) = paper.hand(Row {
        cancels: Some(3),
        ..row
    });
    let name = Name {
        strategy: true,
        time: 3,
        id: 4,
    };
    assert_eq!(reasons(&answers), [(name, Reason::Cancelled)]);
}

#[test]
fn a_resting_buy_claims_its_cash_with_the_fee() {
    // 990 and 1 % of it.
    let mut paper = Paper::with(10_000, 0);
    paper.hand(limit(9.9, 100.0));
    let standing = paper.account.standing();
    assert_eq!((standing.cash, standing.free_cash), (1_000.0, 0.1));
    assert_eq!(why(&paper.hand(limit(0.1, 1.0)).1), [Reason::NoCash]);
    assert_eq!(why(&paper.hand(limit(0.099, 1.0)).1), []);
}

#[test]
fn a_fee_rounds_against_the_user_and_slippage_makes_a_price_worse() {
    let mut paper = Paper::with(1, 1_000);
    let (name, _) = paper.hand(order(0.011));
    let bought = paper.see(tick(0, 100.0));
    assert_eq!(fills(&bought), [(name, 0.011, 100.1)]);
    // 1.1011 at a millionth is 0.0000011011, in steps of 0.00001.
    assert_eq!(bought[0].fee, 0.000_01);
    let (name, _) = paper.hand(order(-0.011));
    let sold = paper.see(tick(0, 100.0));
    assert_eq!(fills(&sold), [(name, -0.011, 99.9)]);
    assert_eq!(sold[0].fee, 0.000_01);
    let expected = 1_000.0 - 1.1011 + 1.0989 - 0.000_02;
    assert!((paper.account.standing().cash - expected).abs() < 1e-9);
}

#[test]
fn slippage_never_passes_a_limit() {
    let mut paper = Paper::with(0, 100_000);
    let (buy, _) = paper.hand(limit(1.0, 95.0));
    assert_eq!(fills(&paper.see(tick(0, 94.0))), [(buy, 1.0, 95.0)]);
    let (sale, _) = paper.hand(limit(-1.0, 99.0));
    assert_eq!(fills(&paper.see(tick(0, 100.0))), [(sale, -1.0, 99.0)]);
}

#[test]
fn a_buy_that_got_too_dear_shows_the_size_it_really_has() {
    let mut paper = Paper::new();
    let row = Row {
        stop_loss: Some(50.0),
        ..order(10.0)
    };
    let (name, _) = paper.hand(row);
    let answers = paper.see(tick(0, 125.0));
    let bought = answers[0];
    assert_eq!(
        (bought.name, bought.quantity, bought.remaining),
        (name, 8.0, 0.0)
    );
    assert_eq!(bought.reason, Some(Reason::CutToCash));
    assert_eq!(paper.resting(), [(stop_of(name), -8.0)], "the stop too");
    let standing = paper.account.standing();
    assert_eq!((standing.position, standing.cash), (8.0, 0.0));

    // Nothing is bought if that is less than the smallest order.
    let mut paper = Paper::new();
    let (name, _) = paper.hand(limit(9.99, 100.0));
    paper.hand(stop(0.01, 100.0));
    let answers = paper.see(tick(10, 120.0));
    assert_eq!(why(&answers), [Reason::NoCash]);
    assert_eq!(
        paper.resting(),
        [(name, 9.99)],
        "whose cash it doesn't take"
    );
}

#[test]
fn a_market_order_needs_a_price_to_count_with() {
    let market = Market::new(2, 3, None).unwrap();
    let mut account = Account::new(market, Costs::default(), 1_000.0).unwrap();
    let step = rows(vec![Row {
        time: 1,
        id: Some(0),
        ..order(1.0)
    }]);
    assert_eq!(why(&account.step(&step)), [Reason::NoPrice]);
}

#[test]
fn new_costs_are_for_new_orders() {
    let mut paper = Paper::new();
    paper.hand(limit(10.0, 100.0));
    paper.account.set_costs(Costs::new(500_000, 0).unwrap());
    assert_eq!(paper.account.standing().free_cash, 0.0);
    let filled = paper.see(tick(0, 50.0));
    assert_eq!((fills(&filled)[0].1, filled[0].fee), (10.0, 0.0));
    paper.hand(order(-1.0));
    assert_eq!(paper.see(tick(0, 50.0))[0].fee, 25.0);
}

#[test]
fn the_profit_counts_the_coins_at_the_last_closing_price() {
    let mut paper = Paper::new();
    paper.hold(2.0, 100.0);
    let pnl = |paper: &Paper| paper.account.standing().pnl;
    paper.see(tick(0, 110.009));
    assert_eq!(
        pnl(&paper),
        Some(20.0),
        "a price between two steps counts less"
    );
    // A bar without one leaves it.
    paper.see(crate::Bar {
        close: None,
        ..tick(0, 90.0)
    });
    assert_eq!(pnl(&paper), Some(20.0));
    paper.hand(order(-2.0));
    paper.see(tick(0, 95.0));
    assert_eq!(pnl(&paper), Some(-10.0));
}

#[test]
fn the_average_is_what_the_coins_held_cost() {
    let mut paper = Paper::with(10_000, 0);
    let average = |paper: &Paper| paper.account.standing().average;
    assert_eq!(average(&paper), None);
    let mut trade = |size, price| {
        paper.hand(order(size));
        paper.see(tick(0, price));
        average(&paper)
    };
    assert_eq!(trade(1.0, 100.0), Some(100.0), "before the fee");
    assert_eq!(trade(1.0, 110.0), Some(105.0));
    // A sale leaves it as it is, at any price.
    assert_eq!(trade(-1.5, 200.0), Some(105.0));
    assert_eq!(trade(0.5, 95.0), Some(100.0));
    assert_eq!(trade(-1.0, 50.0), None);
    assert_eq!(trade(1.0, 60.1), Some(60.1), "it starts over");
    // Between two price steps.
    let uneven = trade(2.0, 60.2).unwrap();
    assert!((uneven - 180.5 / 3.0).abs() < 1e-9, "{uneven}");
}

#[test]
fn an_answer_has_what_its_order_asked_for() {
    let mut paper = Paper::new();
    let asked = |answers: &[crate::Answer]| {
        let asked = answers
            .iter()
            .map(|answer| (answer.limit, answer.stop, answer.closes));
        asked.collect::<Vec<_>>()
    };
    let both = |size| Row {
        stop: Some(100.0),
        ..limit(size, 101.0)
    };
    let buy = (Some(101.0), Some(100.0), false);
    assert_eq!(asked(&paper.hand(both(1.0)).1), [buy]);
    assert_eq!(asked(&paper.see(tick(0, 100.5))), [buy]);
    let sale = (Some(101.0), Some(100.0), true);
    let (name, _) = paper.hand(both(-1.0));
    let cancel = Row {
        cancels: Some(name.time),
        ..Row::default()
    };
    assert_eq!(asked(&paper.hand(cancel).1), [sale]);
    // And one that is refused what its row had, if that is a number.
    assert_eq!(asked(&paper.hand(both(-0.001)).1), [sale]);
    assert_eq!(asked(&paper.hand(both(0.001)).1), [buy]);
    let (_, refused) = paper.hand(stop(-1.0, f64::NAN));
    assert_eq!(why(&refused), [Reason::Invalid]);
    assert_eq!(asked(&refused), [(None, None, true)]);
}

#[test]
fn only_the_names_that_can_come_again_are_kept() {
    let mut paper = Paper::new();
    // Two at one time, of which one ended at once. The stop of the other can't get its name.
    let first = Row {
        time: 1,
        id: Some(0),
        stop_loss: Some(1.0),
        ..limit(1.0, 2.0)
    };
    let ended = Row {
        id: Some(1),
        ..order(0.001)
    };
    paper.step(rows(vec![first, Row { time: 1, ..ended }]));
    let first = by_hand_at(1);
    for _ in 0..20 {
        paper.hand(order(0.001));
    }
    let last = by_hand_at(paper.now);
    assert_eq!(
        Vec::from_iter(&paper.account.by_hand.names),
        [&first, &last]
    );
}

#[test]
fn an_answer_is_never_dated_before_the_last_one() {
    let mut paper = Paper::new();
    paper.now = 100;
    paper.hand(limit(1.0, 90.0));
    paper.now = 50;
    let answers = paper.see(tick(0, 90.0));
    assert_eq!(answers[0].time, 101);
}

#[test]
fn an_account_can_hold_only_what_it_can_count() {
    let market = Market::new(0, 3, None).unwrap();
    let mut account = Account::new(market, Costs::default(), 1e12).unwrap();
    let buy = |time, size| Row {
        time,
        id: Some(0),
        ..limit(size, 1.0)
    };
    let first = rows(vec![buy(1, 5e11), buy(2, 5e11)]);
    assert_eq!(why(&account.step(&first)), []);
    let market = Market::new(12, 3, None).unwrap();
    let mut account = Account::new(market, Costs::default(), 1e12).unwrap();
    let cheap = |time| Row {
        limit: Some(0.01),
        ..buy(time, 5e12)
    };
    let both = rows(vec![cheap(1), cheap(2)]);
    assert_eq!(why(&account.clone().step(&both)), [Reason::TooLarge]);
    let the_rest = |time, size| Row {
        limit: Some(0.01),
        ..buy(time, size)
    };
    let up_to_the_most = rows(vec![cheap(1), the_rest(2, 4e12), the_rest(3, 0.001)]);
    let refused = [(by_hand_at(3), Reason::TooLarge)];
    assert_eq!(reasons(&account.step(&up_to_the_most)), refused);
}

#[test]
fn an_answer_keeps_the_size_its_order_was_placed_with() {
    let asked = |answers: &[crate::Answer]| {
        let asked = answers
            .iter()
            .map(|answer| (answer.asked, answer.quantity, answer.reason));
        asked.collect::<Vec<_>>()
    };
    let mut paper = Paper::new();
    // It counts with 100, and the cash pays for five at 200. A part of a step isn't placed.
    paper.hand(Row {
        stop_loss: Some(50.0),
        ..order(9.0001)
    });
    assert_eq!(
        asked(&paper.see(tick(0, 200.0))),
        [
            (Some(9.0), 5.0, Some(Reason::CutToCash)),
            (Some(-5.0), 0.0, None)
        ],
        "its stop has the size that filled"
    );
    // Cut down to what is held, replaced, and cancelled.
    let (sale, answers) = paper.hand(limit(-20.0, 300.0));
    let cut = (Some(-20.0), 0.0, Some(Reason::NothingFree));
    assert_eq!(asked(&answers), [cut], "the stop has them all");
    let stop = paper.resting()[0].0;
    paper.hand(cancel_of(stop));
    assert_ne!(sale, stop);
    let (sale, answers) = paper.hand(limit(-20.0, 300.0));
    assert_eq!(
        asked(&answers),
        [(Some(-20.0), 0.0, Some(Reason::CutToFree))]
    );
    let (sale, answers) = paper.hand(Row {
        replaces: Some(sale.time),
        ..limit(-3.0, 300.0)
    });
    assert_eq!(
        asked(&answers),
        [
            (Some(-20.0), 0.0, Some(Reason::Replaced)),
            (Some(-3.0), 0.0, None)
        ]
    );
    let (_, answers) = paper.hand(cancel_of(sale));
    assert_eq!(
        asked(&answers),
        [(Some(-3.0), 0.0, Some(Reason::Cancelled))]
    );
    // One that is refused has what its row asked for, if that is a number.
    for (size, kept, reason) in [
        (0.0004, Some(0.0004), Reason::TooSmall),
        (-0.0004, Some(-0.0004), Reason::TooSmall),
        (f64::NAN, None, Reason::Invalid),
        (f64::NEG_INFINITY, None, Reason::Invalid),
    ] {
        let (_, answers) = paper.hand(order(size));
        assert_eq!(asked(&answers), [(kept, 0.0, Some(reason))]);
        assert_eq!(answers[0].closes, kept.is_some_and(|size| size < 0.0));
    }
}

/// A row that cancels the order by hand called `name`.
fn cancel_of(name: Name) -> Row {
    Row {
        id: Some(name.id),
        cancels: Some(name.time),
        ..Row::default()
    }
}
