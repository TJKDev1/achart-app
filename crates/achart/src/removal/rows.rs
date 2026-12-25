//! The plugin manager's Built in rows: how much the workspace uses each bundled plugin, what
//! removing it does and how the manager confirms that (#74).

use std::collections::BTreeSet;
use std::path::Path;

use achart_core::{ChartId, Graph, NodeId, Owner, Series};
use achart_desktop::{BundledRow, BundledState, ConfirmLevel, Host, Preferences};
use achart_host::manifest::{Manifest, Role};
use achart_host::settings_schema::ToSchema;

use super::{CONFIRM, module_of, removed_ids};
use crate::broker;
use crate::bundled::{self, Bundled, LINE, OSCILLATOR, granted, is_loaded};
use crate::picker;
use crate::settings_ui::catalog::humanize_id;

/// What the workspace does with a plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// How many charts the workspace has.
    pub(crate) all_charts: usize,
    /// How many of them draw with the plugin or read its data.
    pub(crate) charts: usize,
    /// How many of those draw nothing without it.
    pub(crate) emptied: usize,
    /// How many drawings of it the charts hold.
    pub(crate) drawings: usize,
    /// How many windows show a panel of it.
    pub(crate) windows: usize,
    /// How many paper accounts it keeps, or gives their prices.
    pub(crate) accounts: usize,
    /// Whether it is the running shell.
    pub(crate) shell: bool,
}

impl Usage {
    /// What `host` does with the plugin `id`.
    pub(crate) fn of(host: &Host, id: &str) -> Self {
        let graph = host.graph();
        let mut usage = Self {
            windows: graph
                .windows()
                .filter(|&window| owns(graph, Owner::Window(window), id))
                .count(),
            drawings: graph
                .drawings()
                .filter(|(_, drawing)| drawing.tool == id)
                .count(),
            accounts: broker::brokers(host)
                .filter(|&broker| {
                    is_kind(graph, broker, id) || owns(graph, Owner::Node(broker), id)
                })
                .count(),
            shell: host.shell() == Some(id),
            ..Self::default()
        };
        for (chart, _) in graph.charts() {
            usage.all_charts += 1;
            let series: Vec<&Series> = series_on(graph, chart).collect();
            let draws = series.iter().any(|series| needs(graph, series, id));
            if !draws && !owns(graph, Owner::Chart(chart), id) {
                continue;
            }
            usage.charts += 1;
            // A series whose own plugin is gone already draws nothing.
            let gone = |series: &&Series| {
                needs(graph, series, id) || host.manifest(&series.kind).is_none()
            };
            if draws && host.missing_plugin(chart).is_none() && series.iter().all(gone) {
                usage.emptied += 1;
            }
        }
        usage
    }

    /// Whether the workspace uses the plugin.
    pub(crate) fn is_used(self) -> bool {
        self.shell || self.charts > 0 || self.windows > 0 || self.accounts > 0 || self.drawings > 0
    }

    /// The usage in a few words, such as "4 charts".
    fn words(self) -> String {
        if self.shell {
            "All windows".into()
        } else if self.windows > 0 {
            count(self.windows, "window")
        } else if self.charts > 0 {
            count(self.charts, "chart")
        } else if self.accounts > 0 {
            count(self.accounts, "account")
        } else if self.drawings > 0 {
            count(self.drawings, "drawing")
        } else {
            "Not used".into()
        }
    }
}

/// `n` and `noun`, in the plural unless `n` is 1.
fn count(n: usize, noun: &str) -> String {
    let plural = if n == 1 { "" } else { "s" };
    format!("{n} {noun}{plural}")
}

/// Whether `owner` owns a node of the plugin `id`.
fn owns(graph: &Graph, owner: Owner, id: &str) -> bool {
    graph
        .owned_by(owner)
        .into_iter()
        .any(|node| is_kind(graph, node, id))
}

/// Whether `node` is of the plugin `id`.
fn is_kind(graph: &Graph, node: NodeId, id: &str) -> bool {
    graph
        .description(node)
        .is_some_and(|description| description.kind == id)
}

/// The series placed on `chart`.
fn series_on(graph: &Graph, chart: ChartId) -> impl Iterator<Item = &Series> {
    graph
        .series_in_order()
        .map(|(_, series)| series)
        .filter(move |series| series.placements.iter().any(|at| at.chart == chart))
}

/// Whether `series` draws nothing without the plugin `id`: it is of its kind, or reads a node of
/// it, directly or through other nodes.
fn needs(graph: &Graph, series: &Series, id: &str) -> bool {
    if series.kind == id {
        return true;
    }
    let mut seen = BTreeSet::new();
    let mut waiting: Vec<NodeId> = series.inputs.iter().map(|port| port.node).collect();
    while let Some(node) = waiting.pop() {
        if !seen.insert(node) {
            continue;
        }
        if is_kind(graph, node, id) {
            return true;
        }
        waiting.extend(
            graph
                .connections(node)
                .into_iter()
                .filter(|wire| wire.to.node == node)
                .map(|wire| wire.from.node),
        );
    }
    false
}

/// What kind of plugin `manifest` is, in a word. Nodes that aren't panels share a role, so the
/// first part of the id tells a source from an indicator (VISION §3).
fn kind(manifest: &Manifest) -> &'static str {
    let has = |role| manifest.roles.contains(&role);
    if has(Role::Shell) {
        "Layout"
    } else if has(Role::Series) {
        "Series"
    } else if has(Role::Tool) {
        "Tool"
    } else if has(Role::Panel) {
        "Panel"
    } else {
        match manifest.id.split('.').next() {
            Some("src") => "Data",
            Some("ind") => "Indicator",
            _ => "Service",
        }
    }
}

/// What removing a plugin does, from what the app knows of it.
#[derive(Clone, Copy)]
struct Subject<'a> {
    name: &'a str,
    manifest: &'a Manifest,
    required: bool,
    usage: Usage,
    /// The names of the plugins that need a service only it provides.
    needed_by: &'a [String],
    /// Whether the source picker and the palette search its catalog.
    searched: bool,
}

/// What stops working without `subject`, a short line each, what matters most first.
fn effects(subject: Subject<'_>) -> Vec<String> {
    let Subject {
        name,
        manifest,
        required,
        usage,
        needed_by,
        searched,
    } = subject;
    let mut lines: Vec<String> = needed_by
        .iter()
        .map(|other| format!("{other} stops working"))
        .collect();
    if usage.shell {
        lines.push("Top bar, tabs and panels go".into());
        lines.push("Price readout and status bar go".into());
    }
    let bars = required && manifest.roles.contains(&Role::Series);
    if bars {
        let charts = count(usage.charts, "chart");
        if usage.charts > 1 && usage.charts == usage.all_charts {
            lines.push(format!("Bars leave all {charts}"));
        } else if usage.charts > 0 {
            lines.push(format!("Bars leave {charts}"));
        }
        lines.push("New charts draw no bars".into());
    } else {
        if usage.emptied > 0 {
            let go = if usage.emptied == 1 { "goes" } else { "go" };
            lines.push(format!("{} {go} empty", count(usage.emptied, "chart")));
        }
        let kept = usage.charts - usage.emptied;
        if kept > 0 {
            lines.push(format!("{name} leaves {}", count(kept, "chart")));
        }
    }
    if usage.accounts > 0 {
        lines.push(format!("{} paused", count(usage.accounts, "paper account")));
    }
    if usage.drawings > 0 {
        let hide = if usage.drawings == 1 { "hides" } else { "hide" };
        lines.push(format!("{} {hide}", count(usage.drawings, "drawing")));
    }
    if usage.windows > 0 {
        lines.push(format!("{name} leaves {}", count(usage.windows, "window")));
    }
    // The palette draws an added indicator's columns with these series: RSI's with the oscillator
    // while it is there, and any other's with the line.
    if manifest.id == LINE {
        lines.push("New lines draw nothing".into());
    } else if manifest.id == OSCILLATOR {
        lines.push("New RSI has no levels".into());
    }
    if searched {
        lines.push(format!("{name} leaves search"));
    }
    if lines.is_empty() {
        lines.push("Not used".into());
    }
    lines
}

/// How the manager confirms a removal: a `required` plugin always by its name, and any other as
/// the setting [`CONFIRM`] says, where the risk is that something `breaks`.
fn confirm(setting: &str, required: bool, breaks: bool) -> ConfirmLevel {
    match setting {
        _ if required => ConfirmLevel::TypeName,
        "always" => ConfirmLevel::Ask,
        "required" => ConfirmLevel::None,
        _ if breaks => ConfirmLevel::Ask,
        _ => ConfirmLevel::None,
    }
}

/// The value of [`CONFIRM`] in `preferences`.
fn confirm_setting(preferences: Option<&Preferences>) -> String {
    preferences
        .and_then(|preferences| {
            let settings = preferences.app(&crate::SETTINGS.to_schema());
            settings.str(CONFIRM).ok().map(str::to_owned)
        })
        .unwrap_or_default()
}

/// The name of the plugin `manifest` describes, as people read it.
fn name_of(manifest: &Manifest) -> String {
    manifest
        .name
        .clone()
        .unwrap_or_else(|| humanize_id(&manifest.id))
}

/// The names of the plugins `host` runs that need a service only the plugin `id` provides.
fn needed_by(host: &Host, id: &str) -> Vec<String> {
    let mut names: Vec<String> = host
        .bus()
        .dependents(id)
        .into_iter()
        .filter(|dependent| dependent.fallback.is_none())
        .map(|dependent| {
            host.manifest(&dependent.plugin)
                .map_or(dependent.plugin.clone(), name_of)
        })
        .collect();
    names.dedup();
    names
}

/// The manager's Built in rows: each plugin of the bundled `table` that `host` runs or the user
/// removed, whose module is in `folder`, in the table's order. `unused` is the plugin the user
/// just removed if nothing used it, which its row says. A module that didn't load isn't listed.
pub(crate) fn bundled_rows(
    host: &Host,
    folder: &Path,
    table: &[Bundled],
    unused: Option<&str>,
) -> Vec<BundledRow> {
    let preferences = host.preferences();
    let removed = preferences.map(removed_ids).unwrap_or_default();
    let setting = confirm_setting(preferences);
    let searched = picker::sources(host);
    let row = |bundled: &Bundled| {
        let id = bundled.id;
        let is_removed = removed.iter().any(|other| other == id);
        let manifest = match host.manifest(id) {
            Some(manifest) => manifest.clone(),
            // The host doesn't keep a drawing tool's manifest.
            None if is_removed || is_loaded(host, id) => module_of(folder, id).ok()?.1,
            None => return None,
        };
        let name = name_of(&manifest);
        let usage = Usage::of(host, id);
        let needed_by = needed_by(host, id);
        let (state, words) = if is_removed {
            let words = if unused == Some(id) {
                "was not used"
            } else {
                ""
            };
            (BundledState::Removed, words.to_owned())
        } else {
            (BundledState::Loaded, usage.words())
        };
        let subject = Subject {
            name: &name,
            manifest: &manifest,
            required: bundled.required,
            usage,
            needed_by: &needed_by,
            searched: searched.iter().any(|source| source == id),
        };
        Some(BundledRow {
            id: id.into(),
            version: manifest.version.clone(),
            kind: kind(&manifest).into(),
            granted: granted(&manifest.permissions, &bundled.grants),
            state,
            icon: bundled::icon(id),
            summary: bundled::summary(id).into(),
            usage: words,
            effects: effects(subject),
            confirm: confirm(
                &setting,
                bundled.required,
                usage.is_used() || !needed_by.is_empty(),
            ),
            required: bundled.required,
            name,
        })
    };
    table.iter().filter_map(row).collect()
}

#[cfg(test)]
mod tests;
