//! The ticket's sums on made-up accounts, and against the paper account.

use achart_plugin_account_view::books::{self, Books};
use achart_plugin_account_view::market::{self as markets, Broker, Market};
use achart_sdk::core::{Change, Context, Input, Node, NodeError, Schema};

use crate::{Draft, Field, On, Problem, Sums};
use made::{Account, LIVE, STANDING, data, market};

mod against;
mod form;
#[expect(dead_code, reason = "the panel's tests need more of it")]
#[path = "../../account-view/src/tests/made.rs"]
mod made;
mod orders;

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
