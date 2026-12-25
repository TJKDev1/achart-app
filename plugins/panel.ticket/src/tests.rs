//! The ticket on made-up accounts, and its sums against the paper account.

use std::rc::Rc;

use achart_host_wasmtime::testing::{TestHost, plugin_panel_in};
use achart_plugin_account_view::books::{self, Books};
use achart_plugin_account_view::market::{self as markets, Broker, Market};
use achart_sdk::core::{Change, Context, Input, Licence, Node, NodeError, Schema};
use achart_sdk::{Settings, SettingsCodec as _};

use crate::{Draft, Field, On, Problem, Sums};
use half_em::HalfEm;
use made::{Account, LIVE, STANDING, data, market};
use screen::{PAPER, Screen, VIEW};

mod account;
mod against;
#[path = "../../account-view/src/tests/broken.rs"]
mod broken;
mod calls;
mod costs;
mod form;
#[expect(dead_code, reason = "the positions panel's tests need more of it")]
#[path = "../../account-view/src/tests/full.rs"]
mod full;
#[path = "../../account-view/src/tests/half_em.rs"]
mod half_em;
mod holding;
mod looks;
#[expect(dead_code, reason = "the positions panel's tests need more of it")]
#[path = "../../account-view/src/tests/made.rs"]
mod made;
mod news;
mod odd_sizes;
mod orders;
mod press;
mod random;
mod screen;
mod typing;
mod whatever;
mod words;
mod world;

/// A node that only reads an account.
#[derive(Debug, Default)]
struct Reader(Books);

impl Node for Reader {
    fn inputs(&self) -> Vec<Schema> {
        books::inputs()
    }

    fn outputs(&self) -> Vec<Schema> {
        Vec::new()
    }

    fn update(
        &mut self,
        context: &mut Context<'_>,
        inputs: &[Input<'_>],
    ) -> Result<Vec<Vec<Change>>, NodeError> {
        self.0
            .read(inputs, context.starting_over().then(|| context.now()));
        Ok(Vec::new())
    }
}

fn read(account: &Account) -> Books {
    let mut reader = Reader::default();
    account.give(&mut reader);
    reader.0
}

/// The market the app describes with `lines`.
fn ready(lines: &[&str]) -> Market {
    let Ok(Some(Broker::Ready(market))) = markets::read(&market(lines)) else {
        panic!("{lines:?}");
    };
    market
}

/// What `draft` comes to on `books`.
fn sums(draft: &Draft, books: &Books) -> Sums {
    let on = On {
        books,
        market: &ready(&LIVE),
        most_value: None,
        own: None,
    };
    Sums::of(draft, on)
}

/// What is wrong with `field`, in words.
fn wrong(sums: &Sums, field: Field) -> String {
    match sums.problem(field) {
        Some(Problem::Missing(text)) => (*text).to_owned(),
        Some(Problem::Wrong(text) | Problem::Odd(text)) => text.clone(),
        None => String::new(),
    }
}

const TERMS: &str =
    "time taker_fee maker_fee slippage min_size min_value size_step price_step exits";

/// The design's paper account, with its fees.
fn paper() -> Account {
    let mut account = Account::paper();
    account.terms = data(TERMS, &["1 0.004 0.0025 - 0.0001 - 0.00000001 0.1 1"]);
    account
}

/// The same account, holding what `row` says.
fn holding(row: &str) -> Account {
    let mut account = paper();
    account.positions = data(STANDING, &[&format!("9/13:02 {row}")]);
    account
}

#[test]
fn the_wasm_panel_shows_the_ticket() {
    let host = TestHost::default();
    let wasm = achart_host_wasmtime::build_plugin!().unwrap();
    let settings = Settings::new().encode().unwrap();
    let fuel = 1_000_000_000;
    let mut wasm = plugin_panel_in(&host, &wasm, &settings, fuel, Rc::new(HalfEm)).unwrap();
    assert_eq!(wasm.node.inputs(), books::inputs());
    assert_eq!(wasm.node.outputs(), []);
    assert!((0..6).all(|port| wasm.node.input_is_optional(port)));
    let data = screen::account(&[&PAPER[..], &["since|0"], &LIVE].concat());
    wasm.panel.app_data(data, Licence::default()).unwrap();
    paper().give(&mut wasm.node);
    let viewed = wasm.panel.view(VIEW).unwrap();
    // The host of this test connects it to no broker.
    let mut native = Screen::on_paper();
    native.ticket.host.can_order = || false;
    native.look();
    let native = native.viewed;
    assert_eq!(viewed.commands, native.commands);
    assert_eq!(viewed.title, "Order");
}
