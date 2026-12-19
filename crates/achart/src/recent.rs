//! The workspaces the app ran lately, newest first, kept in a file in the data folder so the
//! list outlives the app.
//!
//! The list is state, not a setting, so it stays out of `preferences.toml`. The file is UTF-8:
//! `version = 1` on the first line, then one absolute folder a line. A line that isn't an
//! absolute path is left out when the file is read, and a folder whose `workspace.json` has gone
//! stays listed as [missing](Entry::missing) until the user tries to open it and the app forgets
//! it.
//!
//! Two runs of the app can share the data folder, so each change holds a lock on
//! `recent-workspaces.lock` beside the file while it reads the file again, makes its change to
//! what it holds and writes it back, through a file of its own. Where the file system can't lock,
//! two changes at the same moment can lose one of them. A file of a later version, which a newer
//! app wrote, is read as an empty list and never written, as a newer workspace is left alone.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process;

use achart_desktop::WORKSPACE_FILE;

/// The file in the data folder that holds the list.
pub(crate) const RECENT_FILE: &str = "recent-workspaces";

/// How many workspaces the list keeps. Adding one more drops the oldest.
pub(crate) const MAX_RECENT: usize = 10;

/// The version of the file's format this app reads and writes.
const VERSION: u32 = 1;

/// The recent workspaces and the file they're kept in.
#[derive(Debug)]
pub(crate) struct Recent {
    /// The file the list is read from and written to.
    file: PathBuf,
    /// The workspaces' folders, newest first, each once, at most [`MAX_RECENT`].
    folders: Vec<PathBuf>,
    /// Whether the file is of a later version, so this app keeps its changes in memory.
    newer: bool,
}

/// A workspace of the list, as the user would see it.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "for Home and the palette, which the mocks of #20 design"
    )
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The workspace's folder.
    pub(crate) folder: PathBuf,
    /// Whether its `workspace.json` is gone, such as after the folder was moved or deleted.
    pub(crate) missing: bool,
}

/// What the file holds.
enum Read {
    /// The folders of a file this app reads, or of no file.
    Folders(Vec<PathBuf>),
    /// A file of a later version.
    Newer,
}

impl Recent {
    /// The list in `file`. A file that doesn't exist is an empty list, and so is one a newer app
    /// wrote, which [`is_newer`](Self::is_newer) then says.
    ///
    /// # Errors
    ///
    /// If the file exists but can't be read, isn't UTF-8 or doesn't start with a version line.
    /// The caller carries on with an empty list, which the next change replaces it with.
    pub(crate) fn open(file: PathBuf) -> io::Result<Self> {
        let (folders, newer) = match read(&file)? {
            Read::Folders(folders) => (folders, false),
            Read::Newer => (Vec::new(), true),
        };
        Ok(Self {
            file,
            folders,
            newer,
        })
    }

    /// An empty list, kept in `file` once something is added.
    pub(crate) fn empty(file: PathBuf) -> Self {
        Self {
            file,
            folders: Vec::new(),
            newer: false,
        }
    }

    /// The file the list is kept in.
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    /// Whether the file is of a later version, so changes stay in memory and the file as it is.
    pub(crate) fn is_newer(&self) -> bool {
        self.newer
    }

    /// The workspaces, newest first, each with whether its `workspace.json` is missing.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "for Home and the palette, which the mocks of #20 design"
        )
    )]
    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.folders
            .iter()
            .map(|folder| Entry {
                folder: folder.clone(),
                missing: !folder.join(WORKSPACE_FILE).is_file(),
            })
            .collect()
    }

    /// The workspaces whose `workspace.json` is there, newest first.
    pub(crate) fn existing(&self) -> impl Iterator<Item = &Path> {
        self.folders
            .iter()
            .map(PathBuf::as_path)
            .filter(|folder| folder.join(WORKSPACE_FILE).is_file())
    }

    /// Puts `folder` first, dropping an earlier entry of it and, past [`MAX_RECENT`], the
    /// oldest, in the list as the file holds it now. A relative folder, or one the file can't
    /// hold as a line, isn't added.
    ///
    /// # Errors
    ///
    /// If the file can't be read or written. The list in memory has the folder anyway.
    pub(crate) fn add(&mut self, folder: &Path) -> io::Result<()> {
        let Some(text) = folder.to_str() else {
            return Ok(());
        };
        if !folder.is_absolute() || text.contains(['\n', '\r']) {
            return Ok(());
        }
        self.change(|folders| {
            folders.retain(|old| !same_folder(old, folder));
            folders.insert(0, folder.to_path_buf());
            folders.truncate(MAX_RECENT);
        })
    }

    /// Drops `folder` from the list as the file holds it now, such as one whose workspace is
    /// gone.
    ///
    /// # Errors
    ///
    /// If the file can't be read or written. The list in memory is without the folder anyway.
    pub(crate) fn forget(&mut self, folder: &Path) -> io::Result<()> {
        self.change(|folders| folders.retain(|old| !same_folder(old, folder)))
    }

    /// Makes `edit` to the list another run may have changed since: with the lock held
    /// ([`lock_beside`]), reads the file again, edits what it holds and writes it back, unless
    /// that leaves it as it was. A file that isn't UTF-8 or has no version line is replaced. Makes
    /// the same edit to the list in memory first, so it holds if the file can't be read or a
    /// newer app wrote it meanwhile.
    fn change(&mut self, edit: impl Fn(&mut Vec<PathBuf>)) -> io::Result<()> {
        edit(&mut self.folders);
        if self.newer {
            return Ok(());
        }
        let _lock = lock_beside(&self.file);
        let mut folders = match read(&self.file) {
            Ok(Read::Folders(folders)) => folders,
            Ok(Read::Newer) => {
                self.newer = true;
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Vec::new(),
            Err(error) => return Err(error),
        };
        let before = folders.clone();
        edit(&mut folders);
        self.folders.clone_from(&folders);
        if folders == before {
            return Ok(());
        }
        write(&self.file, &folders)
    }
}

/// A lock on `<file>.lock`, which another run's change waits for. `None` if the lock file can't
/// be made or locked, as on some network shares: the change goes ahead without it.
fn lock_beside(file: &Path) -> Option<File> {
    let mut path = file.as_os_str().to_owned();
    path.push(".lock");
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).ok()?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(path))
        .ok()?;
    lock.lock().ok()?;
    Some(lock)
}

/// What `file` holds: none if it doesn't exist.
///
/// # Errors
///
/// If it exists but can't be read, isn't UTF-8, or doesn't start with a version line.
fn read(file: &Path) -> io::Result<Read> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Read::Folders(Vec::new()));
        }
        Err(error) => return Err(error),
    };
    let mut lines = text.lines();
    let version = lines
        .next()
        .and_then(|line| line.strip_prefix("version = "))
        .and_then(|number| number.parse::<u32>().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no `version = 1` first"))?;
    if version > VERSION {
        return Ok(Read::Newer);
    }
    let mut folders: Vec<PathBuf> = Vec::new();
    for line in lines {
        let folder = Path::new(line);
        let listed = folders.iter().any(|old| same_folder(old, folder));
        if folder.is_absolute() && !listed && folders.len() < MAX_RECENT {
            folders.push(folder.to_path_buf());
        }
    }
    Ok(Read::Folders(folders))
}

/// Writes `folders` beside `file`, in a file named after this process so two runs never write
/// the same one, then renames it over `file`, so a crash leaves the old list or the new one,
/// never half of one.
fn write(file: &Path, folders: &[PathBuf]) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = format!("version = {VERSION}\n");
    for folder in folders {
        // `add` and `read` let in only folders that are UTF-8 without line breaks.
        if let Some(line) = folder.to_str() {
            text.push_str(line);
            text.push('\n');
        }
    }
    let mut new = file.as_os_str().to_owned();
    new.push(format!(".{}.new", process::id()));
    let new = PathBuf::from(new);
    fs::write(&new, text)?;
    fs::rename(&new, file)
}

/// Whether `a` and `b` name the same folder: the same components, such as `/w/a` and `/w/a/`,
/// or, where both exist, the same folder once links are followed.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
