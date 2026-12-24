//! The account: what it holds, the orders that rest and what one step does to them.

use std::collections::BTreeSet;

use achart_trading::reason;

use crate::Time;
use crate::amounts::{Costs, Market, Round, Side};
use crate::orders::{Expired, Life, Name, OWN_IDS, Order, Row, Sold};
use crate::prices::Prices;

/// The most orders that rest at once, so that a saved account stays under what the store takes in
/// one call.
const MAX_RESTING: usize = 200;
/// How many more sales may rest, and as many again at the market. The user can always get out.
const ROOM_TO_SELL: usize = 50;
/// The most expired sales that a row can still replace, for the same reason. The newest are kept.
const MAX_EXPIRED: usize = 30;
/// The most sales beside a stop or a target that an account remembers, for the same reason. One bar can
/// bring more. A row that moves an order and could be from before one that is forgotten is refused,
/// since nothing says how large the order may be.
const MAX_SOLD: usize = 20;
/// The most names of one input at one time, for the same reason. The stops and targets that its orders
/// leave count too, so it can be fewer orders once some have filled.
const MAX_AT_ONE_TIME: usize = 200;

/// What one update of the node brought.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// The time of the update.
    pub now: Time,
    /// Whether `orders` was reset. The strategy's opening orders are cancelled then, as a strategy
    /// that starts over knows nothing of them, and its closing ones stay. Engine ADR 0106 does so
    /// with live orders, and paper follows it to try the path a live order takes.
    pub strategy_reset: bool,
    /// The rows appended to `orders`, in order. Never those of a reset.
    pub strategy_rows: Vec<Row>,
    /// What came of the prices.
    pub prices: Prices,
    /// The rows appended to `hand_orders`, in order.
    pub hand_rows: Vec<Row>,
}

/// News about one order, as a row of `fills` or `hand_fills`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    /// The order. One of a strategy goes to `fills`, and one by hand to `hand_fills`.
    pub name: Name,
    /// The newest bar's time for an order of a strategy, and the step's for one by hand.
    pub time: Time,
    /// What filled, below 0 for a sale, or 0. An order that was cut down has only what it traded.
    pub quantity: f64,
    /// What each unit cost or brought in, if it filled.
    pub price: Option<f64>,
    /// What still rests, below 0 for a sale, or 0 once the order ended.
    pub remaining: f64,
    /// The fee paid on this fill.
    pub fee: f64,
    /// The size the order was placed with, below 0 for a sale, also if it was cut down or ended since.
    /// It is what a refused row asked for, or `None` if that was no number. Nothing may show it as
    /// bought or sold, which only `quantity` was.
    pub asked: Option<f64>,
    /// The order's limit.
    pub limit: Option<f64>,
    /// The price the order waits for, or waited for.
    pub stop: Option<f64>,
    /// Whether the order can only make the position smaller. A refused replacement of one that does
    /// says so too, whatever its row asked for.
    pub closes: bool,
    /// The time of the order that a stop or a target came with, which what takes its place keeps. A
    /// stop placed on its own has its own time, and any other order none.
    pub of: Option<Time>,
    /// Why the order was refused, ended without a fill or is smaller than it was asked for.
    pub reason: Option<Reason>,
}

impl Answer {
    /// Whether the order has ended or was refused. Of any other it is known that it rests.
    pub(crate) fn is_last(&self) -> bool {
        self.remaining == 0.0
    }
}

/// Why an order was refused, ended without a fill or is smaller than it was asked for.
///
/// It is saved by its place here, so a new one goes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Its row is dated before the last one of its input or waited too long, or it was to replace an order and its own
    /// `until` has passed.
    Late,
    /// A number or its id can't be: a buy that closes, a stop-loss above the price, NaN.
    Invalid,
    /// It is under the market's smallest order.
    TooSmall,
    /// The account can't hold as much.
    TooLarge,
    /// The free cash doesn't cover it.
    NoCash,
    /// Cut down to what the cash paid for, since the price was worse than the order counted with.
    CutToCash,
    /// Nothing is held that another order doesn't claim.
    NothingFree,
    /// Cut down to what is held and no other order claims.
    CutToFree,
    /// No price has arrived yet that a market order could count with.
    NoPrice,
    /// Too many orders rest.
    TooMany,
    /// The order it replaces has ended.
    Gone,
    /// Another order took its place.
    Replaced,
    /// A row cancelled it.
    Cancelled,
    /// Its strategy or the account started over.
    Reset,
    /// Its time is over, whatever else happened to it then. A new order whose `until` has passed says
    /// so in its first answer.
    Expired,
    /// The position it would make smaller is gone.
    Closed,
    /// Its stop or its target sold all that both would have.
    PartnerFilled,
}

impl Reason {
    /// The word for it in a broker's `reason` column.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Late => reason::LATE,
            Self::Invalid => reason::INVALID,
            Self::TooSmall => reason::TOO_SMALL,
            Self::TooLarge => reason::TOO_LARGE,
            Self::NoCash => reason::NO_CASH,
            Self::CutToCash => reason::CUT_TO_CASH,
            Self::NothingFree => reason::NOTHING_FREE,
            Self::CutToFree => reason::CUT_TO_FREE,
            Self::NoPrice => reason::NO_PRICE,
            Self::TooMany => reason::TOO_MANY,
            Self::Gone => reason::GONE,
            Self::Replaced => reason::REPLACED,
            Self::Cancelled => reason::CANCELLED,
            Self::Reset => reason::RESET,
            Self::Expired => reason::EXPIRED,
            Self::Closed => reason::FLAT,
            Self::PartnerFilled => reason::PARTNER_FILLED,
        }
    }

    pub(crate) const ALL: [Self; 17] = [
        Self::Late,
        Self::Invalid,
        Self::TooSmall,
        Self::TooLarge,
        Self::NoCash,
        Self::CutToCash,
        Self::NothingFree,
        Self::CutToFree,
        Self::NoPrice,
        Self::TooMany,
        Self::Gone,
        Self::Replaced,
        Self::Cancelled,
        Self::Reset,
        Self::Expired,
        Self::Closed,
        Self::PartnerFilled,
    ];
}

/// An order that rests, as a row of `open_orders`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenOrder {
    /// The order.
    pub name: Name,
    /// The size, below 0 for a sale.
    pub remaining: f64,
    /// Its limit.
    pub limit: Option<f64>,
    /// The price it waits for.
    pub stop: Option<f64>,
    /// The last time it rests at, or `None` for one bar.
    pub until: Option<Time>,
    /// Whether it can only make the position smaller.
    pub closes: bool,
    /// The price at which what it buys is sold again.
    pub stop_loss: Option<f64>,
    /// The price of the target for what it buys. The target beside a stop is an order of its own.
    pub take_profit: Option<f64>,
    /// See [`Answer::of`].
    pub of: Option<Time>,
    /// Whether it is set aside until an order that closes at the market has ended.
    pub aside: bool,
}

/// What the account holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Standing {
    /// The coins held.
    pub position: f64,
    /// The coins that none of the [open orders](Account::open_orders) is there to sell, not below 0.
    /// A stop and its target count once. One that is set aside counts too, and so does a strategy's that an order by hand could sell
    /// before.
    pub free_position: f64,
    /// What each coin held cost on average, before fees, or `None` if none is held. A sale of a
    /// part leaves it as it is.
    pub average: Option<f64>,
    /// The cash.
    pub cash: f64,
    /// The cash no resting order claims.
    pub free_cash: f64,
    /// The cash the account started with.
    pub start: f64,
}

impl Standing {
    /// The profit or loss since the start with the coins at the price `close`, or `None` if coins
    /// are held and it isn't known.
    #[must_use]
    pub fn pnl(&self, close: Option<f64>) -> Option<f64> {
        let worth = if self.position == 0.0 {
            0.0
        } else {
            self.position * close.filter(|close| close.is_finite() && *close > 0.0)?
        };
        Some(self.cash + worth - self.start)
    }
}

/// The names and times of one input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    /// The time of its last row that isn't a cancel.
    last_row: Time,
    /// The time of its last answer.
    last_answer: Time,
    /// The time of the newest sale on a claim of its orders that is no longer in [`Account::sold`]
    /// though a row from before it could still come.
    forgotten: Time,
    /// The names of the orders that rest and those dated at `last_row`. Any other name is of an
    /// earlier row, which is refused.
    names: BTreeSet<Name>,
}

impl Seen {
    /// The id for the stop of the order called `entry`: its own and the first free odd multiple of
    /// 2^32. The even ones are for a target (engine ADR 0105).
    fn stop_id(&self, entry: Name) -> Option<i64> {
        self.free_id(entry, entry.id + OWN_IDS)
    }

    /// The id for a target of the order called `entry`: `next` if that is known, or else its own and
    /// the first free even multiple of 2^32.
    fn target_id(&self, entry: Name, next: Option<i64>) -> Option<i64> {
        self.free_id(entry, next.unwrap_or(entry.id + 2 * OWN_IDS))
    }

    fn free_id(&self, entry: Name, first: i64) -> Option<i64> {
        // One more try than there are names finds a free one.
        let turns = (0..=self.names.len()).filter_map(|turn| i64::try_from(turn).ok());
        turns
            .map(|turn| first + turn * 2 * OWN_IDS)
            .find(|&id| !self.names.contains(&Name { id, ..entry }))
    }

    /// The id for the next target of the order called `entry`, after those of all targets that had
    /// its time and its id. Once no row of that time can come any more, no name is added to these.
    fn next_target_id(&self, entry: Name) -> i64 {
        let from = |id| Name { id, ..entry };
        let known = self.names.range(from(0)..=from(i64::MAX));
        let turns = known
            .filter(|name| name.id % OWN_IDS == entry.id)
            .map(|name| name.id / OWN_IDS)
            .filter(|turn| turn % 2 == 0);
        (turns.max().unwrap_or(0) + 2) * OWN_IDS + entry.id
    }
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            last_row: Time::MIN,
            last_answer: Time::MIN,
            forgotten: Time::MIN,
            names: BTreeSet::new(),
        }
    }
}

/// A paper broker's account in one market.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    market: Market,
    costs: Costs,
    /// The cash it started with.
    start: i128,
    cash: i128,
    /// The coins held, in steps.
    held: i64,
    /// What the coins cost, before fees, and how many that were: those held and those sold since
    /// the last buy.
    paid: (i128, i64),
    /// The orders that rest, as they came. One in the place of another came last, though it is as old
    /// as that one when the sales are cut.
    resting: Vec<Order>,
    /// The sales that expired and that a row can still replace, the newest last.
    expired: Vec<Expired>,
    /// What stops and targets sold of what the other was there for too, the newest last, as far as a
    /// row that moves the other could still come from before that.
    sold: Vec<Sold>,
    by_hand: Seen,
    by_strategy: Seen,
    /// The last bar shown. After a jump back it is older than `newest`.
    bar: Option<Time>,
    /// The last closing price shown.
    close: Option<f64>,
    /// The newest bar ever seen, with its closing price. An order is placed in it, whatever is
    /// shown since, so no bar it could have seen counts as one after it.
    newest: Option<(Time, Option<f64>)>,
    /// Whether the next bar comes after a gap, as the first one does.
    jumps: bool,
}

/// What a step does, with its answers so far.
struct Doing<'a> {
    account: &'a mut Account,
    now: Time,
    /// The bar shown, or the one a strategy's rows came with, which they trade in first. An order
    /// whose time is over there claims nothing.
    at: Time,
    answers: Vec<Answer>,
}

impl Account {
    /// An account that holds `balance` in cash, or `None` if that is below 0, over 10^12 or not a
    /// number.
    #[must_use]
    pub fn new(market: Market, costs: Costs, balance: f64) -> Option<Self> {
        let start = market.balance(balance)?;
        Some(Self {
            market,
            costs,
            start,
            cash: start,
            held: 0,
            paid: (0, 0),
            resting: Vec::new(),
            expired: Vec::new(),
            sold: Vec::new(),
            by_hand: Seen::default(),
            by_strategy: Seen::default(),
            bar: None,
            close: None,
            newest: None,
            jumps: true,
        })
    }

    /// The market it trades.
    #[must_use]
    pub fn market(&self) -> Market {
        self.market
    }

    /// Sets what orders placed from now on cost. Those that rest keep what they claimed with.
    pub fn set_costs(&mut self, costs: Costs) {
        self.costs = costs;
    }

    /// Does what `step` asks for, and returns the news about each order it touched, in order.
    pub fn step(&mut self, step: &Step) -> Vec<Answer> {
        for order in &mut self.resting {
            order.fresh = false;
        }
        let at = self.next_bar(&step.prices);
        let mut doing = Doing {
            account: self,
            now: step.now,
            at,
            answers: Vec::new(),
        };
        if step.strategy_reset {
            doing.end_all(Reason::Reset, |order| {
                order.name.strategy && order.side == Side::Buy
            });
        }
        for row in &step.strategy_rows {
            doing.take_in(row, true);
        }
        doing.show(&step.prices);
        for row in &step.hand_rows {
            doing.take_in(row, false);
        }
        let answers = doing.answers;
        self.forget_names();
        answers
    }

    /// Ends every order at the time `now` and goes on with what `fresh` holds. It still knows the
    /// rows it took in and the prices it saw, so none of them counts a second time.
    pub(crate) fn start_over(&mut self, now: Time, fresh: Self) -> Vec<Answer> {
        let mut doing = Doing {
            account: self,
            now,
            at: Time::MIN,
            answers: Vec::new(),
        };
        doing.end_all(Reason::Reset, |_| true);
        let answers = doing.answers;
        self.forget_names();
        *self = Self {
            by_hand: std::mem::take(&mut self.by_hand),
            by_strategy: std::mem::take(&mut self.by_strategy),
            bar: self.bar,
            close: self.close,
            newest: self.newest,
            jumps: self.jumps,
            ..fresh
        };
        answers
    }

    /// The account as it is saved, without the prices it saw. Those alone need no save, since the
    /// feed sends them again.
    pub(crate) fn without_prices(&self) -> Self {
        let mut saved = Self {
            bar: None,
            close: None,
            newest: None,
            jumps: true,
            ..self.clone()
        };
        let expired = saved.expired.iter_mut();
        let expired = expired.map(|expired| &mut expired.order);
        for order in saved.resting.iter_mut().chain(expired) {
            order.fresh = false;
        }
        saved
    }

    /// The orders that rest, in the order they were placed. One that replaced another has the place
    /// of that one, though it trades after those that came in between.
    #[must_use]
    pub fn open_orders(&self) -> Vec<OpenOrder> {
        let price = |steps: Option<i64>| steps.map(|steps| self.market.price(steps));
        let mut by_age: Vec<_> = self.resting.iter().collect();
        by_age.sort_by_key(|order| order.age);
        let open = by_age.into_iter().map(|order| OpenOrder {
            name: order.name,
            remaining: order.side.signed(self.market.size(order.size)),
            limit: price(order.limit),
            stop: price(order.stop),
            until: match order.life {
                Life::OneBar { .. } => None,
                Life::Until(until) => Some(until),
            },
            closes: order.side == Side::Sell,
            stop_loss: price(order.stop_loss),
            take_profit: price(order.take_profit),
            of: order.of,
            aside: order.aside,
        });
        open.collect()
    }

    /// What it holds now.
    #[must_use]
    pub fn standing(&self) -> Standing {
        Standing {
            position: self.market.size(self.held),
            free_position: self.market.size(self.free_coins()),
            average: (self.held > 0).then(|| self.market.average(self.paid)),
            cash: self.market.cash(self.cash),
            free_cash: self.market.cash(self.free_cash(Time::MIN)),
            start: self.market.cash(self.start),
        }
    }

    /// The orders whose time isn't over at the bar `at`.
    fn alive(&self, at: Time) -> impl DoubleEndedIterator<Item = &Order> {
        self.resting.iter().filter(move |order| !order.is_over(at))
    }

    fn free_cash(&self, at: Time) -> i128 {
        self.cash - self.alive(at).map(Order::claimed_cash).sum::<i128>()
    }

    fn free_coins(&self) -> i64 {
        // Two claims can count on the same coins.
        (self.held - claims::claimed(self.resting.iter())).max(0)
    }

    /// The first bar of `prices` that is shown, or the one shown now if none is.
    fn next_bar(&self, prices: &Prices) -> Time {
        let first = match prices {
            Prices::None => None,
            Prices::Jump(bar) => Some(bar.time),
            Prices::Live(bars) => {
                let mut times = bars.iter().map(|bar| bar.time);
                times.find(|&time| self.shows(time))
            }
        };
        first.or(self.bar).unwrap_or(Time::MIN)
    }

    /// Whether a live bar that opened at `time` is shown. One from before the bar shown isn't,
    /// except after a gap.
    fn shows(&self, time: Time) -> bool {
        self.jumps || self.bar.is_none_or(|shown| time >= shown)
    }

    /// The newest bar ever seen.
    fn newest_time(&self) -> Time {
        self.newest.map_or(Time::MIN, |(time, _)| time)
    }

    /// The last closing price in steps, or `None` before the first.
    fn last_price(&self) -> Option<i64> {
        self.market.price_steps(self.close?, Round::Down)
    }

    /// The age of an order placed now.
    fn next_age(&self) -> i64 {
        let expired = self.expired.iter().map(|expired| &expired.order);
        let known = self.resting.iter().chain(expired);
        known.map(|order| order.age).max().map_or(0, |age| age + 1)
    }

    fn order_mut(&mut self, name: Name) -> Option<&mut Order> {
        self.resting.iter_mut().find(|order| order.name == name)
    }

    fn position_of(&self, name: Name) -> Option<usize> {
        self.resting.iter().position(|order| order.name == name)
    }

    fn seen(&self, strategy: bool) -> &Seen {
        if strategy {
            &self.by_strategy
        } else {
            &self.by_hand
        }
    }

    fn seen_mut(&mut self, strategy: bool) -> &mut Seen {
        if strategy {
            &mut self.by_strategy
        } else {
            &mut self.by_hand
        }
    }

    /// Drops the names that no row can take again, and the expired orders that none can replace.
    fn forget_names(&mut self) {
        let expired = self.expired.iter_mut();
        let expired = expired.map(|expired| &mut expired.order);
        for order in self.resting.iter_mut().chain(expired) {
            let seen = if order.name.strategy {
                &self.by_strategy
            } else {
                &self.by_hand
            };
            // Its stop and its targets have its time, and no row of that time comes any more.
            let entry = order.claim();
            let is_past = entry.time < seen.last_row;
            if is_past && order.stop_loss.is_some() && order.stop_id.is_none() {
                order.stop_id = seen.stop_id(entry);
            }
            let is_exit = order.of.is_some() || order.stop_loss.is_some();
            if is_past && (is_exit || order.take_profit.is_some()) && order.target_id.is_none() {
                order.target_id = Some(seen.next_target_id(entry));
            }
        }
        let resting: BTreeSet<_> = self.resting.iter().map(|order| order.name).collect();
        for seen in [&mut self.by_hand, &mut self.by_strategy] {
            let last = seen.last_row;
            seen.names
                .retain(|name| name.time == last || resting.contains(name));
        }
        let (by_hand, by_strategy) = (self.by_hand.last_row, self.by_strategy.last_row);
        let last_row = |strategy| if strategy { by_strategy } else { by_hand };
        self.expired
            .retain(|expired| expired.last >= last_row(expired.order.name.strategy));
        self.sold
            .retain(|sold| sold.time >= last_row(sold.of.strategy));
        let excess = self.expired.len().saturating_sub(MAX_EXPIRED);
        self.expired.drain(..excess);
        let excess = self.sold.len().saturating_sub(MAX_SOLD);
        for sold in self.sold.drain(..excess) {
            let seen = if sold.of.strategy {
                &mut self.by_strategy
            } else {
                &mut self.by_hand
            };
            seen.forgotten = seen.forgotten.max(sold.time);
        }
    }
}

mod claims;
mod placing;
mod stored;
mod trading;

#[cfg(test)]
mod tests;
