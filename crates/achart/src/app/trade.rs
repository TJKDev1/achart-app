//! Opening the shell's Trade mode: the order ticket, the positions, and the paper account they show.
//!
//! A shell can only open one panel at a time, each an undo step of its own. So it runs one of the
//! commands [here](opened_by), and the app opens the panels in one step, which undo takes back whole.
//! The shell runs one each time the user chooses Trade, whichever panels are missing or have room, and
//! the same step gives the chart's market its paper account ([`broker`]).
//!
//! Nothing else does that by itself: a user who only looks at another symbol gets no account there.
//! [`ADD_PAPER`] adds one, for a button in the ticket.

use achart_core::{ChartId, Owner, Settings, WindowId};
use achart_desktop::{Host, WindowKey};
use achart_host::{Command, SettingsCodec as _};

use super::AChart;
use crate::bundled::PAPER_BROKER;
use crate::{broker, charts, report};

/// The app's command that gives the market of the chart in use a paper account.
pub(crate) const ADD_PAPER: &str = "trade.add-paper";
/// The plugins of the panels for trading, whose ids the shell knows too.
const PANELS: [&str; 2] = [TICKET, POSITIONS];
const TICKET: &str = "panel.ticket";
const POSITIONS: &str = "panel.positions";
/// The app's command that opens both. Only the shell runs this one and the next ones.
pub(crate) const OPEN_TRADE: &str = "trade.open";
/// The commands for a window that lacks only one of the panels, or that has no room for the other, and
/// for one that has all it can show. They differ from what the shell can do itself only by the account.
const OPEN_TICKET: &str = "trade.open-ticket";
const OPEN_POSITIONS: &str = "trade.open-positions";
const OPEN_ACCOUNT: &str = "trade.open-account";

/// The plugins of the panels for trading that are loaded in `host`.
fn loaded(host: &Host) -> impl Iterator<Item = &'static str> {
    PANELS
        .into_iter()
        .filter(|&plugin| host.manifest(plugin).is_some())
}

/// The commands for the shell: none while there is no panel to open, and only [`OPEN_TRADE`] without a
/// broker, when the shell opens a single panel itself.
pub(super) fn open_commands(host: &Host) -> Vec<Command> {
    if loaded(host).next().is_none() {
        return Vec::new();
    }
    let mut commands = vec![Command::new(OPEN_TRADE, "Trade mode")];
    if host.manifest(PAPER_BROKER).is_some() {
        commands.extend([
            Command::new(OPEN_TICKET, "Open ticket"),
            Command::new(OPEN_POSITIONS, "Open positions"),
            Command::new(OPEN_ACCOUNT, "Open account"),
        ]);
    }
    commands
}

/// The plugins of the panels that the shell's `command` opens, or `None` for another command.
pub(super) fn opened_by(command: &str) -> Option<&'static [&'static str]> {
    match command {
        OPEN_TRADE => Some(&PANELS),
        OPEN_TICKET => Some(&[TICKET]),
        OPEN_POSITIONS => Some(&[POSITIONS]),
        OPEN_ACCOUNT => Some(&[]),
        _ => None,
    }
}

/// The command that adds a paper account, for a chart that [could get one](could_get_paper).
pub(super) fn paper_command() -> Command {
    Command::new(ADD_PAPER, "Add paper")
}

/// Whether `chart` shows a market without an account. Without a ticket nobody could use one.
fn could_get_paper(host: &Host, chart: ChartId) -> bool {
    let is_loaded = |plugin| host.manifest(plugin).is_some();
    is_loaded(TICKET)
        && is_loaded(PAPER_BROKER)
        && broker::market_of(host, chart)
            .is_some_and(|market| broker::broker_of(host, &market).is_none())
}

impl AChart {
    /// Offers [`ADD_PAPER`] or takes it back, once that changes for the chart in use.
    pub(super) fn sync_paper(&mut self, host: &mut Host) {
        let chart = self.focused_chart();
        let offered = chart.is_some_and(|chart| could_get_paper(host, chart));
        if offered != self.told.offers_paper {
            self.told.offers_paper = offered;
            self.rebuild_keymap(host);
        }
    }

    /// Gives the market of the chart in use in `window` a paper account, as one undo step, and says
    /// whether the windows draw again. Without a market or with an account already, nothing changes.
    pub(super) fn add_paper(&mut self, host: &mut Host, window: WindowKey) -> bool {
        let Some(chart) = self.chart_or_notice(window) else {
            return true;
        };
        self.before_outside_edit(host);
        host.graph_mut().begin_group_with_label(broker::STEP);
        match broker::set_up(host, chart) {
            Ok(_) => {
                host.graph_mut().end_group();
                self.choose_account(host, window);
            }
            Err(error) => {
                charts::abandon(host, &mut self.windows);
                report(&format!("couldn't add a paper account: {error}"));
                self.notices.show_passing(window, error.notice());
            }
        }
        true
    }

    /// Opens the panels of `plugins` that `window` doesn't have, and gives the market of its chart a
    /// paper account if it has none, as one undo step. Says whether the windows draw again.
    pub(super) fn open_trade(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        plugins: &[&str],
    ) -> bool {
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
        let wanted = loaded(host).filter(|plugin| plugins.contains(plugin));
        let missing: Vec<&str> = wanted.filter(|plugin| !has(plugin)).collect();
        let label = if missing.is_empty() {
            broker::STEP
        } else {
            "Trade mode"
        };
        let chart = open.focus();
        host.graph_mut().begin_group_with_label(label);
        if let Some(chart) = chart.filter(|_| host.manifest(PAPER_BROKER).is_some())
            && let Err(error) = broker::set_up(host, chart)
        {
            // The panels open without it.
            report(&format!("couldn't add a paper account: {error}"));
            self.notices.show_passing(window, error.notice());
            charts::abandon(host, &mut self.windows);
            host.graph_mut().begin_group_with_label(label);
        }
        for plugin in missing {
            if let Err(error) = self.open_panel(host, window, plugin) {
                report(&format!("couldn't open {plugin}: {error}"));
            }
        }
        host.graph_mut().end_group();
        self.choose_account(host, window);
        true
    }

    /// Lets the panels in `window` order at the account of its market, which the user just chose.
    pub(super) fn choose_account(&mut self, host: &Host, window: WindowKey) {
        if let Some(open) = self.windows.window(window) {
            self.desk.choose(host, open.panels());
        }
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

mod desk;
mod orders;
#[cfg(test)]
mod tests;

pub(crate) use desk::Desk;
