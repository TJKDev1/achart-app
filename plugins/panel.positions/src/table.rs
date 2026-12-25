//! The four tables: which columns each has, and what stands in their cells.

use std::cell::OnceCell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use achart_plugin_account_view::books::{
    Books, Name, News, Order, Outcome, Prices, Standing, mixed,
};
use achart_plugin_account_view::market::Market;
use achart_plugin_account_view::numbers::{
    add, is_zero, locale, money, money_decimals, needed_decimals, number, percentage, with_sign,
};
use achart_plugin_account_view::reason::{is_new_order, is_refusal, one_line};
use achart_sdk::core::Timestamp;
use achart_sdk::core::calendar::{Date, date_from_days};
use achart_sdk::view::{ClockPrecision, TimeParts, ZoneOffsets};
use achart_ui::Key;

use crate::reason;

#[cfg(test)]
#[path = "tests/table.rs"]
mod tests;

/// What stands where a value isn't known.
pub(crate) const NONE: &str = "\u{2013}";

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

/// What a number is of, which says how it is written.
#[derive(Clone, Debug, PartialEq)]
enum Unit {
    /// Nothing that shows, with so many decimals.
    Plain(u8),
    Percent,
    /// This currency, with its sign.
    Money(Rc<str>),
}

/// A number in a cell. It is written only where it shows, since a history has thousands of them.
#[derive(Clone, Debug, PartialEq)]
struct Number {
    value: f64,
    unit: Unit,
    /// Whether it has a plus above 0.
    has_plus: bool,
}

impl Number {
    const fn plain(value: f64, decimals: u8) -> Self {
        Self {
            value,
            unit: Unit::Plain(decimals),
            has_plus: false,
        }
    }

    fn write(&self) -> String {
        let text = match &self.unit {
            Unit::Plain(decimals) => number(self.value, *decimals),
            Unit::Percent => percentage(self.value),
            Unit::Money(currency) => money(self.value, currency),
        };
        if self.has_plus {
            with_sign(self.value, text)
        } else {
            text
        }
    }

    /// The same for numbers whose widths differ only by how great they are. A table has one currency.
    fn likeness(&self) -> u64 {
        let unit = match self.unit {
            Unit::Plain(decimals) => u64::from(decimals),
            Unit::Percent => 300,
            Unit::Money(_) => 301,
        };
        mixed([unit, u64::from(self.value.is_sign_negative())])
    }

    /// Whether it is written as 0.
    fn shows_zero(&self) -> bool {
        is_zero(&self.write())
    }
}

/// When something happened, in the user's zone.
#[derive(Clone, Debug, PartialEq)]
struct Time {
    at: Timestamp,
    date: Date,
    zone: Rc<ZoneOffsets>,
    /// Whether the year shows.
    has_year: bool,
}

impl Time {
    /// As in `9 Dec 13:02`, or `9 Dec 2024 13:02`.
    fn write(&self) -> String {
        let part = |parts| locale().time(self.at, &self.zone, parts);
        let day = part(TimeParts::MonthAndDay);
        let clock = part(TimeParts::Clock(ClockPrecision::Minute));
        if self.has_year {
            format!("{day} {} {clock}", part(TimeParts::Year))
        } else {
            format!("{day} {clock}")
        }
    }

    /// The same for times that are as wide: with one month's name and as many digits.
    fn likeness(&self) -> u64 {
        let has_two_digits = self.date.day > 9;
        mixed([
            self.date.month.cast_unsigned(),
            u64::from(has_two_digits),
            u64::from(self.has_year),
        ])
    }
}

/// The date of `at` in `zone`.
fn date_in(zone: &ZoneOffsets, at: Timestamp) -> Date {
    const SECOND: i64 = 1_000_000_000;
    const DAY: i64 = 86_400 * SECOND;
    let of_day = at.0.rem_euclid(DAY) + i64::from(zone.offset_seconds_at(at)) * SECOND;
    date_from_days(at.0.div_euclid(DAY) + of_day.div_euclid(DAY))
}

/// The text of a cell, or what it is written from.
#[derive(Clone, Debug, PartialEq)]
enum Words {
    Said(&'static str),
    /// A text of the account's own.
    Own(Rc<str>),
    Time(Time),
    Number(Number),
    /// The price an order starts at, and its limit.
    Both([Number; 2]),
}

impl Default for Words {
    fn default() -> Self {
        Self::Said("")
    }
}

/// What stands in one place of a table.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    words: Words,
    pub(crate) ink: Ink,
    /// What the table is sorted by when it isn't the text.
    value: Option<f64>,
    /// How much of the bar before the text is filled, from 0 to 1.
    pub(crate) bar: Option<f32>,
    /// What follows the text where there is room: why it is so, in our words, the size that was asked
    /// for, and what the exchange said, in its own.
    pub(crate) reason: &'static str,
    asked: Option<Number>,
    pub(crate) message: String,
    /// All of it as it shows, once it is.
    written: OnceCell<Written>,
}

/// The texts of a cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Written {
    pub(crate) text: String,
    /// What follows it, with the dots between the parts.
    pub(crate) follows: String,
    /// The same where not all of it fits. It lacks the size, which mustn't be cut.
    pub(crate) follows_in_short: String,
    /// The whole text, as a screen reader hears it.
    pub(crate) spoken: String,
}

impl Cell {
    pub(crate) fn text(text: &'static str) -> Self {
        Self {
            words: Words::Said(text),
            ..Self::default()
        }
    }

    fn own(text: impl Into<Rc<str>>) -> Self {
        Self {
            words: Words::Own(text.into()),
            ..Self::default()
        }
    }

    pub(crate) fn inked(self, ink: Ink) -> Self {
        Self { ink, ..self }
    }

    /// A number, or a dash without one.
    fn number(number: Option<Number>) -> Self {
        match number {
            Some(number) => Self {
                value: Some(number.value),
                words: Words::Number(number),
                ..Self::default()
            },
            None => Self::text(NONE).inked(Ink::Muted),
        }
    }

    /// Its texts, which it writes once.
    pub(crate) fn written(&self) -> &Written {
        self.written.get_or_init(|| self.write())
    }

    fn write(&self) -> Written {
        let (text, said) = match &self.words {
            Words::Said(_) | Words::Own(_) => (self.said().to_owned(), None),
            Words::Time(time) => (time.write(), None),
            Words::Number(number) => (number.write(), None),
            Words::Both(both) => {
                let [stop, limit] = both.each_ref().map(Number::write);
                let said = format!("stop {stop}, limit {limit}");
                (format!("{stop} → {limit}"), Some(said))
            }
        };
        let spoken = said.unwrap_or_else(|| text.clone());
        if self.reason.is_empty() && self.asked.is_none() && self.message.is_empty() {
            return Written {
                text,
                spoken,
                ..Written::default()
            };
        }
        let asked = self.asked.as_ref();
        let asked = asked.map_or_else(String::new, |asked| format!("of {}", asked.write()));
        let message = one_line(&self.message);
        let whole = listed(&[self.reason, &asked]);
        Written {
            spoken: listed(&[&spoken, &whole, &message]),
            follows: dotted(&[&whole, &message]),
            follows_in_short: dotted(&[self.reason, &message]),
            text,
        }
    }

    /// Its text if it isn't written from numbers.
    fn said(&self) -> &str {
        match &self.words {
            Words::Said(text) => text,
            Words::Own(text) => text,
            Words::Time(_) | Words::Number(_) | Words::Both(_) => "",
        }
    }

    /// Where it stands among others of its column: numbers, then texts, then what says nothing. Only
    /// within those does the order turn around if it `descends`.
    fn compare(&self, other: &Self, descends: bool) -> Ordering {
        let turned = |order: Ordering| if descends { order.reverse() } else { order };
        let says_nothing = |cell: &Self| matches!(cell.said(), "" | NONE);
        match (self.value, other.value) {
            (Some(one), Some(another)) => turned(one.total_cmp(&another)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => says_nothing(self)
                .cmp(&says_nothing(other))
                .then_with(|| turned(self.compare_texts(other))),
        }
    }

    fn compare_texts(&self, other: &Self) -> Ordering {
        let asked = |cell: &Self| cell.asked.as_ref().map_or(0.0, |asked| asked.value);
        (self.said(), self.reason)
            .cmp(&(other.said(), other.reason))
            .then_with(|| asked(self).total_cmp(&asked(other)))
            .then_with(|| self.message.cmp(&other.message))
    }

    /// The same if an exchange had said `message` about it.
    fn with_message(&self, message: &str) -> Self {
        Self {
            words: self.words.clone(),
            asked: self.asked.clone(),
            message: message.to_owned(),
            written: OnceCell::new(),
            ..*self
        }
    }

    fn numbers(&self) -> impl Iterator<Item = &Number> {
        let own = match &self.words {
            Words::Said(_) | Words::Own(_) | Words::Time(_) => [].as_slice(),
            Words::Number(number) => std::slice::from_ref(number),
            Words::Both(both) => both,
        };
        own.iter().chain(&self.asked)
    }

    fn numbers_mut(&mut self) -> impl Iterator<Item = &mut Number> {
        let own = match &mut self.words {
            Words::Said(_) | Words::Own(_) | Words::Time(_) => [].as_mut_slice(),
            Words::Number(number) => std::slice::from_mut(number),
            Words::Both(both) => both,
        };
        own.iter_mut().chain(&mut self.asked)
    }

    /// The same for cells whose widths differ only by how great their numbers are. It is one number,
    /// since a table compares it for each of its cells, and in a plugin texts compare letter by letter.
    fn likeness(&self) -> u64 {
        let time = match &self.words {
            Words::Time(time) => time.likeness(),
            Words::Said(_) | Words::Own(_) | Words::Number(_) | Words::Both(_) => 0,
        };
        let [said, reason] = [self.said(), self.reason].map(place);
        let has_bar = u64::from(self.bar.is_some());
        let own = mixed([self.ink as u64, has_bar, time, said, reason]);
        let numbers = self.numbers().map(Number::likeness);
        numbers.fold(own, |all, number| mixed([all, number]))
    }

    /// Makes its numbers as great as those of `other`, a cell [like](Self::likeness) it, so that it is as
    /// wide as the wider of the two.
    fn widen(&mut self, other: &Self) {
        for (one, other) in self.numbers_mut().zip(other.numbers()) {
            let sizes = [&*one, other].map(|number| number.value.abs());
            if sizes[0].total_cmp(&sizes[1]).is_lt() {
                one.value = other.value;
            }
        }
    }
}

/// A number for `text` that no other has. The same text in another place has another one, which a
/// table's own words and its symbol hardly are.
fn place(text: &str) -> u64 {
    mixed([text.as_ptr().addr() as u64, text.len() as u64])
}

/// A number that hardly ever comes from another text.
fn letters(text: &str) -> u64 {
    let (words, rest) = text.as_bytes().as_chunks();
    let words = words.iter().map(|&word| u64::from_le_bytes(word));
    let rest = rest.iter().map(|&byte| u64::from(byte));
    mixed(words.chain(rest).chain([text.len() as u64]))
}

/// `text` with a 0 for every digit.
fn without_digits(text: &str) -> String {
    let zero = |letter: char| if letter.is_ascii_digit() { '0' } else { letter };
    text.chars().map(zero).collect()
}

/// Those of `parts` that say something, with commas between them.
fn listed(parts: &[&str]) -> String {
    let parts = parts.iter().copied().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

/// Those of `parts` that say something, each with a dot before it, as they follow a text.
fn dotted(parts: &[&str]) -> String {
    let parts = parts.iter().filter(|part| !part.is_empty());
    parts.flat_map(|part| [" · ", part]).collect()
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

/// What a cell's width comes from. Digits are all as wide, so a table has few shapes to measure.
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
        let written = cell.written();
        Self {
            text: without_digits(&written.text),
            ink: cell.ink,
            has_bar: cell.bar.is_some(),
            follows: written.follows.clone(),
        }
    }
}

/// How many of a column's messages of an exchange are measured, those with the most letters. Each may
/// be another one and long, which costs much, and one may be cut where these are narrower.
const MESSAGES: usize = 8;

/// The shapes of the widest of `cells`. Of those that are [alike](Cell::likeness) the one with the
/// greatest number is the widest, so that only this one is written.
fn shapes<'a>(cells: impl Iterator<Item = &'a Cell>) -> BTreeSet<Shape> {
    let by_letters = |cell: &'a Cell| (cell.message.chars().count(), cell.message.as_str());
    let cells: Vec<_> = cells.map(|cell| (cell, by_letters(cell))).collect();
    let mut longest = BTreeSet::new();
    let told = cells.iter().map(|(_, message)| *message);
    for message in told.filter(|(_, text)| !text.is_empty()) {
        longest.insert(message);
        if longest.len() > MESSAGES {
            longest.pop_first();
        }
    }
    let least = longest.pop_first();
    let mut widest: BTreeMap<u64, Cell> = BTreeMap::new();
    for (cell, message) in cells {
        let message = if Some(message) < least { "" } else { message.1 };
        let entry = widest.entry(mixed([cell.likeness(), letters(message)]));
        entry
            .and_modify(|widest| widest.widen(cell))
            .or_insert_with(|| cell.with_message(message));
    }
    widest.values().map(Shape::of).collect()
}

/// One of the tables with its rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Table {
    pub(crate) columns: Vec<Column>,
    pub(crate) lines: Vec<Line>,
}

/// A column of a table's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub(crate) head: Head,
    /// Those of its widest cells.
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
        let write = Write {
            books,
            market,
            quote: market.quote.as_str().into(),
            symbol: market.symbol.as_str().into(),
            zone: Rc::new(market.zone.clone()),
        };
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
                shapes: shapes(cells),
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
        Tab::Orders => books.orders_with(&market.unknown).len(),
        Tab::Balances | Tab::History => 0,
    };
    (count > 0).then_some(count)
}

/// What stands in place of the rows of `tab` where there are none. "No history" is a promise, so it
/// takes a broker that says what became of the orders. An account is [ready](Books::are_told) only
/// once it says the rest.
pub(crate) fn empty(tab: Tab, books: &Books) -> &'static str {
    if tab == Tab::History && !books.knows_news {
        NONE
    } else {
        tab.empty()
    }
}

/// The profit or loss in percent of `price` against `base`.
fn percent(price: f64, base: f64) -> Option<f64> {
    (base > 0.0).then(|| (price / base - 1.0) * 100.0)
}

/// What the keys of the orders and of the news come from.
const ORDERS: Key = Key::named("order");
const NEWS: Key = Key::named("news");

/// Writes an account's tables.
struct Write<'a> {
    books: &'a Books,
    market: &'a Market,
    /// The market's quote currency.
    quote: Rc<str>,
    symbol: Rc<str>,
    zone: Rc<ZoneOffsets>,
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
        let holds = |standing: &Standing| standing.position != 0.0;
        let Some(standing) = self.books.standing.filter(holds) else {
            return (heads, Vec::new());
        };
        let (held, average) = (standing.position, standing.average);
        let last = self.books.last;
        let both = last.zip(average);
        let gain = both.map(|(last, average)| (last - average) * held);
        // A short position gains what the price loses.
        let share = both.and_then(|(last, average)| percent(last, average));
        let share = share.zip(gain).map(|(share, gain)| share.copysign(gain));
        let cells = vec![
            self.symbol(),
            size(Some(held), self.decimals([Some(held)])),
            self.average(average),
            self.price(last),
            self.money(last.map(|last| last * held)),
            self.live(self.gain(gain)),
            self.live(signed(share, Unit::Percent)),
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
        let orders = self.books.orders_with(&self.market.unknown);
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
        if closing().any(is_doubtful) {
            return self.price(None);
        }
        let mut exits = closing().filter(is_one);
        let name = if is_stop { "stops" } else { "targets" };
        match (exits.next(), exits.count()) {
            (None, _) => Cell::text("None").inked(Ink::Muted),
            (Some(order), 0) => self.price(order.prices.and_then(Prices::first)),
            (Some(_), more) => Cell::own(format!("{} {name}", more + 1)),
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
        let orders = self.books.orders_with(&self.market.unknown);
        let has_unknown = orders.iter().any(|order| order.is_unknown);
        if has_unknown {
            heads.push(Head::right("State").untitled().goes(9));
        }
        let sizes = orders
            .iter()
            .flat_map(|order| [order_size(order), order.filled]);
        let decimals = self.decimals(sizes);
        let mut names = BTreeMap::new();
        let lines = orders.iter().map(|order| {
            let mut cells = self.order(order, decimals);
            if has_unknown {
                let state = if order.is_unknown { "Unknown" } else { "" };
                cells.push(Cell::text(state).inked(Ink::Warning));
            }
            // Two can have one name if the broker doesn't say which one a strategy placed.
            let Name {
                by_strategy,
                time,
                id,
            } = order.name;
            let copies = names.entry((by_strategy, time, id)).or_insert(0);
            let copy = *copies;
            *copies += 1;
            let name = [
                by_strategy.map_or(2, u64::from),
                time.cast_unsigned(),
                u64::from(id.is_some()),
                id.unwrap_or_default().cast_unsigned(),
            ];
            Line {
                key: ORDERS.child(mixed(name)).child(copy),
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
            self.symbol(),
            side(order.remaining),
            self.kind(order),
            size(order_size(order), decimals),
            filled_cell,
            self.order_price(order.prices),
            Cell::number(from_last.map(|value| Number {
                value,
                unit: Unit::Percent,
                has_plus: true,
            })),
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
        let known = price.zip(average).zip(self.books.terms.taker_fee);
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
            cells: [Cell::own(asset)].into_iter().chain(cells).collect(),
        };
        let claimed = |total: Option<f64>, free: Option<f64>| {
            let both = total.zip(free);
            both.map(|(total, free)| add(total, -free))
        };
        let decimals = money_decimals(&self.quote);
        let amount =
            |value: Option<f64>| Cell::number(value.map(|value| Number::plain(value, decimals)));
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
        let newest = self.books.news.first();
        let newest = newest.map(|one| date_in(&self.zone, one.time).year);
        let news = self.books.news.iter();
        let sizes = news
            .clone()
            .flat_map(|one| [news_size(one), asked_for(one)]);
        let decimals = self.decimals(sizes);
        let lines = news.map(|one| Line {
            key: NEWS.child(one.identity()).child(one.copy),
            cells: self.news(one, newest, decimals),
        });
        (heads, lines.collect())
    }

    /// The cells of `one`, whose sizes have so many `decimals`.
    fn news(&self, one: &News, newest: Option<i64>, decimals: u8) -> Vec<Cell> {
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
            words: Words::Time(self.time(one.time, newest)),
            ..Cell::default()
        };
        let result = Cell {
            asked: asked_for(one).map(|asked| Number::plain(asked, decimals)),
            ..reason::result(one)
        };
        vec![
            time.inked(Ink::Muted),
            self.symbol(),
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
        if order.of.is_some() && has_no_stop && self.closes(order) == Some(true) {
            Cell::text("Target")
        } else {
            kind(order.prices)
        }
    }

    fn symbol(&self) -> Cell {
        Cell::own(Rc::clone(&self.symbol))
    }

    fn price(&self, value: Option<f64>) -> Cell {
        Cell::number(value.map(|value| self.whole_price(value)))
    }

    /// A price with all of its decimals.
    fn whole_price(&self, value: f64) -> Number {
        let decimals = self.books.decimals;
        let least = decimals.price.or(decimals.bars).unwrap_or_default();
        Number::plain(value, needed_decimals(value).max(least))
    }

    /// What a unit cost on average, which mostly lies between two steps.
    fn average(&self, value: Option<f64>) -> Cell {
        Cell::number(value.map(|value| match self.books.decimals.price {
            Some(decimals) => Number::plain(value, decimals),
            None => self.whole_price(value),
        }))
    }

    /// The price an order waits for: the stop, the limit, or the first and then the second of one that
    /// has both.
    fn order_price(&self, prices: Option<Prices>) -> Cell {
        let prices = prices.unwrap_or_default();
        let (Some(stop), Some(limit)) = (prices.stop, prices.limit) else {
            return self.price(prices.first());
        };
        Cell {
            words: Words::Both([stop, limit].map(|price| self.whole_price(price))),
            value: Some(stop),
            ..Cell::default()
        }
    }

    /// How many decimals all of `sizes` show, so that they line up: as many as the longest needs, and
    /// at least 4, or as many as the market's step has if those are fewer.
    fn decimals(&self, sizes: impl IntoIterator<Item = Option<f64>>) -> u8 {
        let least = self.books.decimals.size.map_or(4, |step| step.min(4));
        let sizes = sizes.into_iter().flatten();
        sizes.map(needed_decimals).fold(least, u8::max)
    }

    fn money(&self, value: Option<f64>) -> Cell {
        Cell::number(value.map(|value| Number {
            value,
            unit: Unit::Money(Rc::clone(&self.quote)),
            has_plus: false,
        }))
    }

    fn gain(&self, value: Option<f64>) -> Cell {
        signed(value, Unit::Money(Rc::clone(&self.quote)))
    }

    /// `cell` in grey while the price it is worked out from isn't a live one.
    fn live(&self, cell: Cell) -> Cell {
        if self.market.is_connected {
            cell
        } else {
            cell.inked(Ink::Muted)
        }
    }

    /// The time `at`, with its year if that isn't the `newest`.
    fn time(&self, at: Timestamp, newest: Option<i64>) -> Time {
        let date = date_in(&self.zone, at);
        Time {
            at,
            date,
            zone: Rc::clone(&self.zone),
            has_year: newest.is_some_and(|newest| newest != date.year),
        }
    }
}

/// A cell with the size `value`, with the `decimals` that [`Write::decimals`] gives all beside it.
fn size(value: Option<f64>, decimals: u8) -> Cell {
    Cell::number(value.map(|value| Number::plain(value, decimals)))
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
    let never_filled = || one.asked.filter(|_| is_new_order(one));
    one.size.or_else(never_filled).map(f64::abs)
}

/// The size that was asked for, where the order got less than that.
fn asked_for(one: &News) -> Option<f64> {
    let is_less = one.outcome == Outcome::PartlyFilled || one.cut.is_some();
    let is_shown = is_less && !is_refusal(one);
    one.asked.filter(|_| is_shown).map(f64::abs)
}

/// `value` of `unit` with a plus above 0, in the colour of a gain or a loss.
fn signed(value: Option<f64>, unit: Unit) -> Cell {
    let number = value.map(|value| Number {
        value,
        unit,
        has_plus: true,
    });
    let ink = match &number {
        Some(number) if !number.shows_zero() => {
            if number.value.is_sign_positive() {
                Ink::Up
            } else {
                Ink::Down
            }
        }
        _ => Ink::Muted,
    };
    Cell::number(number).inked(ink)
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
