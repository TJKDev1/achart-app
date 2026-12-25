//! Tests of the bytes.

use super::{Reader, Writer};
use crate::Unreadable;

/// A value of each kind, as bytes.
fn written() -> Vec<u8> {
    let mut to = Writer::new();
    to.int(-7);
    to.float(1.5);
    to.maybe(None, Writer::int);
    to.list([1, 2], Writer::int);
    to.finish()
}

#[test]
fn what_was_written_is_read_back() {
    let bytes = written();
    let mut from = Reader::new(&bytes).unwrap();
    assert_eq!(from.int(), Ok(-7));
    assert_eq!(from.float(), Ok(1.5));
    assert_eq!(from.maybe(Reader::int), Ok(None));
    assert_eq!(from.list(Reader::int), Ok(vec![1, 2]));
    assert_eq!(from.finish(), Ok(()));
}

#[test]
fn a_change_to_any_byte_is_noticed() {
    let bytes = written();
    for at in 0..bytes.len() {
        for bit in 0..8 {
            let mut changed = bytes.clone();
            changed[at] ^= 1 << bit;
            assert!(Reader::new(&changed).is_err(), "bit {bit} of byte {at}");
        }
        assert!(Reader::new(&bytes[..at]).is_err(), "cut at {at}");
    }
}

#[test]
fn a_newer_version_is_told_from_a_damaged_one() {
    let mut bytes = written();
    bytes[0] = 3;
    let newer = [&bytes[..], &bytes[..4]];
    assert!(
        newer
            .iter()
            .all(|bytes| Reader::new(bytes).err() == Some(Unreadable::Newer))
    );
    bytes[0] = 1;
    let damaged = [&bytes[..], &[]];
    assert!(
        damaged
            .iter()
            .all(|bytes| Reader::new(bytes).err() == Some(Unreadable::Damaged))
    );
}

#[test]
fn what_does_not_fit_what_is_read_is_damaged() {
    let mut to = Writer::new();
    to.put([2]);
    let bytes = to.finish();
    let read = || Reader::new(&bytes).unwrap();
    assert_eq!(read().flag(), Err(Unreadable::Damaged));
    assert_eq!(read().int(), Err(Unreadable::Damaged));
    assert_eq!(read().finish(), Err(Unreadable::Damaged));
}

/// Its checksum is right, so only the version tells.
#[test]
fn an_older_version_is_not_read() {
    let mut to = Writer::new();
    to.0[0] = 1;
    assert_eq!(Reader::new(&to.finish()).err(), Some(Unreadable::Damaged));
}
