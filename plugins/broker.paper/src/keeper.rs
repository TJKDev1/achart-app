//! Keeps the account in the store: reads it, takes in orders once it is there, and tells nothing
//! that isn't saved.
//!
//! # The claim
//!
//! Another window or another running copy of the app can have the workspace open too, with a node for
//! the same account. So the node claims the account when it is built, and only reads it once the host
//! says that it is its own. Only a read after that says for sure whether there is an account: before
//! it, the other node could still save one.
//!
//! While another node has it, nothing is read or written, orders are refused as `in-use`, and cancels
//! are dropped, since what rests by the time the node gets it is the other one's. It is claimed again
//! in an update that something else caused, at most every few seconds. What came with that update waits
//! for the answer, as the other node may be gone. If the host can't say whose it
//! is, as on a network share where nothing can be locked, there is no account, as after a read that
//! failed, and it is claimed again just as rarely.
//!
//! Once it is the node's own, it stays so until the node goes, and to claim it once more changes
//! nothing. There is one exception: after a save-as whose lock failed, another process can get it, and
//! the node only hears of that when it claims again. So it also claims an open account, every
//! [`BETWEEN_CHECKS`] at most, and saves nothing until the answer is there. If the account is another
//! node's by then, it is dropped with all that wasn't saved, and read anew once the node gets it back.
//!
//! That doesn't find every loss, nor at once:
//!
//! - On a live market the node notices one about ten seconds after the host knows of it, and later with
//!   a slow store. Until then both nodes write.
//! - The host may know of it much later itself, as it looks for a lost lock ever more rarely.
//! - Without an update the node checks nothing.
//! - If the other process closes again before the next check, the answer is yes, and the node writes its
//!   own account over what that process saved. It takes a lock that failed and two processes one after
//!   the other, and it ends once the host itself holds the account (engine ADR 0107).
//!
//! # Reading
//!
//! The account is read at the first update after that. Nothing is there to tell until then, so the
//! orders wait. With it come the pages that its last save wrote, since that save may have had answers
//! that were never told.
//!
//! If the store says that nothing is saved, and has no pages of such an account either, a new one
//! begins, as soon as the steps of its market are known. The store lists its keys right before that,
//! so an account that another node saved meanwhile is found and read. The new one is saved before it
//! takes its first order or price, and told once it is. So is one that starts over.
//!
//! An order that waited for ten seconds and still has no account is refused, however long the steps
//! or an answer of the store take.
//!
//! If the read fails, nothing is written and new orders are refused, since there may be an account
//! that the next read finds. A damaged one looks the same as a store that fails for a moment, so it
//! is read again, but only in an update that something else caused, and at most every few seconds.
//! The answer to a read brings an update of its own, and reading in that one would never end.
//!
//! # Saving
//!
//! What happened is saved before it is told, one value after another. A value that the store refuses
//! is written again at once, since another copy of the app may have been in the way. If that goes on,
//! nobody knows what the store has. So the account is dropped with all it didn't tell, and read
//! again. The saved one says whether the last save arrived after all:
//!
//! - If it did, its history has what became of the orders.
//! - If not, the orders are refused, and cancels are done again.
//!
//! # Old pages
//!
//! A reset leaves the pages of the old account behind. They are deleted once the new one is saved,
//! or after the next start, a few in each update. If the store is full, all of them go at once, and
//! a save waits until it is known which there are.

use achart_sdk::host::source::ConnectionState;
use achart_sdk::host::{ErrorKind, HostError, LogLevel, log};

use crate::ledger::{News, Save, Unreadable, read_page};
use crate::store::{Answered, Pending, Store};
use crate::{
    Account, Answer, Bar, Costs, Ledger, Market, Name, OpenOrder, Prices, Row, Standing, Step,
    Time, Title,
};

/// How long an order waits for the account at most, in nanoseconds. The price it was meant for may be
/// long gone after that.
const LONGEST_WAIT: Time = 10_000_000_000;
/// The least time between a read or a claim that failed and the next, in nanoseconds.
const BETWEEN_READS: Time = 5_000_000_000;
/// The least time between two claims of an open account, in nanoseconds.
const BETWEEN_CHECKS: Time = 10_000_000_000;
/// How often a value is written before the account is dropped.
const WRITES: u32 = 3;
/// How many saves an update begins at most. Another follows only if a full store refused the one before
/// at once and old pages went for it: first those left over, then the account's 16 one at a time.
const SAVES: u32 = 18;
/// How many old pages an update deletes. The store may write its whole file for each.
const DELETES: usize = 4;

/// The account the settings ask for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Wanted {
    /// See [`Title`].
    pub(crate) id: String,
    pub(crate) market: String,
    pub(crate) costs: Costs,
    /// The cash a new one starts with.
    pub(crate) balance: f64,
    /// How often the user had it start over.
    pub(crate) resets: u64,
}

/// A row that isn't in the saved account.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sent {
    pub(crate) row: Row,
    /// Whether it came from `orders`.
    pub(crate) strategy: bool,
    /// When it came.
    since: Time,
}

/// What one update of the node brought.
#[derive(Debug, Default)]
pub(crate) struct Update {
    pub(crate) now: Time,
    /// Whether an input brought something, so the update isn't only one for an answer of the store.
    pub(crate) has_cause: bool,
    /// The market, once its steps are known.
    pub(crate) market: Option<Market>,
    /// Whether no account can begin with what the source says of its market.
    pub(crate) is_unusable: bool,
    /// The currency of its prices, if the source says it.
    pub(crate) currency: Option<String>,
    /// See [`Step`].
    pub(crate) strategy_reset: bool,
    pub(crate) strategy_rows: Vec<Row>,
    pub(crate) prices: Prices,
    pub(crate) hand_rows: Vec<Row>,
    /// The newest bar, which an account that was just read hasn't seen.
    pub(crate) newest: Option<Bar>,
}

/// What may be told after an update.
#[derive(Debug, Default)]
pub(crate) struct Told {
    /// The account that was just read or began.
    pub(crate) opened: Option<Opened>,
    /// What was saved since.
    pub(crate) news: Vec<News>,
    /// The orders refused because there is no account.
    pub(crate) refused: Vec<Sent>,
    /// Those refused because another node has it.
    pub(crate) in_use: Vec<Sent>,
}

/// An account as it was saved.
#[derive(Debug)]
pub(crate) struct Opened {
    /// The newest part of its history, oldest first.
    pub(crate) history: Vec<Answer>,
    pub(crate) open_orders: Vec<OpenOrder>,
    pub(crate) standing: Standing,
    pub(crate) market: Market,
}

/// How far the account is.
#[derive(Debug)]
enum State {
    /// Whether it is this node's own is on its way.
    Claiming(Pending<bool>),
    /// Another node has it. It is claimed again once this time has come.
    Taken(Time),
    /// It isn't read. It is claimed and read again once this time has come, or never if there is none.
    Unread(Option<Time>),
    /// The read is on its way.
    Reading(Pending<Option<Vec<u8>>>),
    /// It is read, and the newest pages of its history are on their way.
    Paging(Box<Paging>),
    /// Nothing is saved under its key, and the steps of its market aren't known.
    New,
    /// It can begin once the store says that none of its keys belong to such an account.
    Listing(Pending<Vec<String>>),
    Open(Box<Open>),
}

#[derive(Debug)]
struct Paging {
    ledger: Ledger,
    /// The pages still to be asked for, and the one on its way.
    keys: std::vec::IntoIter<String>,
    answer: Pending<Option<Vec<u8>>>,
    /// What the pages before had, oldest first.
    history: Vec<Answer>,
}

#[derive(Debug)]
struct Open {
    ledger: Ledger,
    saving: Option<Saving>,
    /// Whether it has seen no price since it was read or began.
    is_fresh: bool,
}

/// A save on its way.
#[derive(Debug)]
struct Saving {
    save: Save,
    /// How many of its values the store has, and how often it was asked to take the next.
    stored: usize,
    writes: u32,
    answer: Answered<Pending<()>>,
}

/// What became of a save.
enum Outcome {
    /// It is still on its way.
    Waits,
    Stored,
    /// The store is full.
    Full,
    Failed,
}

/// What an account took in that isn't saved yet.
#[derive(Debug, Default)]
struct Taken {
    rows: Vec<Sent>,
    /// Whether the strategy started over.
    strategy_reset: bool,
}

impl Taken {
    /// Adds what came `since`.
    fn add(&mut self, mut since: Self) {
        self.rows.append(&mut since.rows);
        self.strategy_reset |= since.strategy_reset;
    }
}

/// What a save that went wrong was about.
#[derive(Debug)]
struct Doubt {
    /// What it had, and what came after it.
    saved: Taken,
    since: Taken,
}

/// The account, or the way to it.
#[derive(Debug)]
pub(crate) struct Keeper<S> {
    wanted: Wanted,
    store: S,
    state: State,
    /// When the host last said that the account is this node's own, and its answer on the way for an
    /// open one.
    claimed: Time,
    checking: Option<Pending<bool>>,
    /// What was last said of the account.
    reported: Option<ConnectionState>,
    /// What waits for the account.
    waiting: Taken,
    /// What the account took in that the save on its way has, and what since.
    saving: Taken,
    unsaved: Taken,
    doubt: Option<Doubt>,
    /// Whether the account is new or started over. Then it is told with its first save.
    is_new: bool,
    /// The store's keys on their way, to look for old pages, and those found.
    looking: Option<Pending<Vec<String>>>,
    left_over: Vec<String>,
}

impl<S: Store> Keeper<S> {
    /// The way to the account that is `wanted`, which it claims. Make it in Init, or a node that is
    /// built again loses the name it held.
    pub(crate) fn new(wanted: Wanted, store: S) -> Self {
        let mut keeper = Self {
            wanted,
            store,
            state: State::Unread(None),
            claimed: Time::MIN,
            checking: None,
            reported: None,
            waiting: Taken::default(),
            saving: Taken::default(),
            unsaved: Taken::default(),
            doubt: None,
            is_new: false,
            looking: None,
            left_over: Vec::new(),
        };
        keeper.state = if keeper.wanted.title("").fits() {
            keeper
                .claim(Time::MIN)
                .map_or_else(|without| without, State::Claiming)
        } else {
            too_long()
        };
        keeper
    }

    /// Claims the account at the time `now`, or gives the state without it.
    fn claim(&mut self, now: Time) -> Result<Pending<bool>, State> {
        let answer = self.store.claim(&Ledger::claim(&self.wanted.id));
        answer.map_err(|error| unclaimed(&error, now))
    }

    /// Claims the account if it is time for that, and asks for it once it is this node's own.
    fn go_on_claiming(&mut self, update: &Update) {
        let again = match self.state {
            State::Taken(again) => Some(again),
            State::Unread(again) => again,
            State::Claiming(_)
            | State::Reading(_)
            | State::Paging(_)
            | State::New
            | State::Listing(_)
            | State::Open(_) => None,
        };
        if update.has_cause && again.is_some_and(|again| update.now >= again) {
            let claiming = self.claim(update.now);
            self.state = claiming.map_or_else(|without| without, State::Claiming);
        }
        if let State::Claiming(answer) = &mut self.state
            && let Some(answer) = answer.take()
        {
            self.state = match self.hear_claim(answer, update.now) {
                Ok(()) => match self.store.get(&Ledger::key(&self.wanted.id)) {
                    Ok(answer) => State::Reading(answer),
                    Err(error) => failed(error.kind, update.now),
                },
                Err(without) => without,
            };
        }
    }

    /// Takes the host's `answer` to a claim, and gives the state without the account if it isn't this
    /// node's own.
    fn hear_claim(&mut self, answer: Answered<bool>, now: Time) -> Result<(), State> {
        match answer {
            Ok(true) => {
                self.claimed = now;
                Ok(())
            }
            Ok(false) => Err(State::Taken(now.saturating_add(BETWEEN_READS))),
            Err(error) => Err(unclaimed(&error, now)),
        }
    }

    /// Claims an open account again if it is time for that, and gives it up if it isn't this node's own
    /// any more. That waits for a save on its way, and the next save for the answer. So it is known of
    /// everything that the account took in whether the store has it.
    fn check_claim(&mut self, now: Time) {
        let State::Open(open) = &self.state else {
            return;
        };
        // The clock can also go back.
        let is_due = now.abs_diff(self.claimed) >= BETWEEN_CHECKS.unsigned_abs();
        if self.checking.is_none() && open.saving.is_none() && is_due {
            match self.claim(now) {
                Ok(answer) => self.checking = Some(answer),
                Err(without) => self.lose(without),
            }
        }
        if let Some(answer) = self.checking.as_mut().and_then(Pending::take) {
            self.checking = None;
            if let Err(without) = self.hear_claim(answer, now) {
                self.lose(without);
            }
        }
    }

    /// Drops the open account for the state `without` it. What it took in and didn't save waits again,
    /// as if it had come now.
    fn lose(&mut self, without: State) {
        self.state = without;
        let mut lost = std::mem::take(&mut self.unsaved);
        lost.add(std::mem::take(&mut self.waiting));
        self.waiting = lost;
    }

    /// Takes in what `update` brought, and gives what may be told.
    pub(crate) fn update(&mut self, update: Update) -> Told {
        let mut told = Told::default();
        self.note_rows(&update);
        self.take_keys();
        self.settle(update.now, &mut told);
        if !matches!(self.state, State::Open(_)) {
            self.read(&update, &mut told);
        }
        self.check_claim(update.now);
        if self.is_new {
            self.save(update.now, &mut told);
        }
        match &mut self.state {
            // A new one takes nothing in before the store has it. A page of its history would come first
            // otherwise, and without an account that looks like one that was lost.
            State::Open(open) if !self.is_new => {
                let is_fresh = std::mem::take(&mut open.is_fresh);
                let newest = update.newest.filter(|_| is_fresh).map(Prices::Jump);
                let taken = std::mem::take(&mut self.waiting);
                open.ledger
                    .step(&taken.step(update.now, newest.unwrap_or(update.prices)));
                self.unsaved.add(taken);
                self.save(update.now, &mut told);
                self.clean_up();
            }
            State::Unread(_) => told.refused.extend(self.waiting.take_orders(|_| true)),
            State::Taken(_) => self.refuse_in_use(&mut told),
            // Also if another node had it, as it may be gone. A cancel then waits for the answer.
            State::Open(_)
            | State::Claiming(_)
            | State::Reading(_)
            | State::Paging(_)
            | State::New
            | State::Listing(_) => {
                let late = self.waiting.take_orders(|sent| sent.is_late(update.now));
                told.refused.extend(late);
            }
        }
        self.report(update.is_unusable);
        told
    }

    /// Refuses the orders that wait, as another node has the account, and drops the rest: a cancel or a
    /// strategy that starts over would end what that node placed, once this one gets the account.
    fn refuse_in_use(&mut self, told: &mut Told) {
        let mut waiting = std::mem::take(&mut self.waiting);
        told.in_use.extend(waiting.take_orders(|_| true));
        if let Some(doubt) = &mut self.doubt {
            doubt.saved.keep_orders();
            doubt.since.keep_orders();
        }
    }

    /// Says how far the account is, if that changed. While it is claimed or read once more, what was
    /// said before still holds, or the panels would show something else every few seconds. A new one
    /// that can't begin, as its market `is_unusable`, isn't on its way.
    fn report(&mut self, is_unusable: bool) {
        let before = self.reported.unwrap_or(ConnectionState::Connecting);
        let state = match self.state {
            State::Open(_) if !self.is_new => ConnectionState::Connected,
            State::Taken(_) => ConnectionState::Offline,
            State::Unread(_) => ConnectionState::Error,
            State::New if is_unusable => ConnectionState::Error,
            State::New => ConnectionState::Connecting,
            State::Reading(_) | State::Paging(_) | State::Listing(_) | State::Open(_)
                if before == ConnectionState::Offline =>
            {
                ConnectionState::Connecting
            }
            State::Claiming(_)
            | State::Reading(_)
            | State::Paging(_)
            | State::Listing(_)
            | State::Open(_) => before,
        };
        if self.reported != Some(state) {
            self.reported = Some(state);
            self.store.report(state);
        }
    }

    /// Whether a new account waits for the steps of its market.
    pub(crate) fn waits_for_market(&self) -> bool {
        matches!(self.state, State::New)
    }

    /// Adds the rows to those that wait. What a strategy that starts over sent before to open a
    /// position is dropped, as it knows nothing of it any more.
    fn note_rows(&mut self, update: &Update) {
        if update.strategy_reset {
            self.waiting.strategy_reset = true;
            self.waiting.rows.retain(|sent| !sent.opens_for_strategy());
        }
        let strategy = update.strategy_rows.iter().map(|&row| (row, true));
        let by_hand = update.hand_rows.iter().map(|&row| (row, false));
        let sent = strategy.chain(by_hand);
        let sent = sent.map(|sent| Sent::new(sent, update.now));
        self.waiting.rows.extend(sent);
    }

    /// Goes on with the read as far as the store's answers allow, once the account is this node's.
    fn read(&mut self, update: &Update, told: &mut Told) {
        self.go_on_claiming(update);
        if let State::Reading(answer) = &mut self.state
            && let Some(answer) = answer.take()
        {
            self.take_account(&answer, update, told);
        }
        self.read_pages(update.now, told);
        let Some(market) = update.market else {
            return;
        };
        if matches!(self.state, State::New) {
            self.state = match self.store.keys() {
                Ok(answer) => State::Listing(answer),
                Err(error) => failed(error.kind, update.now),
            };
        }
        if let State::Listing(answer) = &mut self.state
            && let Some(answer) = answer.take()
        {
            match answer {
                Ok(keys) => self.begin(&keys, market, (update, told)),
                Err(error) => self.state = failed(error.kind, update.now),
            }
        }
    }

    /// Reads one page after another, and opens the account once all are there. It ends, as each round
    /// takes one of the keys, and an account has at most 16 ([`MAX_PAGES`](crate::ledger::MAX_PAGES)).
    fn read_pages(&mut self, now: Time, told: &mut Told) {
        while let State::Paging(paging) = &mut self.state
            && let Some(answer) = paging.answer.take()
        {
            let next = answer.map(|page| {
                paging.history.extend(page_in(page.as_deref()));
                paging.keys.next().map(|key| self.store.get(&key))
            });
            match next {
                Ok(Some(Ok(answer))) => paging.answer = answer,
                Ok(None) => {
                    let ledger = paging.ledger.clone();
                    let history = std::mem::take(&mut paging.history);
                    self.open(ledger, &history, (now, told));
                }
                Err(error) | Ok(Some(Err(error))) => self.state = failed(error.kind, now),
            }
        }
    }

    /// Begins a new account in `market`, if none of the store's `keys` belong to one.
    fn begin(&mut self, keys: &[String], market: Market, (update, told): (&Update, &mut Told)) {
        let begun = self.wanted.fresh(market).map(|fresh| {
            let title = self
                .wanted
                .title(update.currency.as_deref().unwrap_or_default());
            Ledger::begin(title, Ok::<_, ErrorKind>(keys), (self.wanted.resets, fresh))
        });
        match begun {
            Some(Ok(ledger)) => self.open(ledger, &[], (update.now, told)),
            Some(Err(Unreadable::TooLong)) => self.state = too_long(),
            // One that is there by now is found by the next read.
            Some(Err(_)) | None => self.state = failed(ErrorKind::Failed, update.now),
        }
    }

    /// Opens the account that the store answered with, or asks whether there is really none.
    fn take_account(
        &mut self,
        answer: &Answered<Option<Vec<u8>>>,
        update: &Update,
        told: &mut Told,
    ) {
        let kind = answer.as_ref().err().map(|error| error.kind);
        let Wanted { id, market, .. } = &self.wanted;
        let opened = match answer {
            Ok(value) => Ledger::open(id, market, Ok::<_, ErrorKind>(value.as_deref())),
            Err(error) => Ledger::open(id, market, Err(error.kind)),
        };
        match opened {
            Ok(Some(ledger)) => {
                let mut keys = ledger.newest_page_keys();
                match keys.next().map(|key| self.store.get(&key)) {
                    None => self.open(ledger, &[], (update.now, told)),
                    Some(Ok(answer)) => {
                        self.state = State::Paging(Box::new(Paging {
                            ledger,
                            keys,
                            answer,
                            history: Vec::new(),
                        }));
                    }
                    Some(Err(error)) => self.state = failed(error.kind, update.now),
                }
            }
            Ok(None) => {
                self.settle_doubt(&[], told);
                self.state = State::New;
            }
            Err(_) => self.state = failed(kind.unwrap_or(ErrorKind::Failed), update.now),
        }
    }

    /// Says what became of the rows of a save that went wrong, now that the account is read and `known`
    /// has the names of its orders.
    ///
    /// The save may have arrived and the account have changed since, as when another node had it. So one
    /// of its orders is enough to tell, as a save arrives whole. One that has only cancels is done again,
    /// which changes nothing if it did arrive.
    fn settle_doubt(&mut self, known: &[Name], told: &mut Told) {
        let Some(doubt) = self.doubt.take() else {
            return;
        };
        let mut names = doubt.saved.rows.iter().filter_map(Sent::name);
        let mut lost = if names.any(|name| known.contains(&name)) {
            Taken::default()
        } else {
            doubt.saved
        };
        lost.add(doubt.since);
        // Nothing of this is in the account. A cancel is never lost, so it is done again.
        told.refused.extend(lost.take_orders(|_| true));
        lost.add(std::mem::take(&mut self.waiting));
        self.waiting = lost;
    }

    /// Goes on with the account in `ledger`, or with a new one if the user reset it. `pages` is the part
    /// of its history before what it has itself.
    fn open(&mut self, mut ledger: Ledger, pages: &[Answer], (now, told): (Time, &mut Told)) {
        let ended = pages
            .iter()
            .chain(ledger.recent())
            .map(|answer| answer.name);
        let rests = ledger.account().open_orders().into_iter();
        let known: Vec<_> = ended.chain(rests.map(|order| order.name)).collect();
        self.settle_doubt(&known, told);
        // Those are of the account that was open before.
        self.left_over.clear();
        ledger.set_costs(self.wanted.costs);
        let market = ledger.account().market();
        if self.wanted.resets > ledger.run()
            && let Some(fresh) = self.wanted.fresh(market)
        {
            ledger.start_over(now, (self.wanted.resets, fresh));
        }
        self.is_new = ledger.needs_save();
        self.look_for_pages();
        if !self.is_new {
            told.opened = Some(Opened {
                history: [pages, ledger.recent()].concat(),
                open_orders: ledger.account().open_orders(),
                standing: ledger.account().standing(),
                market,
            });
        }
        for sent in &mut self.waiting.rows {
            sent.row.late = sent.is_late(now);
        }
        self.state = State::Open(Box::new(Open {
            ledger,
            saving: None,
            is_fresh: true,
        }));
    }

    /// Asks the store for its keys, to find what the account left behind.
    fn look_for_pages(&mut self) {
        // If that fails, they only take room until the next start.
        self.looking = self.store.keys().ok();
    }

    /// Picks the pages that the open account left behind from the store's keys, once they are there.
    fn take_keys(&mut self) {
        if let State::Open(open) = &self.state
            && let Some(answer) = self.looking.as_mut().and_then(Pending::take)
        {
            self.looking = None;
            let mut keys = answer.unwrap_or_default();
            keys.retain(|key| open.ledger.is_left_over(key));
            self.left_over = keys;
        }
    }

    /// Deletes some of those pages.
    fn clean_up(&mut self) {
        if self.checking.is_some() {
            return;
        }
        let kept = self.left_over.len().saturating_sub(DELETES);
        for page in self.left_over.drain(kept..) {
            let _deleted = self.store.delete(&page);
        }
    }

    /// Saves what isn't, if nothing is on its way.
    fn save(&mut self, now: Time, told: &mut Told) {
        for _ in 0..SAVES {
            let State::Open(open) = &mut self.state else {
                return;
            };
            if open.saving.is_some() {
                return;
            }
            if !open.ledger.needs_save() {
                self.unsaved = Taken::default();
                return;
            }
            if self.checking.is_some() {
                return;
            }
            open.saving = Some(Saving::new(open.ledger.save(), &mut self.store));
            self.saving = std::mem::take(&mut self.unsaved);
            // The store can refuse it at once.
            self.settle(now, told);
        }
    }

    /// Takes the store's answer to a save on its way.
    fn settle(&mut self, now: Time, told: &mut Told) {
        let State::Open(open) = &mut self.state else {
            return;
        };
        let Some(mut saving) = open.saving.take() else {
            return;
        };
        let room = match saving.go_on(&mut self.store) {
            Outcome::Waits => {
                open.saving = Some(saving);
                return;
            }
            // Which pages can go isn't known yet.
            Outcome::Full if self.looking.is_some() => {
                open.saving = Some(saving);
                return;
            }
            Outcome::Stored => {
                self.saving = Taken::default();
                self.tell(saving.save, told);
                return;
            }
            Outcome::Full if self.left_over.is_empty() => {
                open.ledger.give_up_page().into_iter().collect()
            }
            Outcome::Full => std::mem::take(&mut self.left_over),
            Outcome::Failed => Vec::new(),
        };
        let mut taken = std::mem::take(&mut self.saving);
        if room.is_empty() {
            self.doubt = Some(Doubt {
                saved: taken,
                since: std::mem::take(&mut self.unsaved),
            });
            self.state = failed(ErrorKind::Failed, now);
            return;
        }
        for page in room {
            let _deleted = self.store.delete(&page);
        }
        // The next save has what this one had.
        taken.add(std::mem::take(&mut self.unsaved));
        self.unsaved = taken;
    }

    /// Tells what `save` has, which the store took.
    fn tell(&mut self, save: Save, told: &mut Told) {
        let State::Open(open) = &mut self.state else {
            return;
        };
        let news = open.ledger.stored(save);
        for page in &news.left_over {
            // If that fails, the page only takes room until the account is read again.
            let _deleted = self.store.delete(page);
        }
        let market = open.ledger.account().market();
        if std::mem::take(&mut self.is_new) {
            self.look_for_pages();
            told.opened = Some(Opened {
                history: Vec::new(),
                open_orders: news.open_orders.clone(),
                standing: news.standing,
                market,
            });
        }
        told.news.push(news);
    }
}

impl Wanted {
    /// A new account in `market`, or `None` if the balance can't be.
    fn fresh(&self, market: Market) -> Option<Account> {
        Account::new(market, self.costs, self.balance)
    }

    fn title(&self, currency: &str) -> Title {
        Title {
            id: self.id.clone(),
            market: self.market.clone(),
            currency: currency.to_owned(),
        }
    }
}

impl Sent {
    /// `row`, which came at `now`, from `orders` if `strategy` is set.
    pub(crate) fn new((row, strategy): (Row, bool), now: Time) -> Self {
        Self {
            row,
            strategy,
            since: now,
        }
    }

    /// The name of the order. No order has that of a cancel, whose time is its own.
    fn name(&self) -> Option<Name> {
        Some(Name {
            strategy: self.strategy,
            time: self.row.time,
            id: self.row.id?,
        })
    }

    fn cancels(&self) -> bool {
        self.row.cancels.is_some()
    }

    /// Whether it waits for the account too long at `now`.
    fn is_late(&self, now: Time) -> bool {
        now.saturating_sub(self.since) > LONGEST_WAIT
    }

    fn opens_for_strategy(&self) -> bool {
        let buys = self.row.quantity.is_some_and(f64::is_sign_positive);
        self.strategy && buys && !self.cancels()
    }
}

impl Taken {
    /// Takes out the orders that `is_meant` picks and leaves the cancels.
    fn take_orders(&mut self, is_meant: impl Fn(&Sent) -> bool) -> impl Iterator<Item = Sent> {
        self.rows
            .extract_if(.., move |sent| !sent.cancels() && is_meant(sent))
    }

    /// Drops all but the orders.
    fn keep_orders(&mut self) {
        self.rows.retain(|sent| !sent.cancels());
        self.strategy_reset = false;
    }

    /// The step in which the account takes it in.
    fn step(&self, now: Time, prices: Prices) -> Step {
        let of = |strategy: bool| {
            let rows = self.rows.iter().filter(|sent| sent.strategy == strategy);
            rows.map(|sent| sent.row).collect()
        };
        Step {
            now,
            strategy_reset: self.strategy_reset,
            strategy_rows: of(true),
            prices,
            hand_rows: of(false),
        }
    }
}

impl Saving {
    fn new(save: Save, store: &mut impl Store) -> Self {
        let mut saving = Self {
            save,
            stored: 0,
            writes: 0,
            answer: Ok(Pending::new(|| None)),
        };
        saving.write(store);
        saving
    }

    /// Asks `store` to take the next value.
    fn write(&mut self, store: &mut impl Store) {
        if let Some((key, value)) = self.save.values.get(self.stored) {
            self.writes += 1;
            self.answer = store.set(key, value);
        }
    }

    /// Goes on as far as the store's answers allow. It ends, as each round stores a value or counts as
    /// one of the few writes a value gets.
    fn go_on(&mut self, store: &mut impl Store) -> Outcome {
        loop {
            // An error stays, so it is there again if this is asked once more.
            if let Ok(answer) = &mut self.answer {
                match answer.take() {
                    Some(Ok(())) => {}
                    Some(Err(error)) => self.answer = Err(error),
                    None => return Outcome::Waits,
                }
            }
            match self.answer.as_ref().map_err(|error| error.kind) {
                Ok(_) => {
                    self.stored += 1;
                    self.writes = 0;
                }
                Err(ErrorKind::TooLarge) => return Outcome::Full,
                Err(_) if self.writes >= WRITES => return Outcome::Failed,
                Err(_) => {}
            }
            if self.stored == self.save.values.len() {
                return Outcome::Stored;
            }
            self.write(store);
        }
    }
}

/// The answers on the page the store has as `stored`. If it can't be read, the account goes on
/// without it, as it doesn't count on it.
fn page_in(stored: Option<&[u8]>) -> Vec<Answer> {
    read_page(stored).unwrap_or_else(|problem| {
        log(
            LogLevel::Error,
            &format!("A page of the account's history can't be read: {problem:?}"),
        );
        Vec::new()
    })
}

/// No account, and none later, as it couldn't be saved once it is full.
fn too_long() -> State {
    log(
        LogLevel::Error,
        "The account's id, its market's name or its currency is too long to be saved.",
    );
    State::Unread(None)
}

/// No account at the time `now`, since the host couldn't say whose it is. That isn't the word for one
/// that another node has, since the user would look for a second copy of the app that isn't there.
fn unclaimed(error: &HostError, now: Time) -> State {
    log(
        LogLevel::Error,
        &format!("The account can't be claimed: {}", error.message),
    );
    failed(error.kind, now)
}

/// No account, after an error of the kind `kind` at the time `now`. What the user didn't allow isn't
/// tried again.
fn failed(kind: ErrorKind, now: Time) -> State {
    let is_final = kind == ErrorKind::Denied;
    State::Unread((!is_final).then_some(now.saturating_add(BETWEEN_READS)))
}

#[cfg(test)]
mod tests;
