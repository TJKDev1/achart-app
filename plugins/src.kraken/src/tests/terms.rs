//! The source's second output: the market, and what Kraken takes in an order for it.

use super::*;

/// The numbers in the output's only row, or `None` until Kraken gave them. The row always names the
/// market.
fn terms(run: &Run) -> Option<[f64; 4]> {
    let output = run.graph.output(run.node.output(1)).expect("an output");
    assert_eq!(output.row_count(), 1);
    let ColumnValues::Str(names) = &output.column("market").unwrap().values else {
        panic!("the market is a text");
    };
    assert_eq!(names.get(0), Some("src.kraken:BTC/USD"));
    let numbers = ["min_size", "min_value", "size_step", "price_step"].map(|name| {
        let ColumnValues::F64(values) = &output.column(name).unwrap().values else {
            panic!("{name} is an f64 column");
        };
        values[0]
    });
    numbers
        .iter()
        .all(|number| !number.is_nan())
        .then_some(numbers)
}

const BTC: [f64; 4] = [0.00006, 0.5, 0.000_000_01, 0.1];

fn times_asked(run: &Run) -> usize {
    let requests = run.all_requests();
    requests.iter().filter(|&url| url == TERMS_URL).count()
}

#[test]
fn the_terms_come_once_and_after_the_bars() {
    let mut run = live_run();
    let net = std::rc::Rc::clone(&run.host.net);
    net.borrow_mut().respond(TERMS_URL, ok(ASSET_PAIR));
    run.step_ms(999, true).unwrap();
    assert_eq!(run.all_requests(), [HISTORY_URL], "one request a second");
    assert_eq!(terms(&run), None, "only the market's name is known yet");
    run.settle(1);
    assert_eq!(run.all_requests(), [HISTORY_URL, TERMS_URL]);
    assert_eq!(terms(&run), Some(BTC));
    assert_eq!(run.closes().len(), 3, "the bars stay as they were");

    // Neither time nor a reconnect asks again.
    run.beat();
    run.settle(100);
    run.break_feed();
    let at = run.wait_for_connection(101_000);
    run.subscribe(at);
    run.settle(at / 1_000 + 2);
    assert!(run.requests().len() > 1, "the reconnect fills its gap");
    assert_eq!(times_asked(&run), 1);
    assert_eq!(terms(&run), Some(BTC));
}

/// Without the bars there is nothing to trade at, and the bars go first.
#[test]
fn no_terms_are_asked_for_before_the_history_is_there() {
    let mut run = Run::new(TestHost::default(), &defaults());
    for second in 0..30 {
        run.settle(second);
    }
    assert!(run.requests().len() > 2, "the history is tried again");
    assert_eq!(times_asked(&run), 0);
}

#[test]
fn terms_that_fail_are_asked_for_again_and_the_chart_goes_on() {
    let mut run = live_run();
    let net = std::rc::Rc::clone(&run.host.net);
    // Kraken's "unknown pair" is for good for the bars, but nobody waits for ever for the terms.
    for (second, answer, before_next) in [
        (1, ok(UNKNOWN_PAIR), 1),
        (10, ok(RATE_LIMITED), 5),
        (100, ok("<html>busy</html>"), 3),
    ] {
        net.borrow_mut().respond(TERMS_URL, answer);
        let asked = times_asked(&run);
        run.beat();
        run.settle(second);
        assert_eq!(times_asked(&run), asked + 1, "at {second} s");
        run.step_ms(second * 1_000 + before_next * 700, true)
            .unwrap();
        assert_eq!(times_asked(&run), asked + 1, "not again at once");
        assert_eq!(terms(&run), None);
    }
    run.text(0, UPDATE);
    run.settle(101);
    assert_eq!(run.closes().last(), Some(&(NINE_PM, 68_390.2)));

    net.borrow_mut().respond(TERMS_URL, ok(ASSET_PAIR));
    run.beat();
    run.settle(200);
    assert_eq!(terms(&run), Some(BTC));
}

/// Kraken bans who asks on while it says to wait, and then the chart has no prices either.
#[test]
fn no_terms_are_asked_for_while_kraken_wants_a_pause() {
    let mut run = live_run();
    let net = std::rc::Rc::clone(&run.host.net);
    let since = format!("{HISTORY_URL}&since={}", NINE_PM - 3_600);
    net.borrow_mut().respond(&since, ok(RATE_LIMITED));
    net.borrow_mut().respond(TERMS_URL, ok(ASSET_PAIR));
    // The gap that the reconnect leaves is asked for a second after the first request.
    reconnect(&mut run, 0);
    for second in 1..6 {
        run.settle(second);
        assert_eq!(run.all_requests(), [HISTORY_URL, &since], "{second} s");
    }
    for second in 6..20 {
        run.settle(second);
    }
    assert!(run.requests().len() > 2, "the gap is asked for again");
    assert_eq!(terms(&run), None, "Kraken still wants a pause");
    net.borrow_mut().respond(&since, ok(OHLC));
    for second in 20..60 {
        run.settle(second);
    }
    assert_eq!(terms(&run), Some(BTC));
}
