//! `achart-ui` chrome widget trees and the corner price readout for `shell.default`.
//!
//! The top bar and the right dock header build on `achart-ui`
//! widgets so every bundled theme and overlay restyles them through tokens. The top bar holds the
//! symbol, any chart tabs, the timeframes, the chart type, Indicators and the link menu at the left,
//! and Search, Layout and Settings at the right. A control shows only when what it runs exists, and the left group
//! compacts in a narrow window so the right group always fits. The corner price readout draws raw
//! [`Command`]s using theme tokens and `plugin/shell.default/readout-size` (DESIGN-SYSTEM §2, §3).

use std::borrow::Cow;

use achart_sdk::core::WindowId;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};
use achart_sdk::host::command::Availability;
use achart_sdk::shell::{Installed, InstalledCommand, WindowChart, WindowPanel, WindowView};
use achart_sdk::view::LinkGroup;
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, Gap, Icon, Key, Menu, MenuItem, MenuTrigger, Stack,
    TextStyle, Widget,
};

use crate::layout::{Metrics, Strip, cut, text_width, ui_run};
use crate::look::{Edge, Look, On};
use crate::state::LayoutState;
use crate::trade::{self, KEY_POSITIONS, KEY_TICKET, KEY_TRADE, Part, TradeBar};

/// Surface ladder steps (DESIGN-SYSTEM §3): chart canvas, chrome strips, floating overlays.
pub(crate) const READOUT_STEP: u8 = 0;
pub(crate) const CHROME_STEP: u8 = 1;
pub(crate) const OVERLAY_STEP: u8 = 2;

/// Fraction of a line's height placed above the text baseline.
pub(crate) const BASELINE_RATIO: f32 = 0.8;

/// Tab index 0 in the chart segmented control shows the full split layout (`All`); index `i + 1`
/// isolates `view.charts[i]`.
const ALL_TAB: usize = 0;
/// What that tab says.
const ALL_LABEL: &str = "All";

/// The timeframes the top bar shows side by side where a chart's source has them: 15m 1h 4h 1D.
pub(crate) const TIMEFRAMES: [&str; 4] = ["15m", "1h", "4h", "1d"];
/// The timeframes the bar offers for an app that never lists those of its sources
/// ([`LISTS_TIMEFRAMES`]).
const ANY_TIMEFRAMES: [&str; 8] = ["1m", "5m", "15m", "30m", "1h", "4h", "1d", "1w"];
/// The prefix of the commands the app lists its sources' timeframes with. The source's plugin and the
/// timeframe follow it, as in `chart.timeframe.src.kraken.4h`, and the title is the source's name.
const TIMEFRAME_PREFIX: &str = "chart.timeframe.";
/// The command with which the app says it lists them, also when no source has any.
const LISTS_TIMEFRAMES: &str = "chart.timeframe";
/// The prefix of the app's chart-type commands, which the series kind follows, as in
/// `chart.type.chart.line` (the engine's `CHART_TYPE_COMMAND`).
pub(crate) const CHART_TYPE_PREFIX: &str = "chart.type.";
/// The app's command that switches between light and dark, on while dark.
pub(crate) const DARK_MODE_COMMAND: &str = "dark-mode";
/// The app's command that opens the plugin manager, listed only while a plugin the app needs is
/// removed, and titled with what is.
pub(crate) const REMOVED_COMMAND: &str = "plugins.removed";
/// The app's command listed only while a chart has lost its prices with a removed plugin.
pub(crate) const PRICES_COMMAND: &str = "plugins.prices-removed";
/// The app's command that opens the command palette on every scope.
pub(crate) const PALETTE_COMMAND: &str = "palette";
/// The app's command that opens the command palette on Add.
pub(crate) const ADD_COMMAND: &str = "palette.add";
/// The app's command that opens its settings.
pub(crate) const SETTINGS_COMMAND: &str = "settings";
/// Link groups offered by the Workstation top bar.
pub(crate) const LINK_GROUPS: [(LinkGroup, &str); 4] = [
    (LinkGroup(0), "Link A"),
    (LinkGroup(1), "Link B"),
    (LinkGroup(2), "Link C"),
    (LinkGroup(3), "Link D"),
];

const KEY_OPEN: Key = Key::named("top.open");
pub(crate) const KEY_TABS: Key = Key::named("top.tabs");
const KEY_TIMEFRAME: Key = Key::named("top.timeframe");
const KEY_MORE_TIMEFRAMES: Key = Key::named("top.more-timeframes");
const KEY_INDICATORS: Key = Key::named("top.indicators");
const KEY_LINK: Key = Key::named("top.link");
pub(crate) const KEY_SEARCH: Key = Key::named("top.search");
const KEY_LAYOUT: Key = Key::named("top.layout");
const KEY_SETTINGS: Key = Key::named("top.settings");
const KEY_MODE: Key = Key::named("top.mode");

/// The width of the search field: 180 px at 13 px `size.text-md`.
const SEARCH_EM_WIDTH: f32 = 180.0 / 13.0;
/// The spaces that fill the search button up to that width, and how many of each are enough in any
/// font whose spaces have a width: no-break spaces, then hair spaces for what is left.
const SEARCH_SPACES: [(&str, u16); 2] = [("\u{a0}", 200), ("\u{200a}", 20)];

const KEY_DOCK_TABS: Key = Key::named("dock.tabs");
/// Button that adds to the active docked panel, an icon named after the app's command.
const KEY_DOCK_ADD: Key = Key::named("dock.add");
/// Close button for the active docked panel, an icon named "Close panel".
const KEY_DOCK_CLOSE: Key = Key::named("dock.close-panel");

/// Which chart tab the user picked in the top bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    /// Show the window's full split layout.
    All,
    /// Isolate the chart at this index in `view.charts`.
    Chart(usize),
}

impl Tab {
    pub(crate) const fn from_index(index: usize) -> Self {
        if index == ALL_TAB {
            Self::All
        } else {
            Self::Chart(index - 1)
        }
    }
}

/// A command of the app (`plugin: None`) or of a plugin, by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandRef {
    pub(crate) plugin: Option<String>,
    pub(crate) id: String,
}

impl CommandRef {
    /// The app's command `id`.
    pub(crate) fn app(id: &str) -> Self {
        Self {
            plugin: None,
            id: id.to_owned(),
        }
    }
}

/// The app's command `id` in `installed`, unless the app hid it.
pub(crate) fn app_command<'a>(installed: &'a Installed, id: &str) -> Option<&'a InstalledCommand> {
    installed.commands.iter().find(|command| {
        command.plugin.is_none() && command.id == id && command.availability != Availability::Hidden
    })
}

/// Whether the app declared command `id` in `installed` and shows it.
pub(crate) fn has_app_command(installed: &Installed, id: &str) -> bool {
    app_command(installed, id).is_some()
}

/// One of the app's chart types: what draws a chart's prices, such as candles or a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChartType {
    /// The kind of series, such as `chart.line`.
    pub(crate) kind: String,
    /// Its command's title.
    pub(crate) label: String,
    /// Whether it draws the chart the app shows the type of.
    pub(crate) on: bool,
}

/// The chart types `installed` offers through the app's `chart.type.*` commands, in order.
pub(crate) fn chart_types(installed: &Installed) -> Vec<ChartType> {
    installed
        .commands
        .iter()
        .filter(|command| command.plugin.is_none() && command.availability != Availability::Hidden)
        .filter_map(|command| {
            let kind = command.id.strip_prefix(CHART_TYPE_PREFIX)?;
            Some(ChartType {
                kind: kind.to_owned(),
                label: command_label(command).to_owned(),
                on: command.on == Some(true),
            })
        })
        .collect()
}

/// The timeframes the source of `chart` has, in its order. The app lists them as commands, since the
/// View doesn't have them (achartengine#1050). All the shell knows of the source is its name, so two
/// sources of one name share what they have, each timeframe once.
pub(crate) fn timeframes<'a>(installed: &'a Installed, chart: &WindowChart) -> Vec<&'a str> {
    if !has_app_command(installed, LISTS_TIMEFRAMES) {
        return ANY_TIMEFRAMES.to_vec();
    }
    let mut timeframes = Vec::new();
    for command in &installed.commands {
        if command.plugin.is_none()
            && source_name(chart) == Some(command_label(command))
            && let Some(of_source) = command.id.strip_prefix(TIMEFRAME_PREFIX)
            && let Some((_, timeframe)) = of_source.rsplit_once('.')
            && !timeframes.contains(&timeframe)
        {
            timeframes.push(timeframe);
        }
    }
    timeframes
}

/// Whether a chart lost its prices with a removed plugin, which the app says by listing
/// [`PRICES_COMMAND`]. A chart's readout may then be another series' value, such as volume.
pub(crate) fn price_is_removed(installed: &Installed) -> bool {
    has_app_command(installed, PRICES_COMMAND)
}

/// An action triggered by a widget in the top bar, left rail or panel dock header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    OpenSource,
    /// Open the command palette: the app's `palette` command, or the host's palette without it.
    Search,
    /// Run a command of the app or of a plugin.
    Run(CommandRef),
    /// Make no drawing tool active, so the pointer selects and moves.
    UsePointer,
    /// Pick `All` or isolate one chart tab in the window.
    SelectTab(Tab),
    SetTimeframe(String),
    /// Draw the active chart's prices with this kind of series.
    SetChartType(String),
    SetLink(Option<LinkGroup>),
    SplitRight,
    SplitBelow,
    CloseChart,
    NewWindow,
    MoveChartTo(WindowId),
    ToggleRail,
    TogglePanels,
    OpenPanel(String),
    SelectPanel(usize),
    ClosePanel(u64),
    /// Go to Trade mode, or back to TA.
    SetTrade(bool),
    /// Show the order ticket or the positions, or close them.
    TogglePart(Part),
}

/// What the top bar draws from besides the window: the installed commands and panels, the other
/// windows a chart can move to, whether one of them has a chart, whether any drawing tool exists,
/// and the room it has.
pub(crate) struct TopBar<'a> {
    pub(crate) installed: &'a Installed,
    pub(crate) other_windows: &'a [WindowId],
    /// Another window has a chart, so this window's chart has something to link to.
    pub(crate) other_charts: bool,
    pub(crate) has_tools: bool,
    /// The controls for trading, while Trade is offered.
    pub(crate) trade: Option<TradeBar>,
    pub(crate) fit: Fit<'a>,
}

/// The room the top bar's widgets have, and what measures them.
#[derive(Clone, Copy)]
pub(crate) struct Fit<'a> {
    /// The top bar strip's inner width.
    pub(crate) width: f32,
    pub(crate) metrics: &'a Metrics,
    pub(crate) measure: &'a dyn Measure,
}

/// How far the top bar gives way in a narrow window, each step keeping the ones before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Compact {
    Full,
    /// The room for the longest name among the window's charts goes.
    OwnName,
    /// The source's name goes.
    NoSource,
    /// Search becomes an icon.
    SearchIcon,
    /// The buttons of the order ticket and the positions go.
    NoParts,
    /// The switch between TA and Trade goes. The Layout menu has it too.
    NoTrade,
    NoIndicators,
    NoChartType,
    /// The timeframe segments and More become one menu.
    TimeframeMenu,
    NoLink,
    NoTabs,
    NoTimeframe,
}

impl Compact {
    /// Every step, roomiest first.
    pub(crate) const ALL: [Self; 12] = [
        Self::Full,
        Self::OwnName,
        Self::NoSource,
        Self::SearchIcon,
        Self::NoParts,
        Self::NoTrade,
        Self::NoIndicators,
        Self::NoChartType,
        Self::TimeframeMenu,
        Self::NoLink,
        Self::NoTabs,
        Self::NoTimeframe,
    ];
}

/// Builds the top bar widget tree for `view`: the chart controls at the left and the app
/// controls at the right, compacted as far as `bar.fit` needs. A symbol too long even then is cut.
pub(crate) fn top_bar_tree(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let mut app = Widget::Fill;
    let mut chosen = Vec::new();
    let mut missing = 0.0;
    for compact in Compact::ALL {
        app = app_controls(view, state, bar, compact);
        chosen = chart_controls(view, state, bar, compact);
        missing = bar_width(&chosen, natural_width(&app, bar.fit), bar.fit) - bar.fit.width;
        if missing <= 0.0 {
            break;
        }
    }
    // Nothing is missing, or there is room to spare, unless the last step doesn't fit either.
    if let Some(Widget::Button(symbol)) = chosen.first_mut() {
        let strong = |text: &str| label_width(text, WeightToken::Strong, bar.fit);
        let room = strong(&symbol.label) - missing;
        symbol.label = Cow::Owned(cut(&symbol.label, |text| strong(text) <= room));
    }
    let mut children = with_dividers(chosen);
    children.push(Widget::Fill);
    children.push(app);
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Medium,
        padding: Gap::None,
        children,
    })
}

/// How wide the top bar's row is with the chart controls `chart` and an app group `app_w`
/// wide: the controls with a divider between each two, Fill and the app group, `space.medium`
/// apart.
pub(crate) fn bar_width(chart: &[Widget<'static, Message>], app_w: f32, fit: Fit<'_>) -> f32 {
    let chart_w: f32 = chart.iter().map(|widget| natural_width(widget, fit)).sum();
    let dividers = chart.len().saturating_sub(1);
    // The controls and dividers, then Fill and the app group.
    let children = chart.len() + dividers + 2;
    chart_w
        + fit.metrics.thin * float(dividers)
        + fit.metrics.space_md * float(children - 1)
        + app_w
}

/// `groups` with an upright divider between each two.
fn with_dividers(groups: Vec<Widget<'static, Message>>) -> Vec<Widget<'static, Message>> {
    let mut children = Vec::with_capacity(2 * groups.len());
    for widget in groups {
        if !children.is_empty() {
            children.push(Widget::Divider);
        }
        children.push(widget);
    }
    children
}

/// The chart's controls, each a group: the symbol with its source, any chart tabs, the timeframes,
/// the chart type, Indicators and the link menu, less what `compact` leaves out.
pub(crate) fn chart_controls(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
    compact: Compact,
) -> Vec<Widget<'static, Message>> {
    let active = state.active_chart(view);
    let mut controls = vec![match active {
        // `space.large` is that room here ([`with_name_room`]).
        Some(chart) if compact < Compact::OwnName && view.charts.len() > 1 => {
            row(Gap::Large, vec![name(chart), nothing()])
        }
        Some(chart) if compact < Compact::NoSource => name(chart),
        _ => symbol_button(active),
    }];
    if view.charts.len() > 1 && compact < Compact::NoTabs {
        controls.push(chart_tabs(view, state));
    }
    let Some(active) = active else {
        return controls;
    };
    let timeframes = timeframes(bar.installed, active);
    if !timeframes.is_empty() && compact < Compact::NoTimeframe {
        controls.push(if compact < Compact::TimeframeMenu {
            timeframe_controls(active, &timeframes)
        } else {
            timeframe_menu(active, &timeframes)
        });
    }
    let types = chart_types(bar.installed);
    // The app marks the type of the chart with the keyboard, which isn't the active one until the
    // user does something in a window reopened with a tab chosen.
    let is_its = state.keyboard_chart(view).map(|chart| chart.id) == Some(active.id);
    let marked = types.iter().any(|chart_type| chart_type.on);
    if compact < Compact::NoChartType && types.len() > 1 && marked && is_its {
        controls.push(chart_type_control(types));
    }
    if compact < Compact::NoIndicators && has_app_command(bar.installed, ADD_COMMAND) {
        controls.push(Widget::Button(Button {
            key: KEY_INDICATORS,
            label: Cow::Borrowed("Indicators"),
            icon: ButtonIcon::Before(Icon::PLUS),
            kind: ButtonKind::Quiet,
            on_press: Some(Message::Run(CommandRef::app(ADD_COMMAND))),
        }));
    }
    let can_link = view.charts.len() > 1 || bar.other_charts || active.link.is_some();
    if compact < Compact::NoLink && can_link {
        controls.push(link_menu(active));
    }
    controls
}

/// The app's controls: while Trade is offered a group for it, then a group with Search and Layout and,
/// after a divider, the light or dark switch and Settings, each with the app's command.
pub(crate) fn app_controls(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
    compact: Compact,
) -> Widget<'static, Message> {
    let mut app = vec![
        search_button(compact, bar.fit),
        layout_menu(view, state, bar),
    ];
    let mut icons = Vec::new();
    if let Some(mode) = app_command(bar.installed, DARK_MODE_COMMAND) {
        // The switch shows the mode it switches to: the sun while dark, the moon while light.
        let (icon, label) = if mode.on == Some(true) {
            (Icon::SUN, "Light mode")
        } else {
            (Icon::MOON, "Dark mode")
        };
        icons.push(Widget::icon_button(
            KEY_MODE,
            icon,
            label,
            Message::Run(CommandRef::app(DARK_MODE_COMMAND)),
        ));
    }
    if has_app_command(bar.installed, SETTINGS_COMMAND) {
        icons.push(Widget::icon_button(
            KEY_SETTINGS,
            Icon::SETTING,
            "Settings",
            Message::Run(CommandRef::app(SETTINGS_COMMAND)),
        ));
    }
    if !icons.is_empty() {
        app.push(Widget::Divider);
        app.extend(icons);
    }
    let app = group(app);
    match bar.trade.filter(|_| compact < Compact::NoTrade) {
        Some(trade) => {
            let mut groups = trade::controls(trade, compact < Compact::NoParts);
            groups.push(app);
            row(Gap::Medium, with_dividers(groups))
        }
        None => app,
    }
}

/// Search: an outlined button as wide as a field, in which [`search_field`] goes, or in a narrow
/// window an icon.
fn search_button(compact: Compact, fit: Fit<'_>) -> Widget<'static, Message> {
    let (label, icon) = if compact < Compact::SearchIcon {
        (search_label(fit).into(), ButtonIcon::None)
    } else {
        ("Search".into(), ButtonIcon::Only(Icon::SEARCH))
    };
    Widget::Button(Button {
        key: KEY_SEARCH,
        label,
        icon,
        kind: ButtonKind::Secondary,
        on_press: Some(Message::Search),
    })
}

/// "Search" and the spaces that make its button as wide as the search field: an `achart-ui` button
/// is always as wide as its label. The label isn't drawn ([`Look::Unlabelled`]), but the spaces are
/// in the name a screen reader gets. Remove this once engine #1048 lands, whose button can fill a
/// width.
fn search_label(fit: Fit<'_>) -> String {
    let mut label = "Search".to_owned();
    let mut missing =
        SEARCH_EM_WIDTH * fit.metrics.text_md - label_width(&label, WeightToken::Text, fit);
    for (space, most) in SEARCH_SPACES {
        let width = text_width(space, fit.metrics.text_md, fit.measure);
        let count = (0..most)
            .take_while(|&n| f32::from(n + 1) * width <= missing)
            .count();
        label.push_str(&space.repeat(count));
        missing -= float(count) * width;
    }
    label
}

/// What the search field shows, and how far that starts and ends from the field's edges.
pub(crate) struct SearchField {
    pub(crate) content: Widget<'static, Message>,
    pub(crate) left: f32,
    pub(crate) right: f32,
}

/// The search field's content, muted: the magnifier, its name, and at the end the keys of the app
/// palette's shortcut, each in a cap, if they fit whole.
pub(crate) fn search_field(installed: &Installed, fit: Fit<'_>) -> SearchField {
    let metrics = fit.metrics;
    // Inside the outline. `achart-ui` keeps a focus ring's reach free around the content, and
    // `space.small` after the last cap.
    let inside = metrics.space_md + metrics.thin - metrics.ring;
    let left = inside + metrics.space_sm / 2.0;
    let right = inside - metrics.space_sm;
    let mut children = vec![
        Widget::icon(Icon::SEARCH, TextStyle::Muted),
        Widget::styled("Search", TextStyle::Muted),
        Widget::Fill,
    ];
    let shortcut = app_command(installed, PALETTE_COMMAND).and_then(InstalledCommand::shortcut);
    if let Some(shortcut) = shortcut {
        let keys = keys(shortcut);
        let room = SEARCH_EM_WIDTH * metrics.text_md - left - right - 2.0 * metrics.ring;
        let name = text_width("Search", metrics.text_md, fit.measure);
        let gaps = float(children.len()) * metrics.space_md;
        if metrics.icon + name + gaps + caps_width(&keys, metrics, fit.measure) <= room {
            children.push(Widget::key_hint(keys, ""));
        }
    }
    SearchField {
        content: Widget::Stack(Stack {
            axis: Axis::Row,
            gap: Gap::Medium,
            padding: Gap::None,
            children,
        }),
        left,
        right,
    }
}

/// How wide `achart-ui` draws `keys`, each in a cap with `space.small` after it. A cap is at least
/// as wide as a line of `size.text-md` is high.
pub(crate) fn caps_width(keys: &[String], metrics: &Metrics, measure: &dyn Measure) -> f32 {
    let cap = |key: &String| {
        let label = text_width(key, metrics.text_xs, measure);
        (label + 2.0 * metrics.space_sm).max(metrics.line_md) + metrics.space_sm
    };
    keys.iter().map(cap).sum()
}

/// The keys of `shortcut` as the host labels it for its platform: `⌘` and `K` of `⌘K`, or `Ctrl`
/// and `K` of `Ctrl+K`. The key can be a plus itself, as in `⌘+` and `Ctrl++`.
pub(crate) fn keys(shortcut: &str) -> Vec<String> {
    // macOS writes the modifiers' signs right before the key.
    let key = shortcut.trim_start_matches(['⌃', '⌥', '⇧', '⌘']);
    if key.len() < shortcut.len() {
        let signs = shortcut.chars().map(String::from);
        let count = shortcut.chars().count() - key.chars().count();
        return signs.take(count).chain([key.to_owned()]).collect();
    }
    let (modifiers, key) = match shortcut.strip_suffix('+') {
        Some(before) => (before.strip_suffix('+'), "+"),
        None => match shortcut.rsplit_once('+') {
            Some((modifiers, key)) => (Some(modifiers), key),
            None => (None, shortcut),
        },
    };
    modifiers
        .into_iter()
        .flat_map(|modifiers| modifiers.split('+'))
        .chain([key])
        .map(str::to_owned)
        .collect()
}

/// What the shell adds to the top bar `achart-ui` drew.
pub(crate) struct Finish {
    /// The controls whose look isn't `achart-ui`'s own.
    pub(crate) looks: Vec<(Key, Look)>,
    /// Where the active chart's tab is while "All" is chosen, whose label is strong and not muted.
    pub(crate) active_tab: Option<TabSpan>,
    /// What goes in the search field.
    pub(crate) search: SearchField,
}

impl Finish {
    /// What the shell adds over `installed` with the chart of `active_tab` active, in a bar with the
    /// room of `fit` and the theme of `lengths`.
    pub(crate) fn of(
        installed: &Installed,
        active_tab: Option<TabSpan>,
        fit: Fit<'_>,
        lengths: &Lengths,
    ) -> Self {
        let on = Look::Toggle(On::of(lengths, Edge::Bottom));
        let named = [
            (KEY_TABS, Look::Quiet),
            (KEY_TIMEFRAME, Look::Quiet),
            (KEY_MORE_TIMEFRAMES, on),
            (KEY_LINK, on),
            (KEY_TRADE, Look::Quiet),
            (KEY_TICKET, on),
            (KEY_POSITIONS, on),
            (KEY_LAYOUT, Look::Quiet),
            (KEY_SEARCH, Look::Unlabelled),
        ];
        let types = chart_types(installed)
            .into_iter()
            .map(|chart_type| (chart_type_key(&chart_type.kind), on));
        Self {
            looks: named.into_iter().chain(types).collect(),
            active_tab,
            search: search_field(installed, fit),
        }
    }
}

/// The key of the button for the chart type `kind`.
fn chart_type_key(kind: &str) -> Key {
    Key::named(&format!("top.chart-type:{kind}"))
}

/// The chart types side by side, the active chart's shown as on: each its icon, or its label when
/// the shell has no icon for it. They are toggles because a segmented control's options hold only
/// text.
fn chart_type_control(types: Vec<ChartType>) -> Widget<'static, Message> {
    let toggles = types
        .into_iter()
        .map(|chart_type| {
            Widget::Button(Button {
                key: chart_type_key(&chart_type.kind),
                label: Cow::Owned(chart_type.label),
                icon: chart_type_icon(&chart_type.kind).map_or(ButtonIcon::None, ButtonIcon::Only),
                kind: if chart_type.on {
                    ButtonKind::On
                } else {
                    ButtonKind::Off
                },
                on_press: Some(Message::SetChartType(chart_type.kind)),
            })
        })
        .collect();
    group(toggles)
}

/// The icon of the kind of series `kind`, if the shell has one.
fn chart_type_icon(kind: &str) -> Option<Icon> {
    match kind {
        "chart.candles" => Some(Icon::CANDLES),
        "chart.line" => Some(Icon::LINE),
        _ => None,
    }
}

/// How wide `achart-ui` lays `widget` out in a row: a label at `size.text-md` plus
/// `space.medium` on each side, and an icon and `space.small` before it; an icon alone is a
/// square one control high; a menu's button adds `space.small` and a chevron of
/// `space.medium`; text is its width; a divider is a thin line; a row adds its gaps.
pub(crate) fn natural_width(widget: &Widget<'_, Message>, fit: Fit<'_>) -> f32 {
    let Fit {
        metrics, measure, ..
    } = fit;
    let label = |text: &str, kind| label_width(text, label_weight(kind), fit);
    match widget {
        Widget::Button(button) => match button.icon {
            ButtonIcon::None => label(&button.label, button.kind),
            ButtonIcon::Before(_) => {
                metrics.icon + metrics.space_sm + label(&button.label, button.kind)
            }
            ButtonIcon::Only(_) => metrics.control,
        },
        Widget::Text(text) => text_width(&text.content, metrics.text_md, measure),
        Widget::Divider => metrics.thin,
        Widget::Menu(menu) => match &menu.trigger {
            MenuTrigger::Button { label: text, kind } => {
                label(text, *kind) + metrics.space_sm + metrics.space_md
            }
            MenuTrigger::Context(_) => 0.0,
        },
        Widget::Segmented(choices) => choices
            .options
            .iter()
            .map(|option| segment_width(option, fit))
            .sum(),
        Widget::Stack(stack) => {
            let gap = match stack.gap {
                Gap::None => 0.0,
                Gap::Small => metrics.space_sm,
                Gap::Medium => metrics.space_md,
                Gap::Large => metrics.space_lg,
            };
            let children: f32 = stack
                .children
                .iter()
                .map(|child| natural_width(child, fit))
                .sum();
            children + gap * float(stack.children.len().saturating_sub(1))
        }
        Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::SwatchField(_)
        | Widget::SwatchTile(_)
        | Widget::Dot(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill => 0.0,
    }
}

/// The weight `achart-ui` writes the label of a button of `kind` in.
fn label_weight(kind: ButtonKind) -> WeightToken {
    if kind == ButtonKind::StrongQuiet {
        WeightToken::Strong
    } else {
        WeightToken::Text
    }
}

/// How wide the option `text` of a segmented control is. It has room for its label in either weight,
/// so that choosing it moves nothing.
fn segment_width(text: &str, fit: Fit<'_>) -> f32 {
    let width = |weight| label_width(text, weight, fit);
    width(WeightToken::Text).max(width(WeightToken::Selected))
}

/// How wide a control with the label `text` in `weight` is: the label at `size.text-md` and
/// `space.medium` on each side.
fn label_width(text: &str, weight: WeightToken, fit: Fit<'_>) -> f32 {
    let run = ui_run(text, fit.metrics.text_md, Weight::Token(weight));
    fit.measure.measure(&run).advance.max(0.0) + 2.0 * fit.metrics.space_md
}

/// `count` as a float, for multiplying a gap.
pub(crate) fn float(count: usize) -> f32 {
    u16::try_from(count).map_or(f32::from(u16::MAX), f32::from)
}

/// The app's command that adds to a panel of the plugin `plugin`, such as a symbol to a watchlist.
/// The dock's header has a button for it if the app offers one.
fn add_command(plugin: &str) -> String {
    format!("{plugin}.add")
}

/// Builds the right panel dock header widget tree for `active` inside `view`: a tab for each panel
/// if there are several, and with the pointer over the header (`is_pointed_at`) the buttons that
/// add to the panel and close it. The name of a panel that is alone is [`dock_title`]'s.
pub(crate) fn dock_header_tree(
    view: &WindowView,
    active: &WindowPanel,
    installed: &Installed,
    is_pointed_at: bool,
) -> Widget<'static, Message> {
    let selected = view
        .panels
        .iter()
        .position(|panel| panel.node == active.node)
        .unwrap_or(0);
    let mut children = Vec::new();
    if view.panels.len() > 1 {
        let options: Vec<Cow<'static, str>> = view
            .panels
            .iter()
            .map(|panel| Cow::Owned(panel_title(panel, installed).to_owned()))
            .collect();
        children.push(Widget::segmented(
            KEY_DOCK_TABS,
            "Panels",
            options,
            selected,
            Message::SelectPanel,
        ));
    }
    children.push(Widget::Fill);
    if is_pointed_at {
        let add = app_command(installed, &add_command(&active.plugin));
        children.extend(add.map(|command| {
            Widget::icon_button(
                KEY_DOCK_ADD,
                Icon::PLUS,
                command_label(command).to_owned(),
                Message::Run(CommandRef::app(&command.id)),
            )
        }));
        children.push(Widget::icon_button(
            KEY_DOCK_CLOSE,
            Icon::CLOSE,
            "Close panel",
            Message::ClosePanel(active.node),
        ));
    }
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::None,
        padding: Gap::None,
        children,
    })
}

/// The name of the panel in the dock when it's the only one, in the pixels of the header's `strip`.
/// One too long for it, or for what the buttons leave while they show (`has_buttons`), ends in an
/// ellipsis. A header with several panels has tabs instead.
pub(crate) fn dock_title(
    view: &WindowView,
    installed: &Installed,
    (strip, has_buttons): (Strip, bool),
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Command> {
    let [panel] = view.panels.as_slice() else {
        return None;
    };
    let weight = Weight::Token(WeightToken::Strong);
    let line = |text: &str| measure.measure(&ui_run(text, metrics.text_sm, weight));
    let buttons = if has_buttons {
        2.0 * metrics.control
    } else {
        0.0
    };
    let room = strip.inner_width(metrics.ring) - buttons;
    let title = cut(panel_title(panel, installed), |text| {
        line(text).advance <= room
    });
    let line = line(&title);
    // `achart-ui` lays the buttons out a focus ring's reach inside the strip.
    let top = metrics.ring + (metrics.control - line.height()) / 2.0;
    Some(text_command(
        &title,
        Point::new(metrics.ring, top + line.ascent),
        Length::Token(LengthToken::TextSm),
        ColorToken::Text,
        weight,
    ))
}

/// Draws a surface-1 chrome strip (`top_bar`, `rail`, `dock_header`), with a divider along `edge`
/// if it has one.
pub(crate) fn draw_strip(
    strip: Strip,
    edge: Option<[Point; 2]>,
    ui_commands: Vec<Command>,
) -> Vec<Command> {
    let mut commands = vec![Command::FillRects {
        color: ColorToken::Surface1.into(),
        rects: vec![strip.rect],
    }];
    commands.extend(edge.map(|edge| Command::Segments {
        stroke: divider_stroke(),
        segments: vec![edge],
    }));
    if !ui_commands.is_empty() && strip.width > 0.0 && strip.height > 0.0 {
        commands.push(Command::Clip {
            offset: strip.origin,
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: strip.width,
                height: strip.height,
            },
            commands: ui_commands,
        });
    }
    commands
}

/// The name of the source `chart` shows, or `None` without one.
pub(crate) fn source_name(chart: &WindowChart) -> Option<&str> {
    chart
        .source
        .as_ref()
        .map(|source| source.name.as_str())
        .filter(|name| !name.is_empty())
}

/// Divider stroke used between chrome surfaces and the chart area.
pub(crate) const fn divider_stroke() -> Stroke {
    Stroke {
        color: Paint::Token(ColorToken::Divider),
        width: Length::Token(LengthToken::ThinLineWidth),
        dash: Dash::SOLID,
    }
}

/// Builds a UI text draw command in `FontToken::Ui`.
pub(crate) fn text_command(
    content: &str,
    origin: Point,
    size: Length,
    color: ColorToken,
    weight: Weight,
) -> Command {
    Command::Text {
        origin,
        content: content.to_owned(),
        size,
        color: Paint::Token(color),
        font: Font::Token(FontToken::Ui),
        weight,
    }
}

fn symbol_button(active: Option<&WindowChart>) -> Widget<'static, Message> {
    let label = active
        .map(|chart| chart.symbol.as_str())
        .filter(|symbol| !symbol.is_empty())
        .unwrap_or("Open");
    Widget::Button(Button {
        icon: ButtonIcon::None,
        key: KEY_OPEN,
        label: Cow::Owned(label.to_owned()),
        kind: ButtonKind::StrongQuiet,
        on_press: Some(Message::OpenSource),
    })
}

/// `metrics` and `lengths` for the top bar of `view`, whose `space.large` is how much shorter the
/// active chart's name is than the longest among the window's charts. The bar keeps that room behind
/// the name, so pressing another chart moves nothing. A gap is the only space of any width that
/// `achart-ui` has, and nothing else in the bar uses this one.
pub(crate) fn with_name_room(
    view: &WindowView,
    state: &LayoutState,
    (metrics, lengths): (&Metrics, &Lengths),
    measure: &dyn Measure,
) -> (Metrics, Lengths) {
    let fit = Fit {
        width: 0.0,
        metrics,
        measure,
    };
    let width = |chart: &WindowChart| natural_width(&name(chart), fit);
    let longest = view.charts.iter().map(width).fold(0.0, f32::max);
    let room = state
        .active_chart(view)
        .map_or(0.0, |chart| longest - width(chart));
    let mut lengths = lengths.clone();
    lengths.set_length(LengthToken::LargeSpace, room);
    let metrics = Metrics {
        space_lg: room,
        ..*metrics
    };
    (metrics, lengths)
}

/// `children` side by side, `gap` apart.
fn row(gap: Gap, children: Vec<Widget<'static, Message>>) -> Widget<'static, Message> {
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap,
        padding: Gap::None,
        children,
    })
}

/// A widget without a size, behind which a row has its gap.
fn nothing() -> Widget<'static, Message> {
    row(Gap::None, Vec::new())
}

/// The symbol of `chart`, which opens a source, with the source's name, muted, after it. The button's
/// own padding sets them apart. Room for three times `space.small` follows, since the name has no
/// padding of its own.
fn name(chart: &WindowChart) -> Widget<'static, Message> {
    let symbol = symbol_button(Some(chart));
    let Some(source) = source_name(chart) else {
        return symbol;
    };
    let source = Widget::styled(source.to_owned(), TextStyle::Muted);
    row(
        Gap::Small,
        vec![
            row(Gap::None, vec![symbol, source]),
            nothing(),
            nothing(),
            nothing(),
        ],
    )
}

/// What the tabs of the charts of `view` say: each chart's symbol, with its timeframe when another
/// chart has the same symbol, and its place among those that would still say the same, as
/// `BTC/USD 1h · 2`.
fn tab_labels(view: &WindowView) -> Vec<String> {
    let names: Vec<String> = view
        .charts
        .iter()
        .enumerate()
        .map(|(index, chart)| {
            let mut same = view.charts.iter().filter(|one| one.symbol == chart.symbol);
            if chart.symbol.is_empty() {
                format!("Chart {}", index + 1)
            } else if same.nth(1).is_some() && !chart.timeframe.is_empty() {
                format!("{} {}", chart.symbol, timeframe_label(&chart.timeframe))
            } else {
                chart.symbol.clone()
            }
        })
        .collect();
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let same = |one: &&String| *one == name;
            if names.iter().filter(same).count() > 1 {
                let place = names.iter().take(index + 1).filter(same).count();
                format!("{name} · {place}")
            } else {
                name.clone()
            }
        })
        .collect()
}

/// Where a tab is, from the left edge of the tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabSpan {
    pub(crate) x: f32,
    pub(crate) width: f32,
    /// Where its label starts when it is strong, from the tab's left edge.
    pub(crate) label: f32,
}

/// Where the active chart's tab is while "All" is chosen, or `None` with a chart's own tab chosen or
/// without tabs.
pub(crate) fn active_tab(view: &WindowView, state: &LayoutState, fit: Fit<'_>) -> Option<TabSpan> {
    if state.isolated_in(view).is_some() {
        return None;
    }
    let active = state.active_chart(view)?.id;
    let index = view.charts.iter().position(|chart| chart.id == active)?;
    let labels = tab_labels(view);
    let before: f32 = labels
        .iter()
        .take(index)
        .map(|label| segment_width(label, fit))
        .sum();
    let text = labels.get(index)?;
    let width = segment_width(text, fit);
    let strong = label_width(text, WeightToken::Strong, fit) - 2.0 * fit.metrics.space_md;
    Some(TabSpan {
        x: segment_width(ALL_LABEL, fit) + before,
        width,
        label: (width - strong) / 2.0,
    })
}

/// `All`, then each chart's tab.
fn chart_tabs(view: &WindowView, state: &LayoutState) -> Widget<'static, Message> {
    let labels = tab_labels(view).into_iter().map(Cow::Owned);
    let options = std::iter::once(Cow::Borrowed(ALL_LABEL))
        .chain(labels)
        .collect();
    let selected = state
        .isolated_in(view)
        .and_then(|isolated| view.charts.iter().position(|chart| chart.id == isolated.id))
        .map_or(ALL_TAB, |index| index + 1);
    Widget::segmented(KEY_TABS, "Charts", options, selected, |index| {
        Message::SelectTab(Tab::from_index(index))
    })
}

/// How a timeframe reads: a day, week or month count in upper case, as `1D`; minutes and hours
/// as written, as `15m` and `4h`.
pub(crate) fn timeframe_label(timeframe: &str) -> Cow<'_, str> {
    for unit in ['d', 'w'] {
        if let Some(count) = timeframe.strip_suffix(unit)
            && !count.is_empty()
        {
            return Cow::Owned(format!("{count}{}", unit.to_ascii_uppercase()));
        }
    }
    Cow::Borrowed(timeframe)
}

/// Those of `offered` that are among the four main [`TIMEFRAMES`] side by side, none chosen when the
/// chart is on another one, and the others in a menu, labelled with the chart's then. A chart can be on
/// one its source doesn't offer any more, which the menu has alone if there are no others.
fn timeframe_controls(active: &WindowChart, offered: &[&str]) -> Widget<'static, Message> {
    let main: Vec<String> = TIMEFRAMES
        .iter()
        .filter(|timeframe| offered.contains(timeframe))
        .map(|&timeframe| timeframe.to_owned())
        .collect();
    let is_main = |timeframe: &str| main.iter().any(|one| one == timeframe);
    let mut others: Vec<&str> = offered
        .iter()
        .copied()
        .filter(|timeframe| !is_main(timeframe))
        .collect();
    let other = !active.timeframe.is_empty() && !is_main(&active.timeframe);
    if other && others.is_empty() {
        others.push(&active.timeframe);
    }
    let mut controls = Vec::new();
    if !others.is_empty() {
        let chosen = other.then(|| timeframe_label(&active.timeframe).into_owned());
        let items = timeframe_items(&others);
        controls.push(choice_menu(KEY_MORE_TIMEFRAMES, chosen, "More", items));
    }
    if !main.is_empty() {
        controls.insert(0, timeframe_segments(active, main));
    }
    group(controls)
}

/// The timeframes `main` side by side.
fn timeframe_segments(active: &WindowChart, main: Vec<String>) -> Widget<'static, Message> {
    let options = main
        .iter()
        .map(|timeframe| Cow::Owned(timeframe_label(timeframe).into_owned()))
        .collect();
    let selected = main
        .iter()
        .position(|timeframe| *timeframe == active.timeframe)
        .unwrap_or(main.len());
    Widget::segmented(
        KEY_TIMEFRAME,
        "Timeframe",
        options,
        selected,
        move |index| {
            // An index past the last (the segment's "none chosen") reads as the last.
            let picked = main.get(index).or(main.last());
            Message::SetTimeframe(picked.cloned().unwrap_or_default())
        },
    )
}

/// A menu item for each of `timeframes`.
fn timeframe_items(timeframes: &[&str]) -> Vec<MenuItem<'static, Message>> {
    timeframes
        .iter()
        .map(|&timeframe| {
            let label = timeframe_label(timeframe).into_owned();
            MenuItem::action(label, Message::SetTimeframe(timeframe.to_owned()))
        })
        .collect()
}

/// Every timeframe of `offered` in one menu, labelled with the chart's, for a narrow top bar.
fn timeframe_menu(active: &WindowChart, offered: &[&str]) -> Widget<'static, Message> {
    let chosen = Some(timeframe_label(&active.timeframe).into_owned())
        .filter(|timeframe| !timeframe.is_empty());
    let items = timeframe_items(offered);
    choice_menu(KEY_MORE_TIMEFRAMES, chosen, "Timeframe", items)
}

fn link_menu(active: &WindowChart) -> Widget<'static, Message> {
    let chosen = active.link.map(|group| link_label(group).to_owned());
    let mut items = vec![MenuItem::action("Unlinked", Message::SetLink(None))];
    for &(group, name) in &LINK_GROUPS {
        items.push(MenuItem::action(name, Message::SetLink(Some(group))));
    }
    choice_menu(KEY_LINK, chosen, "Link", items)
}

/// Splits, windows, panels to open, and the rail and dock toggles.
fn layout_menu(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let has_chart = state.active_chart(view).is_some();
    let can_close_chart = view.charts.len() > 1;
    let mut items = vec![
        option_item("Split right", has_chart.then_some(Message::SplitRight)),
        option_item("Split below", has_chart.then_some(Message::SplitBelow)),
        option_item(
            "Close chart",
            can_close_chart.then_some(Message::CloseChart),
        ),
        MenuItem::separator(),
        MenuItem::action("New window", Message::NewWindow),
    ];
    if has_chart {
        for &other in bar.other_windows {
            items.push(MenuItem::action(
                format!("To window {}", other.0 + 1),
                Message::MoveChartTo(other),
            ));
        }
    }
    for section in [
        panel_items(bar.installed),
        toggle_items(view, state, bar.has_tools),
        trade::menu_items(bar.trade),
    ] {
        if !section.is_empty() {
            items.push(MenuItem::separator());
            items.extend(section);
        }
    }
    choice_menu(KEY_LAYOUT, None, "Layout", items)
}

/// One item per installed panel, which opens it.
fn panel_items(installed: &Installed) -> Vec<MenuItem<'static, Message>> {
    installed
        .panels
        .iter()
        .map(|panel| {
            let label = if panel.name.is_empty() {
                panel.plugin.clone()
            } else {
                panel.name.clone()
            };
            MenuItem::action(label, Message::OpenPanel(panel.plugin.clone()))
        })
        .collect()
}

/// Show or hide the rail, once a tool exists, and the dock, once a panel is open.
fn toggle_items(
    view: &WindowView,
    state: &LayoutState,
    has_tools: bool,
) -> Vec<MenuItem<'static, Message>> {
    let mut toggles = Vec::new();
    if has_tools {
        let label = if state.show_rail {
            "Hide tools"
        } else {
            "Show tools"
        };
        toggles.push(MenuItem::action(label, Message::ToggleRail));
    }
    if !view.panels.is_empty() {
        let label = if state.show_panels {
            "Hide panels"
        } else {
            "Show panels"
        };
        toggles.push(MenuItem::action(label, Message::TogglePanels));
    }
    toggles
}

fn option_item(
    label: impl Into<Cow<'static, str>>,
    message: Option<Message>,
) -> MenuItem<'static, Message> {
    match message {
        Some(message) => MenuItem::action(label, message),
        None => MenuItem::disabled(label),
    }
}

/// Widgets in a row, `space.small` apart: one group of the top bar.
pub(crate) fn group(mut children: Vec<Widget<'static, Message>>) -> Widget<'static, Message> {
    if children.len() == 1
        && let Some(only) = children.pop()
    {
        return only;
    }
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Small,
        padding: Gap::None,
        children,
    })
}

/// What a command shows: its title, or its id without one.
fn command_label(command: &InstalledCommand) -> &str {
    if command.title.is_empty() {
        &command.id
    } else {
        &command.title
    }
}

/// A menu named by what is `chosen` in it, whose button then looks like one that is on, or else by
/// `name`.
fn choice_menu(
    key: Key,
    chosen: Option<String>,
    name: &'static str,
    items: Vec<MenuItem<'static, Message>>,
) -> Widget<'static, Message> {
    let (label, kind) = match chosen {
        Some(chosen) => (Cow::Owned(chosen), ButtonKind::On),
        None => (Cow::Borrowed(name), ButtonKind::Quiet),
    };
    Widget::Menu(Menu {
        key,
        label: label.clone(),
        trigger: MenuTrigger::Button { label, kind },
        items,
    })
}

pub(crate) fn link_label(group: LinkGroup) -> &'static str {
    LINK_GROUPS
        .iter()
        .find(|&&(candidate, _)| candidate == group)
        .map_or("Link", |&(_, name)| name)
}

/// What the dock calls `panel`: the title it gave with its last drawing, or before the first its
/// plugin's name, or its id without one.
pub(crate) fn panel_title<'a>(panel: &'a WindowPanel, installed: &'a Installed) -> &'a str {
    if !panel.title.is_empty() {
        return &panel.title;
    }
    installed
        .panels
        .iter()
        .find(|other| other.plugin == panel.plugin)
        .map(|other| other.name.as_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(&panel.plugin)
}
