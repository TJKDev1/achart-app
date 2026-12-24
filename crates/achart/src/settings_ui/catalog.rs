//! Settings catalog, changed-value inspection, chart reset planning and "Why this value?"
//! provenance (`docs/SETTINGS.md` §5, §6, §7; #16).
//!
//! Reads only [`crate::SETTINGS`] for the app's own settings, so internal app state in
//! `preferences.toml` such as `picker.pinned` never appears in Settings, Search or Changed.

use std::collections::BTreeSet;

use achart_core::{ChartId, ColumnType, NodeId, Owner, Schema, Setting, Settings};
use achart_desktop::{
    Host, LayerTarget, OVERLAYS_SETTING, Preferences, PresetId, Subject, TargetScope, Variant,
    colour_label,
};
use achart_host::settings_schema::{
    Field, FieldKind, Preset, SettingsSchema, ToSchema, same_setting,
};
use achart_host::{LayerValues, Resolved, SettingsCodec as _};

use super::EditTarget;
use super::appearance::{AppChoices, app_fields, overlays_on};
use super::search::Destination;
use crate::app::palette::series_style::is_given_pair;
use crate::bundled::{MOVING_AVERAGE, RSI};
use crate::charts::bars_of;

/// A chart series or node that declares a settings schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChartSubject {
    /// The graph subject edited through [`Host::settings_form`].
    pub(crate) subject: Subject,
    /// The plugin id that defines its schema.
    pub(crate) plugin: String,
    /// User-facing display name (never a raw plugin id).
    pub(crate) name: String,
}

/// Which charts a changed value applies to, which Changed filters by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangedIn {
    /// A setting outside any chart.
    App,
    ThisChart,
    /// Your defaults, or a rule for a symbol or timeframe, which reach other charts too.
    AllCharts,
}

/// One changed setting (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChangedRow {
    /// The field's user-facing label.
    pub(crate) label: String,
    /// The value set, with its unit.
    pub(crate) value: String,
    /// The plugin's default, with its unit.
    pub(crate) default: String,
    /// Where it is set, such as `BTC charts`.
    pub(crate) place: String,
    pub(crate) applies: ChangedIn,
    /// What its Reset button clears, or `None` for a preset's value, which can't be edited.
    pub(crate) reset: Option<EditTarget>,
}

/// The changed settings of one page, such as Candles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChangedGroup {
    pub(crate) name: String,
    /// The page that has them. Two averages can have one name.
    pub(crate) page: Destination,
    pub(crate) rows: Vec<ChangedRow>,
}

/// Every changed setting, by the page that has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChangedGroups(pub(crate) Vec<ChangedGroup>);

impl ChangedGroups {
    /// How many settings changed.
    #[must_use]
    pub(crate) fn total(&self) -> usize {
        self.0.iter().map(|group| group.rows.len()).sum()
    }

    /// Only the settings that apply to `wanted`, less the groups left with none.
    #[must_use]
    pub(crate) fn only(mut self, wanted: ChangedIn) -> Self {
        for group in &mut self.0 {
            group.rows.retain(|row| row.applies == wanted);
        }
        self.0.retain(|group| !group.rows.is_empty());
        self
    }

    /// Whether a changed value is set in one of `layers`.
    pub(crate) fn any_in(&self, layers: &[LayerTarget]) -> bool {
        let mut rows = self.0.iter().flat_map(|group| &group.rows);
        rows.any(|row| match &row.reset {
            Some(EditTarget::Layer { target, .. }) => layers.contains(target),
            Some(EditTarget::App { .. } | EditTarget::Plugin { .. }) | None => false,
        })
    }

    /// Whether your defaults for `plugin` are listed with `field` set to `value`.
    fn has(&self, plugin: &str, field: &str, value: &str) -> bool {
        let reset = EditTarget::Plugin {
            plugin: plugin.to_owned(),
            field: field.to_owned(),
        };
        let mut rows = self.0.iter().flat_map(|group| &group.rows);
        rows.any(|row| row.reset.as_ref() == Some(&reset) && row.value == value)
    }

    /// Adds `row` to the group of `page`, called `name`.
    fn add(&mut self, name: &str, page: &Destination, row: ChangedRow) {
        let mut groups = self.0.iter_mut();
        if let Some(group) = groups.find(|group| group.page == *page) {
            group.rows.push(row);
        } else {
            self.0.push(ChangedGroup {
                name: name.to_owned(),
                page: page.clone(),
                rows: vec![row],
            });
        }
    }
}

/// What "Reset chart" removes (`docs/SETTINGS.md` §6): chart, object and applicable symbol or
/// timeframe rules, plus the user-facing names of any shared rules that also reach other charts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChartResetPlan {
    pub(crate) targets: Vec<LayerTarget>,
    /// Labels of symbol or timeframe rules reset alongside chart-local layers (for example
    /// `"BTC charts"`), named in the confirmation toast.
    pub(crate) shared_rules: Vec<String>,
}

/// A value a field has at one level of its "Why this value?" stack (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WhySource {
    /// Where it is set in the user's words, or `Default`.
    pub(crate) place: String,
    /// The value, with its unit.
    pub(crate) value: String,
    /// What Reset clears, or `None` for the default and a preset's value.
    pub(crate) reset: Option<EditTarget>,
}

/// One field's value and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WhyEntry {
    /// The field's name in its schema.
    pub(crate) field: String,
    pub(crate) label: String,
    /// The value that applies.
    pub(crate) winner: WhySource,
    /// The values it covers, the next to apply first.
    pub(crate) covered: Vec<WhySource>,
}

/// Looks up the settings schema of loaded plugin `plugin_id`, node or series.
#[must_use]
pub(crate) fn plugin_schema<'h>(host: &'h Host, plugin_id: &str) -> Option<&'h SettingsSchema> {
    host.settings_schemas()
        .find(|&(id, _)| id == plugin_id)
        .map(|(_, schema)| schema)
}

/// Returns `values[field]` when it differs from `field`'s default.
#[must_use]
pub(crate) fn changed_value<'v>(field: &Field, values: &'v Settings) -> Option<&'v Setting> {
    values
        .get(&field.name)
        .filter(|value| !same_setting(value, &field.default_value()))
}

/// Returns `values[field]`, or `field`'s default when missing.
#[must_use]
pub(crate) fn value_or_default(field: &Field, values: &Settings) -> Setting {
    values
        .get(&field.name)
        .cloned()
        .unwrap_or_else(|| field.default_value())
}

/// Human-readable display name for `plugin_id` (`docs/SETTINGS.md` §1: names, never ids).
///
/// Uses the manifest's declared display name when present, also for a plugin the user removed, or
/// formats the final dot segment in sentence case (for example `"chart.candles"` -> `"Candles"`).
#[must_use]
pub(crate) fn display_name(host: &Host, plugin_id: &str) -> String {
    if let Some(name) = host
        .manifest(plugin_id)
        .and_then(|manifest| manifest.name.as_deref())
    {
        return name.to_owned();
    }
    let removed = host.removed_plugins().get(plugin_id);
    removed.cloned().unwrap_or_else(|| humanize_id(plugin_id))
}

/// Human-readable title for `subject`, or `"Settings"` if it is no longer in the graph. A chart
/// often has several of an indicator, so each goes by its name and length, such as `EMA 20` or
/// `RSI 14`, and the line that draws it as `EMA 20 line`.
#[must_use]
pub(crate) fn subject_title(host: &Host, subject: Subject) -> String {
    let indicator = match subject {
        Subject::Node(node) => indicator_title(host, node),
        Subject::Series(series) => host
            .graph()
            .series(series)
            .and_then(|series| indicator_title(host, series.inputs.first()?.node))
            .map(|indicator| format!("{indicator} line")),
    };
    indicator
        .or_else(|| subject_plugin(host, subject).map(|id| display_name(host, &id)))
        .unwrap_or_else(|| "Settings".to_owned())
}

/// The short name of `node`, or `None` if it isn't an indicator with a length.
fn indicator_title(host: &Host, node: NodeId) -> Option<String> {
    let description = host.graph().description(node)?;
    let settings = Settings::decode(&description.settings).ok()?;
    with_length(host, &description.kind, &settings)
}

/// What an indicator of `plugin` with `settings` goes by, such as `EMA 20` or `RSI 14`, or the
/// plugin's name if it has no length.
pub(crate) fn indicator_name(host: &Host, plugin: &str, settings: &Settings) -> String {
    with_length(host, plugin, settings).unwrap_or_else(|| display_name(host, plugin))
}

/// The short name and the length of a moving average or an RSI with `settings`, or `None` for
/// another plugin. An average goes by its type. The chart's legend writes RSI's the same way, and
/// an average's once engine #943 is in.
fn with_length(host: &Host, plugin: &str, settings: &Settings) -> Option<String> {
    let name = match plugin {
        MOVING_AVERAGE => {
            let schema = plugin_schema(host, MOVING_AVERAGE);
            match schema.and_then(|schema| schema.field("type")) {
                Some(kind) => format_setting(kind, settings.get("type")?),
                // The user removed the plugin. Its types are abbreviations, such as `ema`.
                None => settings.str("type").ok()?.to_uppercase(),
            }
        }
        RSI => display_name(host, RSI),
        _ => return None,
    };
    Some(format!("{name} {}", settings.int("length").ok()?))
}

/// The schema of what `subject` reads first, whose columns a column setting can name. A node
/// nothing feeds gets the bars of its chart, which feed it once its column is one of theirs.
pub(crate) fn input_schema(host: &Host, subject: Subject) -> Option<&Schema> {
    let graph = host.graph();
    let output = match subject {
        Subject::Node(node) => {
            let wires = graph.connections(node);
            let feeding = wires.iter().find(|wire| wire.to == node.input(0));
            feeding.map(|wire| wire.from).or_else(|| {
                graph.inputs(node)?.first()?;
                match graph.owner(node)? {
                    Owner::Chart(chart) => bars_of(graph, chart),
                    Owner::Window(_) | Owner::Node(_) => None,
                }
            })
        }
        Subject::Series(series) => graph.series(series)?.inputs.first().copied(),
    };
    graph.output_schema(output?)
}

/// The schema of the bars `chart` draws, whose columns your defaults for a plugin can name.
pub(crate) fn bars_schema(host: &Host, chart: Option<ChartId>) -> Option<&Schema> {
    let graph = host.graph();
    graph.output_schema(bars_of(graph, chart?)?)
}

/// Converts a plugin id without a manifest display name into a readable sentence-case name.
pub(crate) fn humanize_id(plugin_id: &str) -> String {
    let tail = plugin_id.rsplit('.').next().unwrap_or(plugin_id);
    let spaced = tail.replace(['-', '_'], " ");
    sentence_case(&spaced)
}

/// User-facing label for `target` without engine jargon (`docs/SETTINGS.md` §5, §11).
///
/// When `has_chart` is true, a node or series layer is labelled `"This item"` so it stays distinct
/// from the chart-wide `"This chart"` layer in the same dropdown.
#[must_use]
pub(crate) fn scope_label(target: &LayerTarget, has_chart: bool) -> String {
    let base = match target.scope {
        TargetScope::Defaults => return defaults_label(&target.variant),
        TargetScope::Workspace => "Workspace",
        TargetScope::Preset(_, ref id) => {
            let name = match id.as_ref() {
                PresetId::BuiltIn(name) | PresetId::User(name) => name,
            };
            return preset_label(name, &[]);
        }
        TargetScope::Window(_) => "This window",
        TargetScope::Chart(_) => "This chart",
        TargetScope::Node(_) | TargetScope::Series(_) => {
            if has_chart {
                "This item"
            } else {
                "This chart"
            }
        }
    };
    match &target.variant {
        Variant::All => base.to_owned(),
        Variant::Symbol(symbol) => format!("{base}, {symbol}"),
        Variant::Timeframe(timeframe) => format!("{base}, {timeframe}"),
        Variant::Both { symbol, timeframe } => format!("{base}, {symbol} {timeframe}"),
    }
}

/// The name of the charts your defaults for `variant` reach, such as "BTC 1h charts".
pub(super) fn defaults_label(variant: &Variant) -> String {
    match variant {
        Variant::All => ALL_CHARTS.to_owned(),
        Variant::Symbol(symbol) => format!("{symbol} charts"),
        Variant::Timeframe(timeframe) => format!("{timeframe} charts"),
        Variant::Both { symbol, timeframe } => format!("{symbol} {timeframe} charts"),
    }
}

/// Use the schema's display label when present, otherwise the saved preset name.
pub(super) fn preset_label(name: &str, presets: &[Preset]) -> String {
    let name = presets
        .iter()
        .find(|preset| preset.name == name)
        .map(|preset| preset.label.as_str())
        .filter(|label| !label.trim().is_empty())
        .unwrap_or(name);
    if name.trim().is_empty() {
        "Preset".into()
    } else {
        format!(r#"Preset "{name}""#)
    }
}

/// Whether `object` is a node no chart owns, a source that several charts may read: its values
/// are never one chart's.
pub(super) fn is_shared(host: &Host, object: Subject) -> bool {
    match object {
        Subject::Node(node) => !matches!(host.graph().owner(node), Some(Owner::Chart(_))),
        Subject::Series(_) => false,
    }
}

/// What to call the place of `object`'s own values.
pub(super) fn own_place(host: &Host, object: Subject) -> &'static str {
    if is_shared(host, object) {
        SHARED_PLACE
    } else {
        "This chart"
    }
}

/// The name of the place of a plugin's values for every chart.
pub(super) const ALL_CHARTS: &str = "All charts";

/// Where the app's own settings apply.
pub(super) const APP_PLACE: &str = "App";

/// The name of the place of a shared source's own values.
pub(super) const SHARED_PLACE: &str = "This source";

/// The labels of `stack`'s layers, with a shared source's own as [`SHARED_PLACE`] and a built-in
/// preset by the schema's display label over its internal name.
pub(crate) fn named_stack_labels(host: &Host, stack: &[LayerTarget]) -> Vec<String> {
    let mut labels = stack_labels(stack);
    for (target, label) in stack.iter().zip(&mut labels) {
        if let TargetScope::Preset(_, id) = &target.scope
            && let PresetId::BuiltIn(name) = id.as_ref()
            && let Some(schema) = plugin_schema(host, &target.plugin)
        {
            *label = preset_label(name, &schema.presets);
        }
        // A node a chart owns has a layer for the chart below its own, and is "This item".
        if let TargetScope::Node(_) = target.scope {
            *label = label.replacen("This chart", SHARED_PLACE, 1);
        }
    }
    labels
}

/// Labels for every layer in `stack`, using [`scope_label`].
#[must_use]
pub(crate) fn stack_labels(stack: &[LayerTarget]) -> Vec<String> {
    let has_chart = stack
        .iter()
        .any(|target| matches!(target.scope, TargetScope::Chart(_)));
    stack
        .iter()
        .map(|target| scope_label(target, has_chart))
        .collect()
}

/// The layer a chart subject's settings open on: its own all-variants node or series layer,
/// or the last layer in `stack` when none matches.
#[must_use]
pub(crate) fn default_target(stack: &[LayerTarget], subject: Subject) -> Option<LayerTarget> {
    stack
        .iter()
        .rfind(|target| match subject {
            Subject::Node(node) => {
                target.scope == TargetScope::Node(node) && target.variant == Variant::All
            }
            Subject::Series(series) => {
                target.scope == TargetScope::Series(series) && target.variant == Variant::All
            }
        })
        .or_else(|| stack.last())
        .cloned()
}

/// All series owned by `chart`, plus nodes owned by `chart` or feeding its series, whose plugin
/// declares a settings schema.
#[must_use]
pub(crate) fn chart_subjects(host: &Host, chart: ChartId) -> Vec<ChartSubject> {
    let schemas: BTreeSet<&str> = host.settings_schemas().map(|(id, _)| id).collect();
    let mut out = Vec::new();
    for (id, series) in host.graph().series_in_order() {
        if series.owner == Some(Owner::Chart(chart)) && schemas.contains(series.kind.as_str()) {
            out.push(ChartSubject {
                subject: Subject::Series(id),
                plugin: series.kind.clone(),
                name: subject_title(host, Subject::Series(id)),
            });
        }
    }
    for node in chart_nodes(host, chart) {
        if let Some(description) = host.graph().description(node)
            && schemas.contains(description.kind.as_str())
        {
            out.push(ChartSubject {
                subject: Subject::Node(node),
                plugin: description.kind.clone(),
                name: subject_title(host, Subject::Node(node)),
            });
        }
    }
    out
}

/// Nodes owned by `chart` plus any upstream source node feeding a series owned by `chart`
/// (for example the shared workspace `src.sample` node on a default chart).
fn chart_nodes(host: &Host, chart: ChartId) -> Vec<NodeId> {
    let mut nodes = host.graph().owned_by(Owner::Chart(chart));
    for (_, series) in host.graph().series_in_order() {
        if series.owner != Some(Owner::Chart(chart)) {
            continue;
        }
        for input in &series.inputs {
            if !nodes.contains(&input.node) {
                nodes.push(input.node);
            }
        }
    }
    nodes
}

/// Returns only the fields of `schema` whose value in `current` differs from the field's default.
///
/// Passing this to [`SettingsForm::new_for`](achart_host::SettingsForm::new_for) ensures Reset
/// buttons appear only on settings that differ from their default.
#[must_use]
pub(crate) fn non_default_settings(schema: &SettingsSchema, current: &Settings) -> Settings {
    schema.fields().fold(Settings::new(), |kept, field| {
        match changed_value(field, current) {
            Some(value) => kept.with(field.name.as_str(), value.clone()),
            None => kept,
        }
    })
}

/// Collects the settings for the Changed page (`docs/SETTINGS.md` §7): the app's, those of
/// `chart`'s series and nodes, then your defaults for each plugin.
#[must_use]
pub(crate) fn changed_entries(
    host: &Host,
    preferences: &Preferences,
    chart: Option<ChartId>,
) -> ChangedGroups {
    let mut groups = ChangedGroups::default();
    collect_app_changed(host, preferences, &mut groups);
    let mut defaults = ChangedGroups::default();
    for (id, schema) in host.settings_schemas() {
        let values = preferences.plugin(id, schema);
        let page = Destination::Plugin(id.to_owned());
        for field in schema.fields() {
            if let Some(value) = changed_value(field, &values) {
                let reset = EditTarget::Plugin {
                    plugin: id.to_owned(),
                    field: field.name.clone(),
                };
                let row = changed_row(field, value, ALL_CHARTS, ChangedIn::AllCharts, Some(reset));
                defaults.add(&display_name(host, id), &page, row);
            }
        }
    }
    if let Some(chart) = chart {
        collect_chart_changed(host, chart, &defaults, &mut groups);
    }
    for group in defaults.0 {
        for row in group.rows {
            groups.add(&group.name, &group.page, row);
        }
    }
    groups
}

/// Adds the app's own settings: each stored preference once, even when several controls edit it,
/// and each overlay switch that is on.
fn collect_app_changed(host: &Host, preferences: &Preferences, groups: &mut ChangedGroups) {
    let app_schema = crate::SETTINGS.to_schema();
    let saved = preferences.app(&app_schema);
    let app_values = super::appearance::current(&saved).write(saved);
    // The same fields with their choices, which name a theme or a shell.
    let (named, _) = app_fields(preferences, &AppChoices::without_files(host));
    let mut add_app = |field: &Field, value: &Setting| {
        let reset = EditTarget::App {
            field: field.name.clone(),
        };
        let row = changed_row(field, value, APP_PLACE, ChangedIn::App, Some(reset));
        groups.add(super::APP_PAGE, &Destination::App, row);
    };
    for field in app_schema.fields() {
        if field.name != OVERLAYS_SETTING
            && let Some(value) = changed_value(field, &app_values)
        {
            add_app(named.field(&field.name).unwrap_or(field), value);
        }
    }
    let (switches, your_files) = overlays_on(&app_values);
    for field in switches
        .iter()
        .filter_map(|switch| named.field(switch.name))
    {
        add_app(field, &Setting::Bool(true));
    }
    if let Some(field) = named
        .field(OVERLAYS_SETTING)
        .filter(|_| !your_files.is_empty())
    {
        let labels: Vec<_> = your_files.iter().map(|name| humanize_id(name)).collect();
        add_app(field, &Setting::Str(labels.join(", ")));
    }
}

fn changed_row(
    field: &Field,
    value: &Setting,
    place: &str,
    applies: ChangedIn,
    reset: Option<EditTarget>,
) -> ChangedRow {
    ChangedRow {
        label: field.label.clone(),
        value: format_setting(field, value),
        default: format_setting(field, &field.default_value()),
        place: place.to_owned(),
        applies,
        reset,
    }
}

/// Adds each value set in any layer of `chart`'s subjects, including those another layer
/// overrides, once for each layer and field. A value the same as the one it covers changes
/// nothing, so it isn't listed: an average added as `EMA 20` holds its length even where 20 is the
/// default. Nor is a value `defaults` already lists.
fn collect_chart_changed(
    host: &Host,
    chart: ChartId,
    defaults: &ChangedGroups,
    groups: &mut ChangedGroups,
) {
    let mut seen: Vec<(LayerTarget, String)> = Vec::new();
    for subject in chart_subjects(host, chart) {
        let Some(schema) = plugin_schema(host, &subject.plugin) else {
            continue;
        };
        let (Ok(stack), Ok(resolved)) = (
            host.settings_stack(subject.subject),
            host.resolve_settings(subject.subject),
        ) else {
            continue;
        };
        let labels = named_stack_labels(host, &stack);
        // A plugin's own page and its one series or node on the chart share a group.
        let is_named_apart = subject.name != display_name(host, &subject.plugin);
        let page = if is_named_apart {
            Destination::Subject(subject.subject)
        } else {
            Destination::Plugin(subject.plugin.clone())
        };
        let given = given_to_line(host, subject.subject, schema, &stack, &resolved);
        for field in schema.fields() {
            let setters = resolved.setters(&field.name);
            for (rank, &index) in setters.iter().enumerate() {
                let Some(target) = stack.get(index) else {
                    continue;
                };
                let key = (target.clone(), field.name.clone());
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                let value = layer_field_value(&resolved, index, field);
                let covered = setters.get(rank + 1).map_or_else(
                    || field.default_value(),
                    |&below| layer_field_value(&resolved, below, field),
                );
                let is_own = is_own_layer(target);
                if same_setting(&value, &covered) || (is_own && given.contains(&field.name)) {
                    continue;
                }
                // The object's own value is this chart's, unless the chart has one too.
                let below = setters.iter().filter_map(|&index| stack.get(index));
                let has_charts = below
                    .into_iter()
                    .any(|layer| matches!(layer.scope, TargetScope::Chart(_)));
                let place = labels.get(index).filter(|_| !is_own || has_charts);
                let place = place.map_or(own_place(host, subject.subject), String::as_str);
                let applies = if target.scope == TargetScope::Defaults {
                    ChangedIn::AllCharts
                } else {
                    ChangedIn::ThisChart
                };
                let row = changed_row(field, &value, place, applies, layer_reset(target, field));
                let is_listed = target.scope == TargetScope::Defaults
                    && target.variant == Variant::All
                    && defaults.has(&subject.plugin, &field.name, &row.value);
                if !is_listed {
                    groups.add(&subject.name, &page, row);
                }
            }
        }
    }
}

/// Whether `target` is a series' or node's own layer, for any symbol and timeframe.
fn is_own_layer(target: &LayerTarget) -> bool {
    matches!(target.scope, TargetScope::Node(_) | TargetScope::Series(_))
        && target.variant == Variant::All
}

/// What Reset clears for `field` in the layer `target`. A preset's copy can't be edited.
pub(super) fn layer_reset(target: &LayerTarget, field: &Field) -> Option<EditTarget> {
    let is_preset = matches!(target.scope, TargetScope::Preset(..));
    (!is_preset).then(|| EditTarget::Layer {
        target: target.clone(),
        field: field.name.clone(),
    })
}

/// The settings of its own that `subject` got when it was added, if it is the line of a node such
/// as an average: its column, unless the node gives others to choose from, and its colour and dash
/// while they are a pair the app gives a line ([`is_given_pair`]).
fn given_to_line(
    host: &Host,
    subject: Subject,
    schema: &SettingsSchema,
    stack: &[LayerTarget],
    resolved: &Resolved,
) -> Vec<String> {
    let Subject::Series(series) = subject else {
        return Vec::new();
    };
    let graph = host.graph();
    let read = graph
        .series(series)
        .and_then(|series| series.inputs.first());
    let Some(read) = read.filter(|port| graph.inputs(port.node).is_some_and(|i| !i.is_empty()))
    else {
        return Vec::new();
    };
    let columns = graph
        .output_schema(*read)
        .map_or(&[][..], |rows| &rows.columns);
    let drawable = |types: &[ColumnType]| {
        let fits = columns
            .iter()
            .filter(|column| types.contains(&column.column_type));
        fits.count()
    };
    let mut given: Vec<String> = schema
        .fields()
        .filter(
            |field| matches!(&field.kind, FieldKind::Column { types, .. } if drawable(types) <= 1),
        )
        .map(|field| field.name.clone())
        .collect();
    given.extend(given_look(schema, stack, resolved));
    given
}

/// The colour and dash of an object of the plugin with `schema`, whose layers are `stack`, while
/// its own are a pair the app gives a line ([`is_given_pair`]).
fn given_look(schema: &SettingsSchema, stack: &[LayerTarget], resolved: &Resolved) -> Vec<String> {
    let own = stack.iter().position(is_own_layer);
    let own_text = |name: &str| {
        let field = schema.field(name)?;
        let index = own.filter(|index| resolved.setters(name).contains(index))?;
        match layer_field_value(resolved, index, field) {
            Setting::Str(text) => Some(text),
            Setting::Bool(_) | Setting::Int(_) | Setting::F64(_) => None,
        }
    };
    let look = ["color", "line_style"];
    match look.map(own_text) {
        [Some(color), Some(dash)] if is_given_pair(&color, &dash) => {
            look.map(str::to_owned).to_vec()
        }
        [_, _] => Vec::new(),
    }
}

/// The settings among the own values of the line `subject` that a reset gives it again: its
/// column, whichever it is, and the colour and dash the app gave it.
pub(super) fn given_again(host: &Host, subject: Subject, schema: &SettingsSchema) -> Vec<String> {
    let (Ok(stack), Ok(resolved)) = (host.settings_stack(subject), host.resolve_settings(subject))
    else {
        return Vec::new();
    };
    let columns = schema
        .fields()
        .filter(|field| matches!(field.kind, FieldKind::Column { .. }));
    let mut given: Vec<_> = columns.map(|field| field.name.clone()).collect();
    given.extend(given_look(schema, &stack, &resolved));
    given
}

/// Builds "Why this value?" provenance for every field of `subject` (`docs/SETTINGS.md` §7).
#[must_use]
pub(crate) fn why_entries(host: &Host, subject: Subject) -> Vec<WhyEntry> {
    let Some(plugin) = subject_plugin(host, subject) else {
        return Vec::new();
    };
    let Some(schema) = plugin_schema(host, &plugin) else {
        return Vec::new();
    };
    let (Ok(stack), Ok(resolved)) = (host.settings_stack(subject), host.resolve_settings(subject))
    else {
        return Vec::new();
    };
    let labels = named_stack_labels(host, &stack);
    schema
        .fields()
        .map(|field| why_entry(field, &resolved, &stack, &labels))
        .collect()
}

/// Each field of `plugin` with its value in your defaults for all charts, and where that is set:
/// for all charts, or nowhere.
pub(super) fn why_defaults(host: &Host, preferences: &Preferences, plugin: &str) -> Vec<WhyEntry> {
    let Some(schema) = plugin_schema(host, plugin) else {
        return Vec::new();
    };
    let values = preferences.plugin(plugin, schema);
    let entry = |field: &Field| {
        let default = default_source(field);
        let set = changed_value(field, &values).map(|value| WhySource {
            place: ALL_CHARTS.to_owned(),
            value: format_setting(field, value),
            reset: Some(EditTarget::Plugin {
                plugin: plugin.to_owned(),
                field: field.name.clone(),
            }),
        });
        let (winner, covered) = match set {
            Some(set) => (set, vec![default]),
            None => (default, Vec::new()),
        };
        WhyEntry {
            field: field.name.clone(),
            label: field.label.clone(),
            winner,
            covered,
        }
    };
    schema.fields().map(entry).collect()
}

/// `field`'s default, which every other value covers.
fn default_source(field: &Field) -> WhySource {
    WhySource {
        place: "Default".to_owned(),
        value: format_setting(field, &field.default_value()),
        reset: None,
    }
}

fn why_entry(
    field: &Field,
    resolved: &Resolved,
    stack: &[LayerTarget],
    labels: &[String],
) -> WhyEntry {
    let mut sources = resolved
        .setters(&field.name)
        .iter()
        .map(|&index| WhySource {
            // `stack` and `resolved` come from the same stack build, so every index has a label.
            place: labels.get(index).cloned().unwrap_or_default(),
            value: format_setting(field, &layer_field_value(resolved, index, field)),
            reset: stack
                .get(index)
                .and_then(|target| layer_reset(target, field)),
        });
    let default = default_source(field);
    let first = sources.next();
    let mut covered: Vec<_> = sources.collect();
    let winner = match first {
        Some(winner) => {
            covered.push(default);
            winner
        }
        None => default,
    };
    WhyEntry {
        field: field.name.clone(),
        label: field.label.clone(),
        winner,
        covered,
    }
}

/// Value stored for `field` in `resolved`'s layer at `layer_index`, falling back to the resolved
/// value if the layer wasn't applied.
pub(super) fn layer_field_value(resolved: &Resolved, layer_index: usize, field: &Field) -> Setting {
    resolved
        .layer(layer_index)
        .and_then(|layer| match &layer.values {
            LayerValues::Applied(values) => values.get(&field.name),
            LayerValues::Newer(_) | LayerValues::Unreadable => None,
        })
        .cloned()
        .unwrap_or_else(|| value_or_default(field, &resolved.settings))
}

/// Plans "Reset chart" (`docs/SETTINGS.md` §6): every non-empty chart layer, object layer of
/// `chart`'s subjects (including its source node) and symbol or timeframe defaults rule that
/// applies to `chart`.
#[must_use]
pub(crate) fn chart_reset_plan(host: &Host, chart: ChartId) -> ChartResetPlan {
    let mut plan = ChartResetPlan::default();
    for subject in chart_subjects(host, chart) {
        let Ok(stack) = host.settings_stack(subject.subject) else {
            continue;
        };
        for target in stack {
            let is_shared_rule =
                target.scope == TargetScope::Defaults && target.variant != Variant::All;
            let belongs = is_shared_rule
                || match target.scope {
                    TargetScope::Chart(id) => id == chart,
                    TargetScope::Node(_) | TargetScope::Series(_) => true,
                    TargetScope::Preset(..)
                    | TargetScope::Defaults
                    | TargetScope::Workspace
                    | TargetScope::Window(_) => false,
                };
            if !belongs
                || plan.targets.contains(&target)
                || host.settings_layer(&target).ok().flatten().is_none()
            {
                continue;
            }
            if is_shared_rule {
                let rule_label = scope_label(&target, false);
                if !plan.shared_rules.contains(&rule_label) {
                    plan.shared_rules.push(rule_label);
                }
            }
            plan.targets.push(target);
        }
    }
    plan
}

/// The plugin id owning `subject`, if it still exists in the graph.
#[must_use]
pub(crate) fn subject_plugin(host: &Host, subject: Subject) -> Option<String> {
    match subject {
        Subject::Node(node) => host
            .graph()
            .description(node)
            .map(|description| description.kind.clone()),
        Subject::Series(series) => host.graph().series(series).map(|item| item.kind.clone()),
    }
}

/// Formats `value` for `field` using units and human-readable choice labels.
#[must_use]
pub(crate) fn format_setting(field: &Field, value: &Setting) -> String {
    match (&field.kind, value) {
        (FieldKind::Int { unit, .. }, Setting::Int(number)) => with_unit(number.to_string(), unit),
        (FieldKind::F64 { unit, .. }, Setting::F64(number)) => with_unit(format!("{number}"), unit),
        (FieldKind::Choice { options, .. }, Setting::Str(selected)) => options
            .iter()
            .find(|option| option.value == *selected)
            .map_or_else(|| selected.clone(), |option| option.label.clone()),
        (_, Setting::Str(text)) if text.is_empty() => "None".to_owned(),
        // By the same names as in the form.
        (FieldKind::Colour { .. }, Setting::Str(text)) => colour_label(text),
        // A theme's line style goes by its name.
        (FieldKind::LineStyle { .. }, Setting::Str(text)) => {
            let token = text
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'));
            token.map_or_else(|| sentence_case(text), humanize_id)
        }
        (FieldKind::Column { .. }, Setting::Str(text)) => sentence_case(text),
        (_, Setting::Str(text)) => text.clone(),
        (_, Setting::Bool(on)) => if *on { "On" } else { "Off" }.to_owned(),
        (_, Setting::Int(number)) => number.to_string(),
        (_, Setting::F64(number)) => format!("{number}"),
    }
}

fn with_unit(value: String, unit: &str) -> String {
    if unit.is_empty() {
        value
    } else {
        format!("{value} {unit}")
    }
}

fn sentence_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
