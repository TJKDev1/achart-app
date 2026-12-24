//! `achart-ui` chrome widget trees and the corner price readout for `shell.default`.
//!
//! The top bar and the right dock header build on `achart-ui`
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
use achart_sdk::shell::{Installed, InstalledCommand, WindowChart, WindowPanel, WindowView};
use achart_sdk::view::LinkGroup;
use achart_ui::{
    Axis, Button, ButtonIcon, ButtonKind, Gap, Icon, Key, Menu, MenuItem, MenuTrigger, Stack,
    TextStyle, Widget,
};

use crate::layout::{Metrics, Strip, text_width, ui_run};
use crate::look::Look;
use crate::state::LayoutState;

/// Surface ladder steps (DESIGN-SYSTEM §3): chart canvas, chrome strips, floating overlays.
pub(crate) const READOUT_STEP: u8 = 0;
pub(crate) const CHROME_STEP: u8 = 1;
pub(crate) const OVERLAY_STEP: u8 = 2;

/// Fraction of a line's height placed above the text baseline.
pub(crate) const BASELINE_RATIO: f32 = 0.8;

/// Tab index 0 in the chart segmented control shows the full split layout (`All`); index `i + 1`
/// isolates `view.charts[i]`.
const ALL_TAB: usize = 0;

/// The timeframes the top bar shows side by side: 15m 1h 4h 1D.
pub(crate) const TIMEFRAMES: [&str; 4] = ["15m", "1h", "4h", "1d"];
/// The other timeframes, in the More menu after them.
pub(crate) const MORE_TIMEFRAMES: [&str; 4] = ["1m", "5m", "30m", "1w"];
/// Every timeframe, shortest first, for the single menu a narrow top bar shows instead.
const ALL_TIMEFRAMES: [&str; 8] = ["1m", "5m", "15m", "30m", "1h", "4h", "1d", "1w"];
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
const KEY_TABS: Key = Key::named("top.tabs");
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
/// More spaces than any font needs for that, for one whose spaces have no width.
const MOST_SEARCH_SPACES: u16 = 200;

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
/// before it: the source's name and Indicators go, then Search becomes an icon and the chart type
/// goes, then the timeframe segments and More become one menu, then the link menu goes, then the
/// chart tabs, then the timeframe menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Compact {
    Full,
    NoSourceOrIndicators,
    /// Search is an icon from here on.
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
        Self::NoSourceOrIndicators,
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
    let mut app = Widget::Fill;
    let mut chosen = Vec::new();
    for compact in Compact::ALL {
        app = app_controls(view, state, bar, compact);
        chosen = chart_controls(view, state, bar, compact);
        if bar_width(&chosen, natural_width(&app, bar.fit), bar.fit) <= bar.fit.width {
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
    if compact < Compact::NoSourceOrIndicators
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
    // The app marks the type of the chart the user works in, which is the shell's active chart
    // only while one chart shows: the window has one, or a tab isolates one.
    let one_shown = view.charts.len() == 1 || state.isolated_in(view).is_some();
    let marked = types.iter().any(|chart_type| chart_type.on);
    if compact < Compact::NoChartType && types.len() > 1 && marked && one_shown {
        controls.push(chart_type_control(types));
    }
    if compact < Compact::NoSourceOrIndicators && has_app_command(bar.installed, ADD_COMMAND) {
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
    group(app)
}

/// Search: an outlined button as wide as a field, in which [`search_content`] goes, or in a narrow
/// window an icon.
fn search_button(compact: Compact, fit: Fit<'_>) -> Widget<'static, Message> {
    let (label, icon) = if compact < Compact::NoChartType {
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
/// is always as wide as its label. The label isn't drawn ([`Look::Unlabelled`]).
fn search_label(fit: Fit<'_>) -> String {
    let Fit {
        metrics, measure, ..
    } = fit;
    let width = |text: &str| text_width(text, metrics.text_md, measure);
    let missing = SEARCH_EM_WIDTH * metrics.text_md - 2.0 * metrics.space_md - width("Search");
    let space = width("\u{a0}");
    // To the nearest half space.
    let spaces = (0..MOST_SEARCH_SPACES).take_while(|&n| (f32::from(n) + 0.5) * space < missing);
    format!("Search{}", "\u{a0}".repeat(spaces.count()))
}

/// What the search field shows, muted: the magnifier, its name, and at the end the keys of the
/// app palette's shortcut, each in a cap.
pub(crate) fn search_content(installed: &Installed) -> Widget<'static, Message> {
    let mut children = vec![
        Widget::icon(Icon::SEARCH, TextStyle::Muted),
        Widget::styled("Search", TextStyle::Muted),
        Widget::Fill,
    ];
    let shortcut = app_command(installed, PALETTE_COMMAND).and_then(InstalledCommand::shortcut);
    children.extend(shortcut.map(|shortcut| Widget::key_hint(keys(shortcut), "")));
    Widget::Stack(Stack {
        axis: Axis::Row,
        gap: Gap::Medium,
        padding: Gap::None,
        children,
    })
}

/// The keys of `shortcut` as the host labels it for its platform: `⌘` and `K` of `⌘K`, or `Ctrl`
/// and `K` of `Ctrl+K`.
pub(crate) fn keys(shortcut: &str) -> Vec<String> {
    let parts: Vec<String> = shortcut
        .split('+')
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
        .collect();
    match parts.as_slice() {
        // macOS writes the modifiers' signs right before the key.
        [signs] => {
            let key = signs.trim_start_matches(['⌃', '⌥', '⇧', '⌘']);
            let modifiers = signs
                .chars()
                .take(signs.chars().count() - key.chars().count());
            modifiers
                .map(String::from)
                .chain([key.to_owned()])
                .collect()
        }
        _ => parts,
    }
}

/// What the shell adds to the top bar `achart-ui` drew.
pub(crate) struct Finish {
    /// The controls whose look isn't `achart-ui`'s own.
    pub(crate) looks: Vec<(Key, Look)>,
    /// What goes in the search field.
    pub(crate) search: Widget<'static, Message>,
}

impl Finish {
    pub(crate) fn of(installed: &Installed) -> Self {
        let named = [
            (KEY_TIMEFRAME, Look::Quiet),
            (KEY_MORE_TIMEFRAMES, Look::Quiet),
            (KEY_LINK, Look::Quiet),
            (KEY_LAYOUT, Look::Quiet),
            (KEY_SEARCH, Look::Unlabelled),
        ];
        let types = chart_types(installed)
            .into_iter()
            .map(|chart_type| (chart_type_key(&chart_type.kind), Look::Filled));
        Self {
            looks: named.into_iter().chain(types).collect(),
            search: search_content(installed),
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
    let label = |text: &str| text_width(text, metrics.text_md, measure) + 2.0 * metrics.space_md;
    let strong = |text: &str| {
        let run = ui_run(text, metrics.text_md, Weight::Token(WeightToken::Strong));
        measure.measure(&run).advance.max(0.0) + 2.0 * metrics.space_md
    };
    match widget {
        Widget::Button(button) => match button.icon {
            ButtonIcon::None if button.kind == ButtonKind::StrongQuiet => strong(&button.label),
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

/// `count` as a float, for multiplying a gap.
pub(crate) fn float(count: usize) -> f32 {
    u16::try_from(count).map_or(f32::from(u16::MAX), f32::from)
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
        .map(|&timeframe| {
            let label = timeframe_label(timeframe).into_owned();
            MenuItem::action(label, Message::SetTimeframe(timeframe))
        })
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
