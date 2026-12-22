use achart_sdk::core::{Change, ColumnValues, Dataset, Precision, Timestamp};

use super::{Bars, volume_decimals};
use crate::kraken::{Bar, Decimals, Ohlc};

fn bar(time: i64, close: f64) -> Bar {
    Bar {
        time: Timestamp(time),
        open: 1.0,
        high: close.max(1.0),
        low: close.min(1.0),
        close,
        volume: 2.0,
    }
}

/// A chart's copy of the bars, kept by applying each change as the graph does.
#[derive(Default)]
struct Chart(Option<Dataset>);

impl Chart {
    fn apply(&mut self, changes: &[Change]) {
        for change in changes {
            match (&mut self.0, change) {
                (dataset @ None, Change::Reset(rows)) => *dataset = Some(rows.clone()),
                (None, other) => panic!("a first change that isn't a reset: {other:?}"),
                (Some(dataset), change) => change.apply(dataset).unwrap(),
            }
        }
    }

    fn closes(&self) -> Vec<(i64, f64)> {
        let dataset = self.0.as_ref().unwrap();
        let ColumnValues::Timestamp(times) = &dataset.column("time").unwrap().values else {
            panic!("time is a timestamp column");
        };
        let ColumnValues::F64(closes) = &dataset.column("close").unwrap().values else {
            panic!("close is an f64 column");
        };
        times
            .iter()
            .map(|time| time.0)
            .zip(closes.iter().copied())
            .collect()
    }
}

fn kinds(changes: &[Change]) -> Vec<&'static str> {
    changes
        .iter()
        .map(|change| match change {
            Change::Reset(_) => "reset",
            Change::Append(_) => "append",
            Change::UpdateLast(_) => "update_last",
            Change::Revise { .. } => "revise",
        })
        .collect()
}

#[test]
fn nothing_to_send_before_the_first_bar_unless_starting_over() {
    let mut bars = Bars::default();
    assert!(bars.take_changes(false).unwrap().is_empty());
    let changes = bars.take_changes(true).unwrap();
    assert_eq!(
        kinds(&changes),
        ["reset"],
        "a node starting over sends a reset"
    );
    let Change::Reset(rows) = &changes[0] else {
        panic!("a reset");
    };
    assert_eq!(rows.row_count(), 0, "of no bars");
}

#[test]
fn the_history_resets_then_a_forming_bar_updates_the_last_row() {
    let mut bars = Bars::default();
    let mut chart = Chart::default();
    bars.merge(&[bar(10, 1.0), bar(20, 2.0), bar(30, 3.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(kinds(&changes), ["reset"]);
    chart.apply(&changes);

    bars.merge(&[bar(30, 3.5)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(kinds(&changes), ["update_last"], "the forming bar");
    chart.apply(&changes);

    bars.merge(&[bar(30, 3.6), bar(40, 4.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(
        kinds(&changes),
        ["update_last", "append"],
        "the bar closes, and the next opens"
    );
    chart.apply(&changes);

    bars.merge(&[bar(50, 5.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(kinds(&changes), ["append"], "a bar that opened");
    chart.apply(&changes);

    assert_eq!(
        chart.closes(),
        [(10, 1.0), (20, 2.0), (30, 3.6), (40, 4.0), (50, 5.0)]
    );
    assert!(
        bars.take_changes(false).unwrap().is_empty(),
        "nothing new, nothing sent"
    );
}

#[test]
fn a_known_bar_unchanged_sends_nothing() {
    let mut bars = Bars::default();
    bars.merge(&[bar(10, 1.0), bar(20, 2.0)]);
    let _reset = bars.take_changes(false).unwrap();
    bars.merge(&[bar(10, 1.0), bar(20, 2.0)]);
    assert!(bars.take_changes(false).unwrap().is_empty());
}

#[test]
fn an_older_bar_or_a_gap_filled_revises_from_it() {
    let mut bars = Bars::default();
    let mut chart = Chart::default();
    bars.merge(&[bar(10, 1.0), bar(40, 4.0), bar(50, 5.0)]);
    chart.apply(&bars.take_changes(false).unwrap());

    // The history after a reconnect fills 20 and 30, corrects 40 and brings 60.
    bars.merge(&[bar(20, 2.0), bar(30, 3.0), bar(40, 4.5), bar(60, 6.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(kinds(&changes), ["revise"]);
    let Change::Revise { rows, with } = &changes[0] else {
        panic!("a revise");
    };
    assert_eq!(rows.clone(), 1..3, "from the first changed row to the end");
    assert_eq!(with.row_count(), 5);
    chart.apply(&changes);
    assert_eq!(
        chart.closes(),
        [
            (10, 1.0),
            (20, 2.0),
            (30, 3.0),
            (40, 4.5),
            (50, 5.0),
            (60, 6.0)
        ]
    );
}

#[test]
fn the_later_of_two_bars_of_one_time_wins() {
    let mut bars = Bars::default();
    let mut chart = Chart::default();
    bars.merge(&[bar(10, 1.0), bar(10, 1.5)]);
    chart.apply(&bars.take_changes(false).unwrap());
    assert_eq!(chart.closes(), [(10, 1.5)]);
}

#[test]
fn replacing_the_bars_resets_and_starting_over_resends_them() {
    let mut bars = Bars::default();
    bars.merge(&[bar(10, 1.0)]);
    let _reset = bars.take_changes(false).unwrap();
    bars.replace(&[bar(110, 11.0), bar(100, 10.0)]);
    let mut chart = Chart::default();
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(kinds(&changes), ["reset"]);
    chart.apply(&changes);
    assert_eq!(chart.closes(), [(100, 10.0), (110, 11.0)]);
    assert_eq!(bars.last_time(), Some(Timestamp(110)));

    bars.merge(&[bar(120, 12.0)]);
    let changes = bars.take_changes(true).unwrap();
    assert_eq!(kinds(&changes), ["reset"], "starting over beats an append");
}

/// Bars of `volumes`, one per second.
fn traded(volumes: &[f64]) -> Vec<Bar> {
    (0..)
        .zip(volumes)
        .map(|(time, &volume)| Bar {
            volume,
            ..bar(time, 1.0)
        })
        .collect()
}

#[test]
fn volumes_show_four_digits_of_the_median_trade() {
    let cases: [(&str, &[f64], u8, Option<u8>); 8] = [
        ("millions", &[3_500_000.25], 8, Some(0)),
        ("exactly a thousand", &[1_000.0], 8, Some(0)),
        ("just under", &[999.5], 8, Some(1)),
        ("a few", &[2.5], 8, Some(3)),
        ("never more than Kraken writes", &[0.05], 5, Some(5)),
        (
            "one large bar doesn't hide the rest",
            &[150.0, 90_000.0, 200.0],
            8,
            Some(1),
        ),
        (
            "bars without trades don't count",
            &[0.0, 0.0, 0.0, 5_000.0],
            8,
            Some(0),
        ),
        ("nothing traded", &[0.0], 8, None),
    ];
    for (case, volumes, written, expected) in cases {
        assert_eq!(
            volume_decimals(&traded(volumes), written),
            expected,
            "{case}"
        );
    }
}

/// The precision of the close and the volume in the reset `changes` hold.
fn declared(changes: &[Change]) -> (Precision, Precision) {
    let [Change::Reset(rows)] = changes else {
        panic!("one reset, not {:?}", kinds(changes));
    };
    let precision = |name| rows.column(name).unwrap().meta.precision;
    for name in ["open", "high", "low"] {
        assert_eq!(precision(name), precision("close"), "{name}");
    }
    (precision("close"), precision("volume"))
}

fn ohlc(price: u8, volumes: &[f64]) -> Ohlc {
    Ohlc {
        bars: traded(volumes),
        decimals: Some(Decimals { price, volume: 8 }),
    }
}

#[test]
fn a_change_of_decimals_resets_the_chart_and_the_same_ones_dont() {
    use Precision::{Auto, Decimals};
    let mut bars = Bars::default();
    let mut chart = Chart::default();
    // The feed can send a bar before the history comes.
    bars.merge(&[bar(10, 1.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(declared(&changes), (Auto, Auto), "nothing known yet");
    chart.apply(&changes);

    bars.set_decimals(&ohlc(1, &[0.0]));
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(declared(&changes), (Decimals(1), Auto), "no trade yet");
    chart.apply(&changes);

    bars.set_decimals(&ohlc(1, &[150.0]));
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(declared(&changes), (Decimals(1), Decimals(1)));
    chart.apply(&changes);

    bars.set_decimals(&ohlc(1, &[0.5]));
    bars.set_decimals(&Ohlc {
        bars: Vec::new(),
        decimals: None,
    });
    bars.merge(&[bar(10, 1.5), bar(20, 2.0)]);
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(
        kinds(&changes),
        ["update_last", "append"],
        "a later history keeps the volume's decimals, and one without bars keeps both"
    );
    chart.apply(&changes);
    assert_eq!(chart.closes(), [(10, 1.5), (20, 2.0)]);

    bars.set_decimals(&ohlc(2, &[0.5]));
    let changes = bars.take_changes(false).unwrap();
    assert_eq!(
        declared(&changes),
        (Decimals(2), Decimals(1)),
        "Kraken changed the pair's decimals"
    );
}
