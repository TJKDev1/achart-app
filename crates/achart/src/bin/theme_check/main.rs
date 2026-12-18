//! Checks every bundled theme, overlay and preset against `docs/DESIGN-SYSTEM.md` §8 (#7).
//!
//! Contrast (WCAG AA 4.5:1 text and 3:1 marks/controls across every surface step), surface-ladder
//! separation, host-only live/paper separation and dropped values come from the engine: each
//! stack is built and its [`achart_draw::theme::Theme::warnings`] reported. [`rules`] adds what
//! the engine cannot know: the purple and brand-teal hue bans, neutral accents, Clear signal's
//! CVD distance, and the guarantees of Low light, Terminal, Red up and Projector.

mod cvd;
mod rules;
#[cfg(test)]
mod tests;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::rules::check_folder;

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let mut err = io::stderr().lock();
    if run(&args, &mut err) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs the theme checker with `args`, writing diagnostics to `out`. Returns `true` when every
/// check passes.
fn run(args: &[OsString], out: &mut impl Write) -> bool {
    match parse_args(args).and_then(|folder| check_folder(&folder)) {
        Ok(violations) => {
            for violation in &violations {
                // Stderr write failure has nowhere to go.
                drop(writeln!(out, "{violation}"));
            }
            violations.is_empty()
        }
        Err(message) => {
            // Stderr write failure has nowhere to go.
            drop(writeln!(out, "theme-check: {message}"));
            false
        }
    }
}

/// Parses `<themes-dir>` from `args`.
fn parse_args(args: &[OsString]) -> Result<PathBuf, String> {
    const USAGE: &str = "usage: theme-check <themes-dir>";
    let [folder] = args else {
        return Err(USAGE.to_owned());
    };
    if folder.to_str().is_some_and(|text| text.starts_with('-')) {
        return Err(format!("unknown flag {}; {USAGE}", folder.display()));
    }
    Ok(PathBuf::from(folder))
}
