//! The order the ticket asks for, and what became of it.
//!
//! Both have the shape of the engine's call for a panel's order (TJKDev1/achartengine#1019): a press
//! asks for one order, and [`News`] says what became of that. The ticket makes the call once the engine
//! has it (#201).

use achart_plugin_account_view::books::{
    Books, Name, News as Row, Order as Listed, Outcome, Prices,
};
use achart_plugin_account_view::reason::{is_refusal, known, one_line};

use crate::{Draft, Kind, Side, Sums};

/// An order's time and its id, by which the broker's rows name it.
pub(crate) type OrderName = (i64, i64);

/// A new order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Order {
    /// How many coins, below 0 for a sale.
    pub(crate) size: f64,
    /// The worst price it takes.
    pub(crate) limit: Option<f64>,
    /// The price it starts at.
    pub(crate) stop: Option<f64>,
    /// The price of the stop that comes with it.
    pub(crate) stop_loss: Option<f64>,
    /// The price of the target that comes with it.
    pub(crate) target: Option<f64>,
}

impl Order {
    /// The order that `draft` is with these `sums`, or `None` while something keeps it from going.
    pub(crate) fn of(draft: &Draft, sums: &Sums) -> Option<Self> {
        if sums.stops_at().is_some() {
            return None;
        }
        let (size, price) = (sums.size?, sums.price?);
        Some(Self {
            size: if draft.side == Side::Sell {
                -size
            } else {
                size
            },
            limit: (draft.kind == Kind::Limit).then_some(price),
            stop: (draft.kind == Kind::Stop).then_some(price),
            stop_loss: sums.stop.and_then(|exit| exit.price),
            target: sums.target.and_then(|exit| exit.price),
        })
    }
}

impl Order {
    /// The order as the app would list it while nobody knows what became of it.
    pub(crate) fn unknown(&self, name: OrderName) -> Listed {
        Listed {
            name: Name::by_hand(name),
            remaining: Some(self.size),
            prices: Some(Prices {
                limit: self.limit,
                stop: self.stop,
            }),
            ..Listed::default()
        }
    }
}

/// What the host says of the order it was asked for.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the ticket can't ask yet (#201)")
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum News {
    /// It went out under this name.
    Sent(OrderName),
    /// The broker said something of it, which may be that it refuses it. Its rows say what.
    Answered(OrderName),
    /// It went out, and the broker started over before it said anything. It may still answer.
    Unknown(OrderName),
    /// It never went out, for this reason: a word of the engine's.
    NotSent(String),
}

/// What the host says at once when it is asked for an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// It takes the order on, and news follow.
    Taken,
    /// It saw no press of the user's, as for the click that brings the window to the front.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the ticket can't ask yet (#201)")
    )]
    NoPress,
}

/// The one place where the ticket asks for an order. It takes any until the engine has its call.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Host(pub(crate) fn(&Order) -> Asked);

impl Default for Host {
    fn default() -> Self {
        Self(|_| Asked::Taken)
    }
}

/// Where the last order is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Sending {
    /// There is none, or everything was said of it.
    #[default]
    Nothing,
    /// It is on its way, or waits for the broker. It has its name once it went out.
    Waiting(Option<OrderName>),
    /// The broker's rows say what became of it.
    Answered(OrderName),
    /// No answer came.
    Unknown(OrderName),
    /// It never went out, for this reason.
    NotSent(String),
}

/// What the ticket says of the last order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// It is on its way.
    Sending,
    /// It rests or it filled.
    Placed,
    /// The broker doesn't take it, for this reason.
    Refused(String),
    /// It ended before it rested or filled, for this reason.
    Ended(String),
    /// It never went out, for this reason.
    NotSent(String),
    /// Nobody knows.
    Unknown,
}

impl Sending {
    /// Takes in the news of the order that waits.
    pub(crate) fn hear(&mut self, news: News) {
        *self = match news {
            News::Sent(name) => Self::Waiting(Some(name)),
            News::Answered(name) => Self::Answered(name),
            News::Unknown(name) => Self::Unknown(name),
            // The user took it back, or a question about it went unanswered: they know.
            News::NotSent(word) if matches!(word.as_str(), "kept" | "not-answered") => {
                Self::Nothing
            }
            News::NotSent(word) => Self::NotSent(word),
        };
    }

    /// The name of the order that the ticket still shows, once it has one.
    pub(crate) fn name(&self) -> Option<OrderName> {
        match self {
            Self::Answered(name) | Self::Unknown(name) => Some(*name),
            Self::Waiting(name) => *name,
            Self::Nothing | Self::NotSent(_) => None,
        }
    }

    /// What became of the order, as far as the broker's `books` show it. An answer alone doesn't say
    /// that an order was placed.
    pub(crate) fn answer(&self, books: &Books) -> Option<Answer> {
        match self {
            Self::Nothing => None,
            Self::Waiting(_) => Some(Answer::Sending),
            Self::NotSent(word) => Some(Answer::NotSent(why_not_sent(word).to_owned())),
            Self::Answered(name) => {
                let tells = books.knows_news || books.knows_orders;
                // Its rows come with the answer or right after it.
                let waits = if tells {
                    Answer::Sending
                } else {
                    Answer::Unknown
                };
                Some(found(*name, books).unwrap_or(waits))
            }
            Self::Unknown(name) => Some(found(*name, books).unwrap_or(Answer::Unknown)),
        }
    }
}

/// What the rows of `books` say of the order `name`, if they name it.
fn found(name: OrderName, books: &Books) -> Option<Answer> {
    let is_it = |row: &&Row| row.by_hand && row.order == Some(name);
    if let Some(row) = books.news.iter().find(is_it) {
        let word = known(row.reason.as_deref()).map_or("", |(_, why)| why);
        let own = row.message.as_deref().map(one_line).unwrap_or_default();
        return Some(match row.outcome {
            Outcome::EndedAtOnce if is_refusal(row) => {
                // An exchange's own words say more than ours.
                Answer::Refused(if own.is_empty() { word.to_owned() } else { own })
            }
            Outcome::EndedAtOnce => Answer::Ended(word.to_owned()),
            Outcome::Untold => Answer::Unknown,
            Outcome::Filled | Outcome::PartlyFilled | Outcome::Ended => Answer::Placed,
        });
    }
    let name = Name::by_hand(name);
    let rests = books.orders.iter().any(|order| order.name.is(name));
    rests.then_some(Answer::Placed)
}

/// Our words for the engine's reason why an order never went out. A new one has none.
fn why_not_sent(word: &str) -> &'static str {
    match word {
        "not-connected" => "No connection",
        "not-ready" => "Broker not ready",
        "invalid" => "Not valid",
        "no-such-order" => "Order gone",
        "strategy" => "A strategy's order",
        "nothing-held" => "Nothing to sell",
        "unsure" => "Outcome unknown",
        "too-many" => "Too many orders",
        "late" => "Too late",
        "broker-changed" => "Broker changed",
        _ => "",
    }
}
