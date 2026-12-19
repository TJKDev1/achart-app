use std::fs;

use super::{InUse, Unclaimed, claim, fnv1a, is_free, lock_path};
use crate::test_support::empty_folder;

#[test]
fn a_workspace_another_run_holds_is_taken_until_it_lets_go() {
    let data = empty_folder("in-use");
    let (a, b) = (data.join("a"), data.join("b"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let held = InUse::take(&data, &a).unwrap();
    let Err(Unclaimed::Taken(message)) = InUse::take(&data, &a) else {
        panic!("a second claim on a was taken");
    };
    assert!(message.contains("another AChart"), "{message}");
    // Another spelling of the same folder shares the lock.
    assert!(matches!(
        InUse::take(&data, &b.join("../a")),
        Err(Unclaimed::Taken(_))
    ));
    let other = InUse::take(&data, &b).unwrap();
    drop(held);
    InUse::take(&data, &a).unwrap();
    drop(other);
}

#[test]
fn a_lock_that_cant_be_made_says_so() {
    let data = empty_folder("in-use-unlockable");
    let folder = data.join("a");
    fs::create_dir_all(&folder).unwrap();
    // A file where the locks' folder should be.
    fs::write(data.join("locks"), b"").unwrap();
    let Err(Unclaimed::Unlockable(message)) = InUse::take(&data, &folder) else {
        panic!("the lock couldn't be made");
    };
    assert!(message.contains("couldn't lock"), "{message}");
}

#[test]
fn the_lock_file_is_named_by_a_hash_every_version_agrees_on() {
    // FNV-1a's published test values.
    assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    let data = empty_folder("in-use-name");
    let missing = data.join("missing");
    let name = lock_path(&data, &missing);
    let key = fnv1a(missing.as_os_str().as_encoded_bytes());
    assert_eq!(name, data.join("locks").join(format!("{key:016x}.lock")));
}

#[test]
fn a_claim_refuses_a_held_workspace_and_carries_on_without_a_lock() {
    let data = empty_folder("in-use-claim");
    let folder = data.join("a");
    fs::create_dir_all(&folder).unwrap();
    let held = claim(&data, &folder).unwrap();
    assert!(held.is_some(), "locked");
    let refused = claim(&data, &folder).unwrap_err();
    assert!(refused.contains("another AChart"), "{refused}");
    drop(held);
    let elsewhere = empty_folder("in-use-claim-unlockable");
    fs::write(elsewhere.join("locks"), b"").unwrap();
    assert!(claim(&elsewhere, &folder).unwrap().is_none(), "carries on");
}

#[test]
fn a_workspace_is_free_unless_another_run_holds_it() {
    let data = empty_folder("in-use-free");
    let folder = data.join("a");
    fs::create_dir_all(&folder).unwrap();
    assert!(is_free(&data, &folder));
    assert!(is_free(&data, &folder), "asking let go of the lock again");
    let held = InUse::take(&data, &folder).unwrap();
    assert!(!is_free(&data, &folder));
    drop(held);
    let elsewhere = empty_folder("in-use-free-unlockable");
    fs::write(elsewhere.join("locks"), b"").unwrap();
    assert!(is_free(&elsewhere, &folder), "a lock that can't be made");
}
