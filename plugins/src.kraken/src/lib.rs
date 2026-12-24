//! `src.kraken`: a pair's bars from Kraken's public market data, live.
//!
//! The node loads the pair's history from Kraken's REST API and follows the forming bar over
//! its WebSocket (the `source` module). Its output is the engine's bar schema: `time`, `open`,
//! `high`, `low`, `close` and `volume` in the base currency, keyed by `time`, when each bar
//! opens. Kraken writes prices as decimals; each becomes the nearest `f64`, which keeps 15
//! significant digits exactly (`json::decimal`).
//!
//! A second output names the market and has its smallest order and the steps of its prices and sizes
//! (the `terms` module), which a broker needs and a chart doesn't read.
//!
//! Its catalog lists Kraken's spot pairs for the app's picker (the `catalog` module), and each
//! entry sets `pair` and offers every interval.
//!
//! It quotes the pairs of a watchlist, their last prices and 24-hour changes, over one connection
//! (the `quotes` module).
//!
//! It needs the network to `api.kraken.com` and `ws.kraken.com` and no other host, storage for
//! the catalog's copy of the pair list, and no key: the data is public. The README says what
//! Kraken's terms allow.

use achart_sdk::Settings;
use achart_sdk::services::{Provided, Services};
use achart_sdk::settings_schema::{Choice, Field, Group, SettingsSchema};

use crate::catalog::KrakenCatalog;
use crate::kraken::{Interval, pair_name};
use crate::quotes::kraken_quotes;
use crate::source::KrakenSource;

mod backoff;
mod bars;
mod catalog;
mod connection;
mod json;
mod kraken;
mod quotes;
mod source;
mod terms;

/// The service the catalog serves.
const SERVICE: &str = achart_sdk::catalog::SERVICE;

/// The interval a new chart gets, and the first a catalog entry offers.
const DEFAULT_INTERVAL: &str = "1h";

/// The node the settings describe.
///
/// # Errors
///
/// A message naming the setting that is wrong. The host checks the interval against
/// [`SETTINGS`] first; the pair is text, so only this checks it.
fn kraken_source(settings: &Settings) -> Result<KrakenSource, String> {
    let (pair, interval) = market(settings)?;
    Ok(KrakenSource::new(pair, interval))
}

/// The pair and interval `settings` name.
fn market(settings: &Settings) -> Result<(String, Interval), String> {
    let pair = settings.str("pair")?;
    let pair = pair_name(pair).ok_or_else(|| {
        format!("the pair must be a base and a quote joined by `/`, such as BTC/USD, not {pair:?}")
    })?;
    let interval = Interval::from_setting(settings.str("interval")?)
        .ok_or("the interval must be one of the schema's choices")?;
    Ok((pair, interval))
}

/// The catalog. It lists every pair whatever the settings, so it reads none.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's catalog functions return a Result"
)]
fn kraken_catalog(_settings: &Settings) -> Result<KrakenCatalog, String> {
    Ok(KrakenCatalog::new())
}

/// The plugin's settings (engine ADR 0040, ADR 0062), both inputs.
const SETTINGS: SettingsSchema = SettingsSchema::new(&[Group::inputs(
    "Market",
    &[
        Field::text("pair", "Pair", "BTC/USD")
            .primary()
            .not_local()
            .with_aliases(&["symbol"])
            .with_keywords(&["market", "ticker"]),
        Field::choice("interval", "Interval", DEFAULT_INTERVAL, INTERVAL_CHOICES)
            .primary()
            .not_local()
            .with_aliases(&["timeframe"])
            .with_keywords(&["period", "bar duration"]),
    ],
)]);

/// The options of the `interval` setting, in the order of `kraken::INTERVALS`, whose minutes each
/// value names.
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
        value: "30m",
        label: "30 minutes",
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
    Choice {
        value: "1w",
        label: "1 week",
    },
    Choice {
        value: "15d",
        label: "15 days",
    },
];

const SERVICES: Services = Services {
    provides: &[
        Provided {
            name: SERVICE,
            version: achart_sdk::catalog::VERSION,
        },
        Provided {
            name: achart_sdk::quotes::SERVICE,
            version: achart_sdk::quotes::VERSION,
        },
    ],
    needs: &[],
};

achart_sdk::compute_plugin!(
    kraken_source,
    id = "src.kraken",
    name = "Kraken",
    settings = SETTINGS,
    services = SERVICES,
    catalog = kraken_catalog,
    quotes = kraken_quotes,
    permissions = [
        achart_sdk::Permission::Net(&[kraken::REST_HOST, kraken::WS_HOST]),
        // For the catalog's stored list of pairs; the nodes and the quotes store nothing.
        achart_sdk::Permission::Storage,
    ],
);

#[cfg(test)]
mod tests;
