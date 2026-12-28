//! Tests of what the panels for trading show, with the ticket, the positions and the broker
//! themselves, on markets with made-up prices.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use achart_core::{Setting, Settings};
use achart_desktop::{
    HandOrder, LogicalSize, MultiWindowApp as _, NewOrder, ShellEffect, YourDefaults,
};
use achart_draw::Point;
use achart_draw::input::{
    Button, Input, Modifiers, NamedKey, PointerAction, PointerEvent, TextEvent, TouchEvent,
};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind};
use achart_host::manifest::{Orders, Permission};

use super::*;
use crate::app::PALETTE_ADD;
use crate::app::tests::{app_with_shell, open_other, press, primary_key};
use crate::app::trade::ADD_PAPER;
use crate::app::trade::tests::ticket::texts;
use crate::bundled::{Bundled, PAPER_BROKER};
use crate::charts;
use crate::test_support::{
    FEED_ID, PROVIDER_ID, add_plugin_node, empty_folder, faulty_wasm, feed_wasm, find_text_origin,
    line_wasm, load_paper, load_ticket, load_trading_panels, named_key_press, positions_wasm,
    provider_wasm,
};
use crate::trust::Trust;

mod orders;

const SIZE: LogicalSize<u32> = LogicalSize::new(1200, 800);
const MODE: &str = "toggle-trade";
/// A quarter of a second, as between two steps of the app.
const STEP: i64 = 250_000_000;

/// The app with all of trading by hand loaded, and a chart of the market `ONE`.
struct Trading {
    app: AChart,
    host: Host,
    window: WindowKey,
    now: i64,
    /// Whether a node may fail in a step.
    may_fail: bool,
}

impl Trading {
    fn new(folder: &Path) -> Self {
        let (mut app, mut host) = app_with_shell(folder);
        load_paper(&mut host);
        load_trading_panels(&mut host);
        host.load_plugin(&feed_wasm(), &[]).unwrap();
        app.rebuild_keymap(&mut host);
        Self::on(app, host)
    }

    /// With `app` on `host`, whose plugins are loaded.
    fn on(app: AChart, host: Host) -> Self {
        let window = app.windows.keys()[0];
        let mut trading = Self {
            app,
            host,
            window,
            now: 1_766_592_000_000_000_000,
            may_fail: false,
        };
        trading.show("ONE");
        trading
    }

    /// With Trade open on `ONE`, and its account read.
    fn open(name: &str) -> Self {
        let mut trading = Self::new(&empty_folder(name));
        trading.run(MODE);
        trading.steps(6);
        trading
    }

    /// The same with a ticket that a test can [`stop`](Self::stop).
    fn faulty(name: &str) -> Self {
        let (mut app, mut host) = app_with_shell(&empty_folder(name));
        load_paper(&mut host);
        load_trading_panels(&mut host);
        host.unload_plugin(TICKET).unwrap();
        let grants = [Permission::Orders(Orders::Paper)];
        host.load_plugin(&faulty_wasm(TICKET), &grants).unwrap();
        host.load_plugin(&feed_wasm(), &[]).unwrap();
        app.rebuild_keymap(&mut host);
        let mut trading = Self::on(app, host);
        trading.run(MODE);
        trading.steps(6);
        trading
    }

    /// Has `ticket` stop with an error.
    fn stop(&mut self, ticket: NodeId) {
        let mut traps = self.host.graph().description(ticket).unwrap().clone();
        traps.settings = Settings::new().with("traps", true).encode().unwrap();
        self.host.replace(ticket, traps).unwrap();
        self.may_fail = true;
        self.step();
        self.host.graph_mut().wake(ticket);
        self.steps(2);
    }

    /// Where the orders of the ticket go.
    fn orders_at(&self) -> Option<NodeId> {
        self.host.panel_broker(self.panels()[0])
    }

    fn chart(&self) -> ChartId {
        self.app
            .windows
            .window(self.window)
            .unwrap()
            .focus()
            .unwrap()
    }

    /// Puts the chart in use on a new source, under the name `symbol`.
    fn show(&mut self, symbol: &str) {
        let source = add_plugin_node(&mut self.host, FEED_ID);
        let (chart, layout) = (self.chart(), crate::workspace::new_chart());
        let graph = self.host.graph_mut();
        charts::show_bars(graph, &self.app.bars, chart, &layout, source).unwrap();
        self.host.set_chart_symbol(chart, symbol.into()).unwrap();
    }

    /// As [`show`](Self::show), as the user does it in the picker.
    fn pick(&mut self, symbol: &str) {
        self.show(symbol);
        self.finish_pick(symbol, self.chart());
    }

    /// Has the pick of `symbol` for `chart` end, which may take a while after the user made it.
    fn finish_pick(&mut self, symbol: &str, chart: ChartId) {
        let picked = charts::Picked {
            plugin: FEED_ID.into(),
            entry: Entry {
                id: symbol.into(),
                title: symbol.into(),
                detail: String::new(),
                kind: EntryKind::Symbol(symbol.into()),
                settings: Settings::new(),
                timeframes: Vec::new(),
            },
            timeframe: None,
            window: self.window,
            chart,
        };
        assert!(self.app.finish_pick(&mut self.host, &picked, Ok(true)));
    }

    /// Presses and lets go at `x` across the window, over its charts.
    fn click(&mut self, x: f32) {
        // A click goes to what the window last drew.
        self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        let press = PointerAction::Pressed(Button::Primary);
        for action in [press, PointerAction::Released(Button::Primary)] {
            let input = Input::Pointer(PointerEvent {
                action,
                point: Point::new(x, 300.0),
                modifiers: Modifiers::default(),
            });
            self.send(&input);
        }
    }

    fn run(&mut self, command: &str) {
        self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        let windows = &mut self.app.windows;
        assert!(windows.shell_command(&mut self.host, self.window, command));
        self.app.handle_shell_effects(&mut self.host);
    }

    fn step(&mut self) {
        self.now += STEP;
        self.app
            .before_step(&mut self.host, Timestamp(self.now))
            .unwrap();
        self.deliver();
    }

    /// A step for data from the network, for which the engine doesn't ask the app before.
    fn network_step(&mut self) {
        self.now += 1_000_000;
        self.deliver();
    }

    fn deliver(&mut self) {
        // As the event loop does.
        if let Err(error) = self.host.step(Timestamp(self.now)) {
            assert!(self.may_fail, "{error}");
            self.app.step_failed(error).unwrap();
        }
        self.app.delivered(&mut self.host).unwrap();
        self.never_mixes();
    }

    /// Checks that no panel orders at another account than that of its rows and its names.
    fn never_mixes(&self) {
        for (&panel, shown) in &self.app.desk.panels {
            let lines = self.lines(panel);
            if shown.since.is_some() {
                assert!(
                    reads_broker(&self.host, panel, shown.broker.unwrap()),
                    "{lines:?}"
                );
            }
            let Some(broker) = self.host.panel_broker(panel) else {
                continue;
            };
            assert_eq!(shown.broker, Some(broker));
            assert!(shown.since.is_some(), "{lines:?}");
            let names = broker::Names::of(&self.host, broker).unwrap();
            let symbol = format!("symbol\t{}\t", names.symbol);
            assert!(
                lines.iter().any(|line| line.starts_with(&symbol)),
                "{lines:?}"
            );
        }
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.step();
        }
    }

    fn undo(&mut self) {
        self.press_z(false);
    }

    fn redo(&mut self) {
        self.press_z(true);
    }

    /// Hands `input` over as the event loop does.
    fn send(&mut self, input: &Input) {
        let (app, window) = (&mut self.app, self.window);
        self.host
            .with_input(window, input, |host| app.input(host, window, input, SIZE))
            .unwrap();
    }

    /// Where the last text that starts with `start` is drawn, a little inside it.
    fn find(&mut self, start: &str) -> Point {
        let drawn = self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        let mut found = Vec::new();
        texts(&drawn, Point::new(0.0, 0.0), &mut found);
        let is_it = |(text, _): &&(String, Point)| text.starts_with(start);
        let (_, at) = found.iter().rfind(is_it).expect(start);
        Point::new(at.x + 2.0, at.y - 3.0)
    }

    /// Clicks at `point`, half a second after the last time.
    fn press_at(&mut self, point: Point, clock: &Cell<u64>) {
        clock.set(clock.get() + 500_000_000);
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

    /// Fills in the ticket for two at 50, below the made-up prices, in a window whose presses count.
    /// Also returns the clock of the presses and where the button is.
    fn filled_in(mut self) -> (Self, Rc<Cell<u64>>, Point) {
        let clock = Rc::new(Cell::new(0));
        let shared = Rc::clone(&clock);
        self.host = self.host.with_press_clock(Rc::new(move || shared.get()));
        self.host.note_window_active(self.window, true);
        let limit = self.find("Limit");
        self.press_at(limit, &clock);
        for (label, typed) in [("Price", "50"), ("Size", "2")] {
            let field = self.find(label);
            self.press_at(Point::new(field.x + 90.0, field.y), &clock);
            self.write(typed);
        }
        let button = self.find("Paper buy 2");
        (self, clock, button)
    }

    /// Writes `typed` in the place of what the field with the keyboard has, and leaves the field.
    fn write(&mut self, typed: &str) {
        self.send(&named_key_press(NamedKey::End));
        for _ in 0..20 {
            self.send(&named_key_press(NamedKey::Backspace));
        }
        let text = TextEvent::Commit(typed.into());
        let (app, host) = (&mut self.app, &mut self.host);
        app.text(host, self.window, text).unwrap();
        self.send(&named_key_press(NamedKey::Tab));
    }

    /// Puts two charts side by side: `ONE`, which is in use, and `TWO`, each with an account.
    fn beside_two(&mut self) {
        self.run("split-right");
        self.click(600.0);
        self.show("TWO");
        self.add_paper();
        self.steps(6);
        self.show_account("TWO");
        self.click(100.0);
        self.steps(2);
        self.show_account("ONE");
    }

    fn press_z(&mut self, shift: bool) {
        let key = primary_key("z", shift);
        press(&mut self.app, &mut self.host, self.window, &key);
    }

    /// Leaves the workspace and opens it again, with the panels still there.
    fn reopen(&mut self) {
        let folder = self.app.folder.clone();
        let copy = crate::workspaces::free_name(&self.app.workspaces(), "copy").unwrap();
        self.app.duplicate(&mut self.host, &copy).unwrap();
        self.app.open_folder(&mut self.host, &folder).unwrap();
        self.window = self.app.windows.keys()[0];
        self.steps(6);
    }

    /// Gives the market on show an account.
    fn add_paper(&mut self) {
        self.app.run_command(&mut self.host, self.window, ADD_PAPER);
    }

    /// Whether the window has the whole `text` somewhere.
    fn says(&mut self, text: &str) -> bool {
        let drawn = self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        find_text_origin(&drawn, text).is_some()
    }

    /// The ticket and the positions.
    fn panels(&self) -> [NodeId; 2] {
        let open = self.app.windows.window(self.window).unwrap().panels();
        let of = |kind: &str| {
            let is_it =
                |node: &&NodeId| self.host.graph().description(**node).unwrap().kind == kind;
            *open.iter().find(is_it).unwrap()
        };
        [of(TICKET), of("panel.positions")]
    }

    fn broker(&self, symbol: &str) -> NodeId {
        broker::broker_of(&self.host, &format!("{FEED_ID}:{symbol}")).unwrap()
    }

    /// Checks that both panels have the account of `symbol` on every way: the rows, what they are told,
    /// and for the ticket where its orders go. Returns since when the ticket has it.
    fn show_account(&self, symbol: &str) -> Timestamp {
        let broker = self.broker(symbol);
        let sinces = self.panels().map(|panel| {
            assert!(reads_broker(&self.host, panel, broker), "{symbol}");
            let shown = &self.app.desk.panels[&panel];
            assert_eq!((shown.broker, shown.is_broken), (Some(broker), false));
            let lines = self.lines(panel);
            assert!(
                lines.contains(&format!("symbol\t{symbol}\t{symbol}\t")),
                "{lines:?}"
            );
            shown.since.expect("the rows are its own")
        });
        let [ticket, positions] = self.panels();
        assert_eq!(self.host.panel_broker(ticket), Some(broker));
        assert!(may_order(&self.host, ticket));
        // One without the permission to order isn't tried.
        let orders_at = may_order(&self.host, positions).then_some(broker);
        assert_eq!(self.host.panel_broker(positions), orders_at);
        sinces[0]
    }

    fn lines(&self, panel: NodeId) -> Vec<String> {
        let is_ticket = is_ticket(self.host.graph(), panel);
        let desk = &self.app.desk;
        let lines = desk.lines(&self.host, panel, is_ticket);
        lines.lines().map(str::to_owned).collect()
    }

    fn draws(&mut self, text: &str) -> bool {
        let drawn = self.app.draw(&mut self.host, self.window, SIZE).unwrap();
        let is_drawn = |text| find_text_origin(&drawn, text).is_some();
        assert!(is_drawn("Positions"), "the panels show");
        is_drawn(text)
    }
}

#[test]
fn trade_shows_the_account_of_its_market_in_both_panels() {
    let mut trading = Trading::new(&empty_folder("desk-trade"));
    trading.run(MODE);
    trading.step();
    // The rows count from the step in which the panels were connected.
    assert_eq!(trading.show_account("ONE"), Timestamp(trading.now));
    // The positions panel doesn't ask for the permission yet.
    assert!(!may_order(&trading.host, trading.panels()[1]));
    trading.steps(6);
    for text in ["Loading", "No broker"] {
        assert!(!trading.draws(text), "{text}");
    }
    let [ticket, positions] = trading.panels();
    let lines = trading.lines(ticket);
    assert_eq!(
        lines[..3],
        ["account\tpaper:test.feed:ONE", "paper", "broker\tPaper"]
    );
    // So far the source gave its history alone.
    assert_eq!(lines[5..], ["last\t"]);
    assert_eq!(trading.lines(positions), lines[3..5], "the market alone");
    // It has a price each hour.
    trading.now += 60 * 60 * 1_000_000_000;
    trading.step();
    trading.step();
    assert_eq!(trading.lines(ticket)[5..], ["connected"]);
    assert_eq!(trading.lines(positions)[2..], ["connected"]);
    // 15 minutes without a new price: this source has one each hour. Only the ticket says how long.
    trading.now += 15 * 60 * 1_000_000_000;
    trading.step();
    let last = trading.lines(ticket).pop().unwrap();
    assert!(last.starts_with("last\tLast 15:0"), "{last}");
    assert_eq!(trading.lines(positions), lines[3..5]);

    // One undo takes all of it back, and one redo brings it again.
    let nodes = trading.host.graph().descriptions().count();
    trading.undo();
    trading.steps(2);
    assert_eq!(broker::brokers(&trading.host).count(), 0);
    let graph = trading.host.graph();
    assert_eq!(
        graph.descriptions().count(),
        nodes - 5,
        "two panels and an account"
    );
}

#[test]
fn nothing_changes_while_the_market_stays_the_same() {
    let mut trading = Trading::open("desk-same");
    let since = trading.show_account("ONE");
    let revision = trading.host.graph().revision();
    trading.steps(8);
    assert_eq!(trading.host.graph().revision(), revision);
    // Another chart of this market, on a source of its own.
    trading.run("split-right");
    trading.show("ONE");
    let revision = trading.host.graph().revision();
    trading.steps(2);
    assert_eq!(trading.host.graph().revision(), revision);
    assert_eq!(trading.show_account("ONE"), since);
}

#[test]
fn the_panels_go_with_the_chart_to_the_account_of_its_market() {
    let mut trading = Trading::open("desk-markets");
    let first = trading.show_account("ONE");
    trading.show("TWO");
    trading.add_paper();
    trading.step();
    let second = trading.show_account("TWO");
    assert_eq!(second, Timestamp(trading.now));
    assert!(second > first);
    trading.steps(6);
    assert!(!trading.draws("Loading"));

    trading.show("ONE");
    trading.step();
    assert_eq!(trading.show_account("ONE"), Timestamp(trading.now));
    // Nothing of an account stays on a market without one.
    trading.show("THREE");
    let revision = trading.host.graph().revision();
    trading.steps(3);
    assert_eq!(trading.host.graph().revision(), revision);
    assert!(trading.draws("No broker"));
    for panel in trading.panels() {
        assert_eq!(trading.host.panel_broker(panel), None);
        assert_eq!(trading.app.desk.panels[&panel].broker, None);
        assert!(trading.host.graph().connections(panel).is_empty());
    }
    let since = trading.now;
    trading.show("ONE");
    let revision = trading.host.graph().revision();
    trading.steps(2);
    assert_eq!(trading.host.graph().revision(), revision);
    assert!(trading.show_account("ONE") > Timestamp(since));
    trading.steps(2);
    assert!(!trading.draws("No broker"));
}

/// What goes wrong when the panels turn to an account, each at another one of the calls.
#[derive(Clone, Copy, Debug)]
enum Fault {
    /// The broker has no prices that a panel could read.
    NoPrices,
    /// The account's name would add a line of its own to what the panels get, as only a workspace
    /// from somebody else can have it.
    OddName,
    /// The host sends the broker no orders by hand.
    NoOrders,
}

impl Fault {
    /// Returns what fed the input that it took from `broker`, if it did that.
    fn put_in(self, host: &mut Host, broker: NodeId) -> Option<OutputPort> {
        let input = match self {
            Self::NoPrices => 0,
            Self::NoOrders => 2,
            Self::OddName => {
                let mut description = host.graph().description(broker).unwrap().clone();
                let settings = Settings::decode(&description.settings).unwrap();
                let settings = settings.with("account", "paper:test.feed:TWO\nconnected");
                description.settings = settings.encode().unwrap();
                host.replace(broker, description).unwrap();
                return None;
            }
        };
        let fed = host.graph_mut().disconnect(broker.input(input));
        assert!(fed.is_some());
        fed
    }
}

/// Every step checks that an order goes to the account beside it ([`Trading::never_mixes`]).
#[test]
fn whatever_fails_an_order_and_the_rows_beside_it_are_of_one_account() {
    let faults = [Fault::NoPrices, Fault::OddName, Fault::NoOrders];
    for (place, fault) in faults.into_iter().enumerate() {
        let mut trading = Trading::open(&format!("desk-fault-{place}"));
        // Without a step, so the panels see the account only once it is broken.
        trading.show("TWO");
        trading.add_paper();
        let broker = trading.broker("TWO");
        let fed = fault.put_in(&mut trading.host, broker);
        trading.steps(3);
        for panel in trading.panels() {
            assert_eq!(trading.host.panel_broker(panel), None, "{fault:?}");
        }
        let revision = trading.host.graph().revision();
        // The rows are the account's own if only the orders fail, and an order then says why.
        let is_unreadable = trading.draws("Account unreadable");
        assert_eq!(
            is_unreadable,
            !matches!(fault, Fault::NoOrders),
            "{fault:?}"
        );
        trading.steps(3);
        // Nothing is tried again and again.
        assert_eq!(trading.host.graph().revision(), revision, "{fault:?}");
        if let Fault::NoPrices = fault {
            // Nor once it would work, before the user goes to another market.
            let graph = trading.host.graph_mut();
            graph.connect(fed.unwrap(), broker.input(0)).unwrap();
            trading.steps(2);
            assert!(trading.draws("Account unreadable"));
            // Or asks for the account once more.
            trading
                .app
                .open_trade(&mut trading.host, trading.window, &[]);
            trading.steps(6);
            trading.show_account("TWO");
            assert!(!trading.draws("Account unreadable"));
        }
        if let Fault::NoOrders = fault {
            let graph = trading.host.graph_mut();
            graph.connect(fed.unwrap(), broker.input(2)).unwrap();
            trading.steps(2);
            let ticket = trading.panels()[0];
            assert_eq!(trading.host.panel_broker(ticket), None, "it isn't tried");
        }

        trading.show("ONE");
        trading.step();
        trading.show_account("ONE");
        trading.steps(6);
        assert!(!trading.draws("Account unreadable"), "{fault:?}");
    }
}

/// As with a panel from another version of its plugin.
#[test]
fn a_panel_with_other_inputs_says_that_it_cant_show_the_account() {
    let (mut app, mut host) = app_with_shell(&empty_folder("desk-inputs"));
    load_paper(&mut host);
    load_trading_panels(&mut host);
    host.unload_plugin("panel.positions").unwrap();
    host.load_plugin(&positions_wasm(), &[]).unwrap();
    host.load_plugin(&feed_wasm(), &[]).unwrap();
    app.rebuild_keymap(&mut host);
    let mut trading = Trading::on(app, host);
    trading.run(MODE);
    trading.steps(6);
    let [ticket, positions] = trading.panels();
    let desk = &trading.app.desk;
    assert!(desk.panels[&positions].is_broken);
    assert_eq!(trading.lines(positions), ["symbol", "unreadable"]);
    let one = trading.broker("ONE");
    assert_eq!(trading.host.panel_broker(ticket), Some(one));
    let revision = trading.host.graph().revision();
    trading.steps(3);
    assert_eq!(trading.host.graph().revision(), revision);
}

#[test]
fn a_panel_that_lost_a_wire_or_was_built_anew_gets_its_account_again() {
    let mut trading = Trading::open("desk-again");
    let since = trading.show_account("ONE");
    let ([ticket, positions], one) = (trading.panels(), trading.broker("ONE"));
    let graph = trading.host.graph_mut();
    graph.disconnect_view(ticket.input(1)).expect("a wire");
    trading.step();
    // Only this panel starts over.
    let since_of = |panel| trading.app.desk.panels[&panel].since;
    assert_eq!(since_of(ticket), Some(Timestamp(trading.now)));
    assert_eq!(since_of(positions), Some(since));
    assert!(reads_broker(&trading.host, ticket, one));
    assert_eq!(trading.host.panel_broker(ticket), Some(one));

    let description = trading.host.graph().description(ticket).unwrap().clone();
    trading.host.replace(ticket, description).unwrap();
    assert_eq!(trading.host.panel_broker(ticket), None);
    trading.step();
    assert_eq!(trading.host.panel_broker(ticket), Some(one));
}

/// As of a source that says its market only once it ran.
#[test]
fn a_market_that_is_known_late_is_no_choice_of_the_user() {
    let mut trading = Trading::open("desk-late");
    let (chart, one) = (trading.chart(), trading.broker("ONE"));
    let ticket = trading.panels()[0];
    trading.host.set_chart_symbol(chart, String::new()).unwrap();
    trading.app.desk = Desk::opened();
    trading.step();
    assert_eq!(trading.app.desk.panels[&ticket].broker, None);
    trading.host.set_chart_symbol(chart, "ONE".into()).unwrap();
    trading.steps(2);
    assert_eq!(trading.app.desk.panels[&ticket].broker, Some(one));
    assert_eq!(trading.host.panel_broker(ticket), None);
}

#[test]
fn the_panels_say_that_an_account_loads_only_after_a_while() {
    let mut trading = Trading::new(&empty_folder("desk-loading"));
    trading.run(MODE);
    trading.step();
    let ticket = trading.panels()[0];
    let says = |trading: &Trading, line: &str| trading.lines(ticket).iter().any(|it| it == line);
    assert!(says(&trading, "loading"));
    trading.now += LONG - STEP;
    trading.app.desk.now = Timestamp(trading.now + STEP);
    assert!(says(&trading, "loading"), "for just that long");
    trading.app.desk.now.0 += 1;
    assert!(says(&trading, "loading\tlong"));
    trading.steps(6);
    assert!(!says(&trading, "loading") && !says(&trading, "loading\tlong"));
}

/// A workspace may come from somebody else, with an account that isn't what its name says.
#[test]
fn the_panels_of_a_workspace_that_opens_cant_order_before_the_user_chose() {
    let mut trading = Trading::open("desk-opened");
    trading.show("TWO");
    trading.add_paper();
    trading.show("ONE");
    trading.steps(6);
    let ticket = trading.panels()[0];
    let one = trading.broker("ONE");
    assert_eq!(trading.host.panel_broker(ticket), Some(one));

    trading.reopen();
    assert_eq!(trading.panels()[0], ticket);
    assert_eq!(trading.host.panel_broker(ticket), None);
    let shown = &trading.app.desk.panels[&ticket];
    assert_eq!((shown.broker, shown.is_broken), (Some(one), false));
    assert!(reads_broker(&trading.host, ticket, one));
    trading.steps(3);
    assert_eq!(trading.host.panel_broker(ticket), None);

    // A source can call its market something else at any time. The panels go there and don't order.
    for symbol in ["TWO", "ONE", "TWO"] {
        let broker = trading.broker(symbol);
        trading.show(symbol);
        trading.steps(3);
        assert!(reads_broker(&trading.host, ticket, broker), "{symbol}");
        assert_eq!(trading.host.panel_broker(ticket), None, "{symbol}");
    }
    trading.pick("ONE");
    trading.step();
    trading.show_account("ONE");
    // From then on it is the user's workspace.
    trading.show("TWO");
    trading.step();
    trading.show_account("TWO");

    // Or they click another chart.
    trading.run("split-right");
    trading.show("ONE");
    trading.steps(2);
    trading.reopen();
    assert_eq!(trading.host.panel_broker(ticket), None);
    // The left chart is the one in use, so a click on it chooses nothing.
    trading.click(100.0);
    trading.steps(2);
    assert!(reads_broker(&trading.host, ticket, one));
    assert_eq!(trading.host.panel_broker(ticket), None);
    trading.click(600.0);
    trading.step();
    trading.show_account("TWO");

    // Or they choose Trade, while it is on.
    trading.reopen();
    assert_eq!(trading.host.panel_broker(ticket), None);
    trading.show("ONE");
    trading
        .app
        .open_trade(&mut trading.host, trading.window, &[]);
    trading.step();
    trading.show_account("ONE");

    // On a market without an account they add one.
    trading.show("THREE");
    trading.step();
    trading.reopen();
    assert!(trading.draws("No broker"));
    trading.add_paper();
    trading.step();
    trading.show_account("THREE");
}

#[test]
fn a_pick_that_ends_for_a_chart_not_in_use_doesnt_choose_the_account_on_show() {
    let mut trading = Trading::open("desk-late-pick");
    trading.run("split-right");
    trading.show("TWO");
    trading.steps(2);
    trading.reopen();
    let ticket = trading.panels()[0];
    let used = trading.chart();
    let is_other = |&(chart, _): &(ChartId, _)| chart != used;
    let (other, _) = trading.host.graph().charts().find(is_other).unwrap();
    // The user clicked the chart in use while the source of the other one was asked.
    trading.show("ONE");
    trading.finish_pick("TWO", other);
    trading.steps(2);
    let one = trading.broker("ONE");
    assert!(reads_broker(&trading.host, ticket, one));
    assert_eq!(trading.host.panel_broker(ticket), None);
    trading.finish_pick("ONE", used);
    trading.steps(2);
    trading.show_account("ONE");
}

#[test]
fn an_undo_brings_the_panels_back_with_their_market() {
    let mut trading = Trading::open("desk-undo");
    trading.show("TWO");
    trading.add_paper();
    trading.show("ONE");
    trading.steps(2);
    let (window, chart) = (trading.window, trading.chart());
    let source = charts::bars_of(trading.host.graph(), chart).unwrap().node;
    trading.show("TWO");
    trading.steps(2);
    let second = trading.show_account("TWO");
    // Each of these is a step of its own here: the symbol, the bars and their source.
    for _ in 0..3 {
        trading.undo();
        trading.step();
    }
    assert_eq!(trading.window, window);
    let shown = charts::bars_of(trading.host.graph(), chart).unwrap().node;
    assert_eq!(shown, source);
    // The undo brought the wires back, and the rows start over with them.
    assert!(trading.show_account("ONE") > second);
    assert!(trading.host.graph().can_redo(), "the undo changed no wire");
    for _ in 0..3 {
        trading.redo();
        trading.step();
    }
    trading.show_account("TWO");
}

#[test]
fn an_undo_says_that_an_account_is_paused_and_how_many_orders_rest() {
    let mut trading = Trading::open("desk-undo-says");
    let nodes = |trading: &Trading| trading.host.graph().descriptions().count();
    let all = nodes(&trading);
    trading.undo();
    assert!(trading.says("Undone: trade mode · account paused"));
    trading.redo();
    assert_eq!(nodes(&trading), all);
    assert!(trading.says("Redone: trade mode"));
    trading.steps(6);
    for (limit, said) in [
        (1.0, "Undone: trade mode · 1 order paused"),
        (1.5, "Undone: trade mode · 2 orders paused"),
    ] {
        let order = HandOrder::Place(resting_at(limit));
        let broker = trading.broker("ONE");
        trading.host.order_by_hand(broker, order).unwrap();
        trading.steps(6);
        trading.undo();
        assert!(trading.says(said), "{said}");
        // All of them are there again with the account.
        trading.redo();
        trading.steps(8);
    }
    assert_eq!(
        broker::resting(&trading.host),
        [(trading.broker("ONE"), Some(2))]
    );

    // A step that only adds an account says it by its name.
    trading.show("TWO");
    trading.add_paper();
    trading.undo();
    assert!(trading.says("Undone: paper account"), "and no more");
    trading.redo();
    trading.steps(6);
    let broker = trading.broker("TWO");
    for limit in [1.0, 1.5] {
        let order = HandOrder::Place(resting_at(limit));
        trading.host.order_by_hand(broker, order).unwrap();
    }
    trading.steps(6);
    trading.undo();
    assert!(trading.says("Undone: paper account · 2 orders paused"));
}

/// A number would leave out what the account that nobody read yet has.
#[test]
fn an_undo_counts_no_orders_while_one_of_its_accounts_isnt_read() {
    let mut trading = Trading::open("desk-undo-unread");
    let here = trading.broker("ONE");
    let gone = [FEED_ID; 2].map(|plugin| {
        let node = add_plugin_node(&mut trading.host, plugin);
        assert!(trading.host.graph_mut().remove(node));
        node
    });
    let said = |counts: [Option<usize>; 2]| {
        let mut before: Vec<_> = gone.into_iter().zip(counts).collect();
        before.push((here, Some(9)));
        broker::walked(&trading.host, Some("Trade".into()), &before).unwrap()
    };
    assert_eq!(said([Some(1), Some(2)]), "Trade · 3 orders paused");
    assert_eq!(said([Some(1), Some(0)]), "Trade · 1 order paused");
    assert_eq!(said([Some(0), Some(0)]), "Trade · account paused");
    assert_eq!(said([Some(1), None]), "Trade · account paused");
}

/// An order to buy one below the made-up prices, which rests.
fn resting_at(limit: f64) -> NewOrder {
    NewOrder {
        limit: Some(limit),
        until: Some(NewOrder::UNTIL_CANCELLED),
        ..NewOrder::market(1.0)
    }
}

/// Each account is claimed by a name, and a plugin holds only so many in the whole app. A second
/// window counts with the first.
#[test]
fn the_accounts_of_all_windows_count_together() {
    let mut trading = Trading::new(&empty_folder("desk-most"));
    for number in 0..broker::MOST_ACCOUNTS {
        trading.show(&format!("M{number}"));
        trading.add_paper();
    }
    trading.steps(4);
    let brokers = |host: &Host| broker::brokers(host).collect::<Vec<_>>();
    let all = brokers(&trading.host);
    assert_eq!(all.len(), broker::MOST_ACCOUNTS);
    // Each of them has its account, so the number is the engine's.
    for &broker in &all {
        assert_eq!(state_of(&trading.host, broker), State::Ready);
    }

    let first = trading.window;
    trading.window = open_other(&mut trading.app, &mut trading.host);
    trading.show("MORE");
    trading.add_paper();
    assert_eq!(brokers(&trading.host), all);
    assert!(trading.says("Too many paper accounts"));
    // Trade opens the panels without one.
    trading.run(MODE);
    trading.steps(2);
    assert_eq!(brokers(&trading.host), all);
    assert!(trading.draws("No broker"));
    for panel in trading.panels() {
        assert_eq!(trading.host.panel_broker(panel), None);
    }
    trading.window = first;
    trading.run(MODE);
    trading.steps(6);
    trading.show_account(&format!("M{}", broker::MOST_ACCOUNTS - 1));
}

#[test]
fn the_brokers_report_says_how_far_the_account_is() {
    use ConnectionState::{Connected, Connecting, Error, Offline, Reconnecting};
    for (reported, state) in [
        (None, State::Loading),
        (Some(Connecting), State::Loading),
        (Some(Reconnecting), State::Loading),
        (Some(Connected), State::Ready),
        (Some(Offline), State::InUse),
        (Some(Error), State::Unreadable),
    ] {
        assert_eq!(State::of(false, reported), state, "{reported:?}");
        assert_eq!(State::of(true, reported), State::Unreadable, "{reported:?}");
    }
}

/// Its picture and its rows are the old account's then, and the engine leaves its orders connected.
#[test]
fn a_panel_whose_update_failed_cant_order_before_one_works() {
    for is_network in [false, true] {
        let mut trading = Trading::faulty("desk-failed-update");
        trading.show_account("ONE");

        trading.show("TWO");
        trading.add_paper();
        trading.may_fail = true;
        trading.step();
        trading.may_fail = false;
        let [ticket, positions] = trading.panels();
        let two = trading.broker("TWO");
        let desk = &trading.app.desk;
        assert_eq!(desk.failed.iter().collect::<Vec<_>>(), [&ticket]);
        assert!(reads_broker(&trading.host, ticket, two));
        assert_eq!(trading.host.panel_broker(ticket), None);
        let unreadable = |trading: &Trading, panel| {
            let lines = trading.lines(panel);
            lines.contains(&"unreadable".to_owned())
        };
        assert!(unreadable(&trading, ticket));
        assert!(!unreadable(&trading, positions), "it works");

        // It isn't connected before the next update, and that one works.
        let now = Timestamp(trading.now + 1);
        trading.app.before_step(&mut trading.host, now).unwrap();
        assert_eq!(trading.host.panel_broker(ticket), None);
        trading.host.graph_mut().wake(ticket);
        if is_network {
            trading.network_step();
            assert_eq!(
                trading.host.panel_broker(ticket),
                None,
                "from the next step on"
            );
        } else {
            trading.step();
        }
        assert!(!unreadable(&trading, ticket));
        trading.step();
        trading.show_account("TWO");
    }
}

/// The real host keeps what a plugin reported last, also after it stopped.
#[test]
fn a_broker_and_a_source_that_stopped_dont_count_as_running() {
    for id in [PAPER_BROKER, FEED_ID] {
        let (_app, mut host) = app_with_shell(&empty_folder("desk-stopped"));
        let grants = [Permission::Orders(Orders::Paper)];
        host.load_plugin(&faulty_wasm(id), &grants).unwrap();
        let settings = Settings::new().with("traps", true).encode().unwrap();
        let defaults = YourDefaults {
            version: 0,
            values: &Settings::new(),
            variants: &[],
        };
        let other = host.add_node(id, settings.clone(), defaults).unwrap();
        let node = host.add_node(id, settings, defaults).unwrap();
        assert!(!is_connected(&host, node), "it hasn't run");
        host.step(Timestamp(1)).unwrap();
        assert!(is_connected(&host, node));
        assert!(!has_stopped(&host, node));
        assert_eq!(state_of(&host, node), State::Ready);
        host.graph_mut().wake(node);
        assert!(host.step(Timestamp(2)).is_err());
        let reported = host.connection_state(node);
        assert_eq!(reported, Some(ConnectionState::Connected), "as it was");
        assert!(!is_connected(&host, node));
        assert!(has_stopped(&host, node));
        assert_eq!(state_of(&host, node), State::Unreadable);
        // Another one of the same plugin runs on.
        assert!(!has_stopped(&host, other) && is_connected(&host, other));
        assert_eq!(state_of(&host, other), State::Ready);
    }
}

/// A source that runs and says that it has no connection.
#[test]
fn a_source_without_a_connection_isnt_connected() {
    let mut trading = Trading::open("desk-no-connection");
    let ticket = trading.panels()[0];
    assert!(!has_stopped(&trading.host, ticket));
    assert_eq!(trading.host.connection_state(ticket), None);
    assert!(!is_connected(&trading.host, ticket));
    let gone = add_plugin_node(&mut trading.host, FEED_ID);
    assert!(trading.host.graph_mut().remove(gone));
    assert!(!is_connected(&trading.host, gone));
    // Nor does the app draw once more for what the panels know already.
    let host = &mut trading.host;
    trading.app.show_accounts(host);
    assert!(!trading.app.show_accounts(host));
}

/// Asserts that the panels go with a click to the other chart, and the history doesn't hear of it.
#[test]
fn a_click_on_the_other_chart_is_no_step_and_takes_no_redo() {
    let mut trading = Trading::open("desk-clicks");
    trading.beside_two();
    trading.undo();
    trading.step();
    let graph = trading.host.graph();
    let (revision, label) = (graph.revision(), graph.undo_label().map(str::to_owned));
    assert!(graph.can_redo());
    for (x, symbol) in [(100.0, "ONE"), (600.0, "TWO"), (100.0, "ONE")] {
        trading.click(x);
        trading.steps(2);
        if symbol == "ONE" {
            trading.show_account(symbol);
        } else {
            // The undo took its account.
            assert!(trading.draws("No broker"));
        }
    }
    let graph = trading.host.graph();
    assert_eq!(graph.revision(), revision);
    assert_eq!(graph.undo_label(), label.as_deref());
    trading.redo();
    trading.steps(6);
    trading.click(600.0);
    trading.steps(2);
    trading.show_account("TWO");
}

/// Data from the network has the engine step without asking the app before.
#[test]
fn an_undo_never_shows_an_account_under_another_ones_name() {
    let mut trading = Trading::open("desk-undo-other-chart");
    trading.beside_two();
    // An edit on the other chart.
    trading.click(600.0);
    trading.steps(2);
    trading.show("TWO");
    trading.steps(2);
    trading.show_account("TWO");
    trading.click(100.0);
    trading.steps(2);
    let since = trading.show_account("ONE");
    for _ in 0..3 {
        trading.undo();
        trading.network_step();
        assert_eq!(trading.show_account("ONE"), since, "it changes nothing");
        trading.step();
        trading.show_account("ONE");
    }
    assert!(trading.host.graph().can_redo());
    assert!(!trading.draws("Loading"));
}

#[test]
fn a_ticket_that_an_undo_brings_back_has_its_account_at_once() {
    let mut trading = Trading::open("desk-closed-ticket");
    let ticket = trading.panels()[0];
    let windows = &mut trading.app.windows;
    windows
        .close_panel(&mut trading.host, trading.window, ticket)
        .unwrap();
    trading.steps(2);
    assert!(!trading.app.desk.panels.contains_key(&ticket));
    trading.undo();
    trading.network_step();
    assert_eq!(trading.panels()[0], ticket);
    assert_eq!(trading.host.panel_broker(ticket), None);
    trading.steps(2);
    trading.show_account("ONE");
    assert!(!trading.draws("Loading"));
}

#[test]
fn the_panels_of_a_workspace_that_opens_load_no_longer_than_their_account() {
    let mut trading = Trading::open("desk-opened-network");
    let folder = trading.app.folder.clone();
    let copy = crate::workspaces::free_name(&trading.app.workspaces(), "copy").unwrap();
    trading.app.duplicate(&mut trading.host, &copy).unwrap();
    trading.app.open_folder(&mut trading.host, &folder).unwrap();
    trading.window = trading.app.windows.keys()[0];
    for _ in 0..2 {
        trading.network_step();
    }
    for panel in trading.panels() {
        assert!(
            trading.host.graph().connections(panel).is_empty(),
            "not saved"
        );
    }
    trading.steps(6);
    let one = trading.broker("ONE");
    for panel in trading.panels() {
        assert!(reads_broker(&trading.host, panel, one));
    }
    assert!(!trading.draws("Loading"));
}

#[test]
fn a_wire_of_the_users_makes_the_account_unreadable() {
    let mut trading = Trading::open("desk-users-wire");
    let ([ticket, positions], one) = (trading.panels(), trading.broker("ONE"));
    // Another output with the same columns.
    let from = outputs_of(&trading.host, one).unwrap()[2];
    let to = ticket.input(3);
    trading.host.graph_mut().connect(from, to).unwrap();
    assert!(!reads_broker(&trading.host, ticket, one));
    trading.steps(2);
    assert!(trading.draws("Account unreadable"));
    assert_eq!(trading.host.panel_broker(ticket), None);
    // The wires that were made before it are gone too.
    let left = trading.host.graph().connections(ticket);
    assert_eq!(
        left.iter().map(|it| (it.from, it.to)).collect::<Vec<_>>(),
        [(from, to)]
    );
    assert!(reads_broker(&trading.host, positions, one));

    trading.host.graph_mut().disconnect(to).unwrap();
    trading.steps(2);
    assert!(
        trading.app.desk.panels[&ticket].is_broken,
        "it isn't tried by itself"
    );
    trading
        .app
        .open_trade(&mut trading.host, trading.window, &[]);
    trading.steps(2);
    trading.show_account("ONE");
    // One that reads the same as the panel would counts as the user's too.
    let same = outputs_of(&trading.host, one).unwrap()[3];
    trading.host.graph_mut().connect(same, to).unwrap();
    assert!(reads_broker(&trading.host, ticket, one));
    trading.step();
    assert_eq!(trading.host.panel_broker(ticket), None);
    assert!(trading.app.desk.panels[&ticket].is_broken);
}

/// The window still shows the first account then, so the order is for that one or for none.
#[test]
fn a_press_right_after_a_click_on_the_other_chart_never_orders_there() {
    let mut trading = Trading::open("desk-same-turn");
    trading.beside_two();
    let (mut trading, clock, button) = trading.filled_in();
    let ([ticket, _], one) = (trading.panels(), trading.broker("ONE"));

    trading.press_at(Point::new(600.0, 300.0), &clock);
    let focus = trading.chart();
    let market = broker::market_of(&trading.host, focus);
    assert_eq!(market.as_deref(), Some("test.feed:TWO"));
    trading.press_at(button, &clock);
    let orders = trading.host.carry_out_panel_orders();
    let sent: Vec<_> = orders.iter().map(|it| (it.panel, it.broker)).collect();
    assert_eq!(sent, [(ticket, one)], "the account on the screen");
    trading.steps(6);
    trading.show_account("TWO");
    // Moving the panel ended what it had asked for, before that went out.
    let mut resting = broker::resting(&trading.host);
    resting.sort_unstable();
    assert_eq!(resting, [(one, Some(0)), (trading.broker("TWO"), Some(0))]);
}

/// A preview may take its market along when it ends.
#[test]
fn the_panels_stay_where_they_are_during_a_preview() {
    let mut trading = Trading::open("desk-preview");
    trading.show("TWO");
    trading.add_paper();
    trading.show("ONE");
    trading.steps(6);
    let since = trading.show_account("ONE");
    trading.host.load_plugin(&provider_wasm(), &[]).unwrap();
    trading.host.load_series_plugin(&line_wasm()).unwrap();
    trading.app.rebuild_keymap(&mut trading.host);
    let (app, host, window) = (&mut trading.app, &mut trading.host, trading.window);
    assert!(app.run_command(host, window, PALETTE_ADD));
    let text = TextEvent::Commit(PROVIDER_ID.into());
    app.text(host, window, text).unwrap();
    press(app, host, window, &named_key_press(NamedKey::Enter));
    assert!(trading.app.palette.layer.is_previewing());
    trading.show("TWO");
    trading.steps(3);
    assert!(trading.app.palette.layer.is_previewing());
    assert_eq!(trading.show_account("ONE"), since);
}

/// Such a panel says itself that it stopped, and the app has nothing to add.
#[test]
fn a_panel_that_stopped_isnt_followed_and_starts_with_everything_again() {
    let mut trading = Trading::faulty("desk-panel-stopped");
    trading.show_account("ONE");
    let ticket = trading.panels()[0];
    let working = trading.host.graph().description(ticket).unwrap().clone();
    trading.stop(ticket);
    assert!(has_stopped(&trading.host, ticket));
    let desk = &trading.app.desk;
    assert!(!desk.panels.contains_key(&ticket));
    let followed = trading.app.panels_and_brokers(&trading.host);
    assert_eq!(followed.len(), 1, "the positions alone");
    assert_eq!(trading.host.panel_broker(ticket), None);

    trading.host.replace(ticket, working).unwrap();
    trading.steps(3);
    trading.show_account("ONE");
}

#[test]
fn every_panel_is_told_what_changed() {
    let mut trading = Trading::open("desk-told");
    let panels = trading.panels();
    let (app, host) = (&mut trading.app, &mut trading.host);
    assert!(!app.show_accounts(host), "both know");
    // Neither can show its account from now on, which both of them say.
    app.desk.failed.extend(panels);
    assert!(app.show_accounts(host));
    for panel in panels {
        assert_eq!(app.tell(host, panel), Ok(false));
    }
}

/// Two windows have the same plugin, and only one of its panels stops.
#[test]
fn a_ticket_that_stops_leaves_the_others_alone() {
    let mut trading = Trading::faulty("desk-one-stops");
    trading.show("TWO");
    trading.add_paper();
    trading.show("ONE");
    trading.steps(6);
    let (first, healthy) = (trading.window, trading.panels()[0]);
    trading.window = open_other(&mut trading.app, &mut trading.host);
    trading.show("ONE");
    trading.run(MODE);
    trading.steps(6);
    trading.show_account("ONE");
    let stops = trading.panels()[0];
    trading.stop(stops);
    assert!(has_stopped(&trading.host, stops) && !has_stopped(&trading.host, healthy));
    assert_eq!(trading.host.panel_broker(stops), None);
    assert!(!trading.app.desk.panels.contains_key(&stops));

    trading.window = first;
    trading.show_account("ONE");
    trading.pick("TWO");
    trading.step();
    // Its first update there fails, which the app still notices.
    assert!(trading.app.desk.failed.contains(&healthy));
    assert_eq!(trading.host.panel_broker(healthy), None);
    trading.host.graph_mut().wake(healthy);
    trading.steps(2);
    trading.show_account("TWO");
}

/// The panel isn't among those that the workspace opened with.
#[test]
fn a_ticket_that_an_undo_brings_back_into_an_opened_workspace_cant_order() {
    let mut trading = Trading::open("desk-undo-opened");
    trading.reopen();
    let ticket = trading.panels()[0];
    let windows = &mut trading.app.windows;
    windows
        .close_panel(&mut trading.host, trading.window, ticket)
        .unwrap();
    trading.steps(2);
    trading.undo();
    trading.steps(2);
    let one = trading.broker("ONE");
    assert_eq!(trading.panels()[0], ticket);
    assert!(reads_broker(&trading.host, ticket, one));
    assert_eq!(trading.orders_at(), None);
}

/// Only the user's own press on another chart chooses its account.
#[test]
fn another_chart_that_comes_into_use_by_itself_is_no_choice() {
    let mut trading = Trading::open("desk-focus");
    trading.beside_two();
    trading.reopen();
    assert_eq!(trading.orders_at(), None);
    let pointer = |action| {
        Input::Pointer(PointerEvent {
            action,
            point: Point::new(100.0, 20.0),
            modifiers: Modifiers::NONE,
        })
    };
    let press = pointer(PointerAction::Pressed(Button::Primary));
    let closed = trading.chart();
    // As if a shell did that while the pointer moved.
    let is_other = |&(chart, _): &(ChartId, _)| chart != closed;
    let (other, _) = trading.host.graph().charts().find(is_other).unwrap();
    let (window, moved) = (trading.window, pointer(PointerAction::Moved));
    trading
        .app
        .see_press(&trading.host, window, &moved, Some(other));
    trading.steps(2);
    assert_eq!(trading.orders_at(), None);

    trading.run("close-chart");
    trading.steps(2);
    let two = trading.broker("TWO");
    assert_ne!(trading.chart(), closed);
    assert!(reads_broker(&trading.host, trading.panels()[0], two));
    assert_eq!(trading.orders_at(), None);
    // Also if a press on the shell closed it.
    for before in [Some(closed), None, Some(trading.chart())] {
        trading.app.see_press(&trading.host, window, &press, before);
        trading.steps(2);
        assert_eq!(trading.orders_at(), None);
    }
}

#[test]
fn only_a_press_is_one() {
    let pointer = |action| {
        Input::Pointer(PointerEvent {
            action,
            point: Point::new(0.0, 0.0),
            modifiers: Modifiers::NONE,
        })
    };
    let touch = |phase| {
        Input::Touch(TouchEvent {
            finger: 0,
            phase,
            point: Point::new(0.0, 0.0),
        })
    };
    let key = named_key_press(NamedKey::Enter);
    let mut held = key.clone();
    if let Input::Key(event) = &mut held {
        event.state = KeyState::Repeated;
    }
    for (input, is_one) in [
        (pointer(PointerAction::Pressed(Button::Primary)), true),
        (pointer(PointerAction::Released(Button::Primary)), true),
        (pointer(PointerAction::Moved), false),
        (pointer(PointerAction::Left), false),
        (touch(TouchPhase::Started), true),
        (touch(TouchPhase::Ended), true),
        (touch(TouchPhase::Moved), false),
        (key, true),
        (held, false),
    ] {
        assert_eq!(is_press(&input), is_one, "{input:?}");
    }
}

#[test]
fn another_version_of_the_ticket_orders_only_once_the_user_chooses_again() {
    let mut trading = Trading::open("desk-version");
    for is_seen in [false, true] {
        for (newer, name) in [(true, "newer"), (false, "older")] {
            trading.host.unload_plugin_keeping(TICKET).unwrap();
            if is_seen {
                trading.steps(2);
            }
            load_ticket(&mut trading.host, newer);
            trading.steps(4);
            assert_eq!(trading.orders_at(), None, "{name} {is_seen}");
            trading
                .app
                .open_trade(&mut trading.host, trading.window, &[]);
            trading.steps(4);
            trading.show_account("ONE");
        }
    }
}

/// Those come with an update of the app, which the user made.
#[test]
fn another_version_of_a_ticket_that_ships_with_the_app_goes_on() {
    let mut trading = Trading::open("desk-version-bundled");
    let ships = Bundled {
        id: TICKET,
        grants: Vec::new(),
        required: false,
    };
    let folder = crate::installed::folder_in(&trading.app.folder);
    trading.app.trust = Trust::new(folder, vec![ships]);
    trading.host.unload_plugin_keeping(TICKET).unwrap();
    trading.steps(2);
    load_ticket(&mut trading.host, true);
    trading.steps(4);
    trading.show_account("ONE");
    // Another plugin in its place is none of the app's.
    let ticket = trading.panels()[0];
    assert!(trading.app.is_chosen(&trading.host, ticket));
    let chosen = trading.app.desk.chosen.get_mut(&ticket).unwrap();
    chosen.plugin = "other.ticket".to_owned();
    assert!(!trading.app.is_chosen(&trading.host, ticket));
    // Nor does it make a choice of its own.
    trading.reopen();
    assert_eq!(trading.orders_at(), None);
}

/// The shell opens one itself while there is no broker.
#[test]
fn a_panel_that_the_shell_opens_for_the_user_can_order() {
    let mut trading = Trading::open("desk-shell-opens");
    trading.reopen();
    assert_eq!(trading.orders_at(), None);
    let opened = ShellEffect::PanelOpened {
        window: trading.window,
        node: trading.panels()[0],
        plugin: TICKET.to_owned(),
    };
    assert!(!trading.app.apply_shell_effect(&mut trading.host, opened));
    trading.steps(2);
    trading.show_account("ONE");
}

/// An order that is on its way would end if the panel were connected anew.
#[test]
fn an_order_that_waits_still_goes_out_after_the_user_chooses_trade() {
    let (mut trading, clock, button) = Trading::open("desk-trade-waits").filled_in();
    trading.press_at(button, &clock);
    assert_eq!(trading.host.carry_out_panel_orders().len(), 1);
    let (app, window) = (&mut trading.app, trading.window);
    app.open_trade(&mut trading.host, window, &[]);
    trading.steps(6);
    let one = trading.broker("ONE");
    assert_eq!(broker::resting(&trading.host), [(one, Some(1))]);
}

/// Each press counts for the panels that the window has then, also in a window that opened later.
#[test]
fn a_ticket_that_moves_into_a_window_can_order_after_a_click_there() {
    let mut trading = Trading::open("desk-moved");
    trading.reopen();
    let (first, ticket) = (trading.window, trading.panels()[0]);
    trading.window = open_other(&mut trading.app, &mut trading.host);
    trading.show("TWO");
    trading.add_paper();
    trading.run("split-right");
    trading.click(900.0);
    trading.show("ONE");
    trading.steps(6);
    // The user has clicked both of its charts before.
    for x in [100.0, 900.0, 100.0] {
        trading.click(x);
        trading.steps(2);
    }
    let windows = &mut trading.app.windows;
    windows
        .move_panel(&mut trading.host, ticket, trading.window)
        .unwrap();
    trading.steps(2);
    let two = trading.broker("TWO");
    assert!(reads_broker(&trading.host, ticket, two));
    assert_eq!(trading.host.panel_broker(ticket), None);
    assert_ne!(trading.window, first);
    trading.click(900.0);
    trading.steps(2);
    let one = trading.broker("ONE");
    assert_eq!(trading.host.panel_broker(ticket), Some(one));
}
