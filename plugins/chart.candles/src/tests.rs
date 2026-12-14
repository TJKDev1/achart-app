use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_market_series::Candles;
use achart_sdk::settings_schema::ToSchema;

/// Fuel for each call, far more than a Bind takes.
const FUEL: u64 = 100_000_000;

// The engine's own `plugins/candles` checks that this code draws as the native candles do. These
// check what the app relies on: the id it places series by, and the settings it starts them with.

#[test]
fn the_plugin_is_a_series_named_chart_candles() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(plugin_series(&wasm, FUEL).unwrap().kind(), "chart.candles");
}

#[test]
fn the_plugin_declares_the_native_candles_settings() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(
        read_settings_schema(&wasm),
        Ok(Some(Candles::SETTINGS.to_schema()))
    );
}
