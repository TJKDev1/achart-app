//! Opening the panels of the shell's Trade mode: the order ticket and the positions.
//!
//! A shell can only open one panel at a time, each an undo step of its own. So it runs
//! [`OPEN_TRADE`], and the app opens both in one step, which undo takes back whole.

use achart_core::{Owner, Settings, WindowId};
use achart_desktop::{Host, WindowKey};
use achart_host::{Command, SettingsCodec as _};

use super::AChart;
use crate::{charts, report};

/// The app's command that opens the panels for trading a window doesn't have. Only the shell runs it.
pub(crate) const OPEN_TRADE: &str = "trade.open";
/// The plugins of those panels, whose ids the shell knows too.
const PANELS: [&str; 2] = ["panel.ticket", "panel.positions"];

/// The plugins of the panels for trading that are loaded in `host`.
fn loaded(host: &Host) -> impl Iterator<Item = &'static str> {
    PANELS
        .into_iter()
        .filter(|&plugin| host.manifest(plugin).is_some())
}

/// The command for the shell, or `None` while there is no panel to open.
pub(super) fn open_command(host: &Host) -> Option<Command> {
    let any = loaded(host).next();
    any.map(|_| Command::new(OPEN_TRADE, "Trade mode"))
}

impl AChart {
    /// Opens the panels for trading that `window` doesn't have, as one undo step, and says whether the
    /// windows draw again.
    pub(super) fn open_trade(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let Some(open) = self.windows.window(window) else {
            return false;
        };
        let has = |plugin: &str| {
            let mut panels = open.panels().iter();
            panels.any(|&node| {
                let description = host.graph().description(node);
                description.is_some_and(|description| description.kind == plugin)
            })
        };
        let missing: Vec<&str> = loaded(host).filter(|plugin| !has(plugin)).collect();
        host.graph_mut().begin_group_with_label("Trade mode");
        for plugin in missing {
            if let Err(error) = self.open_panel(host, window, plugin) {
                report(&format!("couldn't open {plugin}: {error}"));
            }
        }
        host.graph_mut().end_group();
        true
    }

    /// Adds a panel of `plugin` to `window` as the engine does when a shell opens one: with the user's
    /// defaults, which the workspace copies with its first panel of the plugin.
    fn open_panel(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        plugin: &str,
    ) -> Result<(), String> {
        if host.settings_schemas().any(|(id, _)| id == plugin) {
            let yours = charts::your_defaults(host, plugin);
            let owner = Some(Owner::Window(WindowId(window.0)));
            host.add_resolved(plugin, owner, yours.as_your_defaults())
                .map_err(|error| error.to_string())?;
            // The window takes the panel from the graph.
            self.lay_out(host, &[]);
            return Ok(());
        }
        let settings = Settings::new()
            .encode()
            .map_err(|error| error.to_string())?;
        let opened = self.windows.open_panel(host, window, plugin, settings);
        opened.map(drop).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests;
