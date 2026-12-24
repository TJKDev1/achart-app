//! One account and two brokers for it, with the real broker and the host's own claims: only one of
//! them ever has it. And how far the account is, as the broker reports it.

use achart_desktop::{ConnectionState, HandOrderError};

use super::*;

fn pass(setup: &mut Setup, minutes: usize) {
    for _ in 0..minutes {
        setup.step();
    }
}

/// An account that holds 2.
fn holding(name: &str) -> (Setup, NodeId) {
    let mut setup = Setup::new(name);
    let broker = setup.set_up();
    assert_eq!(setup.host.connection_state(broker), None, "it hasn't run");
    pass(&mut setup, 4);
    let order = HandOrder::Place(NewOrder::market(2.0));
    setup.host.order_by_hand(broker, order).unwrap();
    pass(&mut setup, 20);
    assert_eq!(standing(&setup.host, broker, "position"), Some(2.0));
    let state = setup.host.connection_state(broker);
    assert_eq!(state, Some(ConnectionState::Connected));
    (setup, broker)
}

#[test]
fn a_second_broker_for_an_account_gets_it_only_once_the_first_is_gone() {
    let (mut setup, first) = holding("claim-two");
    let shown = charts::bars_of(setup.host.graph(), setup.chart)
        .unwrap()
        .node;
    let second = add(&mut setup.host, shown, "test.feed:ONE").unwrap();
    pass(&mut setup, 4);
    let state = |setup: &Setup, broker| setup.host.connection_state(broker);
    assert_eq!(state(&setup, second), Some(ConnectionState::Offline));
    assert_eq!(standing_of(&setup.host, second), None, "it says nothing");
    let order = HandOrder::Place(NewOrder::market(1.0));
    // Nor does an order say why, as the host asks for none before the broker says what rests. So only
    // the state tells the panels.
    let sent = setup.host.order_by_hand(second, order);
    assert!(matches!(sent, Err(HandOrderError::NotReady)), "{sent:?}");
    assert_eq!(state(&setup, first), Some(ConnectionState::Connected));
    assert_eq!(standing(&setup.host, first, "position"), Some(2.0));

    assert!(setup.host.graph_mut().remove(first));
    pass(&mut setup, 4);
    assert_eq!(state(&setup, second), Some(ConnectionState::Connected));
    assert_eq!(standing(&setup.host, second, "position"), Some(2.0));
}

/// As with a second running copy of the app, whose workspace has the same broker.
#[test]
fn another_running_copy_finds_the_account_in_use() {
    let folder = empty_folder("claim-copies");
    let (mut setup, broker) = holding("claim-first-copy");
    let saved = setup.windows.saved();
    setup.host.save_workspace(&folder, &saved).unwrap();
    pass(&mut setup, 1);

    let mut other = host(&folder);
    other.open_workspace(&folder).unwrap();
    let mut now = setup.now;
    let mut run = |other: &mut Host| {
        for _ in 0..4 {
            now += MINUTE;
            step(other, now);
        }
        other.connection_state(broker)
    };
    assert_eq!(run(&mut other), Some(ConnectionState::Offline));
    assert_eq!(standing_of(&other, broker), None);
    drop(setup);
    assert_eq!(run(&mut other), Some(ConnectionState::Connected));
    assert_eq!(standing(&other, broker, "position"), Some(2.0));
}

/// What `broker` holds, if it says it.
fn standing_of(host: &Host, broker: NodeId) -> Option<usize> {
    let port = host.broker_ports(broker).unwrap().positions?;
    host.graph().output(port).map(Dataset::row_count)
}
