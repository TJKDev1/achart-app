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
use achart_sdk::shell::{Installed, InstalledCommand, Item, WindowChart, WindowPanel, WindowView};
use achart_sdk::view::LinkGroup;
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, Gap, Key, Menu, MenuItem, MenuTrigger, Stack, TextStyle,
    Widget,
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
/// The rail hides while this is empty.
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
/// before it: Indicators goes, then the timeframe segments and More become one menu, then the
/// link menu goes, then the chart tabs, then the timeframe menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Compact {
    Full,
    NoIndicators,
    TimeframeMenu,
    NoLink,
    NoTabs,
    NoTimeframe,
}

impl Compact {
    /// Every step, roomiest first.
    pub(crate) const ALL: [Self; 6] = [
        Self::Full,
        Self::NoIndicators,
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
    let gap = bar.fit.metrics.space_md;
    let mut chosen = Vec::new();
    for compact in Compact::ALL {
        chosen = chart_controls(view, state, bar, compact);
        let chart_w: f32 = chosen.iter().map(|w| natural_width(w, bar.fit)).sum();
        // The chart controls, Fill and the app group, `space.medium` apart.
        let width = chart_w + gap * float(chosen.len() + 1) + app_w;
        if width <= bar.fit.width {
            break;
        }
    }
    chosen.push(Widget::Fill);
    chosen.push(app);
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Medium,
        padding: Gap::None,
        children: chosen,
    })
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
    if compact < Compact::NoIndicators && has_app_command(bar.installed, ADD_COMMAND) {
        controls.push(quiet_button(
            KEY_INDICATORS,
            "Indicators",
            Some(Message::Run(CommandRef::app(ADD_COMMAND))),
        ));
    }
    let can_link = view.charts.len() > 1 || bar.other_charts || active.link.is_some();
    if compact < Compact::NoLink && can_link {
        controls.push(link_menu(active));
    }
    controls
}

/// The app's controls, one group: Search, Layout and, with the app's command, Settings.
pub(crate) fn app_controls(
    view: &WindowView,
    state: &LayoutState,
    bar: &TopBar<'_>,
) -> Widget<'static, Message> {
    let mut app = vec![
        Widget::button(KEY_SEARCH, "Search", Message::Search),
        layout_menu(view, state, bar),
    ];
    if has_app_command(bar.installed, SETTINGS_COMMAND) {
        app.push(quiet_button(
            KEY_SETTINGS,
            "Settings",
            Some(Message::Run(CommandRef::app(SETTINGS_COMMAND))),
        ));
    }
    group(app)
}

/// How wide `achart-ui` lays `widget` out in a row: a label at `size.text-md` plus
/// `space.medium` on each side; a menu's button adds `space.small` and a chevron of
/// `space.medium`; a row adds its gaps.
pub(crate) fn natural_width(widget: &Widget<'_, Message>, fit: Fit<'_>) -> f32 {
    let Fit {
        metrics, measure, ..
    } = fit;
    let label = |text: &str| text_width(text, metrics.text_md, measure) + 2.0 * metrics.space_md;
    match widget {
        Widget::Button(button) => label(&button.label),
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
        Widget::Text(_)
        | Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill
        | Widget::Divider => 0.0,
    }
}

/// `count` as a float, for multiplying a gap.
fn float(count: usize) -> f32 {
    u16::try_from(count).map_or(f32::from(u16::MAX), f32::from)
}

/// Builds the left rail: one quiet button per drawing tool, in a column.
pub(crate) fn rail_tree(tools: &[Tool]) -> Widget<'static, Message> {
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

/// The price `chart`'s readout shows: its value alone, without the change the View gives
/// beside it, or `None` with no value.
fn readout_value(chart: &WindowChart) -> Option<&str> {
    chart
        .readout
        .as_ref()
        .map(|readout| readout.value.as_str())
        .filter(|text| !text.is_empty())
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
        // The symbol in `size.text-lg` and `weight.strong`, the timeframe muted after it on the
        // same baseline.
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
                &timeframe_label(&chart.timeframe),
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
