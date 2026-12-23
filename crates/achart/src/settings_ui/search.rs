//! Live settings search across App, the active chart and loaded plugins, with nearest-term
//! suggestions when nothing matches (`docs/SETTINGS.md` §7; #16).

use std::collections::{BTreeMap, BTreeSet};

use achart_core::{ChartId, Schema, Setting, Settings};
use achart_desktop::{Host, Subject};
use achart_host::settings_schema::{Field, FieldKind, SettingsSchema};
use achart_palette::{AliasContext, MatchCandidate, MatchScore, match_candidate};

use super::appearance::{app_fields, shown_fields};
use super::catalog::{
    ALL_CHARTS, bars_schema, changed_value, chart_subjects, default_target, display_name,
    input_schema, own_place, plugin_schema, value_or_default,
};
use super::{EditTarget, SettingsEnv};

/// Where opening a page or search result navigates.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Destination {
    App,
    Plugin(String),
    Subject(Subject),
}

/// One field matched by Settings search, carrying its schema field and edit target so Search
/// renders live in-place controls (`docs/SETTINGS.md` §7).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchHit {
    /// The name of the page it is on, such as `EMA 20`.
    pub(crate) page_name: String,
    /// Where a change to it applies, such as This chart, or empty for the app's own settings.
    pub(crate) place: &'static str,
    pub(crate) group_label: String,
    pub(crate) field: Field,
    pub(crate) value: Setting,
    /// Whether the place a change applies to holds the value, so that setting it again changes
    /// nothing. Otherwise another place or the default gives it.
    pub(crate) held: bool,
    /// The columns a column field can name, or none if what it reads isn't known.
    pub(crate) columns: Vec<String>,
    pub(crate) edit_target: EditTarget,
    pub(crate) destination: Destination,
}

impl SearchHit {
    /// A colour setting's value and its default, or `None` for another kind of setting.
    pub(crate) fn colours(&self) -> Option<(&str, &str)> {
        match (&self.field.kind, &self.value) {
            (FieldKind::Colour { default }, Setting::Str(value)) => Some((value, default)),
            _ => None,
        }
    }
}

/// What Search suggests when no term is close to what was typed: a setting that is always there.
const COMMON_TERM: &str = "Theme";

/// What finds every colour setting, such as Up on Candles, whose label doesn't say it is one.
const COLOUR_KEYWORDS: [&str; 2] = ["colour", "color"];

/// Results of searching settings across App, the active chart and loaded plugins.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SearchResults {
    /// The fields found, those of a page together. The page with the best match is first.
    pub(crate) hits: Vec<SearchHit>,
    /// A term to search for instead when `hits` is empty: the closest known one, or a common one
    /// if none is close.
    pub(crate) nearest: Option<String>,
}

/// Searches fields across App, `chart`'s subjects and loaded plugins by their public terms.
///
/// When no field matches, suggests the closest known term within `max(3, len / 2)` edits, or else
/// [`COMMON_TERM`].
#[must_use]
pub(crate) fn search_fields(
    env: SettingsEnv<'_>,
    chart: Option<ChartId>,
    query: &str,
) -> SearchResults {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return SearchResults::default();
    }
    let SettingsEnv {
        host, preferences, ..
    } = env;
    let (app_schema, app_values) = app_fields(preferences, env.choices);
    let app_schema = shown_fields(app_schema, &app_values);
    let mut collector = SearchCollector::new(&needle, &app_schema, host);
    collector.scan(
        &ScanPage {
            schema: &app_schema,
            values: &app_values,
            page_name: super::APP_PAGE,
            place: "",
            // Setting an app setting to what it shows changes nothing.
            is_held: &|_| true,
            input: None,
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
                place: ALL_CHARTS,
                // The preferences don't tell a default the user set from one they didn't.
                is_held: &|field| changed_value(field, &values).is_some(),
                input: bars_schema(host, chart),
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
        let own = stack.iter().position(|layer| *layer == target);
        let destination = Destination::Subject(subject.subject);
        collector.scan(
            &ScanPage {
                schema,
                values: &resolved.settings,
                page_name: &subject.name,
                place: own_place(host, subject.subject),
                is_held: &|field| resolved.setters(&field.name).first().copied() == own,
                input: input_schema(host, subject.subject),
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
    place: &'static str,
    /// Whether the place holds the value it shows for a field.
    is_held: &'a dyn Fn(&Field) -> bool,
    /// What the page's subject reads, if known.
    input: Option<&'a Schema>,
    destination: &'a Destination,
}

/// The names of `input`'s columns that `field` can name, if it's a column field.
pub(crate) fn columns_for(field: &Field, input: Option<&Schema>) -> Vec<String> {
    let (FieldKind::Column { types, .. }, Some(input)) = (&field.kind, input) else {
        return Vec::new();
    };
    input
        .columns
        .iter()
        .filter(|column| types.is_empty() || types.contains(&column.column_type))
        .map(|column| column.name.clone())
        .collect()
}

/// Accumulates search matches and candidate labels across multiple schemas.
struct SearchCollector<'a> {
    needle: &'a str,
    aliases: AliasContext,
    ranked: Vec<(MatchScore, SearchHit)>,
    context: Vec<SearchHit>,
    terms: BTreeSet<String>,
}

impl<'a> SearchCollector<'a> {
    fn new(needle: &'a str, app: &SettingsSchema, host: &Host) -> Self {
        // Register labels before scoring so an alias can't outrank a label on a later page.
        // Chart subjects reuse the loaded plugins' schemas.
        let mut aliases = AliasContext::new();
        let plugins = host.settings_schemas().map(|(_, schema)| schema);
        for schema in std::iter::once(app).chain(plugins) {
            for group in &schema.groups {
                for field in &group.fields {
                    aliases.register_entry_name(&field.label);
                }
            }
        }
        Self {
            needle,
            aliases,
            ranked: Vec::new(),
            context: Vec::new(),
            terms: BTreeSet::new(),
        }
    }

    fn scan(&mut self, page: &ScanPage<'_>, make_target: impl Fn(&Field) -> EditTarget) {
        self.terms.insert(page.page_name.to_owned());
        let page_matches = page.page_name.to_ascii_lowercase().contains(self.needle);
        for group in &page.schema.groups {
            self.terms.insert(group.label.clone());
            let group_matches = group.label.to_ascii_lowercase().contains(self.needle);
            for field in &group.fields {
                self.terms.insert(field.label.clone());
                let mut keywords = field.keywords.clone();
                if matches!(field.kind, FieldKind::Colour { .. }) {
                    keywords.extend(COLOUR_KEYWORDS.map(str::to_owned));
                }
                let candidate = MatchCandidate {
                    title: &field.label,
                    // Field names are storage keys, not search terms.
                    id: "",
                    aliases: &field.aliases,
                    keywords: &keywords,
                    is_app: matches!(page.destination, Destination::App),
                    sensitive: false,
                };
                let score = match_candidate(self.needle, &candidate, &self.aliases);
                if score.is_none()
                    && !page_matches
                    && !group_matches
                    && !field.help.to_ascii_lowercase().contains(self.needle)
                {
                    continue;
                }
                let value = value_or_default(field, page.values);
                let hit = SearchHit {
                    page_name: page.page_name.to_owned(),
                    place: page.place,
                    group_label: group.label.clone(),
                    field: field.clone(),
                    value,
                    held: (page.is_held)(field),
                    columns: columns_for(field, page.input),
                    edit_target: make_target(field),
                    destination: page.destination.clone(),
                };
                if let Some(score) = score {
                    self.ranked.push((score, hit));
                } else {
                    self.context.push(hit);
                }
            }
        }
    }

    fn finish(mut self) -> SearchResults {
        // Keep page and schema order on ties and for page, group and help matches.
        self.ranked.sort_by_key(|(score, _)| *score);
        let mut hits: Vec<_> = self
            .ranked
            .into_iter()
            .map(|(_, hit)| hit)
            .chain(self.context)
            .collect();
        let mut pages = BTreeMap::new();
        for hit in &hits {
            let next = pages.len();
            pages.entry(hit.destination.clone()).or_insert(next);
        }
        hits.sort_by_key(|hit| pages.get(&hit.destination).copied());
        let nearest = hits.is_empty().then(|| {
            nearest_term(self.needle, &self.terms).unwrap_or_else(|| COMMON_TERM.to_owned())
        });
        SearchResults { hits, nearest }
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
