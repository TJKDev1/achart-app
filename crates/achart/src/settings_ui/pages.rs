//! What each page of Settings is about: how the navigation groups plugins, which of a chart's
//! objects belong to a plugin's page, and whose values a page can change (`docs/SETTINGS.md` §5).

use achart_core::{ChartId, Settings};
use achart_desktop::{Host, LayerTarget, Preferences, Subject, TargetScope, Variant};
use achart_host::manifest::Role;
use achart_host::settings_schema::{Importance, SettingsSchema};
use achart_host::{LayerValues, View};

use super::catalog::{
    ALL_CHARTS, APP_PLACE, ChangedGroups, ChartSubject, SHARED_PLACE, WhyEntry, chart_subjects,
    default_target, display_name, format_setting, given_again, is_shared, non_default_settings,
    own_place, plugin_schema, scope_label, subject_plugin, subject_title, why_defaults,
    why_entries,
};
use super::search::{Destination, SearchResults};
use super::views::{ChromeMessage, NavItem, NavSection, WHY};
use super::{APP_PAGE, Page};
use crate::indicators::{self, Indicator};
use crate::picker::is_source;

/// The navigation's headings for plugins, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    /// What draws a chart's prices and volume.
    Chart,
    Indicators,
    Sources,
    Other,
}

impl Group {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Chart, "Chart"),
        (Self::Indicators, "Indicators"),
        (Self::Sources, "Sources"),
        (Self::Other, "Other"),
    ];

    /// The group of the plugin `id`. A compute plugin with a node that reads nothing is a source,
    /// whether or not it has a catalog.
    fn of(host: &Host, id: &str) -> Self {
        let roles = host
            .manifest(id)
            .map_or(&[][..], |manifest| &manifest.roles);
        if roles.contains(&Role::Series) {
            return Self::Chart;
        }
        if !roles.contains(&Role::Compute) {
            return Self::Other;
        }
        let graph = host.graph();
        let reads_nothing = graph.descriptions().any(|(node, description)| {
            description.kind == id && graph.inputs(node).is_some_and(<[_]>::is_empty)
        });
        if is_source(host, id) || reads_nothing {
            Self::Sources
        } else {
            Self::Indicators
        }
    }
}

/// The node whose column the series `subject` draws, such as the average of its line, or `None`
/// for a node, or a series that draws a source.
fn drawn_node(host: &Host, subject: Subject) -> Option<Subject> {
    let Subject::Series(series) = subject else {
        return None;
    };
    let graph = host.graph();
    let node = graph.series(series)?.inputs.first()?.node;
    let is_source = graph.inputs(node).is_none_or(<[_]>::is_empty);
    (!is_source).then_some(Subject::Node(node))
}

/// The object a page about `subject` is of: the node a line draws, or `subject` itself.
pub(super) fn object_of(host: &Host, subject: Subject) -> Subject {
    drawn_node(host, subject).unwrap_or(subject)
}

/// The indicator of `chart` that a page about `subject` is of, if it is one.
pub(super) fn indicator_of(
    host: &Host,
    chart: Option<ChartId>,
    subject: Subject,
) -> Option<Indicator> {
    let Subject::Node(node) = object_of(host, subject) else {
        return None;
    };
    let mut indicators = indicators::on(host, chart?).into_iter();
    indicators.find(|indicator| indicator.node == node)
}

/// The objects of `chart` with settings, less the lines that draw another's column, which share
/// its page.
fn objects(host: &Host, chart: Option<ChartId>) -> Vec<ChartSubject> {
    let mut objects = chart.map_or_else(Vec::new, |chart| chart_subjects(host, chart));
    objects.retain(|object| drawn_node(host, object.subject).is_none());
    objects
}

/// Whether each of the `count` objects of a plugin in `group` on a chart has a page of its own,
/// under the plugin's. Otherwise the plugin's page is also its one object's.
fn has_own_pages(group: Group, count: usize) -> bool {
    group == Group::Indicators || count > 1
}

/// Whether `plugin` draws on `chart`, so a preview of the chart shows what its settings do.
pub(super) fn draws_on(host: &Host, chart: ChartId, plugin: &str) -> bool {
    matches!(Group::of(host, plugin), Group::Chart | Group::Indicators)
        && chart_subjects(host, chart)
            .iter()
            .any(|object| object.plugin == plugin)
}

/// The one object of `plugin` on `chart`, which its page changes for This chart, or `None` if its
/// objects have pages of their own.
fn object_on(host: &Host, chart: Option<ChartId>, plugin: &str) -> Option<Subject> {
    let mut objects = objects(host, chart);
    objects.retain(|object| object.plugin == plugin);
    if has_own_pages(Group::of(host, plugin), objects.len()) {
        return None;
    }
    objects.first().map(|object| object.subject)
}

/// The object of `plugin` on `chart` that This chart leads to from its page for all charts: the one
/// it is also the page of, the one the page was opened from, which is `from`, or the only one.
fn object_beside(
    host: &Host,
    chart: Option<ChartId>,
    plugin: &str,
    from: Option<Subject>,
) -> Option<Subject> {
    let own = object_on(host, chart, plugin);
    let mut objects = chart_subjects(host, chart?);
    objects.retain(|object| object.plugin == plugin);
    let opened = objects.iter().find(|object| Some(object.subject) == from);
    let only = match &objects[..] {
        [only] => Some(only),
        _ => None,
    };
    own.or_else(|| opened.or(only).map(|object| object.subject))
}

/// The navigation: Changed with `changed` as its count, Appearance, then each plugin with
/// settings under its group. Objects with pages of their own are indented under their plugin.
pub(super) fn nav_sections(
    host: &Host,
    chart: Option<ChartId>,
    page: &Page,
    changed: usize,
) -> Vec<NavSection> {
    let mut sections = vec![
        NavSection {
            heading: None,
            items: vec![NavItem {
                label: "Changed".to_owned(),
                count: Some(changed).filter(|&count| count > 0),
                changed: false,
                muted: false,
                active: *page == Page::Changed,
                message: ChromeMessage::SelectChanged,
            }],
        },
        NavSection {
            heading: Some("App"),
            items: vec![nav_item(
                APP_PAGE.to_owned(),
                *page == Page::App,
                Destination::App,
            )],
        },
    ];
    sections.extend(plugin_sections(host, chart, page));
    sections
}

/// Dims those of `sections`' pages that have none of `results`. A line's are on the page of what it
/// draws. Changed isn't a page the search looks through.
pub(super) fn dim_unmatched(
    host: &Host,
    chart: Option<ChartId>,
    sections: &mut [NavSection],
    results: &SearchResults,
) {
    let pages = listed_pages(host, chart, results.hits.iter().map(|hit| &hit.destination));
    for item in sections.iter_mut().flat_map(|section| &mut section.items) {
        let is_page = matches!(item.message, ChromeMessage::Open(_));
        item.muted = is_page && !pages.iter().any(|page| item.opens(page));
    }
}

/// Puts a dot on those of `sections`' pages that `changed` lists a setting of. A line's is on the
/// page of what it draws.
pub(super) fn mark_changed(
    host: &Host,
    chart: Option<ChartId>,
    sections: &mut [NavSection],
    changed: &ChangedGroups,
) {
    let pages = listed_pages(host, chart, changed.0.iter().map(|group| &group.page));
    for item in sections.iter_mut().flat_map(|section| &mut section.items) {
        item.changed = pages.iter().any(|page| item.opens(page));
    }
}

/// The page of the values of `subject`, a series or node of `chart`: its plugin's if `subject` is
/// the one object of that, and otherwise its own.
pub(super) fn page_of(host: &Host, chart: Option<ChartId>, subject: Subject) -> Destination {
    let plugin = subject_plugin(host, subject);
    let shared = plugin.filter(|plugin| object_on(host, chart, plugin) == Some(subject));
    shared.map_or(Destination::Subject(subject), Destination::Plugin)
}

/// The page in the navigation of each of `destinations`. A line's is that of what it draws.
fn listed_pages<'a>(
    host: &Host,
    chart: Option<ChartId>,
    destinations: impl Iterator<Item = &'a Destination>,
) -> Vec<Destination> {
    let listed = |destination: &Destination| match destination {
        Destination::Subject(subject) => page_of(host, chart, object_of(host, *subject)),
        Destination::App | Destination::Plugin(_) => destination.clone(),
    };
    destinations.map(listed).collect()
}

/// The plugins' part of the navigation.
fn plugin_sections(host: &Host, chart: Option<ChartId>, page: &Page) -> Vec<NavSection> {
    let mut sections = Vec::new();
    let shown = match page {
        Page::Subject { subject, .. } => Some(object_of(host, *subject)),
        Page::App | Page::Changed | Page::Plugin(_) => None,
    };
    let objects = objects(host, chart);
    for (group, heading) in Group::ALL {
        let mut items = Vec::new();
        for (id, _) in host.settings_schemas() {
            if Group::of(host, id) != group {
                continue;
            }
            let of_plugin = objects.iter().filter(|object| object.plugin == id);
            let is_shown = |object: &ChartSubject| shown == Some(object.subject);
            let own_pages = has_own_pages(group, of_plugin.clone().count());
            let active = matches!(page, Page::Plugin(shown) if shown == id)
                || (!own_pages && of_plugin.clone().any(is_shown));
            items.push(nav_item(
                display_name(host, id),
                active,
                Destination::Plugin(id.to_owned()),
            ));
            if own_pages {
                items.extend(of_plugin.map(|object| {
                    nav_item(
                        format!("\u{2003}{}", object.name),
                        is_shown(object),
                        Destination::Subject(object.subject),
                    )
                }));
            }
        }
        sections.push(NavSection {
            heading: Some(heading),
            items,
        });
    }
    sections
}

/// A page in the navigation that opens `destination`.
fn nav_item(label: String, active: bool, destination: Destination) -> NavItem {
    NavItem {
        label,
        count: None,
        changed: false,
        muted: false,
        active,
        message: ChromeMessage::Open(destination),
    }
}

/// The views a page about `subject` switches between, each with what choosing it does, and the
/// index of the one on show: its form, the form of each line that draws it, and "Why this
/// value?". Back from there to `subject`'s own form, the page still changes the same values.
pub(super) fn views(
    host: &Host,
    chart: Option<ChartId>,
    subject: Subject,
    why: bool,
) -> (Vec<(String, ChromeMessage)>, usize) {
    let object = object_of(host, subject);
    let subjects = chart.map_or_else(Vec::new, |chart| chart_subjects(host, chart));
    let lines: Vec<_> = subjects
        .iter()
        .map(|line| line.subject)
        .filter(|&line| drawn_node(host, line) == Some(object))
        .collect();
    let open = |object| {
        if object == subject {
            ChromeMessage::SetWhy(false)
        } else {
            ChromeMessage::Open(Destination::Subject(object))
        }
    };
    let mut views = vec![("Form".to_owned(), open(object))];
    for &line in &lines {
        let label = match lines[..] {
            [_] => None,
            _ => column_of(host, line),
        };
        views.push((label.unwrap_or_else(|| "Line".to_owned()), open(line)));
    }
    let shown = lines.iter().position(|&line| line == subject);
    let shown = if why {
        views.len()
    } else {
        shown.map_or(0, |line| line + 1)
    };
    views.push((WHY.to_owned(), ChromeMessage::SetWhy(true)));
    (views, shown)
}

/// The views of a plugin's page for all charts, as [`views`] gives those of an object: a line of
/// what the plugin works out has a page of its own.
pub(super) fn plugin_views(why: bool) -> (Vec<(String, ChromeMessage)>, usize) {
    let form = ("Form".to_owned(), ChromeMessage::SetWhy(false));
    let sources = (WHY.to_owned(), ChromeMessage::SetWhy(true));
    (vec![form, sources], usize::from(why))
}

/// Each field of `page` with where its value was set, for "Why this value?". The page of a plugin
/// that is also its one object's says what applies to that object.
pub(super) fn why_on(
    host: &Host,
    preferences: &Preferences,
    chart: Option<ChartId>,
    page: &Page,
) -> Vec<WhyEntry> {
    match page {
        Page::App | Page::Changed => Vec::new(),
        Page::Subject { subject, .. } => why_entries(host, *subject),
        Page::Plugin(id) => object_on(host, chart, id).map_or_else(
            || why_defaults(host, preferences, id),
            |object| why_entries(host, object),
        ),
    }
}

/// The name of the column the line `subject` draws.
fn column_of(host: &Host, subject: Subject) -> Option<String> {
    let schema = plugin_schema(host, &subject_plugin(host, subject)?)?;
    let field = schema.field("column")?;
    let resolved = host.resolve_settings(subject).ok()?;
    Some(format_setting(field, resolved.settings.get("column")?))
}

/// Whose values a page changes, and what else it can do to them: the row under its title.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Scopes {
    /// This chart, or This source for one that several charts may read, and All charts, with the
    /// page of each, if there is more than one.
    pub(super) places: Vec<(&'static str, ChromeMessage)>,
    /// The place the page changes when it is the only one, such as All charts.
    pub(super) place: &'static str,
    /// The index in `places` of the one the page changes. One past the end for a rule.
    pub(super) shown: usize,
    /// The rules for the chart's symbol and timeframe, and the name of the one the page changes.
    pub(super) rules: Vec<(String, ChromeMessage)>,
    pub(super) rule: Option<String>,
    /// The layer Reset empties, with the name of what it resets, unless it's empty already.
    pub(super) reset: Option<(String, LayerTarget)>,
    /// The name of what Reset resets, also while it has nothing to reset.
    pub(super) name: String,
}

impl Scopes {
    /// Whether nothing in the row takes a press or the focus.
    pub(super) fn is_only_words(&self) -> bool {
        self.places.is_empty() && self.rules.is_empty() && self.reset.is_none()
    }

    /// The scopes of a page that only ever changes `place`, with nothing to reset.
    fn only(place: &'static str) -> Self {
        Self {
            places: Vec::new(),
            place,
            shown: 0,
            rules: Vec::new(),
            rule: None,
            reset: None,
            name: String::new(),
        }
    }
}

/// `own_name`, such as This chart, and All charts for `object`, of `plugin`, whose layers are
/// `stack`: the page of each.
/// The Quick panel stays one, on the same object.
fn places_of(
    page: &Page,
    plugin: &str,
    object: Subject,
    own_name: &'static str,
    stack: &[LayerTarget],
) -> Vec<(&'static str, ChromeMessage)> {
    let is_quick = matches!(
        page,
        Page::Subject {
            view: View::Primary,
            ..
        }
    );
    let own = default_target(stack, object).filter(|_| is_quick);
    let (here, everywhere) = if let Some(own) = own {
        let change = |target| ChromeMessage::ChangeFor {
            subject: object,
            target,
        };
        (change(own), change(your_defaults(plugin)))
    } else {
        let everywhere = Destination::Plugin(plugin.to_owned());
        (
            ChromeMessage::OpenPlace(Destination::Subject(object)),
            ChromeMessage::OpenPlace(everywhere),
        )
    };
    vec![(own_name, here), (ALL_CHARTS, everywhere)]
}

/// The layer of your defaults for `plugin`, on every chart.
pub(super) fn your_defaults(plugin: &str) -> LayerTarget {
    LayerTarget {
        plugin: plugin.to_owned(),
        scope: TargetScope::Defaults,
        variant: Variant::All,
    }
}

/// The rules a value of `plugin` can be narrowed to from `chart`: for its symbol, then for its
/// symbol and timeframe. A rule reaches only what a chart owns, so there are none for a source that
/// several charts may read, or for a plugin that isn't drawn on charts, such as a panel.
pub(super) fn rules_on(host: &Host, chart: Option<ChartId>, plugin: &str) -> Vec<Variant> {
    let Some((chart, state)) = chart.and_then(|chart| Some((chart, host.graph().chart(chart)?)))
    else {
        return Vec::new();
    };
    let objects = chart_subjects(host, chart);
    let object = objects.iter().find(|object| object.plugin == plugin);
    let reaches = object.map_or_else(
        || matches!(Group::of(host, plugin), Group::Chart | Group::Indicators),
        |object| !is_shared(host, object.subject),
    );
    let (symbol, timeframe) = (&state.symbol, &state.timeframe);
    if !reaches || symbol.is_empty() {
        return Vec::new();
    }
    let mut rules = vec![Variant::Symbol(symbol.clone())];
    if !timeframe.is_empty() {
        rules.push(Variant::Both {
            symbol: symbol.clone(),
            timeframe: timeframe.clone(),
        });
    }
    rules
}

/// The page that changes your defaults for `rule` of `plugin`, which is on one of its objects on
/// `chart`, or `None` if the chart has none: on the one that This chart leads to from the page
/// opened from the page of `from`, or else the first.
pub(super) fn rule_page(
    host: &Host,
    chart: Option<ChartId>,
    (plugin, from): (&str, Option<Subject>),
    rule: Variant,
) -> Option<Page> {
    let first = || {
        let mut objects = chart_subjects(host, chart?).into_iter();
        let object = objects.find(|object| object.plugin == plugin)?;
        Some(object.subject)
    };
    let subject = object_beside(host, chart, plugin, from).or_else(first)?;
    Some(Page::Subject {
        subject,
        target: LayerTarget {
            variant: rule,
            ..your_defaults(plugin)
        },
        view: View::Full,
    })
}

/// The rules for a symbol or timeframe among `stack`, the layers of `object`, by name.
fn rules_of(object: Subject, stack: Vec<LayerTarget>) -> Vec<(String, ChromeMessage)> {
    let is_rule =
        |layer: &LayerTarget| layer.scope == TargetScope::Defaults && layer.variant != Variant::All;
    let rules = stack.into_iter().filter(is_rule).map(|layer| {
        let label = scope_label(&layer, false);
        let change = ChromeMessage::ChangeFor {
            subject: object,
            target: layer,
        };
        (label, change)
    });
    rules.collect()
}

/// The name of what resetting `target` resets. An average's own values go by its name, such as
/// EMA 20.
pub(crate) fn reset_name(host: &Host, target: &LayerTarget) -> String {
    match target.scope {
        TargetScope::Node(node) => subject_title(host, Subject::Node(node)),
        TargetScope::Defaults
        | TargetScope::Workspace
        | TargetScope::Window(_)
        | TargetScope::Chart(_)
        | TargetScope::Preset(..)
        | TargetScope::Series(_) => display_name(host, &target.plugin),
    }
}

/// How many advanced fields the form of `page` can show under the others. The Quick panel has only
/// the main fields.
pub(super) fn advanced_fields(host: &Host, page: &Page) -> usize {
    let plugin = match page {
        Page::App
        | Page::Changed
        | Page::Subject {
            view: View::Primary,
            ..
        } => None,
        Page::Plugin(_) | Page::Subject { .. } => page.plugin(),
    };
    let schema = plugin.and_then(|plugin| plugin_schema(host, plugin));
    let fields = schema.into_iter().flat_map(SettingsSchema::fields);
    fields
        .filter(|field| field.importance == Importance::Advanced)
        .count()
}

/// The scopes of `page`, which was opened from the page of `from`, or `None` for one without
/// settings of its own.
pub(super) fn scopes(
    host: &Host,
    preferences: &Preferences,
    chart: Option<ChartId>,
    (page, from): (&Page, Option<Subject>),
) -> Option<Scopes> {
    let (plugin, object, target) = match page {
        Page::Changed => return None,
        Page::App => return Some(Scopes::only(APP_PLACE)),
        Page::Plugin(id) => {
            let object = object_beside(host, chart, id, from);
            (id.clone(), object, your_defaults(id))
        }
        Page::Subject {
            subject, target, ..
        } => (
            subject_plugin(host, *subject)?,
            Some(*subject),
            target.clone(),
        ),
    };
    let schema = plugin_schema(host, &plugin)?;
    let mut places = Vec::new();
    let mut rules = Vec::new();
    if let Some(object) = object {
        let stack = host.settings_stack(object).unwrap_or_default();
        let own_name = own_place(host, object);
        // Without values of its own, a shared source is as your defaults make it.
        let has_own = own_name != SHARED_PLACE
            || matches!(page, Page::Subject { .. })
            || default_target(&stack, object)
                .is_some_and(|own| has_values(host, preferences, schema, &own));
        if has_own {
            places = places_of(page, &plugin, object, own_name, &stack);
        }
        rules = rules_of(object, stack);
    }
    let (shown, rule) = match (&target.scope, &target.variant) {
        (TargetScope::Defaults, Variant::All) => (1, None),
        (TargetScope::Defaults, _) => (places.len(), Some(scope_label(&target, false))),
        _ => (0, None),
    };
    let is_set = has_values(host, preferences, schema, &target);
    let name = reset_name(host, &target);
    Some(Scopes {
        places,
        place: ALL_CHARTS,
        shown,
        rules,
        rule,
        reset: is_set.then(|| (name.clone(), target)),
        name,
    })
}

/// Whether the layer `target` of the plugin with `schema` holds a value to reset, in the
/// preferences file or the graph. What the app gives an average's line comes back after a reset,
/// so it doesn't count.
fn has_values(
    host: &Host,
    preferences: &Preferences,
    schema: &SettingsSchema,
    target: &LayerTarget,
) -> bool {
    let saved = preferences.plugin(&target.plugin, schema);
    let in_file = target.scope == TargetScope::Defaults
        && target.variant == Variant::All
        && non_default_settings(schema, &saved) != Settings::new();
    let in_graph = match host.settings_layer(target) {
        Ok(Some(LayerValues::Applied(values))) => {
            let line = match target.scope {
                TargetScope::Series(series) => Some(Subject::Series(series)),
                TargetScope::Defaults
                | TargetScope::Workspace
                | TargetScope::Window(_)
                | TargetScope::Chart(_)
                | TargetScope::Preset(..)
                | TargetScope::Node(_) => None,
            };
            let line = line.filter(|&line| drawn_node(host, line).is_some());
            let given = line.map_or_else(Vec::new, |line| given_again(host, line, schema));
            let mut fields = schema.fields();
            fields.any(|field| values.get(&field.name).is_some() && !given.contains(&field.name))
        }
        Ok(Some(LayerValues::Newer(_) | LayerValues::Unreadable) | None) | Err(_) => false,
    };
    in_file || in_graph
}
