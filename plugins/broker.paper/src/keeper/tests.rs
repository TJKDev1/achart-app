//! Tests of the way to the account and of what is told, with a store that answers when the test
//! says.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use achart_sdk::host::ErrorKind;

use super::{BETWEEN_READS, Keeper, LONGEST_WAIT, Told, Update, WRITES, Wanted};
use crate::ledger::MAX_PAGES;
use crate::store::fake::{Ask, Fault, Shared};
use crate::{Bar, Costs, Ledger, Market, Prices, Reason, Row, Time, UNTIL_CANCELLED};

/// A keeper with the time of its last update and what it told since the last look.
struct Run {
    keeper: Keeper<Shared>,
    store: Shared,
    now: Time,
    market: Option<Market>,
}

/// One millisecond, as the updates of these tests are apart.
const STEP: Time = 1_000_000;

fn market() -> Market {
    Market::new(2, 3, Some(0.01)).unwrap()
}

fn wanted() -> Wanted {
    Wanted {
        name: "main".into(),
        market: "src.test:BTC/USD".into(),
        costs: Costs::default(),
        balance: 1_000.0,
        resets: 0,
    }
}

impl Run {
    fn new(store: &Shared) -> Self {
        Self::with(store, wanted())
    }

    fn with(store: &Shared, wanted: Wanted) -> Self {
        Self {
            keeper: Keeper::new(wanted, store.clone()),
            store: store.clone(),
            now: store.0.borrow().now.max(1_000 * STEP),
            market: Some(market()),
        }
    }

    /// With an account that saw a price of 100.
    fn opened(store: &Shared) -> Self {
        let mut run = Self::new(store);
        run.settle();
        assert!(run.price(100.0).refused.is_empty());
        run
    }

    fn update(&mut self, update: Update) -> Told {
        self.now += STEP;
        self.store.0.borrow_mut().updates += 1;
        self.store.0.borrow_mut().now = self.now;
        self.keeper.update(Update {
            now: self.now,
            market: self.market,
            newest: Some(bar(100.0)),
            ..update
        })
    }

    /// An update that only the store's answers caused.
    fn answers(&mut self) -> Told {
        self.update(Update::default())
    }

    /// Goes on until every answer was taken, and gives all that was told.
    fn settle(&mut self) -> Told {
        let mut all = Told::default();
        for _ in 0..4 {
            all.add(self.answers());
        }
        all
    }

    fn price(&mut self, price: f64) -> Told {
        self.update(Update {
            has_cause: true,
            prices: Prices::Live(vec![bar(price)]),
            ..Update::default()
        })
    }

    /// Sends `rows` by hand, with the name of each after the number of its place.
    fn send(&mut self, rows: &[Row]) -> Told {
        let time = self.now + STEP;
        let rows = rows.iter().zip(0..);
        self.update(Update {
            has_cause: true,
            hand_rows: rows
                .map(|(&row, id)| Row {
                    time,
                    id: row.id.or(Some(id)),
                    ..row
                })
                .collect(),
            ..Update::default()
        })
    }

    fn wait(&mut self, time: Time) {
        self.now += time;
    }

    fn ledger(&self) -> Option<Ledger> {
        let stored = self.store.0.borrow();
        let value = stored.values.get(&Ledger::key("main"))?;
        let wanted = wanted();
        Ledger::open(&wanted.name, &wanted.market, Ok::<_, ()>(Some(value))).unwrap()
    }

    /// The coins in the store.
    fn held(&self) -> f64 {
        self.ledger()
            .map_or(0.0, |ledger| ledger.account().standing().position)
    }
}

impl Told {
    fn add(&mut self, other: Self) {
        assert!(self.opened.is_none() || other.opened.is_none());
        self.opened = self.opened.take().or(other.opened);
        self.news.extend(other.news);
        self.refused.extend(other.refused);
    }

    /// The sizes that filled and the reasons that were given.
    fn sums(&self) -> (f64, Vec<Reason>) {
        let answers = || self.news.iter().flat_map(|news| &news.answers);
        let filled = answers().map(|answer| answer.quantity).sum();
        (
            filled,
            answers().filter_map(|answer| answer.reason).collect(),
        )
    }

    fn is_silent(&self) -> bool {
        self.opened.is_none() && self.news.is_empty() && self.refused.is_empty()
    }
}

fn bar(price: f64) -> Bar {
    Bar {
        time: 0,
        open: Some(price),
        high: Some(price),
        low: Some(price),
        close: Some(price),
    }
}

fn order(quantity: f64) -> Row {
    Row {
        quantity: Some(quantity),
        until: Some(UNTIL_CANCELLED),
        ..Row::default()
    }
}

fn limit(quantity: f64, limit: f64) -> Row {
    Row {
        limit: Some(limit),
        ..order(quantity)
    }
}

#[test]
fn a_new_account_opens_and_what_fills_is_there_after_a_restart() {
    let store = Shared::default();
    let mut run = Run::new(&store);
    assert!(run.answers().is_silent(), "the read is on its way");
    let opened = run.settle().opened.unwrap();
    assert_eq!((opened.standing.cash, opened.history.len()), (1_000.0, 0));
    assert_eq!(opened.market, market());

    run.price(100.0);
    run.send(&[order(2.0)]);
    let mut told = run.price(100.0);
    told.add(run.settle());
    assert_eq!(told.sums(), (2.0, vec![]));

    let opened = Run::new(&store).settle().opened.unwrap();
    assert_eq!(
        (opened.standing.position, opened.standing.cash),
        (2.0, 800.0)
    );
    let filled: Vec<_> = opened.history.iter().map(|fill| fill.quantity).collect();
    assert_eq!(filled, [2.0]);
}

#[test]
fn nothing_is_told_before_the_account_is_read_and_the_orders_wait() {
    let store = Shared::default();
    let mut run = Run::new(&store);
    store.be_slow(true);
    assert!(run.send(&[order(1.0)]).is_silent());
    for price in [100.0, 101.0] {
        assert!(run.price(price).is_silent());
    }
    store.be_slow(false);
    let mut told = run.settle();
    assert!(told.opened.is_some());
    told.add(run.price(100.0));
    told.add(run.settle());
    assert_eq!(told.sums(), (1.0, vec![]));
}

#[test]
fn an_order_that_waited_for_ten_seconds_is_late_and_a_cancel_never_is() {
    for (waited, reasons) in [
        (LONGEST_WAIT, vec![]),
        (LONGEST_WAIT + 1, vec![Reason::Late]),
    ] {
        let store = Shared::default();
        let mut run = Run::opened(&store);
        run.send(&[limit(1.0, 50.0)]);
        let name = run.now;
        run.settle();
        let cancel = Row {
            cancels: Some(name),
            ..Row::default()
        };

        let mut run = Run::new(&store);
        store.be_slow(true);
        run.send(&[cancel, limit(2.0, 50.0)]);
        store.be_slow(false);
        // The time of the next update counts.
        run.wait(waited - STEP);
        let mut told = run.settle();
        assert!(told.opened.take().is_some());
        let expected = [vec![Reason::Cancelled], reasons.clone()].concat();
        assert_eq!(told.sums().1, expected);
        let ledger = run.ledger().unwrap();
        assert_eq!(ledger.account().open_orders().len(), 1 - reasons.len());
    }
}

#[test]
fn a_new_account_waits_for_its_market_however_long_and_a_saved_one_doesnt() {
    let store = Shared::default();
    let mut run = Run::new(&store);
    run.market = None;
    for _ in 0..3 {
        assert!(run.settle().is_silent());
        run.wait(100 * LONGEST_WAIT);
        assert!(run.price(100.0).is_silent());
    }
    assert!(store.keys_now().is_empty());
    run.market = Some(market());
    assert!(run.answers().opened.is_some());
    run.send(&[limit(1.0, 50.0)]);
    run.settle();

    let mut run = Run::new(&store);
    run.market = None;
    let opened = run.settle().opened.unwrap();
    assert_eq!(opened.market, market());
}

#[test]
fn a_read_that_fails_writes_nothing_refuses_orders_and_is_tried_again() {
    for (ask, fault) in [
        (Ask::Get, Fault::AtOnce(ErrorKind::Failed)),
        (Ask::Get, Fault::Later(ErrorKind::Failed)),
        (Ask::Get, Fault::Later(ErrorKind::Malformed)),
        (Ask::Keys, Fault::AtOnce(ErrorKind::Failed)),
        (Ask::Keys, Fault::Later(ErrorKind::Failed)),
    ] {
        let store = Shared::default();
        if ask == Ask::Get {
            let mut run = Run::opened(&store);
            run.send(&[order(1.0)]);
            run.price(100.0);
            run.settle();
            store.asked(Ask::Set);
        }
        let mut run = Run::new(&store);
        store.wrong(ask, fault, 1);
        let mut told = run.settle();
        assert!(told.opened.is_none());
        let cancel = Row {
            cancels: Some(5),
            ..Row::default()
        };
        told.add(run.send(&[order(1.0), cancel]));
        let refused: Vec<_> = told.refused.iter().map(|sent| sent.row.quantity).collect();
        assert_eq!(refused, [Some(1.0)], "{ask:?} {fault:?}");
        assert!(told.news.is_empty());
        assert_eq!(store.asked(Ask::Set), 0);

        // Not before some seconds went by, and not because of an answer.
        store.asked(Ask::Get);
        assert!(run.price(100.0).is_silent());
        run.wait(BETWEEN_READS);
        assert!(run.answers().is_silent());
        assert_eq!(store.asked(Ask::Get), 0);
        run.price(100.0);
        let opened = run.settle().opened.unwrap();
        let held = if ask == Ask::Get { 1.0 } else { 0.0 };
        assert_eq!(opened.standing.position, held);
    }
}

#[test]
fn a_store_that_isnt_allowed_is_asked_once() {
    let store = Shared::default();
    store.wrong(Ask::Get, Fault::AtOnce(ErrorKind::Denied), 1);
    let mut run = Run::new(&store);
    run.settle();
    for _ in 0..3 {
        run.wait(BETWEEN_READS);
        assert_eq!(run.send(&[order(1.0)]).refused.len(), 1);
    }
    assert_eq!(store.asked(Ask::Get), 1);
}

#[test]
fn a_damaged_account_and_pages_without_one_are_left_alone() {
    for (key, value) in [
        ("account:main", b"no account".to_vec()),
        ("orders:0:3:main", vec![]),
    ] {
        let store = Shared::default();
        store.0.borrow_mut().values.insert(key.into(), value);
        let mut run = Run::new(&store);
        for _ in 0..3 {
            let mut told = run.settle();
            told.add(run.send(&[order(1.0)]));
            told.add(run.settle());
            assert!(told.opened.is_none(), "{key}");
            assert_eq!(told.refused.len(), 1);
            run.wait(BETWEEN_READS);
        }
        assert_eq!(store.asked(Ask::Set), 0);
        assert!(store.asked(Ask::Get) > 1, "it could be there the next time");
    }
}

#[test]
fn nothing_is_told_before_it_is_saved() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    store.be_slow(true);
    run.send(&[order(1.0)]);
    let mut told = run.price(100.0);
    told.add(run.send(&[limit(1.0, 50.0)]));
    told.add(run.price(101.0));
    assert!(told.is_silent());
    store.be_slow(false);
    let first = run.answers();
    assert_eq!(first.sums(), (0.0, vec![]), "it was placed");
    // What came while that was on its way is in the next one.
    assert_eq!(run.settle().sums().0, 1.0);
    assert_eq!(run.held(), 1.0);
}

#[test]
fn a_write_that_fails_is_tried_again_before_anything_is_told() {
    for fault in [
        Fault::Later(ErrorKind::Failed),
        Fault::AtOnce(ErrorKind::Failed),
        Fault::Lies,
    ] {
        let store = Shared::default();
        let mut run = Run::opened(&store);
        store.wrong(Ask::Set, fault, WRITES - 1);
        store.asked(Ask::Set);
        let mut told = run.send(&[order(1.0)]);
        told.add(run.settle());
        assert_eq!(told.news.len(), 1, "{fault:?}");
        assert_eq!(store.asked(Ask::Set), usize::try_from(WRITES).unwrap());
        assert_eq!(run.price(100.0).refused, []);
        assert_eq!(run.settle().sums().0, 1.0);
    }
}

/// An account that holds a coin and whose saves of an order for another and of a cancel went wrong,
/// after which it is read again. Gives what was told since, and how many orders rest in the store.
fn after_lost_saves(fault: Fault) -> (Run, Told) {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.send(&[order(1.0), limit(1.0, 50.0)]);
    let name = run.now;
    run.price(100.0);
    run.settle();

    store.wrong(Ask::Set, fault, WRITES);
    let cancel = Row {
        id: Some(1),
        cancels: Some(name),
        ..Row::default()
    };
    let mut told = run.send(&[limit(2.0, 60.0), cancel]);
    told.add(run.settle());
    assert!(told.is_silent(), "nobody knows yet: {told:?}");
    // A new one is refused meanwhile, as there is no account.
    told.add(run.send(&[order(3.0)]));
    assert_eq!(told.refused.len(), 1);
    run.wait(BETWEEN_READS);
    told.add(run.price(100.0));
    told.add(run.settle());
    (run, told)
}

#[test]
fn what_a_lost_save_had_is_refused_and_its_cancels_are_done_again() {
    for fault in [
        Fault::Later(ErrorKind::Failed),
        Fault::AtOnce(ErrorKind::Failed),
    ] {
        let (run, told) = after_lost_saves(fault);
        let refused: Vec<_> = told.refused.iter().map(|sent| sent.row.quantity).collect();
        assert_eq!(refused, [Some(3.0), Some(2.0)], "{fault:?}");
        assert_eq!(told.opened.as_ref().unwrap().standing.position, 1.0);
        assert_eq!(told.sums(), (0.0, vec![Reason::Cancelled]));
        assert_eq!(run.ledger().unwrap().account().open_orders(), []);
    }
}

#[test]
fn a_save_that_arrived_although_the_store_said_no_is_found() {
    let (run, told) = after_lost_saves(Fault::Lies);
    let refused: Vec<_> = told.refused.iter().map(|sent| sent.row.quantity).collect();
    assert_eq!(refused, [Some(3.0)], "the order for 2 rests");
    let opened = told.opened.as_ref().unwrap();
    let history = opened.history.iter().filter_map(|answer| answer.reason);
    assert_eq!(history.collect::<Vec<_>>(), [Reason::Cancelled]);
    assert_eq!(opened.open_orders.len(), 1);
    assert_eq!(opened.open_orders[0].remaining, 2.0);
    assert_eq!(run.ledger().unwrap().account().open_orders().len(), 1);
}

#[test]
fn a_strategy_that_started_over_in_a_lost_save_still_did() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    let by_strategy = |rows| Update {
        has_cause: true,
        strategy_rows: rows,
        ..Update::default()
    };
    let row = Row {
        id: Some(0),
        ..limit(1.0, 50.0)
    };
    run.update(by_strategy(vec![row]));
    run.settle();
    store.wrong(Ask::Set, Fault::Later(ErrorKind::Failed), WRITES);
    run.update(Update {
        strategy_reset: true,
        ..by_strategy(vec![])
    });
    run.settle();
    assert_eq!(run.ledger().unwrap().account().open_orders().len(), 1);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    assert_eq!(run.settle().sums().1, [Reason::Reset]);
}

#[test]
fn what_a_strategy_sent_before_it_started_over_opens_nothing() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.send(&[order(1.0)]);
    run.price(100.0);
    run.settle();

    let mut run = Run::new(&store);
    store.be_slow(true);
    let row = |id, row| Row {
        id: Some(id),
        ..row
    };
    run.update(Update {
        has_cause: true,
        strategy_rows: vec![row(0, limit(1.0, 50.0)), row(1, limit(-1.0, 150.0))],
        hand_rows: vec![Row {
            time: run.now + STEP,
            ..row(2, limit(1.0, 40.0))
        }],
        ..Update::default()
    });
    run.update(Update {
        has_cause: true,
        strategy_reset: true,
        ..Update::default()
    });
    store.be_slow(false);
    run.settle();
    let open = run.ledger().unwrap().account().open_orders();
    let left: Vec<_> = open
        .iter()
        .map(|order| (order.name.strategy, order.name.id))
        .collect();
    assert_eq!(left, [(true, 1), (false, 2)]);
}

#[test]
fn a_reset_starts_once_and_is_told_once_it_is_saved() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.send(&[order(1.0), limit(1.0, 50.0)]);
    run.price(100.0);
    run.settle();

    let reset = || Wanted {
        resets: 1,
        balance: 500.0,
        ..wanted()
    };
    let mut run = Run::with(&store, reset());
    store.wrong(Ask::Set, Fault::Later(ErrorKind::Failed), 1);
    let told = run.settle();
    let opened = told.opened.as_ref().unwrap();
    assert_eq!(
        (opened.standing.position, opened.standing.cash),
        (0.0, 500.0)
    );
    assert_eq!(told.sums().1, [Reason::Reset]);
    assert_eq!(run.held(), 0.0);

    // The next start finds it done, and a lower number does nothing.
    run.send(&[order(1.0)]);
    run.price(100.0);
    run.settle();
    for resets in [1, 0] {
        let wanted = Wanted { resets, ..reset() };
        let opened = Run::with(&store, wanted).settle().opened.unwrap();
        assert_eq!(opened.standing.position, 1.0);
    }
    // Nor does a new account start over at once.
    let mut run = Run::with(&Shared::default(), reset());
    assert!(run.settle().news.is_empty());
}

#[test]
fn a_store_without_room_loses_old_pages_and_then_the_order() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    let fill = |run: &mut Run, times: i64| {
        for _ in 0..times {
            run.send(&vec![order(0.01); 100]);
            run.price(1.0);
            run.settle();
        }
    };
    fill(&mut run, 4);
    assert_eq!(run.held(), 4.0);
    let pages = store.keys_now().len();
    assert_eq!(pages, 4, "three pages and the account");
    let room: usize = store.0.borrow().values.values().map(Vec::len).sum();
    store.0.borrow_mut().room = Some(room);
    fill(&mut run, 3);
    assert_eq!(run.held(), 7.0, "all of them were bought");
    assert!(store.keys_now().len() <= pages, "old pages went");

    store.0.borrow_mut().room = Some(10);
    let mut told = run.send(&[order(0.01)]);
    told.add(run.settle());
    assert!(told.news.is_empty());
    store.0.borrow_mut().room = None;
    run.wait(BETWEEN_READS);
    run.price(1.0);
    assert_eq!(run.settle().refused.len(), 1);
}

#[test]
fn old_pages_are_deleted_once_the_account_is_saved_without_them() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    for _ in 0..25 {
        run.send(&vec![order(0.01); 100]);
        run.price(1.0);
        run.settle();
    }
    let kept = usize::try_from(MAX_PAGES).unwrap();
    assert_eq!(store.keys_now().len(), kept + 1);
    assert_eq!(store.asked(Ask::Delete), 2_500 / 128 - kept);
}

#[test]
fn a_price_alone_saves_nothing() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    store.asked(Ask::Set);
    for price in [100.0, 101.0, 99.0] {
        assert!(run.price(price).is_silent());
    }
    assert_eq!(store.asked(Ask::Set), 0);
}
