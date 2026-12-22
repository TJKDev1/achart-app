//! Trend lines, `tool.trendline`: the engine's [`Trendline`] as a drawing tool (engine ADR 0048).
//!
//! A line follows the theme through `color.drawing`, `width.drawing` and `dash.drawing`. Its
//! saved state is the engine's own, so a line reads the same in any plugin built on [`Trendline`].

use achart_sdk::tools::Trendline;

achart_sdk::tool_plugin!(
    Trendline,
    id = "tool.trendline",
    name = "Trend line",
    icon = "trend-line"
);

#[cfg(test)]
mod tests;
