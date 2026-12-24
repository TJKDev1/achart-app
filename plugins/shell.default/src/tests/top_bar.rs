//! Tests of the top bar, the drawing-tools rail and the readout: which controls show, what they
//! send, how the top bar compacts in a narrow window, and when the rail appears.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use achart_sdk::Shell;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Length, Paint, Point, Weight};
use achart_sdk::shell::{
    ChartSource, Installed, InstalledCommand, Item, KeyboardTarget, PanelPlugin, WindowView,
};
use achart_sdk::view::LinkGroup;
use achart_ui::{Axis, ButtonKind, Gap, Menu, MenuItem, Widget};

use super::details::{custom_lengths, installed_command, rect};
use super::rail::with_tools;
use super::{
    FixedMeasure, RAIL, Recorded, Recorder, near, sample_chart, sample_view, single_chart_view,
    two_chart_view,
};
use crate::Workstation;
use crate::chrome::{
    ADD_COMMAND, CommandRef, Compact, DARK_MODE_COMMAND, Fit, Message, PALETTE_COMMAND,
    SETTINGS_COMMAND, TopBar, app_controls, bar_width, chart_controls, natural_width,
    timeframe_label, top_bar_tree,
};
use crate::layout::{Metrics, text_width};
use crate::readout::{Readout, readout_item};
use crate::state::LayoutState;
use crate::surface::{Env, view_strip};
use achart_sdk::draw::semantic::Node;

/// Base lengths' metrics, for fitting top bars in tests.
static METRICS: LazyLock<Metrics> =
    LazyLock::new(|| Metrics::of(&Lengths::base(), &FixedMeasure, RAIL));

/// Room for the whole top bar.
pub(super) fn roomy() -> Fit<'static> {
    Fit {
        width: 10_000.0,
        metrics: &METRICS,
        measure: &FixedMeasure,
    }
}

/// The top bar's context, for building its tree in tests: roomy, with the other windows holding
/// charts.
fn bar<'a>(installed: &'a Installed, other_windows: &'a [WindowId], has_tools: bool) -> TopBar<'a> {
    TopBar {
        installed,
        other_windows,
        other_charts: !other_windows.is_empty(),
        has_tools,
        trade: None,
        fit: roomy(),
    }
}

/// `widget`'s controls in order, nested rows flattened: a button's label, `menu <label>`,
/// `seg <options>@<selected>`, `text <content>`, `|` for a divider and `Fill`.
pub(super) fn flat(widget: &Widget<'_, Message>) -> Vec<String> {
    let mut out = Vec::new();
    flatten(widget, &mut out);
    out
}

fn flatten(widget: &Widget<'_, Message>, out: &mut Vec<String>) {
    match widget {
        Widget::Stack(stack) => {
            for child in &stack.children {
                flatten(child, out);
            }
        }
        // The search field's label ends in the spaces that widen it.
        Widget::Button(button) => out.push(button.label.trim_end().to_owned()),
        Widget::Menu(menu) => out.push(format!("menu {}", menu.label)),
        Widget::Segmented(choices) => out.push(format!(
            "seg {}@{}",
            choices.options.join(" "),
            choices.selected
        )),
        Widget::Fill => out.push("Fill".to_owned()),
        Widget::Divider => out.push("|".to_owned()),
        Widget::Text(text) => out.push(format!("text {}", text.content)),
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
        | Widget::Grid(_) => out.push(format!("{widget:?}")),
    }
}

/// Every widget of `widget`'s tree, depth first.
fn walk<'w>(widget: &'w Widget<'static, Message>) -> Vec<&'w Widget<'static, Message>> {
    let mut out = vec![widget];
    if let Widget::Stack(stack) = widget {
        for child in &stack.children {
            out.extend(walk(child));
        }
    }
    out
}

/// The top bar's menu labelled `label`.
pub(super) fn menu<'w>(
    widget: &'w Widget<'static, Message>,
    label: &str,
) -> &'w Menu<'static, Message> {
    walk(widget)
        .into_iter()
        .find_map(|found| {
            if let Widget::Menu(menu) = found
                && menu.label == label
            {
                Some(menu)
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("no menu {label}"))
}

/// What the top bar's button labelled `label` sends.
fn pressed(widget: &Widget<'static, Message>, label: &str) -> Message {
    walk(widget)
        .into_iter()
        .find_map(|found| {
            if let Widget::Button(button) = found
                && button.label.trim_end() == label
            {
                button.on_press.clone()
            } else {
                None
            }
        })
        .unwrap_or_else(|| panic!("no enabled button {label}"))
}

/// The labels of `menu`'s items, `-` for a separator and `(label)` for a disabled one.
pub(super) fn items(menu: &Menu<'static, Message>) -> Vec<String> {
    menu.items
        .iter()
        .map(|item| match item {
            MenuItem::Action(action) if action.on_select.is_some() => action.label.to_string(),
            MenuItem::Action(action) => format!("({})", action.label),
            MenuItem::Separator => "-".to_owned(),
        })
        .collect()
}

#[test]
fn a_window_with_no_chart_offers_opening_one_search_and_layout() {
    let installed = Installed::default();
    let empty = sample_view(0, vec![], vec![], KeyboardTarget::Shell);
    let top = top_bar_tree(
        &empty,
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    assert_eq!(flat(&top), ["Open", "Fill", "Search", "menu Layout"]);
    assert_eq!(pressed(&top, "Open"), Message::OpenSource);
    assert_eq!(
        items(menu(&top, "Layout")),
        [
            "(Split right)",
            "(Split below)",
            "(Close chart)",
            "-",
            "New window"
        ]
    );
}

#[test]
fn one_chart_shows_a_link_menu_only_with_something_to_link() {
    let installed = Installed::default();
    let mut chart = single_chart_view(None);
    let plain = top_bar_tree(
        &chart,
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    assert_eq!(
        flat(&plain),
        [
            "BTCUSDT",
            "|",
            "seg 15m 1h 4h 1D@1",
            "menu More",
            "Fill",
            "Search",
            "menu Layout"
        ],
        "one unlinked chart with nothing to link to shows no link menu"
    );
    assert_eq!(
        items(menu(&plain, "Layout")),
        [
            "Split right",
            "Split below",
            "(Close chart)",
            "-",
            "New window"
        ],
        "without panels or tools the Layout menu has no toggles"
    );

    chart.charts[0].link = Some(LinkGroup(1));
    let linked = top_bar_tree(
        &chart,
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    assert_eq!(
        flat(&linked)[5],
        "menu Link B",
        "a linked chart keeps its link menu so it can leave the group"
    );
    assert_eq!(
        items(menu(&linked, "Link B")),
        ["Unlinked", "Link A", "Link B", "Link C", "Link D"]
    );
    let other_window = top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &bar(&installed, &[WindowId(1)], false),
    );
    assert_eq!(
        flat(&other_window)[5],
        "menu Link",
        "another window has a chart to link to"
    );
}

#[test]
fn another_window_with_no_chart_gives_nothing_to_link_to() {
    let installed = Installed::default();
    let empty_other = top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &TopBar {
            other_charts: false,
            ..bar(&installed, &[WindowId(1)], false)
        },
    );
    assert!(
        !flat(&empty_other).contains(&"menu Link".to_owned()),
        "another window with no chart gives nothing to link to"
    );
    assert!(
        items(menu(&empty_other, "Layout")).contains(&"To window 2".to_owned()),
        "the chart can still move to that window"
    );
}

#[test]
fn top_bar_groups_the_chart_controls_and_the_app_controls() {
    let installed = Installed::default();
    let top = top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    let Widget::Stack(row) = &top else {
        panic!("expected the bar's row");
    };
    assert_eq!(row.gap, Gap::Medium, "groups sit `space.medium` apart");
    assert!(
        matches!(&row.children[0], Widget::Button(b) if b.label == "BTCUSDT"),
        "a group of one is the control itself"
    );
    assert!(
        matches!(&row.children[1], Widget::Divider),
        "an upright divider stands between two groups"
    );
    assert!(
        matches!(&row.children[2], Widget::Stack(group) if group.gap == Gap::Small
            && group.children.len() == 2),
        "the timeframes and More are one group, `space.small` apart"
    );
    assert!(
        matches!(&row.children[3], Widget::Fill),
        "no divider before Fill"
    );
}

#[test]
fn the_shell_passes_its_tools_to_the_top_bar() {
    let lengths = Lengths::base();
    let layout_items = |shell: &mut Workstation<Recorder>| {
        let view = single_chart_view(None);
        shell.view(&view, &lengths, &FixedMeasure).unwrap();
        let chrome = &shell.windows[&WindowId(0)];
        let fit = Fit {
            width: chrome.geometry.top_bar.width,
            metrics: &chrome.metrics,
            measure: &FixedMeasure,
        };
        items(menu(&shell.top_tree(&view, None, fit), "Layout"))
    };
    let mut shell: Workstation<Recorder> = Workstation::default();
    assert!(!layout_items(&mut shell).contains(&"Hide tools".to_owned()));
    shell.installed(with_tools()).unwrap();
    assert!(layout_items(&mut shell).contains(&"Hide tools".to_owned()));
}

#[test]
fn two_charts_show_tabs_and_layout_lists_moves_and_toggles() {
    let alone = top_bar_tree(
        &two_chart_view(),
        &LayoutState::default(),
        &bar(&Installed::default(), &[], false),
    );
    assert!(
        flat(&alone).contains(&"menu Link".to_owned()),
        "two charts in one window can be linked"
    );

    let installed = Installed::default();
    let two = two_chart_view();
    let state = LayoutState {
        isolated: BTreeMap::from([(WindowId(0), ChartId(2))]),
        ..LayoutState::default()
    };
    let top = top_bar_tree(&two, &state, &bar(&installed, &[WindowId(1)], true));
    assert_eq!(
        flat(&top),
        [
            "ETHUSDT",
            "|",
            "seg All BTCUSDT ETHUSDT@2",
            "|",
            "seg 15m 1h 4h 1D@2",
            "menu More",
            "|",
            "menu Link",
            "Fill",
            "Search",
            "menu Layout"
        ]
    );
    assert_eq!(
        items(menu(&top, "Layout")),
        [
            "Split right",
            "Split below",
            "Close chart",
            "-",
            "New window",
            "To window 2",
            "-",
            "Hide tools",
            "Hide panels"
        ]
    );
}

#[test]
fn top_bar_shows_app_buttons_only_for_the_apps_commands() {
    let installed = Installed {
        panels: vec![PanelPlugin {
            plugin: "panel.watchlist".into(),
            name: "Watchlist".into(),
        }],
        commands: vec![
            installed_command(None, ADD_COMMAND, None),
            installed_command(None, SETTINGS_COMMAND, None),
        ],
        ..Installed::default()
    };
    let mut chart = single_chart_view(None);
    chart.charts[0].timeframe = "5m".into();
    let state = LayoutState {
        show_rail: false,
        ..LayoutState::default()
    };
    let top = top_bar_tree(&chart, &state, &bar(&installed, &[], true));
    assert_eq!(
        flat(&top),
        [
            "BTCUSDT",
            "|",
            "seg 15m 1h 4h 1D@4",
            "menu 5m",
            "|",
            "Indicators",
            "Fill",
            "Search",
            "menu Layout",
            "|",
            "Settings"
        ],
        "a timeframe outside the four chooses none and names the More menu"
    );
    assert_eq!(items(menu(&top, "5m")), ["1m", "5m", "30m", "1W"]);
    assert_eq!(
        items(menu(&top, "Layout"))[5..],
        ["-", "Watchlist", "-", "Show tools"],
        "installed panels open from Layout, and the rail's toggle names its state"
    );

    let plugins_only = Installed {
        panels: Vec::new(),
        commands: vec![
            installed_command(Some("tool.line"), ADD_COMMAND, None),
            installed_command(Some("tool.line"), SETTINGS_COMMAND, None),
        ],
        ..Installed::default()
    };
    let without = flat(&top_bar_tree(
        &chart,
        &state,
        &bar(&plugins_only, &[], false),
    ));
    assert!(
        !without.iter().any(|l| l == "Indicators" || l == "Settings"),
        "Indicators and Settings run the app's commands, never a plugin's: {without:?}"
    );
}

#[test]
fn top_bar_controls_set_timeframes_and_run_app_commands() {
    let installed = Installed {
        panels: Vec::new(),
        commands: vec![
            installed_command(None, ADD_COMMAND, None),
            installed_command(None, SETTINGS_COMMAND, None),
        ],
        ..Installed::default()
    };
    let chart = single_chart_view(None);
    let top = top_bar_tree(
        &chart,
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    let select = walk(&top)
        .into_iter()
        .find_map(|found| {
            if let Widget::Segmented(choices) = found
                && choices.label == "Timeframe"
            {
                choices.on_select.as_ref()
            } else {
                None
            }
        })
        .expect("enabled timeframe segments");
    let picked: Vec<Message> = (0..4).map(|index| select.message(index)).collect();
    assert_eq!(
        picked,
        [
            Message::SetTimeframe("15m".into()),
            Message::SetTimeframe("1h".into()),
            Message::SetTimeframe("4h".into()),
            Message::SetTimeframe("1d".into()),
        ],
        "1D sends the chart's 1d timeframe"
    );
    assert!(matches!(
        &menu(&top, "More").items[0],
        MenuItem::Action(a) if a.on_select == Some(Message::SetTimeframe("1m".into()))
    ));
    assert_eq!(pressed(&top, "BTCUSDT"), Message::OpenSource);
    assert_eq!(pressed(&top, "Search"), Message::Search);
    assert_eq!(
        pressed(&top, "Indicators"),
        Message::Run(CommandRef::app(ADD_COMMAND))
    );
    assert_eq!(
        pressed(&top, "Settings"),
        Message::Run(CommandRef::app(SETTINGS_COMMAND))
    );
}

#[test]
fn rail_shows_only_with_tools_and_hides_on_toggle() {
    let lengths = Lengths::base();
    let rail = |shell: &mut Workstation<Recorder>| {
        shell
            .view(&single_chart_view(None), &lengths, &FixedMeasure)
            .unwrap();
        shell.windows[&WindowId(0)].geometry.rail
    };
    let mut shell: Workstation<Recorder> = Workstation::default();
    assert!(
        rail(&mut shell).is_none(),
        "no tool plugin, no rail: the chart starts at the window's left edge"
    );
    shell.installed(with_tools()).unwrap();
    let shown = rail(&mut shell).expect("a tool plugin shows the rail");
    let widest = text_width(
        "tool.fib",
        lengths.length(LengthToken::TextMd),
        &FixedMeasure,
    );
    assert!(shown.rect.width > widest, "the rail fits its widest label");
    shell.apply_message(WindowId(0), Message::ToggleRail);
    assert!(rail(&mut shell).is_none(), "Hide tools hides the rail");
}

#[test]
fn search_runs_the_app_palette_or_opens_the_host_palette() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    shell.apply_message(WindowId(0), Message::Search);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::OpenPalette {
            window: WindowId(0),
            scope: None,
            anchored: false,
        }),
        "without the app's palette command, Search opens the host's palette at the top"
    );
    shell
        .installed(Installed {
            panels: Vec::new(),
            commands: vec![
                // A plugin's command of the same id is not the app's.
                installed_command(Some("panel.watchlist"), PALETTE_COMMAND, None),
            ],
            ..Installed::default()
        })
        .unwrap();
    shell.apply_message(WindowId(0), Message::Search);
    assert!(matches!(
        shell.actions.calls.last(),
        Some(Recorded::OpenPalette { .. })
    ));
    shell
        .installed(Installed {
            panels: Vec::new(),
            commands: vec![installed_command(None, PALETTE_COMMAND, None)],
            ..Installed::default()
        })
        .unwrap();
    shell.apply_message(WindowId(0), Message::Search);
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::RunCommand {
            window: WindowId(0),
            plugin: None,
            id: PALETTE_COMMAND.into(),
            node: None,
        })
    );
    let fib = CommandRef {
        plugin: Some("tool.fib".into()),
        id: "fib".into(),
    };
    shell.apply_message(WindowId(0), Message::Run(fib));
    assert_eq!(
        shell.actions.calls.last(),
        Some(&Recorded::RunCommand {
            window: WindowId(0),
            plugin: Some("tool.fib".into()),
            id: "fib".into(),
            node: None,
        })
    );
}

/// The text runs of a readout drawing: content, size, weight and colour.
fn readout_runs(item: &Item) -> Vec<(String, Length, Weight, Paint)> {
    let Item::Drawing { commands, .. } = item else {
        panic!("expected drawing");
    };
    let Some(Command::Clip { commands, .. }) = commands.first() else {
        panic!("expected clip");
    };
    commands
        .iter()
        .filter_map(|command| {
            if let Command::Text {
                content,
                size,
                weight,
                color,
                ..
            } = command
            {
                Some((content.clone(), *size, *weight, *color))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn readout_symbol_is_large_and_strong_with_the_timeframe_muted() {
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure, RAIL);
    let Readout { item, legend } = readout_item(
        &sample_chart(1, "BTCUSDT", "1h", Some("94,200")),
        rect(0.0, 0.0, 800.0, 600.0),
        &metrics,
        &FixedMeasure,
    )
    .expect("readout");
    let runs = readout_runs(&item);
    assert_eq!(
        runs[..2],
        [
            (
                "BTCUSDT".to_owned(),
                Length::Token(LengthToken::TextLg),
                Weight::Token(WeightToken::Strong),
                Paint::Token(ColorToken::Text)
            ),
            (
                "1h".to_owned(),
                Length::Token(LengthToken::TextSm),
                Weight::Token(WeightToken::Text),
                Paint::Token(ColorToken::TextMuted)
            ),
        ]
    );
    assert!(near(legend.y, 8.0 + 14.0 + 4.0 + 32.0 + 4.0));
    assert!(near(legend.x, 16.0));
    assert_eq!(legend, Point::new(16.0, legend.y));
}

#[test]
fn timeframes_read_with_days_and_weeks_in_upper_case() {
    for (timeframe, label) in [
        ("1d", "1D"),
        ("1w", "1W"),
        ("15m", "15m"),
        ("4h", "4h"),
        ("d", "d"),
        ("", ""),
    ] {
        assert_eq!(timeframe_label(timeframe), label);
    }
    let metrics = Metrics::of(&custom_lengths(), &FixedMeasure, RAIL);
    let Readout { item, .. } = readout_item(
        &sample_chart(1, "BTCUSDT", "1d", Some("94,200")),
        rect(0.0, 0.0, 800.0, 600.0),
        &metrics,
        &FixedMeasure,
    )
    .expect("readout");
    assert_eq!(
        readout_runs(&item)[1].0,
        "1D",
        "the readout reads 1D as the bar does"
    );
}

#[test]
fn a_timeframe_outside_both_lists_names_the_more_menu() {
    let mut chart = single_chart_view(None);
    chart.charts[0].timeframe = "30m".into();
    let installed = Installed::default();
    let top = top_bar_tree(
        &chart,
        &LayoutState::default(),
        &bar(&installed, &[], false),
    );
    assert_eq!(flat(&top)[2..4], ["seg 15m 1h 4h 1D@4", "menu 30m"]);
    assert_eq!(items(menu(&top, "30m")), ["1m", "5m", "30m", "1W"]);
}

/// Two linked charts, the first from Kraken, with Indicators, Settings, the palette's
/// shortcut, the light or dark switch and two chart types installed: every control shows once
/// a tab isolates the first chart.
pub(super) fn crowded() -> (WindowView, Installed) {
    let mut view = two_chart_view();
    view.charts[0].link = Some(LinkGroup(0));
    view.charts[0].source = Some(ChartSource {
        name: "Kraken".into(),
        connection: None,
    });
    let installed = Installed {
        panels: Vec::new(),
        commands: vec![
            installed_command(None, ADD_COMMAND, None),
            installed_command(None, SETTINGS_COMMAND, None),
            InstalledCommand {
                chord_labels: vec!["Ctrl+K".into()],
                ..installed_command(None, PALETTE_COMMAND, None)
            },
            installed_command(None, DARK_MODE_COMMAND, Some(false)),
            chart_type("chart.candles", "Candles", true),
            chart_type("chart.line", "Line", false),
        ],
        ..Installed::default()
    };
    (view, installed)
}

/// The app's chart-type command for `kind`, titled `title`, on when it draws the chart.
fn chart_type(kind: &str, title: &str, on: bool) -> InstalledCommand {
    InstalledCommand {
        title: title.into(),
        ..installed_command(None, &format!("chart.type.{kind}"), Some(on))
    }
}

/// A tab isolating the first chart of window 0.
fn isolated_first() -> LayoutState {
    LayoutState {
        isolated: BTreeMap::from([(WindowId(0), ChartId(1))]),
        ..LayoutState::default()
    }
}

#[test]
fn however_narrow_the_app_controls_stay() {
    let (view, installed) = crowded();
    let state = isolated_first();
    let narrow = TopBar {
        fit: Fit {
            width: 1.0,
            ..roomy()
        },
        ..bar(&installed, &[], false)
    };
    assert_eq!(
        flat(&top_bar_tree(&view, &state, &narrow)),
        [
            "\u{2026}",
            "Fill",
            "Search",
            "menu Layout",
            "|",
            "Dark mode",
            "Settings"
        ],
        "however narrow, the app controls stay"
    );
}

#[test]
fn a_symbol_is_cut_only_once_nothing_else_can_go() {
    let (view, installed) = crowded();
    let symbol = |width: f32| {
        let bar = TopBar {
            fit: Fit { width, ..roomy() },
            ..bar(&installed, &[], false)
        };
        let shown = flat(&top_bar_tree(&view, &isolated_first(), &bar));
        let app = shown.iter().position(|control| control == "Fill").unwrap();
        (shown[0].clone(), app)
    };
    let probe = bar(&installed, &[], false);
    let narrowest = Compact::NoTimeframe;
    let state = isolated_first();
    let app_w = natural_width(&app_controls(&view, &state, &probe, narrowest), roomy());
    let least = bar_width(
        &chart_controls(&view, &state, &probe, narrowest),
        app_w,
        roomy(),
    );
    assert_eq!(symbol(least), ("BTCUSDT".into(), 1), "alone, and whole");
    // Every letter is as wide, so the ellipsis takes the place of the last one that fits.
    let letter = text_width("B", roomy().metrics.text_md, &FixedMeasure);
    assert_eq!(symbol(least - 0.5).0, "BTCUS\u{2026}");
    assert_eq!(symbol(least - 1.5 * letter).0, "BTCU\u{2026}");
}

/// The options of the bar's chart tabs over `view`.
fn tabs(view: &WindowView) -> Vec<String> {
    let installed = Installed::default();
    let top = top_bar_tree(view, &LayoutState::default(), &bar(&installed, &[], false));
    let options = walk(&top).into_iter().find_map(|widget| {
        if let Widget::Segmented(choices) = widget {
            Some(choices.options.iter().map(ToString::to_string).collect())
        } else {
            None
        }
    });
    options.expect("the chart tabs come first")
}

#[test]
fn tabs_of_the_same_symbol_tell_themselves_apart_by_timeframe() {
    let mut view = two_chart_view();
    assert_eq!(tabs(&view), ["All", "BTCUSDT", "ETHUSDT"]);
    view.charts[1].symbol = "BTCUSDT".into();
    view.charts[0].timeframe = "1h".into();
    view.charts[1].timeframe = "1d".into();
    assert_eq!(tabs(&view), ["All", "BTCUSDT 1h", "BTCUSDT 1D"]);
    view.charts[1].timeframe = "1h".into();
    assert_eq!(tabs(&view), ["All", "BTCUSDT 1h · 1", "BTCUSDT 1h · 2"]);
    // Their place among those that say the same, not in the window.
    let mut four = view.clone();
    four.charts
        .insert(1, sample_chart(3, "BTCUSDT", "4h", None));
    four.charts.push(sample_chart(4, "BTCUSDT", "4h", None));
    assert_eq!(
        tabs(&four)[1..],
        [
            "BTCUSDT 1h · 1",
            "BTCUSDT 4h · 1",
            "BTCUSDT 1h · 2",
            "BTCUSDT 4h · 2"
        ]
    );
    view.charts[1].timeframe = String::new();
    assert_eq!(tabs(&view), ["All", "BTCUSDT 1h", "BTCUSDT"]);
    view.charts[0].symbol = String::new();
    view.charts[1].symbol = String::new();
    assert_eq!(tabs(&view), ["All", "Chart 1", "Chart 2"]);
}

#[test]
fn a_menu_named_by_what_is_chosen_in_it_is_strong() {
    let (mut view, installed) = crowded();
    let kinds = |view: &WindowView, compact| -> Vec<(String, ButtonKind)> {
        let probe = bar(&installed, &[], false);
        let controls = chart_controls(view, &isolated_first(), &probe, compact);
        controls
            .iter()
            .flat_map(walk)
            .filter_map(|widget| {
                if let Widget::Menu(menu) = widget
                    && let achart_ui::MenuTrigger::Button { label, kind } = &menu.trigger
                {
                    Some((label.to_string(), *kind))
                } else {
                    None
                }
            })
            .collect()
    };
    let chosen = |label: &str| (label.to_owned(), ButtonKind::On);
    let plain = |label: &str| (label.to_owned(), ButtonKind::Quiet);
    // One of the four segments says what is chosen, so More doesn't.
    let full = kinds(&view, Compact::Full);
    assert_eq!(full, [plain("More"), chosen("Link A")]);
    let menus = kinds(&view, Compact::TimeframeMenu);
    assert_eq!(menus, [chosen("1h"), chosen("Link A")]);
    view.charts[0].timeframe = "5m".into();
    view.charts[0].link = None;
    let full = kinds(&view, Compact::Full);
    assert_eq!(full, [chosen("5m"), plain("Link")]);
    view.charts[0].timeframe = String::new();
    let menus = kinds(&view, Compact::TimeframeMenu);
    assert_eq!(menus, [plain("Timeframe"), plain("Link")]);
}

#[test]
fn the_source_sits_by_its_symbol_with_room_after_it() {
    let (mut view, installed) = crowded();
    let group = |view: &WindowView| {
        let probe = bar(&installed, &[], false);
        let mut controls = chart_controls(view, &LayoutState::default(), &probe, Compact::Full);
        natural_width(&controls.remove(0), roomy())
    };
    let named = group(&view);
    view.charts[0].source = None;
    let metrics = roomy().metrics;
    let source = text_width("Kraken", metrics.text_md, &FixedMeasure);
    // `space.small` three times, and `space.medium` comes before the divider.
    assert!(near(named - group(&view), source + 3.0 * metrics.space_sm));
}

#[test]
fn a_narrow_top_bar_drops_chart_controls_in_order() {
    let (view, installed) = crowded();
    let state = isolated_first();
    let at = |width: f32| {
        let bar = TopBar {
            fit: Fit { width, ..roomy() },
            ..bar(&installed, &[], false)
        };
        flat(&top_bar_tree(&view, &state, &bar))
    };
    // The width each step needs: its chart controls with dividers, Fill and the app group.
    let probe = bar(&installed, &[], false);
    let needs = |compact: Compact| {
        let app_w = natural_width(&app_controls(&view, &state, &probe, compact), roomy());
        bar_width(
            &chart_controls(&view, &state, &probe, compact),
            app_w,
            roomy(),
        )
    };
    let full = at(needs(Compact::Full));
    assert!(full.contains(&"Indicators".to_owned()), "{full:?}");
    assert!(full.contains(&"text Kraken".to_owned()), "{full:?}");
    let steps = [
        (Compact::NoSource, "text Kraken"),
        (Compact::SearchIcon, "text Kraken"),
        (Compact::NoIndicators, "Indicators"),
        (Compact::NoChartType, "Candles"),
        (Compact::TimeframeMenu, "seg 15m 1h 4h 1D@1"),
        (Compact::NoLink, "menu Link A"),
        (Compact::NoTabs, "seg All BTCUSDT ETHUSDT@1"),
        (Compact::NoTimeframe, "menu 1h"),
    ];
    let own_name = at(needs(Compact::Full) - 0.5);
    assert_eq!(own_name, at(needs(Compact::OwnName)), "the room goes first");
    assert!(own_name.contains(&"text Kraken".to_owned()), "{own_name:?}");
    let mut width_before = needs(Compact::OwnName);
    for (compact, gone) in steps {
        let shown = at(needs(compact));
        let before = at(width_before - 0.5);
        assert!(
            !shown.contains(&gone.to_owned()),
            "{compact:?} drops {gone}: {shown:?}"
        );
        assert_eq!(
            shown, before,
            "{compact:?} is the step just short of the one before"
        );
        width_before = needs(compact);
    }
    assert_eq!(
        at(needs(Compact::TimeframeMenu))[4],
        "menu 1h",
        "the timeframes become one menu, named for the chart's"
    );
}

/// The app's command that says that the source named `name` has `timeframe`.
fn timeframe_of(name: &str, timeframe: &str) -> InstalledCommand {
    InstalledCommand {
        title: name.into(),
        ..installed_command(None, &format!("chart.timeframe.src.one.{timeframe}"), None)
    }
}

/// The timeframes the bar of `view` offers: those side by side, then the menu's label and its items.
fn offered(view: &WindowView, installed: &Installed, compact: Compact) -> Vec<String> {
    let state = LayoutState::default();
    let controls = chart_controls(view, &state, &bar(installed, &[], false), compact);
    let mut offered = Vec::new();
    for found in controls.iter().flat_map(walk) {
        if let Widget::Segmented(choices) = found
            && choices.label == "Timeframe"
        {
            offered.extend(choices.options.iter().map(ToString::to_string));
            let picked = choices.on_select.as_ref().unwrap();
            let last = choices.options.len() - 1;
            assert_eq!(picked.message(last + 1), picked.message(last));
        }
        if let Widget::Menu(menu) = found
            && menu.key == achart_ui::Key::named("top.more-timeframes")
        {
            offered.push(format!("{}:", menu.label));
            offered.extend(items(menu));
        }
    }
    offered
}

#[test]
fn the_bar_offers_the_timeframes_the_app_lists_for_the_charts_source() {
    let (mut view, mut installed) = crowded();
    let wide = Compact::Full;
    // Until the app says that it lists them, the bar has some of its own.
    let any = ["15m", "1h", "4h", "1D", "More:", "1m", "5m", "30m", "1W"];
    assert_eq!(offered(&view, &installed, wide), any);
    installed.commands.push(InstalledCommand {
        title: "Timeframes".into(),
        ..installed_command(None, "chart.timeframe", None)
    });
    let none: [&str; 0] = [];
    assert_eq!(offered(&view, &installed, wide), none, "it lists none");
    // Another source of the same name has some of them too.
    let again = InstalledCommand {
        title: "Kraken".into(),
        ..installed_command(None, "chart.timeframe.src.two.1h", None)
    };
    for timeframe in ["5m", "1h", "1d", "15d"] {
        installed.commands.push(timeframe_of("Kraken", timeframe));
    }
    installed.commands.push(again);
    installed.commands.push(timeframe_of("Sample", "4h"));
    let of_plugin = InstalledCommand {
        plugin: Some("other".into()),
        ..timeframe_of("Kraken", "30m")
    };
    installed.commands.push(of_plugin);
    let more = ["1h", "1D", "More:", "5m", "15D"];
    assert_eq!(offered(&view, &installed, wide), more);
    let menu = ["1h:", "5m", "1h", "1D", "15D"];
    assert_eq!(offered(&view, &installed, Compact::TimeframeMenu), menu);
    view.charts[0].timeframe = "15d".into();
    let chosen = ["1h", "1D", "15D:", "5m", "15D"];
    assert_eq!(offered(&view, &installed, wide), chosen);

    let named = |view: &mut WindowView, name: &str| {
        view.charts[0].source.as_mut().unwrap().name = name.into();
    };
    named(&mut view, "Sample");
    let gone = ["4h", "15D:", "15D"];
    assert_eq!(offered(&view, &installed, wide), gone, "still chosen");
    view.charts[0].timeframe = "4h".into();
    assert_eq!(offered(&view, &installed, wide), ["4h"], "no empty menu");
    view.charts[0].timeframe = "15d".into();
    installed.commands.push(timeframe_of("Daily", "2d"));
    named(&mut view, "Daily");
    assert_eq!(offered(&view, &installed, wide), ["15D:", "2D"]);
    named(&mut view, "File");
    for compact in [wide, Compact::TimeframeMenu] {
        assert_eq!(offered(&view, &installed, compact), none, "{compact:?}");
    }
}

#[test]
fn the_timeframe_menu_lists_every_timeframe() {
    let (view, installed) = crowded();
    let controls = chart_controls(
        &view,
        &LayoutState::default(),
        &bar(&installed, &[], false),
        Compact::TimeframeMenu,
    );
    let Some(Widget::Menu(menu)) = controls.get(2) else {
        panic!("expected the timeframe menu: {controls:?}");
    };
    assert_eq!(
        items(menu),
        ["1m", "5m", "15m", "30m", "1h", "4h", "1D", "1W"],
        "shortest first"
    );
    assert!(matches!(
        &menu.items[6],
        MenuItem::Action(a) if a.on_select == Some(Message::SetTimeframe("1d".into()))
    ));
    let mut blank = view.clone();
    blank.charts[0].timeframe = String::new();
    let controls = chart_controls(
        &blank,
        &LayoutState::default(),
        &bar(&installed, &[], false),
        Compact::TimeframeMenu,
    );
    assert!(matches!(controls.get(2), Some(Widget::Menu(m)) if m.label == "Timeframe"));
}

/// Where the top bar's text `label` ends, in window pixels, from a View's chrome drawing.
fn label_end(items: &[Item], label: &str) -> f32 {
    fn find(commands: &[Command], offset: Point, label: &str) -> Option<f32> {
        commands.iter().find_map(|command| match command {
            Command::Text {
                content,
                origin,
                size,
                ..
            } if content == label => {
                let size = match *size {
                    Length::Token(token) => Lengths::base().length(token),
                    Length::Pixels(pixels) => pixels,
                };
                Some(offset.x + origin.x + text_width(label, size, &FixedMeasure))
            }
            Command::Clip {
                offset: inner,
                commands,
                ..
            } => find(
                commands,
                Point::new(offset.x + inner.x, offset.y + inner.y),
                label,
            ),
            Command::Text { .. }
            | Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => None,
        })
    }
    items
        .iter()
        .find_map(|item| match item {
            Item::Drawing {
                step: 1, commands, ..
            } => find(commands, Point::new(0.0, 0.0), label),
            Item::Drawing { .. } | Item::Charts { .. } | Item::Panel { .. } => None,
        })
        .unwrap_or_else(|| panic!("the top bar draws {label}"))
}

#[test]
fn a_narrow_window_keeps_search_layout_and_settings_inside_the_bar() {
    let lengths = Lengths::base();
    let (mut view, installed) = crowded();
    view.width = 420.0;
    view.content.width = 420.0;
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(installed).unwrap();
    let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
    let strip = shell.windows[&WindowId(0)].geometry.top_bar;
    let right = strip.origin.x + strip.width;
    let end = label_end(&viewed.items, "Layout");
    assert!(end <= right, "Layout ends at {end}, past the bar's {right}");
    // Search and Settings are icons, so find the last one's right edge in the laid-out bar.
    let metrics = shell.windows[&WindowId(0)].metrics;
    let fit = Fit {
        width: strip.inner_width(metrics.ring),
        metrics: &metrics,
        measure: &FixedMeasure,
    };
    let tree = shell.top_tree(&view, None, fit);
    let chrome = shell.windows.get_mut(&WindowId(0)).unwrap();
    chrome.top_ui.set_semantic_tree(true);
    let env = Env {
        lengths: &lengths,
        measure: &FixedMeasure,
    };
    let frame = view_strip(&mut chrome.top_ui, &tree, strip, false, env);
    let settings = find_node(&frame.semantic.expect("a semantic tree"), "Settings")
        .expect("the Settings icon");
    let settings_end = strip.origin.x + settings.rect.x + settings.rect.width;
    assert!(
        settings_end <= right - metrics.ring,
        "Settings ends at {settings_end}, past the bar's {right} less the ring"
    );
}

/// The node named `name` in `node`'s tree.
pub(super) fn find_node(node: &Node, name: &str) -> Option<Node> {
    if node.name == name {
        return Some(node.clone());
    }
    node.children
        .iter()
        .find_map(|child| find_node(child, name))
}

#[test]
fn natural_width_adds_padding_chevrons_and_gaps_exactly() {
    // 10 px text, so a FixedMeasure label is 5.5 px a character; `space.small` 3 and
    // `space.medium` 5, so sums, products and differences all differ.
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextMd, 10.0);
    lengths.set_length(LengthToken::SmallSpace, 3.0);
    lengths.set_length(LengthToken::MediumSpace, 5.0);
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let fit = Fit {
        width: 1_000.0,
        metrics: &metrics,
        measure: &FixedMeasure,
    };
    let button = Widget::button(achart_ui::Key::named("b"), "More", Message::Search);
    // "More" is 22 px, plus 5 on each side.
    assert!(near(natural_width(&button, fit), 32.0));
    let more = Widget::Menu(Menu {
        key: achart_ui::Key::named("m"),
        label: "More".into(),
        trigger: achart_ui::MenuTrigger::Button {
            label: "More".into(),
            kind: ButtonKind::Quiet,
        },
        items: Vec::new(),
    });
    // The button's 32, `space.small` 3 and a chevron of `space.medium` 5.
    assert!(near(natural_width(&more, fit), 40.0));
    let segments = Widget::segmented(
        achart_ui::Key::named("s"),
        "Timeframe",
        vec!["ab".into(), "cdef".into()],
        0,
        |_| Message::Search,
    );
    // (11 + 10) + (22 + 10).
    assert!(near(natural_width(&segments, fit), 53.0));
    let row = Widget::Stack(achart_ui::Stack {
        axis: Axis::Row,
        gap: Gap::Small,
        padding: Gap::None,
        children: vec![button, more, segments],
    });
    // 32 + 40 + 53, and two gaps of 3.
    assert!(near(natural_width(&row, fit), 131.0));
}

#[test]
fn the_link_menu_counts_charts_in_other_windows_only() {
    let lengths = Lengths::base();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let mine = single_chart_view(None);
    let has_link = |shell: &mut Workstation<Recorder>| {
        shell.view(&mine, &lengths, &FixedMeasure).unwrap();
        flat(&shell.top_tree(&mine, None, roomy())).contains(&"menu Link".to_owned())
    };
    assert!(
        !has_link(&mut shell),
        "this window's own chart is not another chart"
    );
    let empty = sample_view(1, Vec::new(), Vec::new(), KeyboardTarget::Shell);
    shell.view(&empty, &lengths, &FixedMeasure).unwrap();
    assert!(
        !has_link(&mut shell),
        "an empty other window gives nothing to link to"
    );
    let charted = sample_view(
        1,
        vec![sample_chart(2, "ETHUSDT", "1h", None)],
        Vec::new(),
        KeyboardTarget::Chart(ChartId(2)),
    );
    shell.view(&charted, &lengths, &FixedMeasure).unwrap();
    assert!(
        has_link(&mut shell),
        "a chart in another window can be linked"
    );
}

/// Each text, fill and line `commands` draws and its colour, clips flattened.
pub(super) fn paints(commands: &[Command]) -> Vec<(&str, Paint)> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::Text { content, color, .. } => vec![(content.as_str(), *color)],
            Command::FillRects { color, .. } | Command::FillTriangles { color, .. } => {
                vec![("fill", *color)]
            }
            Command::Segments { stroke, .. }
            | Command::Polyline { stroke, .. }
            | Command::StrokeRects { stroke, .. } => vec![("line", stroke.color)],
            Command::Clip { commands, .. } => paints(commands),
            Command::Shadow { .. } => Vec::new(),
        })
        .collect()
}

/// What the top bar over `view` draws with `installed`, as [`paints`] gives it, in a theme that marks
/// its selected rows.
pub(super) fn bar_paints(mut view: WindowView, installed: Installed) -> Vec<(String, Paint)> {
    view.width = 1400.0;
    view.content.width = 1400.0;
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::SelectedRowMarkWidth, 2.0);
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(installed).unwrap();
    let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
    // The bar's strip comes first, up to the dock's.
    let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
        panic!("the strips");
    };
    let Some(Command::Clip { commands, .. }) = commands.get(2) else {
        panic!("the bar's fill, its divider and its controls: {commands:?}");
    };
    let found = paints(commands).into_iter();
    found
        .map(|(what, color)| (what.to_owned(), color))
        .collect()
}

/// The colours of what `found` draws under the name `what`.
pub(super) fn colors(found: &[(String, Paint)], what: &str) -> Vec<Paint> {
    let drawn = found.iter().filter(|(name, _)| name == what);
    drawn.map(|&(_, color)| color).collect()
}

#[test]
fn the_bar_mutes_the_tabs_that_arent_chosen() {
    let found = bar_paints(two_chart_view(), Installed::default());
    let muted = [Paint::Token(ColorToken::TextMuted)];
    assert_eq!(colors(&found, "ETHUSDT"), muted);
    assert_ne!(colors(&found, "All"), muted, "the chosen one");
}

#[test]
fn a_chart_type_without_an_icon_is_muted_while_off() {
    let (mut view, mut installed) = crowded();
    view.charts.truncate(1);
    let bars = chart_type("chart.bars", "Bars", false);
    installed.commands.push(bars);
    let found = bar_paints(view, installed);
    assert_eq!(
        colors(&found, "Bars"),
        [Paint::Token(ColorToken::TextMuted)]
    );
}

#[test]
fn the_bar_mutes_what_isnt_chosen_and_marks_what_is() {
    let (mut view, installed) = crowded();
    // The chart types show for one chart alone.
    view.charts.truncate(1);
    let found = bar_paints(view, installed);
    let colors = |what: &str| colors(&found, what);
    let token = Paint::Token;
    for label in ["15m", "More", "Layout", "Search", "Ctrl", "K"] {
        assert_eq!(colors(label), [token(ColorToken::TextMuted)], "{label}");
    }
    assert_eq!(colors("BTCUSDT"), [token(ColorToken::Text)]);
    let on = colors("Indicators");
    assert_eq!(on, [token(ColorToken::Text)], "an action on the chart");
    assert_eq!(colors("Link A"), [token(ColorToken::PaletteText)], "chosen");
    // The chart type and the link menu.
    for part in [ColorToken::PaletteSelectedRow, ColorToken::SelectedRowMark] {
        let fills = colors("fill");
        let drawn = fills.iter().filter(|&&color| color == token(part));
        assert_eq!(drawn.count(), 2, "{part:?}");
    }
    let edges = colors("line");
    let edge = token(ColorToken::SelectedOptionEdge);
    assert_eq!(
        edges.iter().filter(|&&color| color == edge).count(),
        1,
        "the chosen timeframe's alone"
    );
}
