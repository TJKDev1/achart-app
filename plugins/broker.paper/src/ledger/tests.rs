//! Tests of the account with its fills in a store.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use std::collections::BTreeMap;

use super::{
    Ledger, MAX_CURRENCY, MAX_NAME, MAX_PAGES, PAGE, Reader, Save, Title, Unreadable, read_page,
};
use crate::{Account, Answer, Bar, Costs, Market, Prices, Reason, Row, Step, UNTIL_CANCELLED};

const MARKET: &str = "src.test:BTC/USD";

/// What the host keeps for the plugin.
#[derive(Clone, Default)]
struct Store(BTreeMap<String, Vec<u8>>);

impl Store {
    /// Stores the first `count` values of `save`, as when the app stops in between.
    fn put(&mut self, save: &Save, count: usize) {
        self.0.extend(save.values.iter().take(count).cloned());
    }

    /// Stores the values of `save` in turn until one doesn't fit in `room` bytes any more. Returns
    /// whether all did.
    fn put_within(&mut self, save: &Save, room: usize) -> bool {
        save.values.iter().all(|(key, value)| {
            let others = self.0.iter().filter(|&(other, _)| other != key);
            let taken: usize = others.map(|(_, value)| value.len()).sum();
            let fits = taken + value.len() <= room;
            if fits {
                self.0.insert(key.clone(), value.clone());
            }
            fits
        })
    }

    fn open(&self) -> Result<Ledger, Unreadable> {
        let stored = self.0.get(&Ledger::key("main"));
        match Ledger::open("main", MARKET, Ok::<_, ()>(stored.map(Vec::as_slice)))? {
            Some(ledger) => Ok(ledger),
            None => Ledger::begin(title("main"), Ok::<_, ()>(&self.keys()), (0, fresh())),
        }
    }

    fn keys(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    /// Every fill of `ledger`, read from its pages.
    fn history(&self, ledger: &Ledger) -> Vec<Answer> {
        let pages = ledger.page_keys();
        let read = pages.flat_map(|key| read_page(self.0.get(&key).map(Vec::as_slice)).unwrap());
        read.chain(ledger.recent().iter().copied()).collect()
    }
}

fn title(id: &str) -> Title {
    Title {
        id: id.into(),
        market: MARKET.into(),
        currency: "USD".into(),
    }
}

/// A new account with this id.
fn begun(id: &str) -> Ledger {
    Ledger::begin(title(id), Ok::<_, ()>(&[]), (0, fresh())).unwrap()
}

/// Saves all of `ledger` in `store`.
fn save(ledger: &mut Ledger, store: &mut Store) {
    let save = ledger.save();
    store.put(&save, usize::MAX);
    ledger.stored(save);
}

fn fresh() -> Account {
    let market = Market::new(2, 3, Some(0.01)).unwrap();
    Account::new(market, Costs::default(), 10_000.0).unwrap()
}

/// A ledger after a first price of 100.
/// A new account that was saved and saw a price.
fn opened() -> Ledger {
    let mut ledger = begun("main");
    let empty = ledger.save();
    ledger.stored(empty);
    see(&mut ledger, 1, 100.0);
    ledger
}

/// The answers to a price, which `ledger` keeps until they are stored.
fn see(ledger: &mut Ledger, now: i64, price: f64) -> Vec<Answer> {
    see_at(ledger, (now, 0), price)
}

/// The same for a price in the bar that opened at `bar`, which comes at once.
fn see_in(ledger: &mut Ledger, bar: i64, price: f64) -> Vec<Answer> {
    see_at(ledger, (bar, bar), price)
}

fn see_at(ledger: &mut Ledger, (now, time): (i64, i64), price: f64) -> Vec<Answer> {
    let (price, before) = (Some(price), ledger.untold.len());
    ledger.step(&Step {
        now,
        prices: Prices::Live(vec![Bar {
            time,
            open: price,
            high: price,
            low: price,
            close: price,
        }]),
        ..Step::default()
    });
    ledger.untold[before..].to_vec()
}

/// Buys `count` times at 100, each a fill of its own at the time `now`.
fn buy(ledger: &mut Ledger, now: i64, count: i64) {
    let row = |id| Row {
        time: now,
        id: Some(id),
        quantity: Some(0.01),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    };
    ledger.step(&Step {
        now,
        hand_rows: (0..count).map(row).collect(),
        ..Step::default()
    });
    see(ledger, now, 100.0);
}

/// The longest id an account can have is far over what the host takes. Each of the letters here has 3
/// bytes, so a name that is cut anywhere else than between two would be no text.
#[test]
fn every_account_is_claimed_by_a_short_name_of_its_own() {
    let btc = Ledger::claim("paper:src.kraken:BTC/USD");
    assert_eq!(btc, "account:paper:src.kraken:BTC/USD:fac63570d37dc125");
    for (before, letters) in [("", 13), ("x", 12), ("xx", 12), ("xxx", 12)] {
        let name = |last| Ledger::claim(&format!("{before}{}{last}", "\u{30d3}".repeat(60)));
        let [one, other] = ["a", "b"].map(name);
        let start = format!("account:{before}{}:", "\u{30d3}".repeat(letters));
        assert!(
            one.starts_with(&start) && other.starts_with(&start),
            "{one}"
        );
        assert_ne!(one, other, "only their ends differ");
        assert_eq!(one.len(), start.len() + 16);
        assert!((62..=64).contains(&one.len()), "{}", one.len());
    }
}

#[test]
fn a_fill_is_read_with_all_of_its_columns() {
    let (mut ledger, mut store) = (opened(), Store::default());
    ledger.set_costs(Costs::new(10_000, 0).unwrap());
    let row = |id, quantity| Row {
        time: 2,
        id: Some(id),
        quantity: Some(quantity),
        limit: Some(99.0 + quantity),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    };
    let buy = Row {
        stop: Some(99.5),
        ..row(0, 2.0)
    };
    ledger.step(&Step {
        now: 2,
        hand_rows: vec![buy],
        ..Step::default()
    });
    let mut fills = see(&mut ledger, 3, 100.5);
    ledger.step(&Step {
        now: 4,
        hand_rows: vec![row(1, -1.0)],
        ..Step::default()
    });
    fills.extend(see(&mut ledger, 5, 100.0));
    save(&mut ledger, &mut store);
    assert_eq!(store.open().unwrap().recent(), fills);
    let columns = fills
        .iter()
        .map(|fill| (fill.limit, fill.stop, fill.closes, fill.fee));
    assert_eq!(
        columns.collect::<Vec<_>>(),
        [
            (Some(101.0), Some(99.5), false, 2.01),
            (Some(98.0), None, true, 1.0)
        ]
    );
}

/// The time and the id of each fill of `history`.
fn names(history: &[Answer]) -> Vec<(i64, i64)> {
    let names = history.iter().map(|fill| fill.name);
    names.map(|name| (name.time, name.id)).collect()
}

#[test]
fn an_account_that_was_never_saved_is_a_fresh_one() {
    let ledger = Store::default().open().unwrap();
    assert_eq!(ledger.account(), &fresh());
    assert!(ledger.recent().is_empty());
    assert_eq!(ledger.page_keys().count(), 0);
}

#[test]
fn a_saved_fill_shows_the_size_that_was_bought() {
    let (mut ledger, mut store) = (opened(), Store::default());
    // It counts with 100, and the price goes to 200 before it fills.
    ledger.step(&Step {
        now: 2,
        hand_rows: vec![Row {
            time: 2,
            id: Some(0),
            quantity: Some(100.0),
            until: Some(UNTIL_CANCELLED),
            ..Row::default()
        }],
        ..Step::default()
    });
    let answers = see(&mut ledger, 3, 200.0);
    assert_eq!(answers[0].reason, Some(Reason::CutToCash));
    save(&mut ledger, &mut store);
    let read = store.open().unwrap();
    assert_eq!(answers[0].quantity, 50.0);
    assert_eq!(read.recent(), answers);
    assert_eq!(read.account().standing().average, Some(200.0));
    assert_eq!(read.account().standing().position, 50.0);
}

#[test]
fn an_answer_is_given_out_once_it_is_stored() {
    let (mut ledger, mut store) = (opened(), Store::default());
    assert!(!ledger.needs_save(), "a price alone is no news");
    let row = |id, quantity, limit| Row {
        time: 2,
        id: Some(id),
        quantity: Some(quantity),
        limit: Some(limit),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    };
    let rows = vec![row(0, 1.0, 100.0), row(1, 1.0, 50.0), row(2, 0.001, 50.0)];
    ledger.step(&Step {
        now: 2,
        hand_rows: rows,
        ..Step::default()
    });
    assert!(ledger.needs_save());
    let save = ledger.save();
    store.put(&save, usize::MAX);
    // One fills while the save is on its way. That isn't told yet.
    see(&mut ledger, 3, 100.0);
    let news = ledger.stored(save);
    let told: Vec<_> = news.answers.iter().map(|answer| answer.name.id).collect();
    assert_eq!(told, [0, 1, 2]);
    assert_eq!(news.open_orders.len(), 2);
    assert_eq!(news.standing.position, 0.0);
    assert!(ledger.needs_save());

    // The store refuses the next one, so the broker opens the account again and never told.
    let mut again = store.open().unwrap();
    assert!(!again.needs_save());
    assert_eq!(again.account().standing(), news.standing);
    // Each order is among those that rest or in the history.
    let resting: Vec<_> = again
        .account()
        .open_orders()
        .iter()
        .map(|order| order.name.id)
        .collect();
    assert_eq!((resting, names(again.recent())), (vec![0, 1], vec![(2, 2)]));
    assert_eq!(again.recent()[0].reason, Some(Reason::TooSmall));
    see(&mut again, 4, 99.0);
    let news = again.stored(again.save());
    assert_eq!(news.answers.len(), 1);
    assert_eq!(news.standing.position, 1.0);
}

#[test]
fn an_order_that_changed_without_an_answer_is_saved() {
    let mut ledger = opened();
    let stop_limit = Row {
        time: 2,
        id: Some(0),
        quantity: Some(1.0),
        limit: Some(101.0),
        stop: Some(110.0),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    };
    ledger.step(&Step {
        now: 2,
        hand_rows: vec![stop_limit],
        ..Step::default()
    });
    see(&mut ledger, 3, 100.0);
    ledger.stored(ledger.save());
    see(&mut ledger, 4, 100.0);
    assert!(!ledger.needs_save());
    // The price reaches the stop and is past the limit, so it rests as a limit order.
    assert_eq!(see(&mut ledger, 5, 112.0), []);
    assert!(ledger.needs_save());
    let mut read = ledger_after_a_gap(&ledger);
    assert_eq!(see(&mut read, 6, 100.0)[0].price, Some(100.0));
}

#[test]
fn a_cancel_of_an_expired_stop_needs_no_save() {
    let (mut ledger, mut store) = (opened(), Store::default());
    let by_hand = |ledger: &mut Ledger, now, row| {
        let hand_rows = vec![Row {
            time: now,
            id: Some(0),
            ..row
        }];
        let step = Step {
            now,
            hand_rows,
            ..Step::default()
        };
        ledger.step(&step);
    };
    let stop = |until| Row {
        quantity: Some(-5.0),
        stop: Some(90.0),
        until: Some(until),
        ..Row::default()
    };
    see_in(&mut ledger, 100, 100.0);
    let buy = Row {
        quantity: Some(5.0),
        ..Row::default()
    };
    by_hand(&mut ledger, 101, buy);
    see_in(&mut ledger, 100, 100.0);
    by_hand(&mut ledger, 103, stop(100));
    let ended = see_in(&mut ledger, 200, 100.0);
    assert_eq!(ended[0].reason, Some(Reason::Expired));
    save(&mut ledger, &mut store);

    let cancel = Row {
        cancels: Some(103),
        ..Row::default()
    };
    by_hand(&mut ledger, 201, cancel);
    assert!(!ledger.needs_save());
    let mut ledger = store.open().unwrap();
    see_in(&mut ledger, 200, 100.0);
    let again = Row {
        replaces: Some(103),
        ..stop(900)
    };
    by_hand(&mut ledger, 199, again);
    assert_eq!(ledger.untold[0].reason, None);
    assert_eq!(ledger.account().open_orders()[0].until, Some(900));
}

/// An account that holds 1 coin, after a restart since which it saw only the bar before the one that
/// was on, with what `row` by hand makes of it, which arrives at the time 35. The bar at 30 then
/// arrives with the high and the low it had before that, and closes at `close`.
fn answers_after_a_restart(row: Row, close: f64) -> Vec<Answer> {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 100);
    save(&mut ledger, &mut store);
    for bar in [10, 20, 30] {
        see_in(&mut ledger, bar, 100.0);
    }
    assert!(!ledger.needs_save(), "prices alone need none");

    let mut ledger = store.open().unwrap();
    see_in(&mut ledger, 20, 100.0);
    ledger.step(&Step {
        now: 35,
        hand_rows: vec![Row {
            id: Some(0),
            until: Some(UNTIL_CANCELLED),
            ..row
        }],
        ..Step::default()
    });
    // A purchase at the market fills here.
    see_in(&mut ledger, 20, 100.0);
    see_bar_under_way(&mut ledger, close)
}

/// The answers to the bar at 30 with a high and a low far from its closing price `close`.
fn see_bar_under_way(ledger: &mut Ledger, close: f64) -> Vec<Answer> {
    let before = ledger.untold.len();
    ledger.step(&Step {
        now: 36,
        prices: Prices::Live(vec![Bar {
            time: 30,
            open: Some(100.0),
            high: Some(120.0),
            low: Some(80.0),
            close: Some(close),
        }]),
        ..Step::default()
    });
    ledger.untold[before..].to_vec()
}

#[test]
fn an_order_by_hand_fills_at_no_price_from_before_it_after_a_restart() {
    let sale = Row {
        quantity: Some(-1.0),
        ..Row::default()
    };
    let stop = Row {
        stop: Some(90.0),
        ..sale
    };
    let limit = Row {
        limit: Some(110.0),
        ..sale
    };
    let with_stop = Row {
        quantity: Some(1.0),
        stop_loss: Some(90.0),
        ..Row::default()
    };
    // A row that was on its way may be dated in the bar before.
    let rows = [(stop, 85.0), (limit, 115.0), (with_stop, 85.0)];
    let dated = |time| rows.map(|(row, past)| (Row { time, ..row }, past));
    for (row, past) in dated(35).into_iter().chain(dated(25)) {
        assert_eq!(answers_after_a_restart(row, 100.0), [], "{row:?}");
        // The closing price arrived after it.
        let answers = answers_after_a_restart(row, past);
        assert_eq!(answers.len(), 1, "{row:?}");
        assert_eq!(answers[0].price, Some(past));
    }
}

#[test]
fn a_stop_the_user_takes_back_after_a_restart_fills_at_no_price_from_before_that() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 100);
    let by_hand = |ledger: &mut Ledger, now, row| {
        ledger.step(&Step {
            now,
            hand_rows: vec![Row {
                time: now,
                id: Some(0),
                until: Some(UNTIL_CANCELLED),
                ..row
            }],
            ..Step::default()
        });
    };
    let sale = Row {
        quantity: Some(-0.5),
        ..Row::default()
    };
    let stop = Row {
        quantity: Some(-1.0),
        stop: Some(90.0),
        ..Row::default()
    };
    by_hand(&mut ledger, 3, stop);
    by_hand(&mut ledger, 4, sale);
    assert!(ledger.account().open_orders()[0].aside);
    save(&mut ledger, &mut store);

    let cancel = Row {
        cancels: Some(4),
        ..Row::default()
    };
    for (close, expected) in [(100.0, None), (85.0, Some(85.0))] {
        let mut ledger = store.open().unwrap();
        by_hand(&mut ledger, 35, cancel);
        see_in(&mut ledger, 20, 100.0);
        let fill = see_bar_under_way(&mut ledger, close).pop();
        assert_eq!(fill.and_then(|fill| fill.price), expected);
    }
    // A fill of the sale takes it back too, but the user does nothing then.
    let mut ledger = store.open().unwrap();
    see_at(&mut ledger, (35, 20), 100.0);
    assert_eq!(ledger.account().standing().position, 0.5);
    let fill = see_bar_under_way(&mut ledger, 100.0).pop();
    assert_eq!(fill.unwrap().price, Some(90.0));
}

#[test]
fn a_history_of_any_length_is_read_from_its_pages() {
    let (mut ledger, mut store) = (opened(), Store::default());
    for now in 2..7 {
        buy(&mut ledger, now, 150);
        save(&mut ledger, &mut store);
    }
    let bought: Vec<_> = (2..7)
        .flat_map(|now| (0..150).map(move |id| (now, id)))
        .collect();
    let read = store.open().unwrap();
    assert_eq!(read, ledger_after_a_gap(&ledger));
    assert_eq!(read.page_keys().count(), 5);
    assert_eq!(read.recent().len(), 750 - 5 * PAGE);
    assert_eq!(names(&store.history(&read)), bought);
    assert_eq!(names(&store.history(&ledger)), bought);
}

/// `ledger`, which has nothing that isn't saved, as it is after it was read.
fn ledger_after_a_gap(ledger: &Ledger) -> Ledger {
    let save = ledger.save();
    let (_, account) = save.values.last().unwrap();
    let read = Ledger::open("main", MARKET, Ok::<_, ()>(Some(account)));
    Ledger {
        // This save would have been one more.
        newest_from: ledger.newest_from,
        ..read.unwrap().unwrap()
    }
}

#[test]
fn a_crash_leaves_the_account_as_at_one_save_or_the_next() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    save(&mut ledger, &mut store);
    let before = store.open().unwrap();
    // This brings five pages at once.
    for now in 3..6 {
        buy(&mut ledger, now, 200);
    }
    let next = ledger.save();
    assert_eq!(next.values.len(), 6);
    for stored in 0..6 {
        let mut store = store.clone();
        store.put(&next, stored);
        let mut read = store.open().unwrap();
        assert_eq!(read, before);
        assert_eq!(names(&store.history(&read)), names(&store.history(&before)));
        // It goes on another way, over the pages that nothing counts on.
        see(&mut read, 8, 101.0);
        buy(&mut read, 9, 100);
        save(&mut read, &mut store);
        let history = names(&store.history(&store.open().unwrap()));
        assert_eq!((history.len(), history[299]), (300, (9, 99)));
    }
    store.put(&next, 6);
    let read = store.open().unwrap();
    assert_eq!(names(&store.history(&read)).len(), 800);
}

#[test]
fn what_fills_while_a_save_is_on_its_way_is_in_the_next_one() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    buy(&mut ledger, 3, 200);
    let first = ledger.save();
    buy(&mut ledger, 4, 200);
    let second = ledger.save();
    let again = first.clone();
    // The first tells of what it has: 400 orders that rested and then filled.
    let told = [first, second].map(|save| {
        store.put(&save, usize::MAX);
        ledger.stored(save).answers.len()
    });
    assert_eq!(told, [800, 400]);
    assert!(!ledger.needs_save());
    // Nothing goes wrong if the store tells of one twice.
    assert_eq!(ledger.stored(again).answers, []);
    assert!(!ledger.needs_save());
    assert_eq!(ledger.page_keys().count(), 4);
    assert_eq!(names(&store.history(&ledger)).len(), 600);
    assert_eq!(store.open().unwrap(), ledger_after_a_gap(&ledger));
}

#[test]
fn what_the_store_refused_comes_again_with_the_next_save() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    save(&mut ledger, &mut store);
    let before = store.open().unwrap();
    buy(&mut ledger, 3, 200);
    // The store is full, so it takes neither the page nor what comes after it.
    let refused = ledger.save();
    assert_eq!(store.open().unwrap(), before);
    buy(&mut ledger, 4, 200);
    let next = ledger.save();
    assert_eq!(next.values[0], refused.values[0]);
    save(&mut ledger, &mut store);
    assert_eq!(names(&store.history(&store.open().unwrap())).len(), 600);
}

#[test]
fn a_full_store_loses_the_oldest_fills_and_never_the_account() {
    let (mut ledger, mut store) = (opened(), Store::default());
    assert_eq!(ledger.give_up_page(), None);
    let mut deleted = 0;
    for now in 2..12 {
        buy(&mut ledger, now, 100);
        for _ in 0..3 {
            let save = ledger.save();
            if store.put_within(&save, 5 * PAGE * 70) {
                ledger.stored(save);
                break;
            }
            store.0.remove(&ledger.give_up_page().unwrap());
            deleted += 1;
        }
        let read = store.open().unwrap();
        assert_eq!(read, ledger_after_a_gap(&ledger));
        // The newest are there, without a gap, and the account has them all.
        let history = names(&store.history(&read));
        let bought = 100 * (now - 1);
        let kept = history.len();
        assert_eq!(history[kept - 1], (now, 99));
        assert_eq!(kept + deleted * PAGE, usize::try_from(bought).unwrap());
        let position = f64::from(i32::try_from(bought).unwrap()) / 100.0;
        assert_eq!(read.account().standing().position, position);
    }
    assert!(deleted > 1);
    ledger.start_over(4, (0, fresh()));
    assert_eq!(ledger.give_up_page(), None);
}

#[test]
fn a_missing_page_leaves_the_account_and_the_other_pages() {
    let (mut ledger, mut store) = (opened(), Store::default());
    for now in 2..6 {
        buy(&mut ledger, now, 200);
    }
    save(&mut ledger, &mut store);
    let keys: Vec<_> = ledger.page_keys().collect();
    store.0.remove(&keys[1]);
    let mut read = store.open().unwrap();
    assert_eq!(read.account(), ledger_after_a_gap(&ledger).account());
    let pages = keys
        .iter()
        .map(|key| read_page(store.0.get(key).map(Vec::as_slice)));
    let lengths: Vec<_> = pages.map(|page| page.map(|fills| fills.len())).collect();
    let mut expected = vec![Ok(PAGE); 6];
    expected[1] = Err(Unreadable::Damaged);
    assert_eq!(lengths, expected);
    // What fills next comes after all of them, not in the gap.
    see(&mut read, 8, 101.0);
    buy(&mut read, 9, 200);
    let next = read.save();
    assert_eq!(next.values[0].0, "orders:0:6:main");
}

#[test]
fn an_account_that_starts_over_leaves_the_old_one_whole_until_it_is_saved() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    buy(&mut ledger, 3, 200);
    save(&mut ledger, &mut store);
    let old: Vec<_> = ledger.page_keys().collect();
    ledger.step(&Step {
        now: 4,
        hand_rows: vec![Row {
            time: 4,
            id: Some(7),
            quantity: Some(1.0),
            limit: Some(1.0),
            ..Row::default()
        }],
        ..Step::default()
    });
    let late = ledger.save();
    store.put(&late, usize::MAX);
    let before = store.open().unwrap();

    ledger.start_over(4, (0, fresh()));
    assert_eq!(ledger.account().standing(), fresh().standing());
    assert_eq!(ledger.account().open_orders(), []);
    // What rested has ended, which is told and isn't part of the new history.
    let ended = ledger.untold.last().unwrap();
    assert_eq!((ended.name.id, ended.reason), (7, Some(Reason::Reset)));
    assert_eq!(ledger.recent(), []);
    assert_eq!(ledger.page_keys().count(), 0);
    see(&mut ledger, 4, 100.0);
    buy(&mut ledger, 5, 200);
    buy(&mut ledger, 6, 100);
    // One that was on its way says nothing of the new account.
    ledger.stored(late);
    assert!(ledger.needs_save());
    assert_eq!(ledger.recent().len(), 300);
    let next = ledger.save();
    assert_eq!(next.values.len(), 3);
    store.put(&next, 1);
    assert_eq!(store.open().unwrap(), before);
    assert_eq!(names(&store.history(&before)).len(), 400);
    assert!(
        !ledger.is_left_over(&old[0]),
        "the store still counts on it"
    );

    store.put(&next, 3);
    ledger.stored(next);
    assert!(ledger.is_left_over(&old[0]));
    let read = store.open().unwrap();
    assert!(read.is_left_over(&old[0]));
    assert_eq!(names(&store.history(&read)).len(), 300);
}

#[test]
fn only_old_pages_of_the_same_account_are_left_over() {
    let named = |name| {
        let mut ledger = begun(name);
        for _ in 0..3 {
            ledger.start_over(4, (0, fresh()));
        }
        let save = ledger.save();
        ledger.stored(save);
        ledger
    };
    let (ledger, other) = (named("a"), named("0:a"));
    for (key, of_first, of_other) in [
        ("orders:2:0:a", true, false),
        ("orders:2:0:0:a", false, true),
        ("orders:3:0:a", false, false),
        ("orders:4:0:a", false, false),
        ("orders:2:0", false, false),
        ("orders:x:0:a", false, false),
        ("pages:2:0:a", false, false),
        ("account:a", false, false),
    ] {
        assert_eq!(ledger.is_left_over(key), of_first, "{key}");
        assert_eq!(other.is_left_over(key), of_other, "{key}");
    }
}

#[test]
fn a_damaged_or_newer_account_is_an_error() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    buy(&mut ledger, 3, 200);
    save(&mut ledger, &mut store);
    let page = ledger.page_keys().next().unwrap();
    let mut change = |key: &str, at: usize, to: u8| {
        let value = store.0.get_mut(key).unwrap();
        value[at] = to;
        let page = read_page(store.0.get(&page).map(Vec::as_slice));
        (store.open().err(), page.err())
    };
    let account = Ledger::key("main");
    let (newer, damaged) = (Some(Unreadable::Newer), Some(Unreadable::Damaged));
    assert_eq!(change(&account, 0, 9), (newer, None));
    // One of the form from before says nothing of what this version needs to know.
    assert_eq!(change(&account, 0, 1), (damaged, None));
    assert_eq!(change(&account, 0, 2), (None, None));
    assert_eq!(change(&account, 60, 255), (damaged, None));
    assert_eq!(change(&page, 60, 255), (damaged, damaged));
    assert_eq!(change(&page, 0, 9), (damaged, newer));
    assert_eq!(read_page(None), Err(Unreadable::Damaged));
}

#[test]
fn what_is_stored_ends_where_it_should() {
    // One kind of value read as the other has bytes left, or too few.
    let ledger = opened();
    let save = ledger.save();
    let (_, account) = &save.values[0];
    assert_eq!(read_page(Some(account)), Err(Unreadable::Damaged));
    let page = super::write_page(&[]);
    let read = Ledger::open("main", MARKET, Ok::<_, ()>(Some(&page)));
    assert_eq!(read, Err(Unreadable::Damaged));
}

#[test]
fn new_costs_reach_the_account() {
    let mut ledger = opened();
    ledger.set_costs(Costs::new(10_000, 0).unwrap());
    buy(&mut ledger, 2, 1);
    assert_eq!(ledger.recent()[0].fee, 0.01);
}

#[test]
fn an_account_that_starts_over_with_nothing_resting_is_saved_and_has_all_its_pages() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    save(&mut ledger, &mut store);
    assert!(ledger.give_up_page().is_some());
    save(&mut ledger, &mut store);
    assert!(!ledger.needs_save());

    ledger.start_over(3, (0, fresh()));
    assert!(ledger.needs_save());
    see(&mut ledger, 4, 100.0);
    buy(&mut ledger, 5, 200);
    save(&mut ledger, &mut store);
    // The page that was given up was one of the old account.
    assert_eq!(ledger.page_keys().count(), 1);
    assert_eq!(names(&store.history(&ledger)).len(), 200);
}

#[test]
fn an_accounts_key_has_its_id() {
    // The stored accounts are found by it, so another form would lose them all.
    assert_eq!(Ledger::key("main"), "account:main");
    assert_eq!(Ledger::key("0:a"), "account:0:a");
}

/// Accounts are to be put together later, so what one is stands in its value and not only in its key.
#[test]
fn what_is_saved_says_which_account_it_is_and_what_it_began_with() {
    let mut ledger = opened();
    buy(&mut ledger, 2, 1);
    let save = ledger.save();
    let (_, value) = save.values.last().unwrap();
    assert_eq!(value[..4], 2_u32.to_le_bytes(), "the version");
    let mut from = Reader::new(value).unwrap();
    let texts = [(); 3].map(|()| from.text().unwrap());
    assert_eq!(texts, ["main", MARKET, "USD"]);
    let (market, costs) = (Market::read(&mut from), Costs::read(&mut from));
    assert_eq!(market, Ok(Market::new(2, 3, Some(0.01)).unwrap()));
    assert_eq!(costs, Ok(Costs::default()));
    // In steps of 0.01 times 0.001, before the coin was bought.
    let start = from.take().map(i128::from_le_bytes);
    assert_eq!(start, Ok(1_000_000_000));
    // The currency stays the one it began with, and is there after a restart.
    let read = Ledger::open("main", MARKET, Ok::<_, ()>(Some(value))).unwrap();
    assert_eq!(read.unwrap().title, title("main"));
}

#[test]
fn an_account_whose_name_is_too_long_never_begins() {
    let longest = Title {
        id: "i".repeat(MAX_NAME),
        market: "m".repeat(MAX_NAME),
        currency: "c".repeat(MAX_CURRENCY),
    };
    let begin = |title| Ledger::begin(title, Ok::<_, ()>(&[]), (0, fresh())).map(drop);
    assert_eq!(begin(longest.clone()), Ok(()));
    let parts: [fn(&mut Title) -> &mut String; 3] = [
        |title| &mut title.id,
        |title| &mut title.market,
        |title| &mut title.currency,
    ];
    for part in parts {
        let mut title = longest.clone();
        part(&mut title).push('x');
        assert_eq!(begin(title.clone()), Err(Unreadable::TooLong), "{title:?}");
    }
}

#[test]
fn an_account_of_another_market_or_id_is_an_error() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 1);
    save(&mut ledger, &mut store);
    let value = store.0.get("account:main").map(Vec::as_slice);
    let open = |id, market| Ledger::open(id, market, Ok::<_, ()>(value)).err();
    assert_eq!(open("main", MARKET), None);
    assert_eq!(open("main", "src.test:ETH/USD"), Some(Unreadable::Another));
    assert_eq!(open("other", MARKET), Some(Unreadable::Another));
}

#[test]
fn a_page_given_up_after_a_restart_is_saved() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    buy(&mut ledger, 3, 200);
    save(&mut ledger, &mut store);
    let mut read = store.open().unwrap();
    let key = read.give_up_page().unwrap();
    store.0.remove(&key);
    assert!(read.needs_save(), "or the store's account lists the page");
    save(&mut read, &mut store);
    let read = store.open().unwrap();
    assert!(!read.page_keys().any(|left| left == key));
    assert_eq!(store.history(&read).len(), 400 - PAGE);
}

/// Whoever reads them would otherwise go through pages without an end.
#[test]
fn numbers_of_pages_that_no_save_has_are_damaged() {
    let ledger = opened();
    let read = |[pages, given_up, newest_from]: [u64; 3]| {
        let mut to = super::Writer::new();
        ledger.title.write(&mut to);
        ledger.account.write(&mut to);
        for number in [0, pages, given_up, newest_from] {
            to.put(number.to_le_bytes());
        }
        Answer::write_all(&[], &mut to);
        let value = to.finish();
        let read = Ledger::open("main", MARKET, Ok::<_, ()>(Some(&*value)));
        read.map(|read| read.unwrap().page_keys().count())
    };
    let most = usize::try_from(MAX_PAGES).unwrap();
    assert_eq!(read([MAX_PAGES, 0, MAX_PAGES]), Ok(most));
    assert_eq!(read([40, 40 - MAX_PAGES, 0]), Ok(most));
    assert_eq!(read([3, 3, 3]), Ok(0));
    for numbers in [
        [MAX_PAGES + 1, 0, 0],
        [u64::MAX, 0, 0],
        [3, 4, 3],
        [3, 0, 4],
    ] {
        assert_eq!(read(numbers), Err(Unreadable::Damaged), "{numbers:?}");
    }
}

/// The pages to read after a restart are those of the last save, and never one that is gone.
#[test]
fn the_newest_pages_are_none_that_were_given_up_or_from_before_a_reset() {
    let (mut ledger, mut store) = (opened(), Store::default());
    let newest = |store: &Store| -> Vec<_> { store.open().unwrap().newest_page_keys().collect() };
    buy(&mut ledger, 2, 200);
    save(&mut ledger, &mut store);
    buy(&mut ledger, 3, 200);
    save(&mut ledger, &mut store);
    let pages: Vec<_> = ledger.page_keys().collect();
    assert_eq!(pages.len(), 3);
    assert_eq!(newest(&store), pages[1..]);

    for _ in &pages {
        assert!(ledger.give_up_page().is_some());
    }
    save(&mut ledger, &mut store);
    assert_eq!(newest(&store), [""; 0]);

    ledger.start_over(4, (0, fresh()));
    save(&mut ledger, &mut store);
    assert_eq!(newest(&store), [""; 0]);
    assert_eq!(store.open().unwrap(), ledger_after_a_gap(&ledger));
    assert_eq!(ledger.newest_from, 0);
}

#[test]
fn a_resting_order_is_saved_once() {
    let (mut ledger, mut store) = (opened(), Store::default());
    ledger.step(&Step {
        now: 2,
        hand_rows: vec![Row {
            time: 2,
            id: Some(0),
            quantity: Some(1.0),
            limit: Some(50.0),
            until: Some(UNTIL_CANCELLED),
            ..Row::default()
        }],
        ..Step::default()
    });
    assert!(ledger.needs_save());
    save(&mut ledger, &mut store);
    for (now, price) in [(3, 100.0), (4, 101.0)] {
        see(&mut ledger, now, price);
        assert!(!ledger.needs_save(), "a price alone at {now}");
    }
}

#[test]
fn an_account_that_starts_over_takes_no_row_a_second_time() {
    let row = |time, id| Row {
        time,
        id: Some(id),
        quantity: Some(1.0),
        limit: Some(50.0),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    };
    let rows = [row(2, 0), row(3, 0), row(3, 1)];
    for strategy in [true, false] {
        let mut ledger = opened();
        let send = |ledger: &mut Ledger, rows: &[Row]| {
            let before = ledger.untold.len();
            let (by_strategy, by_hand) = if strategy {
                (rows, &[][..])
            } else {
                (&[][..], rows)
            };
            ledger.step(&Step {
                now: 5,
                strategy_rows: by_strategy.to_vec(),
                hand_rows: by_hand.to_vec(),
                ..Step::default()
            });
            let new = ledger.untold[before..].iter();
            new.map(|answer| (answer.name.time, answer.name.id, answer.reason))
                .collect::<Vec<_>>()
        };
        send(&mut ledger, &rows);
        let before = ledger.untold.len();
        ledger.start_over(4, (0, fresh()));
        assert_eq!(ledger.untold.len() - before, 3, "each ended");
        // Also once it is saved and read.
        let mut read = ledger_after_a_gap(&ledger);
        for ledger in [&mut ledger, &mut read] {
            // Those of the last time are known, and one from before that is late.
            assert_eq!(send(ledger, &rows), [(2, 0, Some(Reason::Late))]);
            assert_eq!(send(ledger, &[row(3, 2)]), [(3, 2, None)]);
        }
    }
}

#[test]
fn an_account_that_starts_over_knows_the_prices() {
    let mut ledger = opened();
    ledger.start_over(2, (0, fresh()));
    // An order at the market can come at once, and waits for the next price.
    buy(&mut ledger, 3, 1);
    assert_eq!(ledger.recent()[0].price, Some(100.0));
}

#[test]
fn an_account_that_starts_over_knows_which_bar_is_shown() {
    let step = |ledger: &mut Ledger, now, bar: Option<i64>, rows: Vec<Row>| {
        let (price, before) = (Some(100.0), ledger.untold.len());
        let bar = bar.map(|time| Bar {
            time,
            open: price,
            high: price,
            low: price,
            close: price,
        });
        ledger.step(&Step {
            now,
            strategy_rows: rows.clone(),
            prices: bar.map_or(Prices::None, |bar| Prices::Live(vec![bar])),
            hand_rows: rows,
            ..Step::default()
        });
        let new = ledger.untold[before..].iter();
        new.map(|answer| (answer.name.strategy, answer.time, answer.reason))
            .collect::<Vec<_>>()
    };
    let mut ledger = opened();
    step(&mut ledger, 2, Some(10), vec![]);
    ledger.start_over(3, (0, fresh()));
    let one_bar = Row {
        time: 4,
        id: Some(0),
        quantity: Some(1.0),
        limit: Some(50.0),
        ..Row::default()
    };
    // A strategy's answer has the time of the bar, and one by hand that of the step.
    let placed = step(&mut ledger, 4, None, vec![one_bar]);
    assert_eq!(placed, [(true, 10, None), (false, 4, None)]);
    // Their one bar is the next.
    assert_eq!(step(&mut ledger, 5, Some(20), vec![]), []);
    let expired = Some(Reason::Expired);
    let ended = step(&mut ledger, 6, Some(30), vec![]);
    assert_eq!(ended, [(true, 30, expired), (false, 6, expired)]);
}

#[test]
fn an_account_that_starts_over_fills_at_no_price_from_before() {
    let bar = |time, close| Bar {
        time,
        open: Some(close),
        high: Some(close),
        low: Some(close),
        close: Some(close),
    };
    // The last bar again, one from before it, and the last one with a price that is new.
    for (seen, fills) in [(bar(11, 100.0), 0), (bar(10, 99.0), 0), (bar(11, 98.0), 1)] {
        let mut ledger = opened();
        ledger.step(&Step {
            prices: Prices::Live(vec![bar(11, 100.0)]),
            ..Step::default()
        });
        ledger.start_over(3, (0, fresh()));
        ledger.step(&Step {
            now: 4,
            hand_rows: vec![Row {
                time: 4,
                id: Some(0),
                quantity: Some(1.0),
                limit: Some(105.0),
                until: Some(UNTIL_CANCELLED),
                ..Row::default()
            }],
            ..Step::default()
        });
        ledger.step(&Step {
            now: 5,
            prices: Prices::Jump(seen),
            ..Step::default()
        });
        let filled = ledger.recent().iter().filter(|fill| fill.price.is_some());
        assert_eq!(filled.count(), fills, "{seen:?}");
    }
}

#[test]
fn an_error_of_the_store_is_never_a_new_account() {
    let opened = Ledger::open("main", MARKET, Err(()));
    assert_eq!(opened, Err(Unreadable::Failed));
    let begun = Ledger::begin(title("main"), Err(()), (0, fresh()));
    assert_eq!(begun, Err(Unreadable::Failed));
    // Only the store's word that nothing is there makes one.
    assert_eq!(Ledger::open("main", MARKET, Ok::<_, ()>(None)), Ok(None));
}

#[test]
fn pages_without_their_account_are_a_damaged_one() {
    let (mut ledger, mut store) = (opened(), Store::default());
    buy(&mut ledger, 2, 200);
    save(&mut ledger, &mut store);
    store.0.remove(&Ledger::key("main"));
    assert_eq!(store.open(), Err(Unreadable::Damaged));
    // Its own key says that there is one after all.
    let keys = [Ledger::key("main")];
    let found = Ledger::begin(title("main"), Ok::<_, ()>(&keys), (0, fresh()));
    assert_eq!(found, Err(Unreadable::Found));
    // What other accounts and other parts of the plugin keep is none of its pages.
    let keys = ["account:other", "orders:0:0:other", "orders:0:0:0:main"].map(str::to_owned);
    let begun = Ledger::begin(title("main"), Ok::<_, ()>(&keys), (0, fresh()));
    assert!(begun.is_ok());
}

#[test]
fn the_history_ends_after_its_newest_pages() {
    let (mut ledger, mut store) = (opened(), Store::default());
    let kept = usize::try_from(MAX_PAGES).unwrap();
    let mut left_over = Vec::new();
    for now in 2..32 {
        buy(&mut ledger, now, 100);
        let save = ledger.save();
        store.put(&save, usize::MAX);
        let before = ledger.page_keys().next();
        let told = ledger.stored(save).left_over;
        assert!(told.iter().all(|key| ledger.is_left_over(key)));
        // They are deleted only now, when the store no longer counts on them.
        assert!(told.is_empty() || before.as_ref() == told.first());
        for key in told {
            assert!(store.0.remove(&key).is_some(), "{key}");
            left_over.push(key);
        }
        assert!(ledger.page_keys().count() <= kept);
        assert!(!ledger.page_keys().any(|key| ledger.is_left_over(&key)));
        assert_eq!(store.open().unwrap(), ledger_after_a_gap(&ledger));
    }
    // 3,000 orders, of which the newest are there without a gap.
    let history = names(&store.history(&ledger));
    assert_eq!(history.len(), 3_000 - left_over.len() * PAGE);
    assert_eq!(history.last(), Some(&(31, 99)));
    assert_eq!(ledger.page_keys().count(), kept);
    assert_eq!(left_over.len(), 3_000 / PAGE - kept);
    assert_eq!(ledger.account().standing().position, 30.0);
}

#[test]
fn a_page_whose_deletion_was_cut_off_is_left_over_after_a_restart() {
    let (mut ledger, mut store) = (opened(), Store::default());
    for now in 2..32 {
        buy(&mut ledger, now, 100);
        save(&mut ledger, &mut store);
    }
    let read = store.open().unwrap();
    let left_over: Vec<_> = store.keys();
    let left_over = left_over.iter().filter(|key| read.is_left_over(key));
    assert_eq!(left_over.count(), 3_000 / PAGE - 16);
    assert!(!read.page_keys().any(|key| read.is_left_over(&key)));
}

#[test]
fn a_reset_goes_on_with_the_count_it_is_given() {
    let mut ledger = Ledger::begin(title("main"), Ok::<_, ()>(&[]), (3, fresh())).unwrap();
    assert_eq!(ledger.run(), 3);
    ledger.start_over(2, (5, fresh()));
    assert_eq!(ledger.run(), 5);
    // It only grows, or new pages would get the keys of old ones.
    ledger.start_over(2, (1, fresh()));
    assert_eq!(ledger.run(), 6);
}
