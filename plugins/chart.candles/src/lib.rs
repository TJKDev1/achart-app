//! Candles, `chart.candles`: the engine's [`Candles`](EngineCandles) from `achart-market-series` as
//! a series plugin (engine ADR 0065).
//!
//! Each candle has a body from open to close and a wick from high to low, in the theme's candle
//! tokens. Up and Down each colour the whole candle. A body, border or wick with a colour of its
//! own keeps it. The series reads one input with `open`, `high`, `low` and `close` columns keyed by
//! time, as every source the app bundles gives, and the app puts one on the main pane of each
//! chart.

use achart_market_series::Candles as EngineCandles;
use achart_sdk::Settings;
use achart_sdk::core::Dataset;
use achart_sdk::draw::theme::ColorToken;
use achart_sdk::series::{Bound, Drawn, Series, SeriesError};
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};
use achart_sdk::view::Frame;

/// The colours of a direction's parts, as the engine's candles name them, with their defaults.
type Parts = [(&'static str, &'static str); 3];

const UP: &str = "{color.candle-up-border}";
const UP_PARTS: Parts = [
    ("up_body", "{color.candle-up-body}"),
    ("up_border", UP),
    ("up_wick", "{color.candle-up-wick}"),
];
const DOWN: &str = "{color.candle-down-border}";
const DOWN_PARTS: Parts = [
    ("down_body", "{color.candle-down-body}"),
    ("down_border", DOWN),
    ("down_wick", "{color.candle-down-wick}"),
];

const FOLLOWS_UP: &str = "Follows Up unless set";
const FOLLOWS_DOWN: &str = "Follows Down unless set";

/// The engine's candles, with one colour for each direction before those of its parts.
struct Candles;

impl Candles {
    /// The settings the user can change. All but `up` and `down` are the engine's.
    const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::style(
        "Style",
        &[
            // The border shows on a hollow candle too, so its colour is the candle's.
            Field::colour("up", "Up", UP).primary(),
            Field::colour("down", "Down", DOWN).primary(),
            Field::bool("hollow", "Hollow up candles", false).with_keywords(&["filled", "body"]),
            Field::f64("body_fraction", "Body width", 0.7, 0.0..=1.0, 0.05),
            Field::colour(UP_PARTS[0].0, "Up body", UP_PARTS[0].1)
                .with_help(FOLLOWS_UP)
                .advanced(),
            Field::colour(UP_PARTS[1].0, "Up border", UP_PARTS[1].1)
                .with_help(FOLLOWS_UP)
                .advanced(),
            Field::colour(UP_PARTS[2].0, "Up wick", UP_PARTS[2].1)
                .with_help(FOLLOWS_UP)
                .advanced(),
            Field::colour(DOWN_PARTS[0].0, "Down body", DOWN_PARTS[0].1)
                .with_help(FOLLOWS_DOWN)
                .advanced(),
            Field::colour(DOWN_PARTS[1].0, "Down border", DOWN_PARTS[1].1)
                .with_help(FOLLOWS_DOWN)
                .advanced(),
            Field::colour(DOWN_PARTS[2].0, "Down wick", DOWN_PARTS[2].1)
                .with_help(FOLLOWS_DOWN)
                .advanced(),
        ],
    )]);

    /// `settings` as the engine's candles take them: a direction's colour, where it isn't the
    /// theme's, on each of its parts that has the theme's.
    fn engine(settings: &Settings) -> Settings {
        let mut engine = settings.clone();
        let directions = [("up", UP, UP_PARTS), ("down", DOWN, DOWN_PARTS)];
        for (direction, of_theme, parts) in directions {
            // A workspace saved before this setting may hold candles without it.
            let Ok(colour) = settings.str(direction) else {
                continue;
            };
            if colour == of_theme {
                continue;
            }
            for (part, of_theme) in parts {
                if settings.str(part) == Ok(of_theme) {
                    engine = engine.with(part, colour);
                }
            }
        }
        engine
    }
}

/// What goes before H, L and C in the legend, besides the engine's one space, so that the four
/// values read apart. Remove this once the engine spaces them (achartengine#1037).
const LEGEND_GAP: &str = "  ";

impl Series for Candles {
    fn settings(&self) -> SettingsSchema {
        Self::SETTINGS
    }

    fn bind(&self, settings: &Settings) -> Result<Bound, SeriesError> {
        let mut bound = EngineCandles.bind(&Self::engine(settings))?;
        // The engine mutes the whole O H L C row, though its values are what a trader reads.
        for (place, value) in bound.legend.iter_mut().enumerate() {
            value.paint = ColorToken::Text.into();
            if place > 0 {
                value.label.insert_str(0, LEGEND_GAP);
            }
        }
        Ok(bound)
    }

    fn draw(
        &self,
        settings: &Settings,
        inputs: &[&Dataset],
        frame: &Frame,
    ) -> Result<Drawn, SeriesError> {
        EngineCandles.draw(&Self::engine(settings), inputs, frame)
    }
}

achart_sdk::series_plugin!(
    Candles,
    id = "chart.candles",
    name = "Candles",
    settings = Candles::SETTINGS
);

#[cfg(test)]
mod tests;
