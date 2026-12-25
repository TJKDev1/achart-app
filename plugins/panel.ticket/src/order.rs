//! The order the ticket asks for, and what became of it.
//!
//! A press asks the host for one order, and [`News`] says what became of that, as the engine tells a
//! panel (engine ADR 0105). [`Host`] is the only place where the ticket asks.

use std::fmt;

use achart_plugin_account_view::books::{
    Books, Name, News as Row, Order as Listed, Outcome, Prices,
};
use achart_plugin_account_view::reason::{is_refusal, known, one_line};
use achart_sdk::host::order::{
    NewOrder, OrderCall, OrderName as HostName, OrderNews, OrderRequest, can_order, not_sent,
    request_order,
};
use achart_sdk::host::{ErrorKind, HostError};

use crate::{Draft, Kind, Side, Sums};

/// How far apart two numbers may be that were written as text in between, as a part of them.
const ROUNDING: f64 = 1e-9;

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

    /// What the host is asked for. An order with a price rests until it fills or is cancelled; without
    /// that it would be gone after one bar.
    pub(crate) fn request(&self) -> NewOrder {
        let rests = self.limit.is_some() || self.stop.is_some();
        NewOrder {
            limit: self.limit,
            stop: self.stop,
            until: rests.then_some(NewOrder::UNTIL_CANCELLED),
            stop_loss: self.stop_loss,
            take_profit: self.target,
            ..NewOrder::market(self.size)
        }
    }

    /// Whether `listed` may be this order: it has the same side, size and prices.
    pub(crate) fn is_like(&self, listed: &Listed) -> bool {
        let is_same = |one: Option<f64>, other: Option<f64>| match (one, other) {
            (Some(one), Some(other)) => (one - other).abs() <= one.abs() * ROUNDING,
            (one, other) => one.is_none() && other.is_none(),
        };
        is_same(Some(self.size), listed.remaining)
            && listed.prices.is_some_and(|prices| {
                is_same(self.limit, prices.limit) && is_same(self.stop, prices.stop)
            })
    }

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
    /// No more news come. The order may have gone out.
    Lost,
}

impl News {
    /// What the ticket makes of the engine's `news` of an order it placed, or `None` for what says
    /// nothing of where that is. Only a cancel is ever asked about, or finds its order ended.
    pub(crate) fn of(news: Result<OrderNews, HostError>) -> Option<Self> {
        let name = |name: HostName| (name.time.0, name.id);
        Some(match news {
            Ok(OrderNews::Asking) => return None,
            Ok(OrderNews::Sent(order)) => Self::Sent(name(order)),
            Ok(OrderNews::Answered(order)) => Self::Answered(name(order)),
            Ok(OrderNews::Unknown(order)) => Self::Unknown(name(order)),
            Ok(OrderNews::NotSent(word)) => Self::NotSent(word),
            Ok(OrderNews::AlreadyEnded) | Err(_) => Self::Lost,
        })
    }
}

/// Where the news of one order come from.
pub(crate) trait Line: fmt::Debug {
    /// The oldest news that nobody has read, if there are any now.
    fn next_news(&mut self) -> Option<Result<OrderNews, HostError>>;

    /// Whether the last of them was read.
    fn has_ended(&self) -> bool;
}

impl Line for OrderCall {
    fn next_news(&mut self) -> Option<Result<OrderNews, HostError>> {
        Self::next_news(self)
    }

    fn has_ended(&self) -> bool {
        Self::has_ended(self)
    }
}

/// What the host says at once when it is asked for an order.
#[derive(Debug)]
pub(crate) enum Asked {
    /// It takes the order on, and the news come through this.
    Taken(Box<dyn Line>),
    /// It takes no order from this press, as from the click that brings the window to the front, or
    /// from this panel. It doesn't say which.
    Denied,
    /// It takes none at all, so nothing went out.
    Refused,
}

/// The one place where the ticket asks the host.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Host {
    /// Asks for an order, which the press that the ticket is handling allows once.
    pub(crate) ask: fn(&Order) -> Asked,
    /// Whether an order could reach a broker. The host says so only for a View and an input.
    pub(crate) can_order: fn() -> bool,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            ask: |order| {
                // The app asks nothing about a new order, so it needs no place for that.
                match request_order(OrderRequest::Place(order.request()), None) {
                    Ok(call) => Asked::Taken(Box::new(call)),
                    Err(error) => Asked::of(error.kind),
                }
            },
            can_order: || can_order().unwrap_or(false),
        }
    }
}

impl Asked {
    /// What a refusal of this `kind` means.
    pub(crate) const fn of(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Denied => Self::Denied,
            ErrorKind::UnknownCall
            | ErrorKind::TooLarge
            | ErrorKind::Malformed
            | ErrorKind::Failed => Self::Refused,
        }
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
    /// It went out, and no row of the broker's has said yet what became of it.
    Unknown(OrderName),
    /// A row said this of it. The broker may start over without that row, since it doesn't save the
    /// refusals it makes itself. Only a row that shows the order as placed says more.
    Told(OrderName, Answer),
    /// It may have gone out, and nobody said under which name. Only the app can tell.
    Lost,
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
        if matches!(self, Self::Told(..)) {
            // The rows have said more than any news.
            return;
        }
        let name = self.name();
        *self = match news {
            News::Sent(name) => Self::Waiting(Some(name)),
            // An answer says that there is a row, and not what is in it.
            News::Answered(name) | News::Unknown(name) => Self::Unknown(name),
            // The user took it back, or a question about it went unanswered: they know.
            News::NotSent(word)
                if matches!(
                    word.as_str(),
                    not_sent::WITHDRAWN | not_sent::KEPT | not_sent::NOT_ANSWERED
                ) =>
            {
                Self::Nothing
            }
            News::NotSent(word) => Self::NotSent(word),
            News::Lost => name.map_or(Self::Lost, Self::Unknown),
        };
    }

    /// The name of the order that the ticket still shows, once it has one.
    pub(crate) fn name(&self) -> Option<OrderName> {
        match self {
            Self::Unknown(name) | Self::Told(name, _) => Some(*name),
            Self::Waiting(name) => *name,
            Self::Nothing | Self::Lost | Self::NotSent(_) => None,
        }
    }

    /// The order with what the rows of `books` say of it now, if that is to be kept: that it wasn't
    /// placed.
    pub(crate) fn told(&self, books: &Books) -> Option<Self> {
        let Self::Unknown(name) = self else {
            return None;
        };
        let told = found(*name, books);
        let told = told.filter(|told| matches!(told, Answer::Refused(_) | Answer::Ended(_)));
        told.map(|told| Self::Told(*name, told))
    }

    /// What became of the order, as far as the broker's `books` show it. An answer alone doesn't say
    /// that an order was placed.
    pub(crate) fn answer(&self, books: &Books) -> Option<Answer> {
        match self {
            Self::Nothing => None,
            Self::Waiting(_) => Some(Answer::Sending),
            Self::Lost => Some(Answer::Unknown),
            Self::NotSent(word) => Some(Answer::NotSent(why_not_sent(word).to_owned())),
            // A broker can list an order after all that it called refused, as after no answer in time.
            Self::Told(name, told) => {
                let is_placed = found(*name, books) == Some(Answer::Placed);
                Some(if is_placed {
                    Answer::Placed
                } else {
                    told.clone()
                })
            }
            // The rows come before the answer, so one that no row names stays unknown.
            Self::Unknown(name) => Some(found(*name, books).unwrap_or(Answer::Unknown)),
        }
    }
}

/// What the rows of `books` say of the order `name`, if they name it. One that rests now is placed,
/// whatever an older row says of it: a broker can keep the row of a refusal that it took back.
fn found(name: OrderName, books: &Books) -> Option<Answer> {
    let by_hand = Name::by_hand(name);
    if books.orders.iter().any(|order| order.name.is(by_hand)) {
        return Some(Answer::Placed);
    }
    let is_it = |row: &&Row| row.by_hand && row.order == Some(name);
    let row = books.news.iter().find(is_it)?;
    let word = known(row.reason.as_deref()).map_or("", |(_, why)| why);
    let own = row.message.as_deref().map(one_line).unwrap_or_default();
    Some(match row.outcome {
        Outcome::EndedAtOnce if is_refusal(row) => {
            // An exchange's own words say more than ours.
            Answer::Refused(if own.is_empty() { word.to_owned() } else { own })
        }
        Outcome::EndedAtOnce => Answer::Ended(word.to_owned()),
        Outcome::Untold => Answer::Unknown,
        Outcome::Filled | Outcome::PartlyFilled | Outcome::Ended => Answer::Placed,
    })
}

/// Our words for the engine's reason why an order never went out. A new one has none.
fn why_not_sent(word: &str) -> &'static str {
    match word {
        not_sent::NOT_CONNECTED => "No connection",
        not_sent::NOT_READY => "Broker not ready",
        not_sent::INVALID => "Not valid",
        not_sent::NO_SUCH_ORDER => "Order gone",
        not_sent::STRATEGY => "A strategy's order",
        not_sent::NOTHING_HELD => "Nothing to sell",
        not_sent::UNSURE => "Outcome unknown",
        not_sent::TOO_MANY => "Too many orders",
        not_sent::LATE => "Too late",
        not_sent::BROKER_CHANGED => "Broker changed",
        _ => "",
    }
}
