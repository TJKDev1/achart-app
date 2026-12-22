//! The drawing tools' commands: one for each tool plugin, and the pointer, which makes none
//! active. The engine draws, selects, moves and removes the drawings (engine ADR 0038).

use achart_desktop::{Host, Keymap, WindowKey, chord_from_text};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, NamedKey};
use achart_host::{Command, Commands, Keybinding};

use super::AChart;
use crate::bundled::TRENDLINE;
use crate::report;

/// The prefix of the app's command that makes a tool plugin the active tool, which the
/// plugin's id follows, as in `tool.use.tool.trendline`.
pub(crate) const TOOL_USE_COMMAND: &str = "tool.use.";
/// The app's command that makes no tool active.
pub(crate) const POINTER: &str = "tool.pointer";
/// The chord the pointer comes bound to.
const POINTER_CHORD: &str = "primary+shift+v";
/// The chord the bundled trend line comes bound to. A tool the user installs comes unbound.
const TRENDLINE_CHORD: &str = "primary+shift+l";

/// Adds to `app` the pointer and a command for each tool plugin loaded in `host`, titled with
/// its name, or nothing while there are none.
pub(super) fn add_commands(app: &mut Commands, host: &Host) {
    let tools = host.installed(app, &Keymap::default(), &[]).tools;
    if tools.is_empty() {
        return;
    }
    app.commands.push(Command::new(POINTER, "Pointer"));
    bind(app, POINTER.into(), POINTER_CHORD);
    for tool in tools {
        let id = format!("{TOOL_USE_COMMAND}{}", tool.plugin);
        app.commands.push(Command::new(id.clone(), tool.name));
        if tool.plugin == TRENDLINE {
            bind(app, id, TRENDLINE_CHORD);
        }
    }
}

/// Binds `command` to `chord` unless the user changes it.
fn bind(app: &mut Commands, command: String, chord: &str) {
    app.keybindings
        .extend(chord_from_text(chord).map(|chord| Keybinding { chord, command }));
}

/// Makes `tool` the active tool, or none, and says whether the windows should draw again.
pub(super) fn use_tool(host: &mut Host, tool: Option<&str>) -> bool {
    if let Err(error) = host.set_active_tool(tool) {
        report(&format!("couldn't pick the tool: {error}"));
        return false;
    }
    true
}

/// How many drawings the graph holds.
pub(super) fn drawing_count(host: &Host) -> usize {
    host.graph().drawings().count()
}

impl AChart {
    /// Offers to undo the removal in `window` if `input` was Delete or Backspace and took one of
    /// the `before` drawings.
    pub(super) fn offer_drawing_back(
        &mut self,
        host: &Host,
        window: WindowKey,
        input: &Input,
        before: usize,
    ) {
        if is_delete(input) && drawing_count(host) < before {
            self.toasts
                .edited(window, "Drawing removed", host.graph().revision());
        }
    }
}

/// Whether `input` is Delete or Backspace going down.
fn is_delete(input: &Input) -> bool {
    matches!(
        input,
        Input::Key(KeyEvent {
            key: Key::Named(NamedKey::Delete | NamedKey::Backspace),
            state: KeyState::Pressed,
            ..
        })
    )
}

#[cfg(test)]
mod tests;
