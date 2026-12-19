//! Which workspaces another run of the app has open, so two runs never save over each other.
//!
//! A run holds a lock on `locks/<hash>.lock` in the data folder while it runs a workspace.
//! `<hash>` is a hash of the workspace folder's canonical path, so two spellings of one folder
//! share a lock. The lock lives in the data folder rather than the workspace's, so a workspace a newer
//! app wrote gets no file it doesn't know (ARCHITECTURE.md §7). It locks the file as
//! [`unsaved`](crate::unsaved) locks its own, and the system lets go of it when the run ends, even
//! in a crash.
//!
//! Lock files stay when a run lets go of them: one per workspace folder ever opened, empty.
//! They're never deleted: deleting one safely while another run waits on it would need the checks
//! `unsaved` makes.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use crate::report;
use crate::unsaved::lock_if_free;

/// The folder in the data folder that holds the workspaces' lock files.
const LOCKS_FOLDER: &str = "locks";

/// This run's lock on a workspace. Another run can't take it until this is dropped.
#[derive(Debug)]
pub(crate) struct InUse {
    /// Held, not read: dropping it lets go of the lock.
    _lock: File,
}

impl InUse {
    /// Takes the lock on the workspace in `folder`, which has to exist, with the lock files in
    /// the data folder `data`.
    ///
    /// # Errors
    ///
    /// [`Unclaimed::Taken`] if another run holds it, and [`Unclaimed::Unlockable`] if the lock file
    /// can't be made or locked, as on some network shares. The app carries on without a lock
    /// then, as `unsaved` does.
    pub(crate) fn take(data: &Path, folder: &Path) -> Result<Self, Unclaimed> {
        let path = lock_path(data, folder);
        let locked = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| lock_if_free(&path));
        match locked {
            Ok(Some(lock)) => Ok(Self { _lock: lock }),
            Ok(None) => Err(Unclaimed::Taken(format!(
                "the workspace in {} is open in another AChart",
                folder.display()
            ))),
            Err(error) => Err(Unclaimed::Unlockable(format!(
                "couldn't lock {}: {error}; carrying on without telling other runs it's open",
                path.display()
            ))),
        }
    }
}

/// The lock on the workspace in `folder`, which has to exist, as [`InUse::take`] takes it.
/// `None` if it can't be locked, which is reported, and the app carries on without it.
///
/// # Errors
///
/// If another run holds it, with why in words for the user.
pub(crate) fn claim(data: &Path, folder: &Path) -> Result<Option<InUse>, String> {
    match InUse::take(data, folder) {
        Ok(lock) => Ok(Some(lock)),
        Err(Unclaimed::Taken(message)) => Err(message),
        Err(Unclaimed::Unlockable(message)) => {
            report(&message);
            Ok(None)
        }
    }
}

/// Whether no other run has the workspace in `folder` open. One whose lock file can't be made or
/// locked counts as free, as [`claim`] lets the app carry on with it.
pub(crate) fn is_free(data: &Path, folder: &Path) -> bool {
    !matches!(InUse::take(data, folder), Err(Unclaimed::Taken(_)))
}

/// Whether another run has a workspace open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// No other run has it open, so this run opens and saves it.
    Free,
    /// Another run has it open, so this run doesn't open it and saves nothing.
    Held,
}

/// Why [`InUse::take`] didn't take the lock, in words for the user.
#[derive(Debug)]
pub(crate) enum Unclaimed {
    /// Another run has the workspace open.
    Taken(String),
    /// The lock file couldn't be made or locked.
    Unlockable(String),
}

/// The lock file of the workspace in `folder`, in the data folder `data`.
fn lock_path(data: &Path, folder: &Path) -> PathBuf {
    let canonical = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let key = fnv1a(canonical.as_os_str().as_encoded_bytes());
    data.join(LOCKS_FOLDER).join(format!("{key:016x}.lock"))
}

/// The 64-bit FNV-1a hash of `bytes`. It is written out here, rather than taken from the
/// standard library, whose hashers may change between Rust versions, so every version of the
/// app finds a workspace's lock under the same name.
fn fnv1a(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    bytes.iter().fold(OFFSET, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

#[cfg(test)]
mod tests;
