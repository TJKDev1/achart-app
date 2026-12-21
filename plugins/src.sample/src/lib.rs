//! `src.sample`: a source of made-up bars, for trying the app without a network or an account.
//!
//! It is also the plugin to copy when you write a source. Everything it does is set by the
//! settings in `SETTINGS`, which the host checks before the node starts and the app shows as a
//! form, so the code holds no numbers a user might want to change. It draws nothing itself: the
//! chart that plots its bars picks their colours from the theme's tokens.
//!
//! When the node first updates, it makes `history` bars that end with the bar open at that time.
//! While `live` is on, each update after that adds a bar for every `interval` that started since
//! the last one. The prices are a random walk from `start`, drawn from the graph's seeded random
//! numbers, so the same seed and the same update times give the same bars. Every price is a
//! multiple of `tick`, which the price columns declare as their precision so the chart shows
//! as many decimals as the tick has, and every volume is whole.
//!
//! The output is the engine's bar schema: `time`, `open`, `high`, `low`, `close` and `volume`,
//! keyed by `time`, which is when each bar opens.

use achart_sdk::Settings;
use achart_sdk::settings_schema::{Choice, Field, Group, SettingsSchema};

use crate::sample_bars::{SampleBars, Walk};

mod sample_bars;

/// The node the settings describe.
///
/// # Errors
///
/// A message naming the setting that is missing or out of range. The host checks the settings
/// against [`SETTINGS`] first, so a plugin only sees these when a test builds it natively.
fn sample_bars(settings: &Settings) -> Result<SampleBars, String> {
    let walk = Walk {
        start: settings.f64("start")?,
        tick: settings.f64("tick")?,
        volatility: settings.f64("volatility")?,
        volume: settings.f64("volume")?,
    };
    let interval = interval_nanos(settings.str("interval")?)
        .ok_or("the interval must be one of the schema's choices")?;
    let history = usize::try_from(settings.int("history")?)
        .ok()
        .filter(|&bars| bars >= 1)
        .ok_or("the history must be at least one bar")?;
    let live = settings.bool("live")?;
    SampleBars::new(walk, interval, history, live).ok_or_else(|| {
        "the start and the tick must be positive, the volatility from 0 to 0.5 and the volume at \
         least 0"
            .into()
    })
}

/// The length of the interval `value` names, in nanoseconds, or `None` unless it is one of
/// [`INTERVAL_CHOICES`]. A choice's value is its length: a count and a unit, `m`, `h` or `d`, so
/// adding a choice needs no other change.
fn interval_nanos(value: &str) -> Option<i64> {
    const MINUTE: i64 = 60_000_000_000;
    const UNITS: [(&str, i64); 3] = [("m", MINUTE), ("h", 60 * MINUTE), ("d", 1_440 * MINUTE)];
    INTERVAL_CHOICES
        .iter()
        .find(|choice| choice.value == value)?;
    UNITS.iter().find_map(|&(suffix, unit)| {
        let count: i64 = value.strip_suffix(suffix)?.parse().ok()?;
        count.checked_mul(unit).filter(|&nanos| nanos > 0)
    })
}

/// The plugin's settings (engine ADR 0040). Their names are what [`sample_bars()`] reads, and the
/// ranges keep every price positive: a bar moves at most half its open price, and no price goes
/// below one tick.
const SETTINGS: SettingsSchema = SettingsSchema::new(&[
    Group::inputs(
        "Prices",
        &[
            Field::f64("start", "First price", 100.0, 0.01..=1_000_000.0, 1.0)
                .with_f64_slider(1.0..=1_000.0)
                .with_aliases(&["starting price", "initial price"]),
            Field::f64("tick", "Tick size", 0.01, 0.000_000_01..=10_000.0, 0.01)
                .with_f64_slider(0.01..=10.0)
                .with_keywords(&["increment", "step"]),
            Field::f64("volatility", "Volatility", 0.01, 0.0..=0.5, 0.005)
                .with_aliases(&["vol"])
                .with_keywords(&["noise"]),
            Field::f64("volume", "Average volume", 1_000.0, 0.0..=1e12, 100.0)
                .with_f64_slider(0.0..=100_000.0)
                .with_aliases(&["mean volume"]),
        ],
    ),
    Group::inputs(
        "Bars",
        &[
            Field::choice("interval", "Interval", "1h", INTERVAL_CHOICES)
                .primary()
                .with_aliases(&["timeframe"])
                .with_keywords(&["period", "bar duration"]),
            Field::int("history", "Initial bars", 500, 1..=10_000, 50)
                .with_unit("bars")
                .with_keywords(&["history", "lookback"]),
            Field::bool("live", "Live bars", true)
                .primary()
                .with_help("Add a new bar each interval")
                .with_keywords(&["streaming", "real time"]),
        ],
    ),
]);

/// The options of the `interval` setting. [`interval_nanos`] reads each value as a length.
const INTERVAL_CHOICES: &[Choice] = &[
    Choice {
        value: "1m",
        label: "1 minute",
    },
    Choice {
        value: "5m",
        label: "5 minutes",
    },
    Choice {
        value: "15m",
        label: "15 minutes",
    },
    Choice {
        value: "1h",
        label: "1 hour",
    },
    Choice {
        value: "4h",
        label: "4 hours",
    },
    Choice {
        value: "1d",
        label: "1 day",
    },
];

achart_sdk::compute_plugin!(
    sample_bars,
    id = "src.sample",
    name = "Sample",
    settings = SETTINGS
);

#[cfg(test)]
mod tests;
