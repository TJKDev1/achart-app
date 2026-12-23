use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_market_series::Candles as EngineCandles;
use achart_sdk::Settings;
use achart_sdk::settings_schema::ToSchema;

use super::Candles;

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
fn the_plugin_declares_these_settings() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(
        read_settings_schema(&wasm),
        Ok(Some(Candles::SETTINGS.to_schema()))
    );
}

#[test]
fn the_engines_settings_keep_their_names_and_defaults() {
    let ours = Candles::SETTINGS.to_schema();
    for theirs in EngineCandles::SETTINGS.to_schema().fields() {
        let field = ours.field(&theirs.name).expect(&theirs.name);
        assert_eq!(field.kind, theirs.kind, "{}", theirs.name);
        assert_eq!(field.label, theirs.label);
    }
}

/// `settings` over the defaults, as the engine's candles take them, less Up and Down.
fn engine(settings: &[(&str, &str)]) -> Settings {
    let defaults = Candles::SETTINGS.to_schema().defaults();
    let settings = settings
        .iter()
        .fold(defaults, |all, &(name, value)| all.with(name, value));
    Candles::engine(&settings).with("up", "").with("down", "")
}

#[test]
fn a_directions_colour_goes_to_its_parts_without_one_of_their_own() {
    assert_eq!(
        engine(&[("up", "#00ff00")]),
        engine(&[
            ("up_body", "#00ff00"),
            ("up_border", "#00ff00"),
            ("up_wick", "#00ff00"),
        ])
    );
    assert_eq!(
        engine(&[("down", "#ff0000"), ("down_wick", "#808080")]),
        engine(&[
            ("down_body", "#ff0000"),
            ("down_border", "#ff0000"),
            ("down_wick", "#808080"),
        ])
    );
}

#[test]
fn the_themes_colours_and_older_candles_draw_as_the_engines_do() {
    let defaults = Candles::SETTINGS.to_schema().defaults();
    assert_eq!(Candles::engine(&defaults), defaults);
    let older = EngineCandles::SETTINGS.to_schema().defaults();
    assert_eq!(Candles::engine(&older), older);
}
