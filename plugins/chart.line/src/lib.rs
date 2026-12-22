//! A line, `chart.line`: the engine's [`Line`] as a series plugin (engine ADR 0065).
//!
//! It draws one column of its input, `close` unless set, in the theme's line tokens. The app
//! bundles it for the series that draw a single value, such as another symbol compared on a
//! chart; it puts none on a chart by itself yet.

use achart_sdk::series::Line;

achart_sdk::series_plugin!(
    Line,
    id = "chart.line",
    name = "Line",
    settings = Line::SETTINGS
);

#[cfg(test)]
mod tests;
