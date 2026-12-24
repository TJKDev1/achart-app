//! Tests of the datasets. The node's tests check the columns in a graph.

use achart_sdk::core::{
    Change, Column, ColumnMeta, ColumnValues, Dataset, Input, Precision, Timestamp, Validity,
};
use achart_trading::reason;

use super::{Bars, Fill, Known, Log, decimals_of, market, open_orders, position, sent};
use crate::keeper::Sent;
use crate::{Bar, Market, Name, OpenOrder, Prices, Row, Standing, Time};

fn number(name: &str, values: &[f64]) -> Column {
    Column::new(name, ColumnValues::F64(values.to_vec()))
}

fn time(values: &[Time]) -> Column {
    let times = values.iter().copied().map(Timestamp).collect();
    Column::new("time", ColumnValues::Timestamp(times))
}

fn rows(columns: Vec<Column>) -> Dataset {
    Dataset::new(columns, Some("time")).unwrap()
}

/// Bars at these times, whose prices are the times.
fn bars(times: &[i32], precision: Precision) -> Dataset {
    let prices: Vec<_> = times.iter().copied().map(f64::from).collect();
    let price = |name| Column {
        meta: ColumnMeta {
            precision,
            ..ColumnMeta::default()
        },
        ..number(name, &prices)
    };
    let times: Vec<_> = times.iter().copied().map(Time::from).collect();
    rows(vec![
        time(&times),
        price("open"),
        price("high"),
        price("low"),
        price("close"),
    ])
}

fn flat(time: i32) -> Bar {
    let price = Some(f64::from(time));
    Bar {
        time: time.into(),
        open: price,
        high: price,
        low: price,
        close: price,
    }
}

#[test]
fn the_decimals_of_a_step_are_the_fewest_that_write_it() {
    for (step, decimals) in [
        (1.0, Some(0)),
        (10.0, Some(0)),
        (0.5, Some(1)),
        (0.1, Some(1)),
        (0.05, Some(2)),
        (0.000_1, Some(4)),
        (1e-8, Some(8)),
        (1e-10, Some(10)),
        (1e-12, Some(12)),
        (1e-13, None),
        (0.0, None),
        (-0.1, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ] {
        assert_eq!(decimals_of(step), decimals, "{step}");
    }
    let every = (0..=12).map(|decimals| decimals_of(1.0 / crate::amounts::power(decimals)));
    assert_eq!(
        every.collect::<Vec<_>>(),
        (0..=12).map(Some).collect::<Vec<_>>()
    );
}

/// Terms with one value for each of the three columns a source knows.
fn terms(of: &[[Option<f64>; 3]]) -> Dataset {
    let column = |index: usize, name| {
        let values = of.iter().map(|row| row[index]);
        let valid = Validity::from_bools(values.clone().map(|value| value.is_some()));
        let values = values.map(Option::unwrap_or_default).collect();
        Column::with_validity(name, ColumnValues::F64(values), valid)
    };
    rows(vec![
        time(&vec![1; of.len()]),
        column(0, "min_size"),
        column(1, "size_step"),
        column(2, "price_step"),
    ])
}

#[test]
fn the_market_is_what_the_source_says_and_else_what_the_bars_show() {
    let two = bars(&[1], Precision::Decimals(2));
    let none = terms(&[]);
    let some = |price, size, smallest| Known::Market(Market::new(price, size, smallest).unwrap());
    assert_eq!(market(&two, &none, false), some(2, 8, None));
    assert_eq!(
        market(&two, &none, true),
        Known::Nothing,
        "it isn't guessed"
    );
    let auto = bars(&[1], Precision::Auto);
    assert_eq!(market(&auto, &none, false), some(8, 8, None));
    let fine = bars(&[1], Precision::Decimals(20));
    assert_eq!(market(&fine, &none, false), some(12, 8, None));
    let empty = bars(&[], Precision::Decimals(2));
    assert_eq!(market(&empty, &none, false), Known::Nothing);

    let known = terms(&[
        [Some(9.0), Some(1.0), Some(1.0)],
        [Some(0.002), Some(0.000_1), Some(0.1)],
    ]);
    let expected = some(1, 4, Some(0.002));
    for bars in [&two, &empty] {
        for has_terms in [false, true] {
            assert_eq!(market(bars, &known, has_terms), expected, "the newest row");
        }
    }
    let no_price = terms(&[[None, Some(0.001), None]]);
    assert_eq!(market(&two, &no_price, true), some(2, 3, None));
    assert_eq!(market(&empty, &no_price, true), Known::Nothing);
    let nan = Some(f64::NAN);
    let unknown = terms(&[[nan, Some(0.001), nan]]);
    assert_eq!(market(&two, &unknown, true), some(2, 3, None));
    for size in [None, nan] {
        let no_size = terms(&[[Some(1.0), size, Some(0.1)]]);
        assert_eq!(market(&two, &no_size, true), Known::Nothing);
    }
}

/// Kraken takes one exit, and the ticket offers what the broker's own terms say.
#[test]
fn a_source_says_how_many_exits_its_market_takes() {
    let two = bars(&[1], Precision::Decimals(2));
    let says = |exits: Option<i64>| {
        let mut columns = terms(&[[None, Some(0.001), Some(0.1)]]).columns().to_vec();
        columns.extend(exits.map(|exits| Column::new("exits", ColumnValues::I64(vec![exits]))));
        let Known::Market(market) = market(&two, &rows(columns), true) else {
            panic!("its steps are known");
        };
        let own = super::terms(market, crate::Costs::default(), 1).unwrap();
        own.column("exits").unwrap().values.clone()
    };
    for (said, taken) in [
        (None, 2),
        (Some(0), 0),
        (Some(1), 1),
        (Some(2), 2),
        (Some(3), 2),
        (Some(-1), 0),
    ] {
        assert_eq!(says(said), ColumnValues::I64(vec![taken]), "{said:?}");
    }
}

/// The decimals of the bars take no wrong step's place, since the account would keep them.
#[test]
fn a_market_whose_steps_cant_be_isnt_guessed_either() {
    let two = bars(&[1], Precision::Decimals(2));
    for wrong in [
        [Some(1.0), Some(0.1), Some(1e-13)],
        [Some(1.0), Some(1e-13), Some(0.1)],
        [Some(1.0), Some(0.0), None],
        [Some(1.0), Some(0.1), Some(0.0)],
        [Some(-1.0), Some(0.1), Some(0.1)],
        [Some(1e300), Some(0.1), Some(0.1)],
    ] {
        let terms = terms(&[wrong]);
        assert_eq!(market(&two, &terms, true), Known::Unusable, "{wrong:?}");
    }
}

#[test]
fn the_bars_say_which_prices_are_news() {
    let mut seen = Bars::default();
    let mut read = |changes: &[Change], now: &[i32]| {
        let dataset = bars(now, Precision::Auto);
        let input = Input {
            dataset: &dataset,
            changes,
        };
        let read = seen.read(&input, true);
        (read, seen.newest)
    };
    let of = |times: &[i32]| bars(times, Precision::Auto);
    assert_eq!(read(&[], &[]), (Prices::None, None));
    assert_eq!(read(&[Change::Reset(of(&[]))], &[]), (Prices::None, None));
    let live = |times: &[i32]| Prices::Live(times.iter().copied().map(flat).collect());
    assert_eq!(
        read(&[Change::Append(of(&[1, 2]))], &[1, 2]),
        (live(&[1, 2]), Some(flat(2)))
    );
    assert_eq!(
        read(
            &[Change::UpdateLast(of(&[2])), Change::Append(of(&[3]))],
            &[1, 2, 3]
        ),
        (live(&[2, 3]), Some(flat(3)))
    );
    assert_eq!(read(&[], &[1, 2, 3]), (Prices::None, Some(flat(3))));
    let revise = |rows, with: &[i32]| Change::Revise {
        rows,
        with: of(with),
    };
    // Older bars, in front or in a gap, with or without a live one.
    let older = revise(0..0, &[-1, 0]);
    let now = [-1, 0, 1, 2, 3];
    assert_eq!(read(&[older], &now), (Prices::None, Some(flat(3))));
    // The last bar anew is a price, however many older ones came before it.
    let last = [revise(4..5, &[3])];
    assert_eq!(read(&last, &now), (Prices::Jump(flat(3)), Some(flat(3))));
    let inside = [revise(1..2, &[0]), Change::UpdateLast(of(&[3]))];
    assert_eq!(read(&inside, &now), (live(&[3]), Some(flat(3))));
    // The same after a change inside, and later ones after a gap.
    assert_eq!(read(&last, &now), (Prices::Jump(flat(3)), Some(flat(3))));
    let later = [revise(5..5, &[7, 8]), Change::Append(of(&[9]))];
    let now = [-1, 0, 1, 2, 3, 7, 8, 9];
    assert_eq!(read(&later, &now), (Prices::Jump(flat(9)), Some(flat(9))));
    let after = [revise(0..6, &[7])];
    assert_eq!(
        read(&after, &[7, 8, 9]),
        (Prices::None, Some(flat(9))),
        "only older ones went"
    );
    assert_eq!(
        read(&[Change::Reset(of(&[4]))], &[4]),
        (Prices::Jump(flat(4)), Some(flat(4)))
    );
}

#[test]
fn bars_of_another_market_are_never_a_price() {
    let mut seen = Bars::default();
    let mut read = |changes: &[Change], now: &[i32], ours| {
        let dataset = bars(now, Precision::Auto);
        let input = Input {
            dataset: &dataset,
            changes,
        };
        (seen.read(&input, ours), seen.newest)
    };
    let of = |times: &[i32]| bars(times, Precision::Auto);
    let nothing = (Prices::None, None);
    let reset = [Change::Reset(of(&[1, 2]))];
    assert_eq!(read(&reset, &[1, 2], false), nothing);
    let live = [Change::Append(of(&[3]))];
    assert_eq!(read(&live, &[1, 2, 3], false), nothing);
    // Once they are its own, it goes on as after a gap.
    let own = |time| (Prices::Jump(flat(time)), Some(flat(time)));
    let next = [Change::Append(of(&[4]))];
    assert_eq!(read(&next, &[1, 2, 3, 4], true), own(4));
    let last = [Change::UpdateLast(of(&[4]))];
    let price = (Prices::Live(vec![flat(4)]), Some(flat(4)));
    assert_eq!(read(&last, &[1, 2, 3, 4], true), price);
    assert_eq!(read(&last, &[1, 2, 3, 4], false), nothing);
    assert_eq!(read(&[], &[1, 2, 3, 4], true), own(4));
    // The older bars that went by are counted, so a change to the last one is still known.
    let anew = [Change::Revise {
        rows: 3..4,
        with: of(&[4]),
    }];
    assert_eq!(read(&anew, &[1, 2, 3, 4], true), own(4));
}

#[test]
fn only_what_is_appended_is_an_order() {
    let row = |time| rows(vec![super::times("time", [Some(time)].into_iter())]);
    let revise = Change::Revise {
        rows: 0..0,
        with: row(3),
    };
    let changes = [
        Change::Reset(row(1)),
        Change::Append(row(2)),
        revise,
        Change::UpdateLast(row(4)),
        Change::Append(row(5)),
    ];
    let (is_reset, orders) = sent(&changes);
    assert!(is_reset);
    // The columns that aren't there are missing in the rows.
    let bare = |time| Row {
        time,
        ..Row::default()
    };
    assert_eq!(orders, [bare(2), bare(5)]);
    let (is_reset, _) = sent(&changes[1..]);
    assert!(!is_reset);
}

fn name(strategy: bool, time: Time, id: i64) -> Name {
    Name { strategy, time, id }
}

fn resting(name: Name) -> OpenOrder {
    OpenOrder {
        name,
        remaining: 1.0,
        limit: None,
        stop: None,
        until: None,
        closes: false,
        stop_loss: None,
        take_profit: None,
        of: None,
        aside: false,
    }
}

#[test]
fn the_open_orders_are_sorted_by_their_names() {
    let names = [
        name(false, 2, 1),
        name(true, 2, 1),
        name(true, 1, 7),
        name(false, 2, 0),
        name(false, 1, 7),
    ];
    let orders = names.map(resting);
    let sorted = open_orders(&orders).unwrap();
    let (times, ids) = (sorted.column("time"), sorted.column("id"));
    let times = &times.unwrap().values;
    assert_eq!(
        times,
        &ColumnValues::Timestamp([1, 1, 2, 2, 2].map(Timestamp).into())
    );
    assert_eq!(ids.unwrap().values, ColumnValues::I64(vec![7, 7, 0, 1, 1]));
    let strategy = &sorted.column("strategy").unwrap().values;
    let expected = vec![true, false, false, true, false];
    assert_eq!(strategy, &ColumnValues::Bool(expected));
}

fn refusal(time: Time, id: i64) -> Fill {
    let row = Row {
        time,
        id: Some(id),
        quantity: Some(1.0),
        ..Row::default()
    };
    let sent = Sent::new((row, false), time);
    Fill::refusal(&sent, None, (time, reason::NO_ACCOUNT)).unwrap()
}

/// The names of what `changes` say, and whether it begins anew.
fn said(changes: &[Change]) -> Vec<(bool, Vec<i64>)> {
    let said = changes.iter().map(|change| {
        let (is_reset, rows) = match change {
            Change::Reset(rows) => (true, rows),
            Change::Append(rows) => (false, rows),
            Change::UpdateLast(_) | Change::Revise { .. } => panic!("a log only grows"),
        };
        let ColumnValues::I64(ids) = &rows.column("id").unwrap().values else {
            panic!("the ids are no numbers");
        };
        (is_reset, ids.clone())
    });
    said.collect()
}

#[test]
fn a_log_says_everything_once_and_again_when_asked() {
    let mut log = Log::default();
    assert!(log.is_silent());
    assert_eq!(said(&log.changes(false).unwrap()), [(true, vec![])]);
    assert!(!log.is_silent());
    assert_eq!(said(&log.changes(false).unwrap()), []);
    log.push(refusal(5, 1));
    log.push(refusal(3, 2));
    assert_eq!(said(&log.changes(false).unwrap()), [(false, vec![1, 2])]);
    assert_eq!(log.rows[1].time, 5, "no row is dated before the last");
    assert_eq!(said(&log.changes(true).unwrap()), [(true, vec![1, 2])]);

    // Both were in the account after all, the second under its own time.
    let history = [refusal(1, 0), refusal(5, 1), refusal(3, 2), refusal(9, 3)];
    log.add_history(history.into_iter());
    assert_eq!(
        said(&log.changes(false).unwrap()),
        [(true, vec![0, 1, 2, 3])]
    );
}

#[test]
fn an_order_that_no_account_sees_is_refused_with_all_it_asked_for() {
    let of = |row| Fill::refusal(&Sent::new((row, true), 7), None, (7, reason::NO_PRICE));
    let row = Row {
        time: 3,
        id: Some(4),
        quantity: Some(-2.0),
        limit: Some(10.0),
        stop: Some(f64::NAN),
        ..Row::default()
    };
    let fill = of(row).unwrap();
    assert_eq!((fill.time, fill.name), (7, name(true, 3, 4)));
    assert_eq!((fill.asked, fill.limit), (Some(-2.0), Some(10.0)));
    assert_eq!((fill.stop, fill.closes), (None, true));
    assert_eq!(fill.reason, Some(reason::NO_PRICE));
    let buys = Row {
        quantity: Some(2.0),
        ..row
    };
    assert!(!of(buys).unwrap().closes);
    let closes = Row {
        closes: true,
        ..buys
    };
    assert!(of(closes).unwrap().closes);
    let no_number = Row {
        quantity: Some(f64::NAN),
        ..row
    };
    let refused = of(no_number).unwrap();
    assert_eq!(
        (refused.asked, refused.closes, refused.of),
        (None, false, None)
    );
    for no_order in [
        Row { id: None, ..row },
        Row {
            quantity: None,
            ..row
        },
        Row {
            quantity: Some(0.0),
            ..row
        },
    ] {
        assert_eq!(of(no_order), None);
    }
}

#[test]
fn a_refused_stop_says_which_order_it_came_with() {
    let of = |row: Row, old: Option<&OpenOrder>| {
        let fill = Fill::refusal(&Sent::new((row, true), 7), old, (7, reason::NO_PRICE)).unwrap();
        (fill.closes, fill.of)
    };
    let new = Row {
        time: 3,
        id: Some(4),
        quantity: Some(-2.0),
        stop: Some(10.0),
        ..Row::default()
    };
    assert_eq!(of(new, None), (true, Some(3)), "its own time");
    let instead = Row {
        replaces: Some(1),
        ..new
    };
    assert_eq!(of(instead, None), (true, None), "of an order nobody knows");
    // The order it was to replace says it, whatever the row does.
    let buys = Row {
        quantity: Some(2.0),
        ..instead
    };
    let rests = resting(name(true, 1, 4));
    let stop = OpenOrder {
        closes: true,
        of: Some(2),
        ..rests
    };
    assert_eq!(of(buys, Some(&stop)), (true, Some(2)));
    assert_eq!(of(instead, Some(&rests)), (false, None));
}

#[test]
fn what_isnt_known_of_a_position_is_missing() {
    let standing = Standing {
        position: 2.0,
        free_position: 1.0,
        average: None,
        cash: 3.0,
        free_cash: 4.0,
        start: 5.0,
    };
    let row = position(&standing, 6, None).unwrap();
    let known = |name: &str| row.column(name).unwrap().is_valid(0);
    for (name, is_known) in [
        ("position", true),
        ("pnl", false),
        ("average", false),
        ("free", true),
        ("cash", true),
        ("free_cash", true),
    ] {
        assert_eq!(known(name), is_known, "{name}");
    }
}
