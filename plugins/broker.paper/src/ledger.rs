//! The account together with what became of its orders, and how the store keeps both.

use std::ops::Range;

use crate::Time;
use crate::account::{Account, Answer, OpenOrder, Standing, Step};
use crate::amounts::Costs;

mod bytes;

pub(crate) use bytes::{Reader, Writer};

/// How many orders a page holds. Fewer than that are kept with the account.
pub(crate) const PAGE: usize = 128;
/// The most pages an account keeps, so its history has the last 2,048 orders and those after them. A
/// page takes about 10 KB, and the store writes its whole file at each save.
pub(crate) const MAX_PAGES: u64 = 16;

/// The most bytes of an account's id and of its market's name, and those of its currency. With longer
/// ones the fullest account is more than the store takes in one call.
pub(crate) const MAX_NAME: usize = 200;
/// The most bytes of a name that a node may claim, as the engine has it (its `MAX_CLAIM_BYTES`).
const MAX_CLAIM: usize = 64;
pub(crate) const MAX_CURRENCY: usize = 20;

/// Why a stored value can't be read. The value stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// The store gave an error in its place.
    Failed,
    /// A newer version of the broker wrote it.
    Newer,
    /// It isn't what was written, or something that should be there is missing: a page, or the
    /// account that pages belong to.
    Damaged,
    /// It is the account of another market, or has another id.
    Another,
    /// An account is there by now, though the first answer had none. It can be read.
    Found,
    /// Its id, its market or its currency is too long to be saved (see [`Title::fits`]).
    TooLong,
}

/// What to put in the store, from [`Ledger::save`].
#[derive(Clone, Debug, PartialEq)]
pub struct Save {
    /// Keys and their values, to be stored in this order, each only once the one before it is. The
    /// account comes last, so what it counts on is there.
    pub values: Vec<(String, Vec<u8>)>,
    run: u64,
    pages: u64,
    given_up: u64,
    newest_from: u64,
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
    /// The keys of pages the saved account no longer counts on, to be deleted.
    pub left_over: Vec<String>,
}

/// What an account is, whatever happens in it. All of it is saved, so accounts can be told apart and
/// moved by what the store has, without its keys.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Title {
    /// The account's own id, which never changes. It isn't a name for the user. It takes at most 200
    /// bytes.
    pub id: String,
    /// What tells its market from every other: the source and the symbol, such as
    /// `src.kraken:BTC/USD`. It takes at most 200 bytes.
    pub market: String,
    /// The currency of its cash, such as `USD`. It is empty if the source doesn't say it. It takes at
    /// most 20 bytes.
    pub currency: String,
}

/// An account with the history of its orders.
///
/// The history has the last answer to every order: its fill, its end or why it was refused. So the
/// name of any order the account took in is there or among those that rest.
///
/// # What a broker does with it
///
/// 1. It reads the value under [`key`](Self::key) and [opens](Self::open) the account with it. If
///    nothing is there, it reads the store's keys and [begins](Self::begin) a new one. If either
///    gives an error, it writes nothing and refuses every order. An order may have filled in the
///    last save before a restart without being told, so it also reads the
///    [pages of that save](Self::newest_page_keys) and tells what they have, too.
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
    title: Title,
    account: Account,
    /// How often it started over. Each time has pages of its own.
    run: u64,
    /// The `run` of the account in the store.
    stored_run: u64,
    /// How many pages of this run went to the store.
    pages: u64,
    /// How many of them, the oldest ones, were given up to make room, and how many of those the
    /// account in the store doesn't count on any more.
    given_up: u64,
    stored_given_up: u64,
    /// The first page that the last save in the store wrote, or would have. A restart right after it
    /// has nothing to tell from the pages before that.
    newest_from: u64,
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
    /// The key of the account with this [id](Title::id) in the store.
    #[must_use]
    pub fn key(id: &str) -> String {
        format!("account:{id}")
    }

    /// The name that a node claims the account with this [id](Title::id) by. The host takes at most
    /// [`MAX_CLAIM`] bytes, and an id can be longer. So this has the start of it, to be read in a log,
    /// and a sum of all of it. Any letter will do, as the host writes the name in hex where it is a
    /// file's.
    #[must_use]
    pub fn claim(id: &str) -> String {
        let sum = format!(":{:016x}", bytes::sum(id.as_bytes().iter()));
        let mut name = Self::key(id);
        let end = name.floor_char_boundary(MAX_CLAIM - sum.len());
        name.truncate(end);
        name.push_str(&sum);
        name
    }

    /// The account with this id in this [market](Title::market) from what the store answered for its
    /// [`key`](Self::key), or `None` if it said that nothing is there. It keeps the currency and the
    /// steps of prices and sizes it began with.
    ///
    /// The first price after that counts as one after a gap.
    ///
    /// # Errors
    ///
    /// Why there is no account to go on with, so nothing may be written over it. An error of the
    /// store's is one of them: it doesn't say whether there is an account.
    pub fn open<E>(
        id: &str,
        market: &str,
        answer: Result<Option<&[u8]>, E>,
    ) -> Result<Option<Self>, Unreadable> {
        let Some(stored) = answer.or(Err(Unreadable::Failed))? else {
            return Ok(None);
        };
        let mut from = Reader::new(stored)?;
        let title = Title::read(&mut from)?;
        if (&*title.id, &*title.market) != (id, market) {
            return Err(Unreadable::Another);
        }
        let account = Account::read(&mut from)?;
        let run = from.take().map(u64::from_le_bytes)?;
        let pages = from.take().map(u64::from_le_bytes)?;
        let given_up = from.take().map(u64::from_le_bytes)?;
        let newest_from = from.take().map(u64::from_le_bytes)?;
        let recent = Answer::read_all(&mut from)?;
        from.finish()?;
        // Numbers that no save has would name more pages than there can be.
        let kept = pages.checked_sub(given_up);
        if kept.is_none_or(|kept| kept > MAX_PAGES) || newest_from > pages {
            return Err(Unreadable::Damaged);
        }
        Ok(Some(Self {
            pages,
            given_up,
            stored_given_up: given_up,
            newest_from,
            recent,
            ..Self::with(title, (run, account))
        }))
    }

    /// A new account that holds what `fresh` does, once [`open`](Self::open) said that
    /// there is none. It needs a [save](Self::save) of its own before its first [step](Self::step): a
    /// page of its history without an account would look like an account that was lost. `keys` is what the store answered when it was asked for all its keys, and `run`
    /// how often the user had an account with this id start over.
    ///
    /// # Errors
    ///
    /// If the store couldn't say, or has an account with this id by now, as another node of the
    /// broker can save one meanwhile. Also if it only has pages of one. Then that account is lost and
    /// this isn't a new one. And if `title` doesn't [fit](Title::fits).
    pub fn begin<E>(
        title: Title,
        keys: Result<&[String], E>,
        (run, fresh): (u64, Account),
    ) -> Result<Self, Unreadable> {
        if !title.fits() {
            return Err(Unreadable::TooLong);
        }
        let keys = keys.or(Err(Unreadable::Failed))?;
        if keys.contains(&Self::key(&title.id)) {
            return Err(Unreadable::Found);
        }
        if keys.iter().any(|key| page_of(key, &title.id).is_some()) {
            return Err(Unreadable::Damaged);
        }
        Ok(Self {
            changes: 1,
            ..Self::with(title, (run, fresh))
        })
    }

    /// An account without a history.
    fn with(title: Title, (run, account): (u64, Account)) -> Self {
        Self {
            title,
            account,
            run,
            stored_run: run,
            pages: 0,
            given_up: 0,
            stored_given_up: 0,
            newest_from: 0,
            recent: Vec::new(),
            changes: 0,
            stored_changes: 0,
            untold: Vec::new(),
            answered: 0,
        }
    }

    /// How often it started over.
    #[must_use]
    pub fn run(&self) -> u64 {
        self.run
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
        // Much can change without an answer, as when a stop is reached.
        if !answers.is_empty() || before != self.account.without_prices() {
            self.changes += 1;
        }
        let last = answers.iter().filter(|answer| answer.is_last());
        self.recent.extend(last);
        self.tell_later(answers);
    }

    /// Goes on with what the account `fresh` holds at the time `now`, and ends the orders of the old
    /// one. Their answers are told like any other and aren't part of the history, which begins empty,
    /// so the save needs no more room than the one before. A restart right after that save tells only the
    /// new account. A row that was taken in before stays taken
    /// in. `run` is how often it started over then, which only grows.
    pub fn start_over(&mut self, now: Time, (run, fresh): (u64, Account)) {
        let ended = self.account.start_over(now, fresh);
        self.run = run.max(self.run + 1);
        self.pages = 0;
        self.given_up = 0;
        self.stored_given_up = 0;
        self.newest_from = 0;
        self.recent.clear();
        self.changes += 1;
        self.tell_later(ended);
    }

    fn tell_later(&mut self, answers: Vec<Answer>) {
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
        let given_up = self.given_up.max(pages.saturating_sub(MAX_PAGES));
        let mut to = Writer::new();
        self.title.write(&mut to);
        self.account.write(&mut to);
        to.put(self.run.to_le_bytes());
        to.put(pages.to_le_bytes());
        to.put(given_up.to_le_bytes());
        to.put(self.pages.to_le_bytes());
        Answer::write_all(rest, &mut to);
        values.push((Self::key(&self.title.id), to.finish()));
        Save {
            values,
            run: self.run,
            pages,
            given_up,
            newest_from: self.pages,
            changes: self.changes,
            answered: self.answered,
            open_orders: self.account.open_orders(),
            standing: self.account.standing(),
        }
    }

    /// Notes that the store has all of `save`, and gives what may be told now.
    pub fn stored(&mut self, save: Save) -> News {
        let mut left_over = Vec::new();
        self.stored_run = self.stored_run.max(save.run);
        self.stored_changes = self.stored_changes.max(save.changes);
        if save.run == self.run {
            self.newest_from = self.newest_from.max(save.newest_from);
            // What came since comes after them.
            while self.pages < save.pages {
                self.recent.drain(..PAGE);
                self.pages += 1;
            }
            let given_up = self.stored_given_up..save.given_up;
            left_over.extend(given_up.map(|page| self.page_key(page)));
            self.given_up = self.given_up.max(save.given_up);
            self.stored_given_up = self.stored_given_up.max(save.given_up);
        }
        // Those that came since wait for the next save.
        let since = self.answered - save.answered;
        let told = count(self.untold.len()).saturating_sub(since);
        let told = usize::try_from(told).unwrap_or(usize::MAX);
        News {
            answers: self.untold.drain(..told).collect(),
            open_orders: save.open_orders,
            standing: save.standing,
            left_over,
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

    /// The keys of the pages to read right after [`open`](Self::open), oldest first: the newest one,
    /// and all that came with the last save, as nobody may have been told what they have.
    #[must_use]
    pub fn newest_page_keys(&self) -> std::vec::IntoIter<String> {
        let newest = self.pages.saturating_sub(1);
        let from = self.newest_from.min(newest).max(self.given_up);
        let keys: Vec<_> = (from..self.pages).map(|page| self.page_key(page)).collect();
        keys.into_iter()
    }

    /// Whether `key` in the store is a page the saved account doesn't count on, from before it started
    /// over or one it gave up. Such a page can be deleted.
    #[must_use]
    pub fn is_left_over(&self, key: &str) -> bool {
        page_of(key, &self.title.id).is_some_and(|(run, page)| {
            run < self.stored_run
                || run == self.stored_run && run == self.run && page < self.stored_given_up
        })
    }

    /// The id comes last, since it may hold anything.
    fn page_key(&self, page: u64) -> String {
        format!("orders:{}:{page}:{}", self.run, self.title.id)
    }
}

impl Title {
    /// Whether each part is short enough for the fullest account to be saved.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.id.len() <= MAX_NAME
            && self.market.len() <= MAX_NAME
            && self.currency.len() <= MAX_CURRENCY
    }

    fn write(&self, to: &mut Writer) {
        for text in [&self.id, &self.market, &self.currency] {
            to.text(text);
        }
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, Unreadable> {
        Ok(Self {
            id: from.text()?.to_owned(),
            market: from.text()?.to_owned(),
            currency: from.text()?.to_owned(),
        })
    }
}

/// The run and the number of the page that `key` is, if it is one of the account with this `id`.
fn page_of(key: &str, id: &str) -> Option<(u64, u64)> {
    let mut parts = key.strip_prefix("orders:")?.splitn(3, ':');
    let run = parts.next()?.parse().ok()?;
    let page = parts.next()?.parse().ok()?;
    (parts.next() == Some(id)).then_some((run, page))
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
