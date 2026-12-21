//! Shell startup, host-reserved chords and the app's shell preference group (engine ADR 0064).

use achart_desktop::{
    Host, Keymap, ReservedChords, ShellChoice, ShellContext, chord_from_text,
    default_inspect_chord, default_shell_chord, shell_field,
};
use achart_draw::theme::Theme;
use achart_host::settings_schema::{StaticField, StaticGroup, ToSchema};

use crate::app::commands;
use crate::bundled::SHELL_DEFAULT;
use crate::preferences;
use crate::{SETTINGS, report};

/// The app's shell setting field, defaulting to AChart's bundled Workstation shell.
const SHELL_FIELDS: [StaticField; 1] = [shell_field(SHELL_DEFAULT).with_keywords(&["layout"])];

/// The settings group for choosing the active shell plugin.
pub(crate) const GROUP: StaticGroup = StaticGroup::inputs("Shell", &SHELL_FIELDS);

/// App command ids withheld from shells; empty today because save, settings and the escape hatch
/// live in [`ReservedChords`].
pub(crate) const RESERVED_COMMANDS: &[&str] = &[];

/// The host-reserved chords intercepted before any shell receives key input (engine ADR 0064).
pub(crate) fn reserved_chords() -> ReservedChords {
    ReservedChords {
        save: chord_from_text("primary+s"),
        settings: chord_from_text("primary+,"),
        // Reserved once live trading / panic cancellation exists (engine ADR 0064).
        panic: None,
        shells: default_shell_chord(),
        inspect: Some(default_inspect_chord()),
    }
}

/// Starts the shell configured in the host's preferences (defaulting to [`SHELL_DEFAULT`]),
/// falling back to [`SHELL_DEFAULT`] and then plain-window mode if a configured third-party
/// shell is missing.
pub(crate) fn start(host: &mut Host, theme: &Theme, keymap: &Keymap) {
    let app_commands = commands();
    let context = ShellContext::new(theme, &app_commands, keymap, RESERVED_COMMANDS);
    let choice = ShellChoice::from_settings(&preferences::of(host).app(&SETTINGS.to_schema()));
    if let Err(error) = host.swap_shell(&choice, &context) {
        report(&format!(
            "couldn't start shell `{}`: {error}",
            choice.value()
        ));
        let fallback = ShellChoice::Plugin(SHELL_DEFAULT.into());
        if choice == fallback || host.swap_shell(&fallback, &context).is_err() {
            host.stop_shell();
        }
    }
}
