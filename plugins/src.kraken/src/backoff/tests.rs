use achart_sdk::core::{Rng, Timestamp};

use super::{AFTER_CLOSE, Backoff, FIRST_WAIT, MAX_START_WAIT, MAX_WAIT, wait};

const SECOND: i64 = 1_000_000_000;

#[test]
fn the_wait_doubles_up_to_a_minute() {
    let waits: Vec<i64> = (0..9).map(|failures| wait(failures) / SECOND).collect();
    assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    assert_eq!(wait(u32::MAX), MAX_WAIT, "no overflow");
    assert_eq!(wait(0), FIRST_WAIT);
}

#[test]
fn a_failure_holds_tries_back_until_its_wait_passes() {
    let mut rng = Rng::new(3);
    let mut backoff = Backoff::default();
    assert!(backoff.ready(Timestamp(0)), "nothing failed yet");
    backoff.failed(Timestamp(0), &mut rng, 0);
    let at = backoff.retry_at().unwrap();
    assert!(
        (FIRST_WAIT * 3 / 4..=FIRST_WAIT).contains(&at.0),
        "a second, less up to a quarter: {at:?}"
    );
    assert!(!backoff.ready(Timestamp(at.0 - 1)));
    assert!(backoff.ready(at));
    backoff.succeeded();
    assert_eq!(backoff, Backoff::default(), "a success starts over");
}

#[test]
fn sources_started_together_spread_their_first_connections() {
    let waits: Vec<i64> = (0..20)
        .map(|seed| {
            let mut backoff = Backoff::default();
            backoff.starts(Timestamp(SECOND), &mut Rng::new(seed));
            backoff.retry_at().unwrap().0 - SECOND
        })
        .collect();
    assert!(waits.iter().all(|wait| (0..=MAX_START_WAIT).contains(wait)));
    let early = waits.iter().filter(|&&wait| wait < SECOND).count();
    assert!((4..=16).contains(&early), "in both halves: {waits:?}");
    let mut backoff = Backoff::default();
    backoff.starts(Timestamp(0), &mut Rng::new(1));
    backoff.failed(Timestamp(0), &mut Rng::new(1), 0);
    assert!(
        backoff.retry_at().unwrap().0 <= FIRST_WAIT,
        "the wait at the start isn't a failure"
    );
}

#[test]
fn a_close_by_kraken_waits_at_least_five_seconds() {
    for seed in 0..50 {
        let mut rng = Rng::new(seed);
        let mut backoff = Backoff::default();
        backoff.failed(Timestamp(0), &mut rng, AFTER_CLOSE);
        assert!(backoff.retry_at().unwrap().0 >= AFTER_CLOSE, "seed {seed}");
    }
}

#[test]
fn ten_minutes_of_failures_stay_far_under_krakens_limit() {
    let ten_minutes = 600 * SECOND;
    for seed in 0..50 {
        let mut rng = Rng::new(seed);
        let mut backoff = Backoff::default();
        let mut now = Timestamp(0);
        let mut attempts = 0;
        // Bounded, so a backoff that stops waiting fails the test rather than hanging it.
        while now.0 < ten_minutes && attempts <= 20 {
            attempts += 1;
            backoff.failed(now, &mut rng, 0);
            now = backoff.retry_at().unwrap();
        }
        assert!(attempts <= 20, "seed {seed}: {attempts} attempts");
    }
}

#[test]
fn the_jitter_spreads_over_a_quarter_of_the_wait() {
    let retries: Vec<i64> = (0..200)
        .map(|seed| {
            let mut backoff = Backoff::default();
            backoff.failed(Timestamp(0), &mut Rng::new(seed), 0);
            backoff.retry_at().unwrap().0
        })
        .collect();
    let earliest = retries.iter().min().unwrap();
    let latest = retries.iter().max().unwrap();
    assert!(*earliest >= FIRST_WAIT * 3 / 4, "{earliest}");
    assert!(
        *earliest < FIRST_WAIT * 4 / 5,
        "some come early: {earliest}"
    );
    assert!(*latest <= FIRST_WAIT, "{latest}");
    assert!(*latest > FIRST_WAIT * 19 / 20, "some come late: {latest}");
}
