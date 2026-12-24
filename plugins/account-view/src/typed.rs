//! What the user typed into a field with a number: the ticket's, and those on the chart. A number
//! that is read in another way than it was meant costs money, so there is one place to read it.

use crate::numbers::money_sign;

/// What a field's number counts, which says what sign may stand beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counts<'a> {
    /// Coins, without a sign.
    Coins,
    /// This currency, for an amount or a price.
    Money(&'a str),
    /// A share in percent.
    Percent,
}

impl Counts<'_> {
    /// `text` without the sign that belongs to it. Any other sign stays, and no number has one.
    fn without_sign<'a>(&self, text: &'a str) -> &'a str {
        let sign = match self {
            Self::Coins => None,
            Self::Money(currency) => money_sign(currency),
            Self::Percent => Some('%'),
        };
        let without = sign.and_then(|sign| {
            let before = text.strip_prefix(sign).filter(|_| *self != Self::Percent);
            before.or(text.strip_suffix(sign))
        });
        without.unwrap_or(text)
    }
}

/// A field's text as a number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Typed {
    /// Nothing is typed.
    Empty,
    /// It isn't a number from 0 up, or not one that is sure.
    Wrong,
    /// A number from 0 up.
    Number(f64),
}

impl Typed {
    /// Reads `text`, whose point or comma may be the sign of the decimals or of thousands:
    ///
    /// - One comma that can't stand for thousands is a decimal comma: `0,05`, `95400,5`.
    /// - Of a point and a comma the last is the decimal sign: `1,500.00`, `1.250,5`.
    /// - Several of one sign are thousands: `1,250,000`, `1.250.000`.
    /// - `1,500` and `1.500` could be either, so they are read as the app writes numbers: 1500 and
    ///   1.5.
    ///
    /// Thousands come after one to three digits that don't start with a 0, in groups of three.
    /// Anything else is no number, and nothing is left out to make it one. A `k` at the end is
    /// thousands, and the sign of what the field `counts` may stand beside it.
    #[must_use]
    pub fn read(text: &str, counts: Counts<'_>) -> Self {
        let text = counts.without_sign(text.trim());
        if text.is_empty() {
            return Self::Empty;
        }
        // The exponent moves the point without rounding.
        let number = match text.strip_suffix(['k', 'K']) {
            Some(thousands) => plain(thousands).map(|number| format!("{number}e3")),
            None => plain(text),
        };
        let number = number.and_then(|number| number.parse().ok());
        let number = number.filter(|number: &f64| number.is_finite());
        number.map_or(Self::Wrong, Self::Number)
    }

    /// The number, if it is one above 0.
    #[must_use]
    pub fn above_0(self) -> Option<f64> {
        match self {
            Self::Number(number) if number > 0.0 => Some(number),
            Self::Number(_) | Self::Empty | Self::Wrong => None,
        }
    }
}

/// The digits of `text` with a point before the decimals and no sign of thousands, or `None` if it is
/// no number that is sure.
fn plain(text: &str) -> Option<String> {
    let is_sign = |letter: char| letter == ',' || letter == '.';
    if !text
        .chars()
        .all(|letter| is_digit(letter) || is_sign(letter))
        || !text.contains(is_digit)
    {
        return None;
    }
    let Some((before, after)) = text.rsplit_once(is_sign) else {
        return Some(text.to_owned());
    };
    let (sign, other) = if text.ends_with(&format!(",{after}")) {
        (',', '.')
    } else {
        ('.', ',')
    };
    let is_alone = !before.contains(is_sign);
    let is_thousands = before.contains(sign) || (is_alone && sign == ',');
    if is_thousands && is_grouped(text, sign) {
        Some(text.replace(sign, ""))
    } else if is_alone || (!before.contains(sign) && is_grouped(before, other)) {
        Some(format!("{}.{after}", before.replace(other, "")))
    } else {
        None
    }
}

fn is_digit(letter: char) -> bool {
    letter.is_ascii_digit()
}

/// Whether `text` is digits in groups of three with `sign` between them.
fn is_grouped(text: &str, sign: char) -> bool {
    let mut groups = text.split(sign);
    let first = groups.next().unwrap_or_default();
    let is_group = |group: &str| group.len() == 3 && group.chars().all(is_digit);
    let is_first = (1..=3).contains(&first.len()) && first.chars().all(is_digit);
    is_first && !first.starts_with('0') && groups.all(is_group)
}

/// The text of a field with a number, and whether the field wrote it itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    text: String,
    is_own: bool,
}

impl Text {
    /// One that the user typed or pasted.
    #[must_use]
    pub fn typed(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_own: false,
        }
    }

    /// One that the field wrote, as the app writes numbers.
    #[must_use]
    pub fn written(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_own: true,
        }
    }

    /// Takes in what stands in the field after a key or a paste. One that changes nothing leaves the
    /// field's own text its own.
    pub fn edit(&mut self, text: &str) {
        if self.text != text {
            *self = Self::typed(text);
        }
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Writes the number out as `write` does, as when the user leaves the field or presses Enter.
    /// Says whether the user has to see it before anything goes: it is another number now, or a
    /// comma, points for thousands, a `k` or a point before three digits might have been meant in
    /// another way.
    ///
    /// A text that is no number stays, and there is nothing to see: no order goes with it.
    pub fn settle(&mut self, counts: Counts<'_>, write: impl FnOnce(f64) -> String) -> bool {
        let Typed::Number(typed) = Typed::read(&self.text, counts) else {
            return false;
        };
        let text = write(typed);
        let has_sign = !self.is_own && self.has_unsure_sign();
        let is_unsure = has_sign || self.may_be_thousands(counts, &text);
        // One past 10^15 is written with an exponent, which no field reads.
        let Typed::Number(written) = Typed::read(&text, counts) else {
            return is_unsure;
        };
        *self = Self::written(text);
        is_unsure || written.total_cmp(&typed).is_ne()
    }

    /// Whether it has a comma, points for thousands or a `k`, as in `1,5k`.
    fn has_unsure_sign(&self) -> bool {
        self.text.contains([',', 'k', 'K']) || self.text.matches('.').count() > 1
    }

    /// Whether its only point may stand for thousands, as in `1.500`. Not if the number is `written`
    /// just so, as `1.234` is where a price has three decimals.
    fn may_be_thousands(&self, counts: Counts<'_>, written: &str) -> bool {
        let number = counts.without_sign(self.text.trim());
        number.contains('.') && is_grouped(number, '.') && number != counts.without_sign(written)
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self::typed(text)
    }
}
