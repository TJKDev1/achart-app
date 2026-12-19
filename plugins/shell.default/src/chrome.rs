//! `achart-ui` chrome widget trees and the corner price readout for `shell.default`.
//!
//! The top bar, the left drawing-tools rail and the right dock header build on `achart-ui`
//! widgets so every bundled theme and overlay restyles them through tokens. The top bar follows
//! the final design: the symbol, the timeframes, Indicators, then Search, Layout and Settings at
//! the right. A control shows only when what it runs exists (#90). The corner price readout draws raw
//! [`Command`]s using theme tokens and `plugin/shell.default/readout-size` (DESIGN-SYSTEM §2, §3).

use std::borrow::Cow;

use achart_sdk::core::WindowId;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};
use achart_sdk::shell::{Installed, InstalledCommand, Item, WindowChart, WindowPanel, WindowView};
use achart_sdk::view::LinkGroup;
use achart_ui::{
    Axis, Button, ButtonKind, Gap, Key, Menu, MenuItem, MenuTrigger, Stack, TextStyle, Widget,
};

use crate::layout::{Metrics, READOUT_WEIGHT, Strip, ui_run};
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

/// The timeframes the top bar shows side by side, as `(timeframe, label)`: the final design's
/// 15m 1h 4h 1D.
pub(crate) const TIMEFRAMES: [(&str, &str); 4] =
    [("15m", "15m"), ("1h", "1h"), ("4h", "4h"), ("1d", "1D")];
/// The other timeframes, in the More menu after them.
pub(crate) const MORE_TIMEFRAMES: [&str; 2] = ["1m", "5m"];
/// The plugin id prefix of drawing tools, whose commands fill the left rail.
pub(crate) const TOOL_PREFIX: &str = "tool.";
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

const KEY_DOCK_TABS: Key = Key::named("dock.tabs");
/// Close button for the active docked panel; `"×"` is its visible glyph and the key identifies it.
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

/// One drawing tool in the left rail: a command of a `tool.*` plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tool {
    pub(crate) command: CommandRef,
    pub(crate) label: String,
}

/// The drawing tools `installed` offers: every command of a `tool.*` plugin, in install order.
/// The rail stays hidden while this is empty, so no tool is faked before the A2 plugins exist.
pub(crate) fn tools(installed: &Installed) -> Vec<Tool> {
    installed
        .commands
        .iter()
        .filter_map(|command| {
            let plugin = command.plugin.as_deref()?;
            plugin.starts_with(TOOL_PREFIX).then(|| Tool {
                command: CommandRef {
                    plugin: Some(plugin.to_owned()),
                    id: command.id.clone(),
                },
                label: command_label(command).to_owned(),
            })
        })
        .collect()
}

/// Whether the app declared command `id` in `installed`.
pub(crate) fn has_app_command(installed: &Installed, id: &str) -> bool {
    installed
        .commands
        .iter()
        .any(|command| command.plugin.is_none() && command.id == id)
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
    SetLink(Option<LinkGroup>),
    SplitRight,
    SplitBelow,
    CloseChart,
    NewWindow,
    MoveChartTo(WindowId),
    ToggleToolbar,
    TogglePanels,
    OpenPanel(String),
    SelectPanel(usize),
    ClosePanel(u64),
}

/// What the top bar draws from besides the window: the installed commands and panels, the other
/// windows a chart can move to, and whether any drawing tool exists.
pub(crate) struct TopBar<'a> {
    pub(crate) installed: &'a Installed,
    pub(crate) other_windows: &'a [WindowId],
    pub(crate) has_tools: bool,
}

/// Builds the top bar widget tree for `view`: the chart's group at the left (symbol, chart tabs,
/// timeframes, Indicators, link) and the app's at the right (Search, Layout, Settings).
pub(crate) fn top_bar_tree(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let active = state.active_chart(view);
    let mut chart = vec![symbol_button(active)];
    if view.charts.len() > 1 {
        chart.push(chart_tabs(view, state));
    }
    let mut children = vec![group(chart)];
    if let Some(active) = active {
        children.push(group(vec![
            timeframe_segments(active),
            more_timeframes_menu(active),
        ]));
        if has_app_command(bar.installed, ADD_COMMAND) {
            children.push(quiet_button(
                KEY_INDICATORS,
                "Indicators",
                Some(Message::Run(CommandRef::app(ADD_COMMAND))),
            ));
        }
        if view.charts.len() > 1 || !bar.other_windows.is_empty() || active.link.is_some() {
            children.push(link_menu(active));
        }
    }
    children.push(Widget::Fill);
    let mut app = vec![
        Widget::button(KEY_SEARCH, "Search", Message::Search),
        layout_menu(view, state, active, bar),
    ];
    if has_app_command(bar.installed, SETTINGS_COMMAND) {
        app.push(quiet_button(
            KEY_SETTINGS,
            "Settings",
            Some(Message::Run(CommandRef::app(SETTINGS_COMMAND))),
        ));
    }
    children.push(group(app));
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Medium,
        padding: Gap::None,
        children,
    })
}

/// Builds the left rail: one quiet button per drawing tool, in a column.
pub(crate) fn toolbar_tree(tools: &[Tool]) -> Widget<'static, Message> {
    let children = tools
        .iter()
        .map(|tool| {
            quiet_button(
                tool_key(&tool.command),
                tool.label.clone(),
                Some(Message::Run(tool.command.clone())),
            )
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
            quiet_button(KEY_DOCK_CLOSE, "×", Some(Message::ClosePanel(active.node))),
        ],
    })
}

/// Draws a surface-1 chrome strip (`top_bar`, `toolbar`, `dock_header`) with one divider edge.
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
    let price = chart.readout.as_deref().filter(|text| !text.is_empty());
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
        // The symbol in `size.text-lg` and `weight.strong`, the timeframe muted after it on the
        // same baseline, as in the final design's price header.
        let baseline = y + metrics.line_lg * BASELINE_RATIO;
        commands.push(text_command(
            &chart.symbol,
            Point::new(left, baseline),
            Length::Token(LengthToken::TextLg),
            ColorToken::Text,
            Weight::Token(WeightToken::Strong),
        ));
        if !chart.timeframe.is_empty() {
            let symbol_w = strong_width(&chart.symbol, metrics.text_lg, measure);
            commands.push(text_command(
                &chart.timeframe,
                Point::new(left + symbol_w + metrics.space_md, baseline),
                Length::Token(LengthToken::TextSm),
                ColorToken::TextMuted,
                Weight::Token(WeightToken::Text),
            ));
        }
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

/// The four main timeframes side by side, none chosen when the chart is on another one.
fn timeframe_segments(active: &WindowChart) -> Widget<'static, Message> {
    let options = TIMEFRAMES
        .iter()
        .map(|&(_, label)| Cow::Borrowed(label))
        .collect();
    let selected = TIMEFRAMES
        .iter()
        .position(|&(timeframe, _)| timeframe == active.timeframe)
        .unwrap_or(TIMEFRAMES.len());
    Widget::segmented(KEY_TIMEFRAME, "Timeframe", options, selected, |index| {
        Message::SetTimeframe(
            TIMEFRAMES
                .get(index)
                .map_or("", |&(timeframe, _)| timeframe),
        )
    })
}

/// The other timeframes, labelled with the chart's when it is one of them.
fn more_timeframes_menu(active: &WindowChart) -> Widget<'static, Message> {
    let label = MORE_TIMEFRAMES
        .iter()
        .find(|&&timeframe| timeframe == active.timeframe)
        .copied()
        .unwrap_or("More");
    let items = MORE_TIMEFRAMES
        .iter()
        .map(|&timeframe| MenuItem::action(timeframe, Message::SetTimeframe(timeframe)))
        .collect();
    quiet_menu(KEY_MORE_TIMEFRAMES, label.to_owned(), items)
}

fn link_menu(active: &WindowChart) -> Widget<'static, Message> {
    let label = active.link.map_or("Link", link_label);
    let mut items = vec![MenuItem::action("Unlinked", Message::SetLink(None))];
    for &(group, name) in &LINK_GROUPS {
        items.push(MenuItem::action(name, Message::SetLink(Some(group))));
    }
    quiet_menu(KEY_LINK, label.to_owned(), items)
}

/// Splits, windows, the panels to open and the rail and dock toggles. The left rail's old Split,
/// Window and Panels buttons live here, and its Open button was the symbol button again (#72).
fn layout_menu(
    view: &WindowView,
    state: &LayoutState,
    active: Option<&WindowChart>,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let has_chart = active.is_some();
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
    if !bar.installed.panels.is_empty() {
        items.push(MenuItem::separator());
        for panel in &bar.installed.panels {
            let label = if panel.name.is_empty() {
                panel.plugin.clone()
            } else {
                panel.name.clone()
            };
            items.push(MenuItem::action(
                label,
                Message::OpenPanel(panel.plugin.clone()),
            ));
        }
    }
    let mut toggles = Vec::new();
    if bar.has_tools {
        let label = if state.show_toolbar {
            "Hide tools"
        } else {
            "Show tools"
        };
        toggles.push(MenuItem::action(label, Message::ToggleToolbar));
    }
    if !view.panels.is_empty() {
        let label = if state.show_panels {
            "Hide panels"
        } else {
            "Show panels"
        };
        toggles.push(MenuItem::action(label, Message::TogglePanels));
    }
    if !toggles.is_empty() {
        items.push(MenuItem::separator());
        items.extend(toggles);
    }
    quiet_menu(KEY_LAYOUT, "Layout".to_owned(), items)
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

/// The key of a rail button, from its command, so a button keeps its hover when tools before it
/// come or go.
fn tool_key(command: &CommandRef) -> Key {
    let plugin = command.plugin.as_deref().unwrap_or_default();
    Key::named(&format!("tool:{plugin}/{}", command.id))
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
