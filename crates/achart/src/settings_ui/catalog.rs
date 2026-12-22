//! Settings catalog, changed-value inspection, chart reset planning and "Why this value?"
//! provenance (`docs/SETTINGS.md` §5, §6, §7; #16).
//!
//! Reads only [`crate::SETTINGS`] for the app's own settings, so internal app state in
//! `preferences.toml` such as `picker.pinned` never appears in Settings, Search or Changed.

use std::collections::BTreeSet;

use achart_core::{ChartId, NodeId, Owner, Schema, Setting, Settings};
use achart_desktop::{Host, LayerTarget, Preferences, PresetId, Subject, TargetScope, Variant};
use achart_host::settings_schema::{
    Field, FieldKind, Preset, SettingsSchema, ToSchema, same_setting,
};
use achart_host::{LayerValues, Resolved, SettingsCodec as _};

use super::EditTarget;
use crate::bundled::MOVING_AVERAGE;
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

/// One non-default setting listed in the Changed view (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChangedRow {
    /// Display name of the page or object owning the field (for example `"App"` or `"Candles"`).
    pub(crate) owner_name: String,
    /// The field's user-facing label.
    pub(crate) field_label: String,
    /// Formatted current value with unit where applicable.
    pub(crate) value_text: String,
    /// Where the value is set when distinct from the section heading (for example `"BTC charts"`).
    pub(crate) scope_note: Option<String>,
    /// What its Reset button clears.
    pub(crate) reset: EditTarget,
}

/// Changed settings grouped as `docs/SETTINGS.md` §7 specifies.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChangedGroups {
    pub(crate) this_chart: Vec<ChangedRow>,
    pub(crate) all_charts: Vec<ChangedRow>,
    pub(crate) app: Vec<ChangedRow>,
}

impl ChangedGroups {
    /// Total changed settings across all three groups.
    #[must_use]
    pub(crate) fn total(&self) -> usize {
        self.this_chart.len() + self.all_charts.len() + self.app.len()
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

/// One entry in a field's "Why this value?" stack, topmost first (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WhySource {
    /// User-facing scope name (never engine jargon), or `"Default"`.
    pub(crate) label: String,
    /// Formatted value held at that level.
    pub(crate) value_text: String,
    /// Whether this level won resolution.
    pub(crate) winner: bool,
}

/// One field's resolved value and full provenance for "Why this value?".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WhyEntry {
    pub(crate) field_label: String,
    pub(crate) resolved_value: String,
    pub(crate) sources: Vec<WhySource>,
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
/// Uses the manifest's declared display name when present, or formats the final dot segment in
/// sentence case (for example `"chart.candles"` -> `"Candles"`).
#[must_use]
pub(crate) fn display_name(host: &Host, plugin_id: &str) -> String {
    if let Some(name) = host
        .manifest(plugin_id)
        .and_then(|manifest| manifest.name.as_deref())
    {
        return name.to_owned();
    }
    humanize_id(plugin_id)
}

/// Human-readable title for `subject`, or `"Settings"` if it is no longer in the graph. A chart
/// often has several moving averages, so each goes by its type and length, such as `EMA 20`, and
/// the line that draws it as `EMA 20 line`.
#[must_use]
pub(crate) fn subject_title(host: &Host, subject: Subject) -> String {
    let average = match subject {
        Subject::Node(node) => average_title(host, node),
        Subject::Series(series) => host
            .graph()
            .series(series)
            .and_then(|series| average_title(host, series.inputs.first()?.node))
            .map(|average| format!("{average} line")),
    };
    average
        .or_else(|| subject_plugin(host, subject).map(|id| display_name(host, &id)))
        .unwrap_or_else(|| "Settings".to_owned())
}

/// The type and the length of the moving average `node`, or `None` if it is another node.
fn average_title(host: &Host, node: NodeId) -> Option<String> {
    let description = host.graph().description(node)?;
    if description.kind != MOVING_AVERAGE {
        return None;
    }
    let settings = Settings::decode(&description.settings).ok()?;
    let kind = plugin_schema(host, MOVING_AVERAGE)?.field("type")?;
    let kind = format_setting(kind, settings.get("type")?);
    Some(format!("{kind} {}", settings.int("length").ok()?))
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
                    Owner::Window(_) => None,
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

fn defaults_label(variant: &Variant) -> String {
    match variant {
        Variant::All => "All charts".to_owned(),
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

/// Prefer the schema's display label over a built-in preset's internal name.
pub(crate) fn named_stack_labels(host: &Host, stack: &[LayerTarget]) -> Vec<String> {
    let mut labels = stack_labels(stack);
    for (target, label) in stack.iter().zip(&mut labels) {
        if let TargetScope::Preset(_, id) = &target.scope
            && let PresetId::BuiltIn(name) = id.as_ref()
            && let Some(schema) = plugin_schema(host, &target.plugin)
        {
            *label = preset_label(name, &schema.presets);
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

/// Collects every non-default setting for the Changed view (`docs/SETTINGS.md` §7).
#[must_use]
pub(crate) fn changed_entries(
    host: &Host,
    preferences: &Preferences,
    chart: Option<ChartId>,
) -> ChangedGroups {
    let mut groups = ChangedGroups::default();
    // List each stored preference once, even when several controls edit it.
    let app_schema = crate::SETTINGS.to_schema();
    let saved = preferences.app(&app_schema);
    let app_values = super::appearance::current(&saved).write(saved);
    collect_schema_changed(
        &app_schema,
        &app_values,
        "App",
        |field| EditTarget::App {
            field: field.name.clone(),
        },
        &mut groups.app,
    );
    for (id, schema) in host.settings_schemas() {
        let name = display_name(host, id);
        collect_schema_changed(
            schema,
            &preferences.plugin(id, schema),
            &name,
            |field| EditTarget::Plugin {
                plugin: id.to_owned(),
                field: field.name.clone(),
            },
            &mut groups.all_charts,
        );
    }
    if let Some(chart) = chart {
        collect_chart_changed(host, chart, &mut groups.this_chart);
    }
    groups
}

fn collect_schema_changed(
    schema: &SettingsSchema,
    values: &Settings,
    owner_name: &str,
    make_reset: impl Fn(&Field) -> EditTarget,
    out: &mut Vec<ChangedRow>,
) {
    for field in schema.fields() {
        if let Some(value) = changed_value(field, values) {
            out.push(ChangedRow {
                owner_name: owner_name.to_owned(),
                field_label: field.label.clone(),
                value_text: format_setting(field, value),
                scope_note: None,
                reset: make_reset(field),
            });
        }
    }
}

/// Appends every layered setting set across any layer of `chart`'s subjects, including overridden
/// layers, deduplicated by `(layer, field)`.
fn collect_chart_changed(host: &Host, chart: ChartId, out: &mut Vec<ChangedRow>) {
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
        for field in schema.fields() {
            for &index in resolved.setters(&field.name) {
                let Some(target) = stack.get(index) else {
                    continue;
                };
                let key = (target.clone(), field.name.clone());
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                let value = layer_field_value(&resolved, index, field);
                let scope_note = labels
                    .get(index)
                    .filter(|label| label.as_str() != "This chart")
                    .cloned();
                out.push(ChangedRow {
                    owner_name: subject.name.clone(),
                    field_label: field.label.clone(),
                    value_text: format_setting(field, &value),
                    scope_note,
                    reset: EditTarget::Layer {
                        target: target.clone(),
                        field: field.name.clone(),
                    },
                });
            }
        }
    }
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
        .map(|field| why_entry(field, &resolved, &labels))
        .collect()
}

fn why_entry(field: &Field, resolved: &Resolved, labels: &[String]) -> WhyEntry {
    let resolved_value = value_or_default(field, &resolved.settings);
    let setters = resolved.setters(&field.name);
    let mut sources = Vec::with_capacity(setters.len() + 1);
    for (rank, &layer_index) in setters.iter().enumerate() {
        let label = labels
            .get(layer_index)
            .cloned()
            // `stack` and `resolved` come from the same stack build, so every index has a label.
            .unwrap_or_else(|| "Custom".to_owned());
        let layer_value = layer_field_value(resolved, layer_index, field);
        sources.push(WhySource {
            label,
            value_text: format_setting(field, &layer_value),
            winner: rank == 0,
        });
    }
    sources.push(WhySource {
        label: "Default".to_owned(),
        value_text: format_setting(field, &field.default_value()),
        winner: setters.is_empty(),
    });
    WhyEntry {
        field_label: field.label.clone(),
        resolved_value: format_setting(field, &resolved_value),
        sources,
    }
}

/// Value stored for `field` in `resolved`'s layer at `layer_index`, falling back to the resolved
/// value if the layer wasn't applied.
fn layer_field_value(resolved: &Resolved, layer_index: usize, field: &Field) -> Setting {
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
