//! Where the plugins keep their stores before the workspace opens or first saves.
//!
//! The host exists before the app knows whether it may write in the workspace's folder
//! ([`workspace::open`](crate::workspace::open)), so a run whose folder holds a `workspace.json`
//! starts with its stores in `unsaved/<process id>` in the data folder. While the run lives it
//! holds a lock on `unsaved/<process id>.lock`, which tells later runs that the folder is in use.
//!
//! A run that crashes leaves its folder behind. Each run deletes its own folder at the start,
//! since one with its process id is from an earlier run that had the same id, and every other
//! run's folder whose lock nobody holds. A crashed run's lock file stays, empty, until a run with
//! its process id quits: deleting another run's lock file could let two runs each lock a file of
//! that name.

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
    /// Held locked until [`release`](Self::release) or the process ends.
    lock: File,
}

impl Unsaved {
    /// Locks the folder of the run with `id` in the data folder `data` and deletes what an earlier
    /// run left in it, then deletes every other run's folder whose lock nobody holds. Returns each
    /// of those it couldn't delete, with why, for the app to report.
    ///
    /// # Errors
    ///
    /// If the lock file can't be made or locked, or this run's folder can't be emptied.
    pub(crate) fn claim(data: &Path, id: u32) -> io::Result<(Self, Vec<(PathBuf, io::Error)>)> {
        let root = data.join(UNSAVED_FOLDER);
        fs::create_dir_all(&root)?;
        let name = id.to_string();
        let lock_path = lock_path_of(&root, &name);
        let lock = open_lock(&lock_path)?;
        lock.lock()?;
        let folder = root.join(name);
        remove(fs::remove_dir_all(&folder))?;
        let unsaved = Self {
            folder,
            lock_path,
            lock,
        };
        let left = sweep(&root);
        Ok((unsaved, left))
    }

    /// The folder the host keeps the stores in.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Deletes the folder, a save having copied what it held into the workspace, then unlocks
    /// it and deletes the lock file.
    ///
    /// # Errors
    ///
    /// If the folder or the lock file is there but can't be deleted.
    pub(crate) fn release(self) -> io::Result<()> {
        remove(fs::remove_dir_all(&self.folder))?;
        drop(self.lock);
        remove(fs::remove_file(&self.lock_path))
    }
}

/// Deletes each run's folder under `root` whose lock nobody holds. Returns the folders it
/// couldn't delete, with why.
fn sweep(root: &Path) -> Vec<(PathBuf, io::Error)> {
    let mut left = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return left;
    };
    for entry in entries.flatten() {
        let folder = entry.path();
        let Some(name) = run_name(&entry) else {
            continue;
        };
        if let Err(error) = delete_if_unlocked(&folder, &lock_path_of(root, &name)) {
            left.push((folder, error));
        }
    }
    left
}

/// The name of a run's folder, if `entry` is one: a folder named by a process id. Links are
/// skipped, so a link can't make the sweep delete what it points at.
fn run_name(entry: &fs::DirEntry) -> Option<String> {
    let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
    let name = entry.file_name().into_string().ok()?;
    (is_folder && name.parse::<u32>().is_ok()).then_some(name)
}

/// Deletes `folder` if nobody holds the lock at `lock_path`. A run makes and locks its lock file
/// before it keeps anything in its folder, and deletes its folder before its lock file, so a
/// folder whose lock file is missing has no run.
fn delete_if_unlocked(folder: &Path, lock_path: &Path) -> io::Result<()> {
    let lock = match File::options().write(true).open(lock_path) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return remove(fs::remove_dir_all(folder));
        }
        Err(error) => return Err(error),
    };
    match lock.try_lock() {
        Ok(()) => remove(fs::remove_dir_all(folder)),
        Err(TryLockError::WouldBlock) => Ok(()),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// The lock file of the run named `name` under `root`.
fn lock_path_of(root: &Path, name: &str) -> PathBuf {
    root.join(format!("{name}.lock"))
}

/// Opens the lock file at `path`, making it if it's missing.
fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// `removed`, with a missing file or folder counting as removed.
fn remove(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

#[cfg(test)]
mod tests;
