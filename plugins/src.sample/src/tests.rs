use achart_host_wasmtime::testing::{
    TestHost, compare, plugin_node, plugin_node_in, read_settings_schema,
};
use achart_sdk::core::{Graph, NodeDescription, Timestamp};
use achart_sdk::host::source::ConnectionState;
use achart_sdk::settings_schema::FieldKind;
use achart_sdk::settings_schema::ToSchema;
use achart_sdk::{Settings, SettingsCodec};

use crate::{INTERVAL_CHOICES, SETTINGS, interval_nanos, sample_bars};

/// Fuel for each request: enough for the most history the schema allows.
const FUEL: u64 = 100_000_000;

fn defaults() -> Settings {
    SETTINGS.to_schema().defaults()
}

#[test]
fn the_wasm_build_makes_the_native_nodes_bars() {
    let settings = defaults().with("interval", "1m").with("history", 30_i64);
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let plugin = plugin_node(&wasm, &settings.encode().unwrap(), FUEL).unwrap();
    let native = sample_bars(&settings).unwrap();
    // A source has no inputs, so each step has no changes to send.
    let steps = vec![Vec::new(); 3];
    let outputs = compare(Box::new(native), plugin, &steps).unwrap();
    let [Some(bars)] = &outputs[..] else {
        panic!("the source has one output: {outputs:?}");
    };
    assert_eq!(bars.row_count(), 30, "the history, and no new interval");
}

#[test]
fn the_module_declares_the_schema_its_code_reads() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let schema = read_settings_schema(&wasm).unwrap();
    assert_eq!(
        schema,
        Some(SETTINGS.to_schema()),
        "the host reads the schema back"
    );
    assert!(
        sample_bars(&defaults()).is_ok(),
        "the defaults build a source"
    );
}

#[test]
fn the_host_refuses_settings_outside_the_schema() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let cases = [
        ("volatility", defaults().with("volatility", 0.9)),
        ("tick", defaults().with("tick", 0.0)),
        ("history", defaults().with("history", 0_i64)),
        ("interval", defaults().with("interval", "2m")),
    ];
    for (setting, settings) in cases {
        let Err(refusal) = plugin_node(&wasm, &settings.encode().unwrap(), FUEL) else {
            panic!("a bad {setting} was accepted");
        };
        assert!(
            refusal.message.contains(setting),
            "the refusal names {setting}: {}",
            refusal.message
        );
    }
}

#[test]
fn every_interval_choice_has_a_length() {
    let FieldKind::Choice { options, .. } = SETTINGS.groups[1].fields[0].kind else {
        panic!("the interval is a choice");
    };
    assert_eq!(options, INTERVAL_CHOICES, "the schema offers the choices");
    for choice in options {
        assert!(
            interval_nanos(choice.value).is_some(),
            "{} has a length",
            choice.value
        );
    }
    let minute = 60_000_000_000;
    let cases = [
        ("1m", Some(minute)),
        ("15m", Some(15 * minute)),
        ("4h", Some(240 * minute)),
        ("1d", Some(1_440 * minute)),
        ("2m", None),
    ];
    for (value, expected) in cases {
        assert_eq!(interval_nanos(value), expected, "{value}");
    }
}

#[test]
fn the_native_node_refuses_what_the_schema_would() {
    let cases = [
        ("no history", defaults().with("history", 0_i64)),
        ("an unknown interval", defaults().with("interval", "2m")),
        ("a start of 0", defaults().with("start", 0.0)),
        ("a tick of 0", defaults().with("tick", 0.0)),
        ("a missing setting", Settings::new()),
    ];
    for (case, settings) in cases {
        assert!(sample_bars(&settings).is_err(), "{case} is refused");
    }
}

#[test]
fn the_source_reports_it_is_connected_from_its_first_update() {
    let settings = defaults().with("history", 3_i64);
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let host = TestHost::default();
    let (node, link) = plugin_node_in(&host, &wasm, &settings.encode().unwrap(), FUEL).unwrap();
    let mut graph = Graph::with_seed(1);
    let node = graph.add_node(
        node,
        NodeDescription {
            kind: "src.sample".into(),
            settings: settings.encode().unwrap(),
            settings_version: 1,
        },
    );
    assert_eq!(link.connection(), None, "nothing before the first update");
    graph.wake(node);
    graph.step(Timestamp(0)).unwrap();
    assert_eq!(link.connection(), Some(ConnectionState::Connected));
}
