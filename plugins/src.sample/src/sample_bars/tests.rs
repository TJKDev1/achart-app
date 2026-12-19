use achart_sdk::core::{Change, ColumnValues, Context, Dataset, Node, Precision, Rng, Timestamp};

use super::{SampleBars, Walk};

const HOUR: i64 = 3_600_000_000_000;

const WALK: Walk = Walk {
    start: 100.0,
    tick: 0.01,
    volatility: 0.02,
    volume: 1_000.0,
};

fn source(history: usize, live: bool) -> SampleBars {
    SampleBars::new(WALK, HOUR, history, live).unwrap()
}

/// Updates `source` at `now`, and returns its one output's changes.
fn update(source: &mut SampleBars, rng: &mut Rng, now: i64, starting_over: bool) -> Vec<Change> {
    let mut context = Context::new(Timestamp(now), rng, starting_over);
    let mut outputs = source.update(&mut context, &[]).unwrap();
    assert_eq!(outputs.len(), 1, "one output port");
    outputs.remove(0)
}

fn times(bars: &Dataset) -> Vec<i64> {
    let Some(ColumnValues::Timestamp(times)) = bars.key().map(|column| &column.values) else {
        panic!("the bars are keyed by time: {bars:?}");
    };
    times.iter().map(|time| time.0).collect()
}

fn f64s<'a>(bars: &'a Dataset, name: &str) -> &'a [f64] {
    let Some(ColumnValues::F64(values)) = bars.column(name).map(|column| &column.values) else {
        panic!("the bars have an f64 column {name}");
    };
    values
}

#[test]
fn the_first_update_makes_the_history_ending_with_the_open_bar() {
    let mut rng = Rng::new(1);
    let mut source = source(4, true);
    let now = 10 * HOUR + 1_234;
    let changes = update(&mut source, &mut rng, now, true);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("the first update resets: {changes:?}");
    };
    assert_eq!(
        times(bars),
        [7 * HOUR, 8 * HOUR, 9 * HOUR, 10 * HOUR],
        "four bars, one an hour, the last open at `now`"
    );
}

#[test]
fn each_bar_opens_at_the_last_close_and_stays_between_its_high_and_low() {
    let mut rng = Rng::new(2);
    let mut source = source(200, true);
    let changes = update(&mut source, &mut rng, 0, true);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("the first update resets: {changes:?}");
    };
    let (open, high, low, close) = (
        f64s(bars, "open"),
        f64s(bars, "high"),
        f64s(bars, "low"),
        f64s(bars, "close"),
    );
    assert_eq!(open[0], WALK.start, "the first bar opens at the start");
    for row in 0..bars.row_count() {
        if row > 0 {
            assert_eq!(
                open[row],
                close[row - 1],
                "row {row} opens at the last close"
            );
        }
        let body = open[row].min(close[row])..=open[row].max(close[row]);
        assert!(
            low[row] > 0.0 && low[row] <= *body.start() && high[row] >= *body.end(),
            "row {row}: the high and low hold the open and close"
        );
        // The close moves to the nearest tick after the walk, so up to half a tick further.
        let moved = ((close[row] - open[row]).abs() - WALK.tick / 2.0) / open[row];
        assert!(moved <= WALK.volatility, "row {row} moved {moved}");
    }
    let volume = f64s(bars, "volume");
    assert!(
        volume.iter().all(|&v| (500.0..=1_500.0).contains(&v)),
        "volumes are from half to one and a half times the average"
    );
}

#[test]
fn prices_are_on_ticks_and_volumes_are_whole() {
    let walk = Walk {
        start: 1.234_567,
        tick: 0.25,
        ..WALK
    };
    let mut source = SampleBars::new(walk, HOUR, 100, true).unwrap();
    let changes = update(&mut source, &mut Rng::new(8), 0, true);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("the first update resets: {changes:?}");
    };
    assert_eq!(
        f64s(bars, "open")[0],
        1.25,
        "the start moves to the nearest tick"
    );
    for name in ["open", "high", "low", "close"] {
        for &price in f64s(bars, name) {
            let ticks = price / walk.tick;
            assert!(
                (ticks - ticks.round()).abs() < 1e-9 && price >= walk.tick,
                "{name} {price} is a tick or more, on a tick"
            );
        }
        let precision = bars.column(name).unwrap().meta.precision;
        assert_eq!(precision, Precision::Step(0.25), "{name} declares the tick");
    }
    assert!(
        f64s(bars, "volume").iter().all(|v| v.fract() == 0.0),
        "whole volumes"
    );
    let volume = bars.column("volume").unwrap().meta.precision;
    assert_eq!(volume, Precision::Decimals(0), "volume shows no decimals");
}

#[test]
fn each_bar_follows_the_walk_from_the_seeds_numbers() {
    let walk = Walk {
        tick: 0.001,
        volatility: 0.1,
        ..WALK
    };
    let mut source = SampleBars::new(walk, HOUR, 20, true).unwrap();
    let changes = update(&mut source, &mut Rng::new(9), 0, true);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("the first update resets: {changes:?}");
    };
    // The same numbers, drawn in the same order: close, high, low, then volume.
    let mut rng = Rng::new(9);
    let on_tick = |price: f64| ((price / walk.tick).round() * walk.tick).max(walk.tick);
    let mut open = walk.start;
    for row in 0..bars.row_count() {
        let close = on_tick(open * (1.0 + walk.volatility * (2.0 * rng.next_f64() - 1.0)));
        let high = on_tick(open.max(close) * (1.0 + walk.volatility * rng.next_f64() / 2.0));
        let low = on_tick(open.min(close) * (1.0 - walk.volatility * rng.next_f64() / 2.0));
        let volume = (walk.volume * (0.5 + rng.next_f64())).round();
        let got = ["open", "high", "low", "close", "volume"].map(|name| f64s(bars, name)[row]);
        assert_eq!(got, [open, high, low, close, volume], "row {row}");
        open = close;
    }
}

#[test]
fn a_live_source_appends_the_bars_of_the_intervals_since() {
    let mut rng = Rng::new(3);
    let mut source = source(3, true);
    update(&mut source, &mut rng, 5 * HOUR, true);
    let cases = [
        ("later in the same hour", 5 * HOUR + 10, Vec::new()),
        ("the next hour", 6 * HOUR, vec![6 * HOUR]),
        ("two hours on", 8 * HOUR + 1, vec![7 * HOUR, 8 * HOUR]),
    ];
    for (case, now, expected) in cases {
        let changes = update(&mut source, &mut rng, now, false);
        let appended = match &changes[..] {
            [] => Vec::new(),
            [Change::Append(bars)] => times(bars),
            other => panic!("{case}: expected an append or nothing, got {other:?}"),
        };
        assert_eq!(appended, expected, "{case}");
    }
}

#[test]
fn a_source_that_isnt_live_keeps_its_history() {
    let mut rng = Rng::new(4);
    let mut source = source(3, false);
    update(&mut source, &mut rng, 0, true);
    let changes = update(&mut source, &mut rng, 5 * HOUR, false);
    assert!(changes.is_empty(), "nothing new: {changes:?}");
}

#[test]
fn after_a_long_pause_the_source_starts_over_at_now() {
    let mut rng = Rng::new(5);
    let mut source = source(3, true);
    update(&mut source, &mut rng, 0, true);
    let changes = update(&mut source, &mut rng, 100 * HOUR, false);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("a pause longer than the history resets: {changes:?}");
    };
    assert_eq!(
        times(bars),
        [98 * HOUR, 99 * HOUR, 100 * HOUR],
        "a fresh history"
    );
}

#[test]
fn starting_over_resends_every_bar() {
    let mut rng = Rng::new(6);
    let mut source = source(2, true);
    update(&mut source, &mut rng, 0, true);
    let changes = update(&mut source, &mut rng, HOUR, true);
    let [Change::Reset(bars)] = &changes[..] else {
        panic!("starting over resets: {changes:?}");
    };
    assert_eq!(
        times(bars),
        [-HOUR, 0, HOUR],
        "the old bars and the new one"
    );
}

#[test]
fn the_same_seed_and_times_give_the_same_bars() {
    let run = || {
        let mut rng = Rng::new(7);
        let mut source = source(50, true);
        update(&mut source, &mut rng, 3 * HOUR, true)
    };
    assert_eq!(
        run(),
        run(),
        "the bars come only from the seed and the time"
    );
}

#[test]
fn new_refuses_settings_that_could_make_a_bad_price() {
    let cases = [
        ("a start of 0", Walk { start: 0.0, ..WALK }, HOUR, 1),
        ("a tick of 0", Walk { tick: 0.0, ..WALK }, HOUR, 1),
        (
            "an infinite tick",
            Walk {
                tick: f64::INFINITY,
                ..WALK
            },
            HOUR,
            1,
        ),
        (
            "an infinite start",
            Walk {
                start: f64::INFINITY,
                ..WALK
            },
            HOUR,
            1,
        ),
        (
            "a volatility over 0.5",
            Walk {
                volatility: 0.6,
                ..WALK
            },
            HOUR,
            1,
        ),
        (
            "a negative volume",
            Walk {
                volume: -1.0,
                ..WALK
            },
            HOUR,
            1,
        ),
        ("an interval of 0", WALK, 0, 1),
        ("no history", WALK, HOUR, 0),
    ];
    for (case, walk, interval, history) in cases {
        assert!(
            SampleBars::new(walk, interval, history, true).is_none(),
            "{case} is refused"
        );
    }
}

#[test]
fn a_history_before_the_first_timestamp_fails_instead_of_wrapping() {
    let mut rng = Rng::new(8);
    let mut source = source(3, true);
    let mut context = Context::new(Timestamp(i64::MIN + 1), &mut rng, true);
    let result = source.update(&mut context, &[]);
    assert!(result.is_err(), "the bars would start before i64::MIN");
}

#[test]
fn the_live_window_is_one_interval() {
    assert_eq!(
        source(1, true).live_window(),
        3_600_000_000_000,
        "a bar is at most an interval old when it arrives"
    );
}
