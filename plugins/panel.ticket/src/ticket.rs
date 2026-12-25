//! The panel: what it knows, what the user does with it, and when an order goes.

use std::cell::RefCell;

use achart_plugin_account_view::books::{self, Books, Name, Order as Row};
use achart_plugin_account_view::market::{Broker, Market};
use achart_plugin_account_view::numbers::{amount, exact};
use achart_plugin_account_view::pen::Measured;
use achart_plugin_account_view::typed::{Text, Typed};
use achart_sdk::Panel;
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};
use achart_sdk::draw::Point;
use achart_sdk::draw::input::{
    Button, Input as InputEvent, Key as KeyName, KeyEvent, KeyState, NamedKey, PointerAction,
    TextEvent, TouchPhase,
};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::Lengths;
use achart_sdk::host::order::OrderNews;
use achart_sdk::panel::{self, AppData, Cursor, Handled, View, Viewed};
use achart_ui::{Key, Response, Ui};

use crate::account::{self, Account, Before, Gate, NewOrder, Press};
use crate::order::{Answer, Asked, Host, Line, News, Order, OrderName, Sending};
use crate::parts::Parts;
use crate::sums::unlisted;
use crate::words::About;
use crate::{
    Draft, Exits, Field, Kind, On, Side, Step, Sums, Texts, Unit, average_range, price_move,
    size_move, starting_exit, starting_price,
};

pub(crate) const SIDE: Key = Key::named("ticket.side");
pub(crate) const KIND: Key = Key::named("ticket.kind");
pub(crate) const UNIT: Key = Key::named("ticket.unit");
pub(crate) const EXIT: Key = Key::named("ticket.exit");
pub(crate) const HAS_STOP: Key = Key::named("ticket.has-stop");
pub(crate) const HAS_TARGET: Key = Key::named("ticket.has-target");
pub(crate) const SEND: Key = Key::named("ticket.send");
/// The button that empties the form, which never sends.
pub(crate) const NEW_ORDER: Key = Key::named("ticket.new-order");

const SIDES: [Side; 2] = [Side::Buy, Side::Sell];
const KINDS: [Kind; 3] = [Kind::Market, Kind::Limit, Kind::Stop];
const UNITS: [Unit; 3] = [Unit::Coins, Unit::Money, Unit::Percent];

pub(crate) const SIDE_NAMES: [&str; 2] = ["Buy", "Sell"];
pub(crate) const KIND_NAMES: [&str; 3] = ["Market", "Limit", "Stop"];
/// The choice of exits where an order carries one.
pub(crate) const EXIT_NAMES: [&str; 3] = ["None", "Stop", "Target"];

/// How far an arrow key moves a size in money, and one in percent.
const MONEY_MOVE: f64 = 100.0;
const PERCENT_MOVE: f64 = 1.0;
/// How much further it does with Shift.
const FAR: f64 = 10.0;

/// The key of `field`.
pub(crate) const fn key_of(field: Field) -> Key {
    match field {
        Field::Price => Key::named("ticket.price"),
        Field::Amount => Key::named("ticket.size"),
        Field::Stop => Key::named("ticket.stop"),
        Field::Target => Key::named("ticket.target"),
    }
}

pub(crate) const fn name_of(field: Field) -> &'static str {
    match field {
        Field::Price => "Price",
        Field::Amount => "Size",
        Field::Stop => "Stop",
        Field::Target => "Target",
    }
}

/// What the widgets send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    /// The text of a field after a key or a paste.
    Edit(Field, String),
    /// The option at this index.
    ChooseSide(usize),
    ChooseKind(usize),
    ChooseUnit(usize),
    ChooseExit(usize),
    /// Whether the order carries a stop, where it can carry both.
    SetStop(bool),
    SetTarget(bool),
    /// A click on the button, or Enter in a field or on the button.
    Send,
    /// The same for the button that empties the form.
    NewOrder,
}

/// The form as a View showed it.
#[derive(Clone, Debug)]
pub(crate) struct Shown {
    pub(crate) draft: Draft,
    pub(crate) sums: Sums,
    /// The last price that those count with.
    pub(crate) last: Option<f64>,
    /// The order it was, unless something kept it from going.
    pub(crate) order: Option<Order>,
}

/// What the last View showed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen {
    /// `None` once the user has to see the form again before anything goes.
    pub(crate) form: Option<Shown>,
    pub(crate) parts: Parts,
    /// The lengths the widgets were laid out with.
    pub(crate) lengths: Option<Lengths>,
}

/// What the ticket works out for each View and each input.
#[derive(Clone, Debug)]
pub(crate) struct Now {
    pub(crate) sums: Sums,
    /// The last price that those count with.
    pub(crate) last: Option<f64>,
    pub(crate) gate: Gate,
}

/// The account and the market that an order is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Home {
    account: String,
    is_live: bool,
    symbol: String,
}

/// An order that went out and isn't on show, since the user is somewhere else.
#[derive(Debug)]
struct Call {
    id: u64,
    home: Home,
    draft: Draft,
    order: Option<Order>,
    sending: Sending,
}

/// An order beside which the user started another.
#[derive(Debug)]
struct LetGo {
    home: Home,
    name: OrderName,
    /// The order, if this ticket sent it and the app hasn't listed it yet. It counts until then.
    order: Option<Order>,
}

/// What a press is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Presser {
    Button(Button),
    Finger(u64),
}

/// A press that isn't let go yet.
#[derive(Debug)]
struct Down {
    by: Presser,
    /// The form as it was on show when the press went down on the button. That is what goes, whatever
    /// the price does before the press ends.
    held: Option<Shown>,
}

/// Whether an order could reach a broker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Way {
    /// The ticket may not order, or no broker is connected to it.
    #[default]
    Closed,
    Open,
}

/// How the ticket looks, but for what the widgets and the app say.
#[derive(Debug, PartialEq)]
struct Looks {
    draft: Draft,
    /// The part under the pointer, and the one that is held.
    lit: Option<Key>,
    held: Option<Key>,
    /// Whether a press keeps the numbers from following the price.
    holds_numbers: bool,
    /// Whether the focus ring shows.
    keyboard: bool,
}

/// The order ticket.
#[derive(Debug, Default)]
pub(crate) struct Ticket {
    pub(crate) broker: Broker,
    /// `None` until the app said which one it is.
    pub(crate) account: Option<Account>,
    /// What the broker says, or for a while after a switch the one before it. [`books`](Self::books)
    /// tells them apart.
    rows: Books,
    /// What the ticket counts with instead of those.
    no_rows: Books,
    /// The average range of the last bars.
    range: Option<f64>,
    pub(crate) draft: Draft,
    pub(crate) sending: Sending,
    /// The order that this is about.
    order: Option<Order>,
    /// Which of the ticket's calls to the host that is.
    pub(crate) call: u64,
    /// How many calls there were, for all accounts together, so that no two have the same number.
    call_count: u64,
    /// Those of the other accounts and markets, whose news may still come.
    calls: Vec<Call>,
    /// The orders beside which the user started another.
    let_go: Vec<LetGo>,
    pub(crate) host: Host,
    /// Where the news of each call come from, until the last of them.
    lines: Vec<(u64, Box<dyn Line>)>,
    /// As the host said for the last View or input. In between it says nothing.
    way: Way,
    /// Whether the user tried to send the draft, so that an empty field is a mistake.
    pub(crate) was_tried: bool,
    /// What the draft is for, and the last market the app named.
    home: Option<Home>,
    symbol: Option<String>,
    /// The presses that are down, the first one first.
    down: Vec<Down>,
    /// What the press was made with that ends with this input.
    ending: Option<Presser>,
    /// Whether a press that is down made the ticket write a number out. Nothing goes until all are up.
    is_press_spent: bool,
    pub(crate) seen: Seen,
    /// Where the pointer is, while it's over the panel.
    pub(crate) pointer: Option<Point>,
    /// The part that a press went down on and that isn't let go yet.
    pub(crate) held: Option<Key>,
    /// Whether the user's last input was a key, so the focus ring shows.
    pub(crate) keyboard: bool,
    cursor: Cursor,
    pub(crate) measured: RefCell<Measured>,
    pub(crate) ui: Ui,
}

impl Ticket {
    pub(crate) fn new() -> Self {
        Self {
            ui: widgets(),
            ..Self::default()
        }
    }

    pub(crate) fn market(&self) -> Option<&Market> {
        match &self.broker {
            Broker::Ready(market) => Some(market),
            Broker::Unknown
            | Broker::Missing
            | Broker::KeyNeeded
            | Broker::Loading
            | Broker::Unreadable
            | Broker::InUse => None,
        }
    }

    /// Whether the account's own broker said what is in the rows.
    fn has_own_rows(&self) -> bool {
        matches!(self.broker.with(&self.rows), Broker::Ready(_))
    }

    /// What the account's broker says, or nothing until it does.
    pub(crate) fn books(&self) -> &Books {
        if self.has_own_rows() {
            &self.rows
        } else {
            &self.no_rows
        }
    }

    fn on(&self) -> Option<On<'_>> {
        let account = self.account.as_ref();
        self.market().map(|market| On {
            books: self.books(),
            market,
            most_value: account.and_then(|account| account.most_value),
            own: self.sending.name(),
        })
    }

    /// The orders by hand whose outcome nobody knows, that the broker doesn't list, and beside which
    /// the user hasn't started another.
    fn unsettled(&self) -> impl Iterator<Item = Row> + '_ {
        let all = self.market().into_iter();
        let all = all.flat_map(|market| unlisted(self.books(), market));
        all.filter(|order| {
            let was_let_go = self.let_go.iter().any(|one| {
                self.home.as_ref() == Some(&one.home) && order.name.is(Name::by_hand(one.name))
            });
            order.name.by_strategy != Some(true) && !was_let_go
        })
    }

    /// The app's word that another order may start, if it is about one that keeps the form shut.
    fn new_order(&self) -> Option<&NewOrder> {
        let new_order = self.account.as_ref()?.new_order.as_ref()?;
        let beside = new_order.beside;
        let is_own = self.sending.name() == Some(beside) && self.is_open();
        let mut unsettled = self.unsettled();
        let is_open = is_own || unsettled.any(|order| order.name.is(Name::by_hand(beside)));
        is_open.then_some(new_order)
    }

    /// Whether the ticket's own order is on its way, or nobody knows what became of it.
    fn is_open(&self) -> bool {
        let own = self.sending.answer(self.books());
        matches!(own, Some(Answer::Sending | Answer::Unknown))
    }

    /// What became of the last order here. One the app lists as unknown counts, also if the ticket has
    /// forgotten it or never sent it.
    fn answer(&self) -> Option<Answer> {
        let own = self.sending.answer(self.books());
        match own {
            Some(Answer::Sending) if self.new_order().is_none() => own,
            // The app says that another may start, so nobody knows about this one.
            Some(Answer::Sending | Answer::Unknown) => Some(Answer::Unknown),
            _ if self.unsettled().next().is_some() => Some(Answer::Unknown),
            _ => own,
        }
    }

    /// The order that keeps the form shut, as in `Sell 0.2000 BTC`, if it isn't the one in the form.
    fn other(&self) -> Option<String> {
        let order = if let Some(new_order) = self.new_order() {
            let beside = new_order.beside;
            let mut all = self
                .unsettled()
                .filter(|_| self.sending.name() != Some(beside));
            all.find(|order| order.name.is(Name::by_hand(beside)))?
        } else {
            let own = self.sending.answer(self.books());
            let mut all = self.unsettled().filter(|_| own != Some(Answer::Unknown));
            all.next()?
        };
        let (on, size) = self.on().zip(order.remaining)?;
        let verb = if size.is_sign_negative() {
            "Sell"
        } else {
            "Buy"
        };
        let size = on.steps().1.write_size(size.abs());
        Some(format!("{verb} {size} {}", on.market.base))
    }

    pub(crate) fn now(&self) -> Now {
        let mut held = self.down.iter().filter_map(|down| down.held.as_ref());
        let (sums, last) = if let Some(shown) = held.next() {
            (shown.sums.clone(), shown.last)
        } else {
            let sums = self.on().map(|on| Sums::of(&self.draft, on));
            (sums.unwrap_or_default(), self.books().last)
        };
        let before = Before {
            answer: self.answer(),
            new_order: self.new_order(),
            other: self.other(),
        };
        let account = self.account.as_ref();
        let broker = self.broker.with(&self.rows);
        let mut gate = Gate::of(broker, account, &before, self.draft.kind);
        if gate.press == Press::Open && self.way == Way::Closed {
            gate.press = Press::Shut;
        }
        Now { sums, last, gate }
    }

    /// What the words of `now` are about, if there is a market.
    pub(crate) fn about<'a>(&'a self, now: &'a Now) -> Option<About<'a>> {
        let on = self.on()?;
        Some(About {
            draft: &self.draft,
            sums: &now.sums,
            market: on.market,
            step: on.steps().1,
            was_tried: self.was_tried,
        })
    }

    fn is_sale(&self) -> bool {
        self.draft.side == Side::Sell
    }

    /// How many exits an order may carry here. Without a word from the broker that is one.
    pub(crate) fn most_exits(&self) -> usize {
        let most = self.books().terms.exits.unwrap_or(1);
        usize::try_from(most).unwrap_or_default()
    }

    /// Whether the ticket offers exits, or the order carries one that has to stay in sight.
    pub(crate) fn has_exits(&self) -> bool {
        let Exits { stop, target } = self.draft.exits;
        !self.is_sale() && (self.most_exits() > 0 || stop || target)
    }

    /// Whether a stop and a target are chosen each by itself.
    pub(crate) fn has_two_exits(&self) -> bool {
        self.most_exits() > 1
    }

    /// Whether the ticket shows `field`.
    pub(crate) fn shows(&self, field: Field) -> bool {
        let exits = self.draft.exits;
        match field {
            Field::Price | Field::Amount => true,
            Field::Stop => !self.is_sale() && exits.stop,
            Field::Target => !self.is_sale() && exits.target,
        }
    }

    /// Whether the user can type in `field` while the form is open.
    pub(crate) fn takes_text(&self, field: Field) -> bool {
        self.shows(field) && !(field == Field::Price && self.draft.kind == Kind::Market)
    }

    /// The last price as the market writes it.
    pub(crate) fn last_price(&self, sums: &Sums) -> String {
        let price = self.on().zip(sums.price);
        price.map_or_else(String::new, |(on, price)| on.steps().0.write_price(price))
    }

    fn quote(&self) -> &str {
        self.market().map_or("", |market| &market.quote)
    }

    fn steps(&self) -> Option<(Step, Step)> {
        self.on().map(|on| on.steps())
    }

    /// Writes the number in `field` out as the market does. Says whether the user has to see that
    /// before anything goes. Until the account's rows are here nobody knows how the market does it.
    fn settle(&mut self, field: Field) -> bool {
        if !self.takes_text(field) || !self.has_own_rows() {
            return false;
        }
        let Some(steps) = self.steps() else {
            return false;
        };
        let quote = self.quote().to_owned();
        let before = self.draft.texts.of(field).clone();
        let has_to_be_seen = self.draft.settle(field, steps, &quote);
        if *self.draft.texts.of(field) != before {
            self.put_caret_last(field);
        }
        if has_to_be_seen {
            self.hide();
        }
        has_to_be_seen
    }

    /// Nothing goes before another View has shown the form.
    fn hide(&mut self) {
        self.seen.form = None;
        self.let_numbers_go();
    }

    /// The numbers follow the price again while a press is down, and that press sends nothing.
    fn let_numbers_go(&mut self) {
        for down in &mut self.down {
            down.held = None;
        }
    }

    fn put_caret_last(&mut self, field: Field) {
        let length = self.draft.texts.of(field).as_str().len();
        self.ui.set_caret(key_of(field), length);
    }

    /// Writes `text` into `field`, as the ticket itself does.
    fn write(&mut self, field: Field, text: String) {
        *self.draft.texts.of_mut(field) = Text::written(text);
        self.put_caret_last(field);
    }

    fn clear(&mut self, field: Field) {
        *self.draft.texts.of_mut(field) = Text::default();
    }

    /// The user changed the order, so what was said of the last one goes.
    fn touch(&mut self) {
        let answer = self.sending.answer(self.books());
        if matches!(
            answer,
            Some(Answer::Refused(_) | Answer::Ended(_) | Answer::NotSent(_))
        ) {
            self.sending = Sending::Nothing;
        }
    }

    /// Asks the host whether an order could reach a broker, which it only says for a View and an input.
    /// A press that is down while none could sends nothing, also if one could again before it ends.
    fn look_for_a_broker(&mut self) {
        self.way = if (self.host.can_order)() {
            Way::Open
        } else {
            Way::Closed
        };
        self.check_presses();
    }

    /// Takes in what the host has said since the last time about the orders that went out.
    fn hear_host(&mut self) {
        let mut lines = std::mem::take(&mut self.lines);
        lines.retain_mut(|(call, line)| {
            for news in line.by_ref() {
                // An order whose outcome is unknown may still be answered.
                let is_last = news.as_ref().map_or(true, OrderNews::is_last);
                if let Some(news) = News::of(news) {
                    self.hear(*call, news);
                }
                if is_last {
                    return false;
                }
            }
            true
        });
        self.lines = lines;
    }

    /// Takes in what became of the order that the `call` was for, wherever the user is by now.
    pub(crate) fn hear(&mut self, call: u64, news: News) {
        if call == self.call && self.sending != Sending::Nothing {
            self.sending.hear(news);
            return;
        }
        if let Some(one) = self.calls.iter_mut().find(|one| one.id == call) {
            one.sending.hear(news);
        }
    }

    /// Starts a new draft once the last order is placed: on the same side and at the same price, with
    /// no size and no exits.
    ///
    /// Only a View and an input do this. The host hands over the app's data before those, and rows that
    /// come before it may be another account's, with an order of the same name.
    fn follow(&mut self) {
        if let Some(told) = self.sending.told(self.books()) {
            self.sending = told;
        }
        if self.sending.answer(self.books()) != Some(Answer::Placed) {
            return;
        }
        self.sending = Sending::Nothing;
        let was = std::mem::take(&mut self.draft);
        self.draft = Draft {
            side: was.side,
            kind: was.kind,
            unit: was.unit,
            texts: Texts {
                price: was.texts.price,
                ..Texts::default()
            },
            exits: Exits::default(),
        };
        self.was_tried = false;
    }

    /// Starts empty, and nothing brings back what was typed before.
    fn start_over(&mut self) {
        self.draft = Draft::default();
        self.sending = Sending::default();
        self.was_tried = false;
        self.hide();
        let focus = self.ui.focus().filter(|&key| key != NEW_ORDER);
        self.ui = widgets();
        self.ui.set_focus(focus);
    }

    /// Puts the order on show with the others, if one went out.
    fn put_away(&mut self) {
        let sending = std::mem::take(&mut self.sending);
        let Some(home) = self.home.clone().filter(|_| sending != Sending::Nothing) else {
            return;
        };
        self.calls.push(Call {
            id: self.call,
            home,
            draft: std::mem::take(&mut self.draft),
            order: self.order.take(),
            sending,
        });
    }

    /// Turns to the account and the market that the app names now. An order for one never goes to the
    /// next, so the ticket starts empty there. One that went out comes back with its own.
    fn go_home(&mut self) {
        let account = self.account.as_ref().zip(self.symbol.as_ref());
        let home = account.map(|(account, symbol)| Home {
            account: account.name.clone(),
            is_live: account.is_live,
            symbol: symbol.clone(),
        });
        if home == self.home {
            return;
        }
        self.put_away();
        self.start_over();
        let mut calls = self.calls.iter();
        let own = calls.position(|call| Some(&call.home) == home.as_ref());
        if let Some(at) = own {
            let call = self.calls.remove(at);
            self.call = call.id;
            self.draft = call.draft;
            self.order = call.order;
            self.sending = call.sending;
        }
        self.home = home;
    }

    /// Whether the app lists the order `name` as one that nobody knows about.
    fn lists(&self, name: OrderName) -> bool {
        let mut listed = self.market().into_iter().flat_map(|market| &market.unknown);
        listed.any(|order| order.name.is(Name::by_hand(name)))
    }

    /// Finds an order that went out without a name among those the app lists: the one with its side, its
    /// size and its prices.
    fn find_lost(&mut self) {
        let Some(order) = self
            .order
            .as_ref()
            .filter(|_| self.sending == Sending::Lost)
        else {
            return;
        };
        let listed = self.unsettled().find(|listed| order.is_like(listed));
        let name = listed.and_then(|listed| Some((listed.name.time, listed.name.id?)));
        if let Some(name) = name {
            self.sending = Sending::Unknown(name);
        }
    }

    /// Counts these orders as the ones that the app lists.
    fn count(&mut self, orders: impl IntoIterator<Item = Row>) {
        if let Broker::Ready(market) = &mut self.broker {
            market.unknown.extend(orders);
        }
    }

    /// Counts the orders of this account and market that the user let go of before the app listed them.
    /// Once it did, it knows better than the ticket how long they count.
    fn count_let_go(&mut self) {
        let mut let_go = std::mem::take(&mut self.let_go);
        for one in &mut let_go {
            if self.home.as_ref() == Some(&one.home) {
                one.order = one.order.take().filter(|_| !self.lists(one.name));
                self.count(one.order.as_ref().map(|order| order.unknown(one.name)));
            }
        }
        self.let_go = let_go;
    }

    /// Starts another order beside the one that the app named, and beside no other: one that is on its
    /// way too, or that nobody knows about either, still keeps the form shut. The one that is let go
    /// still counts, and the ticket never sends it again.
    fn begin_another(&mut self) {
        let Some(beside) = self.new_order().map(|new_order| new_order.beside) else {
            return;
        };
        let is_own = self.sending.name() == Some(beside);
        let is_of_other = self.is_open() && !is_own;
        let order = self.order.take_if(|_| is_own);
        let order = order.filter(|_| !self.lists(beside));
        self.count(order.as_ref().map(|order| order.unknown(beside)));
        let home = self.home.clone();
        self.let_go.extend(home.map(|home| LetGo {
            home,
            name: beside,
            order,
        }));
        if is_of_other {
            self.hide();
        } else {
            self.start_over();
        }
    }

    /// Sends the order that is on show, once, if nothing keeps it from going. The order goes as the
    /// last View showed it.
    ///
    /// A press that makes the ticket write a number out sends nothing, since the user hasn't seen what
    /// it was read as.
    fn send(&mut self) {
        if self.is_press_spent || self.now().gate.press != Press::Open {
            return;
        }
        for field in Field::ALL {
            // What that writes out isn't on show yet, so then there is no form to send.
            self.settle(field);
        }
        let shown = match self.ending {
            // What the button said when this press went down on it.
            Some(by) => {
                let down = self.down.iter().find(|down| down.by == by);
                down.and_then(|down| down.held.as_ref())
            }
            None => self.seen.form.as_ref(),
        };
        let shown = shown.filter(|shown| self.is_same(&shown.draft));
        let order = shown.and_then(|shown| self.allowed(shown));
        let Some(order) = order else {
            self.say_why();
            return;
        };
        let (sending, line) = match (self.host.ask)(&order) {
            // Another press may do it, and the button is shut while none can. So there is nothing to
            // say.
            Asked::Denied => return,
            Asked::Refused => (Sending::NotSent(String::new()), None),
            Asked::Taken(line) => (Sending::Waiting(None), Some(line)),
        };
        self.hide();
        self.was_tried = false;
        self.call_count += 1;
        self.call = self.call_count;
        self.lines.extend(line.map(|line| (self.call, line)));
        self.sending = sending;
        self.order = Some(order);
    }

    /// The order that `shown` was, if the account takes it now. The price is the one it was shown with,
    /// and all else may have changed since then: the cash, the coins and the user's maximum.
    fn allowed(&self, shown: &Shown) -> Option<Order> {
        let (order, on) = shown.order.as_ref().zip(self.on())?;
        let mut draft = shown.draft.clone();
        // Half of the cash was this size then. What goes is the size and not another half.
        draft.unit = Unit::Coins;
        draft.texts.amount = Text::written(on.steps().1.write_size(order.size.abs()));
        let mut books = self.books().clone();
        books.last = shown.last;
        let on = On {
            books: &books,
            ..on
        };
        let now = Order::of(&draft, &Sums::of(&draft, on))?;
        (now == *order).then_some(now)
    }

    /// Shows what keeps the order from going, with the numbers of now.
    fn say_why(&mut self) {
        self.let_numbers_go();
        let Some(field) = self.now().sums.stops_at() else {
            return;
        };
        self.was_tried = true;
        if self.takes_text(field) {
            self.ui.set_focus(Some(key_of(field)));
            self.put_caret_last(field);
        }
    }

    /// Whether `draft` is the order that the user has now, however its numbers are written.
    fn is_same(&self, draft: &Draft) -> bool {
        let of = |draft: &Draft| (draft.side, draft.kind, draft.unit, draft.exits);
        let quote = self.quote();
        of(draft) == of(&self.draft)
            && Field::ALL
                .into_iter()
                .filter(|&field| self.takes_text(field))
                .all(|field| draft.read(field, quote) == self.draft.read(field, quote))
    }

    /// Does what the widgets ask for.
    fn act(&mut self, message: Message) {
        if message != Message::Send {
            self.touch();
            self.let_numbers_go();
        }
        match message {
            Message::Edit(field, text) => self.draft.texts.of_mut(field).edit(&text),
            Message::ChooseSide(index) => {
                self.draft.side = SIDES.get(index).copied().unwrap_or_default();
            }
            Message::ChooseKind(index) => {
                self.choose_kind(KINDS.get(index).copied().unwrap_or_default());
            }
            Message::ChooseUnit(index) => {
                self.choose_unit(UNITS.get(index).copied().unwrap_or_default());
            }
            Message::ChooseExit(index) => {
                self.draft.exits = Exits::default();
                match index {
                    1 => self.set_exit(Field::Stop, true),
                    2 => self.set_exit(Field::Target, true),
                    _ => {}
                }
            }
            Message::SetStop(is_on) => self.set_exit(Field::Stop, is_on),
            Message::SetTarget(is_on) => self.set_exit(Field::Target, is_on),
            Message::Send => self.send(),
            Message::NewOrder => {
                if self.now().gate.press == Press::NewOrder {
                    self.begin_another();
                }
            }
        }
    }

    /// Changes the type. A price that nobody typed yet starts near the last one.
    fn choose_kind(&mut self, kind: Kind) {
        let was = std::mem::replace(&mut self.draft.kind, kind);
        let is_empty = self.draft.texts.price.as_str().is_empty();
        if kind == Kind::Market || (was != Kind::Market && !is_empty) {
            return;
        }
        // The one from before the market is an old one.
        self.clear(Field::Price);
        let price = self.steps().zip(self.books().last).zip(self.range);
        let price = price.and_then(|(((step, _), last), range)| {
            let price = starting_price(kind, self.draft.side, last, range, step)?;
            Some(step.write_price(price))
        });
        if let Some(price) = price {
            self.write(Field::Price, price);
        }
    }

    /// Turns the exit in `field` on or off. One that is on and has no price that can be starts at an
    /// average range from the entry.
    fn set_exit(&mut self, field: Field, is_on: bool) {
        let is_stop = field == Field::Stop;
        let exits = &mut self.draft.exits;
        let exit = if is_stop {
            &mut exits.stop
        } else {
            &mut exits.target
        };
        *exit = is_on;
        let entry = self.now().sums.price;
        let Some((entry, (step, _))) = entry.zip(self.steps()).filter(|_| is_on) else {
            return;
        };
        let is_right = |price: f64| {
            if is_stop {
                price < entry
            } else {
                price > entry
            }
        };
        let price = self.draft.read(field, self.quote()).above_0();
        if price.is_some_and(is_right) {
            return;
        }
        self.clear(field);
        let price = self.range;
        let price = price.and_then(|range| starting_exit(is_stop, entry, range, step));
        if let Some(price) = price {
            self.write(field, step.write_price(price));
        }
    }

    /// Changes what the size is typed in, and writes the same size in it. One that can't be told in the
    /// new unit goes, since its number would mean another size there.
    fn choose_unit(&mut self, unit: Unit) {
        if unit == self.draft.unit {
            return;
        }
        let sums = self.now().sums;
        self.draft.unit = unit;
        self.clear(Field::Amount);
        let Some((_, step)) = self.steps() else {
            return;
        };
        let size = sums.size.filter(|&size| size > 0.0);
        let text = size.and_then(|size| match unit {
            Unit::Coins => Some(step.write_size(size)),
            Unit::Money => Some(amount(sums.value?, self.quote())),
            Unit::Percent => Some(exact(Step::of_decimals(2).down(sums.share?), 0)),
        });
        if let Some(text) = text {
            self.write(Field::Amount, text);
        }
    }

    /// The field that has the keyboard.
    fn focused_field(&self) -> Option<Field> {
        let focus = self.ui.focus()?;
        let mut fields = Field::ALL.into_iter();
        fields.find(|&field| key_of(field) == focus)
    }

    /// Moves the number of the field that has the keyboard, if `event` is an arrow up or down. Says
    /// whether it did.
    fn move_by_key(&mut self, event: &InputEvent) -> bool {
        let InputEvent::Key(KeyEvent {
            key: KeyName::Named(name @ (NamedKey::ArrowUp | NamedKey::ArrowDown)),
            state: KeyState::Pressed | KeyState::Repeated,
            modifiers,
            ..
        }) = event
        else {
            return false;
        };
        let has_other = modifiers.control || modifiers.alt || modifiers.meta;
        let field = self.focused_field().filter(|&field| self.takes_text(field));
        let Some(field) = field.filter(|_| !has_other && !self.ui.is_composing()) else {
            return false;
        };
        if !self.now().gate.is_form_open {
            return false;
        }
        let far = if modifiers.shift { FAR } else { 1.0 };
        let way = if *name == NamedKey::ArrowUp {
            far
        } else {
            -far
        };
        self.touch();
        self.let_numbers_go();
        if let Some(text) = self.moved_by(field, way) {
            self.write(field, text);
        }
        true
    }

    /// The number of `field` moved by so many moves, or `None` where that isn't one: with no price to
    /// start from, or from a text that is no number.
    fn moved_by(&self, field: Field, moves: f64) -> Option<String> {
        let (price_step, size_step) = self.steps()?;
        let last = self.books().last;
        let typed = match self.draft.read(field, self.quote()) {
            Typed::Number(number) => Some(number),
            Typed::Empty => None,
            Typed::Wrong => return None,
        };
        if field != Field::Amount {
            let from = typed.or(last)?;
            let price = from + moves * price_move(from, price_step);
            return Some(price_step.write_price(price_step.nearest(price).max(price_step.size())));
        }
        let from = typed.unwrap_or_default();
        let to = |by: f64| (from + moves * by).max(0.0);
        Some(match self.draft.unit {
            Unit::Coins => {
                let price = self.now().sums.price.or(last)?;
                let size = to(size_move(price, size_step));
                size_step.write_size(size_step.nearest(size))
            }
            Unit::Money => amount(to(MONEY_MOVE), self.quote()),
            Unit::Percent => exact(to(PERCENT_MOVE).min(100.0), 0),
        })
    }

    /// Notes where the pointer is, what a press went down on, and whether the user is on the keyboard.
    fn notice(&mut self, event: &InputEvent) {
        match event {
            // The release of a key that closed something else isn't the user's move to the keyboard.
            InputEvent::Key(key) => self.keyboard |= key.state != KeyState::Released,
            InputEvent::Pointer(pointer) => {
                self.pointer = (pointer.action != PointerAction::Left).then_some(pointer.point);
            }
            InputEvent::Touch(_) | InputEvent::Wheel(_) => {}
        }
        let Some(press) = press_of(event).filter(|press| press.is_down) else {
            return;
        };
        // One whose end got lost starts again.
        self.down.retain(|down| down.by != press.by);
        self.is_press_spent &= !self.down.is_empty();
        let mut held = None;
        if press.by.is_main() {
            self.keyboard = false;
            self.held = self.seen.parts.at(press.point).map(|part| part.key);
            // A press on the button that says "Sending…" sends nothing, whatever comes before its end.
            if self.held == Some(SEND) && self.now().gate.press == Press::Open {
                let shown = self.seen.form.clone();
                held = shown.filter(|shown| self.is_same(&shown.draft));
            }
        }
        let by = press.by;
        self.down.push(Down { by, held });
    }

    /// Lets the numbers go that a press holds once the button takes none any more, as in an account
    /// that was locked meanwhile.
    fn check_presses(&mut self) {
        if !self.down.is_empty() && self.now().gate.press != Press::Open {
            self.let_numbers_go();
        }
    }

    /// What a View depends on that an input can change without the widgets' knowing.
    fn looks(&self) -> Looks {
        Looks {
            draft: self.draft.clone(),
            lit: self.lit(),
            held: self.held,
            holds_numbers: self.down.iter().any(|down| down.held.is_some()),
            keyboard: self.keyboard,
        }
    }

    /// Forgets the presses that `is_over` names, whose ends never come.
    fn end_presses(&mut self, is_over: impl Fn(Presser) -> bool) {
        self.down.retain(|down| !is_over(down.by));
        if !self.down.iter().any(|down| down.by.is_main()) {
            self.held = None;
        }
        self.is_press_spent &= !self.down.is_empty();
    }

    /// The part under the pointer.
    pub(crate) fn lit(&self) -> Option<Key> {
        let part = self.seen.parts.at(self.pointer?)?;
        Some(part.key)
    }

    /// Hands `event` to the widgets as they were in the last View.
    fn ask_widgets(
        &mut self,
        event: &panel::Event,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Response<Message> {
        let mut ui = std::mem::take(&mut self.ui);
        let tree = self.tree(&self.now());
        let lengths = self.seen.lengths.as_ref().unwrap_or(lengths);
        let response = match event {
            panel::Event::Input(input) => {
                // A button doesn't follow a press that moves off it.
                let field = self.held.filter(|&held| is_field(held));
                let input = self.seen.parts.for_widgets(input, field);
                ui.input(&tree, &input, lengths, measure)
            }
            panel::Event::Text(text) => ui.text(&tree, text, lengths, measure),
        };
        drop(tree);
        self.ui = ui;
        response
    }

    /// Does what an input asked for: first the edits, then the field that the user left is written out,
    /// and then the rest. `is_down` says that a press went down with it.
    fn take_in(&mut self, messages: Vec<Message>, left: Option<Field>, is_down: bool) {
        let is_edit = |message: &Message| matches!(message, Message::Edit(..));
        let (edits, others): (Vec<_>, Vec<_>) = messages.into_iter().partition(is_edit);
        let was_edited = !edits.is_empty();
        for edit in edits {
            self.act(edit);
        }
        let has_to_be_seen = left.is_some_and(|field| self.settle(field));
        // The press that leaves a field goes down before the button is pressed.
        self.is_press_spent |= is_down && (has_to_be_seen || was_edited);
        for message in others {
            self.act(message);
        }
    }
}

/// The widgets before the user touched them.
fn widgets() -> Ui {
    let mut ui = Ui::new();
    ui.set_semantic_tree(true);
    ui
}

fn is_field(key: Key) -> bool {
    Field::ALL.into_iter().any(|field| key_of(field) == key)
}

impl Presser {
    /// Whether it presses what is under it. The other buttons of a mouse only move the keyboard.
    fn is_main(self) -> bool {
        match self {
            Self::Button(button) => button == Button::Primary,
            Self::Finger(_) => true,
        }
    }
}

/// A press that goes down or up.
#[derive(Clone, Copy, Debug)]
struct PressEvent {
    by: Presser,
    is_down: bool,
    point: Point,
}

fn press_of(event: &InputEvent) -> Option<PressEvent> {
    let (by, is_down, point) = match event {
        InputEvent::Pointer(pointer) => {
            let (button, is_down) = match pointer.action {
                PointerAction::Pressed(button) => (button, true),
                PointerAction::Released(button) => (button, false),
                PointerAction::Moved | PointerAction::Left => return None,
            };
            (Presser::Button(button), is_down, pointer.point)
        }
        InputEvent::Touch(touch) => {
            let is_down = match touch.phase {
                TouchPhase::Started => true,
                TouchPhase::Ended | TouchPhase::Cancelled => false,
                TouchPhase::Moved => return None,
            };
            (Presser::Finger(touch.finger), is_down, touch.point)
        }
        InputEvent::Key(_) | InputEvent::Wheel(_) => return None,
    };
    Some(PressEvent { by, is_down, point })
}

impl Node for Ticket {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    /// None of them is needed, so moving the panel to another account empties it at once and doesn't
    /// leave the last one's rows until the new broker has filled them all.
    fn input_is_optional(&self, _port: usize) -> bool {
        true
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        let start = context.starting_over().then(|| context.now());
        self.rows.read(inputs, start);
        if let Some(bars) = inputs.last() {
            self.range = average_range(bars.dataset);
        }
        self.hear_host();
        self.check_presses();
        Ok(Vec::new())
    }
}

impl Panel for Ticket {
    fn app_data(&mut self, data: &AppData) -> Result<(), String> {
        let (account, broker) = match account::read(data) {
            Ok(Some(read)) => read,
            Ok(None) => return Ok(()),
            Err(error) => {
                // It may be about another account, so nothing goes until the app says which.
                self.account = None;
                self.broker = Broker::Unreadable;
                self.check_presses();
                return Err(error);
            }
        };
        self.account = Some(account);
        self.broker = broker;
        // While an account loads it has no market, and the last one stays.
        let symbol = self.market().map(|market| market.symbol.clone());
        self.symbol = symbol.or(self.symbol.take());
        self.go_home();
        self.find_lost();
        self.count_let_go();
        self.check_presses();
        Ok(())
    }

    fn view(
        &mut self,
        view: &View,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        self.look_for_a_broker();
        self.follow();
        Ok(self.draw(view, lengths, measure))
    }

    fn input(
        &mut self,
        event: &panel::Event,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Handled, String> {
        self.look_for_a_broker();
        self.follow();
        let before = self.looks();
        if let panel::Event::Input(input) = event {
            self.notice(input);
            if self.move_by_key(input) {
                return Ok(Handled {
                    used: true,
                    redraw: true,
                    wake: false,
                    cursor: self.cursor,
                });
            }
        }
        let press = match event {
            panel::Event::Input(input) => press_of(input),
            panel::Event::Text(_) => None,
        };
        let is_down = press.is_some_and(|press| press.is_down);
        self.ending = press.filter(|press| !press.is_down).map(|press| press.by);
        if press.is_some() && self.ui.is_composing() {
            // The press ends that, and the user hasn't seen the number that is left.
            self.hide();
            self.is_press_spent = true;
        }
        let field = self.focused_field();
        let response = self.ask_widgets(event, lengths, measure);
        if let Some(text) = &response.copied {
            // Without the clipboard there is nothing the user could do.
            let _copied = achart_sdk::host::write_clipboard(text);
        }
        let is_lost = matches!(event, panel::Event::Text(TextEvent::FocusLost));
        let left = field.filter(|_| is_lost || self.focused_field() != field);
        self.take_in(response.messages, left, is_down);
        if let Some(by) = self.ending.take() {
            self.down.retain(|down| down.by != by);
            if by.is_main() {
                self.held = None;
            }
            self.is_press_spent &= !self.down.is_empty();
        }
        if is_lost {
            // The host tells nobody how a press ends after that.
            self.end_presses(|_| true);
        } else if matches!(event, panel::Event::Input(InputEvent::Pointer(pointer)) if pointer.action == PointerAction::Left)
        {
            // Nor how the mouse's do, once it's elsewhere. Of two buttons the first one that is let go
            // ends the hold on the pointer (engine `press_and_capture`).
            self.end_presses(|by| matches!(by, Presser::Button(_)));
        }
        self.cursor = match response.cursor {
            achart_ui::Cursor::Hand => Cursor::Hand,
            achart_ui::Cursor::Text => Cursor::Text,
            achart_ui::Cursor::Arrow | achart_ui::Cursor::ResizeLeftRight => Cursor::Arrow,
        };
        let is_changed = self.looks() != before;
        Ok(Handled {
            used: response.used,
            redraw: response.redraw || is_changed,
            wake: false,
            cursor: self.cursor,
        })
    }
}
