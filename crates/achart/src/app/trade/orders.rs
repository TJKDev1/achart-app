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
    PanelOrder, PanelOrderOutcome, StopKept, WindowKey, WindowPresses,
};
use achart_host::OrderRefusal;

use super::AChart;
use super::desk::{Desk, LONG};
use crate::broker::Names;
use crate::toast::OrderToast;
use books::Books;
use words::{Became, Market, Said, What, name_of, say, sentence};

mod books;
mod words;

/// The word on the button of a toast that cancels an order.
const CANCEL: &str = "Cancel";
/// How long an order may go without news before the user may send another one beside it.
const NEWS_WAIT: i64 = 30_000_000_000;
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
    /// What it is for, or the order that it cancels. It has no size if nobody could say it.
    size: NewOrder,
    place: Place,
    requested: Timestamp,
    /// When the app last heard something new of it.
    heard: Timestamp,
    /// What the toast says instead of what became of the order, or beside it.
    instead: Option<Said>,
    beside: Option<String>,
    /// The other orders that the toast's button cancels, or none if that is this one.
    others: Vec<Target>,
    /// What last became of it.
    last: Option<Became>,
    /// Whether the ticket has forgotten it, or may have: the broker has listed it, or nobody knew of it
    /// for a while.
    is_forgotten: bool,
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

/// An order whose outcome nobody knows.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Unknown {
    name: OrderName,
    order: NewOrder,
    /// Whether the user may send another one beside it.
    is_due: bool,
}

impl Unknown {
    /// The line that tells a panel of it (`market.rs` of `account-view`).
    fn line(&self) -> String {
        let OrderName { strategy, time, id } = self.name;
        let price = |price: Option<f64>| price.map_or_else(String::new, |price| price.to_string());
        let mut line = format!(
            "unknown\t{}\t{id}\t{}\t{}\t{}",
            time.0,
            self.order.quantity,
            price(self.order.limit),
            price(self.order.stop)
        );
        if strategy {
            line.push_str("\tstrategy");
        }
        line
    }

    /// The line that lets the ticket start another order beside it (`account.rs` of the ticket). An app
    /// can't ask a paper broker again, so there is nothing to say of that.
    fn line_for_another(&self) -> String {
        format!("new-order\t{}\t{}\t", self.name.time.0, self.name.id)
    }
}

/// An order to cancel, with what the app calls it.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    Request(HandOrderRequest, String),
    Named(OrderName, String),
}

#[cfg(test)]
impl Orders {
    /// Has the last order be one that the broker answered and has no row of, as a refusal of its own that
    /// it forgot when it started over.
    pub(super) fn lose_last(&mut self) {
        let one = self.followed.last_mut().unwrap();
        one.place = Place::Broker(OrderName {
            strategy: false,
            time: one.requested,
            id: 7,
        });
        one.last = None;
    }

    /// Has the last order be one of another account than the broker's, whose rows may still name it.
    pub(super) fn leave_account(&mut self) {
        self.followed.last_mut().unwrap().account = None;
    }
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

    /// The lines for `panel` on the orders at `broker` whose outcome nobody knows at `now`. The ticket
    /// also hears beside which ones it may start another.
    ///
    /// A ticket that was built anew since it sent an order knows nothing of that one, and would show an
    /// empty form beside it. So it hears of such an order too while that is on its way.
    pub(super) fn lines(
        &self,
        host: &Host,
        (panel, broker): (NodeId, NodeId),
        desk: &Desk,
        is_ticket: bool,
    ) -> Vec<String> {
        let started = desk.shown_since(panel, broker);
        let mut unknown: Vec<Unknown> = Vec::new();
        let of_account = |one: &&Followed| one.order.broker == broker && one.has_account(host);
        for one in self.followed.iter().filter(of_account) {
            let is_new_to_it = one.order.panel == panel && one.since != started;
            let mut now = one.clone();
            let is_unknown = match now.became(host) {
                Some(Became::Unknown) => true,
                Some(Became::Sent) => is_new_to_it,
                _ => false,
            };
            let Some(name) = now.name(host).filter(|_| is_unknown) else {
                continue;
            };
            // The cancel of an order has that one's name.
            if unknown.iter().all(|it| it.name != name) {
                unknown.push(Unknown {
                    name,
                    order: one.size,
                    is_due: desk.now().0.saturating_sub(one.heard.0) >= NEWS_WAIT,
                });
            }
        }
        let due = unknown.iter().filter(|it| is_ticket && it.is_due);
        let due: Vec<_> = due.map(Unknown::line_for_another).collect();
        unknown.iter().map(Unknown::line).chain(due).collect()
    }
}

/// Whether an order that `became` that has ended.
fn is_end(became: Became) -> bool {
    matches!(
        became,
        Became::Filled(_) | Became::Refused(_) | Became::Ended(_)
    )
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
        self.is_forgotten |= matches!(became, Some(Became::Rests(_)));
        match became {
            // At the market it only waits for a price.
            Some(Became::Rests(_)) if self.is_at_market() => Some(Became::Waits),
            // Whoever did that has a toast of their own for it.
            Some(Became::Ended(words::CANCELLED | words::REPLACED)) if !is_cancel => None,
            Some(became) => Some(became),
            // What took the account away says so, and the order went with it.
            None if !has_account && told.is_some_and(|it| it != Became::Unknown) => None,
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

/// What `request` is for, or the order that it cancels.
fn size_of(host: &Host, broker: NodeId, request: OrderRequest) -> NewOrder {
    match request {
        OrderRequest::Place(order) | OrderRequest::Replace { with: order, .. } => order,
        OrderRequest::Close => {
            let held = books::last_number(host, broker, "position");
            NewOrder::market(-held.unwrap_or_default())
        }
        OrderRequest::Cancel(name) => {
            let mut open = Books::of(host, broker).open();
            let order = open.find(|order| order.name == name);
            order.map_or_else(|| NewOrder::market(0.0), |order| order.as_new())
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

    /// Has a toast say why a press ordered nothing if the system never tells which window is in front. The
    /// engine lets no press order then, and the panel hears nothing of the reason.
    pub(in crate::app) fn tell_of_refusals(&mut self, host: &mut Host) {
        let panels: Vec<_> = self.desk.panels().collect();
        for panel in panels {
            let refused = host.take_refused_panel_orders(panel);
            let Some(window) = self.window_of(panel) else {
                continue;
            };
            let is_about_window =
                refused.is_some_and(|it| it.latest == OrderRefusal::WindowNotInFront);
            if is_about_window && host.presses_in(window) == WindowPresses::NeverCount {
                let toast = OrderToast {
                    text: "Not sent · Window has no focus".to_owned(),
                    button: None,
                    stays: false,
                };
                self.toasts.tell(window, "window focus", toast);
            }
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
        // The host's own word for that (`after_unknown`) ends once the broker gets another setting.
        let unknown = unsettled.iter().find(|(_, target)| target.is_none());
        let unknown = unknown.filter(|_| !is_held_up);
        let one = Followed {
            number,
            order: order.clone(),
            account: Names::of(host, broker),
            since: self.desk.shown_since(panel, broker),
            window: self.window_of(panel),
            market: market_of(host, broker),
            what: what_of(host, broker, order.request),
            place,
            size: size_of(host, broker, order.request),
            requested: self.desk.now(),
            heard: self.desk.now(),
            instead: held_up(&unsettled).filter(|_| is_held_up),
            beside: unknown.map(|(order, _)| format!("{order} has no answer")),
            others: if is_held_up {
                unsettled.into_iter().filter_map(|(_, it)| it).collect()
            } else {
                Vec::new()
            },
            last: None,
            is_forgotten: false,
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
        if one.last != Some(became) {
            one.heard = self.desk.now();
            one.is_forgotten |= one.last == Some(Became::Unknown);
        }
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

    /// Whether the ticket says itself that `one` `became` that. It hears of each order whose outcome
    /// nobody knows as long as it shows the account. Of the others it only says it of its last one, if it
    /// still knows that.
    fn ticket_tells(&self, host: &Host, one: &Followed, became: Became) -> bool {
        let PanelOrder { panel, broker, .. } = one.order;
        let started = self.desk.shown_since(panel, broker);
        let is_last = self.desk.orders.newest.get(&panel) == Some(&one.number);
        let is_known = is_last && !one.is_forgotten && started == one.since;
        matches!(one.what, What::New(_))
            && started.is_some()
            && one.has_account(host)
            && self.desk.is_readable(host, broker)
            && (is_known || became == Became::Unknown)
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
                heard: self.desk.now(),
                place,
                instead: None,
                beside: None,
                others: Vec::new(),
                last: None,
                is_forgotten: false,
                said: None,
                is_over: false,
                ..one.clone()
            });
        }
        self.tell_of_orders(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The broker counts a strategy's orders for themselves, so the same name can mean two.
    #[test]
    fn the_line_of_a_strategys_order_says_so() {
        let order = NewOrder {
            stop: Some(20.5),
            ..NewOrder::market(-1.5)
        };
        let name = OrderName {
            strategy: true,
            time: Timestamp(12),
            id: 3,
        };
        let mut unknown = Unknown {
            name,
            order,
            is_due: true,
        };
        assert_eq!(unknown.line(), "unknown\t12\t3\t-1.5\t\t20.5\tstrategy");
        unknown.name.strategy = false;
        assert_eq!(unknown.line(), "unknown\t12\t3\t-1.5\t\t20.5");
        assert_eq!(unknown.line_for_another(), "new-order\t12\t3\t");
    }
}
