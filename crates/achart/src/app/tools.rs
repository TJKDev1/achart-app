//! The drawing tools' commands: one for each tool plugin, and the pointer, which makes none
//! active. The engine draws, selects, moves and removes the drawings (engine ADR 0038).

use achart_desktop::{Host, WindowKey, chord_from_text};
use achart_draw::input::{Input, Key, KeyEvent, KeyState, NamedKey};
use achart_host::{Command, Commands, Keybinding};

use super::AChart;
use crate::bundled::{TRENDLINE, loaded_tools, tool_command};
use crate::report;

/// The app's command that makes no tool active.
pub(crate) const POINTER: &str = "tool.pointer";
/// The chord the pointer comes bound to.
const POINTER_CHORD: &str = "primary+shift+v";
/// The chord the bundled trend line comes bound to. A tool the user installs comes unbound.
const TRENDLINE_CHORD: &str = "primary+shift+t";

/// Adds to `app` the pointer and a command for each tool plugin loaded in `host`, titled with
/// its name, or nothing while there are none. A tool whose id is too long to name a command after
/// is left out ([`tool_command`]).
pub(super) fn add_commands(app: &mut Commands, host: &Host) {
    let tools: Vec<_> = loaded_tools(host)
        .into_iter()
        .filter_map(|tool| Some((tool_command(&tool.plugin)?, tool)))
        .collect();
    if tools.is_empty() {
        return;
    }
    app.commands.push(Command::new(POINTER, "Pointer"));
    bind(app, POINTER.into(), POINTER_CHORD);
    for (command, tool) in tools {
        app.commands.push(Command::new(command.clone(), tool.name));
        if tool.plugin == TRENDLINE {
            bind(app, command, TRENDLINE_CHORD);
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

/// Drops the active tool if `key` is Escape going down, and says whether it did. The engine does
/// so only while a chart has the keyboard, so this is for a key that nothing used.
pub(super) fn drop_on_escape(host: &mut Host, key: &KeyEvent) -> bool {
    let escape = key.key == Key::Named(NamedKey::Escape) && key.state == KeyState::Pressed;
    escape && host.active_tool().is_some() && use_tool(host, None)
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
            let revision = self.content_revision(host);
            self.toasts.edited(window, "Drawing removed", revision);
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
