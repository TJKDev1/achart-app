//! Tests of what the panels for trading show, with the ticket, the positions and the broker
//! themselves, on markets with made-up prices.

use std::path::Path;

use achart_core::Settings;
use achart_desktop::{HandOrder, LogicalSize, MultiWindowApp as _, NewOrder, YourDefaults};
use achart_draw::Point;
use achart_draw::input::{Button, Input, Modifiers, PointerAction, PointerEvent};
use achart_host::SettingsCodec as _;
use achart_host::catalog::{Entry, EntryKind};
use achart_host::manifest::{Orders, Permission};

use super::*;
use crate::app::tests::{app_with_shell, open_other, press, primary_key};
use crate::app::trade::ADD_PAPER;
use crate::test_support::{
    FEED_ID, add_plugin_node, empty_folder, faulty_wasm, feed_wasm, find_text_origin, load_paper,
    load_trading_panels, positions_wasm,
};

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
            chart: self.chart(),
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
            let windows = &mut self.app.windows;
            windows
                .input(&mut self.host, self.window, &input, SIZE)
                .unwrap();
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
                assert!(reads_broker(&self.host, panel, shown.broker), "{lines:?}");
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
    /// and for the ticket where its orders go. Returns since when.
    fn show_account(&self, symbol: &str) -> Timestamp {
        let broker = self.broker(symbol);
        let sinces = self.panels().map(|panel| {
            assert!(reads_broker(&self.host, panel, Some(broker)), "{symbol}");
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
        // It has no permission to order yet.
        assert_eq!(self.host.panel_broker(positions), None);
        assert_eq!(sinces[0], sinces[1]);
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
    // On a market without an account the wires stay, so coming back is no edit.
    trading.show("THREE");
    let revision = trading.host.graph().revision();
    trading.steps(3);
    assert_eq!(trading.host.graph().revision(), revision);
    assert!(trading.draws("No broker"));
    for panel in trading.panels() {
        assert_eq!(trading.host.panel_broker(panel), None);
        assert_eq!(trading.app.desk.panels[&panel].broker, None);
    }
    let since = trading.now;
    trading.show("ONE");
    let revision = trading.host.graph().revision();
    trading.steps(2);
    assert_eq!(trading.host.graph().revision(), revision);
    assert!(trading.show_account("ONE") < Timestamp(since));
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
    graph.disconnect(ticket.input(1)).expect("a wire");
    trading.step();
    // Only this panel starts over.
    let since_of = |panel| trading.app.desk.panels[&panel].since;
    assert_eq!(since_of(ticket), Some(Timestamp(trading.now)));
    assert_eq!(since_of(positions), Some(since));
    assert!(reads_broker(&trading.host, ticket, Some(one)));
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
    trading.app.desk = Desk::opened(trading.host.graph(), &trading.app.windows);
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
    assert!(reads_broker(&trading.host, ticket, Some(one)));
    trading.steps(3);
    assert_eq!(trading.host.panel_broker(ticket), None);

    // A source can call its market something else at any time. The panels go there and don't order.
    for symbol in ["TWO", "ONE", "TWO"] {
        let broker = Some(trading.broker(symbol));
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
    assert!(reads_broker(&trading.host, ticket, Some(one)));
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
        let (mut app, mut host) = app_with_shell(&empty_folder("desk-failed-update"));
        load_paper(&mut host);
        load_trading_panels(&mut host);
        host.unload_plugin(TICKET).unwrap();
        let grants = [Permission::Orders(Orders::Paper)];
        host.load_plugin(&faulty_wasm(TICKET), &grants).unwrap();
        host.load_plugin(&feed_wasm(), &[]).unwrap();
        app.rebuild_keymap(&mut host);
        let mut trading = Trading::on(app, host);
        trading.run(MODE);
        trading.steps(6);
        trading.show_account("ONE");

        trading.show("TWO");
        trading.add_paper();
        trading.may_fail = true;
        // Its rows come once the new account has some.
        for _ in 0..8 {
            if trading.app.desk.failed.is_empty() {
                trading.step();
            }
        }
        trading.may_fail = false;
        let [ticket, positions] = trading.panels();
        let two = Some(trading.broker("TWO"));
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
        let is_broker = id == PAPER_BROKER;
        let state = if is_broker {
            State::Unreadable
        } else {
            State::Ready
        };
        assert_eq!(
            state_of(&host, node),
            state,
            "that asks for the broker alone"
        );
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
