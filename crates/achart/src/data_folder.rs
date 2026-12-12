//! Where AChart keeps the user's preferences and workspaces.
//!
//! Each system has its own place for an app's data. The rules here start in the app, under the
//! engine's ADR 0023, and move to `achart-desktop` once a second app on the engine needs them.

use std::ffi::OsString;
use std::path::PathBuf;

/// The kind of system the app runs on, as far as the data folder cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    Windows,
    MacOs,
    /// Linux and the BSDs, which follow the XDG Base Directory rules.
    Xdg,
}

impl System {
    /// The system this build runs on.
    pub(crate) const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Xdg
        }
    }
}

/// The user's data folder on `system`, from the environment variables `var` reads:
///
/// - Windows: `%APPDATA%\AChart`
/// - macOS: `~/Library/Application Support/AChart`
/// - Linux and the BSDs: `$XDG_DATA_HOME/achart`, or `~/.local/share/achart` when
///   `XDG_DATA_HOME` is unset.
///
/// A variable that is empty or not an absolute path counts as unset, as the XDG rules ask of
/// `XDG_DATA_HOME`, so a relative value can't put the data under whatever folder the app
/// started in. `None` if the variables the system needs are missing.
pub(crate) fn data_folder(
    system: System,
    var: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let folder = |name: &str| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    match system {
        System::Windows => folder("APPDATA").map(|app_data| app_data.join("AChart")),
        System::MacOs => folder("HOME").map(|home| home.join("Library/Application Support/AChart")),
        System::Xdg => folder("XDG_DATA_HOME")
            .or_else(|| folder("HOME").map(|home| home.join(".local/share")))
            .map(|data| data.join("achart")),
    }
}

#[cfg(test)]
mod tests;
