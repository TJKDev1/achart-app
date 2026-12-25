//! The panel with rows and names that no broker and no app should give.

use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, TestPanel, plugin_panel_in};
use achart_sdk::core::Licence;
use achart_sdk::panel::AppData;
use achart_sdk::{Panel as _, Settings, SettingsCodec as _};

use super::broken::{Broken, Given, MARKS, hand};
use super::{HalfEm, Positions, Tab, VIEW, texts, view};
use achart_plugin_account_view::market::MARKET;

/// What the app gives each request.
const FUEL: u64 = 100_000_000;

fn module() -> TestPanel {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let settings = Settings::new().encode().unwrap();
    let host = TestHost::default();
    plugin_panel_in(&host, &wasm, &settings, FUEL, Rc::new(HalfEm)).unwrap()
}

/// Gives both panels what `world` has next, and says what became of it.
fn give(world: &mut Broken, given: Given, wasm: &mut TestPanel, native: &mut Positions) {
    match given {
        Given::Rows {
            now,
            starting_over,
            changes,
        } => {
            let step = (now, starting_over);
            hand(native, world.sets(), step, &changes).unwrap();
            hand(&mut wasm.node, world.sets(), step, &changes).unwrap();
        }
        Given::Names(data) => {
            let data = AppData {
                name: MARKET.into(),
                data,
            };
            let was_read = native.app_data(&data).is_ok();
            let same = wasm.panel.app_data(data, Licence::default());
            assert_eq!(same.is_ok(), was_read, "{same:?}");
            world.heard(was_read);
        }
    }
}

fn live_through(seed: u64, steps: usize) -> usize {
    let (mut wasm, mut native) = (module(), Positions::new());
    let mut world = Broken::new(seed);
    for given in world.first() {
        give(&mut world, given, &mut wasm, &mut native);
    }
    let mut good = 0;
    for step in 0..steps {
        for given in world.next() {
            give(&mut world, given, &mut wasm, &mut native);
        }
        let tab = Tab::ALL[world.below(4)];
        native.tab = tab;
        native.renew();
        let drawn = view(&mut native, &VIEW);
        let said: Vec<String> = texts(&drawn.commands)
            .into_iter()
            .map(|drawn| drawn.text)
            .collect();
        let at = format!("{seed}/{step}: {said:?}");
        if world.is_good() {
            good += 1;
            assert!(!said.contains(&"Loading".to_owned()), "{at}");
            let other = MARKS[1 - world.account()];
            assert!(!said.iter().any(|text| text.contains(other)), "{at}");
        } else {
            let tabs = ["Positions", "Orders", "Balances", "History"];
            assert_eq!(said[..4], tabs, "no counts: {at}");
            assert!(said.len() <= 5, "no table: {at}");
            assert!(
                !said
                    .iter()
                    .any(|text| text.starts_with("No ") && text != "No broker")
            );
        }
        let shown = wasm.panel.view(VIEW);
        assert!(shown.is_ok(), "{at}: {shown:?}");
    }
    good
}

#[test]
fn whatever_the_rows_and_names_are_only_an_account_that_is_whole_shows() {
    let good: usize = (0..4).map(|seed| live_through(seed, 100)).sum();
    assert!(good > 100, "{good} were whole");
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
