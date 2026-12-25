//! Tests of what the user reads of an order, from the press in a panel to its end, with the real broker
//! on the real host.

use super::*;
use crate::test_support::asker_wasm;
use achart_abi::orders::OrderRequest;
use achart_desktop::{HandOrderError, PanelOrderOutcome};

/// How long the made-up prices stay the same.
const HOUR: i64 = 60 * 60 * 1_000_000_000;

/// Somebody whose presses count.
struct User {
    trading: Trading,
    clock: Rc<Cell<u64>>,
}

impl User {
    fn at(mut trading: Trading) -> Self {
        let clock = Rc::new(Cell::new(0));
        let shared = Rc::clone(&clock);
        trading.host = trading.host.with_press_clock(Rc::new(move || shared.get()));
        trading.host.note_window_active(trading.window, true);
        Self { trading, clock }
    }

    /// With Trade open on `ONE`, and the test's own panel as `kind`.
    fn asking(name: &str, kind: &str) -> Self {
        let (mut app, mut host) = app_with_shell(&empty_folder(name));
        load_paper(&mut host);
        load_trading_panels(&mut host);
        host.unload_plugin(kind).unwrap();
        let grants = [Permission::Orders(Orders::Paper)];
        host.load_plugin(&asker_wasm(kind), &grants).unwrap();
        host.load_plugin(&feed_wasm(), &[]).unwrap();
        app.rebuild_keymap(&mut host);
        let mut trading = Trading::on(app, host);
        trading.run(MODE);
        trading.steps(6);
        Self::at(trading)
    }

    /// Clicks on the last text that starts with `text`, as the event loop hands it over.
    fn press(&mut self, text: &str) {
        let at = self.trading.find(text);
        self.press_at(at);
    }

    fn press_at(&mut self, at: Point) {
        self.trading.press_at(at, &self.clock);
        self.trading.app.delivered(&mut self.trading.host).unwrap();
    }

    /// Fills in the ticket for two at 50, below the made-up prices.
    fn fill_in(&mut self) {
        self.press("Limit");
        for (label, typed) in [("Price", "50"), ("Size", "2")] {
            let field = self.trading.find(label);
            self.press_at(Point::new(field.x + 90.0, field.y));
            self.trading.write(typed);
        }
    }

    /// Lets what was requested go out, and then the next made-up price come.
    fn next_price(&mut self) {
        self.trading.steps(3);
        self.trading.now += HOUR;
        self.trading.steps(4);
    }

    /// Checks that a toast says `text`, and that no other one about an order does.
    #[track_caller]
    fn reads(&mut self, text: &str) {
        assert!(self.trading.says(text), "{text}: {:?}", self.toasts());
    }

    /// Everything that stands on the charts now, for a test that fails.
    fn toasts(&mut self) -> Vec<String> {
        let trading = &mut self.trading;
        let drawn = trading
            .app
            .draw(&mut trading.host, trading.window, SIZE)
            .unwrap();
        let mut found = Vec::new();
        texts(&drawn, Point::new(0.0, 0.0), &mut found);
        found.into_iter().map(|(text, _)| text).collect()
    }

    /// Whether the account holds any of `ONE`.
    fn holds(&self) -> bool {
        let ports = self.trading.host.broker_ports(self.trading.broker("ONE"));
        let rows = self
            .trading
            .host
            .graph()
            .output(ports.unwrap().positions.unwrap());
        let position = rows.unwrap().column("position").unwrap();
        let achart_core::ColumnValues::F64(held) = &position.values else {
            panic!("a number");
        };
        held.last().is_some_and(|held| *held > 0.0)
    }

    /// Sets the broker of `ONE` up anew, with another `value` for `setting`.
    fn set_up_with(&mut self, setting: &str, value: impl Into<Setting>) {
        let trading = &mut self.trading;
        let broker = trading.broker("ONE");
        let mut other = trading.host.graph().description(broker).unwrap().clone();
        let settings = Settings::decode(&other.settings).unwrap();
        other.settings = settings.with(setting, value).encode().unwrap();
        trading.host.replace(broker, other).unwrap();
        trading.steps(6);
    }

    fn resting(&self) -> Option<usize> {
        let resting = broker::resting(&self.trading.host);
        let one = self.trading.broker("ONE");
        let (_, count) = resting.into_iter().find(|(broker, _)| *broker == one)?;
        count
    }
}

#[test]
fn an_order_that_rests_can_be_cancelled_from_its_toast() {
    let mut user = User::at(Trading::open("orders-rest"));
    user.fill_in();
    user.press("Paper buy 2");
    assert_eq!(user.resting(), Some(0), "nothing goes out before a step");
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(1));
    user.reads("Paper: buy limit placed");
    user.press("Cancel");
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(0));
    user.reads("Buy limit cancelled");
    assert!(!user.trading.says("Paper: buy limit placed"));
}

#[test]
fn an_order_that_fills_says_what_it_bought() {
    let mut user = User::asking("orders-fill", TICKET);
    user.press("Ask buy");
    user.trading.step();
    user.next_price();
    user.reads("Paper: bought 1.0000 ONE");
}

/// Only once a toast had to say that the order rests can it say that it was too late to cancel it.
#[test]
fn a_cancel_that_comes_too_late_says_what_the_order_did() {
    let mut user = User::asking("orders-late-cancel", TICKET);
    user.press("Ask buy");
    user.trading.steps(4);
    user.reads("Paper: buy market waiting");
    let cancel = user.trading.find("Cancel");
    user.next_price();
    user.reads("Paper: bought 1.0000 ONE");
    assert!(!user.trading.says("Cancel"));
    user.press_at(cancel);
    user.trading.steps(4);
    assert!(user.holds());
}

/// Hours may pass until then, in which the host forgets what was requested.
#[test]
fn an_order_that_rests_says_so_when_it_fills() {
    let mut user = User::asking("orders-later", TICKET);
    user.press("Ask buy");
    user.next_price();
    user.press("Ask target");
    user.trading.steps(4);
    user.reads("Paper: sell limit placed");
    for _ in 0..400 {
        user.trading.now += HOUR;
        user.trading.steps(2);
        if !user.holds() {
            break;
        }
        assert!(!user.trading.says("Paper: sold 1.0000 ONE"));
    }
    assert!(!user.holds(), "the made-up prices get there");
    user.trading.steps(2);
    user.reads("Paper: sold 1.0000 ONE");
}

#[test]
fn a_close_says_what_it_sold_and_what_holds_it_up() {
    let mut user = User::asking("orders-close", TICKET);
    // The order hasn't gone out, has no answer yet, or waits for a price.
    for steps in 0..3 {
        user.press("Ask buy");
        user.trading.steps(steps);
        user.press("Ask close");
        user.trading.step();
        // The button is for the order that waits.
        user.reads("Not closed · Buy 1.0000 ONE still waits");
        user.press("Cancel");
        user.trading.steps(4);
        assert_eq!(user.resting(), Some(0));
        assert!(!user.trading.says("Not closed · Buy 1.0000 ONE still waits"));
    }
    user.reads("Buy market cancelled");

    user.press("Ask buy");
    user.next_price();
    user.press("Ask close");
    user.next_price();
    user.reads("Paper: sold 1.0000 ONE");
    assert!(!user.holds());
}

/// The app can't ask yet whether to remove it (#202).
#[test]
fn a_stop_stays_whatever_a_panel_requests() {
    let mut user = User::asking("orders-stop", TICKET);
    user.press("Ask buy");
    user.next_price();
    user.press("Ask stop");
    user.trading.steps(4);
    user.reads("Paper: sell stop placed");
    for word in ["Ask cancel", "Ask move"] {
        user.press(word);
        user.reads("Stop stays");
        user.trading.steps(4);
        assert_eq!(user.resting(), Some(1), "{word}");
        // The toast goes in time.
        user.trading.now += 10 * STEP;
        user.trading.steps(40);
        assert!(!user.trading.says("Stop stays"));
    }
}

#[test]
fn an_order_that_was_moved_says_where_to() {
    let mut user = User::asking("orders-move", TICKET);
    user.press("Ask limit");
    user.trading.steps(4);
    user.reads("Paper: buy limit placed");
    user.press("Ask move");
    user.trading.steps(4);
    user.reads("Buy limit 40");
    assert!(!user.trading.says("Paper: buy limit placed"));
    assert_eq!(user.resting(), Some(1));
    // From the panel, whose cancel has a toast of its own.
    user.press("Ask cancel");
    user.trading.steps(4);
    user.reads("Buy limit cancelled");
    assert!(!user.trading.says("Buy limit 40"));
}

/// The ticket says that of its own order.
#[test]
fn a_refusal_is_in_the_toast_if_no_ticket_says_it() {
    for (kind, name, is_told) in [
        (TICKET, "orders-refused-ticket", false),
        ("panel.positions", "orders-refused-other", true),
    ] {
        let mut user = User::asking(name, kind);
        user.press("Ask too much");
        user.trading.steps(4);
        let refusal = "Paper refused sell market · Nothing free";
        assert_eq!(
            user.trading.says(refusal),
            is_told,
            "{kind}: {:?}",
            user.toasts()
        );
    }
}

/// Without a word of the app's the user would think that it went out.
#[test]
fn an_order_that_a_click_on_another_chart_ends_says_so_in_the_toast() {
    let mut trading = Trading::open("orders-click");
    trading.beside_two();
    let mut user = User::at(trading);
    user.fill_in();
    let button = user.trading.find("Paper buy 2");
    user.press_at(Point::new(600.0, 300.0));
    user.press_at(button);
    user.trading.steps(6);
    user.trading.show_account("TWO");
    user.reads("Buy limit not sent · Account changed");
    assert_eq!(user.resting(), Some(0));
}

/// How the ticket goes that an order came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    Not,
    /// The user hides it.
    Ticket,
    /// The user closes its window.
    Window,
}

/// What went wrong with an order is in the ticket, and without a ticket in the toast.
#[test]
fn an_order_whose_ticket_is_gone_has_its_end_in_a_toast() {
    for has_gone_out in [false, true] {
        for gone in [Gone::Not, Gone::Ticket, Gone::Window] {
            let mut trading = Trading::open(&format!("orders-{gone:?}-{has_gone_out}"));
            let first = trading.window;
            if gone == Gone::Window {
                trading.window = open_other(&mut trading.app, &mut trading.host);
                trading.show("ONE");
                trading.run(MODE);
                trading.steps(6);
            }
            let mut user = User::at(trading);
            user.fill_in();
            user.press("Paper buy 2");
            let trading = &mut user.trading;
            if has_gone_out {
                trading.host.step(Timestamp(trading.now + 1)).unwrap();
            }
            match gone {
                Gone::Not => {}
                Gone::Ticket => trading.run("toggle-ticket"),
                Gone::Window => {
                    let (app, host) = (&mut trading.app, &mut trading.host);
                    app.close_requested(host, trading.window).unwrap();
                    trading.window = first;
                }
            }
            // The user sets it up anew, with another account.
            user.set_up_with("account", "other");
            let told = if has_gone_out {
                "Buy limit · No answer"
            } else {
                "Buy limit not sent · Account changed"
            };
            let is_told = user.trading.says(told);
            assert!(is_told, "{has_gone_out} {gone:?}: {:?}", user.toasts());
        }
    }
}

/// It still shows the order's account, so it's the one to say it, and only once.
#[test]
fn a_ticket_that_shows_the_account_says_itself_what_went_wrong() {
    for has_gone_out in [false, true] {
        let mut user = User::at(Trading::open(&format!("orders-same-{has_gone_out}")));
        user.fill_in();
        user.press("Paper buy 2");
        if has_gone_out {
            let trading = &mut user.trading;
            trading.host.step(Timestamp(trading.now + 1)).unwrap();
        }
        user.set_up_with("fee", 0.1);
        if !has_gone_out {
            assert!(user.trading.says("Not sent"), "{:?}", user.toasts());
            assert!(!user.trading.says("Buy limit not sent · Account changed"));
            continue;
        }
        // The account has it after all.
        assert_eq!(user.resting(), Some(1));
        assert!(!user.trading.says("Outcome unknown"));
        user.reads("Paper: buy limit placed");
        user.press("Cancel");
        user.trading.steps(4);
        assert_eq!(user.resting(), Some(0));
        user.reads("Buy limit cancelled");
    }
}

/// The broker has no rows for a moment then, and the order still rests.
#[test]
fn an_order_that_rests_is_still_on_the_toast_after_another_fee() {
    let mut user = User::asking("orders-fee", TICKET);
    user.press("Ask limit");
    user.trading.steps(4);
    user.reads("Paper: buy limit placed");
    user.set_up_with("fee", 0.1);
    user.reads("Paper: buy limit placed");
    user.press("Cancel");
    user.trading.steps(4);
    user.reads("Buy limit cancelled");
    assert_eq!(user.resting(), Some(0));
}

/// The order stays with the old account, and a button would reach the new one.
#[test]
fn an_order_that_rests_leaves_the_toast_with_its_account() {
    let mut user = User::asking("orders-other-account", TICKET);
    user.press("Ask limit");
    user.trading.steps(4);
    user.reads("Paper: buy limit placed");
    user.set_up_with("account", "other");
    assert_eq!(user.resting(), Some(0));
    assert!(!user.trading.says("Cancel"), "{:?}", user.toasts());
}

/// The ticket has forgotten it by then.
#[test]
fn an_order_that_rested_says_in_the_toast_why_it_ended() {
    let mut user = User::at(Trading::open("orders-reset"));
    user.fill_in();
    user.press("Paper buy 2");
    user.trading.steps(4);
    user.reads("Paper: buy limit placed");
    user.set_up_with("resets", 1_i64);
    assert_eq!(user.resting(), Some(0));
    user.reads("Buy limit ended · Reset");
    assert!(!user.trading.says("Cancel"));
}

#[test]
fn a_close_that_two_orders_hold_up_can_cancel_both() {
    let mut user = User::asking("orders-two", TICKET);
    user.press("Ask buy");
    user.press("Ask buy");
    user.trading.steps(4);
    user.press("Ask close");
    user.trading.steps(2);
    user.reads("Not closed · 2 orders still wait");
    user.press("Cancel");
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(0));
    user.next_price();
    assert!(!user.holds());
}

/// Neither those of another market nor those of an account that the broker had before.
#[test]
fn only_the_orders_of_its_own_account_hold_a_close_up() {
    let mut user = User::asking("orders-hold-up", TICKET);
    user.trading.beside_two();
    user.trading.click(900.0);
    user.trading.steps(2);
    user.press("Ask buy");
    user.trading.steps(4);
    user.trading.click(100.0);
    user.trading.steps(2);
    // Nobody hears any more what became of this one.
    user.press("Ask buy");
    user.trading
        .host
        .step(Timestamp(user.trading.now + 1))
        .unwrap();
    user.set_up_with("account", "other");
    user.reads("Buy market · No answer");
    user.trading.run(MODE);
    user.trading.run(MODE);
    user.trading.steps(2);

    user.press("Ask buy");
    user.trading.steps(2);
    user.press("Ask close");
    user.trading.steps(2);
    user.reads("Not closed · Buy 1.0000 ONE still waits");
}

/// The host still has what the panels of an earlier workspace requested (TJKDev1/achartengine#1145).
#[test]
fn an_order_of_an_earlier_workspace_is_not_talked_about() {
    let mut trading = Trading::open("orders-earlier");
    trading.beside_two();
    let mut user = User::at(trading);
    let order = |panel, broker| PanelOrder {
        panel,
        plugin: TICKET.to_owned(),
        broker,
        request: OrderRequest::Close,
        anchor: None,
        outcome: PanelOrderOutcome::NotSent(HandOrderError::TooManyWaiting),
        after_unknown: false,
    };
    let trading = &mut user.trading;
    let broker = trading.broker("ONE");
    let text = "Close not sent · Too many orders";
    let gone = trading.broker("TWO");
    assert!(trading.host.graph_mut().remove(gone));
    for (panel, is_told) in [(gone, false), (broker, true)] {
        trading
            .app
            .take_order(&mut trading.host, &order(panel, broker));
        trading.app.tell_of_orders(&trading.host);
        assert_eq!(trading.says(text), is_told);
    }
}
