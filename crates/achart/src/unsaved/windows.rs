//! Lock files on Windows, which refuses to delete a file while a process has it open without
//! letting it be deleted.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use super::remove;

/// Whether `lock` is the file at `path`. Always: no run can delete a lock file while another has
/// it open ([`share_without_delete`]), so the file a run opened stays the one there.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the same signature as the check on other systems"
)]
pub(super) fn still_at(_lock: &File, _path: &Path) -> io::Result<bool> {
    Ok(true)
}

/// Deletes the lock file at `path`, which `lock` holds, after unlocking it, since it can't be
/// deleted while it's open. If another run opened it in between, it stays theirs.
pub(super) fn delete_lock(lock: File, path: &Path) -> io::Result<()> {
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
pub(super) fn share_without_delete(options: &mut OpenOptions) {
    use std::os::windows::fs::OpenOptionsExt as _;

    /// `FILE_SHARE_READ | FILE_SHARE_WRITE`, leaving out `FILE_SHARE_DELETE`.
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    options.share_mode(SHARE_READ_WRITE);
}
