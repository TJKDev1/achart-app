//! The engine's command palette in AChart's windows (engine ADR 0075, #85).
//!
//! The app holds a [`PaletteLayer`] as it holds the trust screens: each window event goes to it
//! before [`Windows::input`](achart_desktop::Windows::input), and it draws on the host's layer
//! over the shell, the panels, the picker, Settings and the toasts, under the trust screens. The
//! keymap's `palette` and `palette.<scope>` commands open it, and so does a shell's
//! [`ShellEffect::OpenPalette`](achart_desktop::ShellEffect::OpenPalette).
//!
//! What the palette knows lives in memory only: its rows, its history and its providers' answers
//! go with the run. [`rows`] builds its symbols, settings and workspaces and runs their rows.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use achart_core::{ChartId, Settings, Timestamp};
use achart_desktop::{
    ChartWindow, CommandRun, DesktopError, History, Host, Keymap, LogicalSize, PaletteAction,
    PaletteAdd, PaletteAddError, PaletteAdded, PaletteContext, PaletteEffect, PaletteKeys,
    PaletteLayer, PaletteLayerResponse, PalettePlan, PaletteProviders, PaletteRow, PaletteSources,
    PlanSources, Platform, PrimaryModifier, ProvidersContext, ProvidersTick, QueryContext,
    ReservedAction, Scope, Sensitivity, Sources, ThemeFiles, WindowKey, Windows,
    run_palette_command,
};
use achart_draw::input::{
    Input, KeyEvent, KeyState, PointerAction, PointerEvent, TextEvent, TouchEvent, TouchPhase,
};
use achart_draw::text::Measure;
use achart_draw::theme::Theme;
use achart_draw::{Command, Rect};
use achart_host::palette::{PanePlace, PlanStep};
use achart_palette::{
    AppCommand, CatalogEntry, ChartNodeSnapshot, ChartSnapshot, CheckedStep, InputAlias, KeyEdit,
    KeyFeedback, SymbolQuote, SymbolSource, Workspace,
};

use self::intents::AppIntents;
use super::indicators::NO_INDICATORS;
use super::{AChart, PALETTE_PIN, WATCHLIST_REMOVE, installed_commands, shell_commands};
use crate::bundled::{self, Bundled, LINE, MOVING_AVERAGE, OSCILLATOR, RSI};
use crate::indicators::{self, Indicator};
use crate::installed;
use crate::picker::{Picker, is_source};
use crate::removal::{PRICES_COMMAND, REMOVED_COMMAND};
use crate::settings_ui::appearance::AppChoices;
use crate::settings_ui::catalog::indicator_name;
use crate::{charts, preferences, report, shell};

/// The file of an installed plugin's module in its folder, as `docs/ARCHITECTURE.md` §4 lays the
/// data folder out.
const MODULE_FILE: &str = "plugin.wasm";

/// The series that draws the columns of an added node of `plugin`: a line, or for RSI one with its
/// levels, unless the user removed that. With no plugin nothing is drawn, so any does.
fn series_for(host: &Host, plugin: Option<&str>) -> PaletteAdd<'static> {
    let has_oscillator = || host.settings_schemas().any(|(kind, _)| kind == OSCILLATOR);
    let has_levels = plugin == Some(RSI) && has_oscillator();
    PaletteAdd {
        series: if has_levels { OSCILLATOR } else { LINE },
    }
}

/// The plugin whose node `effect` adds or shows, if it's an Add's.
fn added_plugin(effect: &PaletteEffect) -> Option<&str> {
    match effect {
        PaletteEffect::Activate(PaletteAction::AddPlugin { plugin, .. })
        | PaletteEffect::UpdatePreview { plugin, .. }
        | PaletteEffect::PreviewRow { plugin, .. } => Some(plugin),
        PaletteEffect::Activate(_)
        | PaletteEffect::Rebind(_)
        | PaletteEffect::Close
        | PaletteEffect::QueryChanged { .. }
        | PaletteEffect::DisableSearchAsYouType { .. }
        | PaletteEffect::AbandonPreview
        | PaletteEffect::TogglePin { .. }
        | PaletteEffect::SymbolSearchChanged(_)
        | PaletteEffect::RunPlan { .. }
        | PaletteEffect::SubmitAsk { .. } => None,
    }
}

/// The plugin that every Add step of `steps` adds, if they add one alone. The engine draws a
/// whole plan's adds with one kind of series.
fn plan_plugin(steps: &[CheckedStep]) -> Option<&str> {
    let mut plugins = steps.iter().filter_map(|step| {
        if let PlanStep::Add { plugin, .. } = &step.step {
            Some(plugin.as_str())
        } else {
            None
        }
    });
    let first = plugins.next()?;
    plugins.all(|plugin| plugin == first).then_some(first)
}

/// What else traders type for the moving average.
const MOVING_AVERAGE_ALIASES: [&str; 1] = ["MA"];
/// The averages traders name by their type, each with the `type` it sets.
const MOVING_AVERAGE_TYPES: [(&str, &str); 2] = [("SMA", "sma"), ("EMA", "ema")];
/// What else finds RSI, by its whole name and by what it is.
const RSI_ALIASES: [&str; 1] = ["Relative strength index"];
const RSI_KEYWORDS: [&str; 3] = ["momentum", "oscillator", "overbought"];

/// The palette and what its rows are built from.
#[derive(Debug)]
pub(crate) struct AppPalette {
    /// The box on the host's layer of one window.
    pub(crate) layer: PaletteLayer,
    /// What the rows are built from.
    pub(crate) inputs: RowInputs,
    /// What an Ask answer's plan is checked against: the app's commands, the loaded compute
    /// plugins and the nodes of the chart the palette is over.
    pub(crate) plans: PlanSources,
    /// The graph's revision and the chart [`plans`](Self::plans) and the chart snapshot were
    /// taken at, or `None` before the first.
    taken_at: Option<(u64, Option<ChartId>)>,
    /// Whether the box changed since the windows last drew.
    redraw: bool,
    /// The graph's revision less the preview on it, while one is open: the layer's own counts the
    /// colours the app gives the preview's lines.
    pub(crate) under_preview: Option<u64>,
    /// How the last step went, until a preview whose node failed in it is taken back.
    pub(crate) stepped: Result<(), DesktopError>,
    /// The selected row before the latest event; if that event ran it, the history records it.
    picked: Option<PaletteRow>,
}

/// What the palette's rows are built from.
#[derive(Debug)]
pub(crate) struct RowInputs {
    /// The commands and the plugins an Add row adds.
    pub(crate) commands: PaletteSources,
    /// The search and Ask providers while the palette is open.
    pub(crate) providers: PaletteProviders,
    /// What the user picked lately, for Recent and the ranking.
    pub(crate) history: History,
    /// The chart the palette is over, which Ask may tell its provider about.
    pub(crate) chart: Option<ChartSnapshot>,
    /// The time of the latest step.
    pub(crate) now: Timestamp,
    /// The source picker's catalogs, without its screen, once the palette asked one.
    pub(crate) catalogs: Option<Picker>,
    /// The entries the catalogs listed for the query.
    pub(crate) symbols: Vec<CatalogEntry>,
    /// The quotes of the symbols that an open chart shows, from its bars.
    pub(crate) quotes: Vec<SymbolQuote>,
    /// The sources the symbols' tabs show, with their pins, as the source picker orders them.
    pub(crate) symbol_tabs: Vec<SymbolSource>,
    /// The workspaces a row opens.
    pub(crate) workspaces: Vec<Workspace>,
    /// The overlays a phrase lies on the theme or takes off, by their file names.
    pub(crate) overlays: Vec<String>,
    /// The indicators on the chart the palette is over, which a phrase takes off it.
    pub(crate) indicators: Vec<Indicator>,
    /// What tells that chart from the others in the window, if there are others.
    pub(crate) removals_from: Option<String>,
    /// The command that takes the chart's symbol off the watchlist, which only some texts find.
    unlist: Option<AppCommand>,
}

impl RowInputs {
    /// The sources the rows are built from.
    fn query_sources(&self) -> Sources<'_> {
        let sources = self.providers.sources(self.commands.sources());
        let chart = self.chart.as_ref();
        Sources {
            catalog_entries: &self.symbols,
            quotes: &self.quotes,
            symbol_tabs: &self.symbol_tabs,
            workspaces: &self.workspaces,
            chart_symbol: chart.map(|chart| chart.symbol.as_str()),
            chart_timeframe: chart.map(|chart| chart.timeframe.as_str()),
            chart_snapshot: chart,
            ..sources
        }
    }

    /// Runs `f` with what the rows are built from at `now`.
    fn query<R>(&self, now: Timestamp, f: impl FnOnce(&QueryContext<'_>) -> R) -> R {
        let sources = self.query_sources();
        let intents = AppIntents {
            sources: &sources,
            overlays: &self.overlays,
            indicators: &self.indicators,
            removals_from: self.removals_from.as_deref(),
        };
        f(&QueryContext {
            sources: &sources,
            intents: &intents,
            history: &self.history,
            now,
        })
    }
}

/// Runs `f` with what the palette's layer needs for an event or a frame: `inputs` at their
/// time, `keymap`, and the window's `theme` and `measure`.
fn palette_context<R>(
    inputs: &RowInputs,
    keymap: &Keymap,
    (theme, measure): (&Theme, &dyn Measure),
    f: impl FnOnce(&PaletteContext<'_>) -> R,
) -> R {
    inputs.query(inputs.now, |rows| {
        f(&PaletteContext {
            rows: *rows,
            keymap,
            theme,
            measure,
        })
    })
}

impl AppPalette {
    /// A closed palette.
    pub(crate) fn new() -> Self {
        Self {
            layer: PaletteLayer::new(),
            inputs: RowInputs {
                commands: PaletteSources::default(),
                providers: PaletteProviders::new(),
                history: History::new(),
                chart: None,
                now: Timestamp(0),
                catalogs: None,
                symbols: Vec::new(),
                quotes: Vec::new(),
                symbol_tabs: Vec::new(),
                workspaces: Vec::new(),
                overlays: Vec::new(),
                indicators: Vec::new(),
                removals_from: None,
                unlist: None,
            },
            plans: PlanSources::default(),
            taken_at: None,
            redraw: false,
            under_preview: None,
            stepped: Ok(()),
            picked: None,
        }
    }

    /// Whether the box changed since the last call.
    pub(crate) fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    /// Keeps the row selected now, which the next event may run.
    fn remember_selected(&mut self) {
        self.picked = self.layer.palette().selected_row().cloned();
    }
}

/// Takes back `layer`'s preview in `windows` before an edit that doesn't come from the palette
/// ([`AChart::before_outside_edit`]), reporting a failure. Returns whether the windows draw
/// again: there was a preview, or taking it back failed partway.
fn take_back_preview(layer: &mut PaletteLayer, windows: &mut Windows, host: &mut Host) -> bool {
    match layer.before_outside_edit(windows, host) {
        Ok(had) => had,
        Err(error) => {
            report(&format!(
                "couldn't take back the palette's preview: {error}"
            ));
            true
        }
    }
}

/// Where each plugin comes from, which orders the rows that rank the same.
struct Origins {
    /// The folder of the plugins the user installed.
    installed_folder: PathBuf,
    /// The bundled table, which says which plugins are bundled.
    table: Vec<Bundled>,
}

impl Origins {
    /// Whether `plugin` is bundled, and when it was installed: at 0 for a bundled one, so it sorts
    /// first, and for one the user installed when its folder was made, or else when its module
    /// last changed. One whose times can't be read sorts last.
    fn of(&self, plugin: &str) -> (bool, Timestamp) {
        if installed::is_bundled(plugin, &self.table) {
            return (true, Timestamp(0));
        }
        let folder = self.installed_folder.join(plugin);
        let created = fs::metadata(&folder).and_then(|metadata| metadata.created());
        let changed = || fs::metadata(folder.join(MODULE_FILE)).and_then(|m| m.modified());
        let installed = created
            .or_else(|_| changed())
            .ok()
            .and_then(nanos_since_epoch);
        (false, Timestamp(installed.unwrap_or(i64::MAX)))
    }
}

/// The overlays in `files`: the theme files that name no `base`, so lie on any theme, such as
/// Red up (`docs/DESIGN-SYSTEM.md` §1). A file that doesn't read isn't one.
fn overlays(files: &ThemeFiles) -> Vec<String> {
    files
        .list()
        .themes
        .into_iter()
        .filter(|listed| listed.file.as_ref().is_ok_and(|file| file.base.is_none()))
        .map(|listed| listed.name)
        .collect()
}

/// `time` in nanoseconds since 1970, if it's after it and fits.
fn nanos_since_epoch(time: SystemTime) -> Option<i64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_nanos()).ok()
}

/// The palette's rows from the commands `app` and of the plugins loaded in `host`, each
/// marked bundled or with when it was installed, as `origins` says.
fn palette_sources(
    host: &Host,
    app: &achart_host::Commands,
    keymap: &Keymap,
    origins: &Origins,
) -> PaletteSources {
    let mut sources = PaletteSources::commands(host, app, keymap, Platform::current());
    // The pin's chord works in the symbols' tabs; as a row it would have no tab to pin. The next
    // two tell the shell what is removed, and Restore rows say what to do about it. The last opens
    // the search on the rows that remove an indicator.
    sources.app_commands.retain(|command| {
        ![
            PALETTE_PIN,
            REMOVED_COMMAND,
            PRICES_COMMAND,
            indicators::REMOVE,
        ]
        .contains(&command.command.id.as_str())
    });
    for command in &mut sources.plugin_commands {
        (command.bundled, command.installed_at) = origins.of(&command.plugin_id);
    }
    for plugin in &mut sources.series_plugins {
        (plugin.bundled, plugin.installed_at) = origins.of(&plugin.plugin_id);
    }
    sources
        .add_plugins
        .retain(|plugin| !is_source(host, &plugin.plugin_id));
    for plugin in &mut sources.add_plugins {
        (plugin.bundled, plugin.installed_at) = origins.of(&plugin.plugin_id);
        if plugin.plugin_id == MOVING_AVERAGE {
            plugin.aliases = MOVING_AVERAGE_ALIASES.map(str::to_owned).to_vec();
            let types = MOVING_AVERAGE_TYPES.map(|(alias, value)| InputAlias {
                alias: alias.to_owned(),
                inputs: Settings::new().with("type", value),
            });
            plugin.input_aliases = types.into();
        } else if plugin.plugin_id == RSI {
            plugin.aliases = RSI_ALIASES.map(str::to_owned).to_vec();
            plugin.keywords = RSI_KEYWORDS.map(str::to_owned).to_vec();
            // Its values run from 0 to 100, so over the price it would be a flat line at the foot.
            plugin.default_place = PanePlace::New;
        }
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
/// plannable, so the checks refuse such a step before it runs, and this refuses any that gets
/// here.
fn run_plan_command(
    _: &mut Windows,
    _: &mut Host,
    command: &str,
    _: Option<&Settings>,
) -> Result<(), String> {
    Err(format!("{command} can't run in a plan"))
}

/// Whether `input`, which the palette left to the window, can edit there: a key going down or
/// repeating, which can run a command, open a menu or edit a screen; or a button or finger going
/// down or up, which can press a control. A move, the wheel, a key coming up and the reserved
/// Inspect chord edit nothing.
fn can_edit(input: &Input) -> bool {
    if let Input::Key(key) = input
        && is_inspect_chord(key)
    {
        return false;
    }
    matches!(
        input,
        Input::Key(KeyEvent {
            state: KeyState::Pressed | KeyState::Repeated,
            ..
        }) | Input::Pointer(PointerEvent {
            action: PointerAction::Pressed(_) | PointerAction::Released(_),
            ..
        }) | Input::Touch(TouchEvent {
            phase: TouchPhase::Started | TouchPhase::Ended | TouchPhase::Cancelled,
            ..
        })
    )
}

/// Whether `key` is the chord the windows reserve for keyboard Inspect, which edits nothing.
fn is_inspect_chord(key: &KeyEvent) -> bool {
    shell::reserved_chords().matches(key, PrimaryModifier::of_this_platform())
        == Some(ReservedAction::Inspect)
}

/// Whether text the input method sent a window the palette isn't in can edit there. A window
/// gaining or losing the keyboard, as when the user clicks into the palette's, edits nothing.
fn text_can_edit(event: &TextEvent) -> bool {
    !matches!(event, TextEvent::FocusGained | TextEvent::FocusLost)
}

impl AChart {
    /// Where each plugin comes from: the bundled table, and the installed plugins' folder.
    fn origins(&self) -> Origins {
        Origins {
            installed_folder: installed::folder_in(&self.data).folder().to_path_buf(),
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
        // The picker and the palette's symbols run the same catalogs.
        self.close_picker(host);
        self.notices.end_passing(window, NO_INDICATORS);
        self.follow_catalogs(host, window);
        let origins = self.origins();
        self.app_choices = AppChoices::read(host, &self.theme_files);
        self.refresh_palette_sources(host, window, &origins);
        // Settings is also a window reservation, so removing its binding would have no effect.
        self.palette
            .layer
            .palette_mut()
            .set_locked_commands(vec![super::SETTINGS_CMD.into()]);
        self.palette.inputs.workspaces = self.palette_workspaces();
        self.palette.inputs.overlays = overlays(&self.theme_files);
        self.palette.inputs.symbol_tabs = self.palette_symbol_tabs(host, window);
        for (plugin, error) in self.palette.inputs.providers.open(host) {
            report(&format!("{plugin} didn't start for the palette: {error}"));
        }
        mark_providers(&mut self.palette.inputs.providers, &origins);
        self.palette.taken_at = None;
        let _new = self.follow_chart(host, window);
        let inputs = &self.palette.inputs;
        let layer = &mut self.palette.layer;
        let effects = inputs.query(inputs.now, |rows| layer.open(window, scope, anchor, rows));
        self.apply_palette_effects(host, window, effects);
        if scope == Some(Scope::Symbols) {
            // The box opens on the symbols, with no query that would ask the catalogs.
            self.ask_catalogs(host, window, scope, "");
        }
        true
    }

    fn refresh_palette_sources(&mut self, host: &Host, window: WindowKey, origins: &Origins) {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        let mut sources = palette_sources(host, &self.user_commands(host), &self.keymap, origins);
        rows::add_settings(&mut sources, host, &self.app_choices, chart);
        rows::choose_add_columns(&mut sources, host, chart);
        let unlists = |listed: &mut AppCommand| listed.command.id == WATCHLIST_REMOVE;
        self.palette.inputs.unlist = sources.app_commands.extract_if(.., unlists).next();
        self.palette.inputs.commands = sources;
        self.list_removals(host, window);
        self.offer_removals();
    }

    /// Lists the indicators that a phrase in `window` can take off the chart it focuses.
    fn list_removals(&mut self, host: &Host, window: WindowKey) {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        let inputs = &mut self.palette.inputs;
        inputs.indicators = chart.map_or_else(Vec::new, |chart| indicators::on(host, chart));
        inputs.removals_from =
            chart.and_then(|chart| charts::name_among(host, &self.windows, window, chart));
    }

    /// Gives the search the commands that remove what [`list_removals`](Self::list_removals)
    /// listed while its text starts as a phrase for it, and takes them away otherwise. Returns
    /// whether that changed them.
    ///
    /// A phrase can only run a command the search has, and the search also matches each command it
    /// has with the text and lists them all in `>`. So they come this late, and nothing in their
    /// ids or titles matches a text: the only rows are the phrase's. TJKDev1/achartengine#1076 is
    /// for a command that only a phrase runs, which would need none of this.
    ///
    /// The command that takes the chart's symbol off the watchlist comes with them, and with a text
    /// that names the watchlist. Otherwise its title, which starts with `Re`, would be the row Enter
    /// runs for `r` and `re`.
    fn offer_removals(&mut self) -> bool {
        let query = self.palette.layer.palette().query();
        let offers = self.palette.layer.is_open() && intents::starts_removal(query);
        let inputs = &mut self.palette.inputs;
        let one_by_one = inputs.indicators.iter().map(Indicator::command);
        let wanted: Vec<String> = one_by_one
            .chain([indicators::REMOVE_LISTED.to_owned()])
            .filter(|_| offers)
            .collect();
        let names_watchlist = query.to_lowercase().contains("watch");
        let unlist = inputs.unlist.clone().filter(|_| offers || names_watchlist);
        let (old, mut commands): (Vec<_>, Vec<_>) =
            std::mem::take(&mut inputs.commands.app_commands)
                .into_iter()
                .partition(|listed| {
                    let id = &listed.command.id;
                    id.starts_with(indicators::REMOVE_LISTED) || id == WATCHLIST_REMOVE
                });
        let new = wanted
            .iter()
            .chain(unlist.iter().map(|listed| &listed.command.id));
        let changed = !old.iter().map(|listed| &listed.command.id).eq(new);
        commands.extend(wanted.into_iter().map(|id| AppCommand {
            command: achart_host::Command::new(id.clone(), id),
            shortcut: None,
            toggled_on: None,
        }));
        commands.extend(unlist);
        inputs.commands.app_commands = commands;
        changed
    }

    /// Builds the open palette's rows again from what it has now.
    fn refresh_rows(&mut self) {
        let inputs = &self.palette.inputs;
        let palette = self.palette.layer.palette_mut();
        inputs.query(inputs.now, |rows| palette.refresh(rows));
    }

    /// Keys owns conflict, save and Undo feedback. Publish the new bindings before the next key.
    pub(super) fn rebind(&mut self, host: &mut Host, window: WindowKey, edit: &KeyEdit) {
        let app = self.user_commands(host);
        let keys = PaletteKeys {
            app: &app,
            plugins: &host.bus().commands(),
            reserved: &shell::reserved_chords(),
            platform: Platform::current(),
        };
        let layer = &mut self.palette.layer;
        let result = preferences::of_mut(host).and_then(|prefs| {
            let before = prefs.keys().clone();
            let map = layer.apply_rebind(edit, &keys, prefs)?;
            // A concurrent edit can reload preferences without saving our change.
            Ok(map.or_else(|| {
                (prefs.keys() != &before).then(|| Keymap::new(&app, keys.plugins, prefs.keys()))
            }))
        });
        match result {
            Ok(Some(map)) => {
                self.keymap = map;
                host.shell_installed(
                    &shell_commands(host),
                    &self.keymap,
                    shell::RESERVED_COMMANDS,
                );
                self.refresh_palette_sources(host, window, &self.origins());
            }
            Ok(None) => {}
            Err(error) => {
                layer
                    .palette_mut()
                    .key_feedback(KeyFeedback::Refused("Could not save keys".into()));
                report(&format!("couldn't save keys: {error}"));
            }
        }
    }

    /// Takes the chart `window` focuses as the one the palette is over, for Ask and plans, if
    /// the graph or the chart changed since it last did. Returns whether it did.
    fn follow_chart(&mut self, host: &Host, window: WindowKey) -> bool {
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        // A preview's node is gone once a question about the chart is sent, so it isn't taken.
        let now = Some((self.content_revision(host), chart));
        if self.palette.taken_at == now {
            return false;
        }
        self.palette.taken_at = now;
        self.palette.inputs.chart = chart_snapshot(host, &self.windows, window);
        self.palette.plans = PlanSources::gather(host, &installed_commands(host), chart);
        true
    }

    /// Closes the palette if it's open, taking back its preview. A trust screen opening
    /// ([`open_trust_manager`](Self::open_trust_manager), the picker's Review), a workspace
    /// switch, duplicate or new workspace, and the palette's window closing call it.
    pub(crate) fn close_palette(&mut self, host: &mut Host) {
        let Some(window) = self.palette.layer.window() else {
            return;
        };
        let effects = self.palette.layer.close();
        self.apply_palette_effects(host, window, effects);
    }

    /// Takes back the palette's preview before an edit that doesn't come from the palette, so
    /// the edit doesn't join the preview's undo group (engine ADR 0075). Its callers:
    ///
    /// - [`route_to_palette`](Self::route_to_palette) and
    ///   [`route_text_to_palette`](Self::route_text_to_palette), for input the palette leaves to
    ///   a window, which can reach the keymap, a menu, the picker, Settings or a toast;
    /// - [`receive`](Self::receive), before linked charts take a symbol;
    /// - [`handle_shell_effects`](Self::handle_shell_effects), before the shell's effects apply;
    /// - `close_requested`, before a window other than the palette's closes;
    /// - [`with_kept`](Self::with_kept), and a removal or restore of a bundled plugin, before they
    ///   load or unload plugins;
    /// - [`prepare_save`](Self::prepare_save), before each save.
    pub(crate) fn before_outside_edit(&mut self, host: &mut Host) {
        take_back_preview(&mut self.palette.layer, &mut self.windows, host);
    }

    /// Takes the palette's preview back if its node failed in the last step, and leaves the box
    /// open.
    pub(super) fn drop_failed_preview(&mut self, host: &mut Host) {
        let stepped = std::mem::replace(&mut self.palette.stepped, Ok(()));
        let layer = &mut self.palette.layer;
        match layer.after_step(&mut self.windows, host, &stepped) {
            Ok(true) => self.palette.redraw = true,
            Ok(false) => {}
            Err(error) => report(&format!("couldn't take back a failed preview: {error}")),
        }
    }

    /// Applies the crosshairs and linked symbols the bus delivered. Before the first symbol that
    /// changes a chart, the hook takes back the palette's preview. Returns whether the windows
    /// draw again, counting a preview taken back, which [`Windows::receive`]'s answer leaves out.
    pub(super) fn receive(&mut self, host: &mut Host) -> bool {
        let layer = &mut self.palette.layer;
        let mut took_back = false;
        let (changed, _symbols) = self.windows.receive(host, &mut |windows, host| {
            took_back = take_back_preview(layer, windows, host);
        });
        changed || took_back
    }

    /// Gives `input` in `window` to the palette. Returns whether the windows draw again if the
    /// palette took it. Otherwise it goes on to the window, so the palette's preview is taken
    /// back first if the input can edit there, and returns `None`.
    pub(super) fn route_to_palette(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        input: &Input,
    ) -> Option<bool> {
        self.palette.remember_selected();
        let theme = self.windows.theme(window).unwrap_or(&self.theme);
        let layer = &mut self.palette.layer;
        let response = palette_context(
            &self.palette.inputs,
            &self.keymap,
            (theme, host.measurer()),
            |context| layer.input(window, input, context),
        );
        let taken = self.apply_palette_response(host, window, response);
        if taken.is_none() && can_edit(input) {
            self.before_outside_edit(host);
        }
        taken
    }

    /// Gives text the input method sent `window` to the palette, as
    /// [`route_to_palette`](Self::route_to_palette) does input.
    pub(super) fn route_text_to_palette(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        event: &TextEvent,
    ) -> Option<bool> {
        self.palette.remember_selected();
        let theme = self.windows.theme(window).unwrap_or(&self.theme);
        let layer = &mut self.palette.layer;
        let response = palette_context(
            &self.palette.inputs,
            &self.keymap,
            (theme, host.measurer()),
            |context| layer.text(window, event, context),
        );
        let taken = self.apply_palette_response(host, window, response);
        if taken.is_none() && text_can_edit(event) {
            self.before_outside_edit(host);
        }
        taken
    }

    /// Carries out what the palette did with an event in `window`, and returns whether the
    /// windows draw again if it took the event.
    fn apply_palette_response(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        response: PaletteLayerResponse,
    ) -> Option<bool> {
        if !response.used {
            return None;
        }
        if self.offer_removals() {
            self.refresh_rows();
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
        let theme = self.windows.theme(window).unwrap_or(&self.theme);
        let layer = &mut self.palette.layer;
        palette_context(
            &self.palette.inputs,
            &self.keymap,
            (theme, host.measurer()),
            |context| layer.draw(window, size, context),
        )
        .map(|frame| frame.commands)
        .unwrap_or_default()
    }

    /// Runs the palette at the step at `now` while it's open: follows the chart it's over, runs
    /// the Enter that waits for catalogs, and ticks the providers with the chart and the plan
    /// sources, so their answers reach the rows and Ask's card.
    pub(super) fn step_palette(&mut self, host: &mut Host, now: Timestamp) {
        self.palette.inputs.now = now;
        let Some(window) = self.palette.layer.window() else {
            return;
        };
        if self.follow_chart(host, window) {
            // A row that ran may have left the box open, and an undo reaches it too.
            self.list_removals(host, window);
            let changed = self.offer_removals();
            if changed || intents::starts_removal(self.palette.layer.palette().query()) {
                self.refresh_rows();
                self.palette.redraw = true;
            }
        }
        self.palette.remember_selected();
        let layer = &mut self.palette.layer;
        let waited = self.palette.inputs.query(now, |rows| layer.tick(rows));
        let listed = self.take_symbols(host, window, now);
        let tick = self.palette.inputs.providers.tick(
            host,
            self.palette.layer.palette_mut(),
            &self.palette.plans,
            now,
        );
        if tick.refresh {
            let palette = self.palette.layer.palette_mut();
            self.palette.inputs.query(now, |rows| palette.refresh(rows));
        }
        // The layer draws again whenever the wait ran its Enter.
        self.palette.redraw |= tick != ProvidersTick::default() || waited.redraw || listed;
        self.apply_palette_effects(host, window, waited.effects);
    }

    /// Steps the palette's catalogs at `now` and takes what they listed into its rows, keeping
    /// the row the user moved to. A catalog that answered may end the Enter that waited for it,
    /// whose row then runs. Returns whether the rows changed.
    fn take_symbols(&mut self, host: &mut Host, window: WindowKey, now: Timestamp) -> bool {
        let rows::Stepped { changed, answered } = self.step_catalogs(host, now);
        if !changed {
            return false;
        }
        let inputs = &self.palette.inputs;
        let palette = self.palette.layer.palette_mut();
        let mut effects = Vec::new();
        inputs.query(now, |rows| {
            palette.refresh(rows);
            for plugin in &answered {
                effects.extend(palette.catalog_answered(plugin, rows));
            }
        });
        self.apply_palette_effects(host, window, effects);
        true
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
        if let PaletteEffect::Rebind(edit) = effect {
            self.rebind(host, window, edit);
            return true;
        }
        self.catalog_effect(host, window, effect);
        if let Some(redraw) = self.provider_effect(host, effect) {
            return redraw;
        }
        if let Some(redraw) = self.add_effect(host, window, effect) {
            return redraw;
        }
        if let Some(redraw) = self.plan_effect(host, window, effect) {
            return redraw;
        }
        if let PaletteEffect::Activate(action) = effect {
            self.record_pick(action);
            return self.run_palette_action(host, window, action);
        }
        false
    }

    /// Asks the catalogs for a changed query, or stops them when the palette closes. The
    /// providers take both effects too, so this leaves them to
    /// [`provider_effect`](Self::provider_effect).
    fn catalog_effect(&mut self, host: &mut Host, window: WindowKey, effect: &PaletteEffect) {
        match effect {
            PaletteEffect::QueryChanged { scope, query } => {
                self.ask_catalogs(host, window, *scope, query);
            }
            PaletteEffect::Close => self.close_catalogs(host),
            // The tab is the palette's own; this asks the catalogs it reaches again.
            PaletteEffect::SymbolSearchChanged(_) => {
                let palette = self.palette.layer.palette();
                let (scope, query) = (palette.scope(), palette.query().to_owned());
                self.ask_catalogs(host, window, scope, &query);
            }
            PaletteEffect::TogglePin { plugin } => self.toggle_palette_pin(host, window, plugin),
            PaletteEffect::Activate(_)
            | PaletteEffect::Rebind(_)
            | PaletteEffect::DisableSearchAsYouType { .. }
            | PaletteEffect::UpdatePreview { .. }
            | PaletteEffect::PreviewRow { .. }
            | PaletteEffect::AbandonPreview
            | PaletteEffect::RunPlan { .. }
            | PaletteEffect::SubmitAsk { .. } => {}
        }
    }

    /// Gives `effect` to the providers: a changed query, a provider's row, a question, Turn off,
    /// or the palette closing. Returns `None` if it's none of those. The providers' rows and
    /// Ask's card draw at the next step, so the windows don't draw now.
    fn provider_effect(&mut self, host: &mut Host, effect: &PaletteEffect) -> Option<bool> {
        let context = ProvidersContext {
            host,
            chart: self.palette.inputs.chart.as_ref(),
            now: self.palette.inputs.now,
        };
        match self.palette.inputs.providers.apply(effect, context) {
            Ok(true) => Some(false),
            Ok(false) => None,
            Err(error) => {
                report(&format!("couldn't save the palette's choice: {error}"));
                Some(false)
            }
        }
    }

    /// Applies `effect` if it's an Add's: a preview, the add itself, or the preview taken back.
    /// An add shows its Undo toast in `window`. Returns `None` for any other effect.
    fn add_effect(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        effect: &PaletteEffect,
    ) -> Option<bool> {
        let added = if let PaletteEffect::Activate(PaletteAction::AddPlugin {
            plugin,
            inputs,
            ..
        }) = effect
        {
            self.commit_add(host, effect, (plugin, inputs))?
        } else {
            self.apply_styled_add(host, effect)?
        };
        Some(match added {
            Ok(PaletteAdded::Added(_)) => self.show_undo_toast(host, window),
            Ok(PaletteAdded::Previewed(_) | PaletteAdded::Abandoned) => true,
            // Its plugin could reach outside the graph, or the chart can't take it, so the row
            // shows nothing until picked.
            Ok(PaletteAdded::NotPreviewed) => false,
            Err(error) => {
                report(&format!("couldn't add from the palette: {error}"));
                true
            }
        })
    }

    /// Adds the node of `effect`, an Add of `plugin` with `inputs`, with its lines' colours, as one
    /// undo step named after it, such as `EMA 20 added`.
    ///
    /// The engine named the step of what already shows, and a step keeps its name. So that goes
    /// first, and the add makes a step of its own.
    fn commit_add(
        &mut self,
        host: &mut Host,
        effect: &PaletteEffect,
        (plugin, inputs): (&str, &Settings),
    ) -> Option<Result<PaletteAdded, PaletteAddError>> {
        if let Some(Err(error)) = self.apply_styled_add(host, &PaletteEffect::AbandonPreview) {
            return Some(Err(error));
        }
        let name = indicator_name(host, plugin, inputs);
        host.graph_mut()
            .begin_group_with_label(format!("{name} added"));
        let added = self.apply_styled_add(host, effect);
        host.graph_mut().end_group();
        added
    }

    /// Applies `effect` if it's an Add's, and gives the lines it added their colours
    /// ([`series_style`]).
    ///
    /// A preview leaves its undo group open, so the colours land in it. An add with no preview
    /// closes its own, so the caller opens one around this call, or the colours would be a step
    /// of their own. An add that commits a preview needs none: its lines got their colours when
    /// the preview showed them, and nothing is left to set.
    fn apply_styled_add(
        &mut self,
        host: &mut Host,
        effect: &PaletteEffect,
    ) -> Option<Result<PaletteAdded, PaletteAddError>> {
        let before = self.content_revision(host);
        let series = series_for(host, added_plugin(effect));
        let applied = self
            .palette
            .layer
            .apply_add(&mut self.windows, host, effect, &series)?;
        if let Ok(PaletteAdded::Previewed(added) | PaletteAdded::Added(added)) = &applied {
            series_style::style(host, added.placement.chart, &added.series);
        }
        let shows = self.palette.layer.is_previewing();
        self.palette.under_preview = shows.then_some(before);
        Some(applied)
    }

    /// Runs `effect` if it's a plan, as one undo step whose Undo toast shows in `window`.
    /// Returns `None` for any other effect.
    fn plan_effect(
        &mut self,
        host: &mut Host,
        window: WindowKey,
        effect: &PaletteEffect,
    ) -> Option<bool> {
        let PaletteEffect::RunPlan { undo_title, steps } = effect else {
            return None;
        };
        let app = installed_commands(host);
        let mut run = run_plan_command;
        let mut plan = PalettePlan {
            add: series_for(host, plan_plugin(steps)),
            app: &app,
            run_app_command: &mut run,
        };
        // The plan takes an open preview back, which this group would otherwise land in.
        self.before_outside_edit(host);
        let chart = self.windows.window(window).and_then(ChartWindow::focus);
        let before = chart.map(|chart| series_style::series_on(host, chart));
        let timeframes = charts::timeframes(host);
        host.graph_mut().begin_group_with_label(undo_title.as_str());
        let ran = self
            .palette
            .layer
            .apply_plan(&mut self.windows, host, effect, &mut plan);
        if let (Some(chart), Some(before), Some(Ok(_))) = (chart, before, &ran) {
            let mut added = series_style::series_on(host, chart);
            added.retain(|id| !before.contains(id));
            series_style::style(host, chart, &added);
            // A Set step can name a column that the node's source lacks.
            charts::feed_readers(host, chart, None);
        }
        if let Some(Ok(_)) = &ran
            && let Err(error) = charts::name_changed(host, &timeframes)
        {
            report(&error);
        }
        host.graph_mut().end_group();
        // A failed plan's take-back gives back the app edits that aren't the windows'; the app
        // makes none of its own, so there's nothing more to apply.
        Some(match ran? {
            Ok(_) => self.show_undo_toast(host, window),
            Err(error) => {
                report(&format!("the plan didn't run: {error}"));
                true
            }
        })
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
        // Whether the history changed doesn't matter: a row it may not keep just isn't kept.
        let _recorded =
            self.palette
                .inputs
                .history
                .record(&row.id, sensitivity, self.palette.inputs.now);
    }

    /// Shows in `window` the Undo toast for the step the palette just made, named as the
    /// history names it.
    pub(super) fn show_undo_toast(&mut self, host: &Host, window: WindowKey) -> bool {
        let graph = host.graph();
        if let Some(label) = graph.undo_label() {
            self.toasts
                .edited(window, label, self.content_revision(host));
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
        if let Some(redraw) = self.run_row_action(host, window, action) {
            return redraw;
        }
        let ran = self.keep_closed(host, |app, host| {
            run_palette_command(&mut app.windows, host, window, action)
        });
        match ran {
            Some(Ok(CommandRun::App)) => {
                // Only an app command's row runs the app's command.
                let PaletteAction::RunAppCommand { command, .. } = action else {
                    return false;
                };
                if let Some(which) = command.strip_prefix(indicators::REMOVE_LISTED) {
                    self.remove_listed(host, window, which)
                } else {
                    self.run_command(host, window, command)
                }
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

mod intents;
mod quotes;
mod rows;
pub(crate) mod series_style;
#[cfg(test)]
mod tests;
