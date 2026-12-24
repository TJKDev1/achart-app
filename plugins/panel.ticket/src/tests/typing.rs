//! Typing, the arrow keys, the choices and the pointer.

use achart_sdk::draw::input::{Button, KeyState, Modifiers, NamedKey, PointerAction, TextEvent};
use achart_sdk::draw::{Point, Rect};
use achart_sdk::panel::{Cursor, Event};

use super::made::{LIVE, data};
use super::screen::{PAPER, REAL, Screen, key, pointer};
use super::{TERMS, paper};
use crate::ticket::{EXIT, HAS_STOP, HAS_TARGET, KIND, SEND, SIDE, UNIT, key_of};
use crate::{Field, Kind, Side, Unit};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};

/// The paper account with fourteen bars, each of a range of 520.
fn with_bars() -> super::made::Account {
    let mut account = paper();
    let bars = (0..14).map(|hour| format!("9/{hour:02}:00 96631.9 1 96900 96380"));
    let bars: Vec<String> = bars.collect();
    let bars: Vec<&str> = bars.iter().map(String::as_str).collect();
    account.bars = data("time close volume high low", &bars);
    account
}

#[test]
fn a_type_starts_near_the_market_and_keeps_what_was_typed() {
    let mut screen = Screen::of(&with_bars(), &LIVE, &PAPER);
    let price = |screen: &Screen| screen.text(Field::Price).to_owned();
    assert_eq!(price(&screen), "", "a draft starts empty");
    screen.press(KIND.child(0));
    screen.press(KIND.child(1));
    assert_eq!(price(&screen), "96,370.0", "a buy rests below");
    screen.press(KIND.child(2));
    assert_eq!(price(&screen), "96,370.0", "it has a price already");
    screen.press(KIND.child(0));
    assert_eq!(price(&screen), "96,370.0");
    assert!(screen.shows("96,631.9") && !screen.shows("96,370.0"));
    // The price from before the market is an old one.
    screen.press(KIND.child(2));
    assert_eq!(price(&screen), "96,890.0", "and a stop starts above");
    screen.fill(Field::Price, "97000");
    screen.press(KIND.child(1));
    assert_eq!(price(&screen), "97,000.0");
    // An empty one is filled again.
    screen.fill(Field::Price, "");
    screen.press(KIND.child(2));
    assert_eq!(price(&screen), "96,890.0");
    screen.press(SIDE.child(1));
    assert_eq!(price(&screen), "96,890.0", "a side changes no price");
    // Without a price to start from there is none.
    let mut screen = Screen::on_paper();
    screen.press(KIND.child(1));
    assert_eq!(price(&screen), "");
}

#[test]
fn an_exit_starts_a_range_from_the_entry() {
    let mut screen = Screen::of(&with_bars(), &LIVE, &PAPER);
    screen.choose(Side::Buy, Kind::Limit);
    screen.fill(Field::Price, "95400");
    screen.press(EXIT.child(1));
    assert_eq!(screen.text(Field::Stop), "94,880.0");
    let exits = |screen: &Screen| {
        let exits = screen.ticket.draft.exits;
        (exits.stop, exits.target)
    };
    assert_eq!(exits(&screen), (true, false));
    screen.press(EXIT.child(2));
    assert_eq!(screen.text(Field::Target), "96,440.0", "twice as far");
    assert_eq!(exits(&screen), (false, true));
    // One that can still be stays, and one that can't starts anew.
    screen.fill(Field::Target, "96000");
    screen.press(EXIT.child(0));
    assert_eq!(exits(&screen), (false, false));
    screen.press(EXIT.child(2));
    assert_eq!(screen.text(Field::Target), "96,000.0");
    screen.fill(Field::Price, "96000");
    screen.press(EXIT.child(1));
    assert_eq!(screen.text(Field::Stop), "94,880.0");
    screen.press(EXIT.child(2));
    assert_eq!(screen.text(Field::Target), "97,040.0", "not at the entry");
    screen.fill(Field::Price, "94880");
    screen.press(EXIT.child(1));
    assert_eq!(screen.text(Field::Stop), "94,360.0", "not at the entry");
    // Without bars the field is empty, not old.
    let mut screen = Screen::with_buy();
    screen.press(EXIT.child(1));
    screen.fill(Field::Stop, "96000");
    screen.press(EXIT.child(0));
    screen.press(EXIT.child(1));
    assert_eq!(screen.text(Field::Stop), "");
}

#[test]
fn two_exits_are_chosen_each_by_itself() {
    let mut two = with_bars();
    two.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let mut screen = Screen::of(&two, &LIVE, &PAPER);
    screen.choose(Side::Buy, Kind::Limit);
    screen.fill(Field::Price, "95400");
    screen.press(HAS_STOP);
    screen.press(HAS_TARGET);
    let exits = [Field::Stop, Field::Target].map(|field| screen.text(field).to_owned());
    assert_eq!(exits, ["94,880.0", "96,440.0"]);
    screen.press(HAS_STOP);
    let exits = screen.ticket.draft.exits;
    assert!(!exits.stop && exits.target);
    // A broker that says no count takes one, and one without exits offers none.
    let mut one = with_bars();
    one.terms = data(
        "time taker_fee size_step price_step",
        &["1 0.004 0.0001 0.1"],
    );
    let screen = Screen::of(&one, &LIVE, &PAPER);
    screen.place(EXIT.child(1));
    let mut none = with_bars();
    none.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 0"]);
    let mut screen = Screen::of(&none, &LIVE, &PAPER);
    assert!(!screen.shows("Exit"));
    // One that is chosen already stays in sight.
    screen.ticket.draft.exits.stop = true;
    screen.look();
    assert!(screen.shows("Exit"));
    screen.press(SIDE.child(1));
    assert!(!screen.shows("Exit"));
}

#[test]
fn another_unit_says_the_same_size() {
    let mut screen = Screen::with_buy();
    let size = |screen: &Screen| screen.text(Field::Amount).to_owned();
    screen.press(UNIT.child(1));
    assert_eq!(size(&screen), "4,770.00");
    screen.press(UNIT.child(2));
    assert_eq!(size(&screen), "15.18", "rounded down");
    screen.press(UNIT.child(2));
    assert_eq!(size(&screen), "15.18");
    screen.press(UNIT.child(0));
    assert_eq!(screen.ticket.draft.unit, Unit::Coins);
    assert_eq!(size(&screen), "0.04998667");
    // One nobody can tell in the new unit goes.
    screen.fill(Field::Price, "");
    screen.press(UNIT.child(1));
    assert_eq!(size(&screen), "");
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0");
    screen.press(UNIT.child(1));
    assert_eq!(size(&screen), "");
}

#[test]
fn the_arrows_move_a_number() {
    let mut screen = Screen::with_buy();
    let mut moved = |field: Field, from: &str, name: NamedKey, modifiers: Modifiers| {
        screen.fill(field, from);
        let handled = screen.key_with(name, KeyState::Pressed, modifiers);
        assert!(handled.used && handled.redraw);
        screen.text(field).to_owned()
    };
    let (up, down) = (NamedKey::ArrowUp, NamedKey::ArrowDown);
    let price = |screen: &mut dyn FnMut(Field, &str, NamedKey, Modifiers) -> String,
                 from,
                 name,
                 with| { screen(Field::Price, from, name, with) };
    assert_eq!(price(&mut moved, "95400", up, Modifiers::NONE), "95,410.0");
    assert_eq!(
        price(&mut moved, "95400", down, Modifiers::NONE),
        "95,390.0"
    );
    assert_eq!(price(&mut moved, "95400", up, SHIFT), "95,500.0");
    assert_eq!(
        price(&mut moved, "0.1", down, SHIFT),
        "0.1",
        "never nothing"
    );
    assert_eq!(price(&mut moved, "x", up, Modifiers::NONE), "x");
    // An empty one starts at the last price.
    assert_eq!(price(&mut moved, "", up, Modifiers::NONE), "96,641.9");
    let _price = moved(Field::Price, "95400", up, Modifiers::NONE);
    assert_eq!(moved(Field::Amount, "0.05", up, Modifiers::NONE), "0.0600");
    assert_eq!(moved(Field::Amount, "0.25", down, SHIFT), "0.1500");
    assert_eq!(
        moved(Field::Amount, "0.0005", down, Modifiers::NONE),
        "0.0000"
    );
    assert_eq!(moved(Field::Amount, "", up, Modifiers::NONE), "0.0100");

    screen.press(UNIT.child(1));
    let mut moved = |from: &str, name, modifiers| {
        screen.fill(Field::Amount, from);
        screen.key_with(name, KeyState::Repeated, modifiers);
        screen.text(Field::Amount).to_owned()
    };
    assert_eq!(moved("100", up, Modifiers::NONE), "200.00");
    assert_eq!(moved("1500", down, SHIFT), "500.00");
    screen.press(UNIT.child(2));
    let mut moved = |from: &str, name, modifiers| {
        screen.fill(Field::Amount, from);
        screen.key_with(name, KeyState::Pressed, modifiers);
        screen.text(Field::Amount).to_owned()
    };
    assert_eq!(moved("50", up, Modifiers::NONE), "51");
    assert_eq!(moved("95", up, SHIFT), "100");
}

#[test]
fn an_arrow_with_nothing_to_move_moves_nothing() {
    let mut screen = Screen::with_buy();
    let size = |screen: &Screen| screen.text(Field::Amount).to_owned();
    screen.key_with(NamedKey::ArrowUp, KeyState::Released, Modifiers::NONE);
    assert_eq!(size(&screen), "0.05");
    let others = [
        Modifiers {
            control: true,
            ..Modifiers::NONE
        },
        Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
        Modifiers {
            meta: true,
            ..Modifiers::NONE
        },
    ];
    for with in others {
        screen.key_with(NamedKey::ArrowUp, KeyState::Pressed, with);
        assert_eq!(size(&screen), "0.05", "{with:?}");
    }
    // While an input method writes, the arrows are its own.
    let writes = TextEvent::Preedit {
        text: "x".into(),
        cursor: None,
    };
    screen.blindly(&Event::Text(writes));
    screen.key(NamedKey::ArrowUp);
    assert_eq!(size(&screen), "0.05");
    // Nor does a closed form move, or the price of the market.
    let mut screen = Screen::with_buy();
    let locked = ["account|paper", "paper", "locked"];
    screen.tell_account(&locked);
    screen.key(NamedKey::ArrowUp);
    assert_eq!(size(&screen), "0.05");
    let mut screen = Screen::with_buy();
    screen.press(KIND.child(0));
    screen.press(key_of(Field::Price));
    screen.key(NamedKey::ArrowUp);
    assert_eq!(screen.text(Field::Price), "95,400.0");
}

#[test]
fn a_field_that_is_left_writes_its_number_out() {
    let leave: [fn(&mut Screen); 4] = [
        |screen| screen.press(key_of(Field::Price)),
        |screen| {
            screen.key(NamedKey::Tab);
        },
        |screen| {
            screen.pointer(
                PointerAction::Pressed(Button::Primary),
                Point::new(4.0, 300.0),
            );
        },
        |screen| {
            screen.blindly(&Event::Text(TextEvent::FocusLost));
        },
    ];
    for (index, leave) in leave.into_iter().enumerate() {
        let mut screen = Screen::with_buy();
        assert_eq!(screen.text(Field::Amount), "0.05");
        leave(&mut screen);
        assert_eq!(screen.text(Field::Amount), "0.0500", "{index}");
    }
    // What is no number stays, for the user to put it right.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05,1");
    screen.key(NamedKey::Tab);
    assert_eq!(screen.text(Field::Amount), "0,05,1");
    // An exit that isn't on, or a price at the market, isn't the user's to write.
    screen.ticket.draft.texts.stop = "94700,5".into();
    screen.key(NamedKey::Enter);
    assert_eq!(screen.text(Field::Stop), "94700,5");
}

#[test]
fn the_caret_stands_at_the_end_of_what_the_ticket_wrote() {
    let mut screen = Screen::with_buy();
    screen.fill(Field::Amount, "0,05");
    screen.key(NamedKey::Enter);
    assert_eq!(screen.text(Field::Amount), "0.0500");
    screen.write("1");
    assert_eq!(screen.text(Field::Amount), "0.05001");
    // A press on the button takes the user to the first field.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "9,54,0");
    screen.key(NamedKey::Home);
    screen.press(SEND);
    assert_eq!(screen.ticket.ui.focus(), Some(key_of(Field::Price)));
    screen.key(NamedKey::Backspace);
    assert_eq!(screen.text(Field::Price), "9,54,");
}

#[test]
fn a_click_lands_on_the_letter_under_it() {
    let mut screen = Screen::with_buy();
    let place = screen.place(key_of(Field::Price));
    let y = place.y + place.height / 2.0;
    let click = |screen: &mut Screen, x: f32| {
        let point = Point::new(x, y);
        screen.pointer(PointerAction::Pressed(Button::Primary), point);
        screen.pointer(PointerAction::Released(Button::Primary), point);
    };
    let text = screen.find("95,400.0");
    let letter = (place.x + place.width - 6.0 - text.at.x) / 8.0;
    // After the comma.
    click(&mut screen, text.at.x + 3.1 * letter);
    screen.write("1");
    assert_eq!(screen.text(Field::Price), "95,1400.0");
    // Left of the text is its start, and right of it its end.
    let mut screen = Screen::with_buy();
    click(&mut screen, place.x + 2.0);
    screen.write("1");
    assert_eq!(screen.text(Field::Price), "195,400.0");
    let mut screen = Screen::with_buy();
    click(&mut screen, place.x + place.width - 1.0);
    screen.write("1");
    assert_eq!(screen.text(Field::Price), "95,400.01");
    // An empty field takes the keyboard wherever the click is.
    let mut screen = Screen::with_buy();
    screen.fill(Field::Price, "");
    screen.press(key_of(Field::Amount));
    click(&mut screen, place.x + 2.0);
    screen.write("9");
    assert_eq!(screen.text(Field::Price), "9");
}

#[test]
fn a_drag_selects_wherever_the_pointer_goes() {
    let mut screen = Screen::with_buy();
    let place = screen.place(key_of(Field::Price));
    let right = Point::new(place.x + place.width - 2.0, place.y + 5.0);
    screen.pointer(PointerAction::Pressed(Button::Primary), right);
    // Over another field and out of the panel.
    for point in [Point::new(100.0, 180.0), Point::new(-30.0, 300.0)] {
        screen.pointer(PointerAction::Moved, point);
    }
    let end = Point::new(-30.0, 300.0);
    screen.pointer(PointerAction::Released(Button::Primary), end);
    assert_eq!(screen.ticket.held, None);
    screen.write("9");
    assert_eq!(screen.text(Field::Price), "9");
    assert_eq!(screen.text(Field::Amount), "0.0500");
}

#[test]
fn the_pointer_says_what_a_press_does() {
    let mut screen = Screen::with_buy();
    let mut over = |key| {
        let point = screen.middle(key);
        let handled = screen.pointer(PointerAction::Moved, point);
        (handled.cursor, screen.ticket.lit())
    };
    let price = key_of(Field::Price);
    assert_eq!(over(price), (Cursor::Text, Some(price)));
    assert_eq!(over(SEND), (Cursor::Hand, Some(SEND)));
    let sell = SIDE.child(1);
    assert_eq!(over(sell), (Cursor::Hand, Some(sell)));
    let nothing = Point::new(4.0, 300.0);
    let handled = screen.pointer(PointerAction::Moved, nothing);
    assert_eq!((handled.cursor, screen.ticket.lit()), (Cursor::Arrow, None));
    assert!(handled.redraw, "the light goes out");
    let handled = screen.pointer(PointerAction::Moved, Point::new(5.0, 300.0));
    assert!(!handled.redraw && !handled.used, "{handled:?}");
    let point = screen.middle(SEND);
    screen.pointer(PointerAction::Moved, point);
    assert!(screen.pointer(PointerAction::Left, point).redraw);
    assert_eq!(screen.ticket.pointer, None);
}

#[test]
fn a_press_is_held_until_it_ends() {
    let mut screen = Screen::with_buy();
    let point = screen.middle(SEND);
    let down = pointer(PointerAction::Pressed(Button::Primary), point);
    assert!(screen.input(down).redraw);
    assert_eq!(screen.ticket.held, Some(SEND));
    // Another button's release isn't its end.
    screen.pointer(PointerAction::Released(Button::Secondary), point);
    assert_eq!(screen.ticket.held, Some(SEND));
    screen.pointer(PointerAction::Released(Button::Primary), point);
    assert_eq!(screen.ticket.held, None);
    let mut screen = Screen::with_buy();
    screen.pointer(PointerAction::Pressed(Button::Secondary), point);
    assert_eq!(screen.ticket.held, None);
}

#[test]
fn the_ring_shows_for_the_keyboard_and_not_for_the_pointer() {
    let mut screen = Screen::with_buy();
    let released = key(NamedKey::Tab, KeyState::Released, Modifiers::NONE);
    screen.press(SIDE.child(0));
    screen.input(released);
    assert!(!screen.ticket.keyboard);
    screen.key(NamedKey::Tab);
    assert!(screen.ticket.keyboard);
    screen.pointer(PointerAction::Moved, Point::new(4.0, 300.0));
    assert!(screen.ticket.keyboard, "a move isn't a press");
    screen.touch(KIND.child(1));
    assert!(!screen.ticket.keyboard);
}

#[test]
fn a_closed_form_takes_nothing() {
    let mut screen = Screen::of(&paper(), &LIVE, &REAL);
    screen.choose(Side::Buy, Kind::Limit);
    let locked = ["account|kraken", "live", "broker|Kraken", "locked"];
    screen.tell_account(&locked);
    screen.look();
    let before = screen.ticket.draft.clone();
    for key in [SIDE.child(1), KIND.child(2), UNIT.child(2), EXIT.child(1)] {
        let point = screen.middle(key);
        assert_eq!(
            screen.pointer(PointerAction::Moved, point).cursor,
            Cursor::Arrow
        );
        screen.press(key);
    }
    screen.fill(Field::Amount, "0.05");
    assert_eq!(screen.ticket.draft, before);
    // And with two exits.
    let mut two = paper();
    two.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]);
    let mut screen = Screen::of(&two, &LIVE, &locked);
    screen.press(HAS_STOP);
    screen.press(HAS_TARGET);
    assert!(!screen.ticket.draft.exits.stop && !screen.ticket.draft.exits.target);
}

#[test]
fn the_input_method_sees_where_the_text_is() {
    let mut screen = Screen::with_buy();
    let area = screen.viewed.text_area.unwrap();
    let place = screen.place(key_of(Field::Amount));
    let inside = |rect: Rect| rect.x >= place.x && rect.y >= place.y;
    assert!(inside(area.field) && inside(area.caret));
    let text = screen.find("0.05");
    assert!((area.caret.x - text.at.x) > 20.0, "{area:?} {text:?}");
    screen.press(SEND);
    assert_eq!(screen.viewed.text_area, None);
    // A key that isn't the panel's stays the shell's.
    let escape = key(NamedKey::Escape, KeyState::Pressed, SHIFT);
    assert!(!screen.input(escape).used);
}

#[test]
fn a_drag_goes_on_below_the_field() {
    let mut screen = Screen::with_buy();
    let place = screen.place(key_of(Field::Price));
    let left = Point::new(place.x + 2.0, place.y + 5.0);
    let below = Point::new(place.x + place.width - 2.0, place.y + 200.0);
    screen.pointer(PointerAction::Pressed(Button::Primary), left);
    screen.pointer(PointerAction::Moved, below);
    screen.pointer(PointerAction::Released(Button::Primary), below);
    screen.write("9");
    assert_eq!(screen.text(Field::Price), "9");
}

#[test]
fn a_long_number_takes_a_click_at_its_end() {
    let mut screen = Screen::with_buy();
    let long = "0.12345678901234567890123456789";
    screen.fill(Field::Amount, long);
    let place = screen.place(UNIT.child(0));
    let end = Point::new(place.x - 1.0, place.y + 5.0);
    screen.key(NamedKey::Home);
    screen.key(NamedKey::End);
    for action in [
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        screen.pointer(action, end);
    }
    screen.write("7");
    assert_eq!(screen.text(Field::Amount), format!("{long}7"));
}
