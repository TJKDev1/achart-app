//! The panel as the user has it: what they press and type, and what they see after it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::iter;
use std::rc::Rc;

use achart_sdk::draw::input::{
    Button, Input as InputEvent, Key as KeyName, KeyEvent, KeyState, Modifiers, NamedKey,
    PointerAction, PointerEvent, TextEvent, TouchEvent, TouchPhase,
};
use achart_sdk::draw::theme::Lengths;
use achart_sdk::draw::{Command, Length, Paint, Point, Rect, Weight};
use achart_sdk::host::order::OrderNews;
use achart_sdk::host::{ErrorKind, HostError};
use achart_sdk::panel::{AppData, Event, Handled, View, Viewed};
use achart_sdk::{Panel as _, Settings};
use achart_ui::Key;

use super::half_em::HalfEm;
use super::made::{Account, LIVE};
use super::paper;
use crate::account::ACCOUNT;
use crate::order::{Asked, Host, Line, News, Order, Sending};
use crate::ticket::{Ticket, key_of};
use crate::{Field, Kind, Side};

/// The ticket in the design's dock.
pub(super) const VIEW: View = View {
    width: 288.0,
    height: 457.0,
    step: 1,
    focused: true,
};
/// What the app says of an account on paper, and of one with real money.
pub(super) const PAPER: [&str; 3] = ["account|paper", "paper", "broker|Kraken"];
pub(super) const REAL: [&str; 3] = ["account|kraken", "live", "broker|Kraken"];

/// The app's data on the account with `lines`, each of whose fields are parted by `|`.
pub(super) fn account(lines: &[&str]) -> AppData {
    AppData {
        name: ACCOUNT.into(),
        data: lines.join("\n").replace('|', "\t").into_bytes(),
    }
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&line| line.to_owned()).collect()
}

/// A text as the user sees it.
#[derive(Clone, Debug)]
pub(super) struct Drawn {
    pub(super) text: String,
    pub(super) at: Point,
    pub(super) color: Paint,
    pub(super) weight: Weight,
    pub(super) size: Length,
}

/// The texts in `commands`, where a clip has moved them to.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "only these two commands have a text"
)]
pub(super) fn texts(commands: &[Command]) -> Vec<Drawn> {
    let mut drawn = Vec::new();
    for command in commands {
        match command {
            Command::Text {
                content,
                color,
                origin,
                weight,
                size,
                ..
            } => drawn.push(Drawn {
                text: content.clone(),
                at: *origin,
                color: *color,
                weight: *weight,
                size: *size,
            }),
            Command::Clip {
                offset, commands, ..
            } => drawn.extend(texts(commands).into_iter().map(|one| Drawn {
                at: Point::new(one.at.x + offset.x, one.at.y + offset.y),
                ..one
            })),
            _ => {}
        }
    }
    drawn
}

thread_local! {
    /// The last order that the ticket asked for.
    static LAST: RefCell<Option<Order>> = const { RefCell::new(None) };
    /// The line of each order it asked for, in their order.
    static LINES: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
}

/// The host's end of a line for the news of an order.
#[derive(Clone, Debug, Default)]
pub(super) struct Told(Rc<RefCell<VecDeque<Result<OrderNews, HostError>>>>);

impl Told {
    pub(super) fn say(&self, news: OrderNews) {
        self.0.borrow_mut().push_back(Ok(news));
    }

    /// The news stop with an error of the host's.
    pub(super) fn fail(&self) {
        self.0.borrow_mut().push_back(Err(HostError {
            kind: ErrorKind::Failed,
            message: "gone".to_owned(),
        }));
    }

    /// The ticket's end.
    pub(super) fn line(&self) -> Box<dyn Line> {
        let news = Rc::clone(&self.0);
        Box::new(iter::from_fn(move || news.borrow_mut().pop_front()))
    }

    /// Whether the ticket still has its end. The test has one, and so has the list of all lines.
    pub(super) fn is_held(&self) -> bool {
        Rc::strong_count(&self.0) > 2
    }
}

/// The line of the order that the ticket asked for after so many others.
pub(super) fn line(at: usize) -> Told {
    LINES.with_borrow(|lines| lines[at].clone())
}

/// A host that takes every order.
pub(super) fn take(order: &Order) -> Asked {
    LAST.set(Some(order.clone()));
    let line = Told::default();
    LINES.with_borrow_mut(|lines| lines.push(line.clone()));
    Asked::Taken(line.line())
}

/// A ticket and its last View.
pub(super) struct Screen {
    pub(super) ticket: Ticket,
    /// What the app said last of the account and of the market.
    app: Vec<String>,
    market: Vec<String>,
    /// The time of the step in which it connected them.
    pub(super) since: i64,
    pub(super) size: View,
    pub(super) lengths: Lengths,
    pub(super) viewed: Viewed,
}

impl Screen {
    /// The ticket on `books`, with what the app says of the market and of the account.
    pub(super) fn of(books: &Account, lines: &[&str], app: &[&str]) -> Self {
        LINES.take();
        let mut ticket = crate::order_ticket(&Settings::new()).unwrap();
        ticket.host = Host {
            ask: take,
            can_order: || true,
        };
        books.give(&mut ticket);
        let mut screen = Self {
            ticket,
            app: owned(app),
            market: owned(lines),
            since: 0,
            size: VIEW,
            lengths: Lengths::base(),
            viewed: Viewed::default(),
        };
        screen.tell();
        screen.look();
        screen
    }

    pub(super) fn on_paper() -> Self {
        Self::of(&paper(), &LIVE, &PAPER)
    }

    /// The design's buy: a limit with a size and no exit, as the user types it.
    pub(super) fn with_buy() -> Self {
        let mut screen = Self::on_paper();
        screen.choose(Side::Buy, Kind::Limit);
        screen.fill(Field::Price, "95400");
        screen.fill(Field::Amount, "0.05");
        screen
    }

    pub(super) fn choose(&mut self, side: Side, kind: Kind) {
        self.press(crate::ticket::SIDE.child(side as u64));
        self.press(crate::ticket::KIND.child(kind as u64));
    }

    /// Draws the panel, as the host does after an input.
    pub(super) fn look(&mut self) {
        let viewed = self.ticket.view(&self.size, &self.lengths, &HalfEm);
        self.viewed = viewed.unwrap();
    }

    /// Hands `event` to the panel without drawing it again.
    pub(super) fn blindly(&mut self, event: &Event) -> Handled {
        self.ticket.input(event, &self.lengths, &HalfEm).unwrap()
    }

    pub(super) fn input(&mut self, event: InputEvent) -> Handled {
        let handled = self.blindly(&Event::Input(event));
        self.look();
        handled
    }

    pub(super) fn pointer(&mut self, action: PointerAction, point: Point) -> Handled {
        self.input(pointer(action, point))
    }

    /// Where the part `key` is.
    pub(super) fn place(&self, key: Key) -> Rect {
        let mut parts = self.ticket.seen.parts.all.iter();
        let part = parts.find(|part| part.key == key);
        part.unwrap_or_else(|| panic!("{key:?} isn't there")).place
    }

    pub(super) fn middle(&self, key: Key) -> Point {
        let place = self.place(key);
        Point::new(place.x + place.width / 2.0, place.y + place.height / 2.0)
    }

    /// Clicks on the part `key`.
    pub(super) fn press(&mut self, key: Key) {
        self.click(self.middle(key));
    }

    pub(super) fn click(&mut self, point: Point) {
        self.pointer(PointerAction::Moved, point);
        self.pointer(PointerAction::Pressed(Button::Primary), point);
        self.pointer(PointerAction::Released(Button::Primary), point);
    }

    pub(super) fn touch(&mut self, key: Key) {
        self.touch_with(1, key);
    }

    pub(super) fn touch_with(&mut self, finger: u64, key: Key) {
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            self.finger(finger, phase, key);
        }
    }

    pub(super) fn finger(&mut self, finger: u64, phase: TouchPhase, key: Key) {
        let point = self.middle(key);
        self.input(InputEvent::Touch(TouchEvent {
            finger,
            phase,
            point,
        }));
    }

    /// The app says what it knows, without a View after it.
    fn tell(&mut self) {
        let since = [format!("since|{}", self.since)];
        let lines = self.app.iter().chain(&since).chain(&self.market);
        let lines: Vec<&str> = lines.map(String::as_str).collect();
        self.ticket.app_data(&account(&lines)).unwrap();
    }

    /// The app says something else of the account.
    pub(super) fn tell_account(&mut self, app: &[&str]) {
        self.app = owned(app);
        self.tell();
    }

    /// The app says something else of the market.
    pub(super) fn tell_market(&mut self, lines: &[&str]) {
        self.market = owned(lines);
        self.tell();
    }

    /// The app names another account and another market, whose rows are there already.
    pub(super) fn switch(&mut self, app: &[&str], lines: &[&str]) {
        self.name(app, lines);
        self.look();
    }

    /// The app says all it knows, without a View after it.
    pub(super) fn name(&mut self, app: &[&str], lines: &[&str]) {
        self.app = owned(app);
        self.tell_market(lines);
    }

    pub(super) fn key(&mut self, name: NamedKey) -> Handled {
        self.key_with(name, KeyState::Pressed, Modifiers::NONE)
    }

    pub(super) fn key_with(
        &mut self,
        name: NamedKey,
        state: KeyState,
        modifiers: Modifiers,
    ) -> Handled {
        self.input(key(name, state, modifiers))
    }

    /// Types `text` where the keyboard is.
    pub(super) fn write(&mut self, text: &str) {
        self.blindly(&Event::Text(TextEvent::Commit(text.into())));
        self.look();
    }

    /// Clicks into `field` and types `text` in the place of what is there.
    pub(super) fn fill(&mut self, field: Field, text: &str) {
        // A long name of a unit reaches the middle of the size's field.
        let place = self.place(key_of(field));
        let point = Point::new(place.x + 8.0, place.y + place.height / 2.0);
        self.click(point);
        self.key(NamedKey::End);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        self.key_with(NamedKey::Home, KeyState::Pressed, shift);
        if text.is_empty() {
            self.key(NamedKey::Backspace);
        } else {
            self.write(text);
        }
    }

    pub(super) fn text(&self, field: Field) -> &str {
        self.ticket.draft.texts.of(field).as_str()
    }

    pub(super) fn hear(&mut self, news: News) {
        self.ticket.hear(self.ticket.call, news);
        self.look();
    }

    /// The order that is on its way.
    pub(super) fn sent(&self) -> Option<Order> {
        let is_on_its_way = matches!(self.ticket.sending, Sending::Waiting(_));
        LAST.with_borrow(Clone::clone).filter(|_| is_on_its_way)
    }

    /// What the user sees, a line for each row from the top, with bars between the texts from the
    /// left.
    pub(super) fn shown(&self) -> Vec<String> {
        let mut drawn = texts(&self.viewed.commands);
        drawn.sort_by(|one, other| {
            let by_row = one.at.y.total_cmp(&other.at.y);
            by_row.then(one.at.x.total_cmp(&other.at.x))
        });
        // The units are smaller than the size beside them, so their feet are a little higher.
        let rows = drawn.chunk_by(|one, other| (one.at.y - other.at.y).abs() < 1.0);
        let rows = rows.map(|row| {
            let mut row: Vec<&Drawn> = row.iter().collect();
            row.sort_by(|one, other| one.at.x.total_cmp(&other.at.x));
            // A pale text is drawn over itself.
            row.dedup_by(|one, other| (&one.text, one.at) == (&other.text, other.at));
            let texts = row.iter().map(|drawn| drawn.text.as_str());
            texts.collect::<Vec<_>>().join(" | ")
        });
        rows.collect()
    }

    pub(super) fn shows(&self, text: &str) -> bool {
        texts(&self.viewed.commands)
            .iter()
            .any(|drawn| drawn.text == text)
    }

    /// The texts that are drawn on the part `key`, from the left, or `None` if it isn't there.
    pub(super) fn drawn_on(&self, key: Key) -> Option<Vec<String>> {
        let mut parts = self.ticket.seen.parts.all.iter();
        let place = parts.find(|part| part.key == key)?.place;
        let mut drawn = texts(&self.viewed.commands);
        drawn.retain(|one| {
            (place.x..place.x + place.width).contains(&one.at.x)
                && (place.y..place.y + place.height).contains(&one.at.y)
        });
        drawn.sort_by(|one, other| one.at.x.total_cmp(&other.at.x));
        Some(drawn.into_iter().map(|one| one.text).collect())
    }

    /// The text `text`, which has to be there.
    pub(super) fn find(&self, text: &str) -> Drawn {
        let drawn = texts(&self.viewed.commands);
        let found = drawn.iter().find(|drawn| drawn.text == text);
        found
            .unwrap_or_else(|| panic!("{text} in {drawn:?}"))
            .clone()
    }
}

pub(super) fn pointer(action: PointerAction, point: Point) -> InputEvent {
    InputEvent::Pointer(PointerEvent {
        action,
        point,
        modifiers: Modifiers::NONE,
    })
}

pub(super) fn key(name: NamedKey, state: KeyState, modifiers: Modifiers) -> InputEvent {
    InputEvent::Key(KeyEvent {
        key: KeyName::Named(name),
        unmodified: KeyName::Named(name),
        state,
        modifiers,
    })
}
