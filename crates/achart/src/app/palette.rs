//! The engine's command palette in AChart's windows (engine ADR 0075, #85).
//!
//! The app holds a [`PaletteLayer`] as it holds the trust screens: each window event goes to it
//! before [`Windows::input`](achart_desktop::Windows::input), and it draws on the host's layer
//! over the shell, the panels, the picker, Settings and the toasts, under the trust screens. The
//! keymap's `palette` and `palette.<scope>` commands open it, and so does a shell's
//! [`ShellEffect::OpenPalette`](achart_desktop::ShellEffect::OpenPalette).
//!
//! What the palette knows lives in memory only: its rows, its history and its providers' answers
//! go with the run.

use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use achart_core::{Settings, Timestamp};
use achart_desktop::{
    ChartWindow, CommandRun, History, Host, LogicalSize, NoIntents, PaletteAction, PaletteAdd,
    PaletteContext, PaletteEffect, PaletteLayer, PaletteLayerResponse, PalettePlan,
    PaletteProviders, PaletteRow, PaletteSources, PlanSources, Platform, ProvidersContext,
    ProvidersTick, QueryContext, Scope, Sensitivity, Sources, WindowKey, Windows,
    run_palette_command,
};
use achart_draw::Command;
use achart_draw::Rect;
use achart_draw::input::{Input, KeyEvent, KeyState, TextEvent};
use achart_host::topics::SYMBOL;
use achart_host::{Bus, Listener};
use achart_palette::{ChartNodeSnapshot, ChartSnapshot};

use super::{AChart, commands};
use crate::bundled::{self, Bundled, LINE};
use crate::installed;
use crate::report;

/// The file of an installed plugin's module in its folder, as `docs/ARCHITECTURE.md` §4 lays the
/// data folder out.
const MODULE_FILE: &str = "plugin.wasm";

/// What an Add row and a plan's Add step draw each of the node's columns with.
const ADD: PaletteAdd<'static> = PaletteAdd { series: LINE };

/// The palette and what its rows are built from.
#[derive(Debug)]
pub(crate) struct AppPalette {
    /// The box on the host's layer of one window.
    pub(crate) layer: PaletteLayer,
    /// What the rows are built from.
    pub(crate) rows: Rows,
    /// What an Ask answer's plan is checked against: the app's commands, the loaded compute
    /// plugins and the nodes of the chart the palette is over.
    pub(crate) plans: PlanSources,
    /// The symbols published on `symbol.1`, which linked charts take: an edit from outside
    /// the palette.
    symbols: Listener,
    /// Whether the box changed at a step, so the windows draw again.
    redraw: bool,
    /// The row Enter would run before the latest event, which the history records if the event
    /// ran it.
    picked: Option<PaletteRow>,
}

/// What the palette's rows are built from.
#[derive(Debug)]
pub(crate) struct Rows {
    /// The commands and the plugins an Add row adds.
    pub(crate) sources: PaletteSources,
    /// The search and Ask providers while the palette is open.
    pub(crate) providers: PaletteProviders,
    /// What the user picked lately, for Recent and the ranking.
    pub(crate) history: History,
    /// The chart the palette is over, which Ask may tell its provider about.
    pub(crate) chart: Option<ChartSnapshot>,
    /// The time of the latest step.
    pub(crate) now: Timestamp,
}

impl Rows {
    /// The sources the rows are built from.
    fn sources(&self) -> Sources<'_> {
        let sources = self.providers.sources(self.sources.sources());
        let chart = self.chart.as_ref();
        Sources {
            chart_symbol: chart.map(|chart| chart.symbol.as_str()),
            chart_timeframe: chart.map(|chart| chart.timeframe.as_str()),
            chart_snapshot: chart,
            ..sources
        }
    }
}

impl AppPalette {
    /// A closed palette, listening on `bus` for linked symbols.
    pub(crate) fn new(bus: &Bus) -> Self {
        Self {
            layer: PaletteLayer::new(),
            rows: Rows {
                sources: PaletteSources::default(),
                providers: PaletteProviders::new(),
                history: History::new(),
                chart: None,
                now: Timestamp(0),
            },
            plans: PlanSources::default(),
            symbols: bus.listen(SYMBOL),
            redraw: false,
            picked: None,
        }
    }

    /// Whether a symbol arrived for linked charts since the last call.
    fn symbol_arrived(&self) -> bool {
        !self.symbols.take().is_empty()
    }

    /// Whether the box changed at a step since the last call.
    pub(crate) fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }
}

/// Where each plugin comes from, which orders the rows that rank the same.
struct Origins {
    /// The folder of the plugins the user installed.
    installs: PathBuf,
    table: Vec<Bundled>,
}

impl Origins {
    /// Whether `plugin` is bundled, and when it was installed: at 0 for a bundled one, and when
    /// its module last changed for one the user installed, or at 0 if that can't be read.
    fn of(&self, plugin: &str) -> (bool, Timestamp) {
        if installed::is_bundled(plugin, &self.table) {
            return (true, Timestamp(0));
        }
        let changed = fs::metadata(self.installs.join(plugin).join(MODULE_FILE))
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|since| i64::try_from(since.as_nanos()).ok());
        (false, Timestamp(changed.unwrap_or(0)))
    }
}

/// The palette's rows from the commands of the app and of the plugins loaded in `host`, each
/// marked bundled or with when it was installed, as `origins` says.
fn sources(host: &Host, keymap: &achart_desktop::Keymap, origins: &Origins) -> PaletteSources {
    let mut sources = PaletteSources::commands(host, &commands(), keymap, Platform::current());
    for command in &mut sources.plugin_commands {
        (command.bundled, command.installed_at) = origins.of(&command.plugin_id);
    }
    for plugin in &mut sources.add_plugins {
        (plugin.bundled, plugin.installed_at) = origins.of(&plugin.plugin_id);
    }
    sources
}

/// Marks each of `providers` bundled or with when it was installed, as `origins` says.
fn mark_providers(providers: &mut PaletteProviders, origins: &Origins) {
    for provider in providers.search_providers_mut() {
        (provider.bundled, provider.installed_at) = origins.of(&provider.plugin_id);
    }
    for provider in providers.ask_providers_mut() {
        (provider.bundled, provider.installed_at) = origins.of(&provider.plugin_id);
    }
}

/// The chart `window` focuses, as Ask may tell its provider about it: its symbol, its timeframe
/// and the nodes it owns, without their inputs or the chart's rows.
fn chart_snapshot(host: &Host, windows: &Windows, window: WindowKey) -> Option<ChartSnapshot> {
    let chart = windows.window(window)?.focus()?;
    let graph = host.graph();
    let state = graph.chart(chart)?;
    let nodes = graph
        .owned_by(achart_core::Owner::Chart(chart))
        .into_iter()
        .filter_map(|node| {
            let plugin = &graph.description(node)?.kind;
            let manifest = host.manifest(plugin)?;
            Some(ChartNodeSnapshot {
                node: u64::try_from(node.index()).ok()?,
                plugin: plugin.clone(),
                name: manifest.display_name().to_owned(),
                manifest: manifest.clone(),
                inputs: Settings::new(),
            })
        })
        .collect();
    Some(ChartSnapshot {
        symbol: state.symbol.clone(),
        timeframe: state.timeframe.clone(),
        visible: None,
        nodes,
        rows: None,
    })
}

/// Runs the app's command `command` as a step of a plan. None of the app's commands is
/// plannable, since none makes an undoable edit a plan could hold, so the checks refuse such a
/// step before it runs, and this refuses any that gets here.
fn run_plan_command(
    _: &mut Windows,
    _: &mut Host,
    command: &str,
    _: Option<&Settings>,
) -> Result<(), String> {
    Err(format!("{command} can't run in a plan"))
}

/// Whether `input` puts a key down or repeats it: what can run a command, and so an edit.
fn key_down(input: &Input) -> bool {
    matches!(
        input,
        Input::Key(KeyEvent {
            state: KeyState::Pressed | KeyState::Repeated,
            ..
        })
    )
}

impl AChart {
    /// Where each plugin comes from: the bundled table, and the installed plugins' folder.
    fn origins(&self) -> Origins {
        Origins {
            installs: installed::folder_in(&self.data).folder().to_path_buf(),
            table: bundled::table(),
        }
    }

    /// Opens the palette in `window` on `scope`, below `anchor` or at the top of the window, and
    /// says whether the windows draw again. It starts the providers and builds the rows from
    /// the host as it is now.
    pub(crate) fn open_palette(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        scope: Option<Scope>,
        anchor: Option<Rect>,
    ) -> bool {
        let origins = self.origins();
        self.palette.rows.sources = sources(host, &self.keymap, &origins);
        for (plugin, error) in self.palette.rows.providers.open(host) {
            report(&format!("{plugin} didn't start for the palette: {error}"));
        }
        mark_providers(&mut self.palette.rows.providers, &origins);
        self.follow_chart(host, window);
        let rows = &self.palette.rows;
        let sources = rows.sources();
        let query = QueryContext {
            sources: &sources,
            intents: &NoIntents,
            history: &rows.history,
            now: rows.now,
        };
        let effects = self.palette.layer.open(window, scope, anchor, &query);
        self.apply_palette_effects(host, window, effects);
        true
    }

    /// Takes the chart `window` focuses as the one the palette is over, for Ask and plans.
    fn follow_chart(&mut self, host: &Host, window: WindowKey) {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        self.palette.rows.chart = chart_snapshot(host, &self.windows, window);
        self.palette.plans = PlanSources::gather(host, &commands(), chart);
    }

    /// Closes the palette if it's open, taking back its preview.
    pub(crate) fn close_palette(&mut self, host: &mut Host) {
        let Some(window) = self.palette.layer.window() else {
            return;
        };
        let effects = self.palette.layer.close();
        self.apply_palette_effects(host, window, effects);
    }

    /// Takes back the palette's preview before an edit that doesn't come from the palette, so
    /// the edit doesn't join the preview's undo group (engine ADR 0075).
    pub(crate) fn before_outside_edit(&mut self, host: &mut Host) {
        if let Err(error) = self
            .palette
            .layer
            .before_outside_edit(&mut self.windows, host)
        {
            report(&format!(
                "couldn't take back the palette's preview: {error}"
            ));
        }
    }

    /// Takes back the palette's preview if a key went down in a window the palette doesn't
    /// take it in: it can run a command, open a menu or edit a screen there.
    pub(super) fn before_key(&mut self, host: &mut Host, input: &Input) {
        if key_down(input) {
            self.before_outside_edit(host);
        }
    }

    /// Takes back the palette's preview before text goes to a window the palette isn't in. A
    /// window losing the keyboard, as when the user clicks into the palette's, edits nothing.
    pub(super) fn before_text(&mut self, host: &mut Host, event: &TextEvent) {
        if *event != TextEvent::FocusLost {
            self.before_outside_edit(host);
        }
    }

    /// Takes back the palette's preview before linked charts take a symbol that arrived.
    pub(super) fn before_linked_symbol(&mut self, host: &mut Host) {
        if self.palette.symbol_arrived() {
            self.before_outside_edit(host);
        }
    }

    /// Gives `input` in `window` to the palette. Returns whether the windows draw again if the
    /// palette took it, or `None` if it goes on to the window.
    pub(super) fn palette_input(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
    ) -> Option<bool> {
        let rows = &self.palette.rows;
        let sources = rows.sources();
        let context = PaletteContext {
            rows: QueryContext {
                sources: &sources,
                intents: &NoIntents,
                history: &rows.history,
                now: rows.now,
            },
            keymap: &self.keymap,
            theme: self.windows.theme(window).unwrap_or(&self.theme),
            measure: host.measurer(),
        };
        self.palette.picked = self.palette.layer.palette().selected_row().cloned();
        let response = self.palette.layer.input(window, input, &context);
        self.palette_response(host, window, response)
    }

    /// Gives text the input method sent `window` to the palette, as
    /// [`palette_input`](Self::palette_input) does a key.
    pub(super) fn palette_text(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        event: &TextEvent,
    ) -> Option<bool> {
        let rows = &self.palette.rows;
        let sources = rows.sources();
        let context = PaletteContext {
            rows: QueryContext {
                sources: &sources,
                intents: &NoIntents,
                history: &rows.history,
                now: rows.now,
            },
            keymap: &self.keymap,
            theme: self.windows.theme(window).unwrap_or(&self.theme),
            measure: host.measurer(),
        };
        self.palette.picked = self.palette.layer.palette().selected_row().cloned();
        let response = self.palette.layer.text(window, event, &context);
        self.palette_response(host, window, response)
    }

    /// Carries out what the palette did with an event in `window`.
    fn palette_response(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        response: PaletteLayerResponse,
    ) -> Option<bool> {
        if !response.used {
            return None;
        }
        let ran = self.apply_palette_effects(host, window, response.effects);
        Some(response.redraw || ran)
    }

    /// The palette's box in `window` of `size`, if it's open there.
    pub(super) fn draw_palette(
        &mut self,
        host: &Host,
        window: WindowKey,
        size: LogicalSize<u32>,
    ) -> Vec<Command> {
        let rows = &self.palette.rows;
        let sources = rows.sources();
        let context = PaletteContext {
            rows: QueryContext {
                sources: &sources,
                intents: &NoIntents,
                history: &rows.history,
                now: rows.now,
            },
            keymap: &self.keymap,
            theme: self.windows.theme(window).unwrap_or(&self.theme),
            measure: host.measurer(),
        };
        self.palette
            .layer
            .draw(window, size, &context)
            .map(|frame| frame.commands)
            .unwrap_or_default()
    }

    /// Runs the palette at the step at `now` while it's open: follows the chart it's over, runs
    /// the Enter that waits for catalogs, and ticks the providers with the chart and the plan
    /// sources, so their answers reach the rows and Ask's card.
    pub(super) fn step_palette(&mut self, host: &mut Host, now: Timestamp) {
        self.palette.rows.now = now;
        let Some(window) = self.palette.layer.window() else {
            return;
        };
        self.follow_chart(host, window);
        let rows = &self.palette.rows;
        let sources = rows.sources();
        let query = QueryContext {
            sources: &sources,
            intents: &NoIntents,
            history: &rows.history,
            now,
        };
        self.palette.picked = self.palette.layer.palette().selected_row().cloned();
        let waited = self.palette.layer.tick(&query);
        let tick = self.palette.rows.providers.tick(
            host,
            self.palette.layer.palette_mut(),
            &self.palette.plans,
            now,
        );
        if tick.refresh {
            let rows = &self.palette.rows;
            let sources = rows.sources();
            let query = QueryContext {
                sources: &sources,
                intents: &NoIntents,
                history: &rows.history,
                now,
            };
            self.palette.layer.palette_mut().refresh(&query);
        }
        // The layer draws again whenever the wait ran its Enter.
        self.palette.redraw |= tick != ProvidersTick::default() || waited.redraw;
        self.apply_palette_effects(host, window, waited.effects);
    }

    /// Carries out the palette's `effects` from `window`, in order, and says whether the windows
    /// draw again.
    pub(super) fn apply_palette_effects(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        effects: Vec<PaletteEffect>,
    ) -> bool {
        let mut redraw = false;
        for effect in effects {
            redraw |= self.apply_palette_effect(host, window, &effect);
        }
        redraw
    }

    /// Carries out one of the palette's effects: the providers' own, an Add, a plan, or a
    /// picked command row.
    fn apply_palette_effect(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        effect: &PaletteEffect,
    ) -> bool {
        let context = ProvidersContext {
            host,
            chart: self.palette.rows.chart.as_ref(),
            now: self.palette.rows.now,
        };
        match self.palette.rows.providers.apply(effect, context) {
            Ok(true) => return false,
            Ok(false) => {}
            Err(error) => {
                report(&format!("couldn't save the palette's choice: {error}"));
                return false;
            }
        }
        if let Some(added) = self
            .palette
            .layer
            .apply_add(&mut self.windows, host, effect, &ADD)
        {
            return match added {
                Ok(achart_desktop::PaletteAdded::Added(_)) => self.edited(host, window),
                Ok(_) => true,
                Err(error) => {
                    report(&format!("couldn't add from the palette: {error}"));
                    true
                }
            };
        }
        let app = commands();
        let mut run = run_plan_command;
        let mut plan = PalettePlan {
            add: ADD,
            app: &app,
            run_app_command: &mut run,
        };
        if let Some(ran) = self
            .palette
            .layer
            .apply_plan(&mut self.windows, host, effect, &mut plan)
        {
            // A failed plan's take-back gives back the app edits that aren't the windows'; the
            // app makes none of its own, so there's nothing more to apply.
            return match ran {
                Ok(_) => self.edited(host, window),
                Err(error) => {
                    report(&format!("the plan didn't run: {error}"));
                    true
                }
            };
        }
        if let PaletteEffect::Activate(action) = effect {
            self.record_pick(action);
            return self.run_palette_action(host, window, action);
        }
        false
    }

    /// Records the row that ran `action` in the history, for Recent and the ranking. A
    /// sensitive command and a provider's, Ask's or a plan's row are never recorded.
    fn record_pick(&mut self, action: &PaletteAction) {
        let Some(row) = self
            .palette
            .picked
            .take()
            .filter(|row| row.action == *action)
        else {
            return;
        };
        let sensitivity = if row.sensitive {
            Sensitivity::Sensitive
        } else {
            Sensitivity::Normal
        };
        let _recorded =
            self.palette
                .rows
                .history
                .record(&row.id, sensitivity, self.palette.rows.now);
    }

    /// Shows in `window` the Undo toast for the step the palette just made, named as the
    /// history names it.
    fn edited(&mut self, host: &Host, window: WindowKey) -> bool {
        let graph = host.graph();
        if let Some(label) = graph.undo_label() {
            self.toasts.edited(window, label, graph.revision());
        }
        true
    }

    /// Runs the command row picked in `window`: the app's own here, a plugin's on the bus or in
    /// the shell.
    fn run_palette_action(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        action: &PaletteAction,
    ) -> bool {
        match run_palette_command(&mut self.windows, host, window, action) {
            Some(Ok(CommandRun::App)) => {
                // Only an app command's row runs the app's command.
                if let PaletteAction::RunAppCommand { command, .. } = action {
                    return self.run_command(host, window, command);
                }
                false
            }
            Some(Ok(CommandRun::Shell { redraw })) => {
                let effects = self.handle_shell_effects(host);
                redraw || effects
            }
            Some(Ok(CommandRun::Queued)) | None => false,
            Some(Err(error)) => {
                report(&format!("couldn't run the command: {error}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests;
