//! Tests of the way to the account and of what is told, with a store that answers when the test
//! says.
#![expect(clippy::float_cmp, reason = "amounts on a step are exact")]

use achart_sdk::host::ErrorKind;
use achart_sdk::host::source::ConnectionState;

use super::{
    BETWEEN_CHECKS, BETWEEN_READS, DELETES, Keeper, LONGEST_WAIT, Told, Update, WRITES, Wanted,
};
use crate::ledger::{MAX_PAGES, PAGE};
use crate::store::Pending;
use crate::store::fake::{Ask, Fault, Shared};
use crate::{Bar, Costs, Ledger, Market, Prices, Reason, Row, Time, UNTIL_CANCELLED};

mod random;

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
        id: "main".into(),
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

    /// Goes on until the account is told, and has `check` look at each update before that.
    fn open(&mut self, check: impl Fn()) {
        for _ in 0..20 {
            if self.answers().opened.is_some() {
                return;
            }
            check();
        }
        panic!("no account after 20 updates");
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

    /// Buys and fills `count` times.
    fn buy(&mut self, count: usize) {
        self.send(&vec![order(0.01); count]);
        self.price(1.0);
        self.settle();
    }

    fn wait(&mut self, time: Time) {
        self.now += time;
    }

    fn ledger(&self) -> Option<Ledger> {
        let stored = self.store.0.borrow();
        let value = stored.values.get(&Ledger::key("main"))?;
        let wanted = wanted();
        Ledger::open(&wanted.id, &wanted.market, Ok::<_, ()>(Some(value))).unwrap()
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
        self.in_use.extend(other.in_use);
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
        let refused = self.refused.is_empty() && self.in_use.is_empty();
        self.opened.is_none() && self.news.is_empty() && refused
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

/// What the last save before a restart had was never told, and it can have moved the fill to a page.
#[test]
fn a_fill_that_was_saved_and_not_told_is_told_after_the_restart() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(PAGE - 1);
    run.send(&[order(2.0)]);
    let name = run.now;
    run.settle();
    assert!(run.price(1.0).is_silent());
    assert!(
        run.answers().is_silent(),
        "the page is there, and the account follows"
    );
    assert_eq!(run.ledger().unwrap().recent(), [], "all of them are on it");

    let mut run = Run::new(&store);
    let opened = run.settle().opened.unwrap();
    assert_eq!(opened.standing.position, 3.27);
    assert_eq!(opened.history.len(), PAGE);
    let last = opened.history.last().unwrap();
    assert_eq!((last.name.time, last.quantity), (name, 2.0));

    // The page is told in front of what came after it.
    run.buy(3);
    let history = Run::new(&store).settle().opened.unwrap().history;
    assert_eq!(history.len(), PAGE + 3);
    assert_eq!(history[PAGE - 1], *last);
    assert!(history.is_sorted_by_key(|answer| answer.time));
}

/// One save can fill more than one page, and all of them are told after a restart. What was told
/// before that isn't read again, but for the newest page.
#[test]
fn all_pages_of_a_save_that_was_not_told_are_told_after_the_restart() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(PAGE);
    run.buy(100);
    run.send(&vec![order(0.01); 190]);
    run.settle();
    // The save of all 190 arrives, and the app ends before the store says so.
    assert!(run.price(1.0).is_silent());
    for _ in 0..2 {
        assert!(run.answers().is_silent(), "two pages, then the account");
    }
    assert_eq!(run.ledger().unwrap().page_keys().count(), 3);

    let opened = Run::new(&store).settle().opened.unwrap();
    assert_eq!(opened.standing.position, 4.18);
    assert_eq!(opened.history.len(), 100 + 190);
    assert!(opened.history.is_sorted_by_key(|answer| answer.time));

    // After another save only the newest page is read.
    let mut run = Run::opened(&store);
    run.buy(1);
    let history = Run::new(&store).settle().opened.unwrap().history;
    assert_eq!(history.len(), 100 + 190 + 1 - PAGE);
}

#[test]
fn an_account_waits_for_the_page_of_its_history_but_not_for_a_damaged_one() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(PAGE + 5);
    let page = run.ledger().unwrap().page_keys().next().unwrap();

    // The account is read, and the store fails with the page.
    for fault in [
        Fault::Later(ErrorKind::Failed),
        Fault::AtOnce(ErrorKind::Failed),
    ] {
        let mut run = Run::new(&store);
        run.answers();
        store.wrong(Ask::Get, fault, 1);
        let mut told = run.settle();
        told.add(run.send(&[order(1.0)]));
        assert!(told.opened.is_none());
        assert_eq!(told.refused.len(), 1);
        run.wait(BETWEEN_READS);
        run.price(1.0);
        assert_eq!(run.settle().opened.unwrap().history.len(), PAGE + 5);
    }

    for damaged in [Some(vec![1, 2, 3]), None] {
        let mut stored = store.0.borrow_mut();
        stored.values.remove(&page);
        stored
            .values
            .extend(damaged.map(|value| (page.clone(), value)));
        drop(stored);
        let opened = Run::new(&store).settle().opened.unwrap();
        assert_eq!(opened.history.len(), 5);
        assert_eq!(opened.standing.position, 1.33);
    }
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
        // The account is claimed, and only the read is on its way.
        run.answers();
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
    assert!(run.settle().opened.is_some());
    run.send(&[limit(1.0, 50.0)]);
    run.settle();

    let mut run = Run::new(&store);
    run.market = None;
    let opened = run.settle().opened.unwrap();
    assert_eq!(opened.market, market());
}

#[test]
fn an_order_waits_ten_seconds_for_an_account_that_cant_begin() {
    let store = Shared::default();
    let mut run = Run::new(&store);
    run.market = None;
    run.settle();
    let cancel = Row {
        cancels: Some(5),
        ..Row::default()
    };
    assert!(run.send(&[order(1.0), cancel]).is_silent());
    let sent = run.now;
    run.wait(LONGEST_WAIT - STEP);
    assert!(run.price(100.0).is_silent());
    assert_eq!(run.now - sent, LONGEST_WAIT);
    // One that came since goes on waiting.
    assert_eq!(run.send(&[order(2.0)]).refused[0].row.quantity, Some(1.0));
    assert!(run.price(100.0).is_silent(), "it is answered once");
    run.market = Some(market());
    let mut told = run.settle();
    assert!(told.opened.is_some());
    told.add(run.price(100.0));
    told.add(run.settle());
    assert_eq!(told.sums(), (2.0, vec![]));
    assert!(told.refused.is_empty());
}

/// Two nodes can have the same account. What one saved while the other looked is never written over.
#[test]
fn an_account_that_was_saved_meanwhile_is_read_and_not_begun_again() {
    // The other one saves either before the store lists its keys or long before the market is known.
    for is_known in [true, false] {
        let store = Shared::default();
        let mut run = Run::new(&store);
        run.market = run.market.filter(|_| is_known);
        run.answers();
        if !is_known {
            run.settle();
        }
        let mut other = Run::opened(&store);
        other.buy(1);
        run.now = other.now;
        run.market = Some(market());
        let mut told = run.settle();
        told.add(run.send(&[order(1.0)]));
        assert_eq!((told.opened.is_none(), told.refused.len()), (true, 1));
        run.wait(BETWEEN_READS);
        run.price(1.0);
        let opened = run.settle().opened.unwrap();
        assert_eq!(opened.standing.position, 0.01);
        assert_eq!(run.held(), 0.01);
    }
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

/// As with the workspace open in two windows, or in two running copies of the app.
#[test]
fn an_account_that_another_node_has_is_neither_read_nor_written() {
    let store = Shared::default();
    let mut first = Run::opened(&store);
    first.send(&[order(1.0)]);
    first.price(100.0);
    first.settle();
    let kept = store.0.borrow().values.clone();

    store.another_has("main", true);
    let mut second = Run::new(&store);
    let mut told = second.settle();
    let cancel = Row {
        cancels: Some(5),
        ..Row::default()
    };
    told.add(second.send(&[order(2.0), cancel]));
    let refused: Vec<_> = told.in_use.iter().map(|sent| sent.row.quantity).collect();
    assert_eq!(refused, [Some(2.0)]);
    assert!(told.refused.is_empty() && told.opened.is_none());

    // Five seconds after the no it asks again, and not before.
    let mut third = Run::new(&store);
    third.answers();
    store.asked(Ask::Claim);
    third.wait(BETWEEN_READS - 2 * STEP);
    third.price(100.0);
    assert_eq!(store.asked(Ask::Claim), 0);
    third.price(100.0);
    assert_eq!(store.asked(Ask::Claim), 1);

    // It asks again after some seconds, and not because of an answer.
    store.asked(Ask::Claim);
    second.price(100.0);
    second.wait(BETWEEN_READS);
    second.settle();
    assert_eq!(store.asked(Ask::Claim), 0);
    second.price(100.0);
    second.settle();
    assert_eq!(store.asked(Ask::Claim), 1);
    second.wait(BETWEEN_READS);
    // The other one still has it, which is known once the answer is there.
    let mut told = second.send(&[order(3.0)]);
    assert!(told.is_silent());
    told.add(second.settle());
    assert_eq!((told.in_use.len(), told.refused.len()), (1, 0));
    assert_eq!(store.0.borrow().values, kept);

    // The other one is gone. What it had is read, and isn't taken for a new account.
    store.another_has("main", false);
    second.wait(BETWEEN_READS);
    second.price(100.0);
    let opened = second.settle().opened.unwrap();
    assert_eq!(opened.standing.position, 1.0);
}

/// The other window closed, and the next that happens is that the user cancels what rests.
#[test]
fn a_cancel_that_brings_the_next_claim_waits_for_its_answer() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.send(&[limit(1.0, 50.0)]);
    let name = run.now;
    run.settle();
    let cancel = Row {
        id: Some(0),
        cancels: Some(name),
        ..Row::default()
    };
    for has_closed in [false, true] {
        store.another_has("main", true);
        let mut run = Run::new(&store);
        run.settle();
        assert_eq!(run.keeper.reported, Some(ConnectionState::Offline));
        store.another_has("main", !has_closed);
        run.wait(BETWEEN_READS);
        let mut told = run.send(&[order(2.0), cancel]);
        assert!(told.is_silent());
        told.add(run.settle());
        if has_closed {
            assert!(told.in_use.is_empty() && told.refused.is_empty());
            assert_eq!(told.opened.unwrap().open_orders.len(), 1);
            assert_eq!(
                told.news.last().unwrap().open_orders.len(),
                1,
                "the new one"
            );
        } else {
            assert_eq!(told.in_use.len(), 1);
            assert_eq!(run.ledger().unwrap().account().open_orders().len(), 1);
        }
        let open = run.ledger().unwrap().account().open_orders();
        assert_eq!(open[0].name.time == name, !has_closed);
    }
}

/// Each market's account is claimed by a name of its own.
#[test]
fn an_account_opens_while_another_node_has_the_one_of_another_market() {
    let store = Shared::default();
    store.another_has("other", true);
    Run::opened(&store).buy(1);
    let other = Wanted {
        id: "other".into(),
        ..wanted()
    };
    assert!(Run::with(&store, other).settle().opened.is_none());
}

/// The host says yes each time while the name is the node's own.
#[test]
fn an_open_account_is_claimed_again_now_and_then() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    let start = store.0.borrow().now;
    store.asked(Ask::Claim);
    store.0.borrow_mut().reports.clear();
    let until = |run: &mut Run, time| run.now = time - STEP;
    // The account was claimed before the first update, and that heard it.
    let heard = 1_001 * STEP;
    assert!(start > heard);
    until(&mut run, heard + BETWEEN_CHECKS - STEP);
    run.price(100.0);
    assert_eq!(store.asked(Ask::Claim), 0);
    // The order that comes in the same update is saved once the answer is there.
    store.asked(Ask::Set);
    let told = run.send(&[order(1.0)]);
    assert_eq!((store.asked(Ask::Claim), store.asked(Ask::Set)), (1, 0));
    assert!(told.is_silent());
    run.price(100.0);
    assert_eq!(run.settle().sums().0, 1.0);
    assert_eq!(run.held(), 1.0);
    assert_eq!(store.asked(Ask::Claim), 0);

    // Ten seconds after the last answer it goes on, also if the clock was set back.
    run.wait(BETWEEN_CHECKS);
    run.settle();
    assert_eq!(store.asked(Ask::Claim), 1);
    run.wait(-3 * BETWEEN_CHECKS);
    run.settle();
    assert_eq!(store.asked(Ask::Claim), 1);
    assert_eq!(store.0.borrow().reports, [], "it was there all the time");
}

/// What another node has of the account: 0.03 bought, and a buy that rests.
fn of_another() -> Vec<(String, Vec<u8>)> {
    let store = Shared::default();
    let mut other = Run::opened(&store);
    other.buy(3);
    other.update(Update {
        has_cause: true,
        strategy_rows: vec![Row {
            time: 7,
            id: Some(7),
            ..limit(1.0, 0.5)
        }],
        ..Update::default()
    });
    other.settle();
    store.0.borrow().values.clone().into_iter().collect()
}

/// It can go to another process after a save-as whose lock failed (engine ADR 0021).
#[test]
fn an_open_account_that_another_node_got_is_given_up_with_what_wasnt_saved() {
    use ConnectionState::{Connected, Connecting, Offline};
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(1);
    store.0.borrow_mut().reports.clear();
    store.another_has("main", true);
    store.0.borrow_mut().values.extend(of_another());
    let kept = store.0.borrow().values.clone();
    run.wait(BETWEEN_CHECKS);
    store.be_slow(true);
    // Neither what came before the answer nor what comes with it is ever saved.
    let mut told = run.send(&[order(1.0)]);
    told.add(run.price(1.0));
    assert!(told.is_silent());
    store.be_slow(false);
    let cancel = Row {
        id: Some(7),
        cancels: Some(7),
        strategy: true,
        ..Row::default()
    };
    let told = run.send(&[order(2.0), cancel]);
    let sizes: Vec<_> = told.in_use.iter().map(|sent| sent.row.quantity).collect();
    assert_eq!(sizes, [Some(1.0), Some(2.0)]);
    assert!(told.refused.is_empty() && told.news.is_empty());
    assert_eq!(store.0.borrow().reports, [Offline]);

    // It goes on asking, and what the user and the strategy want meanwhile comes to nothing.
    for _ in 0..3 {
        run.wait(BETWEEN_READS);
        let mut told = run.send(&[order(3.0), cancel]);
        told.add(run.update(Update {
            has_cause: true,
            strategy_reset: true,
            ..Update::default()
        }));
        told.add(run.settle());
        assert_eq!((told.in_use.len(), told.news.len()), (1, 0));
    }
    assert!(store.asked(Ask::Claim) >= 3);
    assert_eq!(store.0.borrow().values, kept);

    store.another_has("main", false);
    run.wait(BETWEEN_READS);
    run.price(1.0);
    let opened = run.settle().opened.unwrap();
    assert_eq!(opened.standing.position, 0.03, "it is read anew");
    let open: Vec<_> = opened.open_orders.iter().map(|it| it.name.id).collect();
    assert_eq!(open, [7], "the order of the other node still rests");
    assert_eq!(store.0.borrow().values, kept);
    let reports = std::mem::take(&mut store.0.borrow_mut().reports);
    assert_eq!(reports, [Offline, Connecting, Connected]);
    run.buy(1);
    assert_eq!(run.held(), 0.04);
}

/// Its save failed, so nobody knew what the store had when another node got the account.
#[test]
fn what_was_in_doubt_ends_no_order_once_another_node_had_the_account() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    let time = run.now + STEP;
    let strategy_rows = vec![Row {
        time,
        id: Some(7),
        ..limit(0.01, 0.5)
    }];
    run.update(Update {
        has_cause: true,
        strategy_rows,
        ..Update::default()
    });
    let by_hand = run.now + STEP;
    run.send(&[limit(0.01, 0.5), limit(0.01, 0.6)]);
    run.settle();
    let cancel = |id| Row {
        id: Some(id),
        cancels: Some(by_hand),
        ..Row::default()
    };
    store.be_slow(true);
    store.wrong(Ask::Set, Fault::Later(ErrorKind::Failed), WRITES);
    run.update(Update {
        has_cause: true,
        strategy_reset: true,
        hand_rows: vec![cancel(0)],
        ..Update::default()
    });
    // This one comes while that save is on its way.
    run.send(&[cancel(1)]);
    store.be_slow(false);
    run.settle();
    assert_eq!(run.keeper.reported, Some(ConnectionState::Error));
    store.another_has("main", true);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    run.settle();
    assert_eq!(run.keeper.reported, Some(ConnectionState::Offline));
    store.another_has("main", false);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    let told = run.settle();
    assert_eq!(told.opened.unwrap().open_orders.len(), 3);
    assert!(told.news.is_empty());
}

/// The save arrived although the store said no, and another node went on with the account after that.
#[test]
fn an_order_in_doubt_that_the_account_has_after_all_isnt_refused() {
    // One rests, and one ended at once. The last is in a page by the time the account is read.
    for (doubted, resting, others) in [
        (limit(1.0, 0.5), 1, 1),
        (order(0.001), 0, 1),
        (order(0.001), 0, PAGE),
    ] {
        let store = Shared::default();
        let mut run = Run::opened(&store);
        store.wrong(Ask::Set, Fault::Lies, WRITES);
        let mut told = run.send(&[doubted]);
        // This one comes after the save, which never had it.
        store.be_slow(true);
        told.add(run.send(&[order(2.0)]));
        store.be_slow(false);
        told.add(run.settle());
        assert_eq!(run.keeper.reported, Some(ConnectionState::Error));
        assert!(told.is_silent(), "nobody knows yet: {told:?}");

        let mut other = Run::new(&store);
        other.settle();
        other.buy(others);

        run.wait(BETWEEN_READS);
        run.price(100.0);
        let told = run.settle();
        let refused: Vec<_> = told.refused.iter().map(|sent| sent.row.quantity).collect();
        assert_eq!(refused, [Some(2.0)]);
        let opened = told.opened.unwrap();
        assert_eq!(opened.open_orders.len(), resting);
        let stored = run.ledger().unwrap();
        assert_eq!(opened.standing, stored.account().standing());
        assert!(opened.standing.position > 0.0);
    }
}

/// The other node may have deleted them, or have pages of the same name.
#[test]
fn old_pages_from_before_a_loss_are_looked_for_again() {
    let store = Shared::default();
    let started_over = || Wanted {
        resets: 1,
        ..wanted()
    };
    Run::with(&store, started_over()).settle();
    let pages = (0..12).map(|page| (format!("orders:0:{page}:main"), Vec::new()));
    store.0.borrow_mut().values.extend(pages);
    let mut run = Run::with(&store, started_over());
    run.open(|| ());
    run.answers();
    assert_eq!(store.asked(Ask::Delete), DELETES);
    store.another_has("main", true);
    run.wait(BETWEEN_CHECKS);
    run.price(100.0);
    run.settle();
    store
        .0
        .borrow_mut()
        .values
        .retain(|key, _| !key.starts_with("orders:"));
    store.another_has("main", false);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    assert!(run.settle().opened.is_some());
    assert_eq!(store.asked(Ask::Delete), 0);
}

/// They may be the other node's by the time the answer is there.
#[test]
fn no_old_page_is_deleted_before_the_answer_to_a_claim() {
    let store = Shared::default();
    let started_over = || Wanted {
        resets: 1,
        ..wanted()
    };
    Run::with(&store, started_over()).settle();
    let pages = (0..12).map(|page| (format!("orders:0:{page}:main"), Vec::new()));
    store.0.borrow_mut().values.extend(pages);
    let mut run = Run::with(&store, started_over());
    run.open(|| ());
    run.answers();
    assert_eq!(store.asked(Ask::Delete), DELETES);
    run.wait(BETWEEN_CHECKS);
    run.price(100.0);
    assert_eq!(store.asked(Ask::Delete), 0);
    run.answers();
    assert_eq!(store.asked(Ask::Delete), DELETES);
}

/// A new account can wait for its market for hours after it was claimed.
#[test]
fn a_new_account_isnt_saved_where_another_node_has_it_by_then() {
    let store = Shared::default();
    let mut run = Run::new(&store);
    run.market = None;
    run.settle();
    store.another_has("main", true);
    run.wait(BETWEEN_CHECKS);
    run.market = Some(market());
    let told = run.settle();
    assert!(told.opened.is_none());
    assert_eq!(run.send(&[order(1.0)]).in_use.len(), 1);
    assert_eq!(store.asked(Ask::Set), 0);
    store.another_has("main", false);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    assert!(run.settle().opened.is_some());
}

/// Nobody can say whose it is then, so the node doesn't go on writing it.
#[test]
fn an_open_account_that_cant_be_claimed_again_is_read_anew() {
    use ConnectionState::{Connected, Error};
    for fault in [
        Fault::AtOnce(ErrorKind::Failed),
        Fault::Later(ErrorKind::Failed),
    ] {
        let store = Shared::default();
        let mut run = Run::opened(&store);
        run.buy(1);
        let rests = run.now + STEP;
        run.send(&[limit(0.01, 0.5)]);
        run.settle();
        store.0.borrow_mut().reports.clear();
        store.wrong(Ask::Claim, fault, 1);
        run.wait(BETWEEN_CHECKS);
        let cancel = Row {
            cancels: Some(rests),
            ..Row::default()
        };
        store.asked(Ask::Set);
        let mut told = run.send(&[cancel, order(1.0)]);
        told.add(run.settle());
        assert_eq!((told.refused.len(), told.in_use.len()), (1, 0));
        assert_eq!(store.asked(Ask::Set), 0);
        run.wait(BETWEEN_READS);
        run.price(1.0);
        let told = run.settle();
        assert_eq!(told.opened.unwrap().open_orders.len(), 1);
        // Nobody else is said to have it, so the cancel holds.
        assert_eq!(told.news.last().unwrap().open_orders, []);
        assert_eq!(run.held(), 0.01);
        assert_eq!(store.0.borrow().reports, [Error, Connected], "{fault:?}");
    }
}

/// Else nobody would know whether it arrived.
#[test]
fn a_save_on_its_way_is_waited_for_before_the_next_claim() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    store.asked(Ask::Claim);
    store.be_slow(true);
    run.send(&[limit(0.01, 0.5)]);
    store.another_has("main", true);
    run.wait(BETWEEN_CHECKS);
    run.settle();
    assert_eq!(store.asked(Ask::Claim), 0);
    store.be_slow(false);
    let told = run.settle();
    assert_eq!(told.news.len(), 1, "it was saved before");
    assert_eq!(store.asked(Ask::Claim), 1);
    assert_eq!(run.send(&[order(1.0)]).in_use.len(), 1);
}

/// Nothing says then that another node has it, so it is no account and not one in use.
#[test]
fn a_claim_that_fails_leaves_no_account_and_is_tried_again() {
    for (fault, times) in [
        // The first of these is over before there was any input, so the next one follows at once.
        (Fault::AtOnce(ErrorKind::Failed), 3),
        (Fault::Later(ErrorKind::Failed), 2),
        (Fault::Lies, 2),
    ] {
        let store = Shared::default();
        store.wrong(Ask::Claim, fault, times);
        let mut run = Run::new(&store);
        run.settle();
        for _ in 0..2 {
            let told = run.send(&[order(1.0)]);
            let told = [told, run.settle()];
            assert!(told.iter().all(|told| told.in_use.is_empty()));
            assert_eq!(
                told[0].refused.len() + told[1].refused.len(),
                1,
                "{fault:?}"
            );
            run.wait(BETWEEN_READS);
        }
        run.price(100.0);
        assert!(run.settle().opened.is_some(), "{fault:?}");
    }
}

/// The panels say it before the user sends anything, and don't change with each new try.
#[test]
fn the_broker_says_how_far_its_account_is() {
    use ConnectionState::{Connected, Connecting, Error, Offline};
    let store = Shared::default();
    let said = |store: &Shared| std::mem::take(&mut store.0.borrow_mut().reports);
    let mut run = Run::new(&store);
    assert_eq!(said(&store), []);
    run.market = None;
    run.settle();
    run.market = Some(market());
    // The store lists its keys, and the new account begins and is on its way to it.
    run.price(100.0);
    run.price(100.0);
    store.be_slow(true);
    run.price(100.0);
    assert_eq!(said(&store), [Connecting], "it isn't saved yet");
    store.be_slow(false);
    run.settle();
    run.price(101.0);
    assert_eq!(said(&store), [Connected]);

    store.another_has("main", true);
    let mut run = Run::new(&store);
    let again = |run: &mut Run| {
        run.wait(BETWEEN_READS);
        run.price(100.0);
        run.settle();
        said(&store)
    };
    assert_eq!(again(&mut run), [Offline]);
    assert_eq!(again(&mut run), []);
    store.another_has("main", false);
    store.wrong(Ask::Get, Fault::Later(ErrorKind::Failed), 2);
    // From here on it can only be a matter of reading it.
    assert_eq!(again(&mut run), [Connecting, Error]);
    assert_eq!(again(&mut run), []);
    assert_eq!(again(&mut run), [Connected]);

    // None is there, and it waits for its market. That is no error any more.
    let store = Shared::default();
    store.wrong(Ask::Get, Fault::Later(ErrorKind::Failed), 1);
    let mut run = Run::new(&store);
    run.market = None;
    run.settle();
    assert_eq!(said(&store), [Connecting, Error]);
    run.wait(BETWEEN_READS);
    run.price(100.0);
    run.settle();
    assert_eq!(said(&store), [Connecting]);
}

/// What it said before holds only while it tries again, and never for an account that it had.
#[test]
fn an_account_that_is_lost_is_said_to_be_at_once() {
    let store = Shared::default();
    let said = |store: &Shared| std::mem::take(&mut store.0.borrow_mut().reports);
    let mut run = Run::opened(&store);
    run.settle();
    assert_eq!(said(&store).last(), Some(&ConnectionState::Connected));
    store.wrong(Ask::Set, Fault::AtOnce(ErrorKind::Failed), WRITES);
    // The save of this order fails, so nobody knows what the store has.
    run.send(&[order(1.0)]);
    assert_eq!(said(&store), [ConnectionState::Error], "in the same update");
    run.wait(BETWEEN_READS);
    run.price(100.0);
    assert_eq!(said(&store), [], "it isn't back while it is only read");
    run.settle();
    assert_eq!(said(&store), [ConnectionState::Connected]);
}

#[test]
fn a_claim_that_isnt_allowed_is_made_once() {
    let store = Shared::default();
    store.wrong(Ask::Claim, Fault::Later(ErrorKind::Denied), 1);
    let mut run = Run::new(&store);
    run.settle();
    for _ in 0..3 {
        run.wait(BETWEEN_READS);
        assert_eq!(run.send(&[order(1.0)]).refused.len(), 1);
    }
    assert_eq!(store.asked(Ask::Claim), 1);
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
fn an_answer_on_its_way_shows_nothing_of_the_account() {
    let answer = Pending::new(|| Some(Ok(b"cash".to_vec())));
    assert_eq!(format!("{answer:?}"), "Pending");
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
    let mut told = Told::default();
    for _ in 0..4 {
        let is_saved = run.held() == 0.0;
        let new = run.answers();
        assert!(is_saved || new.is_silent(), "it isn't saved: {new:?}");
        told.add(new);
    }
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
    let told = run.settle();
    assert_eq!((told.opened.is_some(), told.news.len()), (true, 1));
    assert_eq!(told.sums(), (0.0, vec![]));
    assert_eq!(run.ledger().unwrap().run(), 1);
}

/// The store took the reset and said that it didn't. The next read finds it, and nothing after that
/// is told as another beginning.
#[test]
fn a_reset_that_arrived_although_the_store_said_no_is_told_once() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.send(&[limit(1.0, 50.0)]);
    run.settle();
    let reset = Wanted {
        resets: 1,
        ..wanted()
    };
    let mut run = Run::with(&store, reset);
    store.wrong(Ask::Set, Fault::Lies, WRITES);
    assert!(run.settle().is_silent());
    assert!(run.settle().is_silent());
    run.wait(BETWEEN_READS);
    run.price(100.0);
    let opened = run.settle().opened.unwrap();
    assert_eq!((opened.history.len(), opened.open_orders.len()), (0, 0));
    run.send(&[order(1.0)]);
    let told = run.settle();
    assert_eq!((told.opened.is_none(), told.news.len()), (true, 1));
}

/// Half an account is worse than none: once it is full it couldn't be saved any more.
#[test]
fn an_account_whose_name_is_too_long_is_never_asked_for() {
    let store = Shared::default();
    let too_long = "BTC".repeat(100);
    let long_market = Wanted {
        market: too_long.clone(),
        ..wanted()
    };
    let mut run = Run::with(&store, long_market);
    for _ in 0..3 {
        let mut told = run.settle();
        told.add(run.send(&[order(1.0)]));
        assert_eq!((told.opened.is_none(), told.refused.len()), (true, 1));
        run.wait(BETWEEN_READS);
    }
    assert_eq!(store.asked(Ask::Get), 0);

    let mut run = Run::new(&store);
    for _ in 0..3 {
        run.update(Update {
            has_cause: true,
            currency: Some(too_long.clone()),
            ..Update::default()
        });
        run.wait(BETWEEN_READS);
    }
    assert_eq!(run.send(&[order(1.0)]).refused.len(), 1);
    assert_eq!(store.asked(Ask::Get), 1, "it stays as long");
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

/// The account `wanted` after one more reset, with 1,000 orders since.
fn reset_and_filled(store: &Shared, resets: u64) -> Run {
    let mut run = Run::with(store, Wanted { resets, ..wanted() });
    run.settle();
    for _ in 0..10 {
        run.buy(100);
    }
    run
}

/// How many pages the runs before `run` left in `store`.
fn dead_pages(store: &Shared, run: u64) -> usize {
    let keys = store.keys_now();
    let is_dead = |key: &&String| (0..run).any(|old| key.starts_with(&format!("orders:{old}:")));
    keys.iter().filter(is_dead).count()
}

#[test]
fn the_pages_from_before_a_reset_are_deleted_a_few_at_a_time() {
    let store = Shared::default();
    for resets in 0..4 {
        drop(reset_and_filled(&store, resets));
        assert_eq!(dead_pages(&store, resets), 0, "after {resets}");
    }
    let pages = 1_000 / PAGE;
    assert_eq!(store.keys_now().len(), pages + 1);

    // Not before the new account is saved, and what an end of the app cut off goes on later.
    let fourth = || Wanted {
        resets: 4,
        ..wanted()
    };
    store.asked(Ask::Delete);
    let mut run = Run::with(&store, fourth());
    run.open(|| assert_eq!(store.asked(Ask::Delete), 0));
    assert_eq!(dead_pages(&store, 4), pages);
    run.answers();
    assert_eq!(dead_pages(&store, 4), pages - DELETES);
    let mut run = Run::with(&store, fourth());
    run.settle();
    assert_eq!(dead_pages(&store, 4), 0);
    assert_eq!(store.asked(Ask::Delete), pages);
}

#[test]
fn a_full_store_loses_the_pages_from_before_a_reset_first() {
    let store = Shared::default();
    for resets in 0..2 {
        let mut run = reset_and_filled(&store, resets);
        for _ in 0..10 {
            run.buy(100);
        }
    }
    let wanted = Wanted {
        resets: 2,
        ..wanted()
    };
    let mut run = Run::with(&store, wanted);
    run.open(|| ());
    let account = store.0.borrow().values[&Ledger::key("main")].len();
    store.0.borrow_mut().room = Some(account + 1_000);
    let mut told = run.send(&[order(1.0)]);
    assert!(dead_pages(&store, 2) > 2 * DELETES, "they are still there");
    told.add(run.settle());
    assert_eq!((told.news.len(), told.refused.len()), (1, 0));
    assert_eq!(dead_pages(&store, 2), 0);
}

/// Its pages would come first, and without an account they look like one that was lost.
#[test]
fn a_new_account_is_saved_before_its_first_orders() {
    // The orders come at any moment of the way. An account that waited for its market for so long is
    // claimed again just when it opens.
    for (waited, before) in [0, BETWEEN_CHECKS]
        .into_iter()
        .flat_map(|waited| (0..6).map(move |before| (waited, before)))
    {
        let store = Shared::default();
        let mut run = Run::new(&store);
        run.market = None;
        run.settle();
        run.wait(waited);
        run.market = Some(market());
        let mut told = Told::default();
        for _ in 0..before {
            told.add(run.answers());
        }
        // These end at once, more than a page of them.
        told.add(run.send(&vec![order(0.001); 130]));
        for _ in 0..8 {
            told.add(run.answers());
            let keys = store.keys_now();
            // It opens after an end of the app at any moment.
            assert_eq!(run.ledger().is_some(), !keys.is_empty(), "{keys:?}");
        }
        assert_eq!(told.sums().1.len(), 130, "{waited} and {before}");
        assert_eq!(run.ledger().unwrap().page_keys().count(), 1);
    }
}

/// Two hundred orders end with it, which would take a page, and the old ones can't go yet.
#[test]
fn a_reset_needs_no_more_room_than_the_account_had() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(100);
    run.send(&vec![limit(0.01, 0.5); 200]);
    run.settle();
    let used: usize = store.0.borrow().values.values().map(Vec::len).sum();
    store.0.borrow_mut().room = Some(used);

    let reset = Wanted {
        resets: 1,
        ..wanted()
    };
    let mut run = Run::with(&store, reset);
    let told = run.settle();
    assert!(told.opened.unwrap().history.is_empty());
    let ended = told.news.iter().flat_map(|news| &news.answers);
    let ended: Vec<_> = ended.map(|answer| answer.reason).collect();
    assert_eq!(ended, vec![Some(Reason::Reset); 200]);
    assert_eq!(run.ledger().unwrap().run(), 1);
}

/// An order can come before the store has said which pages are left over.
#[test]
fn a_full_store_waits_for_the_list_of_old_pages() {
    let reset = || Wanted {
        resets: 1,
        ..wanted()
    };
    for list_fails in [false, true] {
        let store = Shared::default();
        reset_and_filled(&store, 0);
        // The app ends once the new account is saved and before the old pages go.
        let mut run = Run::with(&store, reset());
        run.open(|| ());
        assert_eq!(dead_pages(&store, 1), 1_000 / PAGE);
        let used: usize = store.0.borrow().values.values().map(Vec::len).sum();
        store.0.borrow_mut().room = Some(used);

        let mut run = Run::with(&store, reset());
        let mut told = run.send(&vec![limit(0.01, 0.5); 100]);
        if list_fails {
            store.wrong(Ask::Keys, Fault::Later(ErrorKind::Failed), 1);
        }
        told.add(run.settle());
        let open = |run: &Run| run.ledger().unwrap().account().open_orders().len();
        if list_fails {
            // The save fails like any other, and the next read brings the next list.
            assert!(told.news.is_empty());
            run.wait(BETWEEN_READS);
            run.price(1.0);
            assert_eq!((run.settle().refused.len(), open(&run)), (100, 0));
        } else {
            assert_eq!((told.refused.len(), open(&run)), (0, 100));
        }
        assert_eq!(dead_pages(&store, 1), 0);
    }
}

/// The store can refuse a save in the call itself, before it has answered with its keys.
#[test]
fn a_save_refused_at_once_waits_for_the_list_of_old_pages() {
    let store = Shared::default();
    reset_and_filled(&store, 0);
    let reset = || Wanted {
        resets: 1,
        ..wanted()
    };
    Run::with(&store, reset()).open(|| ());
    assert_eq!(dead_pages(&store, 1), 1_000 / PAGE);

    store.wrong(Ask::Set, Fault::AtOnce(ErrorKind::TooLarge), 1);
    let mut run = Run::with(&store, reset());
    let mut told = run.send(&[limit(1.0, 0.5)]);
    told.add(run.settle());
    assert_eq!((told.news.len(), told.refused.len()), (1, 0));
    assert_eq!(dead_pages(&store, 1), 0);
}

/// Else the order would wait for whatever wakes the account next.
#[test]
fn a_save_refused_at_once_is_tried_again_in_the_same_update() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    for _ in 0..25 {
        run.buy(100);
    }
    let pages = u32::try_from(MAX_PAGES).unwrap();
    assert_eq!(store.keys_now().len(), 17, "16 pages and the account");
    // Each time it gives up a page, until none is left.
    store.wrong(Ask::Set, Fault::AtOnce(ErrorKind::TooLarge), pages);
    store.asked(Ask::Set);
    let mut told = run.send(&[limit(1.0, 0.5)]);
    assert_eq!(store.asked(Ask::Set), 17);
    told.add(run.settle());
    assert_eq!((told.news.len(), told.refused.len()), (1, 0));
    assert_eq!(store.keys_now().len(), 1);
}

/// The first save makes room and is made again with what came meanwhile, and then the store fails.
#[test]
fn an_order_sent_during_a_save_is_refused_if_the_save_after_it_fails() {
    let store = Shared::default();
    let mut run = Run::opened(&store);
    run.buy(PAGE);
    store.wrong(Ask::Set, Fault::Later(ErrorKind::TooLarge), 1);
    store.wrong(Ask::Set, Fault::Later(ErrorKind::Failed), WRITES);
    store.be_slow(true);
    assert!(run.send(&[limit(1.0, 0.5)]).is_silent());
    assert!(run.send(&[limit(2.0, 0.5)]).is_silent());
    store.be_slow(false);
    let mut told = run.settle();
    assert!(store.0.borrow().faults.is_empty(), "all of it went wrong");
    run.wait(BETWEEN_READS);
    told.add(run.price(1.0));
    told.add(run.settle());
    assert!(told.news.is_empty());
    let refused: Vec<_> = told.refused.iter().map(|sent| sent.row.quantity).collect();
    assert_eq!(refused, [Some(1.0), Some(2.0)]);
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
