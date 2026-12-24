//! What the user can set, and what the app sets when it adds the broker.

use achart_sdk::Settings;
use achart_sdk::settings_schema::{Field, Group, SettingsSchema};

use crate::Costs;
use crate::keeper::Wanted;

/// The largest number a setting can count exactly up to.
const MANY: i64 = 1_000_000;

pub(crate) const SETTINGS: SettingsSchema = SettingsSchema::new(&[
    Group::inputs(
        "Account",
        &[
            Field::f64("balance", "Balance", 10_000.0, 0.0..=1e12, 1_000.0)
                .primary()
                .with_help("The cash a new account starts with")
                .with_keywords(&["cash", "money", "funds"]),
            Field::f64("fee", "Fee", 0.4, 0.0..=10.0, 0.01)
                .primary()
                .with_unit("%")
                .with_help("What each trade costs")
                .with_keywords(&["commission", "cost"]),
            Field::f64("slippage", "Slippage", 0.05, 0.0..=10.0, 0.01)
                .primary()
                .with_unit("%")
                .with_help("How much worse than the last price a market order fills"),
        ],
    ),
    Group::inputs(
        "Saved as",
        &[
            Field::text("account", "Name", "Paper")
                .advanced()
                .not_local()
                .with_help("Another name is another account"),
            Field::text("market", "Market", "")
                .advanced()
                .not_local()
                .with_help("An account trades one market"),
            Field::bool("market_terms", "Wait for the steps", false)
                .advanced()
                .with_help("The source says the market's steps and smallest order"),
            Field::int("resets", "Resets", 0, 0..=MANY, 1)
                .advanced()
                .with_help("Each one starts the account over"),
        ],
    ),
]);

/// The account that `settings` ask for, and whether the source says its market's steps.
///
/// # Errors
///
/// A message naming the setting that is wrong. The host checks them against [`SETTINGS`] first.
pub(crate) fn wanted(settings: &Settings) -> Result<(Wanted, bool), String> {
    let costs = Costs::new(
        millionths(settings.f64("fee")?),
        millionths(settings.f64("slippage")?),
    );
    let name = settings.str("account")?.trim();
    if name.is_empty() {
        return Err("the account needs a name".into());
    }
    let resets = settings.int("resets")?;
    let wanted = Wanted {
        name: name.to_owned(),
        market: settings.str("market")?.to_owned(),
        costs: costs.ok_or("the fee and the slippage must be under 100 %")?,
        balance: settings.f64("balance")?,
        resets: u64::try_from(resets).map_err(|error| format!("the resets: {error}"))?,
    };
    Ok((wanted, settings.bool("market_terms")?))
}

/// A share in percent as millionths, to the nearest.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the schema keeps a share between 0 and 10 %, and a cast stops at the ends"
)]
fn millionths(percent: f64) -> u32 {
    (percent * 10_000.0).round() as u32
}

#[cfg(test)]
mod tests;
