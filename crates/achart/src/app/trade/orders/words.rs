//! What the user reads of an order.

use achart_desktop::{HandOrderError, NewOrder};

use crate::numbers;

/// What a toast says of an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Said {
    pub(super) text: String,
    /// Whether it has a button that cancels the order.
    pub(super) has_cancel: bool,
    /// Whether it shows until there is more to say.
    pub(super) stays: bool,
}

impl Said {
    fn new(text: String) -> Self {
        Self {
            text,
            has_cancel: false,
            stays: false,
        }
    }

    fn with_cancel(text: String, has_cancel: bool) -> Self {
        Self {
            has_cancel,
            ..Self::new(text)
        }
    }
}

/// What the user wanted.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum What {
    New(NewOrder),
    /// This order in the place of one that rests.
    Change(NewOrder),
    Close,
    /// To cancel the order with this [name](name_of).
    Cancel(String),
}

/// What became of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Became {
    /// The broker hasn't seen it, and may not take it soon.
    Waits,
    /// It went out, and the broker says nothing yet.
    Sent,
    /// It rests with this size.
    Rests(f64),
    /// So much filled, below 0 for a sale.
    Filled(f64),
    /// The broker doesn't take it, for the reason in our words, or an empty one.
    Refused(&'static str),
    /// It ended without a fill.
    Ended(&'static str),
    /// Nobody knows.
    Unknown,
    /// It never went out.
    NotSent(HandOrderError),
    /// The user took it back before it went out.
    TakenBack,
}

/// What a market's sizes and prices look like.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Market {
    /// The currency that is traded, or nothing if nobody says.
    pub(super) base: String,
    pub(super) size_step: Option<f64>,
    pub(super) price_step: Option<f64>,
}

impl Market {
    /// `size` without its sign, such as `0.0500 BTC`.
    pub(super) fn size(&self, size: f64) -> String {
        let size = numbers::exact(size.abs(), 4, self.size_step);
        if self.base.is_empty() {
            size
        } else {
            format!("{size} {}", self.base)
        }
    }

    /// `order` with its size, such as `buy limit 0.0500 BTC`, or `buy 0.0500 BTC` at the market.
    pub(super) fn describe(&self, order: &NewOrder) -> String {
        let size = self.size(order.quantity);
        match kind_of(order.limit, order.stop) {
            "market" => format!("{} {size}", side_of(order.quantity)),
            kind => format!("{} {kind} {size}", side_of(order.quantity)),
        }
    }
}

fn side_of(size: f64) -> &'static str {
    if size < 0.0 { "sell" } else { "buy" }
}

fn kind_of(limit: Option<f64>, stop: Option<f64>) -> &'static str {
    match (limit, stop) {
        (None, None) => "market",
        (Some(_), None) => "limit",
        (None, Some(_)) => "stop",
        (Some(_), Some(_)) => "stop limit",
    }
}

/// The name of an order of `size` with these prices, such as `buy limit`.
pub(super) fn name_of(size: f64, limit: Option<f64>, stop: Option<f64>) -> String {
    format!("{} {}", side_of(size), kind_of(limit, stop))
}

/// `text` with a capital at the start.
pub(super) fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// `text`, and `why` if there is a reason.
fn because(text: &str, why: &str) -> String {
    if why.is_empty() {
        text.to_owned()
    } else {
        format!("{text} · {why}")
    }
}

/// What the user reads of `what` in `market` once it `became` that.
pub(super) fn say(what: &What, became: Became, market: &Market) -> Said {
    match what {
        What::New(order) => {
            let name = name_of(order.quantity, order.limit, order.stop);
            say_of_order(&name, Some(order), became, market)
        }
        What::Close => say_of_order("close", None, became, market),
        What::Change(with) => {
            let name = sentence(&name_of(with.quantity, with.limit, with.stop));
            match (became, with.stop.or(with.limit)) {
                (Became::Rests(_), Some(price)) => {
                    let price = numbers::exact(price, 0, market.price_step);
                    Said::new(format!("{name} {price}"))
                }
                (Became::NotSent(error), _) if is_about_stop(error) => stop_stays(),
                (Became::NotSent(error), _) => {
                    Said::new(because(&format!("{name} not changed"), why_not_sent(error)))
                }
                (Became::TakenBack, _) => Said::new(format!("{name} not changed")),
                _ => say_of_order(&name, Some(with), became, market),
            }
        }
        What::Cancel(name) => say_of_cancel(name, became),
    }
}

/// What the user reads of `order` with this `name`, or of a close without one.
fn say_of_order(name: &str, order: Option<&NewOrder>, became: Became, market: &Market) -> Said {
    // Cancelling a stop asks a question first, which no toast does.
    let has_cancel = order.is_some_and(|order| !protects(order));
    let head = sentence(name);
    match became {
        Became::Waits => Said::with_cancel(format!("Paper: {name} waiting"), has_cancel),
        Became::Sent => Said::with_cancel(format!("Paper: {name} sent"), has_cancel),
        Became::Rests(size) => {
            // It is smaller than what was asked for if the account doesn't have more.
            let is_cut = order.is_some_and(|order| size.abs() < order.quantity.abs());
            let size = if is_cut {
                market.size(size)
            } else {
                String::new()
            };
            Said::with_cancel(because(&format!("Paper: {name} placed"), &size), has_cancel)
        }
        Became::Filled(size) => {
            let done = if size < 0.0 { "sold" } else { "bought" };
            Said::new(format!("Paper: {done} {}", market.size(size)))
        }
        Became::Refused(why) => Said::new(because(&format!("Paper refused {name}"), why)),
        Became::Ended(why) => Said::new(because(&format!("{head} ended"), why)),
        Became::Unknown => Said {
            stays: true,
            ..Said::new(format!("{head} · No answer"))
        },
        Became::NotSent(error) if is_about_stop(error) => stop_stays(),
        Became::NotSent(error) => {
            Said::new(because(&format!("{head} not sent"), why_not_sent(error)))
        }
        Became::TakenBack => Said::new(format!("{head} not sent")),
    }
}

/// What the user reads once a cancel of the order `name` found that it `became` that.
fn say_of_cancel(name: &str, became: Became) -> Said {
    let head = sentence(name);
    match became {
        Became::Waits | Became::Sent | Became::Rests(_) => Said::new(format!("Cancelling {name}")),
        Became::Ended(CANCELLED) => Said::new(format!("{head} cancelled")),
        Became::Ended(REPLACED) => Said::new("Already changed".to_owned()),
        Became::Filled(_) => Said::new("Already filled".to_owned()),
        Became::Ended(_) | Became::Refused(_) => Said::new("Already ended".to_owned()),
        Became::Unknown => Said {
            stays: true,
            ..Said::new(format!("{head} · No answer"))
        },
        Became::NotSent(error) if is_about_stop(error) => stop_stays(),
        Became::NotSent(error) => Said::new(because(
            &format!("{head} not cancelled"),
            why_not_sent(error),
        )),
        Became::TakenBack => Said::new(format!("{head} not sent")),
    }
}

/// Whether `order` is one that a cancel can't take without asking, as far as it says itself. The host
/// knows better, and refuses the others.
fn protects(order: &NewOrder) -> bool {
    order.stop.is_some() && (order.closes || order.quantity < 0.0)
}

/// Whether `error` is about a stop that only the user can take away.
fn is_about_stop(error: HandOrderError) -> bool {
    matches!(
        error,
        HandOrderError::CancelsStop | HandOrderError::ReplacesStop | HandOrderError::QuestionOver
    )
}

/// There is no question yet that the user could say yes to (#202).
fn stop_stays() -> Said {
    Said::new("Stop stays".to_owned())
}

/// The words for an order that was cancelled, and for one that another took the place of.
pub(super) const CANCELLED: &str = "Cancelled";
pub(super) const REPLACED: &str = "Replaced";

/// Whether the broker's `reason` says how an order ended that it had taken, and our word for it. The
/// engine's words are those of `achart-trading`, and the panels have the same ones for them.
pub(super) fn known(reason: &str) -> (bool, &'static str) {
    match reason {
        "late" => (false, "Too late"),
        "invalid" => (false, "Not valid"),
        "too-small" => (false, "Too small"),
        "too-large" => (false, "Too large"),
        "no-cash" => (false, "Too little cash"),
        "nothing-free" => (false, "Nothing free"),
        "no-price" => (false, "No price"),
        "too-many" => (false, "Too many orders"),
        "gone" => (false, "Order gone"),
        "already-filled" => (false, "Already filled"),
        "no-account" => (false, "No account"),
        "in-use" => (false, "Account in use"),
        "cancelled" => (true, CANCELLED),
        "replaced" => (true, REPLACED),
        "expired" => (true, "Expired"),
        "flat" => (true, "Position closed"),
        "partner-filled" => (true, "Other exit filled"),
        "reset" => (true, "Reset"),
        _ => (false, ""),
    }
}

/// Our words for why an order never went out. A new error has none.
fn why_not_sent(error: HandOrderError) -> &'static str {
    match error {
        HandOrderError::NoSuchBroker
        | HandOrderError::BrokerGone
        | HandOrderError::BrokerChanged
        | HandOrderError::PanelDisconnected => "Account changed",
        HandOrderError::TakesNone
        | HandOrderError::Live
        | HandOrderError::InputTaken
        | HandOrderError::OtherColumns
        | HandOrderError::NotConnected
        | HandOrderError::FeedsOthers
        | HandOrderError::NotReady => "Broker not ready",
        HandOrderError::NotANumber
        | HandOrderError::NoSize
        | HandOrderError::WrongSide
        | HandOrderError::StopLossOnClosing
        | HandOrderError::TargetOnClosing => "Not valid",
        HandOrderError::UnknownOrder => "Order gone",
        HandOrderError::StrategyOrder => "A strategy's order",
        HandOrderError::NothingHeld => "Nothing held",
        HandOrderError::PositionUnsure => "Another order waits",
        HandOrderError::PositionNotTold => "Position unknown",
        HandOrderError::TooManyWaiting => "Too many orders",
        HandOrderError::TooLate => "Too late",
        // Those have words of their own, and so may what a later engine adds.
        HandOrderError::CancelsStop
        | HandOrderError::ReplacesStop
        | HandOrderError::QuestionOver
        | _ => "",
    }
}

#[cfg(test)]
mod tests;
