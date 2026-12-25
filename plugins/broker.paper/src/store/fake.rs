//! A store for tests, which answers when the test says and fails as it says.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError};

use super::{Answered, Pending, Store};
use crate::{Ledger, Time};

/// What the store was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Claim,
    Get,
    Keys,
    Set,
    Delete,
}

/// What the store does with a call.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fault {
    /// It refuses the call itself.
    AtOnce(ErrorKind),
    /// It fails later.
    Later(ErrorKind),
    /// It does what it is asked and says that it failed.
    Lies,
}

#[derive(Debug, Default)]
pub(crate) struct Shelf {
    pub(crate) values: BTreeMap<String, Vec<u8>>,
    pub(crate) asked: Vec<Ask>,
    /// What goes wrong with the next calls of a kind.
    pub(crate) faults: Vec<(Ask, Fault)>,
    /// How many updates there were. An answer never comes in the one that asked.
    pub(crate) updates: usize,
    /// The time of the last one. The clock goes on over a restart.
    pub(crate) now: Time,
    /// Whether the answers are held back.
    pub(crate) is_slow: bool,
    /// The most bytes it takes.
    pub(crate) room: Option<usize>,
    /// The names that another node has.
    pub(crate) taken: BTreeSet<String>,
    /// Whether the node that claimed last has heard that the account is its own. It may do nothing
    /// else with the store before that.
    is_claimed: bool,
    /// What it was told of the account.
    pub(crate) reports: Vec<ConnectionState>,
}

impl Shelf {
    fn fault(&mut self, ask: Ask) -> Option<Fault> {
        self.asked.push(ask);
        let at = self.faults.iter().position(|(of, _)| *of == ask)?;
        Some(self.faults.remove(at).1)
    }

    fn is_too_much(&self, key: &str, value: &[u8]) -> bool {
        let others = self.values.iter().filter(|(other, _)| *other != key);
        let taken: usize = others.map(|(_, value)| value.len()).sum();
        self.room.is_some_and(|room| taken + value.len() > room)
    }
}

/// A store that several keepers can share, as after a restart.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shared(pub(crate) Rc<RefCell<Shelf>>);

fn error(kind: ErrorKind) -> HostError {
    HostError {
        kind,
        message: "a test".into(),
    }
}

impl Shared {
    /// The answer to a call that `run` does, held back as long as the store is slow.
    fn call<T: 'static>(
        &self,
        ask: Ask,
        run: impl FnOnce(&mut Shelf) -> Answered<T>,
    ) -> Answered<Pending<T>> {
        let held = &mut *self.0.borrow_mut();
        assert!(
            ask == Ask::Claim || held.is_claimed,
            "{ask:?} before the claim"
        );
        let answer = match held.fault(ask) {
            Some(Fault::AtOnce(kind)) => return Err(error(kind)),
            Some(Fault::Later(kind)) => Err(error(kind)),
            Some(Fault::Lies) => run(held).and(Err(error(ErrorKind::Failed))),
            None => run(held),
        };
        let (asked, mut answer, later) = (held.updates, Some(answer), Rc::clone(&self.0));
        Ok(Pending::new(move || {
            let held = later.borrow();
            answer.take_if(|_| !held.is_slow && held.updates > asked)
        }))
    }

    pub(crate) fn wrong(&self, ask: Ask, fault: Fault, times: u32) {
        let faults = (0..times).map(|_| (ask, fault));
        self.0.borrow_mut().faults.extend(faults);
    }

    /// Has another node have the account `id`, or none.
    pub(crate) fn another_has(&self, id: &str, has: bool) {
        let taken = &mut self.0.borrow_mut().taken;
        if has {
            taken.insert(Ledger::claim(id));
        } else {
            taken.remove(&Ledger::claim(id));
        }
    }

    pub(crate) fn be_slow(&self, is_slow: bool) {
        self.0.borrow_mut().is_slow = is_slow;
    }

    /// How often it was asked for that since the last time this was called.
    pub(crate) fn asked(&self, ask: Ask) -> usize {
        let asked = &mut self.0.borrow_mut().asked;
        let count = asked.iter().filter(|&&other| other == ask).count();
        asked.retain(|&other| other != ask);
        count
    }

    pub(crate) fn keys_now(&self) -> Vec<String> {
        self.0.borrow().values.keys().cloned().collect()
    }
}

impl Store for Shared {
    fn claim(&mut self, name: &str) -> Answered<Pending<bool>> {
        self.0.borrow_mut().is_claimed = false;
        let mut answer = self.call(Ask::Claim, |shelf| Ok(!shelf.taken.contains(name)))?;
        let later = Rc::clone(&self.0);
        Ok(Pending::new(move || {
            let answer = answer.take();
            later.borrow_mut().is_claimed |= matches!(answer, Some(Ok(true)));
            answer
        }))
    }

    fn get(&mut self, key: &str) -> Answered<Pending<Option<Vec<u8>>>> {
        let key = key.to_owned();
        self.call(Ask::Get, |shelf| Ok(shelf.values.get(&key).cloned()))
    }

    fn set(&mut self, key: &str, value: &[u8]) -> Answered<Pending<()>> {
        self.call(Ask::Set, |shelf| {
            if shelf.is_too_much(key, value) {
                return Err(error(ErrorKind::TooLarge));
            }
            shelf.values.insert(key.to_owned(), value.to_owned());
            Ok(())
        })
    }

    fn delete(&mut self, key: &str) -> Answered<()> {
        self.call(Ask::Delete, |shelf| {
            shelf.values.remove(key);
            Ok(())
        })
        .map(drop)
    }

    fn keys(&mut self) -> Answered<Pending<Vec<String>>> {
        self.call(Ask::Keys, |shelf| {
            Ok(shelf.values.keys().cloned().collect())
        })
    }

    fn report(&mut self, state: ConnectionState) {
        self.0.borrow_mut().reports.push(state);
    }
}
