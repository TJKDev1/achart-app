//! `achart-ui` chrome widget trees and the corner price readout for `shell.default`.
//!
//! The top bar, left toolbar rail and right dock header build on `achart-ui` widgets so every
//! bundled theme and overlay restyles them through tokens. The corner price readout draws raw
//! [`Command`]s using theme tokens and `plugin/shell.default/readout-size` (DESIGN-SYSTEM §2, §3).

use std::borrow::Cow;

use achart_sdk::core::WindowId;
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, FontToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Font, Length, Paint, Point, Rect, Stroke, Weight};
use achart_sdk::shell::{Installed, Item, WindowChart, WindowPanel, WindowView};
use achart_sdk::view::LinkGroup;
use achart_ui::{
    Axis, Button, ButtonKind, Gap, Key, Menu, MenuItem, MenuTrigger, Stack, TextStyle, Widget,
};

use crate::layout::{Metrics, READOUT_WEIGHT, Strip, TOOLBAR_ITEMS, ToolbarAction, text_width};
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

/// Standard timeframes offered by the Workstation top bar.
pub(crate) const TIMEFRAMES: [&str; 6] = ["1m", "5m", "15m", "1h", "4h", "1d"];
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
const KEY_LINK: Key = Key::named("top.link");
const KEY_LAYOUT: Key = Key::named("top.layout");
const KEY_PANELS: Key = Key::named("top.panels");
const KEY_PLUGINS: Key = Key::named("top.plugins");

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

/// An action triggered by a widget in the top bar, left toolbar rail or panel dock header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    OpenSource,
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
    PluginManager,
}

/// Builds the top bar widget tree for `view`.
pub(crate) fn top_bar_tree(
    view: &WindowView,
    state: &LayoutState,
    installed: &Installed,
    other_windows: &[WindowId],
) -> Widget<'static, Message> {
    let active = state.active_chart(view);
    let mut children = vec![symbol_button(active)];
    if view.charts.len() > 1 {
        children.push(chart_tabs(view, state));
    }
    children.push(timeframe_menu(active));
    children.push(link_menu(active));
    children.push(Widget::Fill);
    children.push(layout_menu(view, state, active, other_windows));
    children.push(panels_menu(installed));
    children.push(quiet_button(
        KEY_PLUGINS,
        "Plugins",
        Some(Message::PluginManager),
    ));
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Small,
        padding: Gap::None,
        children,
    })
}

/// Builds the left toolbar rail widget tree for `view`.
pub(crate) fn toolbar_tree(view: &WindowView) -> Widget<'static, Message> {
    let has_chart = !view.charts.is_empty();
    let has_panels = !view.panels.is_empty();
    let children = TOOLBAR_ITEMS
        .iter()
        .map(|item| {
            let message = match item.action {
                ToolbarAction::OpenSource => Some(Message::OpenSource),
                ToolbarAction::SplitRight => has_chart.then_some(Message::SplitRight),
                ToolbarAction::NewWindow => Some(Message::NewWindow),
                ToolbarAction::TogglePanels => has_panels.then_some(Message::TogglePanels),
            };
            quiet_button(item.key, item.label, message)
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
        let baseline = y + metrics.line_sm * BASELINE_RATIO;
        commands.push(text_command(
            &chart.symbol,
            Point::new(left, baseline),
            Length::Token(LengthToken::TextSm),
            ColorToken::Text,
            Weight::Token(WeightToken::Strong),
        ));
        if !chart.timeframe.is_empty() {
            let symbol_w = text_width(&chart.symbol, metrics.text_sm, measure);
            commands.push(text_command(
                &chart.timeframe,
                Point::new(left + symbol_w + metrics.space_md, baseline),
                Length::Token(LengthToken::TextSm),
                ColorToken::TextMuted,
                Weight::Token(WeightToken::Text),
            ));
        }
        y += metrics.line_sm;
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
    Widget::button(KEY_OPEN, label.to_owned(), Message::OpenSource)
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

fn timeframe_menu(active: Option<&WindowChart>) -> Widget<'static, Message> {
    let label = active
        .map(|chart| chart.timeframe.as_str())
        .filter(|tf| !tf.is_empty())
        .unwrap_or("Timeframe");
    let items = TIMEFRAMES
        .iter()
        .map(|&tf| option_item(tf, active.is_some().then_some(Message::SetTimeframe(tf))))
        .collect();
    quiet_menu(KEY_TIMEFRAME, label.to_owned(), items)
}

fn link_menu(active: Option<&WindowChart>) -> Widget<'static, Message> {
    let label = active
        .and_then(|chart| chart.link)
        .map_or("Link", link_label);
    let mut items = vec![option_item(
        "Unlinked",
        active.is_some().then_some(Message::SetLink(None)),
    )];
    if active.is_some() {
        for &(group, name) in &LINK_GROUPS {
            items.push(MenuItem::action(name, Message::SetLink(Some(group))));
        }
    }
    quiet_menu(KEY_LINK, label.to_owned(), items)
}

fn layout_menu(
    view: &WindowView,
    state: &LayoutState,
    active: Option<&WindowChart>,
    other_windows: &[WindowId],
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
        for &other in other_windows {
            items.push(MenuItem::action(
                format!("To window {}", other.0 + 1),
                Message::MoveChartTo(other),
            ));
        }
    }
    items.push(MenuItem::separator());
    let toolbar_label = if state.show_toolbar {
        "Hide toolbar"
    } else {
        "Show toolbar"
    };
    items.push(MenuItem::action(toolbar_label, Message::ToggleToolbar));
    if !view.panels.is_empty() {
        let panels_label = if state.show_panels {
            "Hide panels"
        } else {
            "Show panels"
        };
        items.push(MenuItem::action(panels_label, Message::TogglePanels));
    }
    quiet_menu(KEY_LAYOUT, "Layout".to_owned(), items)
}

fn panels_menu(installed: &Installed) -> Widget<'static, Message> {
    let items = if installed.panels.is_empty() {
        vec![MenuItem::disabled("No panels")]
    } else {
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
    };
    quiet_menu(KEY_PANELS, "Panels".to_owned(), items)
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
