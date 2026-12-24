//! Named workspaces and moving between them: duplicating the workspace, starting a new one and
//! switching to another.
//!
//! A workspace is always saved: the app autosaves it and saves it on close, and each of these
//! saves the workspace it leaves first, so nothing asks about unsaved changes. Named workspaces
//! live in `workspaces/<name>` in the data folder, where most users only ever have `default`.
//! How the user names, lists and picks them waits on the mocks of #20, so these are commands
//! and data, with no UI of their own yet.
//!
//! The app holds a lock on the workspace it runs ([`InUse`]), and refuses to switch to one
//! another run holds, so two runs never save over each other.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use achart_desktop::{Host, THEME_FILE, WORKSPACE_FILE};

use crate::app::{AChart, Desk, Saver, WatchlistState};
use crate::in_use::{self, InUse};
use crate::recent::same_folder;
use crate::report;
use crate::toast::Toasts;
use crate::workspace::{self, Unswitched};

/// The folder in the data folder that holds the named workspaces.
pub(crate) const FOLDER: &str = "workspaces";

/// The name the first workspace gets, and every workspace until the user makes another.
pub(crate) const DEFAULT: &str = "default";

/// The longest name a workspace can have, in bytes of UTF-8: 40 characters of a script that
/// takes three bytes each, such as Devanagari or Tamil, and 120 of ASCII. It leaves room for the
/// `.damaged.<number>` a damaged workspace's folder gets inside every system's limit of 255
/// bytes, or UTF-16 units, for a file name.
pub(crate) const MAX_NAME_BYTES: usize = 120;

/// How many names [`free_name`] tries. Nobody makes a thousand copies by hand, and a bound makes
/// sure the search ends.
const FREE_NAME_TRIES: u32 = 1000;

/// The characters Windows refuses in a file name, besides the controls.
const RESERVED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Why a name can't name a new workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NameError {
    /// The name is empty.
    Empty,
    /// The name is longer than [`MAX_NAME_BYTES`].
    TooLong,
    /// The name holds a character no folder name can, or one that changes the direction of text.
    Refused(char),
    /// The name starts or ends with a space or a dot.
    Edge,
    /// The name is one of Windows' device names.
    Device(String),
    /// The name looks like the folder a damaged workspace is moved to.
    SetAside(String),
    /// A workspace of this name, in any case, is there already.
    Taken(String),
    /// The name holds a mark or letter that text can spell another way that looks the same
    /// ([`spelled_two_ways`]).
    Decomposed,
    /// The workspace's folder can't be made, for the reason given.
    Unmade(String),
}

impl NameError {
    /// A few words for the UI.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "for the palette's name field, which the mocks of #20 design"
        )
    )]
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Empty => "Name needed".into(),
            Self::TooLong => "Name too long".into(),
            Self::Refused(c) => format!("Can't use {c}"),
            Self::Edge => "No edge spaces or dots".into(),
            Self::Device(_) => "Reserved by Windows".into(),
            Self::SetAside(_) => "Reserved name".into(),
            Self::Taken(_) => "Name taken".into(),
            Self::Decomposed => "Use composed accents".into(),
            Self::Unmade(_) => "Can't make folder".into(),
        }
    }
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a workspace needs a name"),
            Self::TooLong => write!(
                f,
                "a workspace's name is at most {MAX_NAME_BYTES} bytes long"
            ),
            Self::Refused(c) => write!(f, "a workspace's name can't hold {c:?}"),
            Self::Edge => {
                f.write_str("a workspace's name can't start or end with a space or a dot")
            }
            Self::Device(name) => write!(f, "{name} names a device on Windows"),
            Self::SetAside(name) => write!(f, "{name} looks like a damaged workspace's folder"),
            Self::Taken(name) => write!(f, "there is a workspace named {name} already"),
            Self::Decomposed => f.write_str(
                "type a workspace's name with composed accented letters, as a keyboard types them",
            ),
            Self::Unmade(reason) => f.write_str(reason),
        }
    }
}

/// Checks that `name` can name a new workspace: a [folder name](check_folder_name) with no
/// character [`spelled_two_ways`], and no Devanagari nukta right after a letter it fuses with
/// ([`fuses_nukta`]).
///
/// # Errors
///
/// What is wrong with the name.
pub(crate) fn check_name(name: &str) -> Result<(), NameError> {
    check_folder_name(name)?;
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        let nukta_next = chars.peek() == Some(&NUKTA);
        if spelled_two_ways(c) || (nukta_next && fuses_nukta(c)) {
            return Err(NameError::Decomposed);
        }
    }
    Ok(())
}

/// The Devanagari nukta, the dot under a letter.
const NUKTA: char = '\u{093c}';

/// Whether the composed form fuses `c` and a [`NUKTA`] after it into one letter: न, र and ळ,
/// which become U+0929, U+0931 and U+0934. After any other letter the nukta stays a mark of its
/// own in both forms, since the letters it would make there, U+0958 to U+095F, are composition
/// exclusions.
fn fuses_nukta(c: char) -> bool {
    matches!(c, '\u{0928}' | '\u{0930}' | '\u{0933}')
}

/// Checks that `name` can name a workspace's folder on every system, and look like no other.
///
/// A name may hold any character but a control, one of [`RESERVED`] or one that sets or
/// isolates the direction of text, which could make one name look like another. It may not
/// start or end with a space or a dot, which Windows drops or hides. It can't be one of Windows'
/// device names, whatever follows a dot, nor look like the `<name>.damaged` or
/// `<name>.damaged.2` folder a damaged workspace is moved to (ARCHITECTURE.md §7). It is at most
/// [`MAX_NAME_BYTES`] long.
///
/// # Errors
///
/// What is wrong with the name.
fn check_folder_name(name: &str) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(NameError::TooLong);
    }
    if let Some(refused) = name
        .chars()
        .find(|&c| c.is_control() || RESERVED.contains(&c) || sets_direction(c))
    {
        return Err(NameError::Refused(refused));
    }
    let ends = [name.chars().next(), name.chars().last()];
    if ends.iter().flatten().any(|&end| matches!(end, ' ' | '.')) {
        return Err(NameError::Edge);
    }
    if is_device(name) {
        return Err(NameError::Device(name.into()));
    }
    if is_set_aside(name) {
        return Err(NameError::SetAside(name.into()));
    }
    Ok(())
}

/// Whether `c` sets or isolates the direction of the text after it: the embeddings and
/// overrides, U+202A to U+202E, and the isolates, U+2066 to U+2069. The joiners, which Persian
/// and the Indic scripts need, are let in.
fn sets_direction(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// The ranges of [`spelled_two_ways`], first and last character of each.
const SPELLED_TWO_WAYS: &[(char, char)] = &[
    // Combining marks.
    ('\u{0300}', '\u{036f}'),
    ('\u{0591}', '\u{05bd}'),
    ('\u{05bf}', '\u{05bf}'),
    ('\u{05c1}', '\u{05c2}'),
    ('\u{05c4}', '\u{05c5}'),
    ('\u{05c7}', '\u{05c7}'),
    ('\u{064b}', '\u{065f}'),
    ('\u{1100}', '\u{11ff}'),
    ('\u{1ab0}', '\u{1aff}'),
    ('\u{1dc0}', '\u{1dff}'),
    ('\u{20d0}', '\u{20ff}'),
    ('\u{3099}', '\u{309a}'),
    ('\u{fe20}', '\u{fe2f}'),
    // Composition exclusions: Devanagari, Bengali, Gurmukhi, Oriya, Tibetan, Hebrew
    // presentation forms, and those added after Unicode 3.0.
    ('\u{0958}', '\u{095f}'),
    ('\u{09dc}', '\u{09dd}'),
    ('\u{09df}', '\u{09df}'),
    ('\u{0a33}', '\u{0a33}'),
    ('\u{0a36}', '\u{0a36}'),
    ('\u{0a59}', '\u{0a5b}'),
    ('\u{0a5e}', '\u{0a5e}'),
    ('\u{0b5c}', '\u{0b5d}'),
    ('\u{0f43}', '\u{0f43}'),
    ('\u{0f4d}', '\u{0f4d}'),
    ('\u{0f52}', '\u{0f52}'),
    ('\u{0f57}', '\u{0f57}'),
    ('\u{0f5c}', '\u{0f5c}'),
    ('\u{0f69}', '\u{0f69}'),
    ('\u{0f76}', '\u{0f76}'),
    ('\u{0f78}', '\u{0f78}'),
    ('\u{0f93}', '\u{0f93}'),
    ('\u{0f9d}', '\u{0f9d}'),
    ('\u{0fa2}', '\u{0fa2}'),
    ('\u{0fa7}', '\u{0fa7}'),
    ('\u{0fac}', '\u{0fac}'),
    ('\u{0fb9}', '\u{0fb9}'),
    ('\u{2adc}', '\u{2adc}'),
    ('\u{fb1d}', '\u{fb1d}'),
    ('\u{fb1f}', '\u{fb1f}'),
    ('\u{fb2a}', '\u{fb36}'),
    ('\u{fb38}', '\u{fb3c}'),
    ('\u{fb3e}', '\u{fb3e}'),
    ('\u{fb40}', '\u{fb41}'),
    ('\u{fb43}', '\u{fb44}'),
    ('\u{fb46}', '\u{fb4e}'),
    ('\u{1d15e}', '\u{1d164}'),
    ('\u{1d1bb}', '\u{1d1c0}'),
    // Singletons, which the composed form maps to another character: Greek, spaces,
    // signs and the CJK compatibility ideographs.
    ('\u{0374}', '\u{0374}'),
    ('\u{037e}', '\u{037e}'),
    ('\u{0387}', '\u{0387}'),
    ('\u{1f71}', '\u{1f71}'),
    ('\u{1f73}', '\u{1f73}'),
    ('\u{1f75}', '\u{1f75}'),
    ('\u{1f77}', '\u{1f77}'),
    ('\u{1f79}', '\u{1f79}'),
    ('\u{1f7b}', '\u{1f7b}'),
    ('\u{1f7d}', '\u{1f7d}'),
    ('\u{1fbb}', '\u{1fbb}'),
    ('\u{1fbe}', '\u{1fbe}'),
    ('\u{1fc9}', '\u{1fc9}'),
    ('\u{1fcb}', '\u{1fcb}'),
    ('\u{1fd3}', '\u{1fd3}'),
    ('\u{1fdb}', '\u{1fdb}'),
    ('\u{1fe3}', '\u{1fe3}'),
    ('\u{1feb}', '\u{1feb}'),
    ('\u{1fee}', '\u{1fef}'),
    ('\u{1ff9}', '\u{1ff9}'),
    ('\u{1ffb}', '\u{1ffb}'),
    ('\u{1ffd}', '\u{1ffd}'),
    ('\u{2000}', '\u{2001}'),
    ('\u{2126}', '\u{2126}'),
    ('\u{212a}', '\u{212b}'),
    ('\u{2329}', '\u{232a}'),
    ('\u{f900}', '\u{fa0d}'),
    ('\u{fa10}', '\u{fa10}'),
    ('\u{fa12}', '\u{fa12}'),
    ('\u{fa15}', '\u{fa1e}'),
    ('\u{fa20}', '\u{fa20}'),
    ('\u{fa22}', '\u{fa22}'),
    ('\u{fa25}', '\u{fa26}'),
    ('\u{fa2a}', '\u{fa6d}'),
    ('\u{fa70}', '\u{fad9}'),
    ('\u{2f800}', '\u{2fa1d}'),
];

/// Whether text can spell `c` another way that looks the same, so two names that look alike
/// could differ in their bytes. The standard library can't normalise Unicode, and the app adds
/// no dependency for it, so a new name refuses these instead:
///
/// - combining marks that Unicode's composed form (NFC) joins to the letter before them or
///   reorders: the combining accents and their supplements, the Hangul jamo, the kana voicing
///   marks U+3099 and U+309A, the Arabic marks U+064B to U+065F, the Hebrew points and accents
///   of U+0591 to U+05C7 (the punctuation among them let in);
/// - characters the composed form never keeps (its composition exclusions): letters it spells
///   as a letter and a mark, such as the Devanagari U+0958 to U+095F and the Hebrew
///   presentation forms, and singletons it maps to another character, such as the Ohm sign and
///   the CJK compatibility ideographs.
///
/// The Devanagari nukta U+093C fuses only after न, र and ळ ([`fuses_nukta`]), so [`check_name`]
/// refuses it there and lets it in after every other letter, where the composed form keeps it
/// apart too.
///
/// What that guarantees: a new name in Latin, Greek, Cyrillic, Hangul, kana, Arabic, Hebrew or
/// Devanagari that a keyboard typed is in the composed form, so two such names that look alike
/// are spelled alike. Marks of other scripts get no such check.
fn spelled_two_ways(c: char) -> bool {
    SPELLED_TWO_WAYS
        .iter()
        .any(|&(first, last)| (first..=last).contains(&c))
}

/// `name` folded for comparing: each character lowercased as Unicode maps it on its own, and
/// the Greek final sigma ς as σ, so names that differ only in case compare equal.
fn folded(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect()
}

/// Whether Windows keeps `name` for a device: `con`, `prn`, `aux`, `nul`, `conin$`, `conout$`,
/// `clock$`, or `com` or `lpt` with a digit, a superscript digit among them, in any case and
/// before any dot.
fn is_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end()
        .to_lowercase();
    if matches!(
        stem.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$" | "clock$"
    ) {
        return true;
    }
    let numbered = stem
        .strip_prefix("com")
        .or_else(|| stem.strip_prefix("lpt"));
    numbered.is_some_and(|rest| {
        let mut chars = rest.chars();
        let digit = chars
            .next()
            .is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c));
        digit && chars.next().is_none()
    })
}

/// Whether `name` ends in `.damaged` or `.damaged.<number>`, in any case, as the folders a
/// damaged workspace is moved to do.
fn is_set_aside(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.rsplit_once(".damaged").is_some_and(|(_, rest)| {
        rest.is_empty()
            || rest.strip_prefix('.').is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
            })
    })
}

/// The first of `base`, `base 2`, `base 3` and so on up to `base 1000` that is a
/// [valid name](check_name) and [clashes](clash) with nothing in `workspaces`. `None` if `base`
/// isn't valid, a number makes it too long before a free one comes up, or all thousand are
/// taken.
pub(crate) fn free_name(workspaces: &Path, base: &str) -> Option<String> {
    numbered(base)
        .take_while(|name| check_name(name).is_ok())
        .find(|name| clash(workspaces, name).is_none() && !taken(&workspaces.join(name)))
}

/// `base`, `base 2`, `base 3` and so on up to `base 1000`.
pub(crate) fn numbered(base: &str) -> impl Iterator<Item = String> {
    (1..=FREE_NAME_TRIES).map(move |number| match number {
        1 => base.to_owned(),
        _ => format!("{base} {number}"),
    })
}

/// The name of what is in `workspaces` that `name` would clash with on a system that ignores
/// case, as Windows and macOS do: the same name in any case ([`folded`]). Linux tells them apart,
/// but a data folder moved to another system wouldn't, and the two would look alike anyway.
fn clash(workspaces: &Path, name: &str) -> Option<String> {
    let name = folded(name);
    fs::read_dir(workspaces)
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|other| folded(other) == name)
}

/// The names of the workspaces in `workspaces`, in alphabetical order whatever the case: each
/// folder with a valid [folder name](check_folder_name) that holds a `workspace.json`, named as
/// the file system stores it, which on macOS can be in Unicode's decomposed form. A folder a
/// damaged workspace was moved to isn't one.
pub(crate) fn named(workspaces: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(workspaces) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| check_folder_name(name).is_ok())
        .filter(|name| workspaces.join(name).join(WORKSPACE_FILE).is_file())
        .collect();
    names.sort_by_cached_key(|name| (folded(name), name.clone()));
    names
}

impl AChart {
    /// The folder that holds the named workspaces.
    pub(crate) fn workspaces(&self) -> PathBuf {
        self.data.join(FOLDER)
    }

    /// Duplicates the workspace under a free name, `<name> copy`, or `workspace copy` if this
    /// one's name can't take the word, until the user can type one (#20). Says whether the
    /// windows should draw again.
    pub(crate) fn duplicate_with_free_name(&mut self, host: &mut Host) -> bool {
        let workspaces = self.workspaces();
        let base = self
            .folder
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| check_name(name).is_ok())
            .unwrap_or("workspace");
        let name = free_name(&workspaces, &format!("{base} copy"))
            .or_else(|| free_name(&workspaces, "workspace copy"));
        let Some(name) = name else {
            report("couldn't find a free name for the copy");
            return false;
        };
        succeeded(self.duplicate(host, &name))
    }

    /// Copies the workspace to a new workspace named `name`, with its windows, undo history,
    /// plugins' stores and theme file, and saves to the copy from then on (engine ADR 0055).
    ///
    /// The workspace it leaves is saved first. If that save fails, the copy is made anyway,
    /// since it may be the only way to keep the work, and the old folder keeps its last save.
    /// A run that saves nothing copies the new workspace it is running and saves the copy.
    ///
    /// # Errors
    ///
    /// If `name` isn't [valid](check_name) or is taken, or the copy can't be written. The app
    /// stays in the workspace it runs.
    pub(crate) fn duplicate(&mut self, host: &mut Host, name: &str) -> Result<(), String> {
        check_name(name).map_err(|error| error.to_string())?;
        let folder = self.workspaces().join(name);
        make_folder(&folder, name).map_err(|error| error.to_string())?;
        let lock = lock_new_folder(&self.data, &folder)?;
        if let Err(error) = self.save_leaving(host) {
            report(&format!("{error}; it keeps its last save"));
        }
        let theme = self.theme_files.workspace.clone();
        let mut saver = Saver::unsaved(folder.clone());
        saver.content_is(self.content_revision(host));
        if let Err(error) = saver.save(host, &self.windows) {
            // The host moves its stores to the copy only once every file is in place, the
            // copy's `workspace.json` last (engine ADR 0055). Before that the folder holds
            // nothing the host uses.
            if !folder.join(WORKSPACE_FILE).is_file() {
                remove_new(&folder);
                return Err(format!("couldn't copy the workspace to {name}: {error}"));
            }
            report(&format!("copied the workspace to {name}, but: {error}"));
        }
        // The stores now belong to the copy. A selection made in the original mustn't
        // change the copy when its catalogs answer.
        if self.linked.is_some() {
            self.close_picker(host);
        }
        self.saver = Some(saver);
        self.folder.clone_from(&folder);
        self.in_use = lock;
        self.close_save_failed = false;
        self.notices.take_down_standing();
        self.theme_files.workspace = Some(folder.join(THEME_FILE));
        copy_theme(
            theme.as_deref(),
            self.theme_files.workspace.as_deref(),
            name,
        );
        self.rebuild_theme();
        self.add_recent(&folder);
        Ok(())
    }

    /// Starts a new workspace under a free name, `workspace`, `workspace 2` and so on, until the
    /// user can type one (#20). Says whether the windows should draw again.
    pub(crate) fn new_with_free_name(&mut self, host: &mut Host) -> bool {
        let Some(name) = free_name(&self.workspaces(), "workspace") else {
            report("couldn't find a free name for a new workspace");
            return false;
        };
        succeeded(self.new_workspace(host, &name))
    }

    /// Starts a new workspace named `name` and switches to it, as the first start does: a
    /// window with a chart of the sample source, and nothing to undo. The workspace it leaves is
    /// saved first.
    ///
    /// # Errors
    ///
    /// If `name` isn't [valid](check_name) or is taken, the workspace it leaves can't be saved,
    /// or the new one can't be written or opened. The app stays in the workspace it runs, and
    /// the new folder goes, unless neither workspace opens and the app closes
    /// ([`AChart::switch`]): then the new folder keeps its empty workspace, where the host's
    /// stores are.
    pub(crate) fn new_workspace(&mut self, host: &mut Host, name: &str) -> Result<(), String> {
        check_name(name).map_err(|error| error.to_string())?;
        let folder = self.workspaces().join(name);
        make_folder(&folder, name).map_err(|error| error.to_string())?;
        let lock = lock_new_folder(&self.data, &folder)?;
        let written = self
            .save_leaving(host)
            .map_err(|error| format!("{error}; stayed in it"))
            .and_then(|()| {
                workspace::write_empty(&folder)
                    .map_err(|error| format!("couldn't start the workspace {name}: {error}"))
            });
        if let Err(error) = written {
            remove_new(&folder);
            return Err(error);
        }
        self.switch(host, &folder, lock).map_err(|refused| {
            // Back in the workspace it left, the host runs that graph again with its stores, so
            // the folder holds only the empty workspace, and it goes. An app that closes keeps
            // it: the host's stores may be there, and a plugin could write to them on the way
            // out, which would leave a folder without a workspace. The folder's lock, which
            // came back with the refusal, is held until the folder is gone.
            if !refused.closes {
                remove_new(&folder);
            }
            drop(refused.lock);
            refused.message
        })
    }

    /// Switches to the newest recent workspace other than this one that is still there and no
    /// other run has open. Says whether the windows should draw again.
    pub(crate) fn switch_to_previous(&mut self, host: &mut Host) -> bool {
        let (current, data) = (&self.folder, &self.data);
        let other = self
            .recent
            .existing()
            .find(|folder| !same_folder(folder, current) && in_use::is_free(data, folder))
            .map(Path::to_path_buf);
        let Some(folder) = other else {
            report("no other recent workspace to switch to");
            return false;
        };
        succeeded(self.open_folder(host, &folder)) || self.dialogs.is_open()
    }

    /// Saves this workspace, then opens the one in `folder` in its place, with its windows,
    /// theme file and undo history. Opening the workspace that is open does nothing.
    ///
    /// A damaged `workspace.json` is moved aside and a new workspace starts in its place, and
    /// one a newer app may have written is left alone, as at the start
    /// ([`workspace::switch`]).
    ///
    /// # Errors
    ///
    /// If `folder` holds no workspace, which the recent list then forgets, another run has it
    /// open, this workspace can't be saved, or the other doesn't open. The app stays in this
    /// workspace.
    pub(crate) fn open_folder(&mut self, host: &mut Host, folder: &Path) -> Result<(), String> {
        let result = self.try_open_folder(host, folder);
        if result.is_err() {
            crate::dialogs::message(
                &mut self.dialogs,
                &format!("Couldn't open workspace: {}", folder.display()),
            );
        }
        result
    }

    fn try_open_folder(&mut self, host: &mut Host, folder: &Path) -> Result<(), String> {
        if same_folder(&self.folder, folder) {
            return Ok(());
        }
        if !folder.join(WORKSPACE_FILE).is_file() {
            if let Err(error) = self.recent.forget(folder) {
                report(&format!("couldn't update the recent workspaces: {error}"));
            }
            return Err(format!("{} holds no workspace", folder.display()));
        }
        let lock = in_use::claim(&self.data, folder)?;
        self.save_leaving(host)
            .map_err(|error| format!("{error}; stayed in it"))?;
        self.switch(host, folder, lock)
            .map_err(|refused| refused.message)
    }

    /// Opens the workspace in `folder` in place of this one, which was saved, and holds `lock`
    /// on it from then on. The picker and Settings close first. If its windows don't open after
    /// its graph did, opens this one again ([`reopen_left`](Self::reopen_left)).
    ///
    /// A run that saved nothing, since it left its workspace alone, drops the workspace it ran
    /// instead, and says so in the new workspace's first window.
    fn switch(
        &mut self,
        host: &mut Host,
        folder: &Path,
        lock: Option<InUse>,
    ) -> Result<(), Refused> {
        // The picker and Settings show this workspace's charts, and a preference's undo waits
        // on this graph's history.
        self.close_picker(host);
        self.settings = None;
        self.pref_undo = None;
        let left = self.folder.clone();
        let saved_nothing = self.saver.is_none();
        let Err(error) = self.adopt(host, folder) else {
            self.in_use = lock;
            if saved_nothing && let Some(&window) = self.windows.keys().first() {
                self.notices
                    .show_passing(window, "Unsaved workspace closed");
            }
            return Ok(());
        };
        let closes = !error.graph_kept && !self.reopen_left(host, &left);
        Err(Refused {
            message: format!("couldn't open {}: {}", folder.display(), error.message),
            closes,
            lock,
        })
    }

    /// Opens the workspace in `left` again, from the save made before a switch whose other
    /// workspace's graph opened but whose windows didn't. Says whether it did. If it didn't, or
    /// the run saved nothing to open again, every window closes and the app quits without
    /// saving: the windows show a graph the host no longer runs, and saving it would write that
    /// graph into `left`. The work was saved before the switch.
    fn reopen_left(&mut self, host: &mut Host, left: &Path) -> bool {
        let again = match self.saver {
            Some(_) => self.adopt(host, left).map_err(|again| again.message),
            None => Err("this run saved nothing of it".into()),
        };
        let Err(again) = again else {
            return true;
        };
        report(&format!(
            "couldn't open {} again either: {again}",
            left.display()
        ));
        self.windows = workspace::new_windows(host);
        self.told.keyboard.clear();
        self.saver = None;
        false
    }

    /// Opens the saved workspace in `folder` on the host, with its windows, and makes it the
    /// one the app draws and saves.
    fn adopt(&mut self, host: &mut Host, folder: &Path) -> Result<(), Unswitched> {
        let location = workspace::Location::of(&self.workspaces(), folder);
        let started = workspace::switch(host, folder, location)?;
        #[cfg(test)]
        tests::fail_if_set(folder)?;
        let (windows, as_saved) =
            crate::open_windows(host, &started, &self.bars, &mut self.dialogs).map_err(
                |message| Unswitched {
                    message,
                    graph_kept: false,
                },
            )?;
        crate::report_unopened(&mut self.dialogs, &started, folder);
        self.windows = windows;
        self.told.keyboard.clear();
        self.watchlist = WatchlistState::new(host);
        self.desk = Desk::opened(host.graph(), &self.windows);
        // The old windows' keys may come back for the new ones.
        self.trust.forget_windows();
        self.notices = crate::start_notices(&started);
        self.toasts = Toasts::default();
        self.theme_files.workspace = Some(folder.join(THEME_FILE));
        self.rebuild_theme();
        self.saver = Some(if as_saved {
            Saver::new(folder.to_path_buf(), host, started.windows)
        } else {
            Saver::unsaved(folder.to_path_buf())
        });
        self.folder = folder.to_path_buf();
        self.close_save_failed = false;
        self.add_recent(folder);
        Ok(())
    }

    /// Saves the workspace the app is about to leave, unless it saves nothing this run.
    ///
    /// # Errors
    ///
    /// If the save fails.
    pub(crate) fn save_leaving(&mut self, host: &mut Host) -> Result<(), String> {
        // The palette shows this workspace's charts, and its preview mustn't be saved.
        self.close_palette(host);
        self.prepare_save(host);
        let Some(saver) = &mut self.saver else {
            return Ok(());
        };
        saver.save(host, &self.windows).map_err(|error| {
            format!(
                "couldn't save the workspace in {}: {error}",
                saver.folder.display()
            )
        })?;
        self.close_save_failed = false;
        self.add_recent_if_kept();
        Ok(())
    }

    /// Adds `folder` at the front of the recent list, as the workspace the app runs now.
    pub(crate) fn add_recent(&mut self, folder: &Path) {
        if let Err(error) = self.recent.add(folder) {
            report(&format!("couldn't update the recent workspaces: {error}"));
        }
    }

    /// Adds the workspace to the recent list if a save just wrote it for the first time after
    /// a fallback start ([`Saver::tentative`]).
    pub(crate) fn add_recent_if_kept(&mut self) {
        if let Some(saver) = &mut self.saver
            && saver.take_kept()
        {
            let folder = saver.folder.clone();
            self.add_recent(&folder);
        }
    }
}

/// Why [`AChart::switch`] didn't switch.
#[derive(Debug)]
struct Refused {
    /// What went wrong, for the user.
    message: String,
    /// Whether the app closes, since neither workspace opened, rather than stay in the one it
    /// left.
    closes: bool,
    /// The lock on the workspace it didn't switch to, held until the caller is done with it.
    lock: Option<InUse>,
}

/// Whether `done` succeeded, reporting why not.
fn succeeded(done: Result<(), String>) -> bool {
    match done {
        Ok(()) => true,
        Err(error) => {
            report(&error);
            false
        }
    }
}

/// Whether something is at `path`, a link that leads nowhere included.
fn taken(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Makes `folder` for the new workspace named `name`, failing if anything is there, a link that
/// leads nowhere included, so a workspace never goes into a folder it doesn't own, or if
/// something beside it has the same name in another case ([`clash`]).
///
/// # Errors
///
/// [`NameError::Taken`] if it's there already, and [`NameError::Unmade`] if it can't be made.
fn make_folder(folder: &Path, name: &str) -> Result<(), NameError> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            NameError::Unmade(format!("couldn't make {}: {error}", parent.display()))
        })?;
        if let Some(other) = clash(parent, name) {
            return Err(NameError::Taken(other));
        }
    }
    fs::create_dir(folder).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            NameError::Taken(name.into())
        } else {
            NameError::Unmade(format!("couldn't make {}: {error}", folder.display()))
        }
    })
}

/// Takes the lock on `folder`, a new workspace's that this run just made, and deletes the folder
/// if another run holds it. Only a run making the same workspace at the same moment can, and
/// that run may have filled it already, so only an empty folder is deleted.
///
/// # Errors
///
/// If another run holds it.
fn lock_new_folder(data: &Path, folder: &Path) -> Result<Option<InUse>, String> {
    in_use::claim(data, folder).inspect_err(|_| {
        // Not `remove_dir_all`: the other run's files would go with it.
        drop(fs::remove_dir(folder));
    })
}

/// Copies the workspace's theme file `from`, if it has one, to `to`, the theme file of the copy
/// named `name`, reporting a failure: the copy goes on without it.
fn copy_theme(from: Option<&Path>, to: Option<&Path>, name: &str) {
    if let (Some(from), Some(to)) = (from, to)
        && from.is_file()
        && let Err(error) = fs::copy(from, to)
    {
        report(&format!(
            "copied the workspace to {name} without its theme: {error}"
        ));
    }
}

/// Deletes `folder`, which a duplicate or a new workspace made and then failed to fill, so its
/// name is free again. The caller holds its lock.
fn remove_new(folder: &Path) {
    if let Err(error) = fs::remove_dir_all(folder) {
        report(&format!("couldn't delete {}: {error}", folder.display()));
    }
}

#[cfg(test)]
mod tests;
