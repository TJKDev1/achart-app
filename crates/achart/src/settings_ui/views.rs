//! `achart-ui` widget trees for the Settings sidebar, header, Changed view, live Search results,
//! "Why this value?" provenance and inline colour picker (`docs/SETTINGS.md` §2, §7, §10; #16).

use achart_core::{ChartId, Setting};
use achart_desktop::Preferences;
use achart_draw::Paint;
use achart_draw::theme::ColorToken;
use achart_host::settings_schema::{FieldKind, LineStyle, same_setting};
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, CheckLook, Checkbox, Choices, FieldLook, Gap, Handler,
    Key, NumberField, Scroll, Stack, Swatch, TextField, TextStyle, Widget,
};

use super::catalog::{ChangedGroups, ChangedRow, ChartSubject, WhyEntry};
use super::search::{Destination, SearchHit, SearchResults};
use super::{EditTarget, Page};

/// Fallback colour token setting used when a colour field's default is unreadable.
pub(crate) const FALLBACK_COLOUR_SETTING: &str = "{color.up}";

/// Theme colour options shown in the colour picker (`docs/SETTINGS.md` §10).
pub(crate) const PALETTE_SWATCHES: [(&str, ColorToken, &str); 10] = [
    ("Up", ColorToken::Up, "{color.up}"),
    ("Down", ColorToken::Down, "{color.down}"),
    ("Series 1", ColorToken::Series1, "{color.series-1}"),
    ("Series 2", ColorToken::Series2, "{color.series-2}"),
    ("Series 3", ColorToken::Series3, "{color.series-3}"),
    ("Series 4", ColorToken::Series4, "{color.series-4}"),
    ("Series 5", ColorToken::Series5, "{color.series-5}"),
    ("Series 6", ColorToken::Series6, "{color.series-6}"),
    ("Series 7", ColorToken::Series7, "{color.series-7}"),
    ("Series 8", ColorToken::Series8, "{color.series-8}"),
];

// Widget keys for the sidebar, header and custom views.
const SIDEBAR_SCROLL: Key = Key::named("settings.sidebar.scroll");
const SEARCH_FIELD: Key = Key::named("settings.sidebar.search");
const NAV_CHANGED: Key = Key::named("settings.nav.changed");
const NAV_APP: Key = Key::named("settings.nav.app");
const NAV_SUBJECTS: Key = Key::named("settings.nav.subject");
const NAV_PLUGINS: Key = Key::named("settings.nav.plugin");
const CLOSE_BUTTON: Key = Key::named("settings.close");
const ALL_SETTINGS_BUTTON: Key = Key::named("settings.all_settings");
const VIEW_SWITCH: Key = Key::named("settings.view_switch");
const RESET_CHART_BUTTON: Key = Key::named("settings.reset_chart");
const SEARCH_CLEAR_BUTTON: Key = Key::named("settings.search.clear");
const PANE_SCROLL: Key = Key::named("settings.pane.scroll");
const CHANGED_RESET: Key = Key::named("settings.changed.reset");
const SEARCH_CONTROL: Key = Key::named("settings.search.control");
const SEARCH_OPEN: Key = Key::named("settings.search.open");
const NEAREST_BUTTON: Key = Key::named("settings.search.nearest");
const PICKER_CANCEL: Key = Key::named("settings.colour.cancel");
const PICKER_DEFAULT: Key = Key::named("settings.colour.default");
const PICKER_SWATCHES: Key = Key::named("settings.colour.swatch");

/// Messages produced by the sidebar, header, Changed, Search, Why and colour-picker trees.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChromeMessage {
    Search(String),
    ClearSearch,
    UseNearest(String),
    SelectChanged,
    Open(Destination),
    ExpandFull,
    SetWhy(bool),
    Reset(EditTarget),
    ResetChart(ChartId),
    Draft { target: EditTarget, text: String },
    EditSearch { target: EditTarget, value: Setting },
    PickSearchColour { target: EditTarget },
    PickColourValue(String),
    CancelColour,
    Close,
}

/// Which mode the right-pane header renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderMode {
    /// Quick single-pane form with an "All settings" button.
    Quick,
    /// Active search query with a Clear button.
    Search,
    /// Chart subject with Form / "Why this value?" switch.
    Subject { why: bool },
    /// Changed view with an optional "Reset chart" button.
    Changed { resettable_chart: Option<ChartId> },
    /// Standard Full-mode page header (Close button only).
    Plain,
}

/// One loaded plugin listed under "All charts" in the sidebar.
pub(crate) struct PluginEntry {
    pub(crate) id: String,
    pub(crate) name: String,
}

/// Sidebar data borrowed while building the sidebar widget tree.
pub(crate) struct SidebarData<'a> {
    pub(crate) query: &'a str,
    pub(crate) changed_count: usize,
    pub(crate) page: &'a Page,
    pub(crate) subjects: &'a [ChartSubject],
    pub(crate) plugins: &'a [PluginEntry],
    pub(crate) height: f32,
}

struct NavEntry {
    label: String,
    active: bool,
    message: ChromeMessage,
}

/// Builds the Full-mode navigation sidebar tree (`Search`, `Changed`, `App`, `This chart`,
/// `All charts`).
pub(crate) fn sidebar_tree(data: &SidebarData<'_>) -> Widget<'static, ChromeMessage> {
    let no_query = data.query.is_empty();
    let changed_label = if data.changed_count == 0 {
        "Changed".to_owned()
    } else {
        format!("Changed ({})", data.changed_count)
    };
    let mut items = vec![
        Widget::styled("Settings", TextStyle::Heading),
        Widget::TextField(TextField {
            key: SEARCH_FIELD,
            text: data.query.to_owned().into(),
            label: "Search".into(),
            placeholder: "Search".into(),
            look: FieldLook::Box,
            on_change: Some(Handler::new(ChromeMessage::Search)),
            on_submit: None,
        }),
        nav_button(
            NAV_CHANGED,
            changed_label,
            no_query && matches!(data.page, Page::Changed),
            ChromeMessage::SelectChanged,
        ),
        nav_button(
            NAV_APP,
            "App",
            no_query && matches!(data.page, Page::App),
            ChromeMessage::Open(Destination::App),
        ),
    ];
    append_nav_section(
        &mut items,
        "This chart",
        NAV_SUBJECTS,
        subject_nav_entries(data, no_query),
    );
    append_nav_section(
        &mut items,
        "All charts",
        NAV_PLUGINS,
        plugin_nav_entries(data, no_query),
    );
    scrolled(SIDEBAR_SCROLL, data.height, Gap::Small, items)
}

fn subject_nav_entries(data: &SidebarData<'_>, no_query: bool) -> Vec<NavEntry> {
    data.subjects
        .iter()
        .map(|subject| {
            let active = no_query
                && matches!(
                    data.page,
                    Page::Subject { subject: shown, .. } if *shown == subject.subject
                );
            NavEntry {
                label: subject.name.clone(),
                active,
                message: ChromeMessage::Open(Destination::Subject(subject.subject)),
            }
        })
        .collect()
}

fn plugin_nav_entries(data: &SidebarData<'_>, no_query: bool) -> Vec<NavEntry> {
    data.plugins
        .iter()
        .map(|plugin| {
            let active = no_query && matches!(data.page, Page::Plugin(id) if id == &plugin.id);
            NavEntry {
                label: plugin.name.clone(),
                active,
                message: ChromeMessage::Open(Destination::Plugin(plugin.id.clone())),
            }
        })
        .collect()
}

fn append_nav_section(
    items: &mut Vec<Widget<'static, ChromeMessage>>,
    heading: &'static str,
    base_key: Key,
    entries: Vec<NavEntry>,
) {
    if entries.is_empty() {
        return;
    }
    items.push(Widget::Divider);
    items.push(Widget::styled(heading, TextStyle::Muted));
    for (index, entry) in entries.into_iter().enumerate() {
        items.push(nav_button(
            base_key.child(index as u64),
            entry.label,
            entry.active,
            entry.message,
        ));
    }
}

/// Builds the top header bar inside the right pane (or Quick panel).
pub(crate) fn header_tree(mode: HeaderMode) -> Widget<'static, ChromeMessage> {
    let mut children: Vec<Widget<'static, ChromeMessage>> = Vec::new();
    match mode {
        HeaderMode::Quick => children.push(button(
            ALL_SETTINGS_BUTTON,
            "All settings",
            ButtonKind::Secondary,
            ChromeMessage::ExpandFull,
        )),
        HeaderMode::Search => {
            children.push(Widget::styled("Search", TextStyle::Heading));
            children.push(button(
                SEARCH_CLEAR_BUTTON,
                "Clear",
                ButtonKind::Quiet,
                ChromeMessage::ClearSearch,
            ));
        }
        HeaderMode::Subject { why } => children.push(Widget::Segmented(Choices {
            key: VIEW_SWITCH,
            options: vec!["Form".into(), "Why this value?".into()],
            selected: usize::from(why),
            label: "View".into(),
            on_select: Some(Handler::new(|index| ChromeMessage::SetWhy(index == 1))),
        })),
        HeaderMode::Changed { resettable_chart } => {
            children.push(Widget::styled("Changed", TextStyle::Heading));
            if let Some(chart) = resettable_chart {
                children.push(button(
                    RESET_CHART_BUTTON,
                    "Reset chart",
                    ButtonKind::Secondary,
                    ChromeMessage::ResetChart(chart),
                ));
            }
        }
        HeaderMode::Plain => {}
    }
    children.push(Widget::Fill);
    children.push(button(
        CLOSE_BUTTON,
        "Close",
        ButtonKind::Quiet,
        ChromeMessage::Close,
    ));
    row(Gap::Small, children)
}

/// Builds the Changed view tree (`This chart`, `All charts`, `App`).
pub(crate) fn changed_tree(groups: &ChangedGroups, height: f32) -> Widget<'static, ChromeMessage> {
    let mut items = Vec::new();
    if groups.total() == 0 {
        items.push(Widget::styled("No changed settings", TextStyle::Muted));
    } else {
        let sections = [
            ("This chart", &groups.this_chart),
            ("All charts", &groups.all_charts),
            ("App", &groups.app),
        ];
        for (group_id, (heading, rows)) in sections.into_iter().enumerate() {
            append_changed_group(&mut items, heading, rows, group_id as u64);
        }
    }
    scrolled(PANE_SCROLL, height, Gap::Medium, items)
}

fn append_changed_group(
    out: &mut Vec<Widget<'static, ChromeMessage>>,
    heading: &'static str,
    rows: &[ChangedRow],
    group_id: u64,
) {
    if rows.is_empty() {
        return;
    }
    out.push(Widget::styled(heading, TextStyle::Muted));
    for (index, entry) in rows.iter().enumerate() {
        let title = match &entry.scope_note {
            Some(note) => format!("{} · {} ({note})", entry.owner_name, entry.field_label),
            None => format!("{} · {}", entry.owner_name, entry.field_label),
        };
        let key = CHANGED_RESET.child(group_id).child(index as u64);
        out.push(row(
            Gap::Medium,
            vec![
                Widget::text(title),
                Widget::Fill,
                Widget::styled(entry.value_text.clone(), TextStyle::Muted),
                button(
                    key,
                    "Reset",
                    ButtonKind::Quiet,
                    ChromeMessage::Reset(entry.reset.clone()),
                ),
            ],
        ));
    }
}

/// The App page shares its controls with Search so short choices stay segmented.
pub(super) fn app_tree(
    preferences: &Preferences,
    height: f32,
    draft: Option<&(EditTarget, String)>,
) -> Widget<'static, ChromeMessage> {
    let (schema, values) = super::appearance::app_fields(preferences);
    let mut items = Vec::new();
    for group in schema.groups {
        if group.fields.iter().any(|field| field.label != group.label) {
            items.push(Widget::styled(group.label.clone(), TextStyle::Muted));
        }
        for field in group.fields {
            let value = super::catalog::value_or_default(&field, &values);
            let hit = SearchHit {
                page_name: "App".into(),
                group_label: group.label.clone(),
                edit_target: EditTarget::App {
                    field: field.name.clone(),
                },
                destination: Destination::App,
                value_text: super::catalog::format_setting(&field, &value),
                field,
                value,
                columns: Vec::new(),
            };
            let key = Key::named(&hit.field.name);
            let changed = !same_setting(&hit.value, &hit.field.default_value());
            let mut cells = vec![Widget::text(hit.field.label.clone())];
            if changed {
                cells.push(Widget::styled("•", TextStyle::Muted));
            }
            cells.extend([Widget::Fill, search_control(key, &hit, draft)]);
            if changed {
                cells.push(button(
                    key.child(1),
                    "Reset",
                    ButtonKind::Quiet,
                    ChromeMessage::Reset(hit.edit_target),
                ));
            }
            items.push(row(Gap::Medium, cells));
        }
    }
    scrolled(PANE_SCROLL, height, Gap::Small, items)
}

/// Builds live, editable Search results (`docs/SETTINGS.md` §7).
pub(crate) fn search_tree(
    results: &SearchResults,
    height: f32,
    draft: Option<&(EditTarget, String)>,
) -> Widget<'static, ChromeMessage> {
    let mut items = Vec::new();
    if results.hits.is_empty() {
        items.push(Widget::styled("No matches", TextStyle::Muted));
        if let Some(nearest) = &results.nearest {
            items.push(row(
                Gap::Small,
                vec![
                    Widget::styled("Nearest", TextStyle::Muted),
                    button(
                        NEAREST_BUTTON,
                        nearest.clone(),
                        ButtonKind::Secondary,
                        ChromeMessage::UseNearest(nearest.clone()),
                    ),
                ],
            ));
        }
    } else {
        for (index, hit) in results.hits.iter().enumerate() {
            let label = format!("{} · {}", hit.page_name, hit.field.label);
            let control = search_control(SEARCH_CONTROL.child(index as u64), hit, draft);
            items.push(row(
                Gap::Medium,
                vec![
                    Widget::text(label),
                    Widget::Fill,
                    control,
                    button(
                        SEARCH_OPEN.child(index as u64),
                        "Open",
                        ButtonKind::Quiet,
                        ChromeMessage::Open(hit.destination.clone()),
                    ),
                ],
            ));
        }
    }
    scrolled(PANE_SCROLL, height, Gap::Small, items)
}

/// Interactive in-place control for one [`SearchHit`], matching `docs/SETTINGS.md` §10.
fn search_control(
    key: Key,
    hit: &SearchHit,
    draft: Option<&(EditTarget, String)>,
) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    if let EditTarget::App { field } = &target
        && super::appearance::is_file_input(field)
        && let Setting::Str(saved) = &hit.value
    {
        let pending = draft.filter(|(editing, _)| editing == &target);
        let text = pending.map_or(saved, |(_, text)| text);
        return draft_control(key, target, &hit.field.label, text, text.trim() != saved);
    }
    match &hit.field.kind {
        FieldKind::Bool { .. } => Widget::Checkbox(Checkbox {
            key,
            label: "".into(),
            checked: hit.value == Setting::Bool(true),
            look: CheckLook::Switch,
            on_toggle: Some(Handler::new(move |on| ChromeMessage::EditSearch {
                target: target.clone(),
                value: Setting::Bool(on),
            })),
        }),
        FieldKind::Int {
            min,
            max,
            step,
            unit,
            ..
        } => int_search_control(key, hit, (*min, *max, *step), unit),
        FieldKind::F64 {
            min,
            max,
            step,
            unit,
            ..
        } => f64_search_control(key, hit, (*min, *max, *step), unit),
        FieldKind::Choice { options, .. } => choice_search_control(key, hit, options),
        FieldKind::LineStyle { .. } => line_style_search_control(key, hit),
        FieldKind::Colour { .. } => colour_search_control(key, hit),
        FieldKind::Column { .. } if !hit.columns.is_empty() => column_search_control(key, hit),
        FieldKind::Text { .. } | FieldKind::Column { .. } => {
            let saved = match &hit.value {
                Setting::Str(value) => value.as_str(),
                Setting::Bool(_) | Setting::Int(_) | Setting::F64(_) => "",
            };
            let pending = draft.filter(|(editing, _)| editing == &target);
            let text = pending.map_or(saved, |(_, text)| text);
            draft_control(key, target, &hit.field.label, text, text != saved)
        }
    }
}

/// A dropdown of the columns a column field can name.
fn column_search_control(key: Key, hit: &SearchHit) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let columns = hit.columns.clone();
    let selected = columns
        .iter()
        .position(|column| matches!(&hit.value, Setting::Str(held) if held == column))
        .unwrap_or(columns.len());
    Widget::Dropdown(Choices {
        key,
        options: columns.iter().map(|column| column.clone().into()).collect(),
        selected,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            ChromeMessage::EditSearch {
                target: target.clone(),
                value: Setting::Str(columns.get(index).cloned().unwrap_or_default()),
            }
        })),
    })
}

/// A text field that commits on Enter, Done or losing the focus, so a partial name never reaches the theme, a
/// plugin or the Undo history.
fn draft_control(
    key: Key,
    target: EditTarget,
    label: &str,
    text: &str,
    changed: bool,
) -> Widget<'static, ChromeMessage> {
    let submit = ChromeMessage::EditSearch {
        target: target.clone(),
        value: Setting::Str(text.to_owned()),
    };
    let input = Widget::TextField(TextField {
        key,
        text: text.to_owned().into(),
        label: label.to_owned().into(),
        placeholder: "".into(),
        look: FieldLook::Box,
        on_change: Some(Handler::new(move |text| ChromeMessage::Draft {
            target: target.clone(),
            text,
        })),
        on_submit: changed.then(|| submit.clone()),
    });
    if changed {
        row(
            Gap::Small,
            vec![
                input,
                button(key.child(2), "Done", ButtonKind::Quiet, submit),
            ],
        )
    } else {
        input
    }
}

fn int_search_control(
    key: Key,
    hit: &SearchHit,
    (min, max, step): (i64, i64, u64),
    unit: &str,
) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let value = match hit.value {
        Setting::Int(number) => number,
        Setting::Bool(_) | Setting::F64(_) | Setting::Str(_) => min,
    };
    #[expect(clippy::cast_precision_loss, reason = "number field holds f64")]
    let (value_f, min_f, max_f, step_f) = (value as f64, min as f64, max as f64, step as f64);
    Widget::NumberField(NumberField {
        key,
        value: value_f,
        min: min_f,
        max: max_f,
        step: step_f,
        unit: unit.to_owned().into(),
        label: hit.field.label.clone().into(),
        on_change: Some(Handler::new(move |next: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "step is integer and clamped to min..=max"
            )]
            let clamped = (next.round() as i64).clamp(min, max);
            ChromeMessage::EditSearch {
                target: target.clone(),
                value: Setting::Int(clamped),
            }
        })),
    })
}

fn f64_search_control(
    key: Key,
    hit: &SearchHit,
    (min, max, step): (f64, f64, f64),
    unit: &str,
) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let value = match hit.value {
        Setting::F64(number) => number,
        Setting::Bool(_) | Setting::Int(_) | Setting::Str(_) => min,
    };
    Widget::NumberField(NumberField {
        key,
        value,
        min,
        max,
        step,
        unit: unit.to_owned().into(),
        label: hit.field.label.clone().into(),
        on_change: Some(Handler::new(move |next: f64| ChromeMessage::EditSearch {
            target: target.clone(),
            value: Setting::F64(next),
        })),
    })
}

fn choice_search_control(
    key: Key,
    hit: &SearchHit,
    options: &[achart_host::settings_schema::Choice],
) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let values: Vec<String> = options.iter().map(|opt| opt.value.clone()).collect();
    let selected = values
        .iter()
        .position(|val| matches!(&hit.value, Setting::Str(held) if held == val))
        .unwrap_or(values.len());
    let choices = Choices {
        key,
        options: options.iter().map(|opt| opt.label.clone().into()).collect(),
        selected,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            let value = values.get(index).cloned().unwrap_or_default();
            ChromeMessage::EditSearch {
                target: target.clone(),
                value: Setting::Str(value),
            }
        })),
    };
    if (2..=4).contains(&options.len()) {
        Widget::Segmented(choices)
    } else {
        Widget::Dropdown(choices)
    }
}

fn line_style_search_control(key: Key, hit: &SearchHit) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let selected = LineStyle::ALL
        .iter()
        .position(|style| matches!(&hit.value, Setting::Str(held) if held == style.name()))
        .unwrap_or(LineStyle::ALL.len());
    Widget::Segmented(Choices {
        key,
        options: LineStyle::ALL
            .iter()
            .map(|&style| line_style_label(style).into())
            .collect(),
        selected,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            let style = LineStyle::ALL
                .get(index)
                .copied()
                .unwrap_or(LineStyle::Solid);
            ChromeMessage::EditSearch {
                target: target.clone(),
                value: Setting::Str(style.name().to_owned()),
            }
        })),
    })
}

fn colour_search_control(key: Key, hit: &SearchHit) -> Widget<'static, ChromeMessage> {
    let fallback =
        Paint::from_setting(FALLBACK_COLOUR_SETTING).unwrap_or(Paint::Token(ColorToken::Up));
    let paint = match &hit.value {
        Setting::Str(value) => Paint::from_setting(value).unwrap_or(fallback),
        Setting::Bool(_) | Setting::Int(_) | Setting::F64(_) => fallback,
    };
    Widget::Swatch(Swatch {
        key,
        paint,
        label: hit.value_text.clone().into(),
        on_press: Some(ChromeMessage::PickSearchColour {
            target: hit.edit_target.clone(),
        }),
    })
}

fn line_style_label(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Solid => "Solid",
        LineStyle::Dashed => "Dashed",
        LineStyle::Dotted => "Dotted",
    }
}

/// Builds the "Why this value?" provenance view tree (`docs/SETTINGS.md` §7).
pub(crate) fn why_tree(
    title: &str,
    entries: &[WhyEntry],
    height: f32,
) -> Widget<'static, ChromeMessage> {
    let mut items = vec![Widget::styled(title.to_owned(), TextStyle::Heading)];
    if entries.is_empty() {
        items.push(Widget::styled("No settings", TextStyle::Muted));
    }
    for entry in entries {
        items.push(row(
            Gap::Medium,
            vec![
                Widget::text(entry.field_label.clone()),
                Widget::Fill,
                Widget::styled(entry.resolved_value.clone(), TextStyle::Body),
            ],
        ));
        for source in &entry.sources {
            let text = if source.winner {
                format!("● {} — {}", source.label, source.value_text)
            } else {
                format!("  {} — {}", source.label, source.value_text)
            };
            let style = if source.winner {
                TextStyle::Body
            } else {
                TextStyle::Muted
            };
            items.push(Widget::styled(text, style));
        }
        items.push(Widget::Divider);
    }
    scrolled(PANE_SCROLL, height, Gap::Small, items)
}

/// Builds the inline colour picker view (`docs/SETTINGS.md` §10): default role first, then the
/// theme's colour tokens.
pub(crate) fn colour_picker_tree(
    field_label: &str,
    default_value: &str,
    height: f32,
) -> Widget<'static, ChromeMessage> {
    let fallback =
        Paint::from_setting(FALLBACK_COLOUR_SETTING).unwrap_or(Paint::Token(ColorToken::Up));
    let default_paint = Paint::from_setting(default_value).unwrap_or(fallback);
    let mut items = vec![
        Widget::styled(field_label.to_owned(), TextStyle::Heading),
        Widget::Swatch(Swatch {
            key: PICKER_DEFAULT,
            paint: default_paint,
            label: "Default".into(),
            on_press: Some(ChromeMessage::PickColourValue(default_value.to_owned())),
        }),
        Widget::Divider,
    ];
    for (index, &(label, token, setting)) in PALETTE_SWATCHES.iter().enumerate() {
        items.push(Widget::Swatch(Swatch {
            key: PICKER_SWATCHES.child(index as u64),
            paint: Paint::Token(token),
            label: label.into(),
            on_press: Some(ChromeMessage::PickColourValue(setting.to_owned())),
        }));
    }
    items.push(button(
        PICKER_CANCEL,
        "Back",
        ButtonKind::Secondary,
        ChromeMessage::CancelColour,
    ));
    scrolled(PANE_SCROLL, height, Gap::Small, items)
}

fn button(
    key: Key,
    label: impl Into<String>,
    kind: ButtonKind,
    message: ChromeMessage,
) -> Widget<'static, ChromeMessage> {
    Widget::Button(Button {
        icon: ButtonIcon::None,
        key,
        label: label.into().into(),
        kind,
        on_press: Some(message),
    })
}

fn nav_button(
    key: Key,
    label: impl Into<String>,
    active: bool,
    message: ChromeMessage,
) -> Widget<'static, ChromeMessage> {
    let kind = if active {
        ButtonKind::Primary
    } else {
        ButtonKind::Quiet
    };
    button(key, label, kind, message)
}

fn scrolled(
    key: Key,
    height: f32,
    gap: Gap,
    children: Vec<Widget<'static, ChromeMessage>>,
) -> Widget<'static, ChromeMessage> {
    Widget::Scroll(Scroll {
        key,
        height,
        child: Box::new(Widget::Stack(Stack {
            axis: Axis::Column,
            gap,
            padding: Gap::None,
            children,
        })),
    })
}

fn row(gap: Gap, children: Vec<Widget<'static, ChromeMessage>>) -> Widget<'static, ChromeMessage> {
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap,
        padding: Gap::None,
        children,
    })
}
