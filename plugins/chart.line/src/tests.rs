use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_sdk::series::Line;
use achart_sdk::settings_schema::ToSchema;

/// Fuel for each call, far more than a Bind takes.
const FUEL: u64 = 100_000_000;

// The engine's own `plugins/line` checks that this code draws as the native line does. These
// check what the app relies on: the id it places series by, and the settings it starts them with.

#[test]
fn the_plugin_is_a_series_named_chart_line() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(plugin_series(&wasm, FUEL).unwrap().kind(), "chart.line");
}

#[test]
fn the_plugin_declares_the_native_line_settings() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(
        read_settings_schema(&wasm),
        Ok(Some(Line::SETTINGS.to_schema()))
    );
}
