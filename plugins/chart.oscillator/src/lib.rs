//! A line between two levels, `chart.oscillator`: the engine's [`Line`] as a series plugin (engine
//! ADR 0065) for an index that runs from 0 to 100, such as RSI.
//!
//! Behind the line it fills the band between the overbought and the oversold level and draws both
//! levels, across the whole pane. Its axis always holds 0 to 100, so the levels stay where they are
//! while the chart scrolls.

use achart_sdk::Settings;
use achart_sdk::core::{ColumnType, Dataset};
use achart_sdk::draw::theme::LengthToken;
use achart_sdk::draw::{Command, Point, Rect, Stroke};
use achart_sdk::series::{Bound, Drawn, Line, Series, SeriesError};
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};
use achart_sdk::view::Frame;

/// The least and the greatest value of an index the series is for.
const LEAST: f64 = 0.0;
const GREATEST: f64 = 100.0;

/// The line and its levels.
struct Oscillator;

impl Oscillator {
    /// The settings the user can change. The first three are the line's own, named as it reads
    /// them.
    const SETTINGS: SettingsSchema = SettingsSchema::new(&[
        Group::inputs(
            "Inputs",
            // An indicator with a line between levels has one column to draw.
            &[Field::column("column", "Source", "rsi", &[ColumnType::F64]).advanced()],
        ),
        // Inputs, since they say how to read the index, so a preset may hold them.
        Group::inputs(
            "Levels",
            &[
                Field::int("overbought", "Overbought", 70, 0..=100, 1)
                    .advanced()
                    .with_keywords(&["level", "upper"]),
                Field::int("oversold", "Oversold", 30, 0..=100, 1)
                    .advanced()
                    .with_keywords(&["level", "lower"]),
            ],
        ),
        Group::style(
            "Style",
            &[
                Field::colour("color", "Colour", "{color.line}").primary(),
                Field::line_style_token("line_style", "Line style", "{dash.series-1}"),
                Field::colour("level_color", "Level colour", "{color.border}").advanced(),
                Field::line_style_token("level_style", "Level style", "dashed").advanced(),
                Field::colour("band_color", "Band colour", "{color.hover}").advanced(),
            ],
        ),
    ]);
}

impl Series for Oscillator {
    fn settings(&self) -> SettingsSchema {
        Self::SETTINGS
    }

    fn bind(&self, settings: &Settings) -> Result<Bound, SeriesError> {
        let mut bound = Line.bind(settings)?;
        bound.fit.include.extend([LEAST, GREATEST]);
        Ok(bound)
    }

    fn draw(
        &self,
        settings: &Settings,
        inputs: &[&Dataset],
        frame: &Frame,
    ) -> Result<Drawn, SeriesError> {
        let line = Line.draw(settings, inputs, frame)?;
        let mut commands = levels(settings, frame)?;
        commands.extend(line.commands);
        Ok(Drawn { commands, ..line })
    }
}

/// The band between the two levels of `settings`, then a line at each, from one side of `frame` to
/// the other. A level with no place on the axis, such as 0 on a logarithmic one, has no line, and
/// the band needs both.
fn levels(settings: &Settings, frame: &Frame) -> Result<Vec<Command>, SeriesError> {
    let y_of = |name: &str| -> Result<f32, SeriesError> {
        #[expect(clippy::cast_precision_loss, reason = "a level is at most 100")]
        let level = settings.int(name)? as f64;
        Ok(pixel(frame.y.pixel_of(level)))
    };
    let mut places = vec![y_of("overbought")?, y_of("oversold")?];
    places.retain(|y| y.is_finite());
    let across = frame.x.pixels();
    let (left, right) = (pixel(across.min()), pixel(across.max()));
    let mut commands = Vec::new();
    if let [overbought, oversold] = places[..] {
        // The user may set the levels the other way round.
        let top = overbought.min(oversold);
        commands.push(Command::FillRects {
            color: achart_sdk::paint_setting(settings, "band_color")?,
            rects: vec![Rect {
                x: left,
                y: top,
                width: right - left,
                height: overbought.max(oversold) - top,
            }],
        });
    }
    let line_at = |y: f32| [Point::new(left, y), Point::new(right, y)];
    commands.push(Command::Segments {
        stroke: Stroke {
            color: achart_sdk::paint_setting(settings, "level_color")?,
            width: LengthToken::ThinLineWidth.into(),
            dash: achart_sdk::dash_setting(settings, "level_style")?,
        },
        segments: places.into_iter().map(line_at).collect(),
    });
    Ok(commands)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a plot's pixels are far below what an f32 holds exactly"
)]
const fn pixel(at: f64) -> f32 {
    at as f32
}

achart_sdk::series_plugin!(
    Oscillator,
    id = "chart.oscillator",
    name = "Oscillator",
    settings = Oscillator::SETTINGS
);

#[cfg(test)]
mod tests;
