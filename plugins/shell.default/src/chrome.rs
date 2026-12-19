//! `achart-ui` chrome widget trees and the corner price readout for `shell.default`.
//!
//! The top bar, the left drawing-tools rail and the right dock header build on `achart-ui`
//! widgets so every bundled theme and overlay restyles them through tokens. The top bar holds the
//! symbol, the timeframes, Indicators and the link menu at the left, and Search, Layout and
//! Settings at the right. A control shows only when what it runs exists, and the left group
//! compacts in a narrow window so the right group always fits. The corner price readout draws raw
//! [`Command`]s using theme tokens and `plugin/shell.default/readout-size` (DESIGN-SYSTEM §2, §3).

use std::borrow::Cow;

use achart_sdk::core::WindowId;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};
use achart_sdk::host::command::Availability;
use achart_sdk::host::source::ConnectionState;
use achart_sdk::shell::{
    Installed, InstalledCommand, Item, WindowChart, WindowPanel, WindowView, ZoneLabel,
};
use achart_sdk::view::{ChangeDirection, LinkGroup, ReadoutChange};
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, Gap, Icon, Key, Menu, MenuItem, MenuTrigger, Stack,
    TextStyle, Widget,
};

use crate::layout::{Metrics, READOUT_WEIGHT, Strip, text_width, ui_run};
use crate::state::LayoutState;

/// Surface ladder steps (DESIGN-SYSTEM §3): chart canvas, chrome strips, floating overlays.
pub(crate) const READOUT_STEP: u8 = 0;
pub(crate) const CHROME_STEP: u8 = 1;
pub(crate) const OVERLAY_STEP: u8 = 2;

/// Fraction of a line's height placed above the text baseline.
pub(crate) const BASELINE_RATIO: f32 = 0.8;

/// Minimum chart area in `space.large` multiples before the corner price readout hides.
const MIN_READOUT_WIDTH_GAPS: f32 = 4.0;
const MIN_READOUT_HEIGHT_GAPS: f32 = 3.0;

/// Tab index 0 in the chart segmented control shows the full split layout (`All`); index `i + 1`
/// isolates `view.charts[i]`.
const ALL_TAB: usize = 0;

/// The timeframes the top bar shows side by side: 15m 1h 4h 1D.
pub(crate) const TIMEFRAMES: [&str; 4] = ["15m", "1h", "4h", "1d"];
/// The other timeframes, in the More menu after them.
pub(crate) const MORE_TIMEFRAMES: [&str; 2] = ["1m", "5m"];
/// Every timeframe, shortest first, for the single menu a narrow top bar shows instead.
const ALL_TIMEFRAMES: [&str; 6] = ["1m", "5m", "15m", "1h", "4h", "1d"];
/// The prefix of the app's chart-type commands, which the series kind follows, as in
/// `chart.type.chart.line` (the engine's `CHART_TYPE_COMMAND`).
pub(crate) const CHART_TYPE_PREFIX: &str = "chart.type.";
/// The app's command that switches between light and dark, on while dark.
pub(crate) const DARK_MODE_COMMAND: &str = "dark-mode";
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
const KEY_TABS: Key = Key::named("top.tabs");
const KEY_TIMEFRAME: Key = Key::named("top.timeframe");
const KEY_MORE_TIMEFRAMES: Key = Key::named("top.more-timeframes");
const KEY_INDICATORS: Key = Key::named("top.indicators");
const KEY_LINK: Key = Key::named("top.link");
const KEY_SEARCH: Key = Key::named("top.search");
const KEY_LAYOUT: Key = Key::named("top.layout");
const KEY_SETTINGS: Key = Key::named("top.settings");
const KEY_MODE: Key = Key::named("top.mode");
const KEY_CHART_TYPE: Key = Key::named("top.chart-type");

const KEY_DOCK_TABS: Key = Key::named("dock.tabs");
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

/// One drawing tool in the left rail: a tool plugin `Installed` lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tool {
    /// The tool plugin's id.
    pub(crate) plugin: String,
    /// Its name, or its id without one.
    pub(crate) label: String,
    /// What pressing it runs: the plugin's first command the user can run, if any.
    pub(crate) command: Option<CommandRef>,
    /// Whether it is the active tool, which the rail shows as on.
    pub(crate) active: bool,
}

/// The drawing tools `installed` offers: its tool plugins, in its order. The rail hides while
/// this is empty.
pub(crate) fn tools(installed: &Installed) -> Vec<Tool> {
    installed
        .tools
        .iter()
        .map(|tool| Tool {
            plugin: tool.plugin.clone(),
            label: if tool.name.is_empty() {
                tool.plugin.clone()
            } else {
                tool.name.clone()
            },
            command: installed
                .commands
                .iter()
                .find(|command| {
                    command.plugin.as_deref() == Some(tool.plugin.as_str())
                        && command.availability == Availability::Enabled
                })
                .map(|command| CommandRef {
                    plugin: command.plugin.clone(),
                    id: command.id.clone(),
                }),
            active: installed.is_active_tool(&tool.plugin),
        })
        .collect()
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

/// An action triggered by a widget in the top bar, left rail or panel dock header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    OpenSource,
    /// Open the command palette: the app's `palette` command, or the host's palette without it.
    Search,
    /// Run a command of the app or of a plugin.
    Run(CommandRef),
    /// Pick `All` or isolate one chart tab in the window.
    SelectTab(Tab),
    SetTimeframe(&'static str),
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

/// How far the top bar's chart controls give way in a narrow window, each step keeping the ones
/// before it: the source's name and Indicators go, then the chart type, then the timeframe
/// segments and More become one menu, then the link menu goes, then the chart tabs, then the
/// timeframe menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Compact {
    Full,
    NoIndicators,
    NoChartType,
    TimeframeMenu,
    NoLink,
    NoTabs,
    NoTimeframe,
}

impl Compact {
    /// Every step, roomiest first.
    pub(crate) const ALL: [Self; 7] = [
        Self::Full,
        Self::NoIndicators,
        Self::NoChartType,
        Self::TimeframeMenu,
        Self::NoLink,
        Self::NoTabs,
        Self::NoTimeframe,
    ];
}

/// Builds the top bar widget tree for `view`: the chart controls at the left and the app
/// controls at the right, with the chart controls compacted as far as `bar.fit` needs.
pub(crate) fn top_bar_tree(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let app = app_controls(view, state, bar);
    let app_w = natural_width(&app, bar.fit);
    let mut chosen = Vec::new();
    for compact in Compact::ALL {
        chosen = chart_controls(view, state, bar, compact);
        if bar_width(&chosen, app_w, bar.fit) <= bar.fit.width {
            break;
        }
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

/// The chart's controls, each a group: the symbol with any chart tabs, the timeframes,
/// Indicators and the link menu, less what `compact` leaves out.
pub(crate) fn chart_controls(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
    compact: Compact,
) -> Vec<Widget<'static, Message>> {
    let active = state.active_chart(view);
    let mut chart = vec![symbol_button(active)];
    if compact < Compact::NoIndicators
        && let Some(source) = active.and_then(source_name)
    {
        chart.push(Widget::styled(source.to_owned(), TextStyle::Muted));
    }
    if view.charts.len() > 1 && compact < Compact::NoTabs {
        chart.push(chart_tabs(view, state));
    }
    let mut controls = vec![group(chart)];
    let Some(active) = active else {
        return controls;
    };
    if compact < Compact::TimeframeMenu {
        controls.push(group(vec![
            timeframe_segments(active),
            more_timeframes_menu(active),
        ]));
    } else if compact < Compact::NoTimeframe {
        controls.push(timeframe_menu(active));
    }
    let types = chart_types(bar.installed);
    if compact < Compact::NoChartType && types.len() > 1 {
        controls.push(chart_type_control(&types));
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

/// The app's controls, one group: Search with the palette's shortcut and Layout, then after a
/// divider the light or dark switch and Settings, each with the app's command.
pub(crate) fn app_controls(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let mut app = vec![search_button(bar.installed), layout_menu(view, state, bar)];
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
    group(app)
}

/// Search, outlined, with the magnifier and the app palette's shortcut as the host labels it
/// for this platform, such as `⌘K` or `Ctrl+K`.
fn search_button(installed: &Installed) -> Widget<'static, Message> {
    let label = match app_command(installed, PALETTE_COMMAND).and_then(InstalledCommand::shortcut) {
        Some(shortcut) => format!("Search {shortcut}"),
        None => "Search".to_owned(),
    };
    Widget::Button(Button {
        key: KEY_SEARCH,
        label: Cow::Owned(label),
        icon: ButtonIcon::Before(Icon::SEARCH),
        kind: ButtonKind::Secondary,
        on_press: Some(Message::Search),
    })
}

/// The chart types side by side, the active chart's chosen, or none when the host marks none.
fn chart_type_control(types: &[ChartType]) -> Widget<'static, Message> {
    let options = types
        .iter()
        .map(|chart_type| Cow::Owned(chart_type.label.clone()))
        .collect();
    let selected = types
        .iter()
        .position(|chart_type| chart_type.on)
        .unwrap_or(types.len());
    let kinds: Vec<String> = types
        .iter()
        .map(|chart_type| chart_type.kind.clone())
        .collect();
    Widget::segmented(
        KEY_CHART_TYPE,
        "Chart type",
        options,
        selected,
        move |index| {
            // An index past the types (the segment's "none chosen") reads as the last.
            let kind = kinds.get(index).or_else(|| kinds.last());
            Message::SetChartType(kind.cloned().unwrap_or_default())
        },
    )
}

/// How wide `achart-ui` lays `widget` out in a row: a label at `size.text-md` plus
/// `space.medium` on each side, and an icon and `space.small` before it; an icon alone is a
/// square one control high; a menu's button adds `space.small` and a chevron of
/// `space.medium`; text is its width; a divider is a thin line; a row adds its gaps.
pub(crate) fn natural_width(widget: &Widget<'_, Message>, fit: Fit<'_>) -> f32 {
    let Fit {
        metrics, measure, ..
    } = fit;
    let label = |text: &str| text_width(text, metrics.text_md, measure) + 2.0 * metrics.space_md;
    match widget {
        Widget::Button(button) => match button.icon {
            ButtonIcon::None => label(&button.label),
            ButtonIcon::Before(_) => metrics.icon + metrics.space_sm + label(&button.label),
            ButtonIcon::Only(_) => metrics.control,
        },
        Widget::Text(text) => text_width(&text.content, metrics.text_md, measure),
        Widget::Divider => metrics.thin,
        Widget::Menu(menu) => match &menu.trigger {
            MenuTrigger::Button { label: text, .. } => {
                label(text) + metrics.space_sm + metrics.space_md
            }
            MenuTrigger::Context(_) => 0.0,
        },
        Widget::Segmented(choices) => choices.options.iter().map(|option| label(option)).sum(),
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
        Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill => 0.0,
    }
}

/// `count` as a float, for multiplying a gap.
fn float(count: usize) -> f32 {
    u16::try_from(count).map_or(f32::from(u16::MAX), f32::from)
}

/// Builds the left rail: one button per drawing tool, in a column, the active tool's shown as
/// on. A tool with no command the user can run is greyed.
pub(crate) fn rail_tree(tools: &[Tool]) -> Widget<'static, Message> {
    let children = tools
        .iter()
        .map(|tool| {
            Widget::Button(Button {
                key: Key::named(&format!("tool:{}", tool.plugin)),
                label: Cow::Owned(tool.label.clone()),
                icon: ButtonIcon::None,
                kind: if tool.active {
                    ButtonKind::On
                } else {
                    ButtonKind::Quiet
                },
                on_press: tool.command.clone().map(Message::Run),
            })
        })
        .collect();
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::Small,
        padding: Gap::None,
        children,
    })
}

/// Builds the right panel dock header widget tree for `active` inside `view`.
pub(crate) fn dock_header_tree(
    view: &WindowView,
    active: &WindowPanel,
) -> Widget<'static, Message> {
    let selected = view
        .panels
        .iter()
        .position(|panel| panel.node == active.node)
        .unwrap_or(0);
    let leading = if view.panels.len() == 1 {
        Widget::styled(panel_title(active).to_owned(), TextStyle::Body)
    } else {
        let options: Vec<Cow<'static, str>> = view
            .panels
            .iter()
            .map(|panel| Cow::Owned(panel_title(panel).to_owned()))
            .collect();
        Widget::segmented(
            KEY_DOCK_TABS,
            "Panels",
            options,
            selected,
            Message::SelectPanel,
        )
    };
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Small,
        padding: Gap::None,
        children: vec![
            leading,
            Widget::Fill,
            Widget::icon_button(
                KEY_DOCK_CLOSE,
                Icon::CLOSE,
                "Close panel",
                Message::ClosePanel(active.node),
            ),
        ],
    })
}

/// Draws a surface-1 chrome strip (`top_bar`, `rail`, `dock_header`) with one divider edge.
pub(crate) fn draw_strip(
    strip: Strip,
    edge: [Point; 2],
    ui_commands: Vec<Command>,
) -> Vec<Command> {
    let mut commands = vec![
        Command::FillRects {
            color: ColorToken::Surface1.into(),
            rects: vec![strip.rect],
        },
        Command::Segments {
            stroke: divider_stroke(),
            segments: vec![edge],
        },
    ];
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

/// The corner readout over a chart: its drawing, and where the chart's legend starts so the
/// readout doesn't cover it.
pub(crate) struct Readout {
    /// The drawing of the symbol, timeframe and price.
    pub(crate) item: Item,
    /// Below the readout and in line with it, from the top-left of the charts' area.
    pub(crate) legend: Point,
}

/// The price `chart`'s readout shows, or `None` with no value.
fn readout_value(chart: &WindowChart) -> Option<&str> {
    chart
        .readout
        .as_ref()
        .map(|readout| readout.value.as_str())
        .filter(|text| !text.is_empty())
}

/// The change beside the price: the amount and, when there is one, the percent, as
/// `+1,822.2 +1.92%`.
fn change_text(change: &ReadoutChange) -> String {
    match &change.percent {
        Some(percent) => format!("{} {percent}", change.amount),
        None => change.amount.clone(),
    }
}

/// The colour a change is written in: `color.up-text` for a rise, `color.down-text` for a fall
/// and `color.text-muted` when the value stayed.
pub(crate) const fn change_color(direction: ChangeDirection) -> ColorToken {
    match direction {
        ChangeDirection::Up => ColorToken::UpText,
        ChangeDirection::Down => ColorToken::DownText,
        ChangeDirection::Flat => ColorToken::TextMuted,
    }
}

/// The name of the source `chart` shows, or `None` without one.
pub(crate) fn source_name(chart: &WindowChart) -> Option<&str> {
    chart
        .source
        .as_ref()
        .map(|source| source.name.as_str())
        .filter(|name| !name.is_empty())
}

/// What the readout writes muted after the symbol: the source's name and the timeframe, as
/// `Kraken · 1h`, or whichever of them there is.
fn readout_detail(chart: &WindowChart) -> Option<String> {
    let timeframe = (!chart.timeframe.is_empty()).then(|| timeframe_label(&chart.timeframe));
    match (source_name(chart), timeframe) {
        (Some(source), Some(timeframe)) => Some(format!("{source} · {timeframe}")),
        (Some(source), None) => Some(source.to_owned()),
        (None, Some(timeframe)) => Some(timeframe.into_owned()),
        (None, None) => None,
    }
}

/// How a connection state reads in the status bar (DESIGN-SYSTEM §4).
pub(crate) const fn connection_label(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Connected => "Connected",
        ConnectionState::Connecting => "Connecting",
        ConnectionState::Reconnecting => "Reconnecting",
        ConnectionState::Offline => "Offline",
        ConnectionState::Error => "Failed",
    }
}

/// The colour a connection state is written in: muted while it is or will be connected, and
/// `color.warning` while it isn't trying or can't.
pub(crate) const fn connection_color(state: ConnectionState) -> ColorToken {
    match state {
        ConnectionState::Connected
        | ConnectionState::Connecting
        | ConnectionState::Reconnecting => ColorToken::TextMuted,
        ConnectionState::Offline | ConnectionState::Error => ColorToken::Warning,
    }
}

/// Draws the status bar in `rect` (DESIGN-SYSTEM §2): on `color.surface-1` under a divider,
/// the source of `chart` and how its connection stands at the left and the time zone at the
/// right, in `size.text-sm`.
pub(crate) fn status_commands(
    rect: Rect,
    chart: Option<&WindowChart>,
    zone: &ZoneLabel,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Vec<Command> {
    let y = rect.y + metrics.border / 2.0;
    let mut texts = Vec::new();
    let baseline = rect.y + metrics.border + metrics.space_sm + metrics.line_sm * BASELINE_RATIO;
    let mut x = rect.x + metrics.space_md;
    let source = chart.and_then(|chart| chart.source.as_ref());
    if let Some(name) = chart.and_then(source_name) {
        texts.push(small_text(
            name,
            Point::new(x, baseline),
            ColorToken::TextMuted,
        ));
        x += text_width(name, metrics.text_sm, measure) + metrics.space_md;
    }
    if let Some(state) = source.and_then(|source| source.connection) {
        texts.push(small_text(
            connection_label(state),
            Point::new(x, baseline),
            connection_color(state),
        ));
    }
    let zone_text = zone_label(zone);
    let zone_w = text_width(&zone_text, metrics.text_sm, measure);
    texts.push(small_text(
        &zone_text,
        Point::new(rect.x + rect.width - metrics.space_md - zone_w, baseline),
        ColorToken::TextMuted,
    ));
    vec![
        Command::FillRects {
            color: ColorToken::Surface1.into(),
            rects: vec![rect],
        },
        Command::Segments {
            stroke: divider_stroke(),
            segments: vec![[Point::new(rect.x, y), Point::new(rect.x + rect.width, y)]],
        },
        Command::Clip {
            offset: Point::new(0.0, 0.0),
            rect,
            commands: texts,
        },
    ]
}

/// How the status bar names the time zone: its name, and its offset after it when the name
/// doesn't already say it, as `Europe/Berlin UTC+02:00` or `UTC`.
pub(crate) fn zone_label(zone: &ZoneLabel) -> String {
    if zone.offset.is_empty() || zone.offset == zone.name {
        zone.name.clone()
    } else if zone.name.is_empty() {
        zone.offset.clone()
    } else {
        format!("{} {}", zone.name, zone.offset)
    }
}

/// Text in `size.text-sm` and `weight.text`.
fn small_text(content: &str, origin: Point, color: ColorToken) -> Command {
    text_command(
        content,
        origin,
        Length::Token(LengthToken::TextSm),
        color,
        Weight::Token(WeightToken::Text),
    )
}

/// Draws the large top-left symbol and price readout over a single shown chart (DESIGN-SYSTEM §2).
///
/// The drawing carries no pointer regions so drags, hovers and clicks pass straight through
/// to the chart underneath. The chart's legend goes below the readout (#69). Uses `plugin/shell.default/readout-size` (32 px default) and weight
/// 300; `Font::Token(FontToken::Ui)` is used until `achart-draw` exposes plugin font tokens.
pub(crate) fn readout_item(
    chart: &WindowChart,
    area: Rect,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Readout> {
    let has_symbol = !chart.symbol.is_empty();
    let price = readout_value(chart);
    if !has_symbol && price.is_none() {
        return None;
    }
    if area.width < MIN_READOUT_WIDTH_GAPS * metrics.space_lg
        || area.height < MIN_READOUT_HEIGHT_GAPS * metrics.space_lg
    {
        return None;
    }
    let left = area.x + metrics.space_lg;
    let mut y = area.y + metrics.space_md;
    let mut commands = Vec::new();
    if has_symbol {
        let baseline = y + metrics.line_lg * BASELINE_RATIO;
        commands.extend(header_commands(
            chart,
            Point::new(left, baseline),
            metrics,
            measure,
        ));
        y += metrics.line_lg;
    }
    if let Some(price) = price {
        if has_symbol {
            y += metrics.space_sm;
        }
        let baseline = y + metrics.line_readout * BASELINE_RATIO;
        commands.push(text_command(
            price,
            Point::new(left, baseline),
            Length::Pixels(metrics.readout_size),
            ColorToken::Text,
            Weight::Number(READOUT_WEIGHT),
        ));
        commands.extend(change_command(
            chart,
            price,
            Point::new(left, baseline),
            metrics,
            measure,
        ));
        y += metrics.line_readout;
    }
    Some(Readout {
        item: Item::Drawing {
            step: READOUT_STEP,
            commands: vec![Command::Clip {
                offset: Point::new(0.0, 0.0),
                rect: area,
                commands,
            }],
            regions: Vec::new(),
        },
        legend: Point::new(left - area.x, y + metrics.space_sm - area.y),
    })
}

/// The readout's first line from `at`: the symbol in `size.text-lg` and `weight.strong`, and
/// the source and timeframe muted after it on the same baseline.
fn header_commands(
    chart: &WindowChart,
    at: Point,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Vec<Command> {
    let mut commands = vec![text_command(
        &chart.symbol,
        at,
        Length::Token(LengthToken::TextLg),
        ColorToken::Text,
        Weight::Token(WeightToken::Strong),
    )];
    if let Some(detail) = readout_detail(chart) {
        let symbol_w = strong_width(&chart.symbol, metrics.text_lg, measure);
        commands.push(text_command(
            &detail,
            Point::new(at.x + symbol_w + metrics.space_md, at.y),
            Length::Token(LengthToken::TextSm),
            ColorToken::TextMuted,
            Weight::Token(WeightToken::Text),
        ));
    }
    commands
}

/// The change `chart`'s readout gives, in `size.text-md` coloured by its direction, after
/// `price` written from `at` and `space.medium`, on the price's baseline.
fn change_command(
    chart: &WindowChart,
    price: &str,
    at: Point,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Command> {
    let change = chart.readout.as_ref()?.change.as_ref()?;
    let price_w = measure
        .measure(&ui_run(
            price,
            metrics.readout_size,
            Weight::Number(READOUT_WEIGHT),
        ))
        .advance
        .max(0.0);
    Some(text_command(
        &change_text(change),
        Point::new(at.x + price_w + metrics.space_md, at.y),
        Length::Token(LengthToken::TextMd),
        change_color(change.direction),
        Weight::Token(WeightToken::Text),
    ))
}

/// The width of `text` at `size` in `weight.strong`.
fn strong_width(text: &str, size: f32, measure: &dyn Measure) -> f32 {
    measure
        .measure(&ui_run(text, size, Weight::Token(WeightToken::Strong)))
        .advance
        .max(0.0)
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
    quiet_button(KEY_OPEN, label.to_owned(), Some(Message::OpenSource))
}

fn chart_tabs(view: &WindowView, state: &LayoutState) -> Widget<'static, Message> {
    let mut options = vec![Cow::Borrowed("All")];
    for (index, chart) in view.charts.iter().enumerate() {
        let label = if chart.symbol.is_empty() {
            format!("Chart {}", index + 1)
        } else {
            chart.symbol.clone()
        };
        options.push(Cow::Owned(label));
    }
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

/// The four main timeframes side by side, none chosen when the chart is on another one.
fn timeframe_segments(active: &WindowChart) -> Widget<'static, Message> {
    let options = TIMEFRAMES
        .iter()
        .map(|timeframe| Cow::Owned(timeframe_label(timeframe).into_owned()))
        .collect();
    let selected = TIMEFRAMES
        .iter()
        .position(|&timeframe| timeframe == active.timeframe)
        .unwrap_or(TIMEFRAMES.len());
    Widget::segmented(KEY_TIMEFRAME, "Timeframe", options, selected, |index| {
        // An index past the four (the segment's "none chosen") reads as the last.
        let [.., last] = TIMEFRAMES;
        Message::SetTimeframe(TIMEFRAMES.get(index).copied().unwrap_or(last))
    })
}

/// The other timeframes, labelled with the chart's when it isn't one of the four.
fn more_timeframes_menu(active: &WindowChart) -> Widget<'static, Message> {
    let other = !active.timeframe.is_empty() && !TIMEFRAMES.contains(&active.timeframe.as_str());
    let label = if other {
        timeframe_label(&active.timeframe).into_owned()
    } else {
        "More".to_owned()
    };
    let items = MORE_TIMEFRAMES
        .iter()
        .map(|&timeframe| MenuItem::action(timeframe, Message::SetTimeframe(timeframe)))
        .collect();
    quiet_menu(KEY_MORE_TIMEFRAMES, label, items)
}

/// Every timeframe in one menu, labelled with the chart's, for a narrow top bar.
fn timeframe_menu(active: &WindowChart) -> Widget<'static, Message> {
    let label = if active.timeframe.is_empty() {
        "Timeframe".to_owned()
    } else {
        timeframe_label(&active.timeframe).into_owned()
    };
    let items = ALL_TIMEFRAMES
        .iter()
        .map(|&timeframe| {
            MenuItem::action(
                timeframe_label(timeframe).into_owned(),
                Message::SetTimeframe(timeframe),
            )
        })
        .collect();
    quiet_menu(KEY_MORE_TIMEFRAMES, label, items)
}

fn link_menu(active: &WindowChart) -> Widget<'static, Message> {
    let label = active.link.map_or("Link", link_label);
    let mut items = vec![MenuItem::action("Unlinked", Message::SetLink(None))];
    for &(group, name) in &LINK_GROUPS {
        items.push(MenuItem::action(name, Message::SetLink(Some(group))));
    }
    quiet_menu(KEY_LINK, label.to_owned(), items)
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
    ] {
        if !section.is_empty() {
            items.push(MenuItem::separator());
            items.extend(section);
        }
    }
    quiet_menu(KEY_LAYOUT, "Layout".to_owned(), items)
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

fn quiet_button(
    key: Key,
    label: impl Into<Cow<'static, str>>,
    on_press: Option<Message>,
) -> Widget<'static, Message> {
    Widget::Button(Button {
        icon: ButtonIcon::None,
        key,
        label: label.into(),
        kind: ButtonKind::Quiet,
        on_press,
    })
}

/// Widgets in a row, `space.small` apart: one group of the top bar.
fn group(mut children: Vec<Widget<'static, Message>>) -> Widget<'static, Message> {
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

fn quiet_menu(
    key: Key,
    label: String,
    items: Vec<MenuItem<'static, Message>>,
) -> Widget<'static, Message> {
    Widget::Menu(Menu {
        key,
        label: Cow::Owned(label.clone()),
        trigger: MenuTrigger::Button {
            label: Cow::Owned(label),
            kind: ButtonKind::Quiet,
        },
        items,
    })
}

pub(crate) fn link_label(group: LinkGroup) -> &'static str {
    LINK_GROUPS
        .iter()
        .find(|&&(candidate, _)| candidate == group)
        .map_or("Link", |&(_, name)| name)
}

pub(crate) fn panel_title(panel: &WindowPanel) -> &str {
    if panel.title.is_empty() {
        &panel.plugin
    } else {
        &panel.title
    }
}
