//! The orders that panels request, from the press to what became of them.
//!
//! The host hands a request over with [`Host::carry_out_panel_orders`], and nothing goes out without
//! that. Orders on paper go at once. From then on the app follows each one until it is known what became
//! of it, and a toast says so ([`words`]).
//!
//! The ticket says itself what went wrong with an order it sent, as long as it shows that order's
//! account. So the toast says that only if the ticket doesn't: its window was closed, the user hid it or
//! looks at another market. No order may end without a word. What was bought, sold, placed or cancelled
//! always gets a toast, and so does everything about an order of any other panel, which may be somebody
//! else's plugin.

use std::collections::BTreeMap;
use std::mem;

use achart_abi::orders::OrderRequest;
use achart_core::{NodeId, Timestamp};
use achart_desktop::{
    HandOrder, HandOrderError, HandOrderRequest, HandOrderState, Host, NewOrder, OrderName,
    PanelOrder, PanelOrderOutcome, StopKept, WindowKey,
};

use super::AChart;
use super::desk::LONG;
use crate::broker::Names;
use crate::toast::OrderToast;
use books::Books;
use words::{Became, Market, Said, What, name_of, say, sentence};

mod books;
mod words;

/// The word on the button of a toast that cancels an order.
const CANCEL: &str = "Cancel";
/// How many orders the app remembers that can still be cancelled from their toast.
const MOST_KEPT: usize = 64;

/// The orders that the app follows.
#[derive(Debug, Default)]
pub(super) struct Orders {
    followed: Vec<Followed>,
    next: u64,
    /// The number of the last order that each panel requested.
    newest: BTreeMap<NodeId, u64>,
}

/// An order that was requested.
#[derive(Clone, Debug)]
struct Followed {
    number: u64,
    /// As the panel requested it.
    order: PanelOrder,
    /// The account that it is for.
    account: Option<Names>,
    /// Since when the panel showed that account.
    since: Option<Timestamp>,
    window: Option<WindowKey>,
    market: Market,
    what: What,
    place: Place,
    requested: Timestamp,
    /// What the toast says instead of what became of the order, or beside it.
    instead: Option<Said>,
    beside: Option<String>,
    /// The other orders that the toast's button cancels, or none if that is this one.
    others: Vec<Target>,
    /// What last became of it.
    last: Option<Became>,
    /// Whether the broker has listed it, from when on the ticket has forgotten it.
    has_rested: bool,
    /// What the toast says now.
    said: Option<Said>,
    /// Whether nothing more becomes of it.
    is_over: bool,
}

/// Where an order is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// The host knows.
    Host(HandOrderRequest),
    /// The broker has said something of this order, for a cancel of the one to cancel. The host forgets
    /// a request some time after that.
    Broker(OrderName),
    /// It never went out.
    NotSent(HandOrderError),
}

/// An order to cancel, with what the app calls it.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Request(HandOrderRequest, String),
    Named(OrderName, String),
}

impl Orders {
    fn next_number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The orders at `broker` that hold up a close: those that wait or have no answer yet, and those
    /// at the market that haven't filled. Each with its description, and what cancels it if something
    /// can.
    fn unsettled(&self, host: &Host, broker: NodeId) -> Vec<(String, Option<Target>)> {
        let mut names = Vec::new();
        let mut unsettled = Vec::new();
        let of_account = |one: &&Followed| one.order.broker == broker && one.has_account(host);
        for one in self.followed.iter().filter(of_account) {
            let (What::New(order) | What::Change(order)) = &one.what else {
                continue;
            };
            let mut now = one.clone();
            let target = match now.became(host) {
                Some(Became::Waits | Became::Sent) => now.targets().pop(),
                Some(Became::Unknown) => None,
                _ => continue,
            };
            names.extend(now.name(host));
            unsettled.push((one.market.describe(order), target));
        }
        let market = market_of(host, broker);
        for order in Books::of(host, broker).open() {
            let is_at_market = order.limit.is_none() && order.stop.is_none() && !order.closes;
            if is_at_market && !names.contains(&order.name) {
                let target = Target::Named(order.name, order.word());
                let what = market.describe(&NewOrder::market(order.size));
                unsettled.push((what, Some(target)));
            }
        }
        unsettled
    }
}

/// Whether an order that `became` that has ended, and no other took its place.
fn is_end(became: Became) -> bool {
    match became {
        Became::Filled(_) | Became::Refused(_) => true,
        Became::Ended(why) => why != words::REPLACED,
        Became::Waits
        | Became::Sent
        | Became::Rests(_)
        | Became::Unknown
        | Became::NotSent(_)
        | Became::TakenBack => false,
    }
}

impl Followed {
    /// The key of its toast.
    fn key(&self) -> String {
        format!("order {}", self.number)
    }

    /// Whether its account is still the one that the broker keeps. The user may have set the broker up
    /// with another one, and it is the same node then.
    fn has_account(&self, host: &Host) -> bool {
        let broker = self.order.broker;
        host.graph().description(broker).is_some() && Names::of(host, broker) == self.account
    }

    /// What became of it, or `None` if there is no more to say of it.
    fn became(&mut self, host: &Host) -> Option<Became> {
        let is_cancel = matches!(self.what, What::Cancel(_));
        // Another account may have an order of the same name.
        let has_account = self.has_account(host);
        let rows = |name| {
            let books = has_account.then(|| Books::of(host, self.order.broker));
            books.and_then(|books| books.became(name))
        };
        if let Place::Host(request) = self.place {
            match host.hand_order_state(request)? {
                HandOrderState::Waiting => return Some(Became::Waits),
                HandOrderState::Answered(name) | HandOrderState::AlreadyEnded(name) => {
                    self.place = Place::Broker(name);
                }
                // To the host a broker with another fee is another broker, whose orders say nothing
                // of this one, nor of its cancel. The account is the same.
                HandOrderState::Sent(name) | HandOrderState::Unknown(name)
                    if rows(name).is_some_and(|it| !is_cancel || is_end(it)) =>
                {
                    self.place = Place::Broker(name);
                }
                HandOrderState::Sent(_) if has_account => return Some(Became::Sent),
                // The host has a question about the stop instead, which comes as an order of its own.
                HandOrderState::NotSent(
                    HandOrderError::CancelsStop | HandOrderError::ReplacesStop,
                ) => return None,
                HandOrderState::NotSent(error) => return Some(Became::NotSent(error)),
                HandOrderState::Withdrawn => return Some(Became::TakenBack),
                // Also a state that a later engine adds.
                HandOrderState::Sent(_) | HandOrderState::Unknown(_) | _ => {
                    return Some(Became::Unknown);
                }
            }
        }
        let name = match self.place {
            Place::NotSent(error) => return Some(Became::NotSent(error)),
            Place::Broker(name) => name,
            Place::Host(_) => return Some(Became::Unknown),
        };
        // What the toast says already, if the order got that far.
        let told = self
            .last
            .filter(|last| !matches!(last, Became::Waits | Became::Sent));
        let became = rows(name);
        self.has_rested |= matches!(became, Some(Became::Rests(_)));
        match became {
            // At the market it only waits for a price.
            Some(Became::Rests(_)) if self.is_at_market() => Some(Became::Waits),
            // Whoever did that has a toast of their own for it.
            Some(Became::Ended(words::CANCELLED | words::REPLACED)) if !is_cancel => None,
            Some(became) => Some(became),
            // What took the account away says so, and the order went with it.
            None if !has_account && told.is_some() => None,
            None if !has_account => Some(Became::Unknown),
            // A cancel is answered once nothing of its order rests any more.
            None if is_cancel => told.or(Some(Became::Ended(""))),
            // A broker that starts over has no rows for a moment.
            None => self
                .last
                .filter(|last| *last != Became::Sent)
                .or(Some(Became::Unknown)),
        }
    }

    /// What the broker calls it, once it went out.
    fn name(&self, host: &Host) -> Option<OrderName> {
        match self.place {
            Place::Broker(name) => Some(name),
            Place::NotSent(_) => None,
            Place::Host(request) => {
                let state = host.hand_order_state(request)?;
                let (HandOrderState::Sent(name) | HandOrderState::Unknown(name)) = state else {
                    return None;
                };
                Some(name)
            }
        }
    }

    /// Whether it is an order at the market.
    fn is_at_market(&self) -> bool {
        match &self.what {
            What::New(order) | What::Change(order) => order.limit.is_none() && order.stop.is_none(),
            What::Close => true,
            What::Cancel(_) => false,
        }
    }

    /// What the toast says once it `became` that.
    fn say(&self, became: Became) -> Said {
        let mut said = self
            .instead
            .clone()
            .unwrap_or_else(|| say(&self.what, became, &self.market));
        if let Some(beside) = &self.beside {
            said.text = format!("{} · {beside}", said.text);
        }
        said
    }

    /// What the button of its toast cancels.
    fn targets(&self) -> Vec<Target> {
        if !self.others.is_empty() {
            return self.others.clone();
        }
        let (What::New(order) | What::Change(order)) = &self.what else {
            return Vec::new();
        };
        let word = name_of(order.quantity, order.limit, order.stop);
        match self.place {
            Place::Host(request) => vec![Target::Request(request, word)],
            Place::Broker(name) => vec![Target::Named(name, word)],
            Place::NotSent(_) => Vec::new(),
        }
    }
}

impl Target {
    /// Cancels it at `broker`. An order that still waited in the host never goes out then.
    fn cancel(self, host: &mut Host, broker: NodeId) -> (Place, String) {
        let (name, word) = match self {
            Self::Named(name, word) => (name, word),
            Self::Request(request, word) => {
                if host.withdraw_hand_order(request) {
                    return (Place::Host(request), word);
                }
                match host.hand_order_state(request) {
                    Some(HandOrderState::Sent(name) | HandOrderState::Answered(name)) => {
                        (name, word)
                    }
                    // Nothing is left to cancel, or nobody knows, and the request says which.
                    _ => return (Place::Host(request), word),
                }
            }
        };
        let place = match host.order_by_hand(broker, HandOrder::Cancel(name)) {
            Ok(request) => Place::Host(request),
            Err(HandOrderError::UnknownOrder) => Place::Broker(name),
            Err(error) => Place::NotSent(error),
        };
        (place, word)
    }
}

/// What the numbers of the market of `broker` look like.
fn market_of(host: &Host, broker: NodeId) -> Market {
    Market {
        base: Names::of(host, broker).map_or_else(String::new, |names| names.base),
        size_step: books::last_number(host, broker, "size_step"),
        price_step: books::last_number(host, broker, "price_step"),
    }
}

/// What the user wants with `request`.
fn what_of(host: &Host, broker: NodeId, request: OrderRequest) -> What {
    match request {
        OrderRequest::Place(order) => What::New(order),
        OrderRequest::Replace { with, .. } => What::Change(with),
        OrderRequest::Close => What::Close,
        OrderRequest::Cancel(name) => {
            let mut open = Books::of(host, broker).open();
            let order = open.find(|order| order.name == name);
            What::Cancel(order.map_or_else(|| "order".to_owned(), |order| order.word()))
        }
    }
}

/// What a close says that the `unsettled` orders hold up.
fn held_up(unsettled: &[(String, Option<Target>)]) -> Option<Said> {
    let has_cancel = unsettled.iter().any(|(_, target)| target.is_some());
    let what = match unsettled {
        [] => return None,
        [(order, None)] => format!("{} has no answer", sentence(order)),
        [(order, Some(_))] => format!("{} still waits", sentence(order)),
        _ => format!("{} orders still wait", unsettled.len()),
    };
    Some(Said {
        text: format!("Not closed · {what}"),
        has_cancel,
        stays: false,
    })
}

impl AChart {
    /// Carries out what the panels requested. The app calls it after each input and each step, before
    /// anything else can end a panel's connection: what was requested over one that has ended doesn't
    /// reach the app any more, and the user would never hear of it.
    pub(in crate::app) fn carry_out_orders(&mut self, host: &mut Host) {
        for order in host.carry_out_panel_orders() {
            self.take_order(host, &order);
        }
    }

    /// Follows `order` from now on.
    pub(super) fn take_order(&mut self, host: &mut Host, order: &PanelOrder) {
        let PanelOrder { panel, broker, .. } = *order;
        let place = match order.outcome {
            PanelOrderOutcome::Requested(request) => Place::Host(request),
            // What an earlier workspace left behind (TJKDev1/achartengine#1145).
            PanelOrderOutcome::NotSent(HandOrderError::TooManyWaiting)
                if host.graph().description(panel).is_none() =>
            {
                return;
            }
            PanelOrderOutcome::NotSent(error) => Place::NotSent(error),
            PanelOrderOutcome::AsksAboutStop(question) => {
                // The app can't ask yet, so the stop stays (#202). An error means that it is settled.
                let _settled = host.keep_asked_stop(question, StopKept::NotAnswered);
                Place::NotSent(HandOrderError::CancelsStop)
            }
        };
        let orders = &mut self.desk.orders;
        let number = orders.next_number();
        orders.newest.insert(panel, number);
        let is_close = order.request == OrderRequest::Close;
        let unsettled = if is_close {
            orders.unsettled(host, broker)
        } else {
            Vec::new()
        };
        let is_held_up = place == Place::NotSent(HandOrderError::PositionUnsure);
        let unknown = unsettled.iter().find(|(_, target)| target.is_none());
        let unknown = unknown.filter(|_| order.after_unknown && !is_held_up);
        let one = Followed {
            number,
            order: order.clone(),
            account: Names::of(host, broker),
            since: self.desk.shown_since(panel, broker),
            window: self.window_of(panel),
            market: market_of(host, broker),
            what: what_of(host, broker, order.request),
            place,
            requested: self.desk.now(),
            instead: held_up(&unsettled).filter(|_| is_held_up),
            beside: unknown.map(|(order, _)| format!("{order} has no answer")),
            others: if is_held_up {
                unsettled.into_iter().filter_map(|(_, it)| it).collect()
            } else {
                Vec::new()
            },
            last: None,
            has_rested: false,
            said: None,
            is_over: false,
        };
        self.desk.orders.followed.push(one);
    }

    /// The window that shows `panel`, or the first one.
    fn window_of(&self, panel: NodeId) -> Option<WindowKey> {
        let keys = self.windows.keys();
        let shows = |key: &&WindowKey| {
            let window = self.windows.window(**key);
            window.is_some_and(|window| window.panels().contains(&panel))
        };
        keys.iter().find(shows).or_else(|| keys.first()).copied()
    }

    /// Has the toasts say what became of the orders since the last call.
    pub(in crate::app) fn tell_of_orders(&mut self, host: &Host) {
        let mut followed = mem::take(&mut self.desk.orders.followed);
        followed.retain_mut(|one| self.tell_of(host, one));
        // Only those whose toast may still have a button are left of the settled ones.
        let settled = followed.iter().filter(|one| one.is_over).count();
        let mut spare = settled.saturating_sub(MOST_KEPT);
        followed.retain(|one| {
            let goes = one.is_over && spare > 0;
            spare -= usize::from(goes);
            !goes
        });
        self.desk.orders.followed = followed;
    }

    /// The same for `one`. Returns whether the app has to remember it.
    fn tell_of(&mut self, host: &Host, one: &mut Followed) -> bool {
        if one.is_over {
            return true;
        }
        let Some(became) = one.became(host) else {
            self.toasts.take_down(&one.key());
            return false;
        };
        one.last = Some(became);
        let waited = self.desk.now().0.saturating_sub(one.requested.0);
        let is_cancel = matches!(one.what, What::Cancel(_));
        let tells = match became {
            Became::Waits | Became::Sent => is_cancel || waited > LONG,
            Became::Rests(_) | Became::Filled(_) | Became::TakenBack => true,
            Became::Refused(_) | Became::Ended(_) | Became::Unknown | Became::NotSent(_) => {
                !self.ticket_tells(host, one, became)
            }
        };
        if one
            .window
            .is_none_or(|it| self.windows.window(it).is_none())
        {
            one.window = self.window_of(one.order.panel);
            one.said = None;
        }
        let said = tells.then(|| one.say(became));
        if said != one.said {
            match (&said, one.window) {
                (Some(said), Some(window)) => {
                    let toast = OrderToast {
                        text: said.text.clone(),
                        button: said.has_cancel.then_some(CANCEL),
                        stays: said.stays,
                    };
                    self.toasts.tell(window, &one.key(), toast);
                }
                // Without a window nobody could read it, so it waits for one.
                (Some(_), None) => return true,
                (None, _) => self.toasts.take_down(&one.key()),
            }
        }
        one.is_over = !matches!(
            became,
            Became::Waits | Became::Sent | Became::Rests(_) | Became::Unknown
        );
        let has_cancel = said.as_ref().is_some_and(|said| said.has_cancel);
        one.said = said;
        !one.is_over || has_cancel
    }

    /// Whether the ticket says itself that `one` `became` that. It only says so of its last order, and of
    /// every one whose outcome is unknown, while it shows their account and until the broker has them.
    fn ticket_tells(&self, host: &Host, one: &Followed, became: Became) -> bool {
        let newest = self.desk.orders.newest.get(&one.order.panel);
        let is_newest = newest == Some(&one.number) || became == Became::Unknown;
        matches!(one.what, What::New(_))
            && is_newest
            && !one.has_rested
            && one.has_account(host)
            && one.since.is_some()
            && self.desk.shown_since(one.order.panel, one.order.broker) == one.since
            && self.shows_as_ticket(host, &one.order)
    }

    /// Cancels what the button of the toast with this `key` is about.
    pub(in crate::app) fn press_order(&mut self, host: &mut Host, key: &str) {
        let followed = &mut self.desk.orders.followed;
        let Some(index) = followed.iter().position(|one| one.key() == key) else {
            self.toasts.take_down(key);
            return;
        };
        let one = followed.remove(index);
        for (nth, target) in one.targets().into_iter().enumerate() {
            let (place, word) = target.cancel(host, one.order.broker);
            // The first one's toast takes the place of the one that was pressed.
            let number = if nth == 0 {
                one.number
            } else {
                self.desk.orders.next_number()
            };
            self.desk.orders.followed.push(Followed {
                number,
                what: What::Cancel(word),
                place,
                instead: None,
                beside: None,
                others: Vec::new(),
                last: None,
                has_rested: false,
                said: None,
                is_over: false,
                ..one.clone()
            });
        }
        self.tell_of_orders(host);
    }
}
