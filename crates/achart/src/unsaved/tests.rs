use std::fs::{self, OpenOptions};
use std::path::Path;

use super::Unsaved;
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
    let (unsaved, left) = Unsaved::claim(&data, 7).unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(unsaved.folder(), data.join("unsaved").join("7"));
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
fn a_run_deletes_the_folders_of_runs_that_are_gone_and_keeps_those_of_live_runs() {
    let data = empty_folder("unsaved-sweep");
    let root = data.join("unsaved");
    // A crashed run: its lock file is there, but nobody holds it.
    left_by_a_crash(&root.join("11"));
    fs::write(root.join("11.lock"), b"").unwrap();
    // A run that quit before it locked anything, or whose lock file went.
    left_by_a_crash(&root.join("12"));
    // A live run in another process, holding its lock.
    left_by_a_crash(&root.join("13"));
    let live = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("13.lock"))
        .unwrap();
    live.lock().unwrap();
    // Not a run's folder.
    left_by_a_crash(&root.join("notes"));

    let (_unsaved, left) = Unsaved::claim(&data, 14).unwrap();
    assert!(left.is_empty(), "{left:?}");
    assert!(!root.join("11").exists(), "a crashed run's folder");
    assert!(!root.join("12").exists(), "a folder with no lock file");
    assert!(root.join("13").join("test.feed").exists(), "a live run's");
    assert!(root.join("notes").exists(), "a folder no run owns");
    assert!(
        root.join("11.lock").exists(),
        "a crashed run's lock file stays"
    );
    assert!(
        !root.join("12.lock").exists(),
        "no lock file is made for a sweep"
    );
}

#[test]
fn a_missing_data_folder_is_made() {
    let data = empty_folder("unsaved-new").join("data");
    let (unsaved, _) = Unsaved::claim(&data, 3).unwrap();
    assert!(
        data.join("unsaved").join("3.lock").is_file(),
        "its lock file"
    );
    unsaved.release().unwrap();
}
