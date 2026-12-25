//! Random runs with a store that fails, lies, is slow or full, and an app that ends at any moment.
//!
//! The test keeps its own list of every order it sent. In the end each has exactly one fate: it rests,
//! it ended and that was told, or it was refused. Only what the app hadn't told yet when it ended may
//! have none, as the host then says that nobody knows. What was told is kept apart from the account,
//! as the host does.

use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::host::ErrorKind;
use achart_sdk::host::source::ConnectionState;

use super::{Run, STEP, Told, Update, limit, market, order, wanted};
use crate::keeper::{BETWEEN_CHECKS, BETWEEN_READS, LONGEST_WAIT, Wanted};
use crate::ledger::read_page;
use crate::store::fake::{Ask, Fault, Shared};
use crate::{Answer, Ledger, Name, Reason, Row};

/// How many runs of each kind there are, each with its own seed, and how many steps each has.
const RUNS: u64 = 100;
const STEPS: usize = 120;

/// What was sent, and what the host heard of it, since the last reset.
#[derive(Default)]
struct Heard {
    sent: BTreeSet<Name>,
    /// Those of them that may have no fate: the app ended before it told one, or their strategy
    /// started over.
    cut_off: BTreeSet<Name>,
    /// Those that a cancel of this start of the app was for.
    cancelled: BTreeSet<Name>,
    resting: BTreeSet<Name>,
    ended: BTreeMap<Name, Answer>,
    refused: BTreeSet<Name>,
    /// What rested before the reset, until the new account is told.
    before: BTreeSet<Name>,
    /// Whether the store had no room for a while. Then old pages are deleted before the save that no
    /// longer counts on them, which can fail.
    was_full: bool,
}

impl Heard {
    fn add(&mut self, told: &Told) {
        if let Some(opened) = &told.opened {
            let mut names = BTreeSet::new();
            for answer in &opened.history {
                assert!(names.insert(answer.name), "twice in it: {answer:?}");
                let before = self.ended.insert(answer.name, *answer);
                assert!(before.is_none_or(|before| before == *answer));
            }
            self.resting = opened.open_orders.iter().map(|order| order.name).collect();
        }
        let mut is_reset_told = false;
        for news in &told.news {
            for answer in news.answers.iter().filter(|answer| answer.is_last()) {
                if answer.reason == Some(Reason::Reset) && self.before.remove(&answer.name) {
                    is_reset_told = true;
                    continue;
                }
                let before = self.ended.insert(answer.name, *answer);
                assert_eq!(before, None, "told twice");
            }
            self.resting = news.open_orders.iter().map(|order| order.name).collect();
        }
        if is_reset_told {
            assert_eq!(self.before, BTreeSet::new(), "all end with the reset");
        } else if told.opened.is_some() {
            // It was saved before the app ended or the store said no, and is only read now.
            self.before.clear();
        }
        for sent in told.refused.iter().chain(&told.in_use) {
            let name = name(&sent.row, sent.strategy);
            assert!(self.refused.insert(name), "refused twice: {name:?}");
        }
    }

    /// Whether another node has the account. What that one has isn't this one's to cancel then.
    fn is_lost(&mut self, run: &Run) -> bool {
        let is_lost = run.keeper.reported == Some(ConnectionState::Offline);
        if is_lost {
            self.cancelled.clear();
        }
        is_lost
    }

    fn fates(&self, name: &Name) -> usize {
        let has = [
            self.resting.contains(name),
            self.ended.contains_key(name),
            self.refused.contains(name),
        ];
        has.into_iter().filter(|&has| has).count()
    }

    /// The app ends. Nobody knows what became of what it hadn't told.
    fn app_ends(&mut self) {
        let unknown: Vec<_> = self.without_fate(|_| true).collect();
        self.cut_off.extend(unknown);
        self.cancelled.clear();
    }

    fn without_fate(&self, is_meant: impl Fn(&Name) -> bool) -> impl Iterator<Item = Name> {
        let sent = self.sent.iter().copied();
        sent.filter(move |name| is_meant(name) && self.fates(name) == 0)
    }

    /// Checks what is known once the store worked for a while.
    fn check(&self, run: &Run, resets: u64) {
        for name in &self.sent {
            let fates = self.fates(name);
            let is_unknown = fates == 0 && self.cut_off.contains(name);
            assert!(fates == 1 || is_unknown, "{fates} fates: {name:?}");
        }
        let known = self.ended.keys().chain(&self.refused).chain(&self.resting);
        assert!(known.into_iter().all(|name| self.sent.contains(name)));
        assert!(self.cancelled.is_disjoint(&self.resting));
        assert_eq!(self.before, BTreeSet::new(), "the reset is told");

        let told: f64 = self.ended.values().map(|answer| answer.quantity).sum();
        let held = run.held();
        assert!((held - told).abs() < 1e-9, "{held} held and {told} told");
        let Some(ledger) = run.ledger() else {
            assert_eq!(self.resting, BTreeSet::new());
            return;
        };
        assert_eq!(ledger.run(), resets);
        let open = ledger.account().open_orders().into_iter();
        assert_eq!(
            open.map(|order| order.name).collect::<BTreeSet<_>>(),
            self.resting
        );
    }

    /// Checks the pages after a start with a store that works: all that the account counts on are
    /// there with what was told. The only others are newer ones of the same run, whose save never
    /// arrived and which the next one writes over.
    fn check_pages(&self, run: &Run) -> usize {
        let stored = run.store.0.borrow();
        let Some(ledger) = run.ledger() else {
            assert_eq!(stored.values.len(), 0);
            return 0;
        };
        let number = |key: &str| {
            let of_run = key.strip_prefix(&format!("orders:{}:", ledger.run()));
            let number = of_run.and_then(|rest| rest.strip_suffix(":main"));
            number.map(|number| number.parse::<u64>().unwrap())
        };
        let pages: Vec<_> = ledger.page_keys().collect();
        let newest = pages.last().and_then(|key| number(key));
        for key in stored.values.keys().filter(|key| !pages.contains(key)) {
            let is_newer = number(key).is_some_and(|page| Some(page) > newest);
            assert!(
                is_newer || *key == Ledger::key("main"),
                "{key} is left over"
            );
        }
        for page in &pages {
            let Some(value) = stored.values.get(page) else {
                assert!(self.was_full, "{page} is gone");
                continue;
            };
            for answer in read_page(Some(value)).unwrap() {
                assert_eq!(self.ended.get(&answer.name), Some(&answer));
            }
        }
        pages.len()
    }
}

fn name(row: &Row, strategy: bool) -> Name {
    Name {
        strategy,
        time: row.time,
        id: row.id.unwrap(),
    }
}

/// Goes on with a store that works until all is told. The account is open then, whatever happened.
fn recover(run: &mut Run, heard: &mut Heard) {
    run.market = Some(market());
    let mut shelf = run.store.0.borrow_mut();
    (shelf.is_slow, shelf.room) = (false, None);
    shelf.taken.clear();
    shelf.faults.clear();
    drop(shelf);
    for _ in 0..3 {
        for _ in 0..3 {
            heard.add(&run.settle());
            // It can hear only now that another node had it.
            heard.is_lost(run);
        }
        run.wait(BETWEEN_READS);
        heard.add(&run.price(1.0));
        heard.add(&run.settle());
    }
    assert_eq!(run.keeper.reported, Some(ConnectionState::Connected));
}

/// Random numbers that are the same for the same seed (xorshift64).
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % end
    }

    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[usize::try_from(self.below(of.len() as u64)).unwrap()]
    }
}

/// What a random run is like.
#[derive(Clone, Copy)]
struct Kind {
    /// Whether the store may have no room.
    can_be_full: bool,
    /// Whether nobody else ever has the account.
    is_alone: bool,
}

/// Lets something go wrong with `store`, or go well again.
fn trouble(store: &Shared, dice: &mut Dice, kind: Kind) {
    match dice.below(if kind.can_be_full { 3 } else { 2 }) {
        0 => {
            store.be_slow(dice.one_in(2));
            // One that starts then finds the account in use, and the one that has it loses it.
            store.another_has("main", !kind.is_alone && dice.one_in(3));
        }
        1 => {
            let ask = dice.pick(&[
                Ask::Claim,
                Ask::Get,
                Ask::Keys,
                Ask::Set,
                Ask::Set,
                Ask::Delete,
            ]);
            let fault = dice.pick(&[
                Fault::Later(ErrorKind::Failed),
                Fault::AtOnce(ErrorKind::Failed),
                Fault::Lies,
            ]);
            store.wrong(ask, fault, dice.pick(&[1, 2, 3]));
        }
        _ => {
            let used: usize = store.0.borrow().values.values().map(Vec::len).sum();
            let room = used + dice.pick(&[0, 1_000, 6_000]);
            store.0.borrow_mut().room = dice.one_in(2).then_some(room);
        }
    }
}

/// Orders of all kinds from both inputs, a few or more than a page has, and cancels of some that rest.
fn send(run: &mut Run, dice: &mut Dice, heard: &mut Heard) -> Told {
    let time = run.now + STEP;
    let mut rows = |most: u64| -> Vec<Row> {
        let count = if dice.one_in(4) { most } else { dice.below(20) };
        // Sometimes all of them end at once, which fills a page.
        let is_end = dice.one_in(6);
        let row = |id: u64| {
            let row = match if is_end { 3 } else { dice.below(12) } {
                0 => limit(0.01, 0.5),
                1 => limit(-0.01, 2.0),
                2 => order(-0.01),
                // Under the smallest order, so it ends at once.
                3 => order(0.001),
                _ => order(0.01),
            };
            Row {
                time,
                id: Some(i64::try_from(id).unwrap()),
                ..row
            }
        };
        (0..count).map(row).collect()
    };
    let (strategy_rows, mut hand_rows) = (rows(40), rows(180));
    let sent = [(&strategy_rows, true), (&hand_rows, false)];
    for (rows, strategy) in sent {
        heard
            .sent
            .extend(rows.iter().map(|row| name(row, strategy)));
    }
    for &resting in heard.resting.iter().filter(|_| dice.one_in(8)) {
        heard.cancelled.insert(resting);
        hand_rows.push(Row {
            time,
            id: Some(resting.id),
            cancels: Some(resting.time),
            strategy: resting.strategy,
            ..Row::default()
        });
    }
    run.update(Update {
        has_cause: true,
        strategy_rows,
        hand_rows,
        ..Update::default()
    })
}

/// The strategy starts over. What it sent to buy and nobody took in is dropped without a word.
fn strategy_starts_over(run: &mut Run, heard: &mut Heard) -> Told {
    let dropped: Vec<_> = heard.without_fate(|name| name.strategy).collect();
    heard.cut_off.extend(dropped);
    run.update(Update {
        has_cause: true,
        strategy_reset: true,
        ..Update::default()
    })
}

/// How much happened in some runs.
#[derive(Default)]
struct Counts {
    pages: usize,
    resets: u64,
    /// In how many steps another node had the account.
    lost: u32,
}

/// Whether the next start would open the account if the app ended now. Pages without one look as if it
/// was lost.
fn opens_next_time(store: &Shared) -> bool {
    let keys = store.keys_now();
    keys.is_empty() || keys.contains(&Ledger::key("main"))
}

/// Does a random run and checks it. Then the app starts once more and finds the same.
fn go(seed: u64, kind: Kind, counts: &mut Counts) {
    let mut dice = Dice(seed);
    let store = Shared::default();
    let start = |resets, dice: &mut Dice| {
        let mut run = Run::with(&store, Wanted { resets, ..wanted() });
        // Its steps may come after a while, and a new account waits for them.
        run.market = run.market.filter(|_| !kind.is_alone || dice.one_in(2));
        run
    };
    let (mut run, mut heard, mut resets) = (start(0, &mut dice), Heard::default(), 0);
    for _ in 0..STEPS {
        if run.market.is_none() && dice.one_in(8) {
            run.market = Some(market());
            run.wait(dice.pick(&[0, BETWEEN_CHECKS]));
        }
        let told = match dice.below(17) {
            0..4 => send(&mut run, &mut dice, &mut heard),
            4..8 => run.price(1.0),
            8 => {
                run.wait(dice.pick(&[BETWEEN_READS, LONGEST_WAIT]));
                run.answers()
            }
            9..12 => {
                trouble(&store, &mut dice, kind);
                run.answers()
            }
            12 => {
                heard.app_ends();
                run = start(resets, &mut dice);
                run.answers()
            }
            13 if dice.one_in(8) => {
                recover(&mut run, &mut heard);
                heard.check(&run, resets);
                resets += 1;
                run = start(resets, &mut dice);
                // What the old account had goes with it.
                heard = Heard {
                    before: heard.resting,
                    ..Heard::default()
                };
                trouble(&store, &mut dice, kind);
                run.answers()
            }
            14 if dice.one_in(4) => strategy_starts_over(&mut run, &mut heard),
            _ => run.answers(),
        };
        assert!(opens_next_time(&store), "{:?}", store.keys_now());
        heard.add(&told);
        counts.lost += u32::from(heard.is_lost(&run));
        heard.was_full |= store.0.borrow().room.is_some();
    }
    recover(&mut run, &mut heard);
    heard.check(&run, resets);
    heard.app_ends();
    run = start(resets, &mut dice);
    recover(&mut run, &mut heard);
    heard.check(&run, resets);
    counts.pages += heard.check_pages(&run);
    counts.resets += resets;
}

fn runs(is_alone: bool) -> Counts {
    let mut counts = Counts::default();
    for seed in 1..=RUNS {
        let can_be_full = seed % 2 == 0;
        let kind = Kind {
            can_be_full,
            is_alone,
        };
        go(seed, kind, &mut counts);
    }
    let Counts { pages, resets, .. } = counts;
    assert!(pages > 150, "too few orders: {pages} pages");
    assert!(resets > 50, "too few resets: {resets}");
    counts
}

#[test]
fn every_order_has_one_fate_whatever_the_store_does() {
    let lost = runs(false).lost;
    assert!(lost > 50, "it was seldom another node's: {lost}");
}

/// Then nothing ever keeps the account from its node, however late its market's steps come.
#[test]
fn every_order_of_a_node_alone_has_one_fate_whatever_the_store_does() {
    assert_eq!(runs(true).lost, 0);
}
