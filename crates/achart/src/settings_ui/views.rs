//! `achart-ui` widget trees for the Settings sidebar, header, Changed view, live Search results,
//! "Why this value?" provenance and inline colour picker (`docs/SETTINGS.md` §2, §7, §10; #16).

use std::borrow::Cow;

use achart_core::{ChartId, Setting, Settings};
use achart_draw::Paint;
use achart_draw::theme::ColorToken;
use achart_host::settings_schema::{FieldKind, LineStyle, SettingsSchema, same_setting};
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, CheckLook, Checkbox, Choices, FieldLook, Gap, Grid,
    Handler, Icon, Key, List, NumberField, RowEnd, RowParts, Rows, Scroll, Stack, Swatch,
    TextField, TextStyle, Widget,
};

use super::EditTarget;
use super::appearance::shown_fields;
use super::catalog::{ChangedGroups, ChangedRow, WhyEntry};
use super::search::{Destination, SearchHit, SearchResults};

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
pub(super) const SEARCH_FIELD: Key = Key::named("settings.sidebar.search");
const NAV_SECTION: Key = Key::named("settings.nav");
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

/// What the page's header holds beside its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderMode {
    /// Active search query with a Clear button.
    Search,
    /// Chart subject with Form / "Why this value?" switch.
    Subject { why: bool },
    /// Changed view with an optional "Reset chart" button.
    Changed { resettable_chart: Option<ChartId> },
    /// The title alone.
    Plain,
}

/// One page in the navigation.
#[derive(Debug)]
pub(crate) struct NavItem {
    pub(crate) label: String,
    /// A number at the row's right end, such as how many settings changed.
    pub(crate) count: Option<usize>,
    /// Whether it is the page on show.
    pub(crate) active: bool,
    pub(crate) message: ChromeMessage,
}

/// Pages under one heading of the navigation.
#[derive(Debug)]
pub(crate) struct NavSection {
    pub(crate) heading: Option<&'static str>,
    pub(crate) items: Vec<NavItem>,
}

impl Rows for NavSection {
    fn len(&self) -> usize {
        self.items.len()
    }

    fn row(&self, index: usize) -> Cow<'_, str> {
        let item = self.items.get(index);
        item.map_or(Cow::Borrowed(""), |item| item.label.as_str().into())
    }

    fn parts(&self, index: usize) -> RowParts<'_> {
        let count = self.items.get(index).and_then(|item| item.count);
        RowParts {
            end: count
                .map(|count| RowEnd::Text(count.to_string().into()))
                .into_iter()
                .collect(),
            ..RowParts::default()
        }
    }
}

/// Builds the navigation: a search field, then `sections` in the `nav_height` under it.
pub(crate) fn sidebar_tree<'a>(
    query: &str,
    sections: &'a [NavSection],
    nav_height: f32,
) -> Widget<'a, ChromeMessage> {
    let mut items = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if section.items.is_empty() {
            continue;
        }
        if let Some(heading) = section.heading {
            // Padded as the rows are, so their words line up.
            items.push(Widget::Stack(Stack {
                axis: Axis::Row,
                gap: Gap::None,
                padding: Gap::Medium,
                children: vec![Widget::styled(heading, TextStyle::Muted)],
            }));
        }
        items.push(Widget::List(List {
            key: NAV_SECTION.child(index as u64),
            rows: section,
            selected: section.items.iter().position(|item| item.active),
            shown: section.items.len(),
            label: section.heading.unwrap_or("Settings").into(),
            on_select: Some(Handler::new(|index: usize| {
                let item = section.items.get(index);
                item.map_or(ChromeMessage::ClearSearch, |item| item.message.clone())
            })),
        }));
    }
    let search = Widget::TextField(TextField {
        key: SEARCH_FIELD,
        text: query.to_owned().into(),
        label: "Search settings".into(),
        placeholder: "Search settings".into(),
        look: FieldLook::Box,
        on_change: Some(Handler::new(ChromeMessage::Search)),
        on_submit: None,
    });
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::Medium,
        padding: Gap::None,
        children: vec![
            search,
            scrolled(SIDEBAR_SCROLL, nav_height, Gap::None, items),
        ],
    })
}

/// Builds the dialog's bar: its title and Close, with "All settings" in the Quick panel.
pub(crate) fn bar_tree(quick: bool) -> Widget<'static, ChromeMessage> {
    let mut children = vec![Widget::styled("Settings", TextStyle::Strong), Widget::Fill];
    if quick {
        children.push(button(
            ALL_SETTINGS_BUTTON,
            "All settings",
            ButtonKind::Quiet,
            ChromeMessage::ExpandFull,
        ));
    }
    children.push(Widget::Button(Button {
        key: CLOSE_BUTTON,
        label: "Close".into(),
        icon: ButtonIcon::Only(Icon::CLOSE),
        kind: ButtonKind::Quiet,
        on_press: Some(ChromeMessage::Close),
    }));
    row(Gap::Small, children)
}

/// Builds a page's header: `title`, and what goes with `mode` at its right.
pub(crate) fn header_tree(title: String, mode: HeaderMode) -> Widget<'static, ChromeMessage> {
    let mut children = vec![Widget::styled(title, TextStyle::Heading), Widget::Fill];
    match mode {
        HeaderMode::Search => children.push(button(
            SEARCH_CLEAR_BUTTON,
            "Clear",
            ButtonKind::Quiet,
            ChromeMessage::ClearSearch,
        )),
        HeaderMode::Subject { why } => children.push(Widget::Segmented(Choices {
            key: VIEW_SWITCH,
            options: vec!["Form".into(), "Why this value?".into()],
            selected: usize::from(why),
            label: "View".into(),
            on_select: Some(Handler::new(|index| ChromeMessage::SetWhy(index == 1))),
        })),
        HeaderMode::Changed {
            resettable_chart: Some(chart),
        } => children.push(button(
            RESET_CHART_BUTTON,
            "Reset chart",
            ButtonKind::Secondary,
            ChromeMessage::ResetChart(chart),
        )),
        HeaderMode::Changed {
            resettable_chart: None,
        }
        | HeaderMode::Plain => {}
    }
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

/// Builds the Appearance page: a dot on what isn't the default, the label and the control, each
/// in a column of its own. The controls are Search's.
pub(super) fn app_tree(
    (schema, values): (SettingsSchema, Settings),
    height: f32,
) -> Widget<'static, ChromeMessage> {
    let mut cells = Vec::new();
    for (index, group) in shown_fields(schema).groups.into_iter().enumerate() {
        // The page's title names the first group.
        if index > 0 {
            let heading = Widget::styled(group.label.clone(), TextStyle::Muted);
            // An empty row sets the group apart.
            cells.extend([blank(), blank(), blank(), blank(), heading, blank()]);
        }
        for field in group.fields {
            let value = super::catalog::value_or_default(&field, &values);
            let changed = !same_setting(&value, &field.default_value());
            let hit = SearchHit {
                page_name: super::APP_PAGE.into(),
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
            cells.extend([
                Widget::styled(if changed { "\u{2022}" } else { "" }, TextStyle::Muted),
                Widget::text(hit.field.label.clone()),
                // A row, so the control keeps its own width in the last column.
                row(
                    Gap::None,
                    vec![search_control(Key::named(&hit.field.name), &hit, None)],
                ),
            ]);
        }
    }
    let grid = Widget::Grid(Grid {
        columns: 3,
        gap: Gap::Medium,
        children: cells,
    });
    scrolled(PANE_SCROLL, height, Gap::None, vec![grid])
}

/// A cell of a grid with nothing in it.
fn blank() -> Widget<'static, ChromeMessage> {
    Widget::text("")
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
pub(crate) fn why_tree(entries: &[WhyEntry], height: f32) -> Widget<'static, ChromeMessage> {
    let mut items = Vec::new();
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

fn scrolled(
    key: Key,
    height: f32,
    gap: Gap,
    children: Vec<Widget<'_, ChromeMessage>>,
) -> Widget<'_, ChromeMessage> {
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
