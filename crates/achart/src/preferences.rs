//! The user's preferences file, which the host owns (engine #661, ADR 0062).
//!
//! The app opens `preferences.toml` at startup and hands it to the host with
//! [`Host::set_preferences`] before it adds a node or starts a shell. From then on the host's
//! copy is the only one: the app reads and changes it through these helpers, and the host's own
//! edits, such as your defaults and their undo, write the same file.

use std::path::PathBuf;
use std::sync::LazyLock;

use achart_desktop::{Host, Preferences, PreferencesError};

/// The host's preferences, or empty ones with no file before the app hands them over, which a
/// debug build reports as a bug.
pub(crate) fn of(host: &Host) -> &Preferences {
    static NONE: LazyLock<Preferences> = LazyLock::new(|| Preferences::empty(PathBuf::new()));
    debug_assert!(
        host.preferences().is_some(),
        "the app reads the preferences before it hands them to the host"
    );
    host.preferences().unwrap_or(&NONE)
}

/// The host's preferences, to change.
///
/// # Errors
///
/// [`PreferencesError::NotHeld`] before the app hands them over.
pub(crate) fn of_mut(host: &mut Host) -> Result<&mut Preferences, PreferencesError> {
    host.preferences_mut().ok_or(PreferencesError::NotHeld)
}

#[cfg(test)]
mod tests;
