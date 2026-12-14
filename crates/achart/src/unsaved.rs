//! Where the plugins keep their stores before the workspace opens.
//!
//! The host exists before the app knows whether it may write in the workspace's folder
//! ([`workspace::open`](crate::workspace::open)), so a run whose folder holds a `workspace.json`
//! starts with its stores in `unsaved/<process id>` in the data folder
//! ([`workspace::stores_before_open`](crate::workspace::stores_before_open)). While the run lives
//! it holds a lock on `unsaved/<process id>.lock`, which tells other runs that the folder is in
//! use.
//!
//! A run that crashes leaves its folder and lock file behind. Each run that claims its folder
//! empties it, since one with its process id is from an earlier run that had the same id, then
//! deletes every other run's folder and lock file whose lock it can take. Where the file system
//! can't lock, as some network shares can't, the run carries on without deleting any other run's.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

/// The folder in the data folder that holds each run's unsaved stores.
const UNSAVED_FOLDER: &str = "unsaved";

/// This run's folder for unsaved stores, locked while the run lives.
#[derive(Debug)]
pub(crate) struct Unsaved {
    folder: PathBuf,
    lock_path: PathBuf,
    /// The lock on `lock_path`, held until [`release`](Self::release) or the process ends.
    /// `None` if the file system couldn't lock it.
    lock: Option<File>,
}

/// The folder of unsaved stores of the run with process id `id`, in the data folder `data`.
pub(crate) fn folder_of(data: &Path, id: u32) -> PathBuf {
    data.join(UNSAVED_FOLDER).join(id.to_string())
}

impl Unsaved {
    /// Claims [`folder_of`] the run with process id `id`: locks it, deletes what an earlier run
    /// left in it, and deletes every other run's folder and lock file whose lock it can take.
    /// Returns it with what went wrong, for the app to report and carry on after. If the lock
    /// can't be taken, the run uses the folder without it and deletes no other run's.
    pub(crate) fn claim(data: &Path, id: u32) -> (Self, Vec<String>) {
        let folder = folder_of(data, id);
        let root = data.join(UNSAVED_FOLDER);
        let name = id.to_string();
        let lock_path = lock_path_of(&root, &name);
        let mut problems = Vec::new();
        let lock = match fs::create_dir_all(&root).and_then(|()| lock_waiting(&lock_path)) {
            Ok(lock) => Some(lock),
            Err(error) => {
                problems.push(format!(
                    "couldn't lock {}: {error}; earlier runs' unsaved stores stay",
                    lock_path.display()
                ));
                None
            }
        };
        if let Err(error) = remove(fs::remove_dir_all(&folder)) {
            problems.push(format!("couldn't empty {}: {error}", folder.display()));
        }
        if lock.is_some() {
            problems.extend(sweep(&root, &name));
        }
        let unsaved = Self {
            folder,
            lock_path,
            lock,
        };
        (unsaved, problems)
    }

    /// The folder the host keeps the stores in.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Deletes the folder, a save having copied what it held into the workspace, and the lock
    /// file.
    ///
    /// # Errors
    ///
    /// If the folder or the lock file is there but can't be deleted.
    pub(crate) fn release(self) -> io::Result<()> {
        remove(fs::remove_dir_all(&self.folder))?;
        match self.lock {
            Some(lock) => delete_lock(lock, &self.lock_path),
            None => remove(fs::remove_file(&self.lock_path)),
        }
    }
}

/// Deletes each other run's folder and lock file under `root` whose lock nobody holds, the run
/// named `own` aside. Returns what it couldn't delete, with why.
fn sweep(root: &Path, own: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for name in run_names(root) {
        if name == own {
            continue;
        }
        let folder = root.join(&name);
        let lock_path = lock_path_of(root, &name);
        let deleted = lock_if_free(&lock_path).and_then(|lock| match lock {
            Some(lock) => {
                remove(fs::remove_dir_all(&folder))?;
                delete_lock(lock, &lock_path)
            }
            None => Ok(()),
        });
        if let Err(error) = deleted {
            problems.push(format!("couldn't delete {}: {error}", folder.display()));
        }
    }
    problems
}

/// The runs under `root` with a folder or a lock file: each folder and each lock file named by a
/// process id. Links are skipped, so a link can't make the sweep delete what it points at.
fn run_names(root: &Path) -> BTreeSet<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return BTreeSet::new();
    };
    let mut names = BTreeSet::new();
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let Ok(file_name) = entry.file_name().into_string() else {
            continue;
        };
        let name = if kind.is_dir() {
            Some(file_name.as_str())
        } else if kind.is_file() {
            file_name.strip_suffix(".lock")
        } else {
            None
        };
        if let Some(name) = name.filter(|name| name.parse::<u32>().is_ok()) {
            names.insert(name.to_owned());
        }
    }
    names
}

/// The lock file of the run named `name` under `root`.
fn lock_path_of(root: &Path, name: &str) -> PathBuf {
    root.join(format!("{name}.lock"))
}

/// Locks the lock file at `path`, making it if it's missing, and waits while another run holds
/// it: a sweep holds a lock only while it deletes.
///
/// A sweep may delete the file while this waits, and another run make a new one, so once it
/// holds the lock it checks the file is still the one at `path`, and tries again if not.
fn lock_waiting(path: &Path) -> io::Result<File> {
    loop {
        let lock = open_lock(path)?;
        lock.lock()?;
        if still_at(&lock, path)? {
            return Ok(lock);
        }
    }
}

/// Locks the lock file at `path`, making it if it's missing, if nobody holds it. `None` if
/// another run holds it, or replaced it before the lock.
fn lock_if_free(path: &Path) -> io::Result<Option<File>> {
    let lock = open_lock(path)?;
    match lock.try_lock() {
        Ok(()) => Ok(still_at(&lock, path)?.then_some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Opens the lock file at `path`, making it if it's missing.
fn open_lock(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    share_without_delete(&mut options);
    options.open(path)
}

/// `removed`, with a missing file or folder counting as removed.
fn remove(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Whether `lock` is the file at `path`, which a sweep may have deleted and another run made
/// again while `lock` waited.
#[cfg(unix)]
fn still_at(lock: &File, path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;

    let locked = lock.metadata()?;
    match fs::metadata(path) {
        Ok(there) => Ok(there.dev() == locked.dev() && there.ino() == locked.ino()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `lock` is the file at `path`. Always: Windows refuses to delete a lock file while any
/// run has it open ([`share_without_delete`]), so the file a run opened stays the one there.
#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as the Unix check"
)]
fn still_at(_lock: &File, _path: &Path) -> io::Result<bool> {
    Ok(true)
}

/// Deletes the lock file at `path`, which `lock` holds. It goes while still locked, so a run
/// waiting for it then finds it gone ([`still_at`]).
#[cfg(not(windows))]
fn delete_lock(lock: File, path: &Path) -> io::Result<()> {
    let removed = remove(fs::remove_file(path));
    drop(lock);
    removed
}

/// Deletes the lock file at `path`, which `lock` holds, after unlocking it: Windows can't
/// delete it while it's open. If another run opened it in between, it stays theirs.
#[cfg(windows)]
fn delete_lock(lock: File, path: &Path) -> io::Result<()> {
    /// What Windows reports for a file another process has open without letting it be deleted.
    const SHARING_VIOLATION: i32 = 32;
    drop(lock);
    match fs::remove_file(path) {
        Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => Ok(()),
        removed => remove(removed),
    }
}

/// Lets other runs open a lock file to read and write but not delete it while it's open, so the
/// file a run locked can't be swapped for another (std lets them delete it by default).
#[cfg(windows)]
fn share_without_delete(options: &mut OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt as _;

    /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, leaving out `FILE_SHARE_DELETE`.
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    options.share_mode(SHARE_READ_WRITE);
}

/// Other systems let a lock file be deleted while it's open, and [`still_at`] checks for that.
#[cfg(not(windows))]
fn share_without_delete(_options: &mut OpenOptions) {}

#[cfg(test)]
mod tests;
