//! Random runs with a store that fails, lies, is slow or full, and an app that ends at any moment.
//! What was told is kept apart from the account, as the host does.

use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::host::ErrorKind;

use super::{Run, Told, limit, order, wanted};
use crate::keeper::{BETWEEN_READS, LONGEST_WAIT, Wanted};
use crate::store::fake::{Ask, Fault, Shared};
use crate::{Name, Row};

/// How many runs there are, each with its own seed, and how many steps each has.
const RUNS: u64 = 200;
const STEPS: usize = 120;

/// What the host heard of the orders since the last reset.
#[derive(Default)]
struct Heard {
    filled: BTreeMap<Name, f64>,
    refused: BTreeSet<Name>,
}

impl Heard {
    fn add(&mut self, told: &Told) {
        for sent in &told.refused {
            let Row { time, id, .. } = sent.row;
            let name = Name {
                strategy: sent.strategy,
                time,
                id: id.unwrap(),
            };
            assert!(!self.filled.contains_key(&name), "it had filled: {name:?}");
            assert!(self.refused.insert(name), "refused twice: {name:?}");
        }
        let news = told.news.iter().flat_map(|news| &news.answers);
        for answer in news.filter(|answer| answer.price.is_some()) {
            let before = self.filled.insert(answer.name, answer.quantity);
            assert_eq!(before, None, "told twice: {answer:?}");
        }
        let history = told.opened.iter().flat_map(|opened| &opened.history);
        for answer in history.filter(|answer| answer.price.is_some()) {
            let before = self.filled.insert(answer.name, answer.quantity);
            assert!(before.is_none_or(|before| before == answer.quantity));
        }
        let mut both = self.refused.iter();
        assert!(!both.any(|name| self.filled.contains_key(name)));
    }
}

/// Goes on with a store that works until the account is there, and what it says about it.
fn recover(run: &mut Run, heard: &mut Heard) {
    let mut shelf = run.store.0.borrow_mut();
    (shelf.is_slow, shelf.room) = (false, None);
    shelf.faults.clear();
    drop(shelf);
    for _ in 0..3 {
        heard.add(&run.settle());
        run.wait(BETWEEN_READS);
        heard.add(&run.price(1.0));
        heard.add(&run.settle());
    }
}

/// Checks that the account has the coins the user was told of.
fn check(run: &Run, heard: &Heard, resets: u64) {
    let told: f64 = heard.filled.values().sum();
    let held = run.held();
    assert!((held - told).abs() < 1e-9, "{held} held and {told} told");
    assert!(run.ledger().is_none_or(|ledger| ledger.run() == resets));
}

/// Checks that no old pages are there after a start with a store that works. One that the store
/// didn't delete before stays until then.
fn check_pages(run: &Run) {
    if let Some(ledger) = run.ledger() {
        let left_over = run.store.keys_now().into_iter();
        let left_over = left_over.filter(|key| ledger.is_left_over(key));
        assert_eq!(left_over.collect::<Vec<_>>(), [""; 0]);
    }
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

/// Lets something go wrong with `store`, or go well again.
fn trouble(store: &Shared, dice: &mut Dice) {
    match dice.below(3) {
        0 => store.be_slow(dice.one_in(2)),
        1 => {
            let ask = dice.pick(&[Ask::Get, Ask::Keys, Ask::Set, Ask::Set, Ask::Delete]);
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

/// Some orders at the market, and sometimes one that never fills.
fn rows(dice: &mut Dice) -> Vec<Row> {
    let some = usize::try_from(dice.below(40)).unwrap();
    let waits = usize::from(dice.one_in(4));
    [vec![order(0.01); some], vec![limit(0.01, 0.5); waits]].concat()
}

#[test]
fn every_coin_was_told_whatever_the_store_does() {
    let mut pages = 0;
    for seed in 1..=RUNS {
        let mut dice = Dice(seed);
        let store = Shared::default();
        let start = |resets| Run::with(&store, Wanted { resets, ..wanted() });
        let (mut run, mut heard, mut resets) = (start(0), Heard::default(), 0);
        for _ in 0..STEPS {
            let told = match dice.below(16) {
                0..4 => run.send(&rows(&mut dice)),
                4..8 => run.price(1.0),
                8 => {
                    run.wait(dice.pick(&[BETWEEN_READS, LONGEST_WAIT]));
                    run.answers()
                }
                9..12 => {
                    trouble(&store, &mut dice);
                    run.answers()
                }
                12 => {
                    run = start(resets);
                    run.answers()
                }
                13 if dice.one_in(8) => {
                    recover(&mut run, &mut heard);
                    check(&run, &heard, resets);
                    resets += 1;
                    run = start(resets);
                    // What the old account had goes with it.
                    heard = Heard::default();
                    recover(&mut run, &mut heard);
                    assert_eq!(heard.filled, BTreeMap::new());
                    check_pages(&run);
                    continue;
                }
                _ => run.answers(),
            };
            heard.add(&told);
        }
        // The app ends here, and the next start tells what this one couldn't.
        run = start(resets);
        recover(&mut run, &mut heard);
        check(&run, &heard, resets);
        check_pages(&run);
        pages += run.ledger().map_or(0, |ledger| ledger.page_keys().count());
    }
    assert!(pages > 100, "too few orders: {pages} pages");
}
