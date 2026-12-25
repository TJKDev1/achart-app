//! What the panel's messages cost with the fullest account it may get.

use achart_sdk::draw::Point;
use achart_sdk::draw::input::{
    Button, Input as Event, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction,
    WheelDelta, WheelEvent,
};
use achart_sdk::panel::{Event as PanelEvent, View};

use super::full::{Metered, full, full_at_once, full_of_messages, long_market};
use super::{Tab, VIEW, pointer, texts};

/// The panel as large as the window, so that it shows as many rows as it may.
const LARGE: View = View {
    width: 2_560.0,
    height: 1_440.0,
    ..VIEW
};

/// Clicks on the text `name`.
fn press(panel: &mut Metered, name: &str) {
    let seen = texts(&panel.look("nothing").commands);
    let at = seen.iter().find(|drawn| drawn.text == name).unwrap().at;
    let press = PointerAction::Pressed(Button::Primary);
    let release = PointerAction::Released(Button::Primary);
    for action in [PointerAction::Moved, press, release] {
        let event = PanelEvent::Input(pointer(action, at.x + 1.0, at.y - 2.0));
        panel.send(event, &format!("{name}: {action:?}"));
    }
}

fn scroll(panel: &mut Metered) {
    let wheel = WheelEvent {
        point: Point::new(100.0, 200.0),
        delta: WheelDelta::Pixels { x: 0.0, y: -400.0 },
        modifiers: Modifiers::NONE,
    };
    panel.send(PanelEvent::Input(Event::Wheel(wheel)), "the wheel");
}

fn key(panel: &mut Metered, name: NamedKey) {
    let key = Event::Key(KeyEvent {
        key: Key::Named(name),
        unmodified: Key::Named(name),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    });
    panel.send(PanelEvent::Input(key), &format!("{name:?}"));
}

#[test]
fn no_message_costs_more_than_a_quarter_of_what_the_app_gives() {
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let mut panel = Metered::new(&wasm, LARGE);
    let account = full();
    panel.tell(long_market());
    panel.give(&account, "all rows");
    for tab in Tab::ALL {
        press(&mut panel, tab.name());
        panel.tell(long_market());
        panel.size.width = 900.0;
        panel.look("a smaller place");
        panel.size = LARGE;
        panel.give(&account, "all rows again");
        panel.look("all rows again");
    }
    panel.give(&full_at_once(), "all rows at one time");
    panel.look("all rows at one time");
    panel.give(&full_of_messages(), "long messages");
    for width in [2_560.0, 1_400.0, 900.0, 624.0] {
        panel.size.width = width;
        panel.look(&format!("long messages in {width} px"));
    }
    panel.size = LARGE;
    for _ in 0..2 {
        press(&mut panel, "Result");
        panel.look("long messages by their result");
    }
    panel.give(&account, "all rows again");
    // The newest rows of the history, sorted up and down by each kind of cell.
    for title in ["Time", "Symbol", "Price", "Size", "Value", "Result"] {
        press(&mut panel, title);
        press(&mut panel, title);
    }
    // The rows on show stay in place, even if others go.
    scroll(&mut panel);
    panel.give(&account, "all rows under a table that is scrolled");
    panel.look("all rows under a table that is scrolled");
    let keys = [
        NamedKey::Tab,
        NamedKey::End,
        NamedKey::ArrowUp,
        NamedKey::Home,
    ];
    for name in keys {
        key(&mut panel, name);
    }
    panel.assert_cheap();
}
