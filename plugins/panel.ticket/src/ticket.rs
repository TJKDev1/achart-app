//! The panel: what it knows, what the user does with it, and when an order goes.

use std::cell::RefCell;

use achart_plugin_account_view::books::{self, Books};
use achart_plugin_account_view::market::{self, Broker, Market};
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
use achart_sdk::draw::theme::{ColorToken, Lengths};
use achart_sdk::panel::{self, AppData, Cursor, Handled, View, Viewed};
use achart_ui::{Key, Response, Roles, Ui};

use crate::account::{Account, Gate, Press};
use crate::order::{Answer, News, Order, Sending};
use crate::parts::Parts;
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
}

/// What the last View showed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen {
    /// The order that was on show and what it was read from, unless something kept it from going.
    pub(crate) order: Option<(Draft, Order)>,
    pub(crate) parts: Parts,
    /// The lengths the widgets were laid out with.
    pub(crate) lengths: Option<Lengths>,
}

/// What the ticket works out for each View and each input.
#[derive(Clone, Debug)]
pub(crate) struct Now {
    pub(crate) sums: Sums,
    pub(crate) gate: Gate,
}

/// The order ticket.
#[derive(Debug, Default)]
pub(crate) struct Ticket {
    pub(crate) broker: Broker,
    /// `None` until the app said which one it is.
    pub(crate) account: Option<Account>,
    pub(crate) books: Books,
    /// The average range of the last bars.
    range: Option<f64>,
    pub(crate) draft: Draft,
    pub(crate) sending: Sending,
    /// Whether the user tried to send the draft, so that an empty field is a mistake.
    pub(crate) was_tried: bool,
    /// The market the draft is for.
    symbol: Option<String>,
    /// Whether the press that is down made the ticket write a number out. It sends nothing.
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
        let mut ui = Ui::new();
        ui.set_semantic_tree(true);
        ui.set_roles(Roles {
            // The text on a selection keeps its colour, so it needs a ground that every theme's text
            // can stand on. That of a chosen row is black in Swiss.
            selected_row: ColorToken::Track,
            ..Roles::default()
        });
        Self {
            ui,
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
            | Broker::Unreadable => None,
        }
    }

    fn on(&self) -> Option<On<'_>> {
        let account = self.account.as_ref();
        self.market().map(|market| On {
            books: &self.books,
            market,
            most_value: account.and_then(|account| account.most_value),
        })
    }

    pub(crate) fn now(&self) -> Now {
        let sums = self.on().map(|on| Sums::of(&self.draft, on));
        let answer = self.sending.answer(&self.books);
        Now {
            sums: sums.unwrap_or_default(),
            gate: Gate::of(
                &self.broker,
                self.account.as_ref(),
                answer.as_ref(),
                self.draft.kind,
            ),
        }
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
        let most = self.books.terms.exits.unwrap_or(1);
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
    /// before anything goes.
    fn settle(&mut self, field: Field) -> bool {
        if !self.takes_text(field) {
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
            // Nothing goes before a View has shown it.
            self.seen.order = None;
        }
        has_to_be_seen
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
        let answer = self.sending.answer(&self.books);
        if matches!(
            answer,
            Some(Answer::Refused(_) | Answer::Ended(_) | Answer::NotSent(_))
        ) {
            self.sending = Sending::Nothing;
        }
    }

    /// Takes in what became of the order that was sent. Nothing calls it before the engine's call for
    /// a panel's order is there (TJKDev1/achartengine#1019).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the ticket can't ask yet (#201)")
    )]
    pub(crate) fn hear(&mut self, news: News) {
        self.sending.hear(news);
        self.follow();
    }

    /// Starts a new draft once the last order is placed: on the same side and at the same price, with
    /// no size and no exits.
    fn follow(&mut self) {
        if self.sending.answer(&self.books) != Some(Answer::Placed) {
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

    /// Starts empty, as for another account or another market: an order for one never goes to the
    /// next.
    fn start_over(&mut self) {
        self.draft = Draft::default();
        self.sending = Sending::default();
        self.was_tried = false;
        self.seen.order = None;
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
        let mut was_written = false;
        for field in Field::ALL {
            was_written |= self.settle(field);
        }
        if was_written {
            return;
        }
        if let Some(field) = self.now().sums.stops_at() {
            self.was_tried = true;
            if self.takes_text(field) {
                self.ui.set_focus(Some(key_of(field)));
                self.put_caret_last(field);
            }
            return;
        }
        let shown = self.seen.order.take();
        let Some((_, order)) = shown.filter(|(draft, _)| self.is_same(draft)) else {
            return;
        };
        self.was_tried = false;
        self.sending = Sending::Waiting(order);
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
        let price = self.steps().zip(self.books.last).zip(self.range);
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
        if let Some(text) = self.moved_by(field, way) {
            self.write(field, text);
        }
        true
    }

    /// The number of `field` moved by so many moves, or `None` where that isn't one: with no price to
    /// start from, or from a text that is no number.
    fn moved_by(&self, field: Field, moves: f64) -> Option<String> {
        let (price_step, size_step) = self.steps()?;
        let last = self.books.last;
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
        let down = match event {
            // The release of a key that closed something else isn't the user's move to the keyboard.
            InputEvent::Key(key) => {
                self.keyboard |= key.state != KeyState::Released;
                return;
            }
            InputEvent::Pointer(pointer) => {
                self.pointer = (pointer.action != PointerAction::Left).then_some(pointer.point);
                pointer.action == PointerAction::Pressed(Button::Primary)
            }
            InputEvent::Touch(touch) => touch.phase == TouchPhase::Started,
            InputEvent::Wheel(_) => return,
        };
        if down {
            self.keyboard = false;
            self.is_press_spent = false;
            let point = match event {
                InputEvent::Pointer(pointer) => pointer.point,
                InputEvent::Touch(touch) => touch.point,
                InputEvent::Key(_) | InputEvent::Wheel(_) => return,
            };
            self.held = self.seen.parts.at(point).map(|part| part.key);
        }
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
    /// and then the rest.
    fn take_in(&mut self, messages: Vec<Message>, left: Option<Field>, is_press: bool) {
        let is_edit = |message: &Message| matches!(message, Message::Edit(..));
        let (edits, others): (Vec<_>, Vec<_>) = messages.into_iter().partition(is_edit);
        let was_edited = !edits.is_empty();
        for edit in edits {
            self.act(edit);
        }
        let has_to_be_seen = left.is_some_and(|field| self.settle(field));
        // The press that leaves a field goes down before the button is pressed.
        self.is_press_spent |= is_press && (has_to_be_seen || was_edited);
        for message in others {
            self.act(message);
        }
    }
}

fn is_field(key: Key) -> bool {
    Field::ALL.into_iter().any(|field| key_of(field) == key)
}

/// Whether a press goes down with `event`.
fn is_down(event: &panel::Event) -> bool {
    match event {
        panel::Event::Input(InputEvent::Pointer(pointer)) => {
            matches!(pointer.action, PointerAction::Pressed(_))
        }
        panel::Event::Input(InputEvent::Touch(touch)) => touch.phase == TouchPhase::Started,
        panel::Event::Input(InputEvent::Key(_) | InputEvent::Wheel(_)) | panel::Event::Text(_) => {
            false
        }
    }
}

/// Whether a press ends with `event`.
fn is_up(event: &panel::Event) -> bool {
    match event {
        panel::Event::Input(InputEvent::Pointer(pointer)) => {
            pointer.action == PointerAction::Released(Button::Primary)
        }
        panel::Event::Input(InputEvent::Touch(touch)) => {
            matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled)
        }
        panel::Event::Input(InputEvent::Key(_) | InputEvent::Wheel(_)) | panel::Event::Text(_) => {
            false
        }
    }
}

impl Node for Ticket {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.books.read(inputs, context.starting_over());
        if let Some(bars) = inputs.last() {
            self.range = average_range(bars.dataset);
        }
        self.follow();
        Ok(Vec::new())
    }
}

impl Panel for Ticket {
    fn app_data(&mut self, data: &AppData) -> Result<(), String> {
        if let Some(broker) = market::read(data)? {
            self.broker = broker;
            let symbol = self.market().map(|market| market.symbol.clone());
            if symbol.is_some() && symbol != self.symbol {
                self.start_over();
                self.symbol = symbol;
            }
        }
        if let Some(account) = Account::read(data)? {
            let is_other =
                |was: &Account| (&was.name, was.is_live) != (&account.name, account.is_live);
            if self.account.as_ref().is_some_and(is_other) {
                self.start_over();
            }
            self.account = Some(account);
        }
        Ok(())
    }

    fn view(
        &mut self,
        view: &View,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Viewed, String> {
        Ok(self.draw(view, lengths, measure))
    }

    fn input(
        &mut self,
        event: &panel::Event,
        lengths: &Lengths,
        measure: &dyn Measure,
    ) -> Result<Handled, String> {
        let before = (self.draft.clone(), self.lit(), self.held);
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
        let field = self.focused_field();
        let response = self.ask_widgets(event, lengths, measure);
        if let Some(text) = &response.copied {
            // Without the clipboard there is nothing the user could do.
            let _copied = achart_sdk::host::write_clipboard(text);
        }
        let is_lost = matches!(event, panel::Event::Text(TextEvent::FocusLost));
        let left = field.filter(|_| is_lost || self.focused_field() != field);
        let has_messages = !response.messages.is_empty();
        self.take_in(response.messages, left, is_down(event));
        if is_up(event) {
            self.held = None;
            self.is_press_spent = false;
        }
        self.cursor = match response.cursor {
            achart_ui::Cursor::Hand => Cursor::Hand,
            achart_ui::Cursor::Text => Cursor::Text,
            achart_ui::Cursor::Arrow | achart_ui::Cursor::ResizeLeftRight => Cursor::Arrow,
        };
        let is_changed = before != (self.draft.clone(), self.lit(), self.held);
        Ok(Handled {
            used: response.used,
            redraw: response.redraw || has_messages || is_changed,
            wake: false,
            cursor: self.cursor,
        })
    }
}
