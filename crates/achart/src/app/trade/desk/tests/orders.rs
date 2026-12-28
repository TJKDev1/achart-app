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
    fn at(trading: Trading) -> Self {
        let mut user = Self::without_focus(trading);
        let window = user.trading.window;
        user.trading.host.note_window_active(window, true);
        user
    }

    /// The same where the system never says that the window is in front, so no press orders.
    fn without_focus(mut trading: Trading) -> Self {
        let clock = Rc::new(Cell::new(0));
        let shared = Rc::clone(&clock);
        trading.host = trading.host.with_press_clock(Rc::new(move || shared.get()));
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

    /// The lines `unknown` and `new-order` that both panels got, those of the ticket last.
    fn unknown(&self) -> [Vec<String>; 2] {
        let [ticket, positions] = self.trading.panels();
        [positions, ticket].map(|panel| {
            let lines = self.trading.lines(panel).into_iter();
            let is_it =
                |line: &String| line.starts_with("unknown") || line.starts_with("new-order");
            lines.filter(is_it).collect()
        })
    }

    fn count_unknown(&self) -> [usize; 2] {
        self.unknown().map(|lines| lines.len())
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
    for text in ["Cancel", "Buy limit · No answer"] {
        assert!(!user.trading.says(text), "{:?}", user.toasts());
    }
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

#[test]
fn a_limit_that_rests_holds_no_close_up() {
    let mut user = User::asking("orders-rests-beside", TICKET);
    for word in ["Ask limit", "Ask buy"] {
        user.press(word);
        user.trading.steps(4);
    }
    user.press("Ask close");
    user.trading.steps(1);
    user.reads("Not closed · Buy 1.0000 ONE still waits");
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

/// As the engine's own steps go, which don't ask the app before.
fn go_out(user: &mut User) {
    let trading = &mut user.trading;
    trading.host.step(Timestamp(trading.now + 1)).unwrap();
    trading.app.delivered(&mut trading.host).unwrap();
}

/// The ticket hears of it in the same step, or it would open its form for a moment.
#[test]
fn an_order_without_an_outcome_keeps_the_ticket_shut_until_it_turns_up() {
    let mut user = User::at(Trading::open("orders-unknown"));
    user.fill_in();
    user.press("Paper buy 2");
    lose_answers(&mut user, 0.1);
    assert_eq!(user.count_unknown(), [0, 0]);
    go_out(&mut user);
    let [positions, ticket] = user.unknown();
    assert_eq!(positions, ticket);
    let [line] = &ticket[..] else {
        panic!("{ticket:?}");
    };
    let fields: Vec<_> = line.split('\t').collect();
    assert_eq!(fields[0], "unknown");
    assert_eq!(fields[3..], ["2", "50", ""]);
    assert!(
        !user.trading.says("Paper buy 2.0000 ONE"),
        "the account loads"
    );
    assert!(!user.trading.says("Buy limit · No answer"));
    user.trading.steps(4);
    assert_eq!(user.count_unknown(), [0, 0]);
    user.reads("Paper: buy limit placed");
}

/// Without a word of the app's the ticket would wait for a row that never comes.
#[test]
fn an_answer_that_the_broker_lost_lets_the_user_go_on_after_a_while() {
    let mut user = User::at(Trading::open("orders-lost"));
    user.fill_in();
    user.press("Paper buy 2");
    user.trading.steps(1);
    user.trading.app.desk.orders.lose_last();
    user.trading.steps(2);
    let [positions, ticket] = user.unknown();
    assert_eq!((positions.len(), ticket.len()), (1, 1));
    assert!(user.trading.says("Outcome unknown"), "{:?}", user.toasts());
    assert!(!user.trading.says("New order"));

    user.trading.now += 29_000_000_000;
    user.trading.step();
    assert!(!user.trading.says("New order"));
    user.trading.now += 1_000_000_000;
    user.trading.steps(2);
    let [positions, ticket] = user.unknown();
    assert_eq!(positions.len(), 1, "it has no form");
    let [unknown, another] = &ticket[..] else {
        panic!("{ticket:?}");
    };
    let name = |line: &str| {
        line.split('\t')
            .skip(1)
            .take(2)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(name(unknown), name(another));
    user.press("New order");
    user.trading.steps(2);
    // Its cash and that of the order that rests aren't free.
    assert!(!user.trading.says("Outcome unknown"));
    assert!(
        user.trading.says("Free 9,799.20000000 "),
        "{:?}",
        user.toasts()
    );
    assert_eq!(user.count_unknown(), [1, 2]);
}

/// The ticket says that the account can't be read, and nothing of the order.
#[test]
fn no_answer_is_in_the_toast_while_the_ticket_cant_read_the_account() {
    let mut user = User::at(Trading::open("orders-unreadable"));
    user.fill_in();
    user.press("Paper buy 2");
    user.trading.steps(1);
    user.trading.app.desk.orders.lose_last();
    user.trading.steps(1);
    assert!(!user.trading.says("Buy limit · No answer"));
    // The broker is built anew, and doesn't get to run.
    let one = user.trading.broker("ONE");
    let same = user.trading.host.graph().description(one).unwrap().clone();
    user.trading.host.replace(one, same).unwrap();
    let start = user.trading.now;
    for (waited, is_readable) in [(1, true), (LONG + 1, true), (LONG + 2, false)] {
        let trading = &mut user.trading;
        let now = Timestamp(start + waited);
        trading.app.before_step(&mut trading.host, now).unwrap();
        trading.app.delivered(&mut trading.host).unwrap();
        assert_eq!(state_of(&trading.host, one), State::Loading);
        assert_eq!(
            trading.app.desk.is_readable(&trading.host, one),
            is_readable
        );
        assert_eq!(trading.says("Buy limit · No answer"), !is_readable);
    }
}

/// It would show an empty form beside an order that is on its way.
#[test]
fn a_ticket_that_is_built_anew_hears_of_an_order_that_is_on_its_way() {
    let mut user = User::at(Trading::open("orders-rebuilt"));
    user.fill_in();
    user.press("Paper buy 2");
    go_out(&mut user);
    assert_eq!(user.count_unknown(), [0, 0]);
    let ticket = user.trading.panels()[0];
    let same = user
        .trading
        .host
        .graph()
        .description(ticket)
        .unwrap()
        .clone();
    user.trading.host.replace(ticket, same).unwrap();
    let now = Timestamp(user.trading.now + 2);
    user.trading
        .app
        .before_step(&mut user.trading.host, now)
        .unwrap();
    let [positions, ticket] = user.unknown();
    assert_eq!((positions.len(), ticket.len()), (0, 1));
    user.trading.steps(4);
    assert_eq!(user.count_unknown(), [0, 0]);
    user.reads("Paper: buy limit placed");
}

/// Has the host never hear what became of what is on its way, as the broker gets another `fee`.
fn lose_answers(user: &mut User, fee: f64) {
    go_out(user);
    let one = user.trading.broker("ONE");
    let mut other = user.trading.host.graph().description(one).unwrap().clone();
    let settings = Settings::decode(&other.settings).unwrap();
    other.settings = settings.with("fee", fee).encode().unwrap();
    user.trading.host.replace(one, other).unwrap();
}

/// Leaves Trade and comes back, as the panels order at a broker with other settings only then.
fn choose_again(user: &mut User) {
    user.trading.steps(6);
    user.trading.run(MODE);
    user.trading.run(MODE);
    user.trading.steps(2);
}

/// What follows the name in the only line `unknown` of the ticket.
fn sizes(user: &User) -> String {
    let [_, ticket] = user.unknown();
    let [line] = &ticket[..] else {
        panic!("{ticket:?}");
    };
    let fields: Vec<_> = line.split('\t').skip(3).collect();
    fields.join(" ")
}

#[test]
fn a_cancel_and_a_close_without_an_answer_are_listed_with_what_they_are_about() {
    let mut user = User::asking("orders-unknown-cancel", TICKET);
    user.press("Ask buy");
    user.next_price();
    user.press("Ask close");
    user.trading.steps(1);
    user.trading.app.desk.orders.lose_last();
    user.trading.steps(1);
    assert_eq!(sizes(&user), "-1  ");
    user.reads("Close · No answer");

    let mut user = User::asking("orders-unknown-close", TICKET);
    user.press("Ask limit");
    user.trading.steps(4);
    user.press("Ask cancel");
    lose_answers(&mut user, 0.1);
    go_out(&mut user);
    assert_eq!(sizes(&user), "2 50 ");
    user.trading.steps(6);
    // The broker had it, and says so once it has started over.
    assert_eq!(user.resting(), Some(0));
    assert_eq!(user.count_unknown(), [0, 0]);
    user.reads("Buy limit cancelled");
}

/// The ticket has forgotten it by then, whatever it is.
#[test]
fn a_refusal_that_turns_up_late_is_in_the_toast() {
    let mut user = User::asking("orders-late-refusal", TICKET);
    user.press("Ask too much");
    lose_answers(&mut user, 0.1);
    go_out(&mut user);
    assert_eq!(user.count_unknown(), [1, 1]);
    user.trading.steps(4);
    assert_eq!(user.count_unknown(), [0, 0]);
    user.reads("Paper refused sell market · Nothing free");
}

/// The account may hold more than the close takes, so the user has to know.
#[test]
fn a_close_beside_an_order_without_an_answer_says_so() {
    let mut user = User::asking("orders-close-beside", TICKET);
    user.press("Ask buy");
    user.next_price();
    user.press("Ask limit");
    lose_answers(&mut user, 0.1);
    choose_again(&mut user);
    // The host still doesn't know of it. The account does.
    user.press("Ask close");
    user.next_price();
    user.reads("Paper: sold 1.0000 ONE");

    user.press("Ask buy");
    user.next_price();
    user.press("Ask limit");
    lose_answers(&mut user, 0.2);
    user.trading.steps(1);
    user.trading.app.desk.orders.lose_last();
    choose_again(&mut user);
    user.press("Ask close");
    user.next_price();
    user.reads("Paper: sold 1.0000 ONE · buy limit 2.0000 ONE has no answer");
}

/// The ticket takes the one that is listed for its own as long as its own isn't.
#[test]
fn two_equal_orders_without_an_answer_are_both_listed_at_once() {
    let mut user = User::at(Trading::open("orders-equal"));
    user.fill_in();
    user.press("Paper buy 2");
    user.trading.steps(1);
    user.trading.app.desk.orders.lose_last();
    user.trading.steps(1);
    user.trading.now += 30_000_000_000;
    user.trading.steps(3);
    user.press("New order");
    user.trading.steps(1);
    user.fill_in();
    user.press("Paper buy 2");
    lose_answers(&mut user, 0.1);
    assert_eq!(user.count_unknown(), [1, 2], "the first one, and its form");
    go_out(&mut user);
    let [positions, ticket] = user.unknown();
    assert_eq!((positions.len(), ticket.len()), (2, 3), "{ticket:?}");
    assert_eq!(positions[..], ticket[..2]);
    assert!(!user.trading.says("Paper buy 2.0000 ONE"));
}

/// Another account may have an order of the same name.
#[test]
fn the_rows_of_another_account_say_nothing_of_an_order() {
    // The host has no answer yet, it has one, or the account said that the order waits for a price.
    for (word, steps, name) in [
        ("Ask limit", 0, "Buy limit"),
        ("Ask limit", 1, "Buy limit"),
        ("Ask buy", 4, "Buy market"),
    ] {
        let mut user = User::asking(&format!("orders-not-its-rows-{word}-{steps}"), TICKET);
        user.press(word);
        go_out(&mut user);
        if steps == 4 {
            user.trading.steps(steps);
        }
        user.trading.app.desk.orders.leave_account();
        if steps == 1 {
            go_out(&mut user);
        } else {
            user.trading.app.delivered(&mut user.trading.host).unwrap();
        }
        user.reads(&format!("{name} · No answer"));
        user.trading.steps(4);
        assert_eq!(user.resting(), Some(1), "the rows have it");
        user.reads(&format!("{name} · No answer"));
    }
}

/// As on some systems without a window manager. The form stays as it was, so the user can't know.
#[test]
fn a_press_in_a_window_that_never_gets_the_focus_says_so() {
    let why = "Not sent · Window has no focus";
    let mut user = User::without_focus(Trading::open("orders-no-focus"));
    user.fill_in();
    assert!(!user.trading.says(why));
    user.press("Paper buy 2");
    user.reads(why);
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(0));

    // The first press after the window came to the front is for the window, as everywhere.
    let mut user = User::at(Trading::open("orders-focus-now"));
    user.fill_in();
    let button = user.trading.find("Paper buy 2");
    let window = user.trading.window;
    user.trading.host.note_window_active(window, false);
    user.clock.set(user.clock.get() + 1_000_000_000);
    user.trading.host.note_window_active(window, true);
    let (trading, clock) = (&mut user.trading, Cell::new(0));
    trading.press_at(button, &clock);
    trading.app.delivered(&mut trading.host).unwrap();
    assert!(!user.trading.says(why));
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(0));
    user.press("Paper buy 2");
    user.trading.steps(4);
    assert_eq!(user.resting(), Some(1));
}

/// The orders that rest at each account, `ONE` first.
fn resting_at_both(user: &User) -> [usize; 2] {
    let resting = broker::resting(&user.trading.host);
    ["ONE", "TWO"].map(|symbol| {
        let broker = user.trading.broker(symbol);
        let count = resting.iter().find(|it| it.0 == broker).unwrap().1;
        count.unwrap()
    })
}

/// Its rows change with the step, and the window still shows those of the account before. The panel has
/// no form that starts over, as the ticket has.
#[test]
fn a_press_on_a_row_of_the_account_before_never_reaches_the_new_one() {
    let mut user = User::asking("orders-undrawn", "panel.positions");
    user.trading.beside_two();
    // The test's panel orders like a ticket, so the order rests in both accounts.
    for x in [100.0, 600.0] {
        user.trading.click(x);
        user.trading.steps(2);
        user.press("Ask limit");
        user.trading.steps(4);
    }
    assert_eq!(resting_at_both(&user), [1, 1]);
    let cancel = user.trading.find("Ask cancel");

    user.trading.click(100.0);
    user.trading.steps(1);
    user.press_at(cancel);
    user.trading.steps(4);
    assert_eq!(resting_at_both(&user), [1, 1], "nothing is cancelled");

    // Once the window has drawn, the row is the one that the user sees.
    user.press("Ask cancel");
    user.trading.steps(4);
    assert_eq!(resting_at_both(&user), [0, 1]);
}

/// What goes down on one account's row and comes up on another's is no press on either.
#[test]
fn a_press_that_is_held_while_the_account_changes_orders_nothing() {
    let mut user = User::at(Trading::open("orders-held"));
    let pointer = |action| {
        Input::Pointer(PointerEvent {
            action,
            point: Point::new(100.0, 300.0),
            modifiers: Modifiers::NONE,
        })
    };
    user.trading.draws("Positions");
    for (is_other, counts) in [(false, true), (true, false)] {
        let trading = &mut user.trading;
        user.clock.set(user.clock.get() + 500_000_000);
        trading.send(&pointer(PointerAction::Pressed(Button::Primary)));
        if is_other {
            trading.show("TWO");
        }
        trading.step();
        trading.draws("Positions");
        let release = pointer(PointerAction::Released(Button::Primary));
        let is_press = |host: &mut Host| host.press_counts_at_once();
        let window = trading.window;
        assert_eq!(trading.host.with_input(window, &release, is_press), counts);
    }
}
