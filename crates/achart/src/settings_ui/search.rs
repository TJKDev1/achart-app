//! Live settings search across App, the active chart and loaded plugins, with nearest-term
//! suggestions when nothing matches (`docs/SETTINGS.md` §7; #16).

use std::collections::BTreeSet;

use achart_core::{ChartId, Setting, Settings};
use achart_desktop::{Host, Preferences, Subject};
use achart_host::settings_schema::{Field, SettingsSchema, ToSchema};

use super::EditTarget;
use super::catalog::{
    chart_subjects, default_target, display_name, format_setting, plugin_schema, value_or_default,
};

/// Where opening a page or search result navigates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Destination {
    App,
    Plugin(String),
    Subject(Subject),
}

/// One field matched by Settings search, carrying its schema field and edit target so Search
/// renders live in-place controls (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchHit {
    pub(crate) page_name: String,
    pub(crate) group_label: String,
    pub(crate) field: Field,
    pub(crate) value: Setting,
    pub(crate) value_text: String,
    pub(crate) edit_target: EditTarget,
    pub(crate) destination: Destination,
}

/// Results of searching settings across App, the active chart and loaded plugins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchResults {
    pub(crate) hits: Vec<SearchHit>,
    /// Closest known label or group when `hits` is empty.
    pub(crate) nearest: Option<String>,
}

/// Searches fields across App, `chart`'s subjects and loaded plugins by label, help and group.
///
/// When no field matches, suggests the closest known term within `max(3, len / 2)` edits.
#[must_use]
pub(crate) fn search_fields(
    host: &Host,
    preferences: &Preferences,
    chart: Option<ChartId>,
    query: &str,
) -> SearchResults {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return SearchResults::default();
    }
    let mut collector = SearchCollector::new(&needle);

    let app_schema = crate::SETTINGS.to_schema();
    let app_values = preferences.app(&app_schema);
    collector.scan(
        &ScanPage {
            schema: &app_schema,
            values: &app_values,
            page_name: "App",
            destination: &Destination::App,
        },
        |field| EditTarget::App {
            field: field.name.clone(),
        },
    );

    if let Some(chart) = chart {
        scan_chart_subjects(host, chart, &mut collector);
    }

    for (id, schema) in host.settings_schemas() {
        let values = preferences.plugin(id, schema);
        let page_name = display_name(host, id);
        let destination = Destination::Plugin(id.to_owned());
        collector.scan(
            &ScanPage {
                schema,
                values: &values,
                page_name: &page_name,
                destination: &destination,
            },
            |field| EditTarget::Plugin {
                plugin: id.to_owned(),
                field: field.name.clone(),
            },
        );
    }

    collector.finish()
}

fn scan_chart_subjects(host: &Host, chart: ChartId, collector: &mut SearchCollector<'_>) {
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
        let Some(target) = default_target(&stack, subject.subject) else {
            continue;
        };
        let page_name = format!("{} (This chart)", subject.name);
        let destination = Destination::Subject(subject.subject);
        collector.scan(
            &ScanPage {
                schema,
                values: &resolved.settings,
                page_name: &page_name,
                destination: &destination,
            },
            |field| EditTarget::Layer {
                target: target.clone(),
                field: field.name.clone(),
            },
        );
    }
}

struct ScanPage<'a> {
    schema: &'a SettingsSchema,
    values: &'a Settings,
    page_name: &'a str,
    destination: &'a Destination,
}

/// Accumulates search matches and candidate labels across multiple schemas.
struct SearchCollector<'a> {
    needle: &'a str,
    hits: Vec<SearchHit>,
    terms: BTreeSet<String>,
}

impl<'a> SearchCollector<'a> {
    fn new(needle: &'a str) -> Self {
        Self {
            needle,
            hits: Vec::new(),
            terms: BTreeSet::new(),
        }
    }

    fn scan(&mut self, page: &ScanPage<'_>, make_target: impl Fn(&Field) -> EditTarget) {
        let page_matches = page.page_name.to_ascii_lowercase().contains(self.needle);
        for group in &page.schema.groups {
            self.terms.insert(group.label.clone());
            let group_matches = group.label.to_ascii_lowercase().contains(self.needle);
            for field in &group.fields {
                self.terms.insert(field.label.clone());
                let matched = page_matches
                    || group_matches
                    || field.label.to_ascii_lowercase().contains(self.needle)
                    || field.help.to_ascii_lowercase().contains(self.needle);
                if matched {
                    let value = value_or_default(field, page.values);
                    let value_text = format_setting(field, &value);
                    self.hits.push(SearchHit {
                        page_name: page.page_name.to_owned(),
                        group_label: group.label.clone(),
                        field: field.clone(),
                        value,
                        value_text,
                        edit_target: make_target(field),
                        destination: page.destination.clone(),
                    });
                }
            }
        }
    }

    fn finish(self) -> SearchResults {
        let nearest = self
            .hits
            .is_empty()
            .then(|| nearest_term(self.needle, &self.terms))
            .flatten();
        SearchResults {
            hits: self.hits,
            nearest,
        }
    }
}

/// Closest candidate in `terms` to `needle` by Levenshtein distance, capped at
/// `max(3, needle.chars().count() / 2)` edits.
#[cfg_attr(test, expect(clippy::redundant_pub_crate, reason = "tested directly"))]
pub(crate) fn nearest_term(needle: &str, terms: &BTreeSet<String>) -> Option<String> {
    let limit = (needle.chars().count() / 2).max(3);
    terms
        .iter()
        .filter_map(|term| {
            let distance = levenshtein(needle, &term.to_ascii_lowercase());
            (distance <= limit).then_some((distance, term))
        })
        .min_by(|(distance_a, term_a), (distance_b, term_b)| {
            distance_a.cmp(distance_b).then(term_a.cmp(term_b))
        })
        .map(|(_, term)| term.clone())
}

/// Classic two-row Levenshtein distance over Unicode scalar values without indexing.
#[cfg_attr(test, expect(clippy::redundant_pub_crate, reason = "tested directly"))]
pub(crate) fn levenshtein(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, a) in left.chars().enumerate() {
        let mut next = vec![i + 1];
        for (&b, pair) in right.iter().zip(row.windows(2)) {
            if let (&[diag, up], Some(&before)) = (pair, next.last()) {
                next.push((up + 1).min(before + 1).min(diag + usize::from(a != b)));
            }
        }
        row = next;
    }
    row.last().copied().unwrap_or(0)
}
