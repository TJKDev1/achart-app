use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use achart_desktop::WORKSPACE_FILE;

use super::{Entry, MAX_RECENT, RECENT_FILE, Recent, same_folder};
use crate::test_support::empty_folder;

/// A folder under `root` holding a `workspace.json`.
fn workspace(root: &Path, name: &str) -> PathBuf {
    let folder = root.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(WORKSPACE_FILE), "{}").unwrap();
    folder
}

/// The folders of `recent`, newest first.
fn folders(recent: &Recent) -> Vec<PathBuf> {
    recent
        .entries()
        .into_iter()
        .map(|entry| entry.folder)
        .collect()
}

#[test]
fn a_missing_file_is_an_empty_list() {
    let root = empty_folder("recent-none");
    let recent = Recent::open(root.join(RECENT_FILE)).unwrap();
    assert!(recent.entries().is_empty());
    assert!(!root.join(RECENT_FILE).exists(), "nothing written yet");
}

#[test]
fn adding_puts_a_folder_first_once_and_survives_a_restart() {
    let root = empty_folder("recent-add");
    let file = root.join(RECENT_FILE);
    let (a, b) = (workspace(&root, "a"), workspace(&root, "b"));
    let mut recent = Recent::open(file.clone()).unwrap();
    recent.add(&a).unwrap();
    recent.add(&b).unwrap();
    // The same folder written another way counts as the same.
    recent.add(&root.join("a/")).unwrap();
    assert_eq!(folders(&recent), [root.join("a/"), b.clone()]);
    let reopened = Recent::open(file).unwrap();
    assert_eq!(folders(&reopened), folders(&recent));
}

#[test]
fn the_list_keeps_the_newest_ten() {
    let root = empty_folder("recent-bound");
    let mut recent = Recent::empty(root.join(RECENT_FILE));
    for number in 0..=MAX_RECENT {
        recent.add(&root.join(number.to_string())).unwrap();
    }
    let entries = recent.entries();
    assert_eq!(entries.len(), MAX_RECENT);
    assert_eq!(entries[0].folder, root.join(MAX_RECENT.to_string()));
    assert!(
        entries.iter().all(|entry| entry.folder != root.join("0")),
        "the oldest went"
    );
}

#[test]
fn a_gone_workspace_shows_as_missing_until_forgotten() {
    let root = empty_folder("recent-missing");
    let (a, b) = (workspace(&root, "a"), workspace(&root, "b"));
    let mut recent = Recent::empty(root.join(RECENT_FILE));
    recent.add(&a).unwrap();
    recent.add(&b).unwrap();
    fs::remove_dir_all(&b).unwrap();
    assert_eq!(
        recent.entries(),
        [
            Entry {
                folder: b.clone(),
                missing: true
            },
            Entry {
                folder: a.clone(),
                missing: false
            },
        ]
    );
    assert_eq!(
        recent.existing().collect::<Vec<_>>(),
        [a.as_path()],
        "a missing workspace is skipped"
    );
    recent.forget(&b).unwrap();
    let reopened = Recent::open(root.join(RECENT_FILE)).unwrap();
    assert_eq!(reopened.entries().len(), 1);
}

#[test]
fn the_existing_workspaces_are_those_still_there_newest_first() {
    let root = empty_folder("recent-existing");
    let (a, b) = (workspace(&root, "a"), workspace(&root, "b"));
    let mut recent = Recent::empty(root.join(RECENT_FILE));
    recent.add(&a).unwrap();
    recent.add(&root.join("gone")).unwrap();
    recent.add(&b).unwrap();
    let existing: Vec<&Path> = recent.existing().collect();
    assert_eq!(existing, [b.as_path(), a.as_path()]);
    recent.forget(&a).unwrap();
    recent.forget(&b).unwrap();
    assert_eq!(recent.existing().count(), 0);
}

#[test]
fn reading_leaves_out_relative_repeated_and_extra_lines() {
    let root = empty_folder("recent-read");
    let file = root.join(RECENT_FILE);
    let mut text = String::from("version = 1\nrelative/path\n\n");
    for number in 0..MAX_RECENT + 3 {
        let line = root.join(number.to_string());
        text.push_str(line.to_str().unwrap());
        text.push('\n');
        if number == 0 {
            text.push_str(line.to_str().unwrap());
            text.push_str("\r\n");
        }
    }
    fs::write(&file, text).unwrap();
    let entries = Recent::open(file).unwrap().entries();
    assert_eq!(entries.len(), MAX_RECENT);
    assert_eq!(entries[0].folder, root.join("0"));
    assert_eq!(entries[1].folder, root.join("1"), "the repeat was left out");
}

#[test]
fn a_relative_folder_isnt_added() {
    let root = empty_folder("recent-relative");
    let mut recent = Recent::empty(root.join(RECENT_FILE));
    recent.add(Path::new("workspaces/a")).unwrap();
    assert!(recent.entries().is_empty());
}

#[test]
fn a_file_that_cant_be_read_is_an_error() {
    let root = empty_folder("recent-unreadable");
    // A folder where the file should be can't be read as text.
    fs::create_dir_all(root.join(RECENT_FILE)).unwrap();
    assert!(Recent::open(root.join(RECENT_FILE)).is_err());
}

#[cfg(unix)]
#[test]
fn a_file_that_turns_unreadable_is_left_and_the_change_kept_in_memory() {
    use std::os::unix::fs::PermissionsExt;

    let root = empty_folder("recent-turns-unreadable");
    let file = root.join(RECENT_FILE);
    let mut recent = Recent::open(file.clone()).unwrap();
    assert!(!recent.is_newer(), "no file is no newer file");
    recent.add(&root.join("a")).unwrap();
    let kept = fs::read_to_string(&file).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    let added = recent.add(&root.join("b"));
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(added.is_err(), "a file it can't read isn't written over");
    assert_eq!(fs::read_to_string(&file).unwrap(), kept);
    assert_eq!(folders(&recent), [root.join("b"), root.join("a")]);
}

#[test]
fn folders_match_by_components_or_once_resolved() {
    let root = empty_folder("recent-same");
    let a = workspace(&root, "a");
    workspace(&root, "b");
    assert!(same_folder(&a, &root.join("a/")));
    assert!(same_folder(&a, &root.join("b/../a")), "both exist");
    assert!(!same_folder(&a, &root.join("b")));
    assert!(
        !same_folder(&root.join("x"), &root.join("y")),
        "neither exists"
    );
}

#[test]
fn sequential_changes_read_the_file_again() {
    let root = empty_folder("recent-two-runs");
    let file = root.join(RECENT_FILE);
    let (a, b, c) = (root.join("a"), root.join("b"), root.join("c"));
    let mut first = Recent::open(file.clone()).unwrap();
    let mut second = Recent::open(file.clone()).unwrap();
    first.add(&a).unwrap();
    second.add(&b).unwrap();
    first.add(&c).unwrap();
    assert_eq!(folders(&first), [c.clone(), b.clone(), a.clone()]);
    second.forget(&a).unwrap();
    assert_eq!(folders(&second), [c.clone(), b.clone()]);
    let reopened = Recent::open(file).unwrap();
    assert_eq!(folders(&reopened), [c, b]);
    let mut leftovers: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    leftovers.sort();
    assert_eq!(
        leftovers,
        [RECENT_FILE, "recent-workspaces.lock"],
        "no file written beside it is left, and the lock file stays"
    );
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "a change that waits can only be seen not to happen, so the test gives it a second"
)]
fn a_change_waits_for_another_runs_change_to_end() {
    let root = empty_folder("recent-waits");
    let file = root.join(RECENT_FILE);
    let mut recent = Recent::open(file.clone()).unwrap();
    recent.add(&root.join("a")).unwrap();
    // Another run in the middle of its change holds the lock.
    let held = File::open(root.join("recent-workspaces.lock")).unwrap();
    held.lock().unwrap();
    let b = root.join("b");
    let waiting = thread::spawn(move || recent.add(&b));
    thread::sleep(Duration::from_secs(1));
    assert_eq!(
        folders(&Recent::open(file.clone()).unwrap()),
        [root.join("a")],
        "nothing written while the other run changes the list"
    );
    held.unlock().unwrap();
    waiting.join().unwrap().unwrap();
    assert_eq!(
        folders(&Recent::open(file).unwrap()),
        [root.join("b"), root.join("a")]
    );
}

#[test]
fn the_file_starts_with_its_version() {
    let root = empty_folder("recent-version");
    let file = root.join(RECENT_FILE);
    let mut recent = Recent::empty(file.clone());
    recent.add(&root.join("a")).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text, format!("version = 1\n{}\n", root.join("a").display()));
}

#[test]
fn a_file_from_a_newer_app_is_left_as_it_is() {
    let root = empty_folder("recent-newer");
    let file = root.join(RECENT_FILE);
    let newer = "version = 2\nsomething a newer app keeps\n";
    fs::write(&file, newer).unwrap();
    let mut recent = Recent::open(file.clone()).unwrap();
    assert!(recent.is_newer());
    assert!(recent.entries().is_empty());
    recent.add(&root.join("a")).unwrap();
    recent.forget(&root.join("b")).unwrap();
    assert_eq!(folders(&recent), [root.join("a")], "kept in memory");
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);

    // Another run turns the file newer while this one runs.
    let mut older = Recent::empty(root.join("other"));
    older.add(&root.join("a")).unwrap();
    fs::write(root.join("other"), newer).unwrap();
    older.add(&root.join("b")).unwrap();
    assert!(older.is_newer());
    assert_eq!(fs::read_to_string(root.join("other")).unwrap(), newer);
}

#[test]
fn a_file_without_a_version_is_an_error_and_replaced_at_the_next_change() {
    let root = empty_folder("recent-no-version");
    let file = root.join(RECENT_FILE);
    fs::write(&file, "/a\n").unwrap();
    assert!(Recent::open(file.clone()).is_err());
    let mut recent = Recent::empty(file.clone());
    recent.forget(&root.join("a")).unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "/a\n",
        "nothing changed"
    );
    recent.add(&root.join("b")).unwrap();
    assert_eq!(folders(&Recent::open(file).unwrap()), [root.join("b")]);
}
