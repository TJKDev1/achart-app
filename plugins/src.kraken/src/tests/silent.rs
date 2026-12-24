//! A connection that brings nothing any more, though nobody closed it.

use super::*;

/// The connection's state after a step at `seconds`, which nothing but the app's timer brings.
fn state_at(run: &mut Run, seconds: i64) -> Option<ConnectionState> {
    run.step_at(seconds, true).unwrap();
    run.link.connection()
}

#[test]
fn a_feed_without_a_heartbeat_for_30_seconds_is_lost() {
    let mut run = live_run();
    let connected = Some(ConnectionState::Connected);
    assert_eq!(state_at(&mut run, 29), connected);
    run.step_ms(29_999, true).unwrap();
    assert_eq!(run.link.connection(), connected);
    let bars = run.closes();
    assert_eq!(
        state_at(&mut run, 30),
        Some(ConnectionState::Reconnecting),
        "and not only once the system gives the socket up"
    );
    assert_eq!(run.socket_count(), 1, "it waits first");
    assert_eq!(run.closes(), bars, "the chart keeps its bars");
    {
        let mut net = run.host.net.borrow_mut();
        let left = net.sockets()[0].events.as_mut();
        let closed = left.is_none_or(|events| events.message(SocketMessage::Text(UPDATE)).is_err());
        assert!(closed, "the silent connection is gone");
    }
    let at = run.wait_for_connection(30_000);
    assert!(
        (30_750..=31_000).contains(&at),
        "after the first wait: {at}"
    );
}

#[test]
fn anything_from_kraken_counts_as_a_sign() {
    for sign in [HEARTBEAT, STATUS, UPDATE, SUBSCRIBED, "{"] {
        let mut run = live_run();
        run.text(0, sign);
        run.step_at(20, false).unwrap();
        assert_eq!(state_at(&mut run, 49), Some(ConnectionState::Connected));
        let state = state_at(&mut run, 50);
        assert_eq!(state, Some(ConnectionState::Reconnecting), "{sign}");
    }
}

#[test]
fn a_market_that_nobody_trades_stays_connected() {
    let mut run = live_run();
    let bars = run.closes();
    for second in 1..=600 {
        run.beat();
        let state = state_at(&mut run, second);
        assert_eq!(state, Some(ConnectionState::Connected), "{second} s");
    }
    assert_eq!(run.socket_count(), 1);
    assert_eq!(run.requests(), [HISTORY_URL], "nothing is asked for again");
    assert_eq!(run.closes(), bars);
}

#[test]
fn a_connection_that_never_opens_is_lost_too() {
    let host = TestHost::default();
    host.net.borrow_mut().respond(HISTORY_URL, ok(OHLC));
    let mut run = Run::new(host, &defaults());
    run.settle(0);
    assert_eq!(state_at(&mut run, 29), Some(ConnectionState::Connecting));
    assert_eq!(state_at(&mut run, 30), Some(ConnectionState::Reconnecting));
    run.wait_for_connection(30_000);
    assert_eq!(run.socket_count(), 2);
    // Nor does one that opens and never takes the subscription hold for good.
    run.report(1, |events| events.opened("").unwrap());
    run.step_at(40, false).unwrap();
    run.step_at(69, true).unwrap();
    assert_eq!(run.socket_count(), 2);
    run.step_at(70, true).unwrap();
    run.wait_for_connection(70_000);
    assert_eq!(run.socket_count(), 3);
}

/// The computer slept, and what came right before that or right after is still to be read.
#[test]
fn what_waited_to_be_read_counts_from_when_it_is_read() {
    let mut run = live_run();
    run.beat();
    let two_hours = 7_200;
    assert_eq!(
        state_at(&mut run, two_hours),
        Some(ConnectionState::Connected)
    );
    assert_eq!(
        state_at(&mut run, two_hours + 30),
        Some(ConnectionState::Reconnecting),
        "it was the last sign"
    );
}

#[test]
fn after_a_silence_the_bars_have_no_gap() {
    let mut run = live_run();
    // Two hours pass without a sign, as while the computer sleeps.
    assert_eq!(
        state_at(&mut run, 7_200),
        Some(ConnectionState::Reconnecting)
    );
    let since = format!("{HISTORY_URL}&since={}", NINE_PM - 3_600);
    let missed = OHLC.replace(
        r#"[1794603600,"68844.4","68844.4","68012.1","68322.6","68237.8","195.78506258",8276]"#,
        r#"[1794603600,"68844.4","68844.4","68012.1","68300.0","68237.8","195.78506258",8276],
[1794607200,"68300.0","68500.0","68200.0","68450.0","68350.0","12.5",900],
[1794610800,"68450.0","68450.0","68400.0","68410.0","68420.0","1.5",90]"#,
    );
    run.host.net.borrow_mut().respond(&since, ok(&missed));
    let at = run.wait_for_connection(7_200_000);
    run.subscribe(at);
    // The feed goes on in the hour that is open now, before the history has come.
    run.text(1, &feed_bar("2026-11-13T23:00:00.000000000Z", 68_420.0));
    let second = at / 1_000 + 1;
    run.settle(second);
    run.settle(second + 1);
    assert_eq!(run.link.connection(), Some(ConnectionState::Connected));
    assert_eq!(run.requests(), [HISTORY_URL.to_owned(), since]);
    assert_eq!(
        run.closes().get(2..),
        Some(
            &[
                (NINE_PM, 68_300.0),
                (TEN_PM, 68_450.0),
                (ELEVEN_PM, 68_420.0)
            ][..]
        ),
        "the hour that was open, the one that was missed, and the one that is open"
    );
}
