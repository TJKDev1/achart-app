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
use super::world::{Fate, Made, Place, asked, connects, cost, host, set_connects, set_sees, steps};
use crate::account::Press;
use crate::order::{Host, News, Order};
use crate::ticket::{EXIT, KIND, NEW_ORDER, SEND, SIDE, UNIT, key_of};
use crate::{Field, Kind, Side, Step, Unit};

/// What the user reads on the ticket, as far as it says what a press sends.
#[derive(Clone, Debug)]
struct Face {
    /// The account and the market that are on show.
    at: usize,
    /// What stands on the button, unless it is grey.
    words: Option<String>,
    /// The size in coins, since a live button doesn't name it: what stands in the field, or what the
    /// numbers count with if that is in another unit.
    size: Option<f64>,
    kind: Kind,
    price: String,
    stop: Option<String>,
    /// The last price that the numbers count with.
    last: f64,
    /// Whether a number still stands as it was typed, with a comma or a `k` that can mean two things.
    is_rough: bool,
    /// Whether an input method still composes the number.
    is_composing: bool,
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
    seed: u64,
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
    /// Whether the ticket was drawn since the app or the broker said something.
    is_drawn: bool,
    is_composing: bool,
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
            println!("seed {}: {:#?}", self.seed, self.places[self.at]);
        }
    }
}

/// Whether a press that saw `face` went down on the button while that was grey.
fn is_early(face: Option<&Face>) -> bool {
    face.is_some_and(|face| face.words.is_none())
}

/// Whether the part `key` is there and takes a press.
fn is_live(screen: &Screen, key: Key) -> bool {
    let mut nodes: Vec<_> = screen.ticket.seen.parts.root.iter().collect();
    while let Some(node) = nodes.pop() {
        if node.id == key.0 {
            return !node.states.disabled;
        }
        nodes.extend(&node.children);
    }
    false
}

/// The number that stands in `field`, as it is drawn, or `None` if there is no such field.
fn drawn_in(screen: &Screen, field: Field) -> Option<String> {
    let drawn = screen.drawn_on(key_of(field))?;
    Some(drawn.into_iter().next().unwrap_or_default())
}

/// The number that `text` is, if the app wrote it.
fn number_of(text: &str) -> Option<f64> {
    text.replace(',', "").parse().ok()
}

impl World {
    fn new(seed: u64) -> Self {
        let places = Place::all();
        let mut screen = Screen::on_paper();
        screen.ticket.host = Host {
            ask: host,
            can_order: connects,
        };
        set_sees(true);
        set_connects(true);
        drop(asked());
        let start = time("9/13:03").0;
        let mut world = Self {
            seed,
            dice: Dice(seed),
            is_drawn: true,
            is_composing: false,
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
        let words = screen.drawn_on(SEND).map(|words| words.join(" "));
        let size = drawn_in(screen, Field::Amount).filter(|_| ticket.draft.unit == Unit::Coins);
        Face {
            at,
            words: words.filter(|_| is_live(screen, SEND)),
            size: size.map_or_else(
                || form.and_then(|form| form.sums.size),
                |size| number_of(&size),
            ),
            kind: ticket.draft.kind,
            price: drawn_in(screen, Field::Price).unwrap_or_default(),
            stop: drawn_in(screen, Field::Stop),
            last: form.and_then(|form| form.last).unwrap_or(f64::NAN),
            is_rough: Field::ALL.into_iter().any(|field| {
                let text = drawn_in(screen, field).unwrap_or_default();
                text.ends_with('k') || (text.contains(',') && !text.contains('.'))
            }),
            is_composing: false,
        }
    }

    fn place(&mut self) -> &mut Place {
        &mut self.places[self.at]
    }

    fn look(&mut self) {
        self.is_drawn = true;
        self.screen.look();
        self.face = Face {
            is_composing: self.is_composing,
            ..Self::read(&self.screen, self.at)
        };
    }

    /// Hands over `event`, and draws the ticket. It has to ask for that if it looks another way then.
    fn hand_over(&mut self, event: &Event) {
        let drawn = self.screen.viewed.commands.clone();
        let is_current = std::mem::take(&mut self.is_drawn);
        let handled = self.screen.blindly(event);
        self.look();
        let is_told = handled.redraw || !is_current || self.screen.viewed.commands == drawn;
        assert!(is_told, "{event:?}: {:?}", self.screen.shown());
    }

    /// Hands over an input that must not send an order.
    fn quietly(&mut self, event: Input) {
        self.is_composing = false;
        self.hand_over(&Event::Input(event));
        nothing_went();
    }

    fn write(&mut self, event: TextEvent) {
        let is_preedit = matches!(event, TextEvent::Preedit { .. });
        let fields = |screen: &Screen| Field::ALL.map(|field| drawn_in(screen, field));
        let before = fields(&self.screen);
        self.hand_over(&Event::Text(event));
        // Without the keyboard in a field there is nothing to compose.
        self.is_composing = is_preedit && fields(&self.screen) != before;
        self.face.is_composing = self.is_composing;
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

    /// The user is at another place now. Its form is a new one, so nothing is composed there. Returns
    /// where they were.
    fn go_to(&mut self, at: usize) -> usize {
        self.is_composing &= at == self.at;
        std::mem::replace(&mut self.at, at)
    }

    /// The user goes to a place, whose names and rows come at once, either of them first.
    fn switch(&mut self, at: usize) {
        let before = self.go_to(at);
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
        self.starts_empty(before);
    }

    /// After a switch from `before` the form has nothing of what the user typed there. What it can have
    /// is an order that went from here and that didn't end well, or whose end the rows don't say yet.
    fn starts_empty(&self, before: usize) {
        let place = &self.places[self.at];
        let mut own = place.made.iter().filter(|made| made.call.is_some());
        let comes_back = own.any(|made| {
            let has_rows = made.is_heard && self.rows_of.is_none();
            let is_done = has_rows && matches!(made.fate, Fate::Rests | Fate::Filled);
            !made.is_let_go && !is_done
        });
        if before != self.at && !comes_back {
            let size = drawn_in(&self.screen, Field::Amount);
            assert_eq!(size.as_deref(), Some("0"), "typed for another place");
        }
    }

    /// The user goes to a place, and one of the ticket's inputs has nothing from there yet. So the
    /// engine doesn't start the ticket over, and it keeps the rows it has.
    fn switch_slowly(&mut self, at: usize) {
        let before = self.rows_of.unwrap_or(self.at);
        let was_at = self.go_to(at);
        self.rows_of = Some(before);
        let since = self.next_step();
        self.places[at].tell_names(&mut self.screen, since);
        self.look();
        self.starts_empty(was_at);
    }

    /// The broker's rows come. After a slow switch they may be more of those from before it.
    fn tell_rows(&mut self) {
        let now = self.next_step();
        let is_there = self.rows_of.is_none() || self.dice.below(3) == 0;
        let of = self.rows_of.take_if(|_| is_there);
        let starting_over = of.is_some() || (is_there && self.dice.below(3) == 0);
        let place = &self.places[self.rows_of.unwrap_or(self.at)];
        place.tell_books(&mut self.screen, now, starting_over);
        self.is_drawn = false;
        if self.dice.below(4) > 0 {
            self.look();
        }
        nothing_went();
    }

    /// One of them says what it knows now, and the host may draw the ticket after it.
    fn tell(&mut self, tell: fn(&Place, &mut Screen)) {
        tell(&self.places[self.at], &mut self.screen);
        self.is_drawn = false;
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
        // One that the system takes back does nothing, nor one that ends what is composed.
        let held = held.filter(|_| phase == TouchPhase::Ended);
        let held = held.map(|face| Face {
            is_composing: face.is_composing || self.is_composing,
            ..face
        });
        self.is_composing = false;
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
        self.hand_over(&Event::Input(event));
        self.went(held.filter(|_| !is_down));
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
        assert!(!face.is_composing, "the user hasn't seen what is left");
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
        let is_market = face.kind == Kind::Market;
        let expected = number_of(&face.price).filter(|_| !is_market);
        assert_eq!(order.limit.or(order.stop), expected, "{face:?}");
        assert_eq!(order.stop.is_some(), face.kind == Kind::Stop);
        assert_eq!(order.stop_loss, face.stop.as_deref().and_then(number_of));
    }

    /// The account takes it now, at the price that the press saw.
    fn is_allowed(&self, face: &Face, order: &Order) {
        let place = &self.places[self.at];
        assert_eq!(self.rows_of, None, "on the rows of another place");
        assert!(connects(), "without a broker");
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
        assert!(costs <= left + 1e-6, "{costs} of {left}");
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
            let slack = place.cash_slack();
            assert!(
                (free - left).abs() < slack,
                "{free} is free, not {left}, by more than {slack}"
            );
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
            return self.dice.below(33);
        }
        if self.rows_of.is_some() {
            return self.dice.one_of(&[0, 3, 6, 14, 14, 17, 18, 20]);
        }
        match now.gate.press {
            // Presses that began before the button was open.
            Press::Open if self.down.iter().any(|(_, face)| is_early(face.as_ref())) => {
                self.dice.one_of(&[0, 0, 3, 3])
            }
            Press::Sending => self.dice.one_of(&[0, 0, 16, 18, 18, 18, 20, 21]),
            Press::NewOrder => self.dice.one_of(&[18, 20, 21, 22]),
            Press::Open if is_held => self.dice.one_of(&[3, 3, 3, 14, 16, 17, 18, 20, 30, 30, 31]),
            Press::Open if now.sums.stops_at().is_none() => self.dice.one_of(&[0, 0, 6, 14]),
            Press::Open => 24,
            Press::Shut | Press::Gone => self.dice.one_of(&[16, 18, 18, 20, 21, 21]),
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
            29 => self.leave(),
            30 => self.get_poor(),
            31 => self.compose(),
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
        let kind = self.dice.one_of(&[0, 1, 1, 2]);
        self.tap(SIDE.child(side));
        self.tap(KIND.child(kind));
        let price = |steps| exact(steps, 1).to_string();
        let last = self.place().price;
        if kind > 0 {
            // A limit waits for a better price, and a stop for a worse one.
            let by = if (side == 0) == (kind == 1) {
                -500
            } else {
                500
            };
            self.fill(Field::Price, &price(last + by));
        }
        let exit = self.dice.one_of(&[0, 1]);
        self.tap(EXIT.child(exit));
        if side == 0 && exit == 1 {
            self.fill(Field::Stop, &price(last - 1_000));
        }
        let unit = self.dice.one_of(&[0, 0, 2]);
        self.tap(UNIT.child(unit));
        let coins = self.dice.one_of(&["0.03", "0.03", "0,03"]);
        self.fill(Field::Amount, if unit == 0 { coins } else { "100" });
        match self.dice.below(8) {
            0 | 1 => {}
            2 => {
                self.compose();
                self.press_down();
            }
            _ => self.press_down(),
        }
    }

    /// An input method puts a digit at the caret that isn't certain yet.
    fn compose(&mut self) {
        self.write(TextEvent::Preedit {
            text: "1".into(),
            cursor: Some((1, 1)),
        });
    }

    /// The pointer leaves the panel, after which nobody says how a press of the mouse ends.
    fn leave(&mut self) {
        self.quietly(pointer(PointerAction::Left, Point::new(0.0, 0.0)));
        self.down
            .retain(|(with, _)| matches!(with, With::Finger(_)));
    }

    /// The account can't pay for what it could a moment ago, or has sold it.
    fn get_poor(&mut self) {
        let what = self.dice.below(3);
        let place = self.place();
        match what {
            0 => place.cash = 100.0,
            1 => place.coins = 0,
            _ => {
                place.most = Some(100);
                return self.tell(Place::tell_account);
            }
        }
        self.tell_rows();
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
        // The mouse can come back with a button that went down before it left.
        let with = if all.is_empty() {
            With::Mouse
        } else {
            self.dice.one_of(&all)
        };
        let is_elsewhere = self.dice.below(6) == 0;
        let is_taken_back = matches!(with, With::Finger(_)) && self.dice.below(6) == 0;
        let phase = if is_taken_back {
            TouchPhase::Cancelled
        } else {
            TouchPhase::Ended
        };
        self.press(with, phase, is_elsewhere);
    }

    fn enter(&mut self) {
        let is_new_order = self.screen.ticket.ui.focus() == Some(NEW_ORDER);
        if is_new_order {
            return;
        }
        let enter = key(NamedKey::Enter, KeyState::Pressed, Modifiers::NONE);
        let face = self.face.clone();
        self.is_composing = false;
        self.hand_over(&Event::Input(enter));
        self.went(Some(face));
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
            1 => self.compose(),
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
        let (what, yes) = (self.dice.below(5), self.dice.below(3) > 0);
        let most = self.dice.one_of(&[None, None, Some(500), Some(5_000)]);
        match what {
            0 => set_sees(yes),
            1 => {
                set_connects(yes);
                // The host asks for a View, and an input can come before that.
                self.is_drawn = false;
                if self.dice.below(2) == 0 {
                    self.look();
                }
            }
            2 => {
                self.place().is_connected = yes;
                self.tell(Place::tell_market);
            }
            3 => {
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
            1 | 3 if made.fate == Fate::Open && !made.is_sent => News::NotSent("late".to_owned()),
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
        // Of the ticket's own order the app may say that before it lists it.
        let is_early = self.dice.below(4) == 0;
        let place = self.place();
        let is_early = is_early && place.made[one].call.is_some();
        if place.made[one].is_listed || is_early {
            place.may_start = Some(one);
            let is_in_the_way = place.made[one].is_in_the_way() && !place.is_locked;
            self.tell(Place::tell_account);
            if is_in_the_way && self.rows_of.is_none() {
                self.look();
                assert!(self.has(NEW_ORDER), "the user has to get on");
            }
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
            // One at the market never rests, nor does a stop here.
            let never_rests = place.made[one].limit.is_none();
            let fate = if never_rests { Fate::Filled } else { fate };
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
        if self.dice.below(2) == 0 {
            // What there is to buy with and to sell counts that order.
            for side in [1, 0] {
                self.tap(SIDE.child(side));
                self.check();
            }
        }
    }

    /// The user takes the hands off everything, as they do.
    fn take_hands_off(&mut self) {
        while let Some(&(with, _)) = self.down.last() {
            if with == With::Mouse && self.dice.below(2) == 0 {
                self.leave();
            } else {
                self.press(with, TouchPhase::Ended, true);
            }
            if with == With::OtherButton {
                // The hold on the pointer is gone with the first button.
                self.leave();
            }
        }
    }

    /// Everything is settled or let go, and then a right order goes in every place.
    fn settle_all(&mut self) {
        self.take_hands_off();
        set_sees(true);
        set_connects(true);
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

/// How many orders went in the world of `seed`, and how many times "New order" was pressed.
fn live_through(seed: u64) -> (usize, usize) {
    let mut world = World::new(seed);
    for clock_goes_back in [600_000_000_000, 0] {
        for _ in 0..STEPS {
            world.step();
        }
        world.clock -= clock_goes_back;
        world.settle_all();
    }
    (world.sent - 8, world.started)
}

/// Lives through the worlds of the seeds from `first` up to `end`.
fn live_through_all((first, end): (u64, u64)) {
    let counts = std::thread::scope(|scope| {
        let running: Vec<_> = (first..first + WORKERS)
            .map(|first| {
                let step = usize::try_from(WORKERS).unwrap();
                let seeds = (first..end).step_by(step);
                scope.spawn(move || seeds.map(live_through).collect::<Vec<_>>())
            })
            .collect();
        let done = running.into_iter().map(|worker| worker.join().unwrap());
        done.flatten().collect::<Vec<_>>()
    });
    let sent: usize = counts.iter().map(|(sent, _)| sent).sum();
    let started: usize = counts.iter().map(|(_, started)| started).sum();
    println!("{sent} went, {started} beside others");
    assert!(sent > 0 && started > 0);
}

#[test]
fn whatever_happens_only_the_right_orders_go() {
    live_through_all((0, SEEDS));
}

/// Run it by hand before a push that changes when an order goes.
#[test]
#[ignore = "it takes minutes"]
fn whatever_happens_in_many_more_worlds_only_the_right_orders_go() {
    live_through_all((SEEDS, 1_000));
}

/// How many worlds the usual run has.
const SEEDS: u64 = 64;
const WORKERS: u64 = 8;
const STEPS: usize = 120;
