//! The whole ticket, with everything that can happen to it in any order, beside a model that knows what
//! must be true.

use achart_sdk::core::Timestamp;
use achart_sdk::draw::Point;
use achart_sdk::draw::input::Input;
use achart_sdk::draw::input::{
    Button, Key as KeyName, KeyState, Modifiers, NamedKey, PointerAction, TextEvent, TouchEvent,
    TouchPhase,
};
use achart_sdk::panel::Event;
use achart_ui::Key;

use super::against::{Dice, exact};
use super::made::time;
use super::screen::{Screen, key, pointer};
use super::world::{Fate, Made, Place, asked, cost, host, set_sees, steps};
use crate::account::Press;
use crate::order::{Host, News, Order};
use crate::ticket::{EXIT, KIND, NEW_ORDER, SEND, SIDE, UNIT, key_of};
use crate::{Field, Kind, Side, Step};

/// What the user reads on the ticket, as far as it says what a press sends.
#[derive(Clone, Debug)]
struct Face {
    /// The account and the market that are on show.
    at: usize,
    /// What the button says, unless it is grey.
    words: Option<String>,
    /// The size that the numbers count with, since a live button doesn't name it.
    size: Option<f64>,
    kind: Kind,
    price: String,
    stop: Option<String>,
    /// The last price that the numbers count with.
    last: f64,
    /// Whether a number still stands as it was typed, with a comma or a `k` that can mean two things.
    is_rough: bool,
}

/// What a press is made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum With {
    Mouse,
    OtherButton,
    Finger(u64),
}

/// The finger that taps on everything else.
const TAPS: u64 = 9;

struct World {
    dice: Dice,
    screen: Screen,
    places: Vec<Place>,
    /// The one that the app names.
    at: usize,
    /// The one whose rows the ticket has instead, if the broker's haven't come since then.
    rows_of: Option<usize>,
    /// What the computer's clock says, and the time of the last step.
    clock: i64,
    now: i64,
    face: Face,
    /// The presses that are down, with what the button said if they went down on it.
    down: Vec<(With, Option<Face>)>,
    calls: u64,
    /// How many orders went, and how many times "New order" was pressed.
    sent: usize,
    started: usize,
    log: Vec<String>,
}

impl Drop for World {
    /// Says what led to a failure.
    fn drop(&mut self) {
        if std::thread::panicking() {
            let from = self.log.len().saturating_sub(40);
            for line in &self.log[from..] {
                println!("{line}");
            }
            println!("{:#?}", self.places[self.at]);
        }
    }
}

fn words(screen: &Screen, key: Key) -> Option<String> {
    let mut nodes: Vec<_> = screen.ticket.seen.parts.root.iter().collect();
    while let Some(node) = nodes.pop() {
        if node.id == key.0 {
            return (!node.states.disabled).then(|| node.name.clone());
        }
        nodes.extend(&node.children);
    }
    None
}

impl World {
    fn new(seed: u64) -> Self {
        let places = Place::all();
        let mut screen = Screen::on_paper();
        screen.ticket.host = Host(host);
        set_sees(true);
        drop(asked());
        let start = time("9/13:03").0;
        let mut world = Self {
            dice: Dice(seed),
            face: Self::read(&screen, 0),
            screen,
            places,
            at: 0,
            rows_of: None,
            clock: start,
            now: start,
            down: Vec::new(),
            calls: 0,
            sent: 0,
            started: 0,
            log: Vec::new(),
        };
        world.switch(0);
        world
    }

    fn read(screen: &Screen, at: usize) -> Face {
        let ticket = &screen.ticket;
        let form = ticket.seen.form.as_ref();
        Face {
            at,
            words: words(screen, SEND),
            size: form.and_then(|form| form.sums.size),
            kind: ticket.draft.kind,
            price: screen.text(Field::Price).to_owned(),
            stop: ticket
                .shows(Field::Stop)
                .then(|| screen.text(Field::Stop).to_owned()),
            last: form.and_then(|form| form.last).unwrap_or(f64::NAN),
            is_rough: Field::ALL.into_iter().any(|field| {
                let text = screen.text(field);
                let is_rough = text.ends_with('k') || (text.contains(',') && !text.contains('.'));
                is_rough && ticket.takes_text(field)
            }),
        }
    }

    fn place(&mut self) -> &mut Place {
        &mut self.places[self.at]
    }

    fn look(&mut self) {
        self.screen.look();
        self.face = Self::read(&self.screen, self.at);
    }

    /// Hands over an input that must not send an order.
    fn quietly(&mut self, event: Input) {
        self.screen.blindly(&Event::Input(event));
        self.look();
        nothing_went();
    }

    fn write(&mut self, event: TextEvent) {
        self.screen.blindly(&Event::Text(event));
        self.look();
        nothing_went();
    }

    fn has(&self, key: Key) -> bool {
        let mut parts = self.screen.ticket.seen.parts.all.iter();
        parts.any(|part| part.key == key)
    }

    /// Taps on the part `key`, if it is there.
    fn tap(&mut self, key: Key) {
        if self.has(key) {
            // The name of a unit can reach the middle of the size's field.
            let place = self.screen.place(key);
            let point = Point::new(place.x + 8.0, place.y + place.height / 2.0);
            for phase in [TouchPhase::Started, TouchPhase::Ended] {
                self.quietly(touch(TAPS, phase, point));
            }
        }
    }

    /// Types `text` in the place of what is in `field`.
    fn fill(&mut self, field: Field, text: &str) {
        self.tap(key_of(field));
        if self.screen.ticket.ui.focus() != Some(key_of(field)) {
            return;
        }
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        self.quietly(key(NamedKey::End, KeyState::Pressed, Modifiers::NONE));
        self.quietly(key(NamedKey::Home, KeyState::Pressed, shift));
        self.write(TextEvent::Commit(text.into()));
    }

    /// The time of the next step. It is later than the last one's also if the clock was set back, as the
    /// engine sees to.
    fn next_step(&mut self) -> Timestamp {
        self.clock += 1_000;
        self.now = self.clock.max(self.now + 1);
        Timestamp(self.now)
    }

    /// The user goes to a place, whose names and rows come at once, either of them first.
    fn switch(&mut self, at: usize) {
        self.at = at;
        let since = self.next_step();
        let place = &self.places[at];
        if self.dice.below(2) == 0 {
            place.tell_names(&mut self.screen, since);
            place.tell_books(&mut self.screen, since, true);
        } else {
            place.tell_books(&mut self.screen, since, true);
            place.tell_names(&mut self.screen, since);
        }
        self.rows_of = None;
        self.look();
    }

    /// The user goes to a place, and one of the ticket's inputs has nothing from there yet. So the
    /// engine doesn't start the ticket over, and it keeps the rows it has.
    fn switch_slowly(&mut self, at: usize) {
        let before = self.rows_of.unwrap_or(self.at);
        self.at = at;
        self.rows_of = Some(before);
        let since = self.next_step();
        self.places[at].tell_names(&mut self.screen, since);
        self.look();
    }

    /// The broker's rows come. After a slow switch they may be more of those from before it.
    fn tell_rows(&mut self) {
        let now = self.next_step();
        let is_there = self.rows_of.is_none() || self.dice.below(3) == 0;
        let of = self.rows_of.take_if(|_| is_there);
        let starting_over = of.is_some() || (is_there && self.dice.below(3) == 0);
        let place = &self.places[self.rows_of.unwrap_or(self.at)];
        place.tell_books(&mut self.screen, now, starting_over);
        if self.dice.below(4) > 0 {
            self.look();
        }
        nothing_went();
    }

    /// One of them says what it knows now, and the host may draw the ticket after it.
    fn tell(&mut self, tell: fn(&Place, &mut Screen)) {
        tell(&self.places[self.at], &mut self.screen);
        if self.dice.below(4) > 0 {
            self.look();
        }
        nothing_went();
    }

    /// The press `with` goes down on the button, or is let go there or elsewhere.
    fn press(&mut self, with: With, phase: TouchPhase, is_elsewhere: bool) {
        let point = if self.has(SEND) && !is_elsewhere {
            self.screen.middle(SEND)
        } else {
            Point::new(2.0, 300.0)
        };
        let is_down = phase == TouchPhase::Started;
        let at = self.down.iter().position(|(one, _)| *one == with);
        let held = at.and_then(|at| self.down.remove(at).1);
        if is_down {
            let is_main = with != With::OtherButton;
            let face = (self.has(SEND) && !is_elsewhere && is_main).then(|| self.face.clone());
            self.down.push((with, face));
        }
        let button = |button| {
            pointer(
                if is_down {
                    PointerAction::Pressed(button)
                } else {
                    PointerAction::Released(button)
                },
                point,
            )
        };
        let event = match with {
            With::Mouse => button(Button::Primary),
            With::OtherButton => button(Button::Secondary),
            With::Finger(finger) => touch(finger, phase, point),
        };
        self.screen.blindly(&Event::Input(event));
        self.went(held.filter(|_| !is_down));
        self.look();
    }

    /// Checks what went with the last input, which ended a press or was a key at `face`.
    fn went(&mut self, face: Option<Face>) -> usize {
        let (orders, is_taken) = asked();
        assert!(orders.len() < 2, "{orders:?}");
        let Some(order) = orders.first() else {
            return 0;
        };
        let face = face.unwrap_or_else(|| panic!("no press began on the button: {order:?}"));
        self.log.push(format!("went {order:?} at {face:?}"));
        self.was_on(&face, order);
        self.is_allowed(&face, order);
        if !is_taken {
            return 0;
        }
        let call = self.screen.ticket.call;
        assert!(call > self.calls, "every call has its own number");
        self.calls = call;
        self.place().add(order, Some(call));
        self.sent += 1;
        1
    }

    /// The order was on the button when its press began, for this account and this market.
    fn was_on(&self, face: &Face, order: &Order) {
        assert_eq!(face.at, self.at, "of another account or market");
        assert!(!face.is_rough, "the user hasn't seen how it was read");
        let place = &self.places[self.at];
        let verb = if order.size < 0.0 { "sell" } else { "buy" };
        let size = Step::new(Some(0.0001)).write_size(order.size.abs());
        let words = if place.is_live() {
            format!("Review live {verb}\u{2026}")
        } else {
            format!("Paper {verb} {size} {}", place.base)
        };
        assert_eq!(face.words.as_deref(), Some(words.as_str()));
        assert_eq!(face.size, Some(order.size.abs()));
        let price = |text: &str| text.replace(',', "").parse::<f64>().ok();
        let is_market = face.kind == Kind::Market;
        let expected = price(&face.price).filter(|_| !is_market);
        assert_eq!(order.limit.or(order.stop), expected, "{face:?}");
        assert_eq!(order.stop.is_some(), face.kind == Kind::Stop);
        assert_eq!(order.stop_loss, face.stop.as_deref().and_then(price));
    }

    /// The account takes it now, at the price that the press saw.
    fn is_allowed(&self, face: &Face, order: &Order) {
        let place = &self.places[self.at];
        assert_eq!(self.rows_of, None, "on the rows of another place");
        assert!(!place.is_locked && (place.is_connected || face.kind != Kind::Market));
        let in_the_way = place.made.iter().find(|made| made.is_in_the_way());
        assert!(in_the_way.is_none(), "beside {in_the_way:?}");
        let price = order.limit.or(order.stop).unwrap_or(face.last);
        let (size, price) = (steps(order.size, 0.0001), steps(price, 0.1));
        if size < 0 {
            let left = place.coins_left(face.kind == Kind::Market);
            assert!(-size <= left, "{left} coins are left");
            return;
        }
        assert!(place.knows_cash, "nobody knows the cash");
        let costs = cost(size, price, order.limit.is_some());
        let left = place.cash_left();
        assert!(costs <= left + 0.1, "{costs} of {left}");
        let most = place.most.map_or(f64::MAX, |most| exact(most, 0));
        assert!(exact(size, 4) * exact(price, 1) <= most + 0.01);
    }

    /// What must be true whatever happened.
    fn check(&self) {
        let ticket = &self.screen.ticket;
        let now = ticket.now();
        let place = &self.places[self.at];
        if self.rows_of.is_some() {
            assert!(!now.gate.is_form_open && now.gate.press == Press::Gone);
            assert_eq!(now.sums.free, None, "what another place has free");
            return;
        }
        let is_shut = place.made.iter().any(Made::is_in_the_way);
        assert!(!is_shut || now.gate.press != Press::Open, "beside another");
        let is_held = self.down.iter().any(|(_, face)| face.is_some());
        if !now.gate.is_form_open || is_held {
            return;
        }
        let free = now.sums.free;
        if ticket.draft.side == Side::Sell {
            let left = place.coins_left(ticket.draft.kind == Kind::Market);
            assert_eq!(free, Some(exact(left, 4)));
        } else if place.knows_cash {
            let (free, left) = (free.unwrap(), place.cash_left());
            // Each cost is rounded up.
            assert!((free - left).abs() < 0.2, "{free} is free, not {left}");
        } else {
            assert_eq!(free, None);
        }
    }
}

fn nothing_went() {
    assert_eq!(asked().0, [], "without a press on the button");
}

fn touch(finger: u64, phase: TouchPhase, point: Point) -> Input {
    Input::Touch(TouchEvent {
        finger,
        phase,
        point,
    })
}

/// What happens to the ticket.
impl World {
    /// Which step comes next. Half of them fit what the ticket shows, so that orders go and end.
    fn what_happens(&mut self) -> i64 {
        let now = self.screen.ticket.now();
        let is_held = self.down.iter().any(|(_, face)| face.is_some());
        if self.dice.below(2) == 0 {
            return self.dice.below(29);
        }
        if self.rows_of.is_some() {
            return self.dice.one_of(&[0, 3, 6, 14, 14, 17, 18, 20]);
        }
        match now.gate.press {
            Press::NewOrder => self.dice.one_of(&[18, 20, 21, 22]),
            Press::Open if is_held => self.dice.one_of(&[3, 3, 3, 14, 14, 16, 17, 18, 20]),
            Press::Open if now.sums.stops_at().is_none() => self.dice.one_of(&[0, 0, 6, 14]),
            Press::Open => 24,
            Press::Shut | Press::Sending | Press::Gone => {
                self.dice.one_of(&[16, 18, 18, 20, 21, 21])
            }
        }
    }

    fn step(&mut self) {
        let what = self.what_happens();
        self.log.push(format!("{what} at {}", self.at));
        match what {
            0..=2 => self.press_down(),
            3..=5 => self.let_go(),
            6 => self.enter(),
            7..=9 => self.choose(),
            10..=12 => self.type_in(),
            13 => self.other_key(),
            14 | 15 => self.change_books(),
            16 => self.change_rules(),
            17 => {
                let at = self.dice.one_of(&[0, 0, 1, 2, 3]);
                if self.dice.below(2) == 0 {
                    self.switch(at);
                } else {
                    self.switch_slowly(at);
                }
            }
            18 | 19 => self.hear(),
            20 => self.list(),
            21 | 27 | 28 => self.turn_up(),
            22 => self.new_order_beside(),
            23 => {
                self.write(TextEvent::FocusLost);
                self.forget_presses();
            }
            _ => self.write_a_right_one(),
        }
        nothing_went();
        self.check();
    }

    fn forget_presses(&mut self) {
        for (_, face) in &mut self.down {
            *face = None;
        }
    }

    /// The user writes an order that can go, and mostly presses the button then.
    fn write_a_right_one(&mut self) {
        let side = self.dice.one_of(&[0, 0, 1]);
        let kind = self.dice.one_of(&[0, 1, 1]);
        self.tap(SIDE.child(side));
        self.tap(KIND.child(kind));
        let unit = self.dice.one_of(&[0, 0, 2]);
        self.tap(UNIT.child(unit));
        self.fill(Field::Amount, if unit == 0 { "0.03" } else { "100" });
        if kind == 1 {
            let by = if side == 0 { -500 } else { 500 };
            let price = exact(self.place().price + by, 1).to_string();
            self.fill(Field::Price, &price);
        }
        if self.dice.below(4) > 0 {
            self.press_down();
        }
    }

    fn press_down(&mut self) {
        let fingers = [With::Mouse, With::Mouse, With::Finger(1), With::Finger(2)];
        let with = self.dice.one_of(&fingers);
        let with = if self.dice.below(8) == 0 {
            With::OtherButton
        } else {
            with
        };
        let is_elsewhere = self.dice.below(8) == 0;
        self.press(with, TouchPhase::Started, is_elsewhere);
    }

    fn let_go(&mut self) {
        let all: Vec<With> = self.down.iter().map(|(with, _)| *with).collect();
        if !all.is_empty() {
            let with = self.dice.one_of(&all);
            let is_elsewhere = self.dice.below(6) == 0;
            self.press(with, TouchPhase::Ended, is_elsewhere);
        }
    }

    fn enter(&mut self) {
        let is_new_order = self.screen.ticket.ui.focus() == Some(NEW_ORDER);
        if is_new_order {
            return;
        }
        let enter = key(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE);
        self.screen.blindly(&Event::Input(enter));
        let face = self.face.clone();
        self.went(Some(face));
        self.look();
    }

    fn choose(&mut self) {
        let index = self.dice.one_of(&[0, 1, 2]);
        let group = self.dice.one_of(&[SIDE, SIDE, KIND, KIND, UNIT, EXIT]);
        self.tap(group.child(index));
    }

    fn type_in(&mut self) {
        let price = exact(self.place().price + self.dice.below(400) - 200, 1).to_string();
        let prices = [
            "",
            "95,4",
            "3.4k",
            "1",
            price.as_str(),
            &price,
            &price,
            &price,
        ];
        let sizes = [
            "0.01", "0.05", "0.2", "0,05", "1", "50", "100", "2.5", "1,5", "",
        ];
        let field = [Field::Price, Field::Amount, Field::Amount, Field::Stop];
        let field = self.dice.one_of(&field);
        let text = if field == Field::Amount {
            self.dice.one_of(&sizes)
        } else {
            self.dice.one_of(&prices)
        };
        self.log.push(format!("{field:?} {text}"));
        self.fill(field, text);
    }

    fn other_key(&mut self) {
        match self.dice.below(6) {
            0 => {
                let control = Modifiers {
                    control: true,
                    ..Modifiers::NONE
                };
                let mut undo = key(NamedKey::Enter, KeyState::Pressed, control);
                if let Input::Key(undo) = &mut undo {
                    undo.key = KeyName::Character("z".into());
                    undo.unmodified = undo.key.clone();
                }
                self.quietly(undo);
            }
            1 => self.write(TextEvent::Preedit {
                text: "1".into(),
                cursor: Some((1, 1)),
            }),
            2 => self.quietly(key(NamedKey::Tab, KeyState::Pressed, Modifiers::NONE)),
            3 => self.quietly(key(NamedKey::Backspace, KeyState::Pressed, Modifiers::NONE)),
            4 => self.quietly(key(NamedKey::ArrowUp, KeyState::Pressed, Modifiers::NONE)),
            _ => self.quietly(key(NamedKey::ArrowDown, KeyState::Pressed, Modifiers::NONE)),
        }
    }

    /// The price moves, or cash and coins come and go.
    fn change_books(&mut self) {
        let (what, by) = (self.dice.below(6), self.dice.below(200) - 100);
        let cash = self.dice.one_of(&[100.0, 5_000.0, 20_000.0, 90_000.0]);
        let coins = self.dice.one_of(&[0, 500, 5_000, 90_000]);
        let knows_cash = self.dice.below(3) > 0;
        let place = self.place();
        match what {
            0..=2 => place.price += by,
            3 => place.cash = cash,
            4 => place.coins = coins,
            _ => place.knows_cash = knows_cash,
        }
        self.tell_rows();
    }

    fn change_rules(&mut self) {
        let (what, yes) = (self.dice.below(4), self.dice.below(3) > 0);
        let most = self.dice.one_of(&[None, None, Some(500), Some(5_000)]);
        match what {
            0 => set_sees(yes),
            1 => {
                self.place().is_connected = yes;
                self.tell(Place::tell_market);
            }
            2 => {
                self.place().is_locked = !yes;
                self.tell(Place::tell_account);
            }
            _ => {
                self.place().most = most;
                self.tell(Place::tell_account);
            }
        }
    }

    /// The host has news of an order, wherever the user is by now.
    fn hear(&mut self) {
        let waits = |(at, place): (usize, &Place)| {
            let made = place.made.iter().enumerate();
            let calls = made.filter(|(_, made)| made.call.is_some() && !made.is_heard);
            calls.map(|(one, _)| (at, one)).collect::<Vec<_>>()
        };
        let all: Vec<_> = self.places.iter().enumerate().flat_map(waits).collect();
        if all.is_empty() {
            return;
        }
        let (at, one) = self.dice.one_of(&all);
        let what = self.dice.below(6);
        self.hear_of(at, one, what);
    }

    fn hear_of(&mut self, at: usize, one: usize, what: i64) {
        let made = &mut self.places[at].made[one];
        let name = made.name();
        let news = match what {
            0 => News::Sent(name),
            1 if made.fate == Fate::Open && !made.is_sent => News::NotSent("late".to_owned()),
            1 | 2 => News::Answered(name),
            _ => News::Unknown(name),
        };
        self.log.push(format!("{news:?} of {made:?}"));
        made.is_heard |= matches!(news, News::Answered(_) | News::NotSent(_));
        let never_went = matches!(news, News::NotSent(_));
        if never_went {
            made.fate = Fate::NeverSent;
            made.is_listed = false;
        }
        made.is_sent = true;
        let call = made.call.unwrap();
        let is_on_show = at == self.at && !made.is_let_go;
        self.look();
        let before = self.screen.shown();
        self.screen.ticket.hear(call, news);
        self.look();
        if !is_on_show {
            assert_eq!(self.screen.shown(), before, "news of another order");
        }
        if never_went && at == self.at {
            self.tell(Place::tell_market);
        }
    }

    /// The app lists an order as unknown: one of the ticket's, or one from before a restart. Or it says
    /// that another may start beside one that it lists.
    fn list(&mut self) {
        if self.dice.below(4) == 0 {
            let size = self.dice.one_of(&[0.0007, -0.0009]);
            let order = Order {
                size: size * f64::from(u8::try_from(self.place().ids % 9 + 1).unwrap()),
                limit: Some(3_333.3),
                stop: None,
                stop_loss: None,
                target: None,
            };
            let order = Order {
                size: Step::new(Some(0.0001)).nearest(order.size),
                ..order
            };
            self.place().add(&order, None);
            self.tell(Place::tell_market);
            if self.dice.below(2) == 0 {
                let place = self.place();
                place.may_start = Some(place.made.len() - 1);
                self.tell(Place::tell_account);
            }
            return;
        }
        let place = &self.places[self.at];
        let open = place.made.iter().enumerate();
        let open = open.filter(|(_, made)| made.fate == Fate::Open && made.is_sent);
        let open: Vec<usize> = open.map(|(one, _)| one).collect();
        if open.is_empty() {
            return;
        }
        let one = self.dice.one_of(&open);
        let place = self.place();
        if place.made[one].is_listed {
            place.may_start = Some(one);
            self.tell(Place::tell_account);
        } else {
            place.made[one].is_listed = true;
            self.tell(Place::tell_market);
        }
    }

    /// The broker's rows name an order after all, or the app lists the ones no more that they name.
    fn turn_up(&mut self) {
        let fate = self
            .dice
            .one_of(&[Fate::Rests, Fate::Filled, Fate::Refused]);
        let place = self.place();
        let open = place
            .made
            .iter()
            .position(|made| made.fate == Fate::Open && made.is_sent);
        if let Some(one) = open.filter(|_| self.dice.below(3) > 0) {
            let place = self.place();
            // One at the market never rests.
            let is_market = place.made[one].limit.is_none();
            let fate = if is_market { Fate::Filled } else { fate };
            place.settle(one, fate);
            self.tell_rows();
        } else {
            for made in &mut self.place().made {
                made.is_listed &= made.fate == Fate::Open;
            }
            self.tell(Place::tell_market);
        }
    }

    fn new_order_beside(&mut self) {
        // The app may have changed something since the last View.
        self.look();
        if !self.has(NEW_ORDER) {
            return;
        }
        let is_alone = self.down.is_empty();
        self.tap(NEW_ORDER);
        if self.has(NEW_ORDER) {
            // The widgets take one press at a time.
            assert!(!is_alone, "it lets go of the order");
            return;
        }
        let place = self.place();
        let made = &mut place.made[place.may_start.unwrap()];
        if made.is_in_the_way() {
            made.is_let_go = true;
            self.started += 1;
        }
    }

    /// Everything is settled or let go, and then a right order goes in every place.
    fn settle_all(&mut self) {
        self.write(TextEvent::FocusLost);
        self.down.clear();
        set_sees(true);
        for at in 0..self.places.len() {
            self.log.push(format!("settle {at}"));
            let place = &mut self.places[at];
            place.is_locked = false;
            place.is_connected = true;
            place.most = None;
            place.knows_cash = true;
            self.switch(at);
            for one in 0..self.places[at].made.len() {
                let made = &self.places[at].made[one];
                if made.is_in_the_way() {
                    self.finish(one);
                } else if !made.is_heard {
                    // Its row came before the answer.
                    self.hear_of(at, one, 2);
                }
            }
            let place = self.place();
            // Enough beside what rests and what nobody knows.
            place.cash += 1_000_000.0 - place.cash_left();
            self.switch(at);
            self.check();
            assert_eq!(self.screen.ticket.now().gate.press, Press::Open);
            self.send_a_right_one();
        }
    }

    /// The order `one` of this place is in the way no more.
    fn finish(&mut self, one: usize) {
        let at = self.at;
        let how = self.dice.below(3);
        if !self.places[at].made[one].is_sent {
            self.hear_of(at, one, 0);
        }
        if how == 0 {
            // Nobody ever says what became of it.
            self.place().made[one].is_listed = true;
            self.place().may_start = Some(one);
            self.switch(at);
            assert!(self.has(NEW_ORDER));
            self.new_order_beside();
            return;
        }
        if !self.places[at].made[one].is_heard {
            self.hear_of(at, one, how);
        }
        if self.places[at].made[one].fate == Fate::Open {
            self.place().settle(one, Fate::Filled);
            self.switch(at);
        }
    }

    fn send_a_right_one(&mut self) {
        for key in [SIDE.child(0), KIND.child(1), UNIT.child(0), EXIT.child(0)] {
            self.tap(key);
        }
        let price = exact(self.place().price - 500, 1).to_string();
        self.fill(Field::Price, &price);
        self.fill(Field::Amount, "0.0300");
        let with = self.dice.one_of(&[With::Mouse, With::Finger(1)]);
        // The first one may only write the price out.
        let before = self.sent;
        for _ in 0..2 {
            if self.sent == before {
                self.press(with, TouchPhase::Started, false);
                self.press(with, TouchPhase::Ended, false);
            }
        }
        let now = self.screen.ticket.now();
        assert_eq!(self.sent, before + 1, "{:?} {now:?}", self.face);
    }
}

#[test]
fn whatever_happens_only_the_right_orders_go() {
    let (mut sent, mut started) = (0, 0);
    for seed in 0..RUNS {
        let mut world = World::new(seed);
        for clock_goes_back in [600_000_000_000, 0] {
            for _ in 0..STEPS {
                world.step();
            }
            world.clock -= clock_goes_back;
            world.settle_all();
        }
        sent += world.sent - 8;
        started += world.started;
    }
    println!("{sent} went, {started} beside others");
    assert!(sent > 0 && started > 0);
}

const RUNS: u64 = 16;
const STEPS: usize = 120;
