//! The four tables: which columns each has, and what stands in their cells.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use achart_sdk::core::{Precision, Timestamp};
use achart_sdk::view::{
    Clock, ClockPrecision, DateOrder, Locale, Notation, NumberFormat, TimeParts,
};
use achart_ui::Key;

use crate::books::{Books, News, Order, Outcome, Prices, Standing};
use crate::market::Market;
use crate::reason;

/// What stands where a value isn't known.
pub(crate) const NONE: &str = "\u{2013}";
/// The true minus, as in the design.
const MINUS: char = '\u{2212}';

/// One of the panel's tables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tab {
    #[default]
    Positions,
    Orders,
    Balances,
    History,
}

impl Tab {
    pub(crate) const ALL: [Self; 4] =
        [Self::Positions, Self::Orders, Self::Balances, Self::History];

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Positions => "Positions",
            Self::Orders => "Orders",
            Self::Balances => "Balances",
            Self::History => "History",
        }
    }

    /// What it says without rows.
    pub(crate) const fn empty(self) -> &'static str {
        match self {
            Self::Positions => "No positions",
            Self::Orders => "No orders",
            Self::Balances => "No balances",
            Self::History => "No history",
        }
    }
}

/// The colour of a cell's text, by what it says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ink {
    #[default]
    Text,
    Muted,
    Up,
    Down,
    Warning,
}

/// What stands in one place of a table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub(crate) text: String,
    pub(crate) ink: Ink,
    /// What the table is sorted by when it isn't the text.
    value: Option<f64>,
    /// How much of the bar before the text is filled, from 0 to 1.
    pub(crate) bar: Option<f32>,
    /// What follows the text where there is room: why it is so, in our words, the size that was asked
    /// for, and what the exchange said.
    pub(crate) reason: &'static str,
    pub(crate) asked: String,
    pub(crate) message: String,
    /// What a screen reader hears in place of the text.
    said: Option<String>,
}

impl Cell {
    pub(crate) fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub(crate) fn inked(self, ink: Ink) -> Self {
        Self { ink, ..self }
    }

    /// The number `value` as `text` writes it, or a dash without one.
    fn number(value: Option<f64>, text: impl Fn(f64) -> String) -> Self {
        match value {
            Some(value) => Self {
                text: text(value),
                value: Some(value),
                ..Self::default()
            },
            None => Self::text(NONE).inked(Ink::Muted),
        }
    }

    /// What follows its text, with the dots between the parts.
    pub(crate) fn follows(&self) -> String {
        let reason = match (self.reason, self.asked.as_str()) {
            (reason, "") => reason.to_owned(),
            ("", asked) => asked.to_owned(),
            (reason, asked) => format!("{reason}, {asked}"),
        };
        format!("{}{}", dotted(&reason), dotted(&self.message))
    }

    /// What follows its text where not all of it fits. It lacks the size, which mustn't be cut.
    pub(crate) fn follows_in_short(&self) -> String {
        format!("{}{}", dotted(self.reason), dotted(&self.message))
    }

    /// The whole text, as a screen reader hears it.
    pub(crate) fn spoken(&self) -> String {
        let text = self.said.as_ref().unwrap_or(&self.text);
        let parts = [text, self.reason, &self.asked, &self.message];
        let parts = parts.into_iter().filter(|part| !part.is_empty());
        parts.collect::<Vec<_>>().join(", ")
    }

    /// Where it stands among others of its column: numbers, then texts, then what says nothing. Only
    /// within those does the order turn around if it `descends`.
    fn compare(&self, other: &Self, descends: bool) -> Ordering {
        let rank = |cell: &Self| {
            let says_nothing = cell.text.is_empty() || cell.text == NONE;
            (cell.value.is_none(), says_nothing)
        };
        let order = match (self.value, other.value) {
            (Some(one), Some(another)) => one.total_cmp(&another),
            _ => self.spoken().cmp(&other.spoken()),
        };
        let order = if descends { order.reverse() } else { order };
        rank(self).cmp(&rank(other)).then(order)
    }
}

/// `text` behind another, with the dot that parts them.
fn dotted(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!(" · {text}")
    }
}

/// A column of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Head {
    pub(crate) title: &'static str,
    /// Whether the title is on show. A screen reader always has it.
    pub(crate) shows_title: bool,
    /// Whether it ends at the right, as numbers do.
    pub(crate) is_right: bool,
    /// Its turn to go where the table is too wide, 0 first. Without one it is the last to stay.
    pub(crate) goes: Option<u8>,
    /// The turn of the bars in its cells.
    pub(crate) bars_go: Option<u8>,
}

impl Head {
    const fn left(title: &'static str) -> Self {
        Self {
            title,
            shows_title: true,
            is_right: false,
            goes: None,
            bars_go: None,
        }
    }

    const fn right(title: &'static str) -> Self {
        Self {
            is_right: true,
            ..Self::left(title)
        }
    }

    /// The same column without its title, where the cells say what they are.
    const fn untitled(self) -> Self {
        Self {
            shows_title: false,
            ..self
        }
    }

    const fn goes(self, turn: u8) -> Self {
        Self {
            goes: Some(turn),
            ..self
        }
    }
}

/// A row, whose key names what it is about.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub(crate) key: Key,
    pub(crate) cells: Vec<Cell>,
}

/// What a cell's width comes from. Digits are all as wide, so the many cells of a long table have few
/// shapes to measure.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Shape {
    /// The text, with a 0 for every digit.
    pub(crate) text: String,
    pub(crate) ink: Ink,
    pub(crate) has_bar: bool,
    pub(crate) follows: String,
}

impl Shape {
    fn of(cell: &Cell) -> Self {
        let zero = |letter: char| if letter.is_ascii_digit() { '0' } else { letter };
        Self {
            text: cell.text.chars().map(zero).collect(),
            ink: cell.ink,
            has_bar: cell.bar.is_some(),
            follows: cell.follows(),
        }
    }
}

/// One of the tables with its rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Table {
    pub(crate) columns: Vec<Column>,
    pub(crate) lines: Vec<Line>,
}

/// A column with the shapes of its cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub(crate) head: Head,
    pub(crate) shapes: BTreeSet<Shape>,
}

/// By which column a table is sorted, and whether the greatest comes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sorted {
    pub(crate) column: usize,
    pub(crate) descends: bool,
}

impl Table {
    /// The table `tab` of the account `books` in `market`. The orders are in the broker's order, with
    /// the unknown ones first, and the history starts with the newest.
    pub(crate) fn of(tab: Tab, books: &Books, market: &Market) -> Self {
        let write = Write { books, market };
        let (heads, lines) = match tab {
            Tab::Positions => write.positions(),
            Tab::Orders => write.orders(),
            Tab::Balances => write.balances(),
            Tab::History => write.history(),
        };
        let columns = heads.into_iter().enumerate().map(|(column, head)| {
            let cells = lines.iter().filter_map(|line| line.cells.get(column));
            Column {
                head,
                shapes: cells.map(Shape::of).collect(),
            }
        });
        Self {
            columns: columns.collect(),
            lines,
        }
    }

    /// Sorts the rows. Those without a value stay last either way.
    pub(crate) fn sort(&mut self, by: Sorted) {
        self.lines.sort_by(|one, another| {
            let (Some(one), Some(another)) =
                (one.cells.get(by.column), another.cells.get(by.column))
            else {
                return Ordering::Equal;
            };
            one.compare(another, by.descends)
        });
    }
}

/// How many rows the tab `tab` counts, or `None` for one without a count.
pub(crate) fn count(tab: Tab, books: &Books, market: &Market) -> Option<usize> {
    let count = match tab {
        Tab::Positions => {
            let holds = |standing: Standing| standing.position != 0.0;
            usize::from(books.standing.is_some_and(holds))
        }
        Tab::Orders => orders(books, market).len(),
        Tab::Balances | Tab::History => 0,
    };
    (count > 0).then_some(count)
}

/// What stands in place of the rows of `tab` where there are none. "No orders" is a promise, so it
/// takes a broker that says which ones there are.
pub(crate) fn empty(tab: Tab, books: &Books) -> &'static str {
    let is_known = match tab {
        Tab::Positions | Tab::Balances => books.standing.is_some(),
        Tab::Orders => books.knows_orders,
        Tab::History => books.knows_news,
    };
    if is_known { tab.empty() } else { NONE }
}

/// The orders that rest, those whose outcome nobody knows first. One of those that the broker still
/// lists is one order, with the broker's numbers.
fn orders(books: &Books, market: &Market) -> Vec<Order> {
    let mut listed: Vec<Option<Order>> = books.orders.iter().copied().map(Some).collect();
    let mut orders = Vec::new();
    for unknown in &market.unknown {
        let mut places = listed.iter_mut();
        let same = places.find(|place| place.is_some_and(|order| order.name.is(unknown.name)));
        let order = same.and_then(Option::take).unwrap_or(*unknown);
        orders.push(Order {
            is_unknown: true,
            ..order
        });
    }
    orders.extend(listed.into_iter().flatten());
    orders
}

/// The profit or loss in percent of `price` against `base`.
fn percent(price: f64, base: f64) -> Option<f64> {
    (base > 0.0).then(|| (price / base - 1.0) * 100.0)
}

/// Writes an account's tables.
struct Write<'a> {
    books: &'a Books,
    market: &'a Market,
}

impl Write<'_> {
    fn positions(&self) -> (Vec<Head>, Vec<Line>) {
        let heads = vec![
            Head::left("Symbol").goes(3),
            Head::right("Size").goes(7),
            Head::right("Average").goes(4),
            Head::right("Last").goes(2),
            Head::right("Value").goes(0),
            Head::right("P/L"),
            Head::right("P/L %").untitled().goes(1),
            Head::right("Stop").goes(6),
            Head::right("Target").goes(5),
        ];
        let standing = self.books.standing;
        let held = standing.map(|standing| standing.position);
        // Without a row about it, nobody knows that there is none.
        if held == Some(0.0) {
            return (heads, Vec::new());
        }
        let average = standing.and_then(|standing| standing.average);
        let last = self.books.last;
        let both = last.zip(average);
        let gain = both
            .zip(held)
            .map(|((last, average), size)| (last - average) * size);
        // A short position gains what the price loses.
        let share = both.and_then(|(last, average)| percent(last, average));
        let share = share.zip(gain).map(|(share, gain)| share.copysign(gain));
        let cells = vec![
            Cell::text(&self.market.symbol),
            size(held, self.decimals([held])),
            self.average(average),
            self.price(last),
            self.money(last.zip(held).map(|(last, size)| last * size)),
            self.live(self.gain(gain)),
            self.live(signed(share, percentage)),
            self.exits(true),
            self.exits(false),
        ];
        let key = Key::named(&self.market.symbol);
        (heads, vec![Line { key, cells }])
    }

    /// The price of the position's stop, or of its target if not `is_stop`, or how many there are. A
    /// price here says that the position has that exit and "None" that it hasn't, so both show only
    /// where that is sure.
    fn exits(&self, is_stop: bool) -> Cell {
        let orders = orders(self.books, self.market);
        let closing = || {
            let orders = orders.iter();
            orders.filter(|order| self.closes(order) != Some(false))
        };
        let is_one = |order: &&Order| {
            let prices = order.prices.unwrap_or_default();
            prices.first().is_some() && prices.stop.is_some() == is_stop
        };
        let is_doubtful = |order: &Order| {
            let is_sure = self.closes(order).is_some() && !order.is_unknown;
            order.prices.is_none() || !is_sure && is_one(&order)
        };
        let is_told = self.books.knows_orders && self.books.standing.is_some();
        if !is_told || closing().any(is_doubtful) {
            return self.price(None);
        }
        let mut exits = closing().filter(is_one);
        let name = if is_stop { "stops" } else { "targets" };
        match (exits.next(), exits.count()) {
            (None, _) => Cell::text("None").inked(Ink::Muted),
            (Some(order), 0) => self.price(order.prices.and_then(Prices::first)),
            (Some(_), more) => Cell::text(format!("{} {name}", more + 1)),
        }
    }

    fn orders(&self) -> (Vec<Head>, Vec<Line>) {
        let mut heads = vec![
            Head::left("Symbol").goes(3),
            Head::left("Side").goes(6),
            Head::left("Type").goes(5),
            Head::right("Size").goes(7),
            Head {
                bars_go: Some(2),
                ..Head::right("Filled").goes(4)
            },
            Head::right("Price").goes(8),
            Head::right("From last").goes(1),
            Head::right("Value").goes(0),
            Head::right("P/L"),
        ];
        let orders = orders(self.books, self.market);
        let has_unknown = orders.iter().any(|order| order.is_unknown);
        if has_unknown {
            heads.push(Head::right("State").untitled().goes(9));
        }
        let sizes = orders
            .iter()
            .flat_map(|order| [order_size(order), order.filled]);
        let decimals = self.decimals(sizes);
        let lines = orders.iter().enumerate().map(|(index, order)| {
            let mut cells = self.order(order, decimals);
            if has_unknown {
                let state = if order.is_unknown { "Unknown" } else { "" };
                cells.push(Cell::text(state).inked(Ink::Warning));
            }
            // Two can have one name if the broker doesn't say which one a strategy placed.
            let above = orders.iter().take(index);
            let copy = above
                .filter(|other| other.name == order.name)
                .map(|_| 1)
                .sum();
            Line {
                key: Key::named(&format!("{:?}", order.name)).child(copy),
                cells,
            }
        });
        let lines = lines.collect();
        (heads, lines)
    }

    /// The cells of `order`, whose sizes have so many `decimals`.
    fn order(&self, order: &Order, decimals: u8) -> Vec<Cell> {
        let left = order.remaining.map(f64::abs);
        let filled = order.filled.map(f64::abs);
        // What a market order will cost isn't known before it fills.
        let price = order.prices.and_then(Prices::first);
        let from_last = price
            .zip(self.books.last)
            .and_then(|(price, last)| percent(price, last));
        let filled_cell = if order.is_unknown && filled.is_none() {
            Cell::text("?").inked(Ink::Muted)
        } else {
            Cell {
                bar: filled
                    .zip(left)
                    .and_then(|(filled, left)| share_filled(filled, left)),
                ..size(filled, decimals)
            }
        };
        vec![
            Cell::text(&self.market.symbol),
            side(order.remaining),
            self.kind(order),
            size(order_size(order), decimals),
            filled_cell,
            self.order_price(order.prices),
            Cell::number(from_last, |share| with_sign(share, percentage(share))),
            self.money(price.zip(left).map(|(price, left)| price * left)),
            self.exit_gain(order, price),
        ]
    }

    /// What closing at `price` brings in after both fees, for an order that closes the position. Any
    /// other order has no gain or loss of its own.
    fn exit_gain(&self, order: &Order, price: Option<f64>) -> Cell {
        // Nothing is certain of an order that the broker doesn't list.
        let is_guess = order.is_unknown && order.filled.is_none();
        let closes = self.closes(order);
        if is_guess || closes == Some(false) {
            return Cell::default();
        }
        if closes.is_none() {
            return self.gain(None);
        }
        let average = self.books.standing.and_then(|standing| standing.average);
        let known = price.zip(average).zip(self.books.taker_fee);
        // A sale that closes has a size below 0.
        let sold = order.remaining.map(|size| -size);
        let gain = known.zip(sold).map(|(((price, average), fee), sold)| {
            (price - average) * sold - (price + average) * sold.abs() * fee
        });
        self.gain(gain)
    }

    fn balances(&self) -> (Vec<Head>, Vec<Line>) {
        let heads = vec![
            Head::left("Asset").goes(3),
            Head::right("Total").goes(2),
            Head::right("In orders").goes(1),
            Head::right("Free"),
            Head::right("Value").goes(0),
        ];
        let standing = self.books.standing;
        let told = |value: fn(Standing) -> Option<f64>| standing.and_then(value);
        let line = |asset: &str, cells: [Cell; 4]| Line {
            key: Key::named(asset),
            cells: [Cell::text(asset)].into_iter().chain(cells).collect(),
        };
        let claimed = |total: Option<f64>, free: Option<f64>| {
            let both = total.zip(free);
            both.map(|(total, free)| add(total, -free))
        };
        let amount = |value| Cell::number(value, |value| self.amount(value));
        let cash = told(|standing| standing.cash);
        let free_cash = told(|standing| standing.free_cash);
        let mut lines = vec![line(
            &self.market.quote,
            [
                amount(cash),
                amount(claimed(cash, free_cash)),
                amount(free_cash),
                self.money(cash),
            ],
        )];
        let coins = told(|standing| Some(standing.position));
        if coins != Some(0.0) {
            let free = told(|standing| standing.free);
            let value = self.books.last.zip(coins).map(|(last, coins)| last * coins);
            let in_orders = claimed(coins, free);
            let decimals = self.decimals([coins, in_orders, free]);
            lines.push(line(
                &self.market.base,
                [
                    size(coins, decimals),
                    size(in_orders, decimals),
                    size(free, decimals),
                    self.money(value),
                ],
            ));
        }
        (heads, lines)
    }

    fn history(&self) -> (Vec<Head>, Vec<Line>) {
        let heads = vec![
            Head::left("Time").goes(3),
            Head::left("Symbol").goes(2),
            Head::left("Side").goes(4),
            Head::left("Type").goes(1),
            Head::right("Size").goes(5),
            Head::right("Price").goes(6),
            Head::right("Value").goes(0),
            Head::right("Result"),
        ];
        let newest = self.books.news.first().map(|one| one.time);
        let news = self.books.news.iter();
        let sizes = news
            .clone()
            .flat_map(|one| [news_size(one), asked_for(one)]);
        let decimals = self.decimals(sizes);
        let lines = news.map(|one| Line {
            key: Key::named(&format!("{:?}", one.identity())).child(one.copy),
            cells: self.news(one, newest, decimals),
        });
        (heads, lines.collect())
    }

    /// The cells of `one`, whose sizes have so many `decimals`.
    fn news(&self, one: &News, newest: Option<Timestamp>, decimals: u8) -> Vec<Cell> {
        // Without a fill the price is the one the order waited for.
        let (price, shown) = match one.price {
            Some(price) => (Some(price), self.price(Some(price))),
            None => (
                one.prices.and_then(Prices::first),
                self.order_price(one.prices),
            ),
        };
        let quantity = news_size(one);
        let time = Cell {
            #[expect(
                clippy::cast_precision_loss,
                reason = "times that differ by less sort as the same"
            )]
            value: Some(one.time.0 as f64),
            ..Cell::text(self.time(one.time, newest))
        };
        let asked = asked_for(one).map(|asked| exact(asked, decimals));
        let result = Cell {
            asked: asked.map_or_else(String::new, |asked| format!("of {asked}")),
            ..reason::result(one)
        };
        vec![
            time.inked(Ink::Muted),
            Cell::text(&self.market.symbol),
            side(one.size.or(one.asked)),
            kind(one.prices),
            size(quantity, decimals),
            shown,
            self.money(quantity.zip(price).map(|(size, price)| size * price)),
            result,
        ]
    }

    /// Whether `order` can only make the position smaller: it says so, or it is on the other side.
    /// `None` if that can't be told.
    fn closes(&self, order: &Order) -> Option<bool> {
        if order.closes {
            return Some(true);
        }
        let position = self.books.standing?.position;
        if position == 0.0 {
            return Some(false);
        }
        let size = order.remaining?;
        Some(position.is_sign_negative() != size.is_sign_negative())
    }

    /// An order's type. One that came as another's target says so.
    fn kind(&self, order: &Order) -> Cell {
        let has_no_stop = order.prices.is_some_and(|prices| prices.stop.is_none());
        if order.is_exit && has_no_stop && self.closes(order) == Some(true) {
            Cell::text("Target")
        } else {
            kind(order.prices)
        }
    }

    fn price(&self, value: Option<f64>) -> Cell {
        Cell::number(value, |value| self.write_price(value))
    }

    fn write_price(&self, value: f64) -> String {
        let decimals = self.books.decimals;
        exact(value, decimals.price.or(decimals.bars).unwrap_or_default())
    }

    /// What a unit cost on average, which mostly lies between two steps.
    fn average(&self, value: Option<f64>) -> Cell {
        Cell::number(value, |value| match self.books.decimals.price {
            Some(decimals) => number(value, decimals),
            None => self.write_price(value),
        })
    }

    /// The price an order waits for: the stop, the limit, or the first and then the second of one that
    /// has both.
    fn order_price(&self, prices: Option<Prices>) -> Cell {
        let prices = prices.unwrap_or_default();
        let (Some(stop), Some(limit)) = (prices.stop, prices.limit) else {
            return self.price(prices.first());
        };
        let [first, second] = [stop, limit].map(|price| self.write_price(price));
        Cell {
            said: Some(format!("stop {first}, limit {second}")),
            ..Cell::number(Some(stop), |_| format!("{first} → {second}"))
        }
    }

    /// How many decimals all of `sizes` show, so that they line up: as many as the longest needs, and
    /// at least 4, or as many as the market's step has if those are fewer.
    fn decimals(&self, sizes: impl IntoIterator<Item = Option<f64>>) -> u8 {
        let least = self.books.decimals.size.map_or(4, |step| step.min(4));
        let sizes = sizes.into_iter().flatten();
        sizes.map(needed_decimals).fold(least, u8::max)
    }

    /// An amount of the quote currency without its sign.
    fn amount(&self, value: f64) -> String {
        number(value, money_decimals(&self.market.quote))
    }

    /// An amount of the quote currency, as in `$1,908.00`, or `1,908.00 CHF` where there is no sign.
    fn write_money(&self, value: f64) -> String {
        let size = self.amount(value.abs());
        let minus = if value.is_sign_negative() && !is_zero(&size) {
            MINUS.to_string()
        } else {
            String::new()
        };
        match money_sign(&self.market.quote) {
            Some(sign) => format!("{minus}{sign}{size}"),
            None => format!("{minus}{size} {}", self.market.quote),
        }
    }

    fn money(&self, value: Option<f64>) -> Cell {
        Cell::number(value, |value| self.write_money(value))
    }

    fn gain(&self, value: Option<f64>) -> Cell {
        signed(value, |value| self.write_money(value))
    }

    /// `cell` in grey while the price it is worked out from isn't a live one.
    fn live(&self, cell: Cell) -> Cell {
        if self.market.is_connected {
            cell
        } else {
            cell.inked(Ink::Muted)
        }
    }

    /// `time` in the user's zone, as in `9 Dec 13:02`, with the year if it isn't that of the `newest`.
    fn time(&self, time: Timestamp, newest: Option<Timestamp>) -> String {
        let zone = &self.market.zone;
        let locale = locale();
        let part = |time, parts| locale.time(time, zone, parts);
        let year = part(time, TimeParts::Year);
        let has_year = newest.is_some_and(|newest| part(newest, TimeParts::Year) != year);
        let day = part(time, TimeParts::MonthAndDay);
        let clock = part(time, TimeParts::Clock(ClockPrecision::Minute));
        if has_year {
            format!("{day} {year} {clock}")
        } else {
            format!("{day} {clock}")
        }
    }
}

/// How the panel writes numbers and times. The host doesn't tell a panel the user's own way yet.
fn locale() -> Locale {
    Locale {
        minus_sign: MINUS,
        date_order: DateOrder::DayMonthYear,
        clock: Clock::TwentyFourHour,
        ..Locale::default()
    }
}

fn number(value: f64, decimals: u8) -> String {
    let format = NumberFormat {
        precision: Precision::Decimals(decimals),
        unit: achart_sdk::core::Unit::None,
        notation: Notation::Standard,
        min_decimals: 0,
    };
    locale().number(Some(value), &format)
}

/// A cell with the size `value`, with the `decimals` that [`Write::decimals`] gives all beside it.
fn size(value: Option<f64>, decimals: u8) -> Cell {
    Cell::number(value, |value| exact(value, decimals))
}

/// The size `order` was placed with. What is left is the least it had, if the broker doesn't say what
/// has filled.
fn order_size(order: &Order) -> Option<f64> {
    let filled = order.filled.unwrap_or_default().abs();
    order.remaining.map(|left| add(filled, left.abs()))
}

/// The size that `one` is about. An order that ended without a row about what rested leaves that
/// unknown.
fn news_size(one: &News) -> Option<f64> {
    let never_filled = one.asked.filter(|_| reason::is_new_order(one));
    one.size.or(never_filled).map(f64::abs)
}

/// The size that was asked for, where the order got less than that.
fn asked_for(one: &News) -> Option<f64> {
    let is_less = one.outcome == Outcome::PartlyFilled || one.cut.is_some();
    let is_shown = is_less && !reason::is_refusal(one);
    one.asked.filter(|_| is_shown).map(f64::abs)
}

/// The fewest decimals that write `value` as it is.
fn needed_decimals(value: f64) -> u8 {
    let text = exact(value, 0);
    let decimals = text
        .split_once('.')
        .map_or(0, |(_, decimals)| decimals.len());
    u8::try_from(decimals).unwrap_or(u8::MAX)
}

/// `value` as it is, with at least so many decimals. It is rounded only past the eighth, where
/// an `f64` has no more than what adding up left there, and never to 0.
fn exact(value: f64, least: u8) -> String {
    let mut text = number(value, least.max(8));
    let point = text.find('.').unwrap_or(text.len());
    let shortest = if least == 0 {
        point
    } else {
        point + 1 + usize::from(least)
    };
    while text.len() > shortest && text.ends_with(['0', '.']) {
        text.pop();
    }
    let mut finer = 9..=u8::MAX;
    while is_zero(&text) && value != 0.0 {
        let Some(decimals) = finer.next() else {
            break;
        };
        text = number(value, decimals);
    }
    text
}

/// The sum of two sizes or amounts. An `f64` holds 15 digits, and what it has after them in a sum
/// isn't the sum's.
fn add(one: f64, other: f64) -> f64 {
    let sum = one + other;
    let whole = format!("{:.0}", one.abs().max(other.abs()));
    let decimals = 15_usize.saturating_sub(whole.len());
    format!("{sum:.decimals$}").parse().unwrap_or(sum)
}

/// Whether `text` writes the number 0.
fn is_zero(text: &str) -> bool {
    !text.contains(|digit: char| ('1'..='9').contains(&digit))
}

fn percentage(value: f64) -> String {
    format!("{}%", number(value, 2))
}

/// `text`, which writes `value`, with a plus if that is above 0. A minus is in it already.
fn with_sign(value: f64, text: String) -> String {
    if value.is_sign_positive() && !is_zero(&text) {
        format!("+{text}")
    } else {
        text
    }
}

/// `value` as `text` writes it, with a plus above 0, in the colour of a gain or a loss.
fn signed(value: Option<f64>, text: impl Fn(f64) -> String) -> Cell {
    let cell = Cell::number(value, |value| with_sign(value, text(value)));
    let ink = match value {
        Some(value) if !is_zero(&cell.text) => {
            if value.is_sign_positive() {
                Ink::Up
            } else {
                Ink::Down
            }
        }
        _ => Ink::Muted,
    };
    cell.inked(ink)
}

/// The side of an order of `size`.
fn side(size: Option<f64>) -> Cell {
    match size {
        Some(size) if size.is_sign_negative() => Cell::text("Sell").inked(Ink::Down),
        Some(_) => Cell::text("Buy").inked(Ink::Up),
        None => Cell::text(NONE).inked(Ink::Muted),
    }
}

/// The type of an order that waits for `prices`.
fn kind(prices: Option<Prices>) -> Cell {
    let Some(prices) = prices else {
        return Cell::text(NONE).inked(Ink::Muted);
    };
    Cell::text(match (prices.stop, prices.limit) {
        (Some(_), Some(_)) => "Stop limit",
        (Some(_), None) => "Stop",
        (None, Some(_)) => "Limit",
        (None, None) => "Market",
    })
}

/// The part of an order that has filled, if some has.
fn share_filled(filled: f64, left: f64) -> Option<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a bar of 44 px needs no more than an f32"
    )]
    let share = (filled / (filled + left)) as f32;
    (share > 0.0).then_some(share)
}

/// The sign before an amount of `currency`.
fn money_sign(currency: &str) -> Option<char> {
    match currency {
        "USD" => Some('$'),
        "EUR" => Some('€'),
        "GBP" => Some('£'),
        "JPY" => Some('¥'),
        _ => None,
    }
}

/// How many decimals an amount of `currency` has. One that isn't money of a country or pegged to it is
/// a coin, whose amounts have 8.
fn money_decimals(currency: &str) -> u8 {
    match currency {
        "JPY" | "KRW" => 0,
        "USD" | "EUR" | "GBP" | "CHF" | "CAD" | "AUD" | "USDT" | "USDC" | "DAI" => 2,
        _ => 8,
    }
}
