//! What the app tells the ticket of the account its orders go to, and what that allows.
//!
//! The data named [`ACCOUNT`] is UTF-8 text with a line for each thing, whose fields have a tab between
//! them. A panel holds one piece of data, so this one has the lines on the market too, which are those
//! of `achart_plugin_account_view::market`. The first field says what a line is:
//!
//! - `account`, then a name for the account. With another one the ticket starts empty, so an order for
//!   one account never goes to the next;
//! - `live` if its orders are of real money, or `paper`;
//! - `broker`, then what the user calls it, such as `Kraken`;
//! - `locked`, while the app is;
//! - `closed`, while the market is, then when it opens, in words;
//! - `last`, then how old the last price is, in words, while there is no live one;
//! - `most`, then the most a buy may be worth, if the user set that;
//! - `new-order`, once the ticket may start another order although nobody knows what became of the last
//!   one by hand: that one's time in nanoseconds, its id, and when the app last asked the exchange about
//!   it, in words such as `Asked 0:12 ago`, or nothing. On paper that is after 30 seconds without news,
//!   and with real money the app has asked again too. A panel has no clock, so the app keeps the time.
//!   It lists the order as `unknown` in the market's data before that.
//!
//! A reader skips lines it doesn't know, and fields after those it does. Data without a name, or that
//! doesn't say which kind of account it is, is refused, since the ticket must never take one account for
//! another.
//!
//! Until the rows are the account's own, which the line `since` tells, the ticket is shut as while an
//! account loads, and it counts with no row at all.

use achart_plugin_account_view::market::{self, Broker};
use achart_plugin_account_view::numbers;
use achart_sdk::panel::AppData;

use crate::Kind;
use crate::order::{Answer, OrderName};

/// The name of the data, which ends in the version of its layout.
pub(crate) const ACCOUNT: &str = "ticket.account.1";

/// The account that orders go to.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Account {
    /// What tells it from the others.
    pub(crate) name: String,
    /// Whether its orders are of real money.
    pub(crate) is_live: bool,
    /// What the user calls its broker.
    pub(crate) broker: String,
    /// Whether the app is locked.
    pub(crate) is_locked: bool,
    /// When the market opens, if it is closed.
    pub(crate) closed: Option<String>,
    /// How old the last price is, if it isn't live.
    pub(crate) last: String,
    /// The most a buy may be worth.
    pub(crate) most_value: Option<f64>,
    /// The order beside which another may start, although nobody knows what became of it.
    pub(crate) new_order: Option<NewOrder>,
}

/// An order whose outcome nobody knows, and that keeps the ticket shut no longer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewOrder {
    pub(crate) beside: OrderName,
    /// When the app last asked about it, or nothing.
    pub(crate) asked: String,
}

/// The account and its broker's market in `data`, or `None` if the data is for something else.
///
/// # Errors
///
/// If the data isn't text, or doesn't say which account it is, whether that is of real money, or what
/// the user's maximum is, or if its time zone can't be.
pub(crate) fn read(data: &AppData) -> Result<Option<(Account, Broker)>, String> {
    if data.name != ACCOUNT {
        return Ok(None);
    }
    let text = std::str::from_utf8(&data.data).map_err(|error| error.to_string())?;
    Ok(Some((Account::read(text)?, market::read_lines(text)?)))
}

impl Account {
    /// The account that the lines of `text` tell of.
    fn read(text: &str) -> Result<Self, String> {
        let mut account = Self::default();
        let mut is_live = None;
        for line in text.lines() {
            let mut fields = line.split('\t');
            let name = fields.next();
            let mut next = || fields.next().unwrap_or_default().to_owned();
            match name {
                Some("account") => account.name = next(),
                Some("live") => is_live = Some(true),
                Some("paper") => is_live = Some(false),
                Some("broker") => account.broker = next(),
                Some("locked") => account.is_locked = true,
                Some("closed") => account.closed = Some(next()),
                Some("last") => account.last = next(),
                Some("new-order") => {
                    let mut number = || next().parse::<i64>();
                    // Without a name it would open the form beside any order.
                    if let (Ok(time), Ok(id)) = (number(), number()) {
                        let (beside, asked) = ((time, id), next());
                        account.new_order = Some(NewOrder { beside, asked });
                    }
                }
                Some("most") => {
                    let most = next().parse().ok();
                    let most = most.and_then(numbers::read);
                    account.most_value = Some(most.ok_or("no maximum")?);
                }
                _ => {}
            }
        }
        if account.name.is_empty() {
            return Err("no account".to_owned());
        }
        account.is_live = is_live.ok_or("neither live nor paper")?;
        Ok(account)
    }

    /// Who takes the orders or refuses them.
    fn taker(&self) -> &str {
        if self.is_live { &self.broker } else { "Paper" }
    }

    /// What the ticket says of the order `before` this one, unless it is on its way or placed.
    fn note_on(&self, before: &Before<'_>) -> Option<Note> {
        let (head, why) = match before.answer.as_ref()? {
            Answer::Sending | Answer::Placed => return None,
            // There should be a sign that something is going on (TJKDev1/achartengine#1127).
            Answer::Unknown => {
                let more = if let Some(other) = &before.other {
                    format!("{other} · nothing sent again")
                } else if let Some(NewOrder { asked, .. }) = before.new_order {
                    if asked.is_empty() {
                        "No answer · nothing sent again".to_owned()
                    } else {
                        format!("{asked} · no answer")
                    }
                } else if self.is_live {
                    format!("Asking {} · nothing sent again", self.broker)
                } else {
                    "Checking · nothing sent again".to_owned()
                };
                return Some(Note::new(Edge::Warning, "Outcome unknown", &more));
            }
            Answer::Refused(why) => (format!("{} refused", self.taker()), why),
            Answer::Ended(why) => ("Order ended".to_owned(), why),
            Answer::NotSent(why) => ("Not sent".to_owned(), why),
        };
        Some(Note::new(Edge::Danger, &head, why))
    }
}

/// How much a note stands out, by the colour of its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// It says how things are.
    Quiet,
    /// Something isn't as it should be.
    Warning,
    /// The order isn't placed.
    Danger,
}

/// A few words above the button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) edge: Edge,
    pub(crate) head: String,
    /// What is under the head, or nothing.
    pub(crate) more: String,
}

impl Note {
    fn new(edge: Edge, head: &str, more: &str) -> Self {
        Self {
            edge,
            head: head.to_owned(),
            more: more.to_owned(),
        }
    }
}

/// What can be done with the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// It sends the order if nothing is wrong with it.
    Open,
    /// It is there and takes no press.
    Shut,
    /// It takes no press and says that an order is on its way.
    Sending,
    /// It sends nothing and empties the form for another order.
    NewOrder,
    /// It isn't there.
    Gone,
}

/// What came before the order in the form.
#[derive(Clone, Debug, Default)]
pub(crate) struct Before<'a> {
    /// What became of the last order.
    pub(crate) answer: Option<Answer>,
    /// The app's word that this one may start although nobody knows that.
    pub(crate) new_order: Option<&'a NewOrder>,
    /// The order nobody knows about, in words, if it isn't the one in the form.
    pub(crate) other: Option<String>,
}

/// What the state of things allows, whatever the order is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Gate {
    pub(crate) note: Option<Note>,
    pub(crate) press: Press,
    /// Whether the order can be changed.
    pub(crate) is_form_open: bool,
}

impl Gate {
    /// What an order of `kind` may do on `account` at `broker`, after what came `before` it.
    pub(crate) fn of(
        broker: &Broker,
        account: Option<&Account>,
        before: &Before<'_>,
        kind: Kind,
    ) -> Self {
        let shut = |note: Option<Note>, press| Self {
            note,
            press,
            is_form_open: false,
        };
        let quiet = |head| Some(Note::new(Edge::Quiet, head, ""));
        let Some(account) = account else {
            let is_damaged = matches!(broker, Broker::Unreadable);
            let note = quiet("Account unreadable").filter(|_| is_damaged);
            // For the moment before the account is known, nothing flashes by.
            return shut(note, Press::Gone);
        };
        let market = match broker {
            Broker::Unknown => return shut(None, Press::Gone),
            Broker::Missing => return shut(quiet("No broker"), Press::Gone),
            _ if account.is_locked => return shut(quiet("Locked"), Press::Gone),
            Broker::KeyNeeded => {
                let note = Note::new(Edge::Warning, "Key needed", &account.broker);
                return shut(Some(note), Press::Gone);
            }
            Broker::Loading => return shut(quiet("Loading"), Press::Gone),
            Broker::Unreadable => return shut(quiet("Account unreadable"), Press::Gone),
            Broker::InUse => return shut(quiet("Account in use"), Press::Gone),
            Broker::Ready(market) => market,
        };
        let said = account.note_on(before);
        match before.answer {
            Some(Answer::Unknown) => {
                let press = if before.new_order.is_some() {
                    Press::NewOrder
                } else {
                    Press::Gone
                };
                return shut(said, press);
            }
            Some(Answer::Sending) => return shut(None, Press::Sending),
            Some(Answer::Refused(_) | Answer::Ended(_) | Answer::NotSent(_) | Answer::Placed)
            | None => {}
        }
        let warn = |head, more| Some(Note::new(Edge::Warning, head, more));
        let (note, press) = if let Some(opens) = &account.closed {
            (warn("Market closed", opens), Press::Shut)
        } else if market.is_connected {
            (None, Press::Open)
        } else if kind == Kind::Market {
            (warn("No live price", &account.last), Press::Shut)
        } else {
            (warn("No live price", &account.last), Press::Open)
        };
        Self {
            // What became of the user's own order comes first.
            note: said.or(note),
            press,
            is_form_open: true,
        }
    }
}
