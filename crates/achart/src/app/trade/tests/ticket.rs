//! An order from the ticket's button to the paper broker and back: the ticket's own module, the host and
//! the broker as they run in the app.
//!
//! The app itself doesn't connect a ticket to a broker yet (#202), so this does it in its place.

use std::cell::Cell;
use std::rc::Rc;

use achart_core::{ColumnValues, Licence, NodeId, OutputPort};
use achart_desktop::{HandOrder, HandOrderRequest, HandOrderState, PanelOrderOutcome};
use achart_draw::input::{Button, Modifiers, NamedKey, PointerAction, PointerEvent};
use achart_draw::{Command, Point};
use achart_host::manifest::{Orders, Permission};
use achart_host::panel::AppData;

use super::*;
use crate::test_support::named_key_press;

const SECOND: i64 = 1_000_000_000;
/// A whole hour.
const START: i64 = 1_766_592_000_000_000_000;
const SENDING: &str = "Sending\u{2026}";

/// The app with a ticket that shows the paper account of the chart's market.
struct Desk {
    app: AChart,
    host: Host,
    window: WindowKey,
    ticket: NodeId,
    broker: NodeId,
    now: i64,
    /// The clock that the host measures presses with, in nanoseconds.
    clock: Rc<Cell<u64>>,
}

/// Every text of `commands` with where it starts.
pub(in crate::app::trade) fn texts(
    commands: &[Command],
    offset: Point,
    found: &mut Vec<(String, Point)>,
) {
    for command in commands {
        let at = |point: Point| Point::new(point.x + offset.x, point.y + offset.y);
        if let Command::Text {
            origin, content, ..
        } = command
        {
            found.push((content.clone(), at(*origin)));
        } else if let Command::Clip {
            offset: clip,
            commands,
            ..
        } = command
        {
            texts(commands, at(*clip), found);
        }
    }
}

impl Desk {
    /// With the ticket's rows, and no broker for its orders yet.
    fn new(name: &str) -> Self {
        let (mut app, mut host) = app_with_shell(&empty_folder(name));
        load_watchlist(&mut host);
        load_paper(&mut host);
        host.load_plugin(&feed_wasm(), &[]).unwrap();
        let ticket = achart_host_wasmtime::build_plugin!("achart-plugin-panel-ticket").unwrap();
        let grants = [Permission::Clipboard, Permission::Orders(Orders::Paper)];
        host.load_plugin(&ticket, &grants).unwrap();
        app.rebuild_keymap(&mut host);
        let clock = Rc::new(Cell::new(0));
        let shared = Rc::clone(&clock);
        let mut host = host.with_press_clock(Rc::new(move || shared.get()));
        let window = app.windows.keys()[0];
        host.note_window_active(window, true);
        show(&mut app, &mut host, window, (FEED_ID, "ONE"));
        run(&mut app, &mut host, window, MODE);
        let of_plugin = |host: &Host, plugin: &str| {
            let mut nodes = host.graph().descriptions();
            nodes.find(|(_, it)| it.kind == plugin).unwrap().0
        };
        let mut desk = Self {
            ticket: of_plugin(&host, TICKET_ID),
            broker: of_plugin(&host, PAPER_BROKER),
            app,
            host,
            window,
            now: START,
            clock,
        };
        desk.step();
        desk.give_rows();
        for _ in 0..3 {
            desk.step();
        }
        desk
    }

    /// Wires the ticket to the broker, and names the account and the market.
    fn give_rows(&mut self) {
        self.give_rows_of("ONE");
    }

    /// The same with the account of the market `symbol`.
    fn give_rows_of(&mut self, symbol: &str) {
        let (host, ticket) = (&mut self.host, self.ticket);
        let ports = host.broker_ports(self.broker).unwrap();
        let graph = host.graph();
        let mut outputs = graph.outputs(self.broker).unwrap().iter();
        let terms = outputs.position(|it| it.columns.iter().any(|one| one.name == "taker_fee"));
        let mut wires = graph.connections(self.broker).into_iter();
        let bars = wires.find(|wire| wire.to == self.broker.input(0)).unwrap();
        let rows: [OutputPort; 6] = [
            ports.positions.unwrap(),
            ports.open_orders,
            ports.fills,
            ports.hand_fills,
            self.broker.output(terms.unwrap()),
            bars.from,
        ];
        for (input, from) in rows.into_iter().enumerate() {
            let to = ticket.input(input);
            let _before = host.graph_mut().disconnect(to);
            host.graph_mut().connect(from, to).unwrap();
        }
        let lines = [
            format!("account\tpaper:{symbol}"),
            "paper".to_owned(),
            format!("since\t{}", self.now),
            format!("symbol\t{symbol}/USD\t{symbol}\tUSD"),
            "connected".to_owned(),
        ];
        let data = AppData {
            name: "ticket.account.1".into(),
            data: lines.join("\n").into_bytes(),
        };
        host.set_panel_data(ticket, data, Licence::default())
            .unwrap();
    }

    fn connect(&mut self) {
        let choice = self.host.choose_broker(self.ticket, self.broker).unwrap();
        assert_eq!(self.host.connect_panel_to_broker(&choice), Ok(true));
    }

    /// A second later, with a new price.
    fn step(&mut self) {
        self.step_by(SECOND);
    }

    fn step_by(&mut self, time: i64) {
        self.now += time;
        self.clock.set(self.clock.get() + SECOND.unsigned_abs());
        for source in charts::sources(self.host.graph()) {
            self.host.graph_mut().wake(source);
        }
        self.host.step(Timestamp(self.now)).unwrap();
    }

    /// The texts of the window as it is drawn now.
    fn drawn(&mut self) -> Vec<(String, Point)> {
        let drawn = self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        let mut found = Vec::new();
        texts(&drawn, Point::new(0.0, 0.0), &mut found);
        found
    }

    fn shows(&mut self, text: &str) -> bool {
        self.drawn().iter().any(|(drawn, _)| drawn == text)
    }

    /// Where the text that starts with `start` is, a little inside it.
    #[track_caller]
    fn find(&mut self, start: &str) -> Point {
        let drawn = self.drawn();
        // The ticket is drawn over the rest.
        let found = drawn.iter().rfind(|(text, _)| text.starts_with(start));
        let (_, at) = found.unwrap_or_else(|| panic!("{start} in {drawn:?}"));
        Point::new(at.x + 2.0, at.y - 3.0)
    }

    /// Hands `input` over as the event loop does, half a second after the last one.
    fn send(&mut self, input: &Input) {
        self.clock.set(self.clock.get() + 500_000_000);
        let (app, window) = (&mut self.app, self.window);
        self.host
            .with_input(window, input, |host| app.input(host, window, input, SIZE))
            .unwrap();
    }

    fn click(&mut self, point: Point) {
        for action in [
            PointerAction::Moved,
            PointerAction::Pressed(Button::Primary),
            PointerAction::Released(Button::Primary),
        ] {
            self.send(&Input::Pointer(PointerEvent {
                action,
                point,
                modifiers: Modifiers::NONE,
            }));
        }
    }

    fn key(&mut self, key: NamedKey) {
        self.send(&named_key_press(key));
    }

    /// Types `text` in the field beside `label`, which is empty or holds what the ticket wrote.
    fn fill(&mut self, label: &str, text: &str) {
        let label = self.find(label);
        self.click(Point::new(label.x + 90.0, label.y));
        self.key(NamedKey::End);
        for _ in 0..20 {
            self.key(NamedKey::Backspace);
        }
        let commit = TextEvent::Commit(text.into());
        self.app.text(&mut self.host, self.window, commit).unwrap();
    }

    /// Fills in a buy of 2 at 50, far under the price, and leaves the field so that both are written
    /// out.
    fn fill_in_a_buy(&mut self) {
        let limit = self.find("Limit");
        self.click(limit);
        self.fill("Price", "50");
        self.fill("Size", "2");
        self.key(NamedKey::Tab);
    }

    /// The requests that the ticket has made since the last time, once the app carries them out.
    fn requests(&mut self) -> Vec<HandOrderRequest> {
        let orders = self.host.carry_out_panel_orders();
        let requests = orders.into_iter().map(|order| {
            assert_eq!(order.panel, self.ticket);
            let PanelOrderOutcome::Requested(request) = order.outcome else {
                panic!("{:?}", order.outcome);
            };
            request
        });
        requests.collect()
    }

    /// Whether the account holds so much now.
    fn holds(&self, size: f64) -> bool {
        let port = self.host.broker_ports(self.broker).unwrap().positions;
        let rows = self.host.graph().output(port.unwrap());
        let position = rows.and_then(|rows| rows.column("position"));
        let Some(ColumnValues::F64(values)) = position.map(|position| &position.values) else {
            return false;
        };
        values.last().is_some_and(|held| (held - size).abs() < 1e-9)
    }

    /// The sizes and the limits in the broker's list of open orders.
    fn open_orders(&self) -> Vec<(f64, f64)> {
        let port = self.host.broker_ports(self.broker).unwrap().open_orders;
        let Some(rows) = self.host.graph().output(port) else {
            return Vec::new();
        };
        let column = |name| {
            let ColumnValues::F64(values) = &rows.column(name).unwrap().values else {
                panic!("{name} has no numbers");
            };
            values.clone()
        };
        column("remaining")
            .into_iter()
            .zip(column("limit"))
            .collect()
    }
}

#[test]
fn one_press_on_the_ticket_puts_one_order_in_the_brokers_list() {
    let mut desk = Desk::new("ticket-sends");
    desk.fill_in_a_buy();
    let button = desk.find("Paper buy 2");
    // Without a broker the button is shut, so the ticket doesn't even ask.
    desk.click(button);
    assert_eq!(desk.requests(), []);
    assert_eq!(desk.host.take_refused_panel_orders(desk.ticket), None);

    desk.connect();
    desk.step();
    assert_eq!(desk.find("Paper buy 2"), button, "the form is as it was");
    desk.click(button);
    assert!(desk.shows(SENDING));
    // A second click and a key before the app has carried it out are for nothing.
    desk.click(button);
    desk.key(NamedKey::Enter);
    let requests = desk.requests();
    let [request] = requests[..] else {
        panic!("one order: {requests:?}");
    };
    for _ in 0..3 {
        assert!(!desk.shows("Not sent") && !desk.shows("Outcome unknown"));
        desk.step();
    }
    assert_eq!(desk.open_orders(), [(2.0, 50.0)]);
    let state = desk.host.hand_order_state(request);
    assert!(
        matches!(state, Some(HandOrderState::Answered(_))),
        "{state:?}"
    );

    // The ticket has the broker's row, so it is empty for the next order.
    assert!(!desk.shows(SENDING) && !desk.shows("Not sent"));
    desk.click(button);
    desk.key(NamedKey::Enter);
    assert_eq!(desk.requests(), []);
    desk.fill("Size", "2");
    desk.key(NamedKey::Tab);
    // The next one goes with the keyboard.
    desk.fill("Size", "2.0000");
    for _ in 0..3 {
        desk.key(NamedKey::Enter);
    }
    assert_eq!(desk.requests().len(), 1);
    for _ in 0..3 {
        desk.step();
    }
    // They go on resting, and not for one bar only.
    for _ in 0..3 {
        desk.step_by(3_600 * SECOND);
    }
    assert_eq!(desk.open_orders(), [(2.0, 50.0); 2]);
}

/// A new account is told only once its broker has read its store and saved it, which takes some steps.
#[test]
fn a_ticket_that_is_moved_waits_for_the_other_account_to_say_what_it_has() {
    let mut desk = Desk::new("ticket-moved");
    let free = |desk: &mut Desk| {
        let mut drawn = desk.drawn().into_iter().map(|(text, _)| text);
        drawn.find(|text| text.starts_with("Free $"))
    };
    let whole = free(&mut desk).unwrap();
    desk.connect();
    desk.step();
    desk.fill_in_a_buy();
    let button = desk.find("Paper buy 2");
    desk.click(button);
    assert_eq!(desk.requests().len(), 1);
    for _ in 0..3 {
        desk.step();
    }
    assert_eq!(desk.open_orders(), [(2.0, 50.0)]);
    let left = free(&mut desk);
    assert!(
        left.is_some_and(|left| left != whole),
        "the order keeps some"
    );

    let first = desk.broker;
    let (app, host, window) = (&mut desk.app, &mut desk.host, desk.window);
    show(app, host, window, (FEED_ID, "TWO"));
    assert!(app.run_command(host, window, ADD_PAPER));
    let mut nodes = host.graph().descriptions();
    let mut others = nodes.by_ref().filter(|(id, _)| *id != first);
    desk.broker = others.find(|(_, it)| it.kind == PAPER_BROKER).unwrap().0;
    drop(nodes);
    desk.now += SECOND;
    desk.give_rows_of("TWO");
    desk.now -= SECOND;
    desk.connect();
    let mut waited = 0;
    while !desk.shows(&whole) {
        let drawn = desk.drawn();
        let has = |start: &str| drawn.iter().any(|(text, _)| text.starts_with(start));
        assert!(has("Loading") && has("Free \u{2013}"), "{drawn:?}");
        assert!(!has("Free $") && !has("Paper buy"), "{drawn:?}");
        desk.click(button);
        desk.key(NamedKey::Enter);
        assert_eq!(desk.requests(), []);
        desk.step();
        waited += 1;
        assert!(waited < 20, "{drawn:?}");
    }
    assert!(waited > 1, "it is late: {waited}");
    assert!(!desk.shows("Loading"));
}

#[test]
fn an_order_that_never_went_out_is_not_sent_and_says_why() {
    let mut desk = Desk::new("ticket-not-sent");
    desk.connect();
    desk.step();
    desk.fill_in_a_buy();
    let button = desk.find("Paper buy 2");
    desk.click(button);
    // The app locks before it has carried it out.
    assert!(desk.host.disconnect_panel(desk.ticket));
    desk.step();
    assert!(desk.shows("Not sent") && desk.shows("No connection"));
    assert_eq!((desk.requests(), desk.open_orders()), (vec![], vec![]));
}

#[test]
fn an_order_without_an_answer_is_unknown_until_the_broker_lists_it() {
    let mut desk = Desk::new("ticket-unknown");
    desk.connect();
    desk.step();
    desk.fill_in_a_buy();
    let button = desk.find("Paper buy 2");
    desk.click(button);
    let requests = desk.requests();
    let state = |desk: &Desk| desk.host.hand_order_state(requests[0]);
    desk.step();
    assert!(matches!(state(&desk), Some(HandOrderState::Sent(_))));
    // The broker loses its prices for a moment, so it starts over before its answer is heard. The
    // ticket that sent the order stays.
    let prices = desk.broker.input(0);
    let graph = desk.host.graph_mut();
    let source = graph.disconnect(prices).unwrap();
    for _ in 0..2 {
        desk.step();
        assert!(matches!(state(&desk), Some(HandOrderState::Unknown(_))));
        assert!(desk.shows("Outcome unknown") && desk.shows("2.0000"));
        assert!(!desk.shows("Not sent") && !desk.shows(SENDING));
        desk.click(button);
        desk.key(NamedKey::Enter);
        assert_eq!(desk.requests(), []);
    }
    desk.host.graph_mut().connect(source, prices).unwrap();
    desk.step();
    assert!(matches!(state(&desk), Some(HandOrderState::Answered(_))));
    assert_eq!(desk.open_orders(), [(2.0, 50.0)]);
    // The row says that it rests, so the form is ready for the next one, at the same price. A ticket
    // that was built anew would have none.
    assert!(!desk.shows("Outcome unknown") && !desk.shows("2.0000"));
    assert!(desk.shows("50.00"));
}

/// The broker lists an order at the market until the next price, and then its row is on another output.
/// With a new bar in each step that is just when the ticket hears the answer.
#[test]
fn an_order_at_the_market_fills_without_a_word_of_doubt() {
    for (name, step) in [
        ("ticket-market-slow", 60 * SECOND),
        ("ticket-market-fast", 3_600 * SECOND),
    ] {
        let mut desk = Desk::new(name);
        desk.connect();
        desk.step();
        let market = desk.find("Market");
        desk.click(market);
        desk.fill("Size", "2");
        desk.key(NamedKey::Tab);
        let button = desk.find("Paper buy 2");
        desk.click(button);
        let requests = desk.requests();
        assert_eq!(requests.len(), 1);
        let mut steps = 0;
        while !desk.holds(2.0) || desk.shows(SENDING) {
            assert!(!desk.shows("Not sent") && !desk.shows("Outcome unknown"));
            desk.step_by(step);
            steps += 1;
            assert!(steps < 90, "{:?}", desk.host.hand_order_state(requests[0]));
        }
        assert!(!desk.shows("Not sent") && !desk.shows("Outcome unknown"));
        let state = desk.host.hand_order_state(requests[0]);
        assert!(matches!(state, Some(HandOrderState::Answered(_))));
        assert_eq!(desk.open_orders(), []);
        assert!(!desk.shows("2.0000"), "the form is empty for the next one");
    }
}

/// The cancel goes out before the ticket has heard the answer, or once the order has rested for a
/// while. Neither is a refusal.
#[test]
fn an_order_that_rests_and_is_then_cancelled_leaves_the_form_ready() {
    for (name, is_answered) in [("ticket-ended-soon", false), ("ticket-ended-later", true)] {
        let mut desk = Desk::new(name);
        desk.connect();
        desk.step();
        desk.fill_in_a_buy();
        let button = desk.find("Paper buy 2");
        desk.click(button);
        let requests = desk.requests();
        desk.step();
        if is_answered {
            for _ in 0..3 {
                desk.step();
            }
            assert_eq!(desk.open_orders(), [(2.0, 50.0)]);
        }
        let order = match desk.host.hand_order_state(requests[0]) {
            Some(HandOrderState::Answered(order)) if is_answered => order,
            Some(HandOrderState::Sent(order)) if !is_answered => order,
            state => panic!("{state:?}"),
        };
        let cancel = HandOrder::Cancel(order);
        desk.host.order_by_hand(desk.broker, cancel).unwrap();
        for _ in 0..4 {
            desk.step();
            for word in [
                "Not sent",
                "Outcome unknown",
                "Paper refused",
                "Order ended",
            ] {
                assert!(!desk.shows(word), "{word}");
            }
        }
        assert_eq!(desk.open_orders(), []);
        assert!(!desk.shows(SENDING) && !desk.shows("2.0000"));
        assert!(desk.shows("50.00"), "it is the same ticket");
    }
}
