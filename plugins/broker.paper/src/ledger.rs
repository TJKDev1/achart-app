//! The account together with what became of its orders, and how the store keeps both.

use std::ops::Range;

use crate::Time;
use crate::account::{Account, Answer, OpenOrder, Standing, Step};
use crate::amounts::Costs;

mod bytes;

pub(crate) use bytes::{Reader, Writer};

/// How many orders a page holds. Fewer than that are kept with the account.
pub(crate) const PAGE: usize = 128;

/// Why a stored value can't be read. The value stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// A newer version of the broker wrote it.
    Newer,
    /// It isn't what was written, or a page that should be there is missing.
    Damaged,
    /// It is the account of another market, or of another name.
    Another,
}

/// What to put in the store, from [`Ledger::save`].
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    /// Keys and their values, to be stored in this order, each only once the one before it is. The
    /// account comes last, so what it counts on is there.
    pub values: Vec<(String, Vec<u8>)>,
    run: u64,
    pages: u64,
    /// The `changes` and the `answered` of the ledger it was made from.
    changes: u64,
    answered: u64,
    open_orders: Vec<OpenOrder>,
    standing: Standing,
}

/// What a broker may tell once it is stored, from [`Ledger::stored`].
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    /// The answers that weren't told yet, in order.
    pub answers: Vec<Answer>,
    /// The orders that rested when the save was made.
    pub open_orders: Vec<OpenOrder>,
    /// What the account held then.
    pub standing: Standing,
}

/// An account with the history of its orders.
///
/// The history has the last answer to every order: its fill, its end or why it was refused. So the
/// name of any order the account took in is there or among those that rest.
///
/// # What a broker does with it
///
/// 1. It reads the value under [`key`](Self::key) and [opens](Self::open) the account with it. If
///    that gives an error, it writes nothing and refuses every order.
/// 2. It passes on each [step](Self::step). While [`needs_save`](Self::needs_save), it makes a
///    [save](Self::save) and stores its values one after another.
/// 3. Once the last one is stored, [`stored`](Self::stored) gives what it may tell. So no answer
///    goes out that a restart could take back.
/// 4. If the store refuses one, it drops this ledger with all it didn't tell, and opens the account
///    again, as after a restart. If the store is full, it first makes room with
///    [`give_up_page`](Self::give_up_page) and saves again.
///
/// # In the store
///
/// One value has the account and the newest part of the history, and pages have the older parts and
/// are never changed. So a crash at any moment leaves the account as it was at one save or the
/// next.
///
/// Only one ledger at a time may have an account open. The store has no way to tell two apart: the
/// last one to save would win, over pages from both.
#[derive(Clone, Debug, PartialEq)]
pub struct Ledger {
    /// The name the user gave the account, and the market it trades.
    name: String,
    market: String,
    account: Account,
    /// How often it started over. Each time has pages of its own.
    run: u64,
    /// The `run` of the account in the store.
    stored_run: u64,
    /// How many pages of this run went to the store.
    pages: u64,
    /// How many of them, the oldest ones, were given up to make room.
    given_up: u64,
    /// The history after those pages.
    recent: Vec<Answer>,
    /// How often something changed that a restart must not lose, and how often when it was stored.
    changes: u64,
    stored_changes: u64,
    /// The answers that weren't told, and how many there ever were.
    untold: Vec<Answer>,
    answered: u64,
}

impl Ledger {
    /// The key of the account called `name` in the store. The name takes at most 200 bytes.
    #[must_use]
    pub fn key(name: &str) -> String {
        format!("account:{name}")
    }

    /// The account called `name` from the value `stored` under its [`key`](Self::key), or `fresh`
    /// if there is none yet.
    ///
    /// `market` tells its market from every other, such as the source and the symbol. It takes at
    /// most 200 bytes. A saved account keeps the steps of prices and sizes it began with.
    ///
    /// The first price after that counts as one after a gap.
    ///
    /// # Errors
    ///
    /// Why the value can't be read. There is no account then, so nothing to write over it.
    pub fn open(
        name: &str,
        market: &str,
        stored: Option<&[u8]>,
        fresh: Account,
    ) -> Result<Self, Unreadable> {
        let mut ledger = Self {
            name: name.to_owned(),
            market: market.to_owned(),
            account: fresh,
            run: 0,
            stored_run: 0,
            pages: 0,
            given_up: 0,
            recent: Vec::new(),
            changes: 0,
            stored_changes: 0,
            untold: Vec::new(),
            answered: 0,
        };
        if let Some(stored) = stored {
            let mut from = Reader::new(stored)?;
            if (from.text()?, from.text()?) != (name, market) {
                return Err(Unreadable::Another);
            }
            ledger.account = Account::read(&mut from)?;
            ledger.run = from.take().map(u64::from_le_bytes)?;
            ledger.stored_run = ledger.run;
            ledger.pages = from.take().map(u64::from_le_bytes)?;
            ledger.given_up = from.take().map(u64::from_le_bytes)?;
            ledger.recent = Answer::read_all(&mut from)?;
            from.finish()?;
        }
        Ok(ledger)
    }

    /// The account as it is now, which may be ahead of the store.
    #[must_use]
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// See [`Account::set_costs`].
    pub fn set_costs(&mut self, costs: Costs) {
        self.account.set_costs(costs);
    }

    /// See [`Account::step`]. The answers come with [`stored`](Self::stored).
    pub fn step(&mut self, step: &Step) {
        let before = self.account.without_prices();
        let answers = self.account.step(step);
        // Much can change without an answer, as when a stop is reached or an expired one cancelled.
        if !answers.is_empty() || before != self.account.without_prices() {
            self.changes += 1;
        }
        self.take_down(answers);
    }

    /// Goes on with what the account `fresh` holds at the time `now`, and ends the orders of the old
    /// one. The history begins with those. A row that was taken in before stays taken in.
    pub fn start_over(&mut self, now: Time, fresh: Account) {
        let ended = self.account.start_over(now, fresh);
        self.run += 1;
        self.pages = 0;
        self.given_up = 0;
        self.recent.clear();
        self.changes += 1;
        self.take_down(ended);
    }

    fn take_down(&mut self, answers: Vec<Answer>) {
        let last = answers.iter().filter(|answer| answer.is_last());
        self.recent.extend(last);
        self.answered += count(answers.len());
        self.untold.extend(answers);
    }

    /// Whether something happened that isn't stored. A step that only brought a price needs no
    /// save, so after a restart the account knows the prices up to the last save.
    #[must_use]
    pub fn needs_save(&self) -> bool {
        self.changes > self.stored_changes
    }

    /// Everything the store doesn't have yet.
    #[must_use]
    pub fn save(&self) -> Save {
        let full = self.recent.chunks_exact(PAGE);
        let rest = full.remainder();
        let mut values: Vec<_> = (self.pages..)
            .zip(full)
            .map(|(page, answers)| (self.page_key(page), write_page(answers)))
            .collect();
        let pages = self.pages + count(values.len());
        let mut to = Writer::new();
        to.text(&self.name);
        to.text(&self.market);
        self.account.write(&mut to);
        to.put(self.run.to_le_bytes());
        to.put(pages.to_le_bytes());
        to.put(self.given_up.to_le_bytes());
        Answer::write_all(rest, &mut to);
        values.push((Self::key(&self.name), to.finish()));
        Save {
            values,
            run: self.run,
            pages,
            changes: self.changes,
            answered: self.answered,
            open_orders: self.account.open_orders(),
            standing: self.account.standing(),
        }
    }

    /// Notes that the store has all of `save`, and gives what may be told now.
    pub fn stored(&mut self, save: Save) -> News {
        self.stored_run = self.stored_run.max(save.run);
        self.stored_changes = self.stored_changes.max(save.changes);
        if save.run == self.run {
            // What came since comes after them.
            while self.pages < save.pages {
                self.recent.drain(..PAGE);
                self.pages += 1;
            }
        }
        // Those that came since wait for the next save.
        let since = self.answered - save.answered;
        let told = count(self.untold.len()).saturating_sub(since);
        let told = usize::try_from(told).unwrap_or(usize::MAX);
        News {
            answers: self.untold.drain(..told).collect(),
            open_orders: save.open_orders,
            standing: save.standing,
        }
    }

    /// Gives up the oldest page of the history, so the account can be saved in a full store.
    /// Returns its key, to delete it, or `None` if there is no page. The account then needs a save.
    pub fn give_up_page(&mut self) -> Option<String> {
        let page = Some(self.given_up).filter(|&page| page < self.pages)?;
        self.given_up += 1;
        self.changes += 1;
        Some(self.page_key(page))
    }

    /// The newest part of the history, oldest first. What is before it is on the pages.
    ///
    /// It has answers that aren't stored yet too. A broker tells only of those that
    /// [`stored`](Self::stored) gave, and of these right after [`open`](Self::open).
    #[must_use]
    pub fn recent(&self) -> &[Answer] {
        &self.recent
    }

    /// The keys of the stored pages, oldest first. [`read_page`] reads each.
    #[must_use]
    pub fn page_keys(&self) -> impl DoubleEndedIterator<Item = String> + '_ {
        let pages: Range<u64> = self.given_up..self.pages;
        pages.map(|page| self.page_key(page))
    }

    /// Whether `key` in the store is a page from before the account started over, which can be
    /// deleted.
    #[must_use]
    pub fn is_left_over(&self, key: &str) -> bool {
        let mut parts = key.splitn(4, ':');
        parts.next() == Some("orders")
            && parts
                .next()
                .and_then(|run| run.parse().ok())
                .is_some_and(|run: u64| run < self.stored_run)
            && parts.nth(1) == Some(&self.name)
    }

    /// The name comes last, since it may hold anything.
    fn page_key(&self, page: u64) -> String {
        format!("orders:{}:{page}:{}", self.run, self.name)
    }
}

/// A page of the history, oldest first, from what the store has under its key.
///
/// # Errors
///
/// Why it can't be read. The account and the other pages are none the worse for it.
pub fn read_page(stored: Option<&[u8]>) -> Result<Vec<Answer>, Unreadable> {
    let mut from = Reader::new(stored.ok_or(Unreadable::Damaged)?)?;
    let answers = Answer::read_all(&mut from)?;
    from.finish()?;
    Ok(answers)
}

fn write_page(answers: &[Answer]) -> Vec<u8> {
    let mut to = Writer::new();
    Answer::write_all(answers, &mut to);
    to.finish()
}

fn count(length: usize) -> u64 {
    u64::try_from(length).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
