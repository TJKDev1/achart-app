use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_sdk::Settings;
use achart_sdk::core::{Column, ColumnValues, Dataset, Timestamp};
use achart_sdk::draw::theme::ColorToken;
use achart_sdk::draw::{Command, Paint, Rect};
use achart_sdk::series::{LegendValue, Series};
use achart_sdk::settings_schema::ToSchema;
use achart_sdk::view::{FitColumn, Frame, LinearScale, Span, TimeScale, XScale, YScale};

use super::Volume;

/// Fuel for each call, far more than a Bind takes.
const FUEL: u64 = 100_000_000;

/// Bars at times 1 to 5 that rise, stay flat, fall, have no volume and have no value for it.
fn bars() -> Dataset {
    let numbers =
        |name: &str, values: [f64; 5]| Column::new(name, ColumnValues::F64(values.to_vec()));
    let times = (1..=5).map(Timestamp).collect();
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times)),
            numbers("open", [10.0, 10.0, 10.0, 10.0, 10.0]),
            numbers("close", [11.0, 10.0, 9.0, 11.0, 11.0]),
            numbers("volume", [40.0, 60.0, 80.0, 0.0, f64::NAN]),
        ],
        Some("time"),
    )
    .unwrap()
}

/// Times 0 to 10 across 100 pixels and volumes 0 to 100 up 100 pixels.
fn frame() -> Frame {
    let pixels = Span::new(0.0, 100.0);
    Frame {
        x: XScale::Time(TimeScale::new(Timestamp(0), Timestamp(10), pixels).unwrap()),
        y: YScale::Linear(LinearScale::new(pixels, Span::new(100.0, 0.0)).unwrap()),
    }
}

/// The bars drawn in each colour, each with its middle, top, width and height in pixels.
fn drawn(settings: &Settings) -> Vec<(Paint, Vec<[f32; 4]>)> {
    let drawn = Volume.draw(settings, &[&bars()], &frame()).unwrap();
    drawn
        .commands
        .into_iter()
        .map(|command| {
            let Command::FillRects { color, rects } = command else {
                panic!("volume draws rectangles only: {command:?}");
            };
            let sizes = |rect: &Rect| {
                [rect.x + rect.width / 2.0, rect.y, rect.width, rect.height].map(f32::round)
            };
            // A bar without volume may leave a rectangle of no height, which shows nothing.
            let bars = rects.iter().filter(|rect| rect.height > 0.0);
            (color, bars.map(sizes).collect())
        })
        .collect()
}

#[test]
fn bars_stand_on_zero_in_the_colour_of_their_direction() {
    let defaults = Volume.settings().defaults();
    assert_eq!(
        drawn(&defaults),
        [
            (
                ColorToken::VolumeUp.into(),
                vec![[10.0, 60.0, 7.0, 40.0], [20.0, 40.0, 7.0, 60.0]]
            ),
            (ColorToken::VolumeDown.into(), vec![[30.0, 20.0, 7.0, 80.0]]),
        ],
        "a flat bar counts as up, and a bar with no volume draws nothing"
    );
}

#[test]
fn the_settings_change_the_width_and_the_colours() {
    let settings = Volume
        .settings()
        .defaults()
        .with("bar_fraction", 0.4)
        .with("up", "{color.series-1}")
        .with("down", "{color.series-2}");
    assert_eq!(
        drawn(&settings),
        [
            (
                ColorToken::Series1.into(),
                vec![[10.0, 60.0, 4.0, 40.0], [20.0, 40.0, 4.0, 60.0]]
            ),
            (ColorToken::Series2.into(), vec![[30.0, 20.0, 4.0, 80.0]]),
        ]
    );
}

#[test]
fn the_axis_fits_the_volume_from_zero_and_the_legend_reads_vol() {
    let bound = Volume.bind(&Volume.settings().defaults()).unwrap();
    let [input] = bound.inputs.as_slice() else {
        panic!("volume reads one input: {bound:?}");
    };
    let mut names: Vec<&str> = input.columns.iter().map(|one| one.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["close", "open", "volume"]);
    assert_eq!(
        bound.fit.columns,
        [FitColumn {
            input: 0,
            column: "volume".into(),
        }],
        "the prices don't stretch the axis"
    );
    assert_eq!(bound.fit.include, [0.0]);
    assert_eq!(
        bound.legend,
        [LegendValue {
            input: 0,
            column: "volume".into(),
            label: "Vol".into(),
            paint: ColorToken::Text.into(),
        }]
    );
}

#[test]
fn the_plugin_is_a_series_named_chart_volume_with_these_settings() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    assert_eq!(plugin_series(&wasm, FUEL).unwrap().kind(), "chart.volume");
    assert_eq!(
        read_settings_schema(&wasm),
        Ok(Some(Volume::SETTINGS.to_schema()))
    );
}
