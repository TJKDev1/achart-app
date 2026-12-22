//! Volume bars, `chart.volume`: the engine's [`Histogram`] of the `volume` column as a series
//! plugin (engine ADR 0065).
//!
//! Each bar runs from 0 to its volume, in the theme's volume tokens by whether the bar closed at
//! or above its open. The series reads one input with `open`, `close` and `volume` columns keyed
//! by time, and a missing volume draws nothing. The app puts one under the price of a new
//! workspace's chart.

use achart_sdk::Settings;
use achart_sdk::core::Dataset;
use achart_sdk::draw::theme::ColorToken;
use achart_sdk::series::{Bound, Drawn, Histogram, LegendValue, Series, SeriesError};
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};
use achart_sdk::view::Frame;

/// The histogram, fixed to the `volume` column, a base of 0 and a colour for each direction.
/// Its other settings would let a volume series draw something other than volume.
struct Volume;

impl Volume {
    /// The settings the user can change, named as the histogram names them.
    const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::style(
        "Style",
        &[
            Field::f64("bar_fraction", "Bar width", 0.7, 0.0..=1.0, 0.05),
            Field::colour("up", "Up", "{color.volume-up}").primary(),
            Field::colour("down", "Down", "{color.volume-down}").primary(),
        ],
    )]);

    /// Adds the histogram settings the user can't change to `settings`.
    fn histogram(settings: &Settings) -> Settings {
        settings
            .clone()
            .with("column", "volume")
            .with("colors", "by-bar")
            .with("base", 0.0)
    }
}

impl Series for Volume {
    fn settings(&self) -> SettingsSchema {
        Self::SETTINGS
    }

    fn bind(&self, settings: &Settings) -> Result<Bound, SeriesError> {
        let bound = Histogram.bind(&Self::histogram(settings))?;
        Ok(Bound {
            // The bars' own colours are too faint to read a number in.
            legend: vec![LegendValue {
                input: 0,
                column: "volume".into(),
                label: "Vol".into(),
                paint: ColorToken::Text.into(),
            }],
            ..bound
        })
    }

    fn draw(
        &self,
        settings: &Settings,
        inputs: &[&Dataset],
        frame: &Frame,
    ) -> Result<Drawn, SeriesError> {
        Histogram.draw(&Self::histogram(settings), inputs, frame)
    }
}

achart_sdk::series_plugin!(Volume, id = "chart.volume", settings = Volume::SETTINGS);

#[cfg(test)]
mod tests;
