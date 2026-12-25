//! The ticket with rows and names that no broker and no app should give.

use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, TestPanel, plugin_panel_in};
use achart_sdk::core::Licence;
use achart_sdk::draw::input::NamedKey;
use achart_sdk::panel::AppData;
use achart_sdk::{Panel as _, Settings, SettingsCodec as _};

use super::broken::{Broken, Given, MARKS, hand};
use super::made::LIVE;
use super::screen::{PAPER, Screen, VIEW, texts};
use super::{HalfEm, paper};
use crate::account::ACCOUNT;
use crate::order::Sending;
use crate::ticket::SEND;
use crate::{Field, Kind, Side};

/// What the app gives each request.
const FUEL: u64 = 100_000_000;

fn module() -> TestPanel {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let settings = Settings::new().encode().unwrap();
    let host = TestHost::default();
    plugin_panel_in(&host, &wasm, &settings, FUEL, Rc::new(HalfEm)).unwrap()
}

/// Gives both tickets what `world` has next.
fn give(world: &mut Broken, given: Given, wasm: &mut TestPanel, native: &mut Screen) {
    match given {
        Given::Rows {
            now,
            starting_over,
            changes,
        } => {
            let step = (now, starting_over);
            hand(&mut native.ticket, world.sets(), step, &changes).unwrap();
            hand(&mut wasm.node, world.sets(), step, &changes).unwrap();
        }
        Given::Names(data) => {
            let data = AppData {
                name: ACCOUNT.into(),
                data,
            };
            let was_read = native.ticket.app_data(&data).is_ok();
            let same = wasm.panel.app_data(data, Licence::default());
            assert_eq!(same.is_ok(), was_read, "{same:?}");
            world.heard(was_read);
        }
    }
}

/// Fills the form in as far as it is open, and tries to send it.
fn try_to_send(world: &mut Broken, screen: &mut Screen) -> bool {
    let has = |screen: &Screen| {
        let mut parts = screen.ticket.seen.parts.all.iter();
        parts.any(|part| part.key == SEND)
    };
    if has(screen) && screen.text(Field::Amount).is_empty() {
        let side = [Side::Buy, Side::Sell][world.below(2)];
        screen.choose(side, [Kind::Limit, Kind::Market][world.below(2)]);
        if screen.ticket.draft.kind == Kind::Limit {
            screen.fill(Field::Price, "95000");
        }
        screen.fill(Field::Amount, "0.05");
    }
    if has(screen) {
        screen.press(SEND);
    }
    screen.key(NamedKey::Enter);
    let Some(order) = screen.sent() else {
        return false;
    };
    assert!(order.size.is_finite() && order.size != 0.0, "{order:?}");
    assert!(
        order
            .limit
            .is_none_or(|limit| limit > 0.0 && limit.is_finite())
    );
    screen.ticket.sending = Sending::Nothing;
    screen.look();
    true
}

fn live_through(seed: u64, steps: usize) -> usize {
    let (mut wasm, mut native) = (module(), Screen::of(&paper(), &LIVE, &PAPER));
    let mut world = Broken::new(seed);
    for given in world.first() {
        give(&mut world, given, &mut wasm, &mut native);
    }
    let mut sent = 0;
    for step in 0..steps {
        for given in world.next() {
            give(&mut world, given, &mut wasm, &mut native);
        }
        native.look();
        let is_good = world.is_good();
        let shown = wasm.panel.view(VIEW);
        let at = format!("{seed}/{step}: {:?}", native.shown());
        let shown = shown.unwrap_or_else(|error| panic!("{at}: {error:?}"));
        for commands in [&shown.commands, &native.viewed.commands] {
            let all = texts(commands);
            let has = |what: &str| all.iter().any(|drawn| drawn.text.contains(what));
            assert!(!has(MARKS[1 - world.account()]), "{at}");
            assert!(is_good || !has(MARKS[world.account()]), "{at}");
        }
        if try_to_send(&mut world, &mut native) {
            assert!(is_good, "{at}");
            sent += 1;
        }
    }
    sent
}

#[test]
fn whatever_the_rows_and_names_are_only_a_whole_account_gets_an_order() {
    let sent: usize = (0..4).map(|seed| live_through(seed, 100)).sum();
    assert!(sent > 20, "{sent} went");
}

#[test]
fn settings_that_cant_be_read_start_no_panel() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    for settings in [&[][..], &[0xff; 9], &[1; 40]] {
        let host = TestHost::default();
        let started = plugin_panel_in(&host, &wasm, settings, FUEL, Rc::new(HalfEm));
        let error = started.map(|_| ()).unwrap_err();
        assert!(error.message.contains("decode the settings"), "{error}");
    }
}
