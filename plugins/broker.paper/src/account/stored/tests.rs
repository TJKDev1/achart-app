//! Tests of the account as bytes.

use crate::account::{
    Account, Answer, MAX_AT_ONE_TIME, MAX_EXPIRED, MAX_RESTING, OWN_IDS, ROOM_TO_SELL, Reason,
};
use crate::amounts::{Costs, Market, Side};
use crate::ledger::{Ledger, MAX_CURRENCY, MAX_NAME, PAGE, Reader, Title, Unreadable, Writer};
use crate::orders::{Expired, Life, Name, Order};

/// An account in which everything has a value of its own, with an order for each of `ids`.
fn full(ids: std::ops::Range<i64>) -> Account {
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    let costs = Costs::new(1, 2).unwrap();
    let mut account = Account::new(market, costs, 1_000.0).unwrap();
    account.cash -= 5;
    account.held = 6;
    account.paid = (22, 23);
    account.bar = Some(7);
    account.close = Some(8.5);
    account.newest = Some((9, Some(10.5)));
    account.resting = ids.map(order).collect();
    let expired = (0..).take(MAX_EXPIRED);
    account.expired = expired
        .map(|id| Expired {
            order: order(id + 1_000),
            last: 25 + id,
        })
        .collect();
    for (strategy, seen) in [
        (false, &mut account.by_hand),
        (true, &mut account.by_strategy),
    ] {
        seen.last_row = 100 + i64::from(strategy);
        seen.last_answer = 200 + i64::from(strategy);
        let resting = account.resting.iter().map(|order| order.name);
        seen.names = resting.filter(|name| name.strategy == strategy).collect();
        // As many as the rows of one time can bring, each with a stop.
        let rows = 0..2 * i64::try_from(MAX_AT_ONE_TIME).unwrap();
        seen.names.extend(rows.map(|id| Name {
            strategy,
            time: seen.last_row,
            id,
        }));
    }
    account
}

/// An order with a value everywhere, each one another.
fn order(id: i64) -> Order {
    Order {
        name: Name {
            strategy: id % 2 == 0,
            time: 50,
            id,
        },
        age: 26 + id,
        side: if id % 3 == 0 { Side::Sell } else { Side::Buy },
        size: 11,
        asked: 24,
        limit: Some(12),
        stop: Some(13),
        reached: id % 5 == 0,
        life: Life::OneBar {
            placed: 14,
            bar: Some(15),
        },
        stop_loss: Some(16),
        stop_id: Some(id + OWN_IDS),
        worst: 17,
        costs: Costs::new(18, 19).unwrap(),
        after: 20,
        fresh: false,
        aside: id % 7 == 0,
        of: Some(21),
    }
}

fn read_back(account: &Account) -> Account {
    let mut to = Writer::new();
    account.write(&mut to);
    let bytes = to.finish();
    let mut from = Reader::new(&bytes).unwrap();
    let read = Account::read(&mut from).unwrap();
    assert_eq!(from.finish(), Ok(()));
    read
}

#[test]
fn an_account_is_read_as_it_was_written() {
    let account = full(0..210);
    assert_eq!(read_back(&account), account);
    // And one in which nothing has a value.
    let mut bare = full(0..1);
    bare.resting[0] = Order {
        limit: None,
        stop: None,
        life: Life::Until(21),
        stop_loss: None,
        stop_id: None,
        ..order(0)
    };
    (bare.bar, bare.close, bare.newest) = (None, None, Some((9, None)));
    assert_eq!(read_back(&bare), bare);
    bare.newest = None;
    assert_eq!(read_back(&bare), bare);
}

#[test]
fn an_account_goes_on_as_after_a_gap() {
    let mut account = full(0..2);
    let read = read_back(&account);
    account.jumps = false;
    account.resting[0].fresh = true;
    assert_eq!(read_back(&account), read);
}

/// The most bytes a value may have for the store to take it with its key in one call of 64 KiB.
const MOST: usize = 65_000;

#[test]
fn the_fullest_account_fits_one_call_to_the_store() {
    let most = i64::try_from(MAX_RESTING + 2 * ROOM_TO_SELL).unwrap();
    let account = full(0..most);
    let names = account.by_hand.names.len() + account.by_strategy.names.len();
    assert_eq!(names, 4 * MAX_AT_ONE_TIME + 300);
    // With as many orders as are kept outside of the pages.
    let last = Answer {
        name: account.resting[0].name,
        time: 0,
        quantity: 1.0,
        price: Some(1.0),
        remaining: 0.0,
        fee: 1.0,
        asked: Some(1.0),
        limit: Some(1.0),
        stop: Some(1.0),
        closes: false,
        of: Some(0),
        reason: Some(Reason::Late),
    };
    let (id, market) = ("n".repeat(MAX_NAME), "m".repeat(MAX_NAME));
    let title = Title {
        id: id.clone(),
        market: market.clone(),
        currency: "c".repeat(MAX_CURRENCY),
    };
    let begun = Ledger::begin(title.clone(), Ok::<_, ()>(&[]), (0, account.clone()));
    assert!(begun.is_ok(), "nothing longer than that begins");
    let mut to = Writer::new();
    for text in [&id, &market, &title.currency] {
        to.text(text);
    }
    account.write(&mut to);
    to.put([0; 32]);
    Answer::write_all(&vec![last; PAGE - 1], &mut to);
    let value = to.finish();
    let ledger = Ledger::open(&id, &market, Ok::<_, ()>(Some(value.as_slice())))
        .unwrap()
        .unwrap();
    assert_eq!(ledger.save().values, [(Ledger::key(&id), value.clone())]);
    let size = value.len();

    assert!(size < MOST, "{size}");
    assert!(size > MOST / 2, "it is a full one: {size}");
}

#[test]
fn every_reason_is_read_as_it_was_written() {
    for (place, reason) in Reason::ALL.into_iter().enumerate() {
        assert_eq!(usize::from(reason as u8), place);
    }
    let last = |reason, price| Answer {
        name: order(1).name,
        time: 2,
        quantity: 3.0,
        price,
        remaining: 0.0,
        fee: 4.0,
        asked: Some(-7.0),
        limit: Some(5.0),
        stop: None,
        closes: true,
        of: Some(8),
        reason,
    };
    let reasons = Reason::ALL.into_iter().map(Some);
    let mut answers: Vec<_> = reasons.map(|reason| last(reason, None)).collect();
    answers.push(last(None, Some(6.0)));
    let mut to = Writer::new();
    Answer::write_all(&answers, &mut to);
    let bytes = to.finish();
    let read = Answer::read_all(&mut Reader::new(&bytes).unwrap());
    assert_eq!(read, Ok(answers));

    // One this version doesn't know.
    let mut to = Writer::new();
    order(1).name.write(&mut to);
    (0..2).for_each(|_| to.int(0));
    to.flag(false);
    to.int(0);
    (0..5).for_each(|_| to.flag(false));
    to.maybe(Some([16]), Writer::put);
    let bytes = to.finish();
    let read = Answer::read(&mut Reader::new(&bytes).unwrap());
    assert_eq!(read, Err(Unreadable::Damaged));
}

#[test]
fn every_reason_has_the_word_that_all_brokers_write() {
    let words = [
        "late",
        "invalid",
        "too-small",
        "too-large",
        "no-cash",
        "cut-to-cash",
        "nothing-free",
        "cut-to-free",
        "no-price",
        "too-many",
        "gone",
        "replaced",
        "cancelled",
        "reset",
        "expired",
        "flat",
    ];
    assert_eq!(Reason::ALL.map(Reason::word), words);
}
