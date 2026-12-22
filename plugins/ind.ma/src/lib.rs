//! `ind.ma`: a moving average of one column, such as the close.
//!
//! The maths is the engine's: [`average`] wraps its simple and exponential averages in one node,
//! so the user switches between them with a setting. The node draws nothing itself. The app shows
//! its output with a line series, which holds the colour and the line style.
//!
//! The output has `time` and `ma`, keyed by `time`. The column has the same name for every type,
//! so a series that reads it keeps working when the user changes the type.

use achart_sdk::Settings;
use achart_sdk::core::ColumnType;
use achart_sdk::settings_schema::{Choice, Field, Group, SettingsSchema};

use crate::average::{Average, EXPONENTIAL, SIMPLE};

mod average;

/// The average the settings describe.
///
/// # Errors
///
/// A message naming the setting that is missing or out of range. The host checks the settings
/// against [`SETTINGS`] first, so a plugin only sees these when a test builds it natively.
fn moving_average(settings: &Settings) -> Result<Average, String> {
    // A length that doesn't fit becomes 0, which `Average::new` refuses.
    let length = u32::try_from(settings.int("length")?).unwrap_or(0);
    Average::new(settings.str("type")?, settings.str("source")?, length)
}

/// The plugin's settings (engine ADR 0040). The longest length is the one the engine plans for
/// its indicators (engine #454).
const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::inputs(
    "Inputs",
    &[
        Field::choice("type", "Type", EXPONENTIAL, TYPES)
            .primary()
            .with_keywords(&["simple", "exponential"]),
        Field::int("length", "Length", 20, 1..=10_000, 1)
            .primary()
            .with_int_slider(1..=200)
            .with_unit("bars")
            .with_aliases(&["period"]),
        Field::column("source", "Source", "close", &[ColumnType::F64]).with_keywords(&["column"]),
    ],
)]);

/// The options of the `type` setting, in traders' terms (`docs/SETTINGS.md` §11).
const TYPES: &[Choice] = &[
    Choice {
        value: SIMPLE,
        label: "SMA",
    },
    Choice {
        value: EXPONENTIAL,
        label: "EMA",
    },
];

achart_sdk::compute_plugin!(
    moving_average,
    id = "ind.ma",
    name = "Moving average",
    settings = SETTINGS
);

#[cfg(test)]
mod tests;
