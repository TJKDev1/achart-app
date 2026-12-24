//! `ind.rsi`: the relative strength index of one column, such as the close.
//!
//! The maths is `achart-indicator-maths`, which `ChartScript`'s `rsi` runs too, so both give
//! the same values. The node draws nothing itself. The app shows its output with a `chart.oscillator`
//! series in a pane of its own, which holds the colour and the overbought and oversold levels.
//!
//! The output has `time` and `rsi`, keyed by `time`.

use achart_sdk::Settings;
use achart_sdk::core::ColumnType;
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};

use crate::node::RelativeStrength;

mod node;

/// The index the settings describe.
///
/// # Errors
///
/// A message naming the setting that is missing or out of range. The host checks the settings
/// against [`SETTINGS`] first, so a plugin only sees these when a test builds it natively.
fn relative_strength(settings: &Settings) -> Result<RelativeStrength, String> {
    // A length that doesn't fit becomes 0, which `RelativeStrength::new` refuses.
    let length = u32::try_from(settings.int("length")?).unwrap_or(0);
    RelativeStrength::new(settings.str("source")?, length)
}

/// The plugin's settings (engine ADR 0040). The longest length is the maths crate's
/// `MAX_LENGTH`.
const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::inputs(
    "Inputs",
    &[
        Field::int("length", "Length", 14, 1..=10_000, 1)
            .primary()
            .with_int_slider(2..=50)
            .with_unit("bars")
            .with_aliases(&["period"]),
        Field::column("source", "Source", "close", &[ColumnType::F64]).with_keywords(&["column"]),
    ],
)]);

achart_sdk::compute_plugin!(
    relative_strength,
    id = "ind.rsi",
    name = "RSI",
    settings = SETTINGS
);

#[cfg(test)]
mod tests;
