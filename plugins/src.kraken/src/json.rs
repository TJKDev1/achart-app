//! A small JSON reader for Kraken's answers.
//!
//! The SDK has no JSON parser, and a plugin adds no dependency without the app's say-so, so this
//! reads RFC 8259 JSON into a tree. Numbers keep the text they were written with, so a price
//! becomes an `f64` in one rounding, by [`decimal`], however Kraken wrote it.

use std::fmt::{self, Write as _};

/// The deepest a document may nest arrays and objects. Kraken's answers nest four deep, and a
/// limit keeps a hostile answer from exhausting the plugin's stack.
const MAX_DEPTH: usize = 32;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    /// A number, as the text it was written with, such as `-0.25e3`.
    Number(String),
    String(String),
    Array(Vec<Json>),
    /// The members in the order the document lists them.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Reads `text`, which holds one value and nothing after it but whitespace.
    ///
    /// # Errors
    ///
    /// Where the text stops being JSON.
    pub(crate) fn parse(text: &str) -> Result<Self, JsonError> {
        let mut reader = Reader::new(text);
        let value = reader.value()?;
        reader.finish()?;
        Ok(value)
    }

    /// The member `key` of an object, or `None` for another value or a missing member.
    pub(crate) fn get(&self, key: &str) -> Option<&Self> {
        self.members()?
            .iter()
            .find_map(|(name, value)| (name == key).then_some(value))
    }

    pub(crate) fn members(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Object(members) => Some(members),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Array(_) => None,
        }
    }

    pub(crate) fn items(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::String(_) | Self::Object(_) => {
                None
            }
        }
    }

    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(text) => Some(text),
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            Self::Null | Self::Number(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => {
                None
            }
        }
    }

    /// A number written as an integer that fits an `i64`, such as `1794596400`.
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(text) => text.parse().ok(),
            Self::Null | Self::Bool(_) | Self::String(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// A number, or a string holding a decimal number, as the nearest `f64`. Kraken's REST
    /// answers write prices as strings, such as `"68925.4"`, and its WebSocket as numbers.
    pub(crate) fn as_decimal(&self) -> Option<f64> {
        match self {
            Self::Number(text) | Self::String(text) => decimal(text),
            Self::Null | Self::Bool(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }

    /// How many decimals a decimal string is written with, trailing zeros included: 1 for
    /// `"47942.0"`. A number has none to tell, since JSON writers drop its trailing zeros.
    pub(crate) fn written_decimals(&self) -> Option<u8> {
        let fraction = self
            .as_str()?
            .split_once('.')
            .map_or("", |(_, after)| after);
        u8::try_from(fraction.len()).ok()
    }
}

/// Where a document stops being JSON, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JsonError {
    /// The byte offset of the problem.
    pub(crate) at: usize,
    pub(crate) problem: &'static str,
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.problem, self.at)
    }
}

/// `text` as the nearest `f64`, if it is a finite decimal number in JSON's form: an optional
/// minus, digits with no leading zero, an optional fraction and an optional exponent.
///
/// Rust's parser rounds correctly, so the result is the `f64` closest to the decimal. That keeps
/// 15 significant digits exactly: a decimal of up to 15 digits prints back the same. Kraken's
/// prices carry at most 10 decimals and its volumes 8, so a bar of up to 15 digits, such as
/// `167.44154039`, survives whole. Longer values lose only digits past the 15th to 17th.
pub(crate) fn decimal(text: &str) -> Option<f64> {
    if !is_json_number(text.as_bytes()) {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// Whether `bytes` is a number in JSON's grammar, which leaves out `inf`, `NaN`, `+1` and `.5`.
fn is_json_number(bytes: &[u8]) -> bool {
    let rest = bytes.strip_prefix(b"-").unwrap_or(bytes);
    let rest = match rest {
        [b'0', after @ ..] => after,
        [b'1'..=b'9', ..] => skip_digits(rest),
        _ => return false,
    };
    let rest = match rest.strip_prefix(b".") {
        Some(fraction) => match skip_digits(fraction) {
            after if after.len() < fraction.len() => after,
            _ => return false,
        },
        None => rest,
    };
    let rest = match rest {
        [b'e' | b'E', exponent @ ..] => {
            let digits = exponent
                .strip_prefix(b"+")
                .or_else(|| exponent.strip_prefix(b"-"))
                .unwrap_or(exponent);
            let after = skip_digits(digits);
            if after.len() == digits.len() {
                return false;
            }
            after
        }
        other => other,
    };
    rest.is_empty()
}

fn skip_digits(bytes: &[u8]) -> &[u8] {
    let count = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    bytes.get(count..).unwrap_or_default()
}

/// Writes `text` as a JSON string, quotes included.
pub(crate) fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            control if u32::from(control) < 0x20 => {
                // Writing to a String can't fail.
                let _written = write!(quoted, "\\u{:04x}", u32::from(control));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

/// Reads a document one value at a time, for an answer too large to hold as a tree.
///
/// Kraken's `AssetPairs` answer is about 650 KiB, and building a [`Json`] of it allocates a
/// string for each of its tens of thousands of members, which costs more of the plugin's fuel
/// than a request gets. A reader walks the members with [`members`](Self::members), reads the
/// values it wants with [`value`](Self::value), and passes over the rest with
/// [`skip`](Self::skip), which allocates nothing.
pub(crate) struct Reader<'a> {
    /// The document's length, to say where a problem is.
    len: usize,
    /// What is left to read. Each step takes bytes off its front, never adds any back, so a
    /// read always ends.
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            len: text.len(),
            rest: text.as_bytes(),
        }
    }

    /// Checks that nothing but whitespace follows the value read.
    pub(crate) fn finish(&mut self) -> Result<(), JsonError> {
        self.skip_space();
        if self.rest.is_empty() {
            Ok(())
        } else {
            Err(self.error("text after the value"))
        }
    }

    /// Reads the value here as a tree.
    pub(crate) fn value(&mut self) -> Result<Json, JsonError> {
        self.read(0)
    }

    /// Passes over the value here, checking it, and keeps nothing of it.
    pub(crate) fn skip(&mut self) -> Result<(), JsonError> {
        self.pass(0)
    }

    /// Walks the object here, calling `member` with each member's name. `member` must read or
    /// skip the member's value.
    pub(crate) fn members(
        &mut self,
        mut member: impl FnMut(&mut Self, &str) -> Result<(), JsonError>,
    ) -> Result<(), JsonError> {
        self.skip_space();
        if self.peek() != Some(b'{') {
            return Err(self.error("a value that isn't an object"));
        }
        self.each_member(1, |reader, name, _depth| member(reader, name))
    }

    fn error(&self, problem: &'static str) -> JsonError {
        JsonError {
            at: self.len.saturating_sub(self.rest.len()),
            problem,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    /// Takes the byte [`peek`](Self::peek) saw.
    fn take_byte(&mut self) {
        self.rest = self.rest.get(1..).unwrap_or_default();
    }

    fn skip_space(&mut self) {
        let spaces = self
            .rest
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r'))
            .count();
        self.rest = self.rest.get(spaces..).unwrap_or_default();
    }

    /// Reads the bytes `word` or fails.
    fn expect(&mut self, word: &[u8]) -> Result<(), JsonError> {
        match self.rest.strip_prefix(word) {
            Some(after) => {
                self.rest = after;
                Ok(())
            }
            None => Err(self.error("an unknown word")),
        }
    }

    /// Reads the value here, at `depth`, as a tree.
    fn read(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.skip_space();
        match self.peek() {
            Some(b'{') => {
                let mut members = Vec::new();
                self.each_member(depth, |reader, name, depth| {
                    members.push((name.to_owned(), reader.read(depth)?));
                    Ok(())
                })?;
                Ok(Json::Object(members))
            }
            Some(b'[') => {
                let mut items = Vec::new();
                self.each_item(depth, |reader, depth| {
                    items.push(reader.read(depth)?);
                    Ok(())
                })?;
                Ok(Json::Array(items))
            }
            Some(b'"') => {
                let mut text = Vec::new();
                self.string(Some(&mut text))?;
                // The document is a `str`, and escapes write whole characters, so this holds.
                String::from_utf8(text)
                    .map(Json::String)
                    .map_err(|_not_utf8| self.error("a string that isn't UTF-8"))
            }
            Some(b'-' | b'0'..=b'9') => {
                let number = self.number()?;
                // Only ASCII digits and signs, so the bytes are UTF-8.
                String::from_utf8(number.to_vec())
                    .map(Json::Number)
                    .map_err(|_not_utf8| self.error("a malformed number"))
            }
            _ => self.literal(),
        }
    }

    /// Passes over the value here, at `depth`.
    fn pass(&mut self, depth: usize) -> Result<(), JsonError> {
        self.skip_space();
        match self.peek() {
            Some(b'{') => self.each_member(depth, |reader, _name, depth| reader.pass(depth)),
            Some(b'[') => self.each_item(depth, Self::pass),
            Some(b'"') => self.string(None),
            Some(b'-' | b'0'..=b'9') => self.number().map(|_number| ()),
            _ => self.literal().map(|_literal| ()),
        }
    }

    /// Reads `true`, `false` or `null`.
    fn literal(&mut self) -> Result<Json, JsonError> {
        match self.peek() {
            Some(b't') => self.expect(b"true").map(|()| Json::Bool(true)),
            Some(b'f') => self.expect(b"false").map(|()| Json::Bool(false)),
            Some(b'n') => self.expect(b"null").map(|()| Json::Null),
            Some(_) => Err(self.error("a byte that starts no value")),
            None => Err(self.error("the end where a value should be")),
        }
    }

    fn nested(&self, depth: usize) -> Result<usize, JsonError> {
        if depth >= MAX_DEPTH {
            Err(self.error("arrays and objects nested too deep"))
        } else {
            Ok(depth + 1)
        }
    }

    /// Walks the array here, calling `item` to read each item at the depth inside it.
    fn each_item(
        &mut self,
        depth: usize,
        mut item: impl FnMut(&mut Self, usize) -> Result<(), JsonError>,
    ) -> Result<(), JsonError> {
        let depth = self.nested(depth)?;
        self.take_byte();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.take_byte();
            return Ok(());
        }
        loop {
            item(self, depth)?;
            self.skip_space();
            match self.peek() {
                Some(b',') => self.take_byte(),
                Some(b']') => {
                    self.take_byte();
                    return Ok(());
                }
                _ => return Err(self.error("an array item not followed by `,` or `]`")),
            }
        }
    }

    /// Walks the object here, calling `member` with each name to read its value at the depth
    /// inside it.
    fn each_member(
        &mut self,
        depth: usize,
        mut member: impl FnMut(&mut Self, &str, usize) -> Result<(), JsonError>,
    ) -> Result<(), JsonError> {
        let depth = self.nested(depth)?;
        self.take_byte();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.take_byte();
            return Ok(());
        }
        let mut escaped = Vec::new();
        loop {
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(self.error("a member name that isn't a string"));
            }
            let quoted = self.rest;
            escaped.clear();
            self.string(Some(&mut escaped))?;
            // A name without escapes is its bytes in the document, which needs no copy: what
            // lies between the quotes, the string's length less the two quotes.
            let raw = quoted
                .get(1..quoted.len() - self.rest.len() - 1)
                .unwrap_or_default();
            let name = if raw.contains(&b'\\') {
                escaped.as_slice()
            } else {
                raw
            };
            let name = core::str::from_utf8(name)
                .map_err(|_not_utf8| self.error("a string that isn't UTF-8"))?;
            self.skip_space();
            if self.peek() != Some(b':') {
                return Err(self.error("a member name not followed by `:`"));
            }
            self.take_byte();
            member(self, name, depth)?;
            self.skip_space();
            match self.peek() {
                Some(b',') => self.take_byte(),
                Some(b'}') => {
                    self.take_byte();
                    return Ok(());
                }
                _ => return Err(self.error("a member not followed by `,` or `}`")),
            }
        }
    }

    /// Reads a number's bytes.
    fn number(&mut self) -> Result<&'a [u8], JsonError> {
        let length = self
            .rest
            .iter()
            .take_while(|byte| matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
            .count();
        let (number, after) = self.rest.split_at_checked(length).unwrap_or_default();
        if is_json_number(number) {
            self.rest = after;
            Ok(number)
        } else {
            Err(self.error("a malformed number"))
        }
    }

    /// Reads a string, from its opening quote to past its closing one, into `text` if given.
    fn string(&mut self, mut text: Option<&mut Vec<u8>>) -> Result<(), JsonError> {
        self.take_byte();
        loop {
            // Copies the run of plain bytes up to the next quote, backslash or control
            // character in one go, which costs far less fuel than a byte at a time.
            let run = self
                .rest
                .iter()
                .position(|&byte| byte == b'"' || byte == b'\\' || byte < 0x20)
                .ok_or_else(|| self.error("a string with no closing quote"))?;
            let (plain, after) = self.rest.split_at_checked(run).unwrap_or_default();
            if let Some(text) = text.as_deref_mut() {
                text.extend_from_slice(plain);
            }
            self.rest = after;
            match self.peek() {
                Some(b'"') => {
                    self.take_byte();
                    return Ok(());
                }
                Some(b'\\') => {
                    // Taken here rather than by `take_byte`, so the loop moves on through the
                    // slice alone.
                    self.rest = self.rest.get(1..).unwrap_or_default();
                    let character = self.escape()?;
                    if let Some(text) = text.as_deref_mut() {
                        let mut buffer = [0; 4];
                        text.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                    }
                }
                _ => return Err(self.error("a control character in a string")),
            }
        }
    }

    /// Reads the escape after a backslash.
    fn escape(&mut self) -> Result<char, JsonError> {
        let Some((&byte, after)) = self.rest.split_first() else {
            return Err(self.error("a string with no closing quote"));
        };
        self.rest = after;
        match byte {
            b'"' => Ok('"'),
            b'\\' => Ok('\\'),
            b'/' => Ok('/'),
            b'b' => Ok('\u{8}'),
            b'f' => Ok('\u{c}'),
            b'n' => Ok('\n'),
            b'r' => Ok('\r'),
            b't' => Ok('\t'),
            b'u' => self.unicode_escape(),
            _ => Err(self.error("an unknown escape")),
        }
    }

    /// Reads the four hex digits after `\u`, and a second escape for a surrogate pair.
    fn unicode_escape(&mut self) -> Result<char, JsonError> {
        let first = self.hex4()?;
        let code = if (0xd800..0xdc00).contains(&first) {
            self.expect(b"\\u")
                .map_err(|_missing| self.error("a lone surrogate"))?;
            let second = self.hex4()?;
            if !(0xdc00..0xe000).contains(&second) {
                return Err(self.error("a lone surrogate"));
            }
            0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
        } else {
            first
        };
        char::from_u32(code).ok_or_else(|| self.error("a lone surrogate"))
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let Some((digits, after)) = self.rest.split_first_chunk::<4>() else {
            return Err(self.error("a short `\\u` escape"));
        };
        let mut code = 0;
        for &digit in digits {
            let value = char::from(digit)
                .to_digit(16)
                .ok_or_else(|| self.error("a `\\u` escape that isn't hex"))?;
            code = code * 16 + value;
        }
        self.rest = after;
        Ok(code)
    }
}

#[cfg(test)]
mod tests;
