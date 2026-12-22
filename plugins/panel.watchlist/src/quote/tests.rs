use achart_sdk::core::{Column, ColumnValues, Dataset, Precision, Timestamp};

use super::{DAY_NANOS, Quote, Trend, change, grouped, quote_of, sampled_decimals};

const HOUR: i64 = DAY_NANOS / 24;

/// Bars that close at each of `closes`, opening at each time in hours.
fn bars(closes: &[(i64, f64)], precision: Precision) -> Dataset {
    let times = closes.iter().map(|&(hour, _)| Timestamp(hour * HOUR));
    let mut close = Column::new(
        "close",
        ColumnValues::F64(closes.iter().map(|&(_, close)| close).collect()),
    );
    close.meta.precision = precision;
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times.collect())),
            close,
        ],
        Some("time"),
    )
    .unwrap()
}

fn quote(price: &str, change: &str, trend: Trend) -> Quote {
    Quote {
        price: price.into(),
        change: change.into(),
        trend,
        due: None,
    }
}

/// The quote of `bars` without when its next bar is late, which has a test of its own.
fn undated(bars: &Dataset) -> Option<Quote> {
    quote_of(bars).map(|quote| Quote { due: None, ..quote })
}

#[test]
fn a_change_is_from_a_bar_one_to_two_days_before() {
    let two = Precision::Decimals(2);
    for (case, closes, expected) in [
        (
            "the bar exactly a day before counts",
            vec![(0, 100.0), (1, 50.0), (24, 110.0)],
            quote("110.00", "+10.00%", Trend::Up),
        ),
        (
            "a bar an hour short of a day doesn't",
            vec![(0, 200.0), (2, 50.0), (25, 150.0)],
            quote("150.00", "\u{2212}25.00%", Trend::Down),
        ),
        (
            "a bar a moment under two days before still counts",
            vec![(1, 100.0), (48, 101.0)],
            quote("101.00", "+1.00%", Trend::Up),
        ),
        (
            "one two days before, as after a weekend, is too old",
            vec![(0, 100.0), (48, 101.0)],
            quote("101.00", "\u{2013}", Trend::Flat),
        ),
        (
            "bars that don't reach a day back have no change",
            vec![(1, 100.0), (24, 110.0)],
            quote("110.00", "\u{2013}", Trend::Flat),
        ),
    ] {
        assert_eq!(undated(&bars(&closes, two)), Some(expected), "{case}");
    }
}

#[test]
fn a_close_that_isnt_a_number_is_passed_over() {
    let closes = [(0, 100.0), (1, f64::NAN), (25, 120.0), (26, f64::INFINITY)];
    assert_eq!(
        undated(&bars(&closes, Precision::Decimals(0))),
        Some(quote("120", "+20.00%", Trend::Up)),
        "the last finite close, from the last finite one a day before it"
    );
    assert_eq!(quote_of(&bars(&[], Precision::Auto)), None, "no bars");
    assert_eq!(
        quote_of(&bars(&[(0, f64::NAN)], Precision::Auto)),
        None,
        "no close"
    );
}

#[test]
fn rows_without_a_close_or_a_time_give_no_quote() {
    let unkeyed = Dataset::new(
        vec![Column::new("close", ColumnValues::F64(vec![1.0]))],
        None,
    )
    .unwrap();
    assert_eq!(quote_of(&unkeyed), None, "no time");
    let whole = Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(vec![Timestamp(0)])),
            Column::new("close", ColumnValues::I64(vec![1])),
        ],
        Some("time"),
    )
    .unwrap();
    assert_eq!(quote_of(&whole), None, "a close that isn't f64");
}

#[test]
fn a_change_names_its_way_unless_it_rounds_to_nothing() {
    for (price, reference, text, trend) in [
        (101.0, 100.0, "+1.00%", Trend::Up),
        (99.0, 100.0, "\u{2212}1.00%", Trend::Down),
        (100.0, 100.0, "0.00%", Trend::Flat),
        (100.004, 100.0, "0.00%", Trend::Flat),
        (99.996, 100.0, "0.00%", Trend::Flat),
        (100.006, 100.0, "+0.01%", Trend::Up),
        (5.0, 0.0, "\u{2013}", Trend::Flat),
    ] {
        assert_eq!(
            change(price, reference),
            (text.into(), trend),
            "{price} from {reference}"
        );
    }
}

#[test]
fn a_price_without_a_precision_keeps_the_decimals_its_latest_closes_need() {
    assert_eq!(sampled_decimals(&[1.5, 2.0]), 1, "the last digit went to 0");
    assert_eq!(sampled_decimals(&[2.0, 3.0]), 0, "whole prices");
    assert_eq!(sampled_decimals(&[f64::NAN, 1.25]), 2, "NaN has none");
    assert_eq!(sampled_decimals(&[]), 0, "no closes");
    assert_eq!(sampled_decimals(&[1e-12]), 10, "at most ten");
    let mut closes = vec![1.125];
    closes.extend([2.0; 49]);
    assert_eq!(sampled_decimals(&closes), 3, "the 50th from the end counts");
    closes.push(2.0);
    assert_eq!(sampled_decimals(&closes), 0, "the 51st doesn't");
}

#[test]
fn a_price_groups_its_thousands() {
    for (price, decimals, text) in [
        (0.0, 2, "0.00"),
        (999.0, 0, "999"),
        (1_000.0, 0, "1,000"),
        (96_631.9, 1, "96,631.9"),
        (1_234_567.891, 2, "1,234,567.89"),
        (-1_234.5, 1, "\u{2212}1,234.5"),
    ] {
        assert_eq!(grouped(price, decimals), text, "{price}");
    }
}

#[test]
fn a_price_is_old_once_a_whole_interval_passed_without_a_bar() {
    let due = |hours: &[i64]| {
        let closes: Vec<_> = hours.iter().map(|&hour| (hour, 1.0)).collect();
        quote_of(&bars(&closes, Precision::Auto)).unwrap().due
    };
    let minute = HOUR / 60;
    let late = |hours: i64| Some(Timestamp(hours * HOUR + minute));
    assert_eq!(due(&[0, 1, 2]), late(4), "hourly bars");
    assert_eq!(due(&[0, 24]), late(72), "daily bars");
    assert_eq!(due(&[0, 1, 9]), late(11), "a gap isn't the interval");
    assert_eq!(due(&[3]), None, "one bar tells no interval");
    // Only the latest ten count: an old burst doesn't.
    let mut hours = vec![0, 1];
    hours.extend((1..=10).map(|bar| bar * 4));
    assert_eq!(due(&hours), late(48));

    let quote = quote_of(&bars(&[(0, 1.0), (1, 1.0)], Precision::Auto)).unwrap();
    let due = quote.due.unwrap();
    assert!(!quote.is_old(due));
    assert!(quote.is_old(Timestamp(due.0 + 1)));
}
