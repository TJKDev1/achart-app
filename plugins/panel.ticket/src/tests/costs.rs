//! What the ticket's messages cost with the fullest account it may get.

use achart_sdk::draw::input::{Button, KeyState, Modifiers, NamedKey, PointerAction, TextEvent};
use achart_sdk::panel::Event;
use achart_ui::Key;

use super::TERMS;
use super::full::{Metered, full, full_at_once, full_of_messages, long_names};
use super::made::{Account, data};
use super::screen::{PAPER, Screen, VIEW, account, key, pointer};
use crate::ticket::{HAS_STOP, HAS_TARGET, KIND, SEND, SIDE, key_of};
use crate::{Field, Kind, Side};

/// The built ticket, and one that says where its parts are.
struct Both {
    panel: Metered,
    screen: Screen,
}

impl Both {
    fn send(&mut self, event: Event, what: &str) {
        self.screen.blindly(&event);
        self.screen.look();
        self.panel.send(event, what);
    }

    fn press(&mut self, part: Key, what: &str) {
        let point = self.screen.middle(part);
        let press = PointerAction::Pressed(Button::Primary);
        let release = PointerAction::Released(Button::Primary);
        for action in [PointerAction::Moved, press, release] {
            let event = Event::Input(pointer(action, point));
            self.send(event, &format!("{what}: {action:?}"));
        }
    }

    fn fill(&mut self, field: Field, text: &str) {
        self.press(key_of(field), &format!("{field:?}"));
        self.send(Event::Text(TextEvent::Commit(text.into())), text);
        for name in [NamedKey::ArrowUp, NamedKey::Tab] {
            let key = key(name, KeyState::Pressed, Modifiers::NONE);
            self.send(Event::Input(key), &format!("{field:?}: {name:?}"));
        }
    }
}

#[test]
fn no_message_costs_more_than_a_quarter_of_what_the_app_gives() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let names = long_names();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let books = Account {
        // An order here can have a stop and a target.
        terms: data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 2"]),
        ..full()
    };
    let app = account(&[&PAPER[..], &["since|0"], &names].concat());
    let mut both = Both {
        panel: Metered::new(&wasm, VIEW),
        screen: Screen::of(&books, &names, &PAPER),
    };
    both.panel.tell(app.clone());
    both.panel.give(&full_at_once(), "all rows at one time");
    both.panel.give(&full_of_messages(), "long messages");
    both.panel.look("long messages");
    both.panel.give(&books, "all rows");
    both.panel.look("all rows");
    for side in [Side::Buy, Side::Sell] {
        both.press(SIDE.child(side as u64), "the side");
        if side == Side::Buy {
            both.press(HAS_STOP, "the stop");
            both.press(HAS_TARGET, "the target");
        }
        for kind in [Kind::Market, Kind::Limit, Kind::Stop] {
            both.press(KIND.child(kind as u64), "the type");
            if kind != Kind::Market {
                both.fill(Field::Price, "95060.12345678");
            }
            if side == Side::Buy {
                both.fill(Field::Stop, "91060.12345678");
                both.fill(Field::Target, "123456.12345678");
            }
            both.fill(Field::Amount, "1234.12345678");
            both.panel.give(&books, "all rows again");
            both.panel.look("all rows again");
            both.panel.tell(app.clone());
        }
    }
    both.press(SEND, "Send");
    both.panel.assert_cheap();
}
