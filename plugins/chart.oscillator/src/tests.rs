use achart_host_wasmtime::testing::{plugin_series, read_settings_schema};
use achart_sdk::Settings;
use achart_sdk::core::{Column, ColumnValues, Dataset, Timestamp};
use achart_sdk::draw::theme::{ColorToken, LengthToken};
use achart_sdk::draw::{Command, Dash, Paint, Point, Rect, Stroke};
use achart_sdk::series::{Line, Series};
use achart_sdk::settings_schema::ToSchema;
use achart_sdk::view::{FitColumn, Frame, LinearScale, Span, TimeScale, XScale, YScale};

use super::Oscillator;

/// Fuel for each call, far more than a Bind takes.
const FUEL: u64 = 100_000_000;

/// An index of 50, 80, 60 and 20 at times 1 to 4.
fn index() -> Dataset {
    let times = (1..=4).map(Timestamp).collect();
    let values = vec![50.0, 80.0, 60.0, 20.0];
    Dataset::new(
        vec![
            Column::new("time", ColumnValues::Timestamp(times)),
            Column::new("rsi", ColumnValues::F64(values)),
        ],
        Some("time"),
    )
    .unwrap()
}

/// Times 0 to 10 from pixel 5 to 105, and 0 to 100 up 200 pixels.
fn frame() -> Frame {
    let across = Span::new(5.0, 105.0);
    let values = Span::new(0.0, 100.0);
    Frame {
        x: XScale::Time(TimeScale::new(Timestamp(0), Timestamp(10), across).unwrap()),
        y: YScale::Linear(LinearScale::new(values, Span::new(200.0, 0.0)).unwrap()),
    }
}

fn defaults() -> Settings {
    Oscillator::SETTINGS.to_schema().defaults()
}

/// The band's rectangle and the two levels' lines.
fn levels(settings: &Settings) -> (Rect, Vec<[Point; 2]>) {
    let drawn = Oscillator.draw(settings, &[&index()], &frame()).unwrap();
    let [
        Command::FillRects { rects, .. },
        Command::Segments { segments, .. },
        ..,
    ] = &drawn.commands[..]
    else {
        panic!("the band, then the levels: {:?}", drawn.commands);
    };
    (rects[0], segments.clone())
}

#[test]
fn the_levels_and_the_band_between_them_lie_behind_the_line() {
    let settings = defaults();
    let drawn = Oscillator.draw(&settings, &[&index()], &frame()).unwrap();
    let line = Line.draw(&settings, &[&index()], &frame()).unwrap();
    // 70 is at pixel 60 and 30 at 140.
    let across = |y: f32| [Point::new(5.0, y), Point::new(105.0, y)];
    let mut expected = vec![
        Command::FillRects {
            color: Paint::Token(ColorToken::Hover),
            rects: vec![Rect {
                x: 5.0,
                y: 60.0,
                width: 100.0,
                height: 80.0,
            }],
        },
        Command::Segments {
            stroke: Stroke {
                color: Paint::Token(ColorToken::AxisText),
                width: LengthToken::ThinLineWidth.into(),
                dash: Dash::DASHED,
            },
            segments: vec![across(60.0), across(140.0)],
        },
    ];
    assert!(!line.commands.is_empty());
    expected.extend(line.commands);
    assert_eq!(drawn.commands, expected);
    assert_eq!(drawn.shapes, line.shapes, "a press finds the line alone");
}

#[test]
fn the_levels_move_and_may_cross() {
    for (overbought, oversold) in [(80, 25), (25, 80)] {
        let settings = defaults()
            .with("overbought", i64::from(overbought))
            .with("oversold", i64::from(oversold));
        let (band, lines) = levels(&settings);
        let expected = Rect {
            y: 40.0,
            height: 110.0,
            ..band
        };
        assert_eq!(band, expected, "80 to 25");
        let places = lines.iter().map(|[from, _]| from.y).collect::<Vec<_>>();
        let expected = [overbought, oversold].map(|level: u8| 200.0 - 2.0 * f32::from(level));
        assert_eq!(places, expected);
    }
}

#[test]
fn the_axis_holds_the_whole_range_and_the_legend_the_lines_value() {
    let settings = defaults();
    let bound = Oscillator.bind(&settings).unwrap();
    let line = Line.bind(&settings).unwrap();
    assert_eq!(bound.fit.include, [0.0, 100.0]);
    let column = FitColumn {
        input: 0,
        column: "rsi".into(),
    };
    assert_eq!(bound.fit.columns, [column]);
    assert_eq!((bound.inputs, bound.legend), (line.inputs, line.legend));
}

#[test]
fn the_module_is_the_series_with_its_settings() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let plugin = plugin_series(&wasm, FUEL).unwrap();
    assert_eq!(plugin.kind(), "chart.oscillator");
    let schema = Oscillator::SETTINGS.to_schema();
    assert_eq!(read_settings_schema(&wasm), Ok(Some(schema)));
}
