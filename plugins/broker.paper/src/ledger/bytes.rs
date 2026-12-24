//! The bytes of what the store keeps: a version, a checksum and then the values one after another.

use super::Unreadable;

/// The form this version writes, and the only one it reads. A change to what follows the checksum makes
/// it one more. No release wrote an older one.
const VERSION: u32 = 2;
/// The bytes of the version and of the checksum behind it.
const VERSION_BYTES: usize = 4;
const HEAD_BYTES: usize = VERSION_BYTES + 8;

/// Writes values one after another.
pub(crate) struct Writer(Vec<u8>);

impl Writer {
    pub(crate) fn new() -> Self {
        let mut bytes = VERSION.to_le_bytes().to_vec();
        bytes.resize(HEAD_BYTES, 0);
        Self(bytes)
    }

    pub(crate) fn put<const N: usize>(&mut self, bytes: [u8; N]) {
        self.0.extend(bytes);
    }

    pub(crate) fn int(&mut self, value: i64) {
        self.put(value.to_le_bytes());
    }

    pub(crate) fn float(&mut self, value: f64) {
        self.put(value.to_le_bytes());
    }

    /// A text behind its length.
    pub(crate) fn text(&mut self, value: &str) {
        self.put(u64::try_from(value.len()).unwrap_or(u64::MAX).to_le_bytes());
        self.0.extend(value.as_bytes());
    }

    pub(crate) fn flag(&mut self, value: bool) {
        self.put([u8::from(value)]);
    }

    /// Whether there is a value, and then the value.
    pub(crate) fn maybe<T>(&mut self, value: Option<T>, write: impl Fn(&mut Self, T)) {
        self.flag(value.is_some());
        if let Some(value) = value {
            write(self, value);
        }
    }

    /// Each value behind a mark, and a mark of its own at the end.
    pub(crate) fn list<T>(
        &mut self,
        values: impl IntoIterator<Item = T>,
        write: impl Fn(&mut Self, T),
    ) {
        for value in values {
            self.maybe(Some(value), &write);
        }
        self.flag(false);
    }

    /// The bytes, with their checksum.
    pub(crate) fn finish(self) -> Vec<u8> {
        let Self(mut bytes) = self;
        let sum = checksum(&bytes).to_le_bytes();
        bytes.splice(VERSION_BYTES..HEAD_BYTES, sum);
        bytes
    }
}

/// Reads what a [`Writer`] wrote, in the same order.
pub(crate) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Result<Self, Unreadable> {
        let mut reader = Self(bytes);
        // First, since a newer version may keep its checksum elsewhere.
        let version = u32::from_le_bytes(reader.take()?);
        if version > VERSION {
            return Err(Unreadable::Newer);
        }
        if version < VERSION || u64::from_le_bytes(reader.take()?) != checksum(bytes) {
            return Err(Unreadable::Damaged);
        }
        Ok(reader)
    }

    pub(crate) fn take<const N: usize>(&mut self) -> Result<[u8; N], Unreadable> {
        let (first, rest) = self.0.split_first_chunk().ok_or(Unreadable::Damaged)?;
        self.0 = rest;
        Ok(*first)
    }

    pub(crate) fn int(&mut self) -> Result<i64, Unreadable> {
        self.take().map(i64::from_le_bytes)
    }

    pub(crate) fn float(&mut self) -> Result<f64, Unreadable> {
        self.take().map(f64::from_le_bytes)
    }

    pub(crate) fn text(&mut self) -> Result<&'a str, Unreadable> {
        let length = usize::try_from(u64::from_le_bytes(self.take()?)).ok();
        let split = length.and_then(|length| self.0.split_at_checked(length));
        let (text, rest) = split.ok_or(Unreadable::Damaged)?;
        self.0 = rest;
        std::str::from_utf8(text).ok().ok_or(Unreadable::Damaged)
    }

    pub(crate) fn flag(&mut self) -> Result<bool, Unreadable> {
        match self.take()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(Unreadable::Damaged),
        }
    }

    pub(crate) fn maybe<T>(
        &mut self,
        read: impl Fn(&mut Self) -> Result<T, Unreadable>,
    ) -> Result<Option<T>, Unreadable> {
        if self.flag()? {
            read(self).map(Some)
        } else {
            Ok(None)
        }
    }

    /// The values of a list. Each takes some of the bytes, so it ends whatever they are.
    pub(crate) fn list<T>(
        &mut self,
        read: impl Fn(&mut Self) -> Result<T, Unreadable>,
    ) -> Result<Vec<T>, Unreadable> {
        let mut values = Vec::new();
        while let Some(value) = self.maybe(&read)? {
            values.push(value);
        }
        Ok(values)
    }

    /// Ends the reading, which is an error if there is more.
    pub(crate) fn finish(self) -> Result<(), Unreadable> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Unreadable::Damaged)
        }
    }
}

/// A sum of `bytes` without the place of the checksum.
fn checksum(bytes: &[u8]) -> u64 {
    let summed = bytes
        .iter()
        .take(VERSION_BYTES)
        .chain(bytes.iter().skip(HEAD_BYTES));
    sum(summed)
}

/// A sum of `bytes` (FNV-1a). A change to any one byte changes it.
pub(super) fn sum<'a>(bytes: impl Iterator<Item = &'a u8>) -> u64 {
    bytes.fold(0xCBF2_9CE4_8422_2325, |sum, &byte| {
        (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3)
    })
}

#[cfg(test)]
mod tests;
