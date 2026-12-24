//! `achart-ui` widget trees for the Settings sidebar, header, Changed view, live Search results,
//! and "Why this value?" provenance (`docs/SETTINGS.md` §2, §7, §10; #16).

use std::borrow::Cow;

use achart_core::{ChartId, Setting, Settings};
use achart_desktop::{LayerTarget, Subject, colour_label};
use achart_draw::Paint;
use achart_draw::text::Measure;
use achart_draw::theme::{ColorToken, LengthToken, Lengths};
use achart_host::settings_schema::{FieldKind, LineStyle, SettingsSchema, same_setting};
use achart_ui::{
    Area, Axis, Button, ButtonIcon, ButtonKind, CheckLook, Checkbox, Choices, Dot, FieldLook, Gap,
    Grid, Handler, Icon, Key, List, Menu, MenuItem, MenuTrigger, NumberField, RowEnd, RowHeight,
    RowParts, Rows, Scroll, Stack, Swatch, SwatchField, TextField, TextStyle, Track, Ui, Widget,
};

use super::appearance::shown_fields;
use super::catalog::{ChangedGroups, ChangedIn, WhyEntry, WhySource};
use super::origin::{Move, Origin, OriginValue};
use super::pages::Scopes;
use super::search::{Destination, SearchHit, SearchResults};
use super::{Action, Change, EditTarget};
use crate::indicators::Indicator;

// Widget keys for the sidebar, header and custom views.
const SIDEBAR_SCROLL: Key = Key::named("settings.sidebar.scroll");
pub(super) const SEARCH_FIELD: Key = Key::named("settings.sidebar.search");
pub(super) const CLEAR_FIELD: Key = Key::named("settings.sidebar.clear");
const NAV_SECTION: Key = Key::named("settings.nav");
const CLOSE_BUTTON: Key = Key::named("settings.close");
const ALL_SETTINGS_BUTTON: Key = Key::named("settings.all_settings");
pub(super) const VIEW_SWITCH: Key = Key::named("settings.view_switch");
pub(super) const REMOVE_BUTTON: Key = Key::named("settings.remove");
pub(super) const SCOPE_SWITCH: Key = Key::named("settings.scope");
pub(super) const SCOPE_MENU: Key = Key::named("settings.scope.rule");
const MORE_SWITCH: Key = Key::named("settings.more");
pub(super) const RESET_PAGE: Key = Key::named("settings.reset");
const RESET_CHART_BUTTON: Key = Key::named("settings.reset_chart");
const PANE_SCROLL: Key = Key::named("settings.pane.scroll");
const CHANGED_FILTER: Key = Key::named("settings.changed.filter");
const WHY_OPEN: Key = Key::named("settings.why.open");
const WHY_RESET: Key = Key::named("settings.why.reset");
pub(super) const ORIGIN_RESET: Key = Key::named("settings.origin.reset");
const ORIGIN_MOVE: Key = Key::named("settings.origin.move");
const ORIGIN_COLOUR: Key = Key::named("settings.origin.colour");
const CHANGED_RESET: Key = Key::named("settings.changed.reset");
const SEARCH_CONTROL: Key = Key::named("settings.search.control");
const SEARCH_OPEN: Key = Key::named("settings.search.open");
const NEAREST_BUTTON: Key = Key::named("settings.search.nearest");

/// Changed's columns: the setting, its value, the default, where it is set and Reset.
const CHANGED_COLUMNS: usize = 5;
/// Search's columns: the setting, its control, and the way to its page.
const SEARCH_COLUMNS: usize = 3;
/// What Changed can show, with its label.
const CHANGED_FILTERS: [(Option<ChangedIn>, &str); 3] = [
    (None, "All"),
    (Some(ChangedIn::ThisChart), "This chart"),
    (Some(ChangedIn::AllCharts), "All charts"),
];

/// Messages produced by the sidebar, header, Changed, Search, Why and colour-picker trees.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChromeMessage {
    Search(String),
    ClearSearch,
    UseNearest(String),
    SelectChanged,
    Open(Destination),
    /// Opens the page of the same settings in another place, in the view that is on show.
    OpenPlace(Destination),
    ExpandFull,
    SetWhy(bool),
    /// Opens the "Why this value?" row of a field, and closes the one that was open.
    OpenWhy(Option<String>),
    FilterChanged(Option<ChangedIn>),
    /// Opens the card of a changed setting of the app.
    OpenOrigin(String),
    /// Changes `target` on the page of `subject`: a rule for a symbol or timeframe, or in the
    /// Quick panel, which stays open, any layer.
    ChangeFor {
        subject: Subject,
        target: LayerTarget,
    },
    /// Shows or hides the advanced fields.
    ShowMore(bool),
    /// Text typed into a field that hasn't been sent.
    Draft {
        target: EditTarget,
        text: String,
        /// Whether it isn't the saved text, so leaving the field sends it.
        changed: bool,
    },
    /// Opens the colour picker for a setting in Search.
    PickColour {
        target: EditTarget,
        value: String,
        default: String,
        /// Whether the place it changes holds the value.
        held: bool,
    },
    /// Asks the app for an action and changes nothing in the screen itself.
    Act(Action),
}

impl ChromeMessage {
    /// Sets `target` to `value`.
    pub(super) fn set(target: EditTarget, value: Setting) -> Self {
        let change = Change::Set(value);
        Self::Act(Action::Edit { target, change })
    }

    /// Takes `target`'s value away.
    pub(super) fn reset(target: EditTarget) -> Self {
        let change = Change::Reset;
        Self::Act(Action::Edit { target, change })
    }
}

/// What the page's header holds beside its title.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HeaderMode {
    /// A search's results, by how many there are. The search field has the button that clears it.
    Search(usize),
    /// An object's views, each with what choosing it does, and the index of the one on show.
    Views {
        views: Vec<(String, ChromeMessage)>,
        shown: usize,
        /// The object, if it is an indicator that Remove takes off the chart, and whether the pointer
        /// or the focus is on Remove, which is quiet until then.
        remove: Option<(Indicator, bool)>,
    },
    /// Changed view with its filter and an optional "Reset chart" button.
    Changed {
        only: Option<ChangedIn>,
        resettable_chart: Option<ChartId>,
    },
    /// The title alone.
    Plain,
}

/// One page in the navigation.
#[derive(Debug)]
pub(crate) struct NavItem {
    pub(crate) label: String,
    /// A number at the row's right end: on Changed, how many settings changed.
    pub(crate) count: Option<usize>,
    /// Whether a setting on the page changed, which a dot in the number's place says.
    pub(crate) changed: bool,
    /// Whether a search shows that found nothing on the page.
    pub(crate) muted: bool,
    /// Whether it is the page on show.
    pub(crate) active: bool,
    pub(crate) message: ChromeMessage,
}

impl NavItem {
    /// Whether it opens `page`.
    pub(super) fn opens(&self, page: &Destination) -> bool {
        matches!(&self.message, ChromeMessage::Open(opened) if opened == page)
    }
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
        let item = self.items.get(index);
        let count = item.and_then(|item| item.count);
        let count = count.map(|count| RowEnd::Text(count.to_string().into()));
        // A dot is drawn as one that is on, and a row without a change has none that is off.
        let dot = item.filter(|item| item.changed).map(|_| RowEnd::Dot(true));
        RowParts {
            end: count.or(dot).into_iter().collect(),
            muted: item.is_some_and(|item| item.muted),
            ..RowParts::default()
        }
    }
}

/// Builds the navigation: a search field that says `words` while it is empty, then `sections` in
/// the `nav_height` under it.
pub(crate) fn sidebar_tree<'a>(
    query: &str,
    words: &'static str,
    sections: &'a [NavSection],
    nav_height: f32,
) -> Widget<'a, ChromeMessage> {
    let mut items = Vec::new();
    for (index, section) in sections.iter().enumerate() {
        if section.items.is_empty() {
            continue;
        }
        if let Some(heading) = section.heading {
            items.extend(nav_heading(heading));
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
        placeholder: words.into(),
        // With a magnifier and no outline, which `SettingsUi::draw_sidebar` draws.
        look: FieldLook::Search,
        on_change: Some(Handler::new(ChromeMessage::Search)),
        on_submit: None,
    });
    let mut field = vec![search];
    if !query.is_empty() {
        field.push(Widget::Button(Button {
            key: CLEAR_FIELD,
            label: "Clear search".into(),
            icon: ButtonIcon::Only(Icon::CLOSE),
            kind: ButtonKind::Quiet,
            on_press: Some(ChromeMessage::ClearSearch),
        }));
    }
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::None,
        padding: Gap::None,
        children: vec![
            Widget::Stack(Stack {
                axis: Axis::Row,
                gap: Gap::None,
                padding: Gap::Medium,
                children: field,
            }),
            scrolled(SIDEBAR_SCROLL, nav_height, Gap::None, items),
        ],
    })
}

/// The keys that go to the search, each in a cap, at the right end of the search field.
pub(super) fn search_keys(keys: [&'static str; 2]) -> Widget<'static, ChromeMessage> {
    row(Gap::None, vec![Widget::Fill, Widget::key_hint(keys, "")])
}

/// A heading of the navigation, smaller than the pages under it and three times as far from the
/// ones above. Its words line up with theirs.
fn nav_heading(heading: &'static str) -> [Widget<'static, ChromeMessage>; 2] {
    let padded = |children| {
        Widget::Stack(Stack {
            axis: Axis::Row,
            gap: Gap::Small,
            padding: Gap::Small,
            children,
        })
    };
    // The first has no width but its gap, which with the padding is a row's own padding.
    let words = vec![
        row(Gap::None, Vec::new()),
        Widget::styled(heading, TextStyle::SmallStrong),
    ];
    [padded(Vec::new()), padded(words)]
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
        on_press: Some(ChromeMessage::Act(Action::Close)),
    }));
    row(Gap::Small, children)
}

/// The name of the view that says where each value comes from, and its short one.
pub(super) const WHY: &str = "Why this value?";
const SHORT_WHY: &str = "Why?";

/// The header of an object's page in `width`: `title`, Remove for an indicator, and the switch
/// between `views`, of which the one at `shown` is on show.
///
/// The title is never cut. In a narrow window the last view goes by its short name, and then Remove
/// goes, which the search and the chart's menu have too.
fn views_header(
    title: &str,
    (views, shown): (&[(String, ChromeMessage)], usize),
    remove: Option<&(Indicator, bool)>,
    (width, sizes): (f32, (&Lengths, &dyn Measure)),
) -> Vec<Widget<'static, ChromeMessage>> {
    let children = |why: &'static str, remove: Option<&(Indicator, bool)>| {
        let named = |label: &String| if label == WHY { why } else { label }.to_owned();
        let labels: Vec<String> = views.iter().map(|(label, _)| named(label)).collect();
        let messages = views.iter().map(|(_, message)| message.clone()).collect();
        let switch = choose(VIEW_SWITCH, "View", labels, messages, shown);
        vec![
            Widget::styled(title.to_owned(), TextStyle::Heading),
            Widget::Fill,
            match remove {
                // Clear of the views, so it isn't pressed for one of them.
                Some(remove) => row(Gap::Large, vec![remove_button(remove), switch]),
                None => switch,
            },
        ]
    };
    for (why, remove) in [(WHY, remove), (SHORT_WHY, remove)] {
        let row = (children(why, remove), Gap::Small);
        if width_asked(row, (VIEW_SWITCH, true), sizes) <= width {
            return children(why, remove);
        }
    }
    children(SHORT_WHY, None)
}

/// Builds a page's header in `width`: `title`, and what goes with `mode` at its right.
pub(crate) fn header_tree(
    title: &str,
    mode: HeaderMode,
    width: f32,
    sizes: (&Lengths, &dyn Measure),
) -> Widget<'static, ChromeMessage> {
    let mut children = vec![
        Widget::styled(title.to_owned(), TextStyle::Heading),
        Widget::Fill,
    ];
    match mode {
        HeaderMode::Views {
            views,
            shown,
            remove,
        } => {
            let views = (views.as_slice(), shown);
            children = views_header(title, views, remove.as_ref(), (width, sizes));
        }
        HeaderMode::Search(count) => {
            let results = match count {
                0 => String::new(),
                1 => "1 result".to_owned(),
                _ => format!("{count} results"),
            };
            children.push(Widget::styled(results, TextStyle::Muted));
        }
        HeaderMode::Changed {
            only,
            resettable_chart,
        } => {
            if let Some(chart) = resettable_chart {
                children.push(button(
                    RESET_CHART_BUTTON,
                    "Reset chart",
                    ButtonKind::Quiet,
                    ChromeMessage::Act(Action::ResetChart(chart)),
                ));
            }
            let options = CHANGED_FILTERS.map(|(_, label)| label.into()).into();
            let selected = CHANGED_FILTERS
                .iter()
                .position(|(filter, _)| *filter == only);
            children.push(Widget::Segmented(Choices {
                key: CHANGED_FILTER,
                options,
                selected: selected.unwrap_or_default(),
                sends_shown: false,
                label: "Show".into(),
                on_select: Some(Handler::new(|index: usize| {
                    let filter = CHANGED_FILTERS.get(index);
                    ChromeMessage::FilterChanged(filter.and_then(|(only, _)| *only))
                })),
            }));
        }
        HeaderMode::Plain => {}
    }
    row(Gap::Small, children)
}

/// The button that takes `indicator`, whose page it is on, off the chart.
fn remove_button((indicator, is_on): &(Indicator, bool)) -> Widget<'static, ChromeMessage> {
    let kind = if *is_on {
        ButtonKind::Secondary
    } else {
        ButtonKind::Quiet
    };
    button(
        REMOVE_BUTTON,
        indicator.remove_here_label(),
        kind,
        ChromeMessage::Act(Action::RemoveIndicator(indicator.node)),
    )
}

/// Two or more options side by side, each sending its message.
fn choose(
    key: Key,
    label: &'static str,
    options: Vec<impl Into<Cow<'static, str>>>,
    messages: Vec<ChromeMessage>,
    selected: usize,
) -> Widget<'static, ChromeMessage> {
    Widget::Segmented(Choices {
        key,
        options: options.into_iter().map(Into::into).collect(),
        selected,
        sends_shown: false,
        label: label.into(),
        on_select: Some(Handler::new(move |index: usize| {
            let message = messages.get(index).cloned();
            message.unwrap_or(ChromeMessage::ClearSearch)
        })),
    })
}

/// How the row of scopes saves width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tight {
    /// Whether Reset says what it resets.
    names_reset: bool,
    /// Whether the words before the places show.
    has_lead: bool,
    /// How many characters of a chosen rule's name show.
    rule: usize,
}

impl Tight {
    /// The fewest characters of a rule's name to show. They only say that a rule is chosen, and the
    /// list has its whole name.
    const LEAST_RULE: usize = 3;

    /// Every way to draw the row of `scopes`, from the widest to the tightest.
    fn steps(scopes: &Scopes) -> impl Iterator<Item = Self> {
        let whole = scopes.rule.as_ref().map_or(0, |rule| rule.chars().count());
        let everything = Self {
            names_reset: true,
            has_lead: true,
            rule: whole,
        };
        let short_reset = Self {
            names_reset: false,
            ..everything
        };
        let no_lead = Self {
            has_lead: false,
            ..short_reset
        };
        let cuts = (Self::LEAST_RULE..whole)
            .rev()
            .map(move |rule| Self { rule, ..no_lead });
        [everything, short_reset, no_lead].into_iter().chain(cuts)
    }

    /// `rule`, the name of a chosen one, cut to the characters that show.
    fn cut(self, rule: &str) -> String {
        if rule.chars().count() <= self.rule {
            return rule.to_owned();
        }
        let mut cut: String = rule.chars().take(self.rule).collect();
        cut.push('\u{2026}');
        cut
    }
}

/// Builds the row under a page's title: whose values it changes, and at the right Reset.
///
/// It leaves words out, and in the end cuts a chosen rule's name, until the rest fits `width` on
/// one line. Room for Reset counts also while it doesn't show, so nothing else in the row changes
/// when it comes.
pub(super) fn scopes_tree(
    scopes: &Scopes,
    width: f32,
    sizes: (&Lengths, &dyn Measure),
) -> Widget<'static, ChromeMessage> {
    let fits = |tight: &Tight| {
        // Only measured, so any message will do.
        let reset = Some((scopes.name.as_str(), ChromeMessage::ClearSearch));
        width_asked(
            (scopes_row(scopes, reset, *tight), Gap::Medium),
            (RESET_PAGE, false),
            sizes,
        ) <= width
    };
    let tight = Tight::steps(scopes)
        .find(fits)
        .or_else(|| Tight::steps(scopes).last());
    let reset = scopes.reset.as_ref().map(|(name, target)| {
        let reset = Action::ResetLayer(target.clone());
        (name.as_str(), ChromeMessage::Act(reset))
    });
    let children = tight.map_or_else(Vec::new, |tight| scopes_row(scopes, reset, tight));
    row(Gap::Medium, children)
}

/// The width a row of `children` with `gap` between them asks for, the last of which is the control
/// `last`, with small buttons if it `is_compact`.
fn width_asked(
    (mut children, gap): (Vec<Widget<'static, ChromeMessage>>, Gap),
    (last, is_compact): (Key, bool),
    (lengths, measure): (&Lengths, &dyn Measure),
) -> f32 {
    // Wider than any window, so no text gives up width.
    const WIDE: f32 = 100_000.0;
    for child in &mut children {
        if matches!(child, Widget::Fill) {
            // Takes no width, but keeps the gaps on both its sides.
            *child = blank();
        }
    }
    let area = Area {
        width: WIDE,
        height: WIDE,
        focused: false,
    };
    let (tree, mut ui) = (row(gap, children), Ui::new());
    ui.set_compact(is_compact);
    drop(ui.view(&tree, area, lengths, measure));
    let end = ui.rect_of(&tree, last, lengths, measure);
    // A ring's reach at the right, as the control's place has at the left, and a pixel for
    // rounding.
    let ring = lengths.length(LengthToken::FocusWidth);
    end.map_or(WIDE, |end| end.x + end.width + ring + 1.0)
}

/// The widgets of the row of scopes, as `tight` as it has to be, with `reset`'s name and what it
/// sends if it shows.
fn scopes_row(
    scopes: &Scopes,
    reset: Option<(&str, ChromeMessage)>,
    tight: Tight,
) -> Vec<Widget<'static, ChromeMessage>> {
    let mut children = Vec::new();
    let mut control = Vec::new();
    if tight.has_lead {
        children.push(Widget::styled("Change for", TextStyle::Small));
    }
    control.push(if scopes.places.is_empty() {
        // Nothing to choose, so no control that looks as if there were.
        Widget::text(scopes.place)
    } else {
        places_switch(scopes, tight)
    });
    if !scopes.rules.is_empty() {
        let items = scopes.rules.iter().cloned();
        // A chevron alone: the switch beside it names the rule once one is chosen.
        control.push(Widget::Menu(Menu {
            key: SCOPE_MENU,
            label: "Symbol and timeframe".into(),
            trigger: MenuTrigger::Button {
                label: "".into(),
                kind: ButtonKind::Quiet,
            },
            items: items
                .map(|(label, message)| MenuItem::action(label, message))
                .collect(),
        }));
    }
    // Side by side, so the two read as one control.
    children.push(row(Gap::None, control));
    children.push(Widget::Fill);
    if let Some((name, message)) = reset {
        let label = if tight.names_reset {
            format!("Reset {name}")
        } else {
            "Reset".to_owned()
        };
        children.push(button(RESET_PAGE, label, ButtonKind::Quiet, message));
    }
    children
}

/// The switch between the places of `scopes`, with the rule after them once one is chosen.
fn places_switch(scopes: &Scopes, tight: Tight) -> Widget<'static, ChromeMessage> {
    let places = scopes.places.iter().cloned();
    let (mut labels, mut messages): (Vec<_>, Vec<_>) = places
        .map(|(label, message)| (Cow::Borrowed(label), message))
        .unzip();
    let chosen = scopes.rule.as_ref().and_then(|name| {
        let mut rules = scopes.rules.iter();
        rules.find(|(label, _)| label == name)
    });
    if let Some((label, message)) = chosen {
        labels.push(tight.cut(label).into());
        messages.push(message.clone());
    }
    choose(SCOPE_SWITCH, "Change for", labels, messages, scopes.shown)
}

/// Builds the button under a form that shows its `count` advanced fields, or hides them while they
/// are `shown`.
pub(super) fn more_tree(count: usize, shown: bool) -> Widget<'static, ChromeMessage> {
    let (label, icon) = if shown {
        ("Fewer settings".to_owned(), Icon::CHEVRON_DOWN)
    } else {
        (format!("More settings ({count})"), Icon::CHEVRON_RIGHT)
    };
    Widget::Button(Button {
        key: MORE_SWITCH,
        label: label.into(),
        icon: ButtonIcon::Before(icon),
        kind: ButtonKind::Quiet,
        on_press: Some(ChromeMessage::ShowMore(!shown)),
    })
}

/// Builds the Changed page: under each page's name its settings, with the value, the default,
/// where the value is set and Reset, each in a column of its own.
pub(crate) fn changed_tree(groups: &ChangedGroups, height: f32) -> Widget<'static, ChromeMessage> {
    if groups.0.is_empty() {
        let none = Widget::styled("No changed settings", TextStyle::Muted);
        return scrolled(PANE_SCROLL, height, Gap::None, vec![none]);
    }
    let mut cells = Vec::new();
    for (group_id, group) in groups.0.iter().enumerate() {
        cells.push(Widget::styled(group.name.clone(), TextStyle::Strong));
        cells.extend((1..CHANGED_COLUMNS).map(|_| blank()));
        for (index, row) in group.rows.iter().enumerate() {
            let key = changed_reset(group_id, index);
            cells.extend([
                Widget::text(row.label.clone()),
                Widget::text(row.value.clone()),
                Widget::styled(format!("Default {}", row.default), TextStyle::Muted),
                Widget::styled(row.place.clone(), TextStyle::Muted),
                row.reset
                    .clone()
                    .map_or_else(blank, |target| reset_cell(key, target)),
            ]);
        }
    }
    let grid = grid(CHANGED_COLUMNS, cells);
    scrolled(PANE_SCROLL, height, Gap::None, vec![grid])
}

/// The key of the Reset of row `index` of group `group` on Changed.
fn changed_reset(group: usize, index: usize) -> Key {
    CHANGED_RESET.child(group as u64).child(index as u64)
}

/// The keys of the Resets of `groups` on Changed, in order.
pub(super) fn changed_resets(groups: &ChangedGroups) -> Vec<Key> {
    let mut keys = Vec::new();
    for (at, group) in groups.0.iter().enumerate() {
        let rows = group.rows.iter().enumerate();
        let with_reset = rows.filter(|(_, row)| row.reset.is_some());
        keys.extend(with_reset.map(|(index, _)| changed_reset(at, index)));
    }
    keys
}

/// Reset, at its own width in a grid's last column.
fn reset_cell(key: Key, target: EditTarget) -> Widget<'static, ChromeMessage> {
    let reset = button(
        key,
        "Reset",
        ButtonKind::Quiet,
        ChromeMessage::reset(target),
    );
    row(Gap::None, vec![Widget::Fill, reset])
}

fn grid(
    columns: usize,
    children: Vec<Widget<'static, ChromeMessage>>,
) -> Widget<'static, ChromeMessage> {
    Widget::Grid(Grid {
        columns,
        widths: Vec::new(),
        rows: RowHeight::Fit,
        gap: Gap::Large,
        children,
    })
}

/// The columns of the Appearance page, as wide as those of a plugin's form in the engine: the dot,
/// the label and the control.
const APP_COLUMNS: [Track; 2] = [Track::Length(LengthToken::IconSize), Track::Ems(15.4)];

/// The key of the dot of the app's setting `field`.
pub(super) fn app_dot(field: &str) -> Key {
    Key::named(&format!("settings.app.dot.{field}"))
}

/// Builds the Appearance page: a dot on what isn't the default, the label and the control, set out
/// as a plugin's form is. The controls are Search's.
pub(super) fn app_tree(
    (schema, values): (SettingsSchema, Settings),
    height: f32,
) -> Widget<'static, ChromeMessage> {
    let (mut column, mut others) = (Vec::new(), Vec::new());
    for (index, group) in shown_fields(schema, &values).groups.into_iter().enumerate() {
        let mut cells = Vec::new();
        // The page's title names the first group.
        if index > 0 {
            let heading = Widget::styled(group.label.clone(), TextStyle::SmallStrong);
            cells.extend([blank(), heading, blank()]);
        }
        for field in group.fields {
            let value = super::catalog::value_or_default(&field, &values);
            let changed = !same_setting(&value, &field.default_value());
            let hit = SearchHit {
                page_name: super::APP_PAGE.into(),
                place: "",
                group_label: group.label.clone(),
                edit_target: EditTarget::App {
                    field: field.name.clone(),
                },
                destination: Destination::App,
                field,
                value,
                held: true,
                columns: Vec::new(),
            };
            cells.extend(app_row(&hit, changed, index == 0));
        }
        // The first group is apart from the others, and a line parts those.
        let part = if index > 0 { &mut others } else { &mut column };
        if !part.is_empty() {
            part.push(line_between());
        }
        part.push(Widget::Grid(Grid {
            columns: 3,
            widths: APP_COLUMNS.to_vec(),
            rows: RowHeight::Control(Gap::Small),
            gap: Gap::Small,
            children: cells,
        }));
    }
    column.push(Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::Medium,
        padding: Gap::None,
        children: others,
    }));
    scrolled(PANE_SCROLL, height, Gap::Large, column)
}

/// The line between two groups of the Appearance page. The page's cells start where a focus ring
/// would, so its ends are a ring's width in, under those of the line below the scopes.
fn line_between() -> Widget<'static, ChromeMessage> {
    let ring = Track::Length(LengthToken::FocusWidth);
    Widget::Grid(Grid {
        columns: 3,
        widths: vec![ring, Track::Fill, ring],
        rows: RowHeight::Fit,
        gap: Gap::None,
        children: vec![Widget::Fill, Widget::Divider, Widget::Fill],
    })
}

/// The cells of the app's setting `hit`: a dot if it is `changed`, its label, larger for one of the
/// main settings, and its control.
fn app_row(hit: &SearchHit, changed: bool, is_main: bool) -> [Widget<'static, ChromeMessage>; 3] {
    let name = &hit.field.name;
    let dot = Widget::Dot(Dot {
        key: app_dot(name),
        label: format!("{}, changed", hit.field.label).into(),
        faint: false,
        on_press: Some(ChromeMessage::OpenOrigin(name.clone())),
    });
    let style = if is_main {
        TextStyle::Lead
    } else {
        TextStyle::Body
    };
    let control = search_control(Key::named(name), hit, None);
    [
        if changed { dot } else { blank() },
        Widget::styled(hit.field.label.clone(), style),
        // A row, so the control keeps its own width in the last column.
        row(Gap::None, vec![control]),
    ]
}

/// A cell of a grid with nothing in it.
fn blank() -> Widget<'static, ChromeMessage> {
    Widget::text("")
}

/// The line over the preview: what it is, and `chart`, the one it is of.
pub(crate) fn preview_title(chart: String) -> Widget<'static, ChromeMessage> {
    row(
        Gap::Small,
        vec![
            Widget::styled("Preview", TextStyle::Muted),
            Widget::Fill,
            Widget::styled(chart, TextStyle::Muted),
        ],
    )
}

/// Builds live, editable Search results (`docs/SETTINGS.md` §7): under each page's name, where its
/// changes apply and the way to it, then the settings found there.
pub(crate) fn search_tree(
    results: &SearchResults,
    height: f32,
    draft: Option<&(EditTarget, String)>,
) -> Widget<'static, ChromeMessage> {
    if results.hits.is_empty() {
        return no_results(results.nearest.as_deref(), height);
    }
    let mut cells = Vec::new();
    let mut page = None;
    for (index, hit) in results.hits.iter().enumerate() {
        if page != Some(&hit.destination) {
            if page.is_some() {
                // An empty row, which sets the pages apart.
                cells.extend((0..SEARCH_COLUMNS).map(|_| blank()));
            }
            page = Some(&hit.destination);
            let open = button(
                SEARCH_OPEN.child(index as u64),
                "All settings",
                ButtonKind::Quiet,
                ChromeMessage::Open(hit.destination.clone()),
            );
            cells.extend([
                Widget::styled(hit.page_name.clone(), TextStyle::Strong),
                Widget::styled(hit.place, TextStyle::Muted),
                row(Gap::None, vec![Widget::Fill, open]),
            ]);
        }
        let control = search_control(search_control_key(index), hit, draft);
        cells.extend([
            Widget::text(hit.field.label.clone()),
            // A row, so the control keeps its own width.
            row(Gap::None, vec![control]),
            blank(),
        ]);
    }
    let grid = Widget::Grid(Grid {
        columns: SEARCH_COLUMNS,
        widths: Vec::new(),
        rows: RowHeight::Fit,
        gap: Gap::Medium,
        children: cells,
    });
    scrolled(PANE_SCROLL, height, Gap::None, vec![grid])
}

/// Search's page when nothing matches, in the middle: that, and `nearest` to search for instead.
fn no_results(nearest: Option<&str>, height: f32) -> Widget<'static, ChromeMessage> {
    let centred = |widget| row(Gap::None, vec![Widget::Fill, widget, Widget::Fill]);
    let mut items = vec![
        blank(),
        centred(Widget::styled("No settings match", TextStyle::Strong)),
    ];
    if let Some(nearest) = nearest {
        items.push(centred(button(
            NEAREST_BUTTON,
            format!("Search \u{201c}{nearest}\u{201d}"),
            ButtonKind::Secondary,
            ChromeMessage::UseNearest(nearest.to_owned()),
        )));
    }
    scrolled(PANE_SCROLL, height, Gap::Large, items)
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
            on_toggle: Some(Handler::new(move |on| {
                ChromeMessage::set(target.clone(), Setting::Bool(on))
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
            draft_control(key, hit, text, saved)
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
        sends_shown: !hit.held,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            ChromeMessage::set(
                target.clone(),
                Setting::Str(columns.get(index).cloned().unwrap_or_default()),
            )
        })),
    })
}

/// A text field that commits on Enter, Done or losing the focus, so a partial name never reaches
/// a plugin or the Undo history.
fn draft_control(
    key: Key,
    hit: &SearchHit,
    text: &str,
    saved: &str,
) -> Widget<'static, ChromeMessage> {
    let target = hit.edit_target.clone();
    let (changed, saved) = (text != saved, saved.to_owned());
    let submit = ChromeMessage::set(target.clone(), Setting::Str(text.to_owned()));
    let input = Widget::TextField(TextField {
        key,
        text: text.to_owned().into(),
        label: hit.field.label.clone().into(),
        placeholder: "".into(),
        look: FieldLook::Box,
        on_change: Some(Handler::new(move |text| ChromeMessage::Draft {
            target: target.clone(),
            changed: text != saved,
            text,
        })),
        on_submit: (changed || !hit.held).then(|| submit.clone()),
    });
    if changed {
        row(
            Gap::Small,
            vec![
                input,
                button(done_key(key), "Done", ButtonKind::Quiet, submit),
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
        sends_shown: !hit.held,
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
            ChromeMessage::set(target.clone(), Setting::Int(clamped))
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
        sends_shown: !hit.held,
        min,
        max,
        step,
        unit: unit.to_owned().into(),
        label: hit.field.label.clone().into(),
        on_change: Some(Handler::new(move |next: f64| {
            ChromeMessage::set(target.clone(), Setting::F64(next))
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
        sends_shown: !hit.held,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            let value = values.get(index).cloned().unwrap_or_default();
            ChromeMessage::set(target.clone(), Setting::Str(value))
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
        sends_shown: !hit.held,
        label: hit.field.label.clone().into(),
        on_select: Some(Handler::new(move |index: usize| {
            let style = LineStyle::ALL
                .get(index)
                .copied()
                .unwrap_or(LineStyle::Solid);
            ChromeMessage::set(target.clone(), Setting::Str(style.name().to_owned()))
        })),
    })
}

/// A colour's square and name, which opens the picker, as in a form.
fn colour_search_control(key: Key, hit: &SearchHit) -> Widget<'static, ChromeMessage> {
    let (value, default) = hit.colours().unwrap_or_default();
    Widget::SwatchField(SwatchField {
        key,
        // A damaged file's text is no colour: the name says so.
        paint: Paint::from_setting(value).unwrap_or(Paint::Token(ColorToken::Text)),
        name: colour_label(value).into(),
        label: hit.field.label.clone().into(),
        on_press: Some(ChromeMessage::PickColour {
            target: hit.edit_target.clone(),
            value: value.to_owned(),
            default: default.to_owned(),
            held: hit.held,
        }),
    })
}

/// The key of the control of the result at `index` in Search.
pub(super) fn search_control_key(index: usize) -> Key {
    SEARCH_CONTROL.child(index as u64)
}

/// The key of the button that sends what was typed in the text field `field` of a result.
pub(super) fn done_key(field: Key) -> Key {
    field.child(2)
}

fn line_style_label(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Solid => "Solid",
        LineStyle::Dashed => "Dashed",
        LineStyle::Dotted => "Dotted",
    }
}

/// Builds the "Why this value?" page (`docs/SETTINGS.md` §7): each field's value and where it is
/// set. The row of the field called `open` shows the values that one covers under it.
pub(crate) fn why_tree(
    entries: &[WhyEntry],
    open: Option<&str>,
    height: f32,
) -> Widget<'static, ChromeMessage> {
    if entries.is_empty() {
        let none = Widget::styled("No settings", TextStyle::Muted);
        return scrolled(PANE_SCROLL, height, Gap::None, vec![none]);
    }
    let headings = ["Setting", "Value", "Set by", ""];
    let mut cells: Vec<_> = headings
        .map(|heading| Widget::styled(heading, TextStyle::Muted))
        .into();
    for (index, entry) in entries.iter().enumerate() {
        let is_open = open == Some(entry.field.as_str());
        cells.extend([
            Widget::text(entry.label.clone()),
            Widget::text(entry.winner.value.clone()),
            Widget::text(entry.winner.place.clone()),
        ]);
        if entry.covered.is_empty() {
            cells.push(row_end());
            continue;
        }
        let toggle = Widget::Button(Button {
            key: WHY_OPEN.child(index as u64),
            label: "Details".into(),
            icon: ButtonIcon::Only(if is_open {
                Icon::CHEVRON_DOWN
            } else {
                Icon::CHEVRON_RIGHT
            }),
            kind: ButtonKind::Quiet,
            on_press: Some(ChromeMessage::OpenWhy(
                (!is_open).then(|| entry.field.clone()),
            )),
        });
        let mut end = vec![Widget::Fill];
        if is_open && let Some(target) = &entry.winner.reset {
            end.push(why_reset(index, 0, target.clone()));
        }
        end.push(toggle);
        cells.push(row(Gap::Small, end));
        if is_open {
            for (rank, source) in entry.covered.iter().enumerate() {
                cells.extend(covered_cells(index, rank + 1, source));
            }
        }
    }
    scrolled(
        PANE_SCROLL,
        height,
        Gap::None,
        vec![Widget::Grid(Grid {
            columns: headings.len(),
            widths: vec![Track::Fill, Track::Fill, Track::Fill],
            // With the gap, 40 px a row.
            rows: RowHeight::Control(Gap::Small),
            gap: Gap::Small,
            children: cells,
        })],
    )
}

/// The end of a row with nothing there. A grid gives a row of only texts no room for a control, and
/// this isn't one, so every row of the table is as tall. Its two gaps are about as wide as the
/// button that opens a row, so the columns stay where they are when no row has one.
fn row_end() -> Widget<'static, ChromeMessage> {
    row(Gap::Large, vec![blank(), blank(), blank()])
}

/// The row of a value that another covers.
fn covered_cells(
    index: usize,
    rank: usize,
    source: &WhySource,
) -> [Widget<'static, ChromeMessage>; 4] {
    let muted = |text: &str| Widget::styled(text.to_owned(), TextStyle::Muted);
    let reset = source.reset.clone();
    let reset = reset.map_or_else(row_end, |target| {
        row(
            Gap::None,
            vec![Widget::Fill, why_reset(index, rank, target)],
        )
    });
    [blank(), muted(&source.value), muted(&source.place), reset]
}

/// Reset for the value `rank` down from the top of field `index`.
fn why_reset(index: usize, rank: usize, target: EditTarget) -> Widget<'static, ChromeMessage> {
    button(
        WHY_RESET.child(index as u64).child(rank as u64),
        "Reset",
        ButtonKind::Quiet,
        ChromeMessage::reset(target),
    )
}

/// How wide the card's text is at least, in multiples of the text size, which makes the card
/// 264 pixels wide.
const ORIGIN_EMS: f32 = 17.85;

/// The card a changed value's dot opens: where the value was set, the values it covers, then what
/// can be done with it, one action under another.
pub(crate) fn origin_tree(origin: &Origin) -> Widget<'static, ChromeMessage> {
    let nothing = || row(Gap::None, Vec::new());
    let cells = origin.values.iter().flat_map(|value| {
        let label = Widget::styled(value.label.clone(), TextStyle::Muted);
        // The empty column sets the values further from their labels than the rows are apart.
        [label, nothing(), origin_value(value)]
    });
    let values = Widget::Grid(Grid {
        columns: 3,
        widths: vec![Track::Fit, Track::Length(LengthToken::SmallSpace)],
        rows: RowHeight::Fit,
        gap: Gap::Small,
        children: cells.collect(),
    });
    let set = Widget::styled(origin.set.clone(), TextStyle::Strong);
    // Starts where the words of the buttons under it do.
    let mut parts = vec![Widget::Grid(Grid {
        columns: 2,
        widths: vec![
            Track::Length(LengthToken::MediumSpace),
            Track::Ems(ORIGIN_EMS),
        ],
        rows: RowHeight::Fit,
        gap: Gap::None,
        children: vec![nothing(), column(Gap::Medium, vec![set, values])],
    })];
    let actions = origin_actions(origin);
    if !actions.is_empty() {
        parts.push(column(Gap::None, actions));
    }
    // The screen draws a line from edge to edge in this gap.
    column(Gap::Large, parts)
}

/// The first of the card's actions, if it has any.
pub(super) fn first_action(origin: &Origin) -> Option<Key> {
    let moves = (!origin.moves.is_empty()).then(|| ORIGIN_MOVE.child(0));
    origin.reset.as_ref().map(|_| ORIGIN_RESET).or(moves)
}

/// What the card offers: Reset, unless a preset set the value, then the charts to move it to.
fn origin_actions(origin: &Origin) -> Vec<Widget<'static, ChromeMessage>> {
    let action = |key, label, message| button(key, label, ButtonKind::Quiet, message);
    let reset = origin.reset.clone().map(|target| {
        let message = ChromeMessage::reset(target);
        action(ORIGIN_RESET, "Reset".to_owned(), message)
    });
    let moves = origin.moves.iter().enumerate().map(|(index, moved)| {
        let message = ChromeMessage::Act(Action::Move(Move::clone(moved)));
        action(ORIGIN_MOVE.child(index as u64), moved.label(), message)
    });
    reset.into_iter().chain(moves).collect()
}

/// A value in the card, after a square of it if it's a colour.
fn origin_value(value: &OriginValue) -> Widget<'static, ChromeMessage> {
    let text = Widget::text(value.text.clone());
    let Some(paint) = value.paint else {
        return text;
    };
    let square = Widget::Swatch(Swatch {
        key: ORIGIN_COLOUR,
        paint,
        label: "".into(),
        on_press: None,
    });
    row(Gap::Small, vec![square, text])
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

fn column(
    gap: Gap,
    children: Vec<Widget<'static, ChromeMessage>>,
) -> Widget<'static, ChromeMessage> {
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap,
        padding: Gap::None,
        children,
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
