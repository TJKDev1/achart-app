//! A small model of what is around the ticket: accounts, markets, brokers and orders. It knows what has
//! really become of each order, which the ticket only hears of bit by bit.

use std::cell::{Cell, RefCell};

use achart_sdk::core::Timestamp;

use super::TERMS;
use super::against::exact;
use super::made::{Account, FILLS, ORDERS, STANDING, data, time};
use super::screen::{PAPER, REAL, Screen, Told};
use crate::Step;
use crate::order::{Asked, Order, OrderName};

/// What a broker adds to a buy at the worst: its fee, and the slippage without a limit.
const FEE: f64 = 0.004;
const SLIPPAGE: f64 = 0.001;

thread_local! {
    /// The orders the host was asked for, and whether it saw the press.
    static ASKED: RefCell<Vec<Order>> = const { RefCell::new(Vec::new()) };
    static SEES: Cell<bool> = const { Cell::new(true) };
    /// Whether the ticket has a broker.
    static CONNECTS: Cell<bool> = const { Cell::new(true) };
}

/// The host's side of the call for an order.
pub(super) fn host(order: &Order) -> Asked {
    ASKED.with_borrow_mut(|asked| asked.push(order.clone()));
    if SEES.get() {
        Asked::Taken(Box::new(Told::default()))
    } else {
        Asked::Denied
    }
}

pub(super) fn connects() -> bool {
    CONNECTS.get()
}

pub(super) fn set_connects(connects: bool) {
    CONNECTS.set(connects);
}

pub(super) fn set_sees(sees: bool) {
    SEES.set(sees);
}

/// The orders asked for since the last time, and whether the host took them on.
pub(super) fn asked() -> (Vec<Order>, bool) {
    (ASKED.take(), SEES.get())
}

/// What has really become of an order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// Nobody can say yet.
    Open,
    Rests,
    Filled,
    Refused,
    NeverSent,
}

/// An order by hand. Sizes are in steps of 0.0001 and prices in steps of 0.1.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each of these can be true beside any other"
)]
#[derive(Clone, Debug)]
pub(super) struct Made {
    /// The number of its call, or `None` for one that isn't from this ticket.
    pub(super) call: Option<u64>,
    pub(super) id: i64,
    pub(super) size: i64,
    pub(super) limit: Option<i64>,
    pub(super) stop: Option<i64>,
    pub(super) fate: Fate,
    /// Whether the host has said the last word about its call.
    pub(super) is_heard: bool,
    /// Whether the host has said that it went out. It says so before the app lists it.
    pub(super) is_sent: bool,
    /// Whether the app lists it as unknown.
    pub(super) is_listed: bool,
    /// Whether the user pressed "New order" beside it.
    pub(super) is_let_go: bool,
}

impl Made {
    pub(super) fn time(&self) -> String {
        format!("9/{:02}:{:02}", self.id / 60, self.id % 60)
    }

    pub(super) fn name(&self) -> OrderName {
        (time(&self.time()).0, self.id)
    }

    /// Whether it still keeps the user from ordering.
    pub(super) fn is_in_the_way(&self) -> bool {
        self.fate == Fate::Open && !self.is_let_go
    }

    /// What it costs at the worst, if it buys.
    fn cost(&self, last: i64) -> f64 {
        let price = self.limit.or(self.stop).unwrap_or(last);
        cost(self.size.max(0), price, self.limit.is_some())
    }

    fn limit(&self, without: &str) -> String {
        let limit = self.limit.map(|limit| exact(limit, 1).to_string());
        limit.unwrap_or_else(|| without.to_owned())
    }
}

fn borrowed(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).collect()
}

/// How many steps `value` is, below 0 for a sale.
pub(super) fn steps(value: f64, step: f64) -> i64 {
    let count = Step::new(Some(step)).count(value.abs()).unwrap();
    let count = i64::try_from(count).unwrap();
    if value < 0.0 { -count } else { count }
}

/// What a buy costs at the worst.
pub(super) fn cost(size: i64, price: i64, has_limit: bool) -> f64 {
    let slippage = if has_limit { 0.0 } else { SLIPPAGE };
    exact(size, 4) * exact(price, 1) * (1.0 + slippage) * (1.0 + FEE)
}

/// An account in a market.
#[derive(Clone, Debug)]
pub(super) struct Place {
    app: [&'static str; 3],
    pub(super) base: &'static str,
    /// The cash in dollars, whether the broker says it, and the coins that are held.
    pub(super) cash: f64,
    pub(super) knows_cash: bool,
    pub(super) coins: i64,
    pub(super) price: i64,
    /// The most a buy may be worth, in dollars.
    pub(super) most: Option<i64>,
    pub(super) is_locked: bool,
    pub(super) is_connected: bool,
    /// The orders by hand, and how many of them there were. Those of two accounts can have one name.
    pub(super) made: Vec<Made>,
    pub(super) ids: i64,
    /// The order beside which the app says that another may start.
    pub(super) may_start: Option<usize>,
}

impl Place {
    pub(super) fn all() -> Vec<Self> {
        let place = |app, base, price| Self {
            app,
            base,
            cash: 20_000.0,
            knows_cash: true,
            coins: 5_000,
            price,
            most: None,
            is_locked: false,
            is_connected: true,
            made: Vec::new(),
            ids: 0,
            may_start: None,
        };
        vec![
            place(PAPER, "BTC", 954_000),
            place(PAPER, "ETH", 34_000),
            place(REAL, "BTC", 954_010),
            place(REAL, "ETH", 34_010),
        ]
    }

    pub(super) fn is_live(&self) -> bool {
        self.app == REAL
    }

    /// The user sent `order` with this `call`, or the app lists it from before a restart.
    pub(super) fn add(&mut self, order: &Order, call: Option<u64>) {
        self.ids += 1;
        self.made.push(Made {
            call,
            id: self.ids,
            size: steps(order.size, 0.0001),
            limit: order.limit.map(|limit| steps(limit, 0.1)),
            stop: order.stop.map(|stop| steps(stop, 0.1)),
            fate: Fate::Open,
            is_heard: call.is_none(),
            is_sent: call.is_none(),
            is_listed: call.is_none(),
            is_let_go: false,
        });
    }

    fn of_fate(&self, fate: Fate) -> impl Iterator<Item = &Made> {
        self.made.iter().filter(move |made| made.fate == fate)
    }

    /// The cash that the broker says is free, which the buys that rest take from.
    fn free_cash(&self) -> f64 {
        let resting = self.of_fate(Fate::Rests);
        self.cash - resting.map(|made| made.cost(self.price)).sum::<f64>()
    }

    /// How far off [`cash_left`](Self::cash_left) can be. A broker rounds the worst price of a buy at
    /// the market up to a step of 0.1, and this model doesn't.
    pub(super) fn cash_slack(&self) -> f64 {
        let at_market = self.of_fate(Fate::Open).filter(|made| made.limit.is_none());
        let coins: i64 = at_market.map(|made| made.size.max(0)).sum();
        exact(coins, 4) * 0.1 * (1.0 + FEE) + 0.001
    }

    /// The cash that is left for a buy once every order nobody knows about counts once.
    pub(super) fn cash_left(&self) -> f64 {
        let free = self.free_cash();
        let open = self.of_fate(Fate::Open);
        let open: f64 = open.map(|made| made.cost(self.price)).sum();
        (free - open).max(free.min(0.0))
    }

    /// The coins that are left for a sale. One at the market makes smaller what rests at a limit.
    pub(super) fn coins_left(&self, at_market: bool) -> i64 {
        let sold = |fate| {
            let sizes = self.of_fate(fate).map(|made| (-made.size).max(0));
            sizes.sum::<i64>()
        };
        let resting = if at_market { 0 } else { sold(Fate::Rests) };
        (self.coins - sold(Fate::Open) - resting).max(0)
    }

    /// The order becomes `fate`.
    pub(super) fn settle(&mut self, at: usize, fate: Fate) {
        let last = self.price;
        let made = &mut self.made[at];
        made.fate = fate;
        if fate == Fate::Filled {
            self.cash -= made.cost(last);
            self.coins = (self.coins + made.size).max(0);
        }
    }

    fn account_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.app.map(str::to_owned).into();
        lines.extend(self.most.map(|most| format!("most|{most}")));
        if self.is_locked {
            lines.push("locked".to_owned());
        }
        if let Some(at) = self.may_start {
            let (time, id) = self.made[at].name();
            lines.push(format!("new-order|{time}|{id}|Asked 0:12 ago"));
        }
        lines
    }

    fn market_lines(&self) -> Vec<String> {
        let mut lines = vec![format!("symbol|{0}/USD|{0}|USD", self.base)];
        if self.is_connected {
            lines.push("connected".to_owned());
        }
        for made in self.made.iter().filter(|made| made.is_listed) {
            let (time, id) = made.name();
            let (size, limit) = (exact(made.size, 4), made.limit(""));
            let stop = made.stop.map(|stop| exact(stop, 1).to_string());
            let stop = stop.unwrap_or_default();
            lines.push(format!("unknown|{time}|{id}|{size}|{limit}|{stop}"));
        }
        lines
    }

    pub(super) fn tell_account(&self, screen: &mut Screen) {
        screen.tell_account(&borrowed(&self.account_lines()));
    }

    pub(super) fn tell_market(&self, screen: &mut Screen) {
        screen.tell_market(&borrowed(&self.market_lines()));
    }

    /// The app names this account and this market, whose rows it connected in the step at `since`.
    pub(super) fn tell_names(&self, screen: &mut Screen, since: Timestamp) {
        screen.since = since.0;
        let lines = [self.account_lines(), self.market_lines()];
        let [app, lines] = lines.each_ref().map(|lines| borrowed(lines));
        screen.name(&app, &lines);
    }

    /// The broker's rows as they are in the step at `now`, with which the ticket may start over.
    pub(super) fn tell_books(&self, screen: &mut Screen, now: Timestamp, starting_over: bool) {
        let resting = self.of_fate(Fate::Rests).map(|made| {
            let (time, size) = (made.time(), exact(made.size, 4));
            format!("{time} {} {size} 0 {} - - -", made.id, made.limit("-"))
        });
        let filled = self.of_fate(Fate::Filled).map(|made| {
            let (time, size) = (made.time(), exact(made.size, 4));
            let (id, limit) = (made.id, made.limit("-"));
            format!("{time} {time} {id} {size} 0 {size} 95000 {limit} - - -")
        });
        let refused = self.of_fate(Fate::Refused).map(|made| {
            let (time, size) = (made.time(), exact(made.size, 4));
            let (id, limit) = (made.id, made.limit("-"));
            format!("{time} {time} {id} 0 0 {size} - {limit} - no-cash -")
        });
        let rows = |columns, mut rows: Vec<String>| {
            // By their time.
            rows.sort();
            let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
            data(columns, &rows)
        };
        let coins = exact(self.coins, 4);
        let free = if self.knows_cash {
            self.free_cash().to_string()
        } else {
            "-".to_owned()
        };
        let standing = format!("9/13:02 {coins} 95060 {coins} {} {free}", self.cash);
        let books = Account {
            positions: data(STANDING, &[&standing]),
            orders: rows(ORDERS, resting.collect()),
            hand_fills: rows(FILLS, filled.chain(refused).collect()),
            terms: data(
                TERMS,
                &[&format!("1 {FEE} 0.0025 {SLIPPAGE} 0.0001 - 0.0001 0.1 1")],
            ),
            bars: data(
                "time close",
                &[&format!("9/13:04 {}", exact(self.price, 1))],
            ),
            ..Account::empty()
        };
        books.give_at(now, &mut screen.ticket, starting_over);
    }
}
