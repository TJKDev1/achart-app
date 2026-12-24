//! What the ticket says: the words under its fields, of its sums and on its button.
//!
//! A text that may be too long comes as several, the best first, and the first that fits shows. So a
//! number is there as a whole or not at all, since one without its end reads as another one.

use achart_plugin_account_view::market::Market;
use achart_plugin_account_view::numbers::{
    money, money_sign, percentage, with_decimals, with_sign,
};

use crate::{Cut, Draft, Exit, Field, Kind, Problem, Resting, Side, Step, Sums, Unit, is_nothing};

/// What stands for a number nobody knows.
const NONE: &str = "\u{2013}";
/// Between two things in one line.
const DOT: &str = " \u{b7} ";

/// How a text looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    /// A number of its own.
    Text,
    /// What explains another.
    Muted,
    /// A gain.
    Up,
    /// A loss.
    Down,
    /// The order can go, and may not be what the user meant.
    Warning,
    /// The order can't go.
    Danger,
}

/// A text in one or more lengths, the longest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Words {
    pub(crate) texts: Vec<String>,
    pub(crate) ink: Ink,
}

impl Words {
    fn new(ink: Ink, texts: impl IntoIterator<Item = String>) -> Self {
        Self {
            texts: texts.into_iter().collect(),
            ink,
        }
    }

    fn muted(texts: impl IntoIterator<Item = String>) -> Self {
        Self::new(Ink::Muted, texts)
    }
}

/// What is on the button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ButtonWords {
    pub(crate) name: String,
    /// The order's size after the name, with the coin's name and without. None while there is no size, or
    /// where the host shows the order before it goes.
    pub(crate) sizes: Vec<String>,
}

impl ButtonWords {
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            sizes: Vec::new(),
        }
    }

    /// All of it in a line.
    pub(crate) fn line(&self) -> String {
        match self.sizes.first() {
            Some(size) => format!("{} {size}", self.name),
            None => self.name.clone(),
        }
    }
}

/// A line of the sums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) ink: Ink,
    /// Whether it is the one that counts.
    pub(crate) is_strong: bool,
}

/// What the ticket's words are about.
#[derive(Clone, Copy, Debug)]
pub(crate) struct About<'a> {
    pub(crate) draft: &'a Draft,
    pub(crate) sums: &'a Sums,
    pub(crate) market: &'a Market,
    /// The step of its sizes.
    pub(crate) step: Step,
    /// Whether the user tried to send it, so that an empty field is a mistake.
    pub(crate) was_tried: bool,
}

impl About<'_> {
    fn is_sale(&self) -> bool {
        self.draft.side == Side::Sell
    }

    fn money(&self, value: f64) -> String {
        money(value, &self.market.quote)
    }

    /// `size` in coins with their name, and without.
    fn coins(&self, size: f64) -> [String; 2] {
        let size = self.step.write_size(size);
        [format!("{size} {}", self.market.base), size]
    }

    /// What there is for the order, at the right of the heading.
    pub(crate) fn free(&self) -> Words {
        // An order at the market can sell what other sales claim, which Balances doesn't call free.
        let name = if self.is_sale() && self.draft.kind == Kind::Market {
            "Max"
        } else {
            "Free"
        };
        let Some(free) = self.sums.free else {
            return Words::muted([nothing_free()]);
        };
        if self.is_sale() {
            let [with_name, size] = self.coins(free);
            let texts = [
                format!("{name} {with_name}"),
                format!("{name} {size}"),
                size,
            ];
            return Words::muted(texts);
        }
        let cash = self.money(free);
        Words::muted([format!("{name} {cash}"), cash])
    }

    /// Whether `field` keeps the order from going and is marked for it. An empty one isn't until the
    /// user tried to send the order.
    pub(crate) fn is_marked(&self, field: Field) -> bool {
        match self.sums.problem(field) {
            Some(Problem::Wrong(_)) => true,
            Some(Problem::Missing(_)) => self.was_tried,
            Some(Problem::Odd(_)) | None => false,
        }
    }

    /// What stands under `field`: what is wrong with it, or else what it comes to.
    pub(crate) fn caption(&self, field: Field) -> Words {
        let ink = match self.sums.problem(field) {
            _ if self.is_marked(field) => Ink::Danger,
            Some(Problem::Odd(_)) => Ink::Warning,
            _ => Ink::Muted,
        };
        match self.sums.problem(field) {
            Some(Problem::Missing(text)) => Words::new(ink, [(*text).to_owned()]),
            Some(Problem::Wrong(text) | Problem::Odd(text)) => {
                // Without room for its number it still says what is wrong.
                Words::new(ink, [text.clone(), before_number(text).to_owned()])
            }
            None => Words::muted(match field {
                Field::Price => self.of_price(),
                Field::Amount => self.of_amount(),
                Field::Stop => self.of_exit(self.sums.stop),
                Field::Target => self.of_exit(self.sums.target),
            }),
        }
    }

    fn of_price(&self) -> Vec<String> {
        if self.draft.kind == Kind::Market {
            return vec!["Last price".to_owned()];
        }
        let distance = self.sums.distance.map(signed_percentage);
        let distances = distance.map(|distance| vec![format!("{distance} from last"), distance]);
        distances.unwrap_or_default()
    }

    /// What isn't in the field already.
    fn of_amount(&self) -> Vec<String> {
        let size = self.sums.size.map(|size| self.coins(size));
        let size = size.map(|[size, _]| size);
        let value = self.sums.value.map(|value| self.money(value));
        let share = self.sums.share;
        let share = share.map(|share| format!("{}%", with_decimals(share, 0, 1)));
        joined(match self.draft.unit {
            Unit::Coins => [value, share],
            Unit::Money => [size, share],
            Unit::Percent => [size, value],
        })
    }

    fn of_exit(&self, exit: Option<Exit>) -> Vec<String> {
        let exit = exit.unwrap_or_default();
        let gain = exit.gain.map(|gain| with_sign(gain, self.money(gain)));
        joined([gain, exit.distance.map(signed_percentage)])
    }

    /// The fee, what the order costs or brings in, and what a sale made.
    pub(crate) fn lines(&self) -> Vec<Line> {
        let written = |value: Option<f64>| match value {
            Some(value) => self.money(value),
            None => NONE.to_owned(),
        };
        let line = |label, value, is_strong| Line {
            label,
            value: written(value),
            ink: Ink::Text,
            is_strong,
        };
        let total = if self.is_sale() { "Receive" } else { "Cost" };
        let mut lines = vec![
            line("Fee", self.sums.fee, false),
            line(total, self.sums.total, true),
        ];
        if self.is_sale() {
            let mut result = line("Result", self.sums.result, false);
            if let Some(gain) = self.sums.result {
                result.value = with_sign(gain, result.value);
                result.ink = if is_nothing(gain, &self.market.quote) {
                    Ink::Text
                } else if gain.is_sign_negative() {
                    Ink::Down
                } else {
                    Ink::Up
                };
            }
            lines.push(result);
        }
        lines
    }

    /// What is on the button of an account that `is_live` or on paper.
    pub(crate) fn button(&self, is_live: bool) -> ButtonWords {
        let word = if self.is_sale() { "sell" } else { "buy" };
        if is_live {
            // The host asks before it sends that, with all of its numbers.
            return ButtonWords::new(format!("Review live {word}…"));
        }
        let size = self.sums.size.filter(|&size| size > 0.0);
        ButtonWords {
            sizes: size.map_or_else(Vec::new, |size| self.coins(size).into()),
            ..ButtonWords::new(format!("Paper {word}"))
        }
    }

    /// What a sale does to the orders that rest, or nothing if they stay as they are.
    pub(crate) fn changes(&self) -> Vec<String> {
        const UNKNOWN: &str = "Orders may change";
        let Some(cuts) = &self.sums.cuts else {
            return vec![UNKNOWN.to_owned()];
        };
        let mut groups = Group::all(cuts);
        if groups.is_empty() {
            return Vec::new();
        }
        let count: usize = groups.iter().map(|group| group.before).sum();
        if count > 2 {
            // The stops first, since they are what the user must not lose from sight.
            groups.sort_by_key(|group| !group.has_stops());
        }
        let parts = groups.iter().map(|group| group.says(self.step));
        let all = parts.collect::<Vec<_>>().join(DOT);
        let mut texts = vec![all.clone()];
        texts.extend(in_short(&groups, self.step));
        texts.push(
            all.replace(" stays on ", " on ")
                .replace(" stay on ", " on "),
        );
        texts.push(UNKNOWN.to_owned());
        texts
    }
}

/// What stands at the right of the heading while nobody knows what there is.
pub(crate) fn nothing_free() -> String {
    format!("Free {NONE}")
}

/// The names of the units in the size's field.
pub(crate) fn units(market: &Market) -> [String; 3] {
    let sign = money_sign(&market.quote).map(String::from);
    let money = sign.unwrap_or_else(|| market.quote.clone());
    [market.base.clone(), money, "%".to_owned()]
}

/// `distance` in percent with its sign.
fn signed_percentage(distance: f64) -> String {
    with_sign(distance, percentage(distance))
}

/// Both `parts` in a line, and then the first that is there alone.
fn joined(parts: [Option<String>; 2]) -> Vec<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    let first = parts.first().cloned();
    let both = (parts.len() > 1).then(|| parts.join(DOT));
    both.into_iter().chain(first).collect()
}

/// The words of `text` before its first number.
fn before_number(text: &str) -> &str {
    let is_word = |word: &&str| !word.contains(|letter: char| letter.is_ascii_digit());
    let words = text.split(' ').take_while(is_word);
    let length: usize = words.map(|word| word.len() + 1).sum();
    text.get(..length.saturating_sub(1)).unwrap_or(text)
}

/// What a sale leaves of the orders of one kind, whoever placed them.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    kind: Resting,
    before: usize,
    after: Option<usize>,
    size: Option<f64>,
}

impl Group {
    /// The groups in `cuts`, in the order in which they give way.
    fn all(cuts: &[Cut]) -> Vec<Self> {
        let mut groups: Vec<Self> = Vec::new();
        for cut in cuts {
            if let Some(group) = groups.iter_mut().find(|group| group.kind == cut.kind) {
                group.before += cut.before;
                group.after = group.after.zip(cut.after).map(|(one, other)| one + other);
                group.size = group.size.zip(cut.size).map(|(one, other)| one + other);
            } else {
                groups.push(Self {
                    kind: cut.kind,
                    before: cut.before,
                    after: cut.after,
                    size: cut.size,
                });
            }
        }
        groups
    }

    fn has_stops(&self) -> bool {
        matches!(self.kind, Resting::Stop | Resting::StopAndTarget)
    }

    /// Whether `count` of them are one order.
    fn is_one(&self, count: Option<usize>) -> bool {
        count == Some(1) && self.kind != Resting::StopAndTarget
    }

    /// Whether none of it is left.
    fn ends(&self) -> bool {
        self.after == Some(0)
    }

    /// `count` of them, or some if nobody knows how many.
    fn name(&self, count: Option<usize>) -> String {
        let (one, many) = match self.kind {
            Resting::Limit => ("Limit", "limits"),
            Resting::Target => ("Target", "targets"),
            Resting::Stop => ("Stop", "stops"),
            Resting::StopAndTarget => ("Stop and target", "stops and targets"),
        };
        match count {
            Some(1) => one.to_owned(),
            Some(count) => format!("{count} {many}"),
            None => format!("{one}s").replace("Stop and", "Stops and"),
        }
    }

    fn says(&self, step: Step) -> String {
        if self.ends() {
            let ends = if self.is_one(Some(self.before)) {
                "ends"
            } else {
                "end"
            };
            return format!("{} {ends}", self.name(Some(self.before)));
        }
        let name = self.name(self.after);
        let Some(size) = self.size else {
            return format!("{name} may change");
        };
        let stays = if self.is_one(self.after) {
            "stays"
        } else {
            "stay"
        };
        format!("{name} {stays} on {}", step.write_size(size))
    }
}

/// The same with fewer words: what the stops still cover, and how many others end. Only where that is
/// all there is to say.
fn in_short(groups: &[Group], step: Step) -> Option<String> {
    let stops = groups.iter().find(|group| group.has_stops())?;
    let size = step.write_size(stops.size?);
    let text = match stops.kind {
        Resting::StopAndTarget if stops.ends() => "Exits end".to_owned(),
        Resting::StopAndTarget => format!("Exits stay on {size}"),
        Resting::Stop | Resting::Limit | Resting::Target => stops.says(step),
    };
    let mut others = groups.iter().filter(|group| group.kind != stops.kind);
    let ended: usize = others.clone().map(|group| group.before).sum();
    others.all(Group::ends).then(|| match ended {
        0 => text,
        1 => format!("{text}{DOT}1 ends"),
        _ => format!("{text}{DOT}{ended} end"),
    })
}
