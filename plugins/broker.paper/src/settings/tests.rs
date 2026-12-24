//! Tests of what the settings make.

use achart_sdk::Settings;
use achart_sdk::settings_schema::ToSchema as _;

use super::{SETTINGS, wanted};
use crate::Costs;
use crate::keeper::Wanted;

fn defaults() -> Settings {
    SETTINGS.to_schema().defaults()
}

#[test]
fn the_defaults_are_an_account_of_ten_thousand() {
    let expected = Wanted {
        name: "Paper".into(),
        market: String::new(),
        costs: Costs::new(4_000, 500).unwrap(),
        balance: 10_000.0,
        resets: 0,
    };
    assert_eq!(wanted(&defaults()), Ok((expected, false)));
}

#[test]
fn every_setting_counts() {
    let settings = defaults()
        .with("account", " Second ")
        .with("market", "src.kraken:BTC/USD")
        .with("balance", 5.5)
        .with("fee", 0.26)
        .with("slippage", 0.0)
        .with("resets", 3_i64)
        .with("market_terms", true);
    let expected = Wanted {
        name: "Second".into(),
        market: "src.kraken:BTC/USD".into(),
        costs: Costs::new(2_600, 0).unwrap(),
        balance: 5.5,
        resets: 3,
    };
    assert_eq!(wanted(&settings), Ok((expected, true)));
}

#[test]
fn what_makes_no_account_is_refused() {
    for settings in [
        defaults().with("account", "  "),
        defaults().with("fee", 100.0),
        defaults().with("slippage", 1e9),
        defaults().with("resets", -1_i64),
        Settings::new(),
    ] {
        assert!(wanted(&settings).is_err(), "{settings:?}");
    }
}
