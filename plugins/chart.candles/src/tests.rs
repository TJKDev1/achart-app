use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_market_series::Candles as EngineCandles;
use achart_sdk::Settings;
use achart_sdk::core::{Column, ColumnValues, Dataset, Timestamp};
use achart_sdk::draw::theme::ColorToken;
use achart_sdk::series::Series;
use achart_sdk::settings_schema::ToSchema;
use achart_sdk::view::{Frame, LinearScale, Span, TimeScale, XScale, YScale};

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

/// A bar that rises and one that falls.
fn bars() -> Dataset {
    let prices = |name: &str, values: [f64; 2]| Column::new(name, ColumnValues::F64(values.into()));
    let times = [3, 6].map(Timestamp).to_vec();
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times)),
            prices("open", [20.0, 60.0]),
            prices("high", [70.0, 80.0]),
            prices("low", [10.0, 20.0]),
            prices("close", [60.0, 30.0]),
        ],
        Some("time"),
    )
    .unwrap()
}

#[test]
fn the_engines_candles_draw_with_the_directions_colours() {
    let pixels = Span::new(0.0, 100.0);
    let frame = Frame {
        x: XScale::Time(TimeScale::new(Timestamp(0), Timestamp(10), pixels).unwrap()),
        y: YScale::Linear(LinearScale::new(pixels, Span::new(100.0, 0.0)).unwrap()),
    };
    let ours = Candles
        .settings()
        .defaults()
        .with("up", "#00ff00")
        .with("down", "#ff0000");
    let theirs = ["body", "border", "wick"].into_iter().fold(
        EngineCandles.settings().defaults(),
        |all, part| {
            all.with(format!("up_{part}"), "#00ff00")
                .with(format!("down_{part}"), "#ff0000")
        },
    );
    let bars = bars();
    let drawn = Candles.draw(&ours, &[&bars], &frame).unwrap();
    assert!(!drawn.commands.is_empty());
    assert_eq!(
        drawn,
        EngineCandles.draw(&theirs, &[&bars], &frame).unwrap()
    );

    let bound = Candles.bind(&ours).unwrap();
    let mut expected = EngineCandles.bind(&theirs).unwrap();
    assert!(!bound.inputs.is_empty());
    assert_eq!(bound.legend.len(), 4, "O, H, L and C");
    for (value, label) in expected.legend.iter_mut().zip(["O", "  H", "  L", "  C"]) {
        value.paint = ColorToken::Text.into();
        label.clone_into(&mut value.label);
    }
    assert_eq!(
        bound, expected,
        "the engine's, with the legend's values as text and further apart"
    );
}
