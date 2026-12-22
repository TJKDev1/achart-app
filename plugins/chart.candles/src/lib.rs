//! Candles, `chart.candles`: the engine's [`Candles`] from `achart-market-series` as a series
//! plugin (engine ADR 0065).
//!
//! Each candle has a body from open to close and a wick from high to low, in the theme's candle
//! tokens. The one setting is how much of the space between bars a body fills. The series reads
//! one input with `open`, `high`, `low` and `close` columns keyed by time, as every source the
//! app bundles gives, and the app puts one on the main pane of each chart.

use achart_market_series::Candles;

achart_sdk::series_plugin!(
    Candles,
    id = "chart.candles",
    name = "Candles",
    settings = Candles::SETTINGS
);

#[cfg(test)]
mod tests;
