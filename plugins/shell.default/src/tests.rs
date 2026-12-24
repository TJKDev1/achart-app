use std::collections::{BTreeMap, BTreeSet};

use achart_sdk::Shell;
use achart_sdk::commands::MenuContext;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::{
    Button, Input, Key, KeyEvent, KeyState, Modifiers, NamedKey, PointerAction, PointerEvent,
    TextEvent, TouchEvent, TouchPhase,
};
use achart_sdk::draw::text::{Measure, Metrics as TextMetrics, Run};
use achart_sdk::draw::theme::{LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Length, Point, Rect, Weight};
use achart_sdk::host::command::Availability;
use achart_sdk::host::{ErrorKind, HostError};
use achart_sdk::palette::Scope;
use achart_sdk::panel::{Cursor, Event, Handled};
use achart_sdk::shell::{
    ChartSource, Installed, InstalledCommand, Item, KeyboardTarget, LayoutPart, PanelPlugin,
    ShellCall, ShellCallAnswer, ShellCommand, ShellInput, ToolPlugin, WindowChart, WindowPanel,
    WindowView, ZoneLabel,
};
use achart_sdk::view::{Direction, LinkGroup, Place, Readout};

use self::details::installed_command;
use crate::chrome::{Message, Tab};
use crate::layout::{Docked, Geometry, Metrics, READOUT_SIZE_TOKEN, READOUT_WEIGHT, Wanted};
use crate::state::{LayoutState, StateError};
use crate::{Actions, Workstation};

/// The names of drawing tools without an icon, for sizing a rail in geometry tests.
const RAIL: &[&str] = &["Line", "Channel"];

/// Offsets inside the first button of a strip or menu row.
const FIRST_BUTTON_X: f32 = 10.0;
const FIRST_BUTTON_Y: f32 = 8.0;

/// Byte offsets in the version-1 binary layout state header.
const MAGIC_OFFSET: usize = 0;
const VERSION_OFFSET: usize = 4;
const FLAGS_OFFSET: usize = 5;
const ISOLATED_COUNT_OFFSET: usize = 6;

/// Limits used when instantiating the compiled `.wasm` shell module in tests.
const WASM_FUEL: u64 = 5_000_000;
const WASM_MEMORY_BYTES: usize = 16 * 1024 * 1024;

/// Monospace-like deterministic measurer for native shell tests.
struct FixedMeasure;

impl Measure for FixedMeasure {
    fn measure(&self, run: &Run<'_>) -> TextMetrics {
        let width = f32::from(u16::try_from(run.content.chars().count()).unwrap_or(u16::MAX))
            * run.size
            * 0.55;
        TextMetrics {
            advance: width,
            ascent: run.size * 0.8,
            descent: run.size * 0.2,
            boundaries: Vec::new(),
        }
    }
}

/// Owned snapshot of one [`ShellCall`] recorded by [`Recorder`].
#[derive(Clone, Debug, PartialEq)]
enum Recorded {
    OpenWindow,
    CloseWindow(WindowId),
    KeyboardTarget(WindowId, KeyboardTarget),
    OpenPanel(WindowId, String),
    ClosePanel(u64),
    MovePanel(u64, WindowId),
    SplitChart(ChartId, Direction, Place),
    RemoveChart(ChartId),
    MoveChart(ChartId, WindowId),
    SetSymbol(ChartId, String),
    SetTimeframe(ChartId, String),
    SetLinkGroup(ChartId, Option<LinkGroup>),
    SetChartType(ChartId, String),
    SetActiveTool(Option<String>),
    RunCommand {
        window: WindowId,
        plugin: Option<String>,
        id: String,
        node: Option<u64>,
    },
    PluginManager,
    OpenPalette {
        window: WindowId,
        scope: Option<Scope>,
        anchored: bool,
    },
}

/// Fake [`Actions`] backend that records every host call made by [`Workstation`].
#[derive(Default)]
struct Recorder {
    calls: Vec<Recorded>,
    next_node: u64,
    fail_move_chart: bool,
    /// How the host refuses each timeframe, if it does.
    refuse_timeframe: Option<ErrorKind>,
    /// Every command availability the shell reported, in order.
    availability: Vec<(String, Availability)>,
    /// Refuse availability reports, as a host without command states does.
    refuse_availability: bool,
}

impl Recorder {
    fn record(&mut self, call: ShellCall<'_>) -> (Option<Recorded>, ShellCallAnswer) {
        let answer = match call.answer() {
            ShellCallAnswer::Window(_) => ShellCallAnswer::Window(WindowId(9)),
            ShellCallAnswer::Node(_) => {
                self.next_node += 1;
                ShellCallAnswer::Node(self.next_node)
            }
            ShellCallAnswer::Chart(_) => ShellCallAnswer::Chart(ChartId(99)),
            ShellCallAnswer::Done => ShellCallAnswer::Done,
        };
        (Recorded::from_call(call), answer)
    }
}

impl Recorded {
    fn from_call(call: ShellCall<'_>) -> Option<Self> {
        Some(match call {
            ShellCall::OpenWindow => Self::OpenWindow,
            ShellCall::CloseWindow(w) => Self::CloseWindow(w),
            ShellCall::KeyboardTarget { window, target } => Self::KeyboardTarget(window, target),
            ShellCall::OpenPanel { window, plugin } => Self::OpenPanel(window, plugin.to_owned()),
            ShellCall::ClosePanel { node } => Self::ClosePanel(node),
            ShellCall::MovePanel { node, window } => Self::MovePanel(node, window),
            ShellCall::SplitChart {
                chart,
                direction,
                place,
            } => Self::SplitChart(chart, direction, place),
            ShellCall::RemoveChart(chart) => Self::RemoveChart(chart),
            ShellCall::MoveChart { chart, window } => Self::MoveChart(chart, window),
            ShellCall::SetSymbol { chart, symbol } => Self::SetSymbol(chart, symbol.to_owned()),
            ShellCall::SetTimeframe { chart, timeframe } => {
                Self::SetTimeframe(chart, timeframe.to_owned())
            }
            ShellCall::SetLinkGroup { chart, group } => Self::SetLinkGroup(chart, group),
            ShellCall::RunCommand {
                window,
                command,
                node,
            } => Self::RunCommand {
                window,
                plugin: command.plugin.map(str::to_owned),
                id: command.id.to_owned(),
                node,
            },
            ShellCall::PluginManager => Self::PluginManager,
            ShellCall::OpenPalette {
                window,
                scope,
                anchor,
            } => Self::OpenPalette {
                window,
                scope,
                anchored: anchor.is_some(),
            },
            ShellCall::SetChartType { chart, kind } => Self::SetChartType(chart, kind.to_owned()),
            ShellCall::SetActiveTool(tool) => Self::SetActiveTool(tool.map(str::to_owned)),
            // Workstation never emits these calls.
            ShellCall::OpenSettings { .. } | ShellCall::Install => {
                return None;
            }
        })
    }
}

impl Actions for Recorder {
    fn act(&mut self, call: ShellCall<'_>) -> Result<ShellCallAnswer, HostError> {
        let is_move = matches!(call, ShellCall::MoveChart { .. });
        let is_timeframe = matches!(call, ShellCall::SetTimeframe { .. });
        let (recorded, answer) = self.record(call);
        if let Some(entry) = recorded {
            self.calls.push(entry);
        }
        if is_move && self.fail_move_chart {
            return Err(HostError {
                kind: ErrorKind::Malformed,
                message: "window closed".into(),
            });
        }
        if is_timeframe && let Some(kind) = self.refuse_timeframe {
            return Err(HostError {
                kind,
                message: "no such timeframe".into(),
            });
        }
        Ok(answer)
    }

    fn set_availability(
        &mut self,
        command: &str,
        availability: Availability,
    ) -> Result<(), HostError> {
        self.availability.push((command.to_owned(), availability));
        if self.refuse_availability {
            return Err(HostError {
                kind: ErrorKind::Failed,
                message: "no command states".into(),
            });
        }
        Ok(())
    }
}

fn sample_chart(id: u64, symbol: &str, timeframe: &str, readout: Option<&str>) -> WindowChart {
    WindowChart {
        id: ChartId(id),
        symbol: symbol.to_owned(),
        timeframe: timeframe.to_owned(),
        link: None,
        readout: readout.map(|value| Readout {
            value: value.to_owned(),
            change: None,
        }),
        source: Some(source_named("")),
        part: LayoutPart::WHOLE,
    }
}

/// A source with the timeframes most have, which says nothing about its connection.
fn source_named(name: &str) -> ChartSource {
    let timeframes = ["1m", "5m", "15m", "30m", "1h", "4h", "1d", "1w"];
    ChartSource {
        name: name.to_owned(),
        connection: None,
        timeframes: timeframes.map(str::to_owned).into(),
    }
}

fn sample_view(
    window: u64,
    charts: Vec<WindowChart>,
    panels: Vec<WindowPanel>,
    keyboard: KeyboardTarget,
) -> WindowView {
    WindowView {
        zone: ZoneLabel::utc(),
        window: WindowId(window),
        width: 1200.0,
        height: 800.0,
        content: Rect {
            x: 0.0,
            y: 0.0,
            width: 1200.0,
            height: 800.0,
        },
        title_bar: None,
        active: charts.first().map(|chart| chart.id),
        charts,
        panels,
        keyboard,
    }
}

fn single_chart_view(readout: Option<&str>) -> WindowView {
    sample_view(
        0,
        vec![sample_chart(1, "BTCUSDT", "1h", readout)],
        Vec::new(),
        KeyboardTarget::Chart(ChartId(1)),
    )
}

fn two_chart_view() -> WindowView {
    sample_view(
        0,
        vec![
            sample_chart(1, "BTCUSDT", "1h", Some("94,200.00")),
            sample_chart(2, "ETHUSDT", "4h", Some("3,200.00")),
        ],
        vec![
            WindowPanel {
                node: 11,
                plugin: "panel.watchlist".into(),
                title: "Watchlist".into(),
            },
            WindowPanel {
                node: 12,
                plugin: "panel.alerts".into(),
                title: "Alerts".into(),
            },
        ],
        KeyboardTarget::Chart(ChartId(1)),
    )
}

fn pointer_event(action: PointerAction, point: Point) -> Event {
    Event::Input(Input::Pointer(PointerEvent {
        action,
        point,
        modifiers: Modifiers::NONE,
    }))
}

fn send(shell: &mut Workstation<Recorder>, event: Event, lengths: &Lengths) -> Handled {
    shell
        .input(
            &ShellInput {
                window: WindowId(0),
                event,
                chart: None,
            },
            lengths,
            &FixedMeasure,
        )
        .unwrap()
}

fn run_cmd(shell: &mut Workstation<Recorder>, command: &str) -> Result<(), String> {
    shell.command(&ShellCommand {
        command: command.into(),
        window: WindowId(0),
    })
}

fn click(shell: &mut Workstation<Recorder>, point: Point, lengths: &Lengths) {
    for action in [
        PointerAction::Moved,
        PointerAction::Pressed(Button::Primary),
        PointerAction::Released(Button::Primary),
    ] {
        send(shell, pointer_event(action, point), lengths);
    }
}

/// The middle of the rail's button `index`, the pointer's being 0: a square at the rail's left.
fn rail_button(shell: &Workstation<Recorder>, index: u8) -> Point {
    let chrome = shell.windows.get(&WindowId(0)).expect("window 0 viewed");
    let rail = chrome.geometry.rail.expect("rail visible");
    let metrics = &chrome.metrics;
    let row = metrics.rail_control + metrics.rail_gap;
    Point::new(
        rail.origin.x + metrics.ring + metrics.rail_control / 2.0,
        rail.origin.y + metrics.ring + f32::from(index) * row + metrics.rail_control / 2.0,
    )
}

fn collect_text_commands(commands: &[Command], out: &mut Vec<(String, Length, Weight)>) {
    for command in commands {
        match command {
            Command::Text {
                content,
                size,
                weight,
                ..
            } => out.push((content.clone(), *size, *weight)),
            Command::Clip { commands, .. } => collect_text_commands(commands, out),
            Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => {}
        }
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn state_round_trips_and_filters_closed_windows() {
    let mut state = LayoutState {
        show_rail: false,
        show_panels: true,
        isolated: BTreeMap::from([(WindowId(1), ChartId(2)), (WindowId(3), ChartId(4))]),
        active_panel: BTreeMap::from([(WindowId(1), 10), (WindowId(3), 20)]),
        ..LayoutState::default()
    };
    let full = state.encode(None);
    assert_eq!(
        LayoutState::decode(&full).unwrap(),
        state,
        "full encode/decode round-trip must preserve all fields"
    );

    let live = BTreeSet::from([WindowId(1)]);
    let filtered = LayoutState::decode(&state.encode(Some(&live))).unwrap();
    assert_eq!(
        filtered.isolated,
        BTreeMap::from([(WindowId(1), ChartId(2))]),
        "closed windows drop out once views have run"
    );
    assert_eq!(
        filtered.active_panel,
        BTreeMap::from([(WindowId(1), 10)]),
        "closed windows' panel selections drop out too"
    );

    state.show_rail = true;
    state.show_panels = false;
    let toggled = LayoutState::decode(&state.encode(None)).unwrap();
    assert!(toggled.show_rail, "rail flag should decode true");
    assert!(!toggled.show_panels, "panels flag should decode false");
}

#[test]
fn state_decode_rejects_corrupt_inputs() {
    let valid = LayoutState::default().encode(None);

    let mut bad_magic = valid.clone();
    bad_magic[MAGIC_OFFSET] = b'X';
    assert_eq!(
        LayoutState::decode(&bad_magic),
        Err(StateError::UnknownHeader),
        "unknown magic must return UnknownHeader"
    );

    let mut bad_version = valid.clone();
    bad_version[VERSION_OFFSET] = 99;
    assert_eq!(
        LayoutState::decode(&bad_version),
        Err(StateError::UnsupportedVersion(99)),
        "unknown version must return UnsupportedVersion"
    );

    let mut bad_flags = valid.clone();
    bad_flags[FLAGS_OFFSET] = 0b1000;
    assert_eq!(
        LayoutState::decode(&bad_flags),
        Err(StateError::UnknownFlags(0b1000)),
        "reserved flag bits must return UnknownFlags"
    );

    let mut trailing = valid.clone();
    trailing.push(0);
    assert_eq!(
        LayoutState::decode(&trailing),
        Err(StateError::TrailingBytes(1)),
        "trailing bytes must return TrailingBytes"
    );

    assert_eq!(
        LayoutState::decode(&valid[..3]),
        Err(StateError::Truncated),
        "truncated header must return Truncated"
    );

    let mut bad_count = valid;
    bad_count[ISOLATED_COUNT_OFFSET..ISOLATED_COUNT_OFFSET + 4]
        .copy_from_slice(&5u32.to_le_bytes());
    assert_eq!(
        LayoutState::decode(&bad_count),
        Err(StateError::Truncated),
        "count exceeding slice length must return Truncated"
    );
}

#[test]
fn geometry_hides_dock_without_panels_and_caps_dock_at_one_third() {
    let lengths = Lengths::base();
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let wide = Rect {
        x: 0.0,
        y: 0.0,
        width: 1200.0,
        height: 800.0,
    };
    let no_panels = Geometry::compute(
        wide,
        &metrics,
        Wanted {
            rail: true,
            dock: None,
            positions: false,
            status: false,
        },
    );
    assert!(no_panels.rail.is_some(), "rail fits on wide window");
    assert!(
        no_panels.dock.is_none(),
        "right dock stays hidden when no panels are open"
    );
    assert!(
        near(no_panels.charts.x + no_panels.charts.width, wide.width),
        "charts stretch to right edge without panels"
    );

    let with_panels = Geometry::compute(
        wide,
        &metrics,
        Wanted {
            rail: true,
            dock: Some(Docked::Panels),
            positions: false,
            status: false,
        },
    );
    let dock = with_panels
        .dock
        .expect("right dock appears when panels exist");
    assert!(
        dock.frame.width <= wide.width / 3.0 + 1.0,
        "dock takes at most one third of the window"
    );
    assert!(
        with_panels.charts.width > dock.frame.width,
        "charts keep most of the window width"
    );
}

#[test]
fn geometry_collapses_rail_and_dock_on_narrow_windows() {
    let lengths = Lengths::base();
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let narrow = Rect {
        x: 0.0,
        y: 0.0,
        width: 200.0,
        height: 400.0,
    };
    let collapsed = Geometry::compute(
        narrow,
        &metrics,
        Wanted {
            rail: true,
            dock: Some(Docked::Panels),
            positions: false,
            status: false,
        },
    );
    assert!(collapsed.rail.is_none(), "rail collapses on narrow window");
    assert!(collapsed.dock.is_none(), "dock collapses on narrow window");
    assert!(
        near(collapsed.charts.width, narrow.width),
        "charts keep full width when window is narrow"
    );
}

#[test]
fn view_places_charts_and_docks_active_panel_on_surface_step_1() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let view = sample_view(
        0,
        vec![sample_chart(1, "BTCUSDT", "1h", Some("94,200.00"))],
        vec![WindowPanel {
            node: 7,
            plugin: "panel.watchlist".into(),
            title: "Watchlist".into(),
        }],
        KeyboardTarget::Chart(ChartId(1)),
    );
    let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();

    let (_area, isolated, legend) = viewed
        .items
        .iter()
        .find_map(|item| match *item {
            Item::Charts {
                area,
                chart,
                legend,
                ..
            } => Some((area, chart, legend)),
            Item::Drawing { .. } | Item::Panel { .. } => None,
        })
        .expect("view must place charts");
    assert_eq!(isolated, None, "single chart uses full layout by default");
    assert!(
        legend.is_some(),
        "the legend moves below the readout over a single chart"
    );

    let (node, _area, step) = viewed
        .items
        .iter()
        .find_map(|item| match *item {
            Item::Panel { node, area, step } => Some((node, area, step)),
            Item::Drawing { .. } | Item::Charts { .. } => None,
        })
        .expect("view must dock the open panel");
    assert_eq!(node, 7, "docked panel matches node id");
    assert_eq!(step, 1, "docked panel sits on surface step 1");
}

fn find_readout_texts(items: &[Item]) -> Option<Vec<(String, Length, Weight)>> {
    let commands = items.iter().find_map(|item| match item {
        Item::Drawing {
            step: 0,
            commands,
            regions,
        } if regions.is_empty() => Some(commands.as_slice()),
        Item::Drawing { .. } | Item::Charts { .. } | Item::Panel { .. } => None,
    })?;
    let mut texts = Vec::new();
    collect_text_commands(commands, &mut texts);
    Some(texts)
}

#[test]
fn readout_uses_plugin_token_and_light_weight() {
    let mut lengths = Lengths::base();
    lengths.set_plugin_length(READOUT_SIZE_TOKEN, 40.0);
    let mut shell: Workstation<Recorder> = Workstation::default();
    let viewed = shell
        .view(
            &single_chart_view(Some("94,200.00")),
            &lengths,
            &FixedMeasure,
        )
        .unwrap();

    let texts = find_readout_texts(&viewed.items).expect("single chart draws readout");
    let price = texts
        .iter()
        .find(|(content, _, _)| content == "94,200.00")
        .expect("readout must include last price");
    assert_eq!(
        price.1,
        Length::Pixels(40.0),
        "readout size follows plugin/shell.default/readout-size"
    );
    assert_eq!(
        price.2,
        Weight::Number(READOUT_WEIGHT),
        "readout uses 300 light weight"
    );
}

#[test]
fn readout_hides_in_split_view_and_returns_when_tab_isolated() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let split = two_chart_view();
    let split_viewed = shell.view(&split, &lengths, &FixedMeasure).unwrap();
    assert!(
        find_readout_texts(&split_viewed.items).is_none(),
        "the charts of a split have no readouts yet"
    );
    assert_eq!(
        charts_legend(&split_viewed.items),
        None,
        "without a readout each chart keeps its legend where it puts it"
    );

    shell.apply_message(WindowId(0), Message::SelectTab(Tab::Chart(1)));
    let isolated = shell.view(&split, &lengths, &FixedMeasure).unwrap();
    let texts = find_readout_texts(&isolated.items).expect("isolated tab draws readout");
    assert!(
        texts.iter().any(|(text, _, _)| text == "ETHUSDT")
            && texts.iter().any(|(text, _, _)| text == "3,200.00"),
        "isolated tab readout matches selected chart: {texts:?}"
    );
    assert!(
        charts_legend(&isolated.items).is_some(),
        "an isolated chart's legend moves below its readout"
    );
}

/// The legend origin of the items' Charts item.
fn charts_legend(items: &[Item]) -> Option<Point> {
    items.iter().find_map(|item| match *item {
        Item::Charts { legend, .. } => legend,
        Item::Drawing { .. } | Item::Panel { .. } => None,
    })
}

#[test]
fn open_source_runs_app_open_or_falls_back_to_symbol_palette() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();

    shell.apply_message(WindowId(0), Message::OpenSource);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::OpenPalette {
            window: WindowId(0),
            scope: Some(Scope::Symbols),
            anchored: true,
        }),
        "without app open command, OpenSource opens symbol palette anchored to top bar"
    );

    shell
        .installed(Installed {
            panels: Vec::new(),
            commands: vec![InstalledCommand {
                chord_labels: Vec::new(),
                availability: Availability::Enabled,
                plugin: None,
                id: "open".into(),
                title: "Open".into(),
                chords: Vec::new(),
                menus: Vec::new(),
                on: None,
            }],
            ..Installed::default()
        })
        .unwrap();
    shell.apply_message(WindowId(0), Message::OpenSource);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::RunCommand {
            window: WindowId(0),
            plugin: None,
            id: "open".into(),
            node: None,
        }),
        "with app open command installed, OpenSource runs it"
    );
}

#[test]
fn a_refused_timeframe_tells_the_app_why() {
    for (kind, command) in [
        (ErrorKind::Malformed, "chart.timeframe.not-offered"),
        (ErrorKind::Failed, "chart.timeframe.not-loaded"),
    ] {
        let mut shell: Workstation<Recorder> = Workstation::default();
        let view = two_chart_view();
        shell.view(&view, &Lengths::base(), &FixedMeasure).unwrap();
        shell.actions.refuse_timeframe = Some(kind);
        shell.apply_message(WindowId(0), Message::SetTimeframe("4h".into()));
        assert_eq!(
            shell.actions.calls.last(),
            Some(&Recorded::RunCommand {
                window: WindowId(0),
                plugin: None,
                id: command.into(),
                node: None,
            })
        );
    }
}

#[test]
fn chart_messages_update_tabs_timeframe_link_and_splits() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let view = two_chart_view();
    shell.view(&view, &lengths, &FixedMeasure).unwrap();

    shell.apply_message(WindowId(0), Message::SelectTab(Tab::Chart(1)));
    assert_eq!(
        shell.state.isolated_in(&view).map(|chart| chart.id),
        Some(ChartId(2)),
        "selecting second chart tab isolates chart 2"
    );

    shell.apply_message(WindowId(0), Message::SetTimeframe("15m".into()));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::SetTimeframe(ChartId(2), "15m".into())),
        "timeframe applies to the active isolated chart"
    );

    shell.apply_message(WindowId(0), Message::SetLink(Some(LinkGroup(1))));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::SetLinkGroup(ChartId(2), Some(LinkGroup(1)))),
        "link group applies to the active chart"
    );

    shell.apply_message(WindowId(0), Message::SplitBelow);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::SplitChart(
            ChartId(2),
            Direction::TopToBottom,
            Place::After
        )),
        "split below splits the active chart vertically"
    );
    assert!(
        shell.state.isolated_in(&view).is_none(),
        "splitting returns window to full layout so both charts are visible"
    );

    shell.apply_message(WindowId(0), Message::MoveChartTo(WindowId(1)));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::MoveChart(ChartId(1), WindowId(1))),
        "move chart forwards target window"
    );
}

#[test]
fn move_chart_failure_prunes_closed_window_from_other_windows() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let second = sample_view(
        1,
        vec![sample_chart(2, "ETHUSDT", "1h", None)],
        Vec::new(),
        KeyboardTarget::Chart(ChartId(2)),
    );
    shell.view(&second, &lengths, &FixedMeasure).unwrap();
    assert_eq!(
        shell.other_windows(WindowId(0)),
        vec![WindowId(1)],
        "second window is offered as a destination"
    );

    shell.actions.fail_move_chart = true;
    shell.apply_message(WindowId(0), Message::MoveChartTo(WindowId(1)));
    assert!(
        shell.other_windows(WindowId(0)).is_empty(),
        "failed MoveChart prunes the closed destination window"
    );
}

#[test]
fn panel_messages_open_select_and_close() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&two_chart_view(), &lengths, &FixedMeasure)
        .unwrap();

    shell.apply_message(WindowId(0), Message::OpenPanel("panel.news".into()));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::OpenPanel(WindowId(0), "panel.news".into())),
        "open panel forwards plugin id"
    );

    let calls = shell.actions.calls.len();
    shell.state.show_panels = false;
    shell.apply_message(WindowId(0), Message::OpenPanel("panel.alerts".into()));
    assert_eq!(shell.actions.calls.len(), calls, "the window has it open");
    assert!(shell.state.show_panels, "so the dock shows that one");
    assert_eq!(shell.state.active_panel.get(&WindowId(0)), Some(&12));

    shell.apply_message(WindowId(0), Message::SelectPanel(1));
    assert_eq!(
        shell.state.active_panel.get(&WindowId(0)),
        Some(&12),
        "selecting second panel tab activates node 12"
    );

    shell.apply_message(WindowId(0), Message::ClosePanel(12));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::ClosePanel(12)),
        "closing panel forwards node id"
    );
}

/// A view of a chart with the watchlist docked beside it.
fn watchlist_view() -> WindowView {
    let mut view = two_chart_view();
    view.panels.truncate(1);
    view
}

/// A shell whose app offers to add to the watchlist, on the [`watchlist_view`].
fn shell_with_watchlist() -> Workstation<Recorder> {
    let mut shell: Workstation<Recorder> = Workstation::default();
    let command = |id: &str| installed_command(None, id, None);
    shell
        .installed(Installed {
            commands: vec![command("panel.watchlist.add"), command("panel.alerts.add")],
            ..Installed::default()
        })
        .unwrap();
    shell
        .view(&watchlist_view(), &Lengths::base(), &FixedMeasure)
        .unwrap();
    shell
}

/// The middle of the dock header's button `from_end`, the last being 0.
fn dock_button(shell: &Workstation<Recorder>, from_end: u8) -> Point {
    let chrome = shell.windows.get(&WindowId(0)).expect("window 0 viewed");
    let header = chrome.geometry.dock.expect("the dock shows").header;
    let control = chrome.metrics.control;
    let right = header.origin.x + header.width - chrome.metrics.ring;
    Point::new(
        right - control * (f32::from(from_end) + 0.5),
        header.origin.y + chrome.metrics.ring + control / 2.0,
    )
}

/// The polylines and segments of the dock's header, whose icons are drawn with them.
fn header_lines(shell: &mut Workstation<Recorder>) -> usize {
    fn lines(commands: &[Command]) -> usize {
        commands
            .iter()
            .map(|command| match command {
                Command::Polyline { .. } => 1,
                Command::Segments { segments, .. } => segments.len(),
                Command::Clip { commands, .. } => lines(commands),
                Command::FillRects { .. }
                | Command::FillTriangles { .. }
                | Command::StrokeRects { .. }
                | Command::Text { .. }
                | Command::Shadow { .. } => 0,
            })
            .sum()
    }
    let viewed = shell
        .view(&watchlist_view(), &Lengths::base(), &FixedMeasure)
        .unwrap();
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the chrome comes first");
    };
    let header = shell.windows[&WindowId(0)].geometry.dock.unwrap().header;
    let in_header = |command: &&Command| matches!(command, Command::Clip { offset, .. } if *offset == header.origin);
    commands
        .iter()
        .filter(in_header)
        .map(|command| lines(std::slice::from_ref(command)))
        .sum()
}

#[test]
fn the_dock_header_shows_its_buttons_only_under_the_pointer() {
    let lengths = Lengths::base();
    let mut shell = shell_with_watchlist();
    assert_eq!(header_lines(&mut shell), 0, "the name alone");
    let (add, close) = (dock_button(&shell, 1), dock_button(&shell, 0));
    let moved = send(
        &mut shell,
        pointer_event(PointerAction::Moved, add),
        &lengths,
    );
    assert!(moved.redraw, "the buttons come");
    let header = shell.windows[&WindowId(0)].geometry.dock.unwrap().header;
    let bare = |x: f32| {
        let point = Point::new(header.origin.x + x, header.origin.y + 1.0);
        pointer_event(PointerAction::Moved, point)
    };
    let _off_the_button = send(&mut shell, bare(2.0), &lengths);
    let along = send(&mut shell, bare(4.0), &lengths);
    assert!(!along.redraw, "they're there already");
    assert!(header_lines(&mut shell) > 0);
    click(&mut shell, add, &lengths);
    let added = Recorded::RunCommand {
        window: WindowId(0),
        plugin: None,
        id: "panel.watchlist.add".into(),
        node: None,
    };
    let first = shell.actions.calls.first();
    assert_eq!(first, Some(&added), "this panel's command");
    click(&mut shell, close, &lengths);
    assert_eq!(shell.actions.calls, [added, Recorded::ClosePanel(11)]);
    let left = send(
        &mut shell,
        pointer_event(PointerAction::Moved, Point::new(400.0, 400.0)),
        &lengths,
    );
    assert!(left.redraw, "and go");
    assert_eq!(header_lines(&mut shell), 0);
}

#[test]
fn a_touch_on_the_dock_header_shows_its_buttons_and_the_next_presses_one() {
    let lengths = Lengths::base();
    let mut shell = shell_with_watchlist();
    let point = dock_button(&shell, 0);
    let tap = |shell: &mut Workstation<Recorder>| {
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            let touch = TouchEvent {
                phase,
                finger: 1,
                point,
            };
            send(shell, Event::Input(Input::Touch(touch)), &lengths);
        }
    };
    tap(&mut shell);
    assert_eq!(shell.actions.calls, [], "nothing it couldn't see");
    assert!(header_lines(&mut shell) > 0);
    tap(&mut shell);
    assert_eq!(shell.actions.calls, [Recorded::ClosePanel(11)]);
}

#[test]
fn a_touch_elsewhere_in_the_chrome_acts_at_once() {
    let mut shell = shell_with_watchlist();
    let chrome = &shell.windows[&WindowId(0)];
    let bar = chrome.geometry.top_bar.origin;
    let half = chrome.metrics.control / 2.0;
    let symbol = Point::new(bar.x + half, bar.y + half);
    let touch = |shell: &mut Workstation<Recorder>, phase, point| {
        let touch = TouchEvent {
            phase,
            finger: 1,
            point,
        };
        send(shell, Event::Input(Input::Touch(touch)), &Lengths::base());
    };
    touch(&mut shell, TouchPhase::Started, symbol);
    touch(&mut shell, TouchPhase::Ended, symbol);
    assert!(
        matches!(
            shell.actions.calls.as_slice(),
            [Recorded::OpenPalette { .. }]
        ),
        "the first touch: {:?}",
        shell.actions.calls
    );

    touch(&mut shell, TouchPhase::Started, Point::new(400.0, 400.0));
    let in_header = dock_button(&shell, 0);
    touch(&mut shell, TouchPhase::Ended, in_header);
    assert_eq!(header_lines(&mut shell), 0, "it only ended there");
}

#[test]
fn show_panel_brings_a_panel_to_the_front_of_the_dock() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let view = two_chart_view();
    let docked = |shell: &mut Workstation<Recorder>, view: &WindowView| {
        let viewed = shell.view(view, &lengths, &FixedMeasure).unwrap();
        viewed.items.iter().find_map(|item| match item {
            Item::Panel { node, .. } => Some(*node),
            Item::Drawing { .. } | Item::Charts { .. } => None,
        })
    };
    assert_eq!(docked(&mut shell, &view), Some(11));
    run_cmd(&mut shell, "toggle-panels").unwrap();
    assert_eq!(docked(&mut shell, &view), None);
    run_cmd(&mut shell, "show-panel.panel.unknown").unwrap();
    assert_eq!(docked(&mut shell, &view), None, "the window has none");
    run_cmd(&mut shell, "show-panel.panel.alerts").unwrap();
    assert_eq!(docked(&mut shell, &view), Some(12));
    assert_eq!(shell.actions.calls, [], "it asks the host for nothing");

    let mut narrow = view.clone();
    narrow.content.width = 240.0;
    run_cmd(&mut shell, "toggle-panels").unwrap();
    assert_eq!(docked(&mut shell, &narrow), None);
    run_cmd(&mut shell, "show-panel.panel.alerts").unwrap_err();
    assert_eq!(docked(&mut shell, &view), None, "nothing changed");
}

#[test]
fn a_panel_from_layout_waits_for_room_and_the_apps_command_says_so() {
    let lengths = Lengths::base();
    let mut shell = shell_with_watchlist();
    let mut narrow = watchlist_view();
    narrow.content.width = 240.0;
    let open = |shell: &mut Workstation<Recorder>, plugin: &str| {
        shell.actions.calls.clear();
        shell.apply_message(WindowId(0), Message::OpenPanel(plugin.into()));
        shell.actions.calls.clone()
    };
    shell.state.show_panels = false;
    shell.view(&narrow, &lengths, &FixedMeasure).unwrap();
    for plugin in ["panel.watchlist", "panel.news"] {
        assert_eq!(open(&mut shell, plugin), [], "no command to say it with");
    }

    shell.installed.commands = vec![
        installed_command(None, "panel.watchlist", None),
        installed_command(None, "panel.news", None),
    ];
    for plugin in ["panel.watchlist", "panel.news"] {
        let calls = open(&mut shell, plugin);
        let [
            Recorded::RunCommand {
                plugin: None, id, ..
            },
        ] = calls.as_slice()
        else {
            panic!("the app's command: {calls:?}");
        };
        assert_eq!(id, plugin);
    }
    assert!(!shell.state.show_panels, "the dock stays as it was");

    shell
        .view(&watchlist_view(), &lengths, &FixedMeasure)
        .unwrap();
    assert_eq!(open(&mut shell, "panel.watchlist"), []);
    assert!(shell.state.show_panels, "with room it shows the panel");
}

#[test]
fn the_dock_names_a_lone_panel_in_the_small_strong_type() {
    let lengths = Lengths::base();
    let mut shell = shell_with_watchlist();
    shell.installed.panels = vec![PanelPlugin {
        plugin: "panel.watchlist".into(),
        name: "Watchlist".into(),
    }];
    let mut names = |title: &str| {
        let mut view = watchlist_view();
        view.panels[0].title = title.into();
        let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
        let mut texts = Vec::new();
        if let Some(Item::Drawing { commands, .. }) = viewed.items.first() {
            collect_text_commands(commands, &mut texts);
        }
        texts
    };
    let strong = |name: &str| {
        (
            name.to_owned(),
            Length::Token(LengthToken::TextSm),
            Weight::Token(WeightToken::Strong),
        )
    };
    assert!(names("My list").contains(&strong("My list")));
    assert!(
        names("").contains(&strong("Watchlist")),
        "its plugin's name until it has drawn"
    );
}

#[test]
fn a_long_title_gives_way_to_the_docks_buttons_only_while_they_show() {
    let lengths = Lengths::base();
    let mut shell = shell_with_watchlist();
    let long = "A panel with quite a long name";
    let mut view = watchlist_view();
    view.panels[0].title = long.into();
    let title = |shell: &mut Workstation<Recorder>| {
        let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
        let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
            panic!("the chrome");
        };
        let texts = details::text_origins(commands);
        let found = texts.iter().find(|(text, _)| text.starts_with("A panel"));
        let (text, at) = found.expect("the title");
        ((*text).to_owned(), *at)
    };
    let (whole, at) = title(&mut shell);
    assert_eq!(whole, long);
    let button = dock_button(&shell, 0);
    send(
        &mut shell,
        pointer_event(PointerAction::Moved, button),
        &lengths,
    );
    let (cut, still) = title(&mut shell);
    assert!(cut.ends_with('\u{2026}') && cut.len() < long.len(), "{cut}");
    assert_eq!(still, at, "it doesn't move");
    let chart = Point::new(300.0, 400.0);
    send(
        &mut shell,
        pointer_event(PointerAction::Moved, chart),
        &lengths,
    );
    assert_eq!(title(&mut shell), (whole, at));
}

#[test]
fn a_panel_that_opens_shows_a_hidden_dock_on_it() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let (both, one) = (two_chart_view(), watchlist_view());
    let mut shown_after = |view: &WindowView| {
        shell.view(view, &lengths, &FixedMeasure).unwrap();
        let shown = shell.state.show_panels;
        shell.state.show_panels = false;
        (shown, shell.state.active_panel.get(&WindowId(0)).copied())
    };
    let _first = shown_after(&one);
    assert!(!shown_after(&one).0, "the same panel stays hidden");
    assert_eq!(shown_after(&both), (true, Some(12)), "the new one");
    assert!(!shown_after(&one).0, "a panel that closes changes nothing");

    let mut restored: Workstation<Recorder> = Workstation::default();
    restored.state.show_panels = false;
    restored.view(&both, &lengths, &FixedMeasure).unwrap();
    assert!(
        !restored.state.show_panels,
        "a window that opens with its panels keeps the saved choice"
    );
}

#[test]
fn shell_commands_dispatch_actions_and_reject_unknown() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let view = two_chart_view();
    shell.view(&view, &lengths, &FixedMeasure).unwrap();

    for (cmd, expected) in [
        ("new-window", Some(Recorded::OpenWindow)),
        ("close-chart", Some(Recorded::RemoveChart(ChartId(1)))),
    ] {
        run_cmd(&mut shell, cmd).unwrap();
        assert_eq!(
            shell.actions.calls.last().cloned(),
            expected,
            "command {cmd} must dispatch expected call"
        );
    }

    run_cmd(&mut shell, "toggle-toolbar").unwrap();
    assert!(!shell.state.show_rail, "toggle-toolbar hides rail");
    run_cmd(&mut shell, "toggle-panels").unwrap();
    assert!(!shell.state.show_panels, "toggle-panels hides panel dock");

    shell.apply_message(WindowId(0), Message::SelectTab(Tab::Chart(0)));
    run_cmd(&mut shell, "show-all-charts").unwrap();
    assert!(
        shell.state.isolated_in(&view).is_none(),
        "show-all-charts clears isolated chart"
    );
    assert!(
        run_cmd(&mut shell, "no-such-command").is_err(),
        "unknown command must return error"
    );
}

fn setup_context_shell(lengths: &Lengths) -> (Workstation<Recorder>, WindowView, Rect) {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .installed(Installed {
            panels: vec![PanelPlugin {
                plugin: "panel.watchlist".into(),
                name: "Watchlist".into(),
            }],
            commands: vec![InstalledCommand {
                chord_labels: Vec::new(),
                availability: Availability::Enabled,
                plugin: Some("tool.alert".into()),
                id: "add-alert".into(),
                title: "Add alert".into(),
                chords: Vec::new(),
                menus: vec![MenuContext::Chart],
                on: None,
            }],
            ..Installed::default()
        })
        .unwrap();
    let view = sample_view(
        0,
        vec![
            sample_chart(1, "BTCUSDT", "1h", None),
            sample_chart(2, "ETHUSDT", "1h", None),
        ],
        Vec::new(),
        KeyboardTarget::Chart(ChartId(1)),
    );
    shell.view(&view, lengths, &FixedMeasure).unwrap();
    let open = ShellInput {
        window: WindowId(0),
        event: pointer_event(
            PointerAction::Pressed(Button::Secondary),
            Point::new(1190.0, 790.0),
        ),
        chart: Some(ChartId(1)),
    };
    let res = shell.input(&open, lengths, &FixedMeasure).unwrap();
    assert!(res.used && res.redraw, "secondary press opens context menu");
    let viewed = shell.view(&view, lengths, &FixedMeasure).unwrap();
    let bounds = viewed
        .items
        .iter()
        .find_map(|item| match item {
            Item::Drawing {
                step: 2, regions, ..
            } => regions.first().copied(),
            Item::Drawing { .. } | Item::Charts { .. } | Item::Panel { .. } => None,
        })
        .expect("context menu draws on surface step 2");
    (shell, view, bounds)
}

#[test]
fn context_menu_clamps_inside_window_and_runs_clicked_command() {
    let lengths = Lengths::base();
    let (mut shell, _view, menu_bounds) = setup_context_shell(&lengths);
    assert!(
        menu_bounds.x + menu_bounds.width <= 1200.0 && menu_bounds.y + menu_bounds.height <= 800.0,
        "context menu must stay clamped inside window: {menu_bounds:?}"
    );
    let first_row = Point::new(
        menu_bounds.x + FIRST_BUTTON_X,
        menu_bounds.y + FIRST_BUTTON_Y,
    );
    let hovered = send(
        &mut shell,
        pointer_event(PointerAction::Moved, first_row),
        &lengths,
    );
    assert_eq!(
        hovered.cursor,
        Cursor::Hand,
        "hovering row shows hand cursor"
    );

    click(&mut shell, first_row, &lengths);
    assert!(
        shell.actions.calls.contains(&Recorded::RunCommand {
            window: WindowId(0),
            plugin: Some("tool.alert".into()),
            id: "add-alert".into(),
            node: None,
        }),
        "clicking chart menu entry runs the command"
    );
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::KeyboardTarget(
            WindowId(0),
            KeyboardTarget::Chart(ChartId(1))
        )),
        "closing context menu returns keyboard to chart"
    );
}

#[test]
fn context_menu_dismisses_on_escape() {
    let lengths = Lengths::base();
    let (mut shell, _view, _bounds) = setup_context_shell(&lengths);
    let esc = Event::Input(Input::Key(KeyEvent {
        key: Key::Named(NamedKey::Escape),
        unmodified: Key::Named(NamedKey::Escape),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    }));
    let closed = send(&mut shell, esc, &lengths);
    assert!(closed.used && closed.redraw, "Escape closes context menu");
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::KeyboardTarget(
            WindowId(0),
            KeyboardTarget::Chart(ChartId(1))
        )),
        "Escape returns keyboard to chart"
    );
}

#[test]
fn focus_lost_closes_context_menu_and_releases_keyboard_on_next_act() {
    let lengths = Lengths::base();
    let (mut shell, _view, _bounds) = setup_context_shell(&lengths);
    shell.actions.calls.clear();

    let lost = send(&mut shell, Event::Text(TextEvent::FocusLost), &lengths);
    assert!(lost.used && lost.redraw, "FocusLost closes open menu");
    assert!(
        shell
            .windows
            .get(&WindowId(0))
            .unwrap()
            .context_menu
            .is_none(),
        "context menu is cleared on FocusLost"
    );
    assert!(
        shell.actions.calls.is_empty(),
        "FocusLost must not issue shell calls while non-acting"
    );

    let key = Event::Input(Input::Key(KeyEvent {
        key: Key::Character("a".into()),
        unmodified: Key::Character("a".into()),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    }));
    let after = send(&mut shell, key, &lengths);
    assert!(!after.used, "key still passes through after menu closed");
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::KeyboardTarget(
            WindowId(0),
            KeyboardTarget::Chart(ChartId(1))
        )),
        "next acting event returns keyboard ownership to the active chart"
    );
}

/// A shell with one drawing tool installed, `tool.trendline`'s `draw`.
fn shell_with_tool() -> Workstation<Recorder> {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .installed(Installed {
            panels: Vec::new(),
            commands: vec![InstalledCommand {
                chord_labels: Vec::new(),
                availability: Availability::Enabled,
                plugin: None,
                id: "tool.use.tool.trendline".into(),
                title: "Trend line".into(),
                chords: Vec::new(),
                menus: Vec::new(),
                on: None,
            }],
            tools: vec![ToolPlugin {
                plugin: "tool.trendline".into(),
                name: "Trend line".into(),
                icon: None,
            }],
            active_tool: None,
        })
        .unwrap();
    shell
}

/// The call clicking the rail's trend line tool makes: the app's command that makes it the
/// active tool.
fn trendline_call() -> Recorded {
    Recorded::RunCommand {
        window: WindowId(0),
        plugin: None,
        id: "tool.use.tool.trendline".into(),
        node: None,
    }
}

#[test]
fn top_bar_and_rail_clicks_act_and_leave_clears_hover() {
    let lengths = Lengths::base();
    let mut shell = shell_with_tool();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();

    let top_bar = shell.windows.get(&WindowId(0)).unwrap().geometry.top_bar;
    let open_pt = Point::new(
        top_bar.origin.x + FIRST_BUTTON_X,
        top_bar.origin.y + FIRST_BUTTON_Y,
    );
    click(&mut shell, open_pt, &lengths);
    assert!(
        shell.actions.calls.iter().any(|call| matches!(
            call,
            Recorded::OpenPalette {
                window: WindowId(0),
                scope: Some(Scope::Symbols),
                anchored: true,
            }
        )),
        "clicking top-bar symbol button triggers OpenSource"
    );

    shell.actions.calls.clear();
    let tool_pt = rail_button(&shell, 1);
    let moved = send(
        &mut shell,
        pointer_event(PointerAction::Moved, tool_pt),
        &lengths,
    );
    assert!(moved.redraw, "moving onto rail button requests redraw");
    click(&mut shell, tool_pt, &lengths);
    assert!(
        shell.actions.calls.contains(&trendline_call()),
        "clicking a rail tool runs its command"
    );
    let left = send(
        &mut shell,
        pointer_event(PointerAction::Left, Point::new(0.0, 0.0)),
        &lengths,
    );
    assert!(left.redraw, "pointer leaving shell clears hover");
}

#[test]
fn touch_tap_on_rail_runs_the_tool() {
    let lengths = Lengths::base();
    let mut shell = shell_with_tool();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let tool_pt = rail_button(&shell, 1);

    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        send(
            &mut shell,
            Event::Input(Input::Touch(TouchEvent {
                finger: 1,
                phase,
                point: tool_pt,
            })),
            &lengths,
        );
    }
    assert!(
        shell.actions.calls.contains(&trendline_call()),
        "touching a rail tool runs its command"
    );
}

#[test]
fn wasm_module_builds_and_handles_lifecycle() {
    use std::rc::Rc;

    use achart_host::{
        Grants, HostServices, InvokedBy, Limits, Logs, PluginShell, Runtime, read_commands,
        read_manifest,
    };
    use achart_host_wasmtime::{WasmtimeRuntime, build_plugin};

    let wasm = build_plugin!("achart-plugin-shell-default").unwrap();
    let manifest = read_manifest(&wasm).unwrap();
    assert_eq!(manifest.id, "shell.default", "manifest id must match");
    assert!(
        manifest.permissions.is_empty(),
        "shells hold no permissions"
    );
    assert!(
        read_commands(&wasm)
            .unwrap()
            .command("new-window")
            .is_some(),
        "shell must declare its commands"
    );

    let runtime = WasmtimeRuntime::new().unwrap();
    let module = runtime.load(&wasm).unwrap();
    let services = HostServices::new(Logs::new(), Grants::new(&manifest, &[]))
        .with_measure(Rc::new(FixedMeasure));
    let link = services.link();
    let limits = Limits {
        fuel: WASM_FUEL,
        memory_bytes: WASM_MEMORY_BYTES,
        deadline_ticks: None,
    };
    let instance = runtime.instantiate(&module, limits, services).unwrap();
    let mut plugin = PluginShell::new(instance, link, WASM_FUEL);
    plugin.start(None).unwrap();
    plugin.installed(Installed::default()).unwrap();
    let viewed = plugin.view(single_chart_view(Some("94,200"))).unwrap();
    assert!(
        viewed
            .items
            .iter()
            .any(|item| matches!(item, Item::Charts { .. })),
        "wasm shell View must place charts"
    );
    plugin
        .command(
            ShellCommand {
                command: "toggle-toolbar".into(),
                window: WindowId(0),
            },
            InvokedBy::User,
        )
        .unwrap();
    let decoded = LayoutState::decode(&plugin.save().unwrap()).unwrap();
    assert!(!decoded.show_rail, "saved state preserves toggled rail");
}

#[test]
fn the_wasm_shell_reports_toggle_tools_to_the_host_as_tools_come_and_go() {
    use achart_host::{
        Bus, Grants, HostServices, Limits, Logs, PluginShell, Runtime, read_commands, read_manifest,
    };
    use achart_host_wasmtime::{WasmtimeRuntime, build_plugin};

    let wasm = build_plugin!("achart-plugin-shell-default").unwrap();
    let manifest = read_manifest(&wasm).unwrap();
    let commands = read_commands(&wasm).unwrap();
    let bus = Bus::new();
    bus.install_commands(&manifest.id, commands.clone());
    let runtime = WasmtimeRuntime::new().unwrap();
    let module = runtime.load(&wasm).unwrap();
    let services = HostServices::new(Logs::new(), Grants::new(&manifest, &[]))
        .with_commands(&manifest.id, commands)
        .with_command_states(bus.clone());
    let link = services.link();
    let limits = Limits {
        fuel: WASM_FUEL,
        memory_bytes: WASM_MEMORY_BYTES,
        deadline_ticks: None,
    };
    let instance = runtime.instantiate(&module, limits, services).unwrap();
    let mut plugin = PluginShell::new(instance, link, WASM_FUEL);
    let reported = || bus.command_availability(&manifest.id, "toggle-toolbar");

    plugin.start(None).unwrap();
    assert_eq!(reported(), Availability::Enabled, "nothing reported yet");
    plugin.installed(Installed::default()).unwrap();
    assert_eq!(reported(), Availability::Hidden, "no tools to toggle");
    let with_tool = Installed {
        tools: vec![ToolPlugin {
            plugin: "tool.trend-line".into(),
            name: "Trend line".into(),
            icon: None,
        }],
        ..Installed::default()
    };
    plugin.installed(with_tool).unwrap();
    assert_eq!(reported(), Availability::Enabled, "a tool brings it back");
}

mod active_chart;
mod chrome_parts;
mod details;
mod marks;
mod odd_sizes;
mod rail;
mod top_bar;
mod trade;
