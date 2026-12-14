use std::fs::{self, OpenOptions};
use std::path::Path;

use super::{Unsaved, folder_of};
use crate::test_support::empty_folder;

/// Makes `folder` with a plugin's store in it, as a run that crashed leaves it.
fn left_by_a_crash(folder: &Path) {
    fs::create_dir_all(folder.join("test.feed")).unwrap();
    fs::write(folder.join("test.feed").join("store"), b"stale").unwrap();
}

#[test]
fn a_run_starts_with_its_folder_empty_and_deletes_it_when_it_quits() {
    let data = empty_folder("unsaved-own");
    left_by_a_crash(&data.join("unsaved").join("7"));
    let (unsaved, problems) = Unsaved::claim(&data, 7);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(unsaved.folder(), folder_of(&data, 7));
    assert!(
        !unsaved.folder().exists(),
        "an earlier run's stores are gone"
    );

    left_by_a_crash(unsaved.folder());
    unsaved.release().unwrap();
    let remaining: Vec<_> = fs::read_dir(data.join("unsaved")).unwrap().collect();
    assert!(remaining.is_empty(), "its folder and lock file went");
}

#[test]
fn a_run_deletes_what_runs_that_are_gone_left_and_keeps_what_live_runs_hold() {
    let data = empty_folder("unsaved-sweep");
    let root = data.join("unsaved");
    // A crashed run: its lock file is there, but nobody holds it.
    left_by_a_crash(&root.join("11"));
    fs::write(root.join("11.lock"), b"").unwrap();
    // A run whose lock file went.
    left_by_a_crash(&root.join("12"));
    // A crashed run's lock file alone.
    fs::write(root.join("15.lock"), b"").unwrap();
    // A live run in another process, holding its lock.
    left_by_a_crash(&root.join("13"));
    let live = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("13.lock"))
        .unwrap();
    live.lock().unwrap();
    // Not a run's.
    left_by_a_crash(&root.join("notes"));
    fs::write(root.join("notes.lock"), b"").unwrap();

    let (_unsaved, problems) = Unsaved::claim(&data, 14);
    assert!(problems.is_empty(), "{problems:?}");
    for gone in ["11", "11.lock", "12", "12.lock", "15.lock"] {
        assert!(!root.join(gone).exists(), "{gone}");
    }
    for kept in ["13/test.feed", "13.lock", "notes", "notes.lock", "14.lock"] {
        assert!(root.join(kept).exists(), "{kept}");
    }
}

#[test]
fn a_missing_data_folder_is_made() {
    let data = empty_folder("unsaved-new").join("data");
    let (unsaved, problems) = Unsaved::claim(&data, 3);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(
        data.join("unsaved").join("3.lock").is_file(),
        "its lock file"
    );
    unsaved.release().unwrap();
}

#[test]
fn a_run_that_cant_lock_carries_on_without_deleting_other_runs() {
    let data = empty_folder("unsaved-no-lock");
    let root = data.join("unsaved");
    left_by_a_crash(&root.join("11"));
    // A folder where the lock file goes, so it can't be opened.
    fs::create_dir_all(root.join("9.lock")).unwrap();
    let (unsaved, problems) = Unsaved::claim(&data, 9);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("couldn't lock "), "{problems:?}");
    assert!(root.join("11").exists(), "no sweep without a lock");
    assert_eq!(
        unsaved.folder(),
        folder_of(&data, 9),
        "it still has a folder"
    );
}

#[cfg(unix)]
#[test]
fn a_lock_counts_only_while_its_file_is_the_one_at_its_path() {
    let folder = empty_folder("unsaved-still-at");
    let path = folder.join("1.lock");
    let lock = super::open_lock(&path).unwrap();
    assert!(super::still_at(&lock, &path).unwrap(), "the file there");
    fs::remove_file(&path).unwrap();
    assert!(!super::still_at(&lock, &path).unwrap(), "deleted");
    fs::write(&path, b"").unwrap();
    assert!(!super::still_at(&lock, &path).unwrap(), "made again");
    let again = super::lock_waiting(&path).unwrap();
    assert!(super::still_at(&again, &path).unwrap(), "the new one");
}
