//! Tests of the second round of the window chrome: icons, dividers and the chart type in the
//! top bar, the palette's shortcut on Search, the light or dark switch, the price's change, the
//! status bar, menus opening below the bar, and hiding "Toggle tools" without tools.

use achart_sdk::Shell;
use achart_sdk::core::{ChartId, WindowId};
use achart_sdk::draw::input::{
    Button as PointerButton, Input, PointerAction, TouchEvent, TouchPhase,
};
use achart_sdk::draw::text::{Measure, Metrics as TextMetrics, Run};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, WeightToken};
use achart_sdk::draw::{Command, Paint, Point, Rect, Weight};
use achart_sdk::host::command::Availability;
use achart_sdk::host::source::ConnectionState;
use achart_sdk::panel::{Cursor, Event};
use achart_sdk::shell::{
    ChartSource, Installed, InstalledCommand, Item, KeyboardTarget, ToolPlugin, WindowChart,
    WindowView, ZoneLabel,
};
use achart_sdk::view::{ChangeDirection, ChangeSince, Readout as ViewReadout, ReadoutChange};
use achart_ui::{Button, ButtonIcon, ButtonKind, Icon, Ui, Widget};

use super::details::{custom_lengths, installed_command, rect};
use super::{
    FixedMeasure, RAIL, Recorded, Recorder, click, near, pointer_event, sample_chart, sample_view,
    send, single_chart_view, source_named,
};
use crate::chrome::{
    ADD_COMMAND, ChartType, CommandRef, Compact, DARK_MODE_COMMAND, Finish, Fit, KEY_SEARCH,
    Message, PALETTE_COMMAND, SETTINGS_COMMAND, TopBar, app_controls, bar_width, chart_controls,
    chart_types, keys, natural_width, search_field, top_bar_tree,
};
use crate::layout::{Geometry, Metrics, Strip, Wanted, text_width};
use crate::readout::{change_color, readout_item};
use crate::state::LayoutState;
use crate::status::{
    RightEnd, connection_color, connection_label, removed_mark, short_offset, status_commands,
    zone_label,
};
use crate::surface::{Env, finish_top_bar, view_strip};
use crate::trade::{MODE_COMMAND, Part};
use crate::{TOGGLE_TOOLS_COMMAND, Workstation, window_bounds};

/// [`custom_lengths`] with a 15 px icon, so the icon's side differs from every other length.
fn lengths() -> Lengths {
    let mut lengths = custom_lengths();
    lengths.set_length(LengthToken::IconSize, 15.0);
    lengths
}

fn metrics() -> Metrics {
    Metrics::of(&lengths(), &FixedMeasure, RAIL)
}

/// A roomy top bar over `installed`, with no other window and no tools.
fn bar<'a>(installed: &'a Installed, metrics: &'a Metrics) -> TopBar<'a> {
    TopBar {
        installed,
        other_windows: &[],
        other_charts: false,
        has_tools: false,
        trade: None,
        fit: Fit {
            width: 10_000.0,
            metrics,
            measure: &FixedMeasure,
        },
    }
}

/// Every button in `widget`'s tree, depth first.
pub(super) fn buttons<'w>(
    widget: &'w Widget<'static, Message>,
) -> Vec<&'w Button<'static, Message>> {
    match widget {
        Widget::Button(button) => vec![button],
        Widget::Stack(stack) => stack.children.iter().flat_map(buttons).collect(),
        Widget::Text(_)
        | Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Segmented(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::SwatchField(_)
        | Widget::SwatchTile(_)
        | Widget::Dot(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Menu(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill
        | Widget::Divider => Vec::new(),
    }
}

/// The button labelled `label` in `widget`'s tree. The search field's label ends in the spaces
/// that widen it.
fn button<'w>(widget: &'w Widget<'static, Message>, label: &str) -> &'w Button<'static, Message> {
    buttons(widget)
        .into_iter()
        .find(|button| button.label.trim_end() == label)
        .unwrap_or_else(|| panic!("no button {label}"))
}

/// Whether `widget`'s tree has a muted text `content`.
fn has_text(widget: &Widget<'static, Message>, content: &str) -> bool {
    match widget {
        Widget::Text(text) => text.content == content,
        Widget::Stack(stack) => stack.children.iter().any(|child| has_text(child, content)),
        Widget::Button(_)
        | Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Segmented(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::SwatchField(_)
        | Widget::SwatchTile(_)
        | Widget::Dot(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Menu(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill
        | Widget::Divider => false,
    }
}

/// How many upright dividers `widget`'s tree has.
fn dividers(widget: &Widget<'static, Message>) -> usize {
    match widget {
        Widget::Divider => 1,
        Widget::Stack(stack) => stack.children.iter().map(dividers).sum(),
        Widget::Text(_)
        | Widget::Button(_)
        | Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Segmented(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::SwatchField(_)
        | Widget::SwatchTile(_)
        | Widget::Dot(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Menu(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill => 0,
    }
}

/// The app's chart-type command for `kind`, titled `title`.
fn chart_type(kind: &str, title: &str, on: Option<bool>) -> InstalledCommand {
    InstalledCommand {
        title: title.into(),
        ..installed_command(None, &format!("chart.type.{kind}"), on)
    }
}

fn hidden(command: InstalledCommand) -> InstalledCommand {
    InstalledCommand {
        availability: Availability::Hidden,
        ..command
    }
}

fn with_commands(commands: Vec<InstalledCommand>) -> Installed {
    Installed {
        commands,
        ..Installed::default()
    }
}

#[test]
fn metrics_size_controls_icons_dividers_rings_and_the_status_bar_from_tokens() {
    let metrics = metrics();
    assert!(near(metrics.thin, 2.0));
    assert!(near(metrics.ring, 3.0));
    // `size.control` 26 beats a 13 px line and `space.small` 4 above and below, 21.
    assert!(near(metrics.control, 26.0));
    assert!(near(metrics.icon, 15.0));
    // An 11 px line, `space.small` 4 above and below, and the 2 px divider.
    assert!(near(metrics.status_h, 11.0 + 8.0 + 2.0));

    let mut small = lengths();
    small.set_length(LengthToken::ControlHeight, 10.0);
    small.set_length(LengthToken::IconSize, 0.0);
    small.set_length(LengthToken::ThinLineWidth, 0.5);
    small.set_length(LengthToken::FocusWidth, -1.0);
    let small = Metrics::of(&small, &FixedMeasure, RAIL);
    assert!(
        near(small.control, 21.0),
        "a control is never shorter than its text"
    );
    assert!(
        near(small.icon, 13.0),
        "an icon without a size is a line high"
    );
    assert!(
        near(small.thin, 0.5),
        "a divider is as thin as the theme says"
    );
    assert!(
        near(small.border, 1.0),
        "a strip's edge is at least a pixel"
    );
    assert!(near(small.ring, 0.0));
}

#[test]
fn the_status_bar_takes_the_windows_foot_when_there_is_room() {
    let metrics = metrics();
    let wanted = Wanted {
        rail: false,
        dock: None,
        positions: false,
        status: true,
    };
    let geo = Geometry::compute(rect(10.0, 20.0, 1000.0, 600.0), &metrics, wanted);
    let bar_h = metrics.top_bar_h;
    assert_eq!(
        geo.status,
        Some(rect(10.0, 20.0 + 600.0 - 21.0, 1000.0, 21.0))
    );
    assert!(near(geo.charts.y, 20.0 + bar_h));
    assert!(near(geo.charts.height, 600.0 - bar_h - 21.0));

    let without = Geometry::compute(
        rect(10.0, 20.0, 1000.0, 600.0),
        &metrics,
        Wanted {
            status: false,
            ..wanted
        },
    );
    assert_eq!(without.status, None);
    assert!(near(without.charts.height, 600.0 - bar_h));

    // Room for the status bar and as much chart again, and a little less.
    let just = Geometry::compute(rect(0.0, 0.0, 400.0, bar_h + 42.0), &metrics, wanted);
    assert!(just.status.is_some(), "twice the bar's height is enough");
    let short = Geometry::compute(rect(0.0, 0.0, 400.0, bar_h + 41.5), &metrics, wanted);
    assert_eq!(short.status, None, "less leaves the chart all of it");
}

#[test]
fn natural_width_counts_icons_text_and_dividers_exactly() {
    // 10 px text, so a FixedMeasure label is 5.5 px a character; `space.small` 3,
    // `space.medium` 5, a 7 px icon, a 30 px control and a 2 px divider.
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextMd, 10.0);
    lengths.set_length(LengthToken::SmallSpace, 3.0);
    lengths.set_length(LengthToken::MediumSpace, 5.0);
    lengths.set_length(LengthToken::IconSize, 7.0);
    lengths.set_length(LengthToken::ControlHeight, 30.0);
    lengths.set_length(LengthToken::ThinLineWidth, 2.0);
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let fit = Fit {
        width: 1_000.0,
        metrics: &metrics,
        measure: &FixedMeasure,
    };
    let key = achart_ui::Key::named("b");
    let before = Widget::Button(Button {
        key,
        label: "More".into(),
        icon: ButtonIcon::Before(Icon::PLUS),
        kind: ButtonKind::Quiet,
        on_press: Some(Message::Search),
    });
    // The 7 px icon, `space.small` 3, "More" 22 and 5 on each side.
    assert!(near(natural_width(&before, fit), 42.0));
    let only = Widget::icon_button(key, Icon::SETTING, "Settings", Message::Search);
    assert!(
        near(natural_width(&only, fit), 30.0),
        "a square one control high"
    );
    assert!(near(natural_width(&Widget::text("ab"), fit), 11.0));
    assert!(near(natural_width(&Widget::Divider, fit), 2.0));

    let plain = || Widget::button(key, "More", Message::Search);
    // Two 32 px controls, one 2 px divider between them, and four 5 px gaps between the
    // controls, the divider, Fill and the 50 px app group.
    assert!(near(bar_width(&[plain(), plain()], 50.0, fit), 136.0));
    assert!(near(bar_width(&[plain()], 50.0, fit), 32.0 + 10.0 + 50.0));
    assert!(near(bar_width(&[], 50.0, fit), 55.0));
}

#[test]
fn chart_types_are_the_apps_shown_chart_type_commands() {
    let installed = with_commands(vec![
        chart_type("chart.candles", "Candles", Some(true)),
        installed_command(None, PALETTE_COMMAND, None),
        chart_type("chart.line", "", Some(false)),
        hidden(chart_type("chart.area", "Area", None)),
        installed_command(Some("chart.bars"), "chart.type.chart.bars", None),
    ]);
    assert_eq!(
        chart_types(&installed),
        [
            ChartType {
                kind: "chart.candles".into(),
                label: "Candles".into(),
                on: true,
            },
            ChartType {
                kind: "chart.line".into(),
                label: "chart.type.chart.line".into(),
                on: false,
            },
        ],
        "the app's own, not hidden, titled or by id, on only when the host says so"
    );
}

/// The chart-type buttons in `widget`'s tree, in order.
fn chart_type_buttons<'w>(
    widget: &'w Widget<'static, Message>,
) -> Vec<&'w Button<'static, Message>> {
    match widget {
        Widget::Button(button) if matches!(button.on_press, Some(Message::SetChartType(_))) => {
            vec![button]
        }
        Widget::Stack(stack) => stack.children.iter().flat_map(chart_type_buttons).collect(),
        Widget::Text(_)
        | Widget::KeyHint(_)
        | Widget::Icon(_)
        | Widget::Button(_)
        | Widget::Checkbox(_)
        | Widget::TextField(_)
        | Widget::NumberField(_)
        | Widget::Segmented(_)
        | Widget::Dropdown(_)
        | Widget::Swatch(_)
        | Widget::SwatchField(_)
        | Widget::SwatchTile(_)
        | Widget::Dot(_)
        | Widget::List(_)
        | Widget::Table(_)
        | Widget::Menu(_)
        | Widget::Scroll(_)
        | Widget::Grid(_)
        | Widget::Fill
        | Widget::Divider => Vec::new(),
    }
}

/// The top bar over a chart with the chart types `types`.
fn typed_bar(types: Vec<InstalledCommand>) -> Widget<'static, Message> {
    let metrics = metrics();
    top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &bar(&with_commands(types), &metrics),
    )
}

#[test]
fn the_chart_type_control_marks_the_current_type_and_switches_it() {
    let top = typed_bar(vec![
        chart_type("chart.candles", "Candles", Some(false)),
        chart_type("chart.line", "Line", Some(true)),
        chart_type("chart.area", "Area", Some(false)),
    ]);
    let shown: Vec<_> = chart_type_buttons(&top)
        .into_iter()
        .map(|button| {
            (
                button.label.as_ref(),
                button.icon,
                button.kind,
                button.on_press.clone(),
            )
        })
        .collect();
    let set = |kind: &str| Some(Message::SetChartType(kind.into()));
    assert_eq!(
        shown,
        [
            (
                "Candles",
                ButtonIcon::Only(Icon::CANDLES),
                ButtonKind::Off,
                set("chart.candles"),
            ),
            (
                "Line",
                ButtonIcon::Only(Icon::LINE),
                ButtonKind::On,
                set("chart.line"),
            ),
            ("Area", ButtonIcon::None, ButtonKind::Off, set("chart.area"),),
        ],
        "each its icon, or its label without one, and only the current type on"
    );
    assert_eq!(
        dividers(&top),
        2,
        "the symbol | the timeframes | the chart type"
    );

    let unmarked = typed_bar(vec![
        chart_type("chart.candles", "Candles", None),
        chart_type("chart.line", "Line", None),
    ]);
    assert!(
        chart_type_buttons(&unmarked).is_empty(),
        "hidden while the host marks no type, as with its series plugin missing"
    );
    let one = typed_bar(vec![chart_type("chart.candles", "Candles", Some(true))]);
    assert!(
        chart_type_buttons(&one).is_empty(),
        "one chart type leaves nothing to switch to"
    );
}

#[test]
fn the_chart_type_shows_only_while_the_app_marks_the_active_charts() {
    let metrics = metrics();
    let installed = with_commands(vec![
        chart_type("chart.candles", "Candles", Some(true)),
        chart_type("chart.line", "Line", None),
    ]);
    let mut two = super::two_chart_view();
    let mut state = LayoutState::default();
    let shows = |view: &WindowView, state: &LayoutState| {
        let top = top_bar_tree(view, state, &bar(&installed, &metrics));
        !chart_type_buttons(&top).is_empty()
    };
    assert!(shows(&two, &state), "with All chosen, the first chart's");
    state.isolated.insert(WindowId(0), ChartId(2));
    state.follow_keyboard(&two);
    assert!(
        !shows(&two, &state),
        "the tab shows chart 2, but the app marks the type of chart 1, which has the keyboard"
    );
    two.keyboard = KeyboardTarget::Chart(ChartId(2));
    state.follow_keyboard(&two);
    assert!(shows(&two, &state));
}

#[test]
fn set_chart_type_asks_the_host_for_the_active_chart() {
    let lengths = lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let empty = sample_view(0, Vec::new(), Vec::new(), KeyboardTarget::Shell);
    shell.view(&empty, &lengths, &FixedMeasure).unwrap();
    shell.apply_message(WindowId(0), Message::SetChartType("chart.line".into()));
    assert!(
        shell.actions.calls.is_empty(),
        "no chart, nothing to switch"
    );
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    shell.apply_message(WindowId(0), Message::SetChartType("chart.line".into()));
    assert_eq!(
        shell.actions.calls,
        [Recorded::SetChartType(ChartId(1), "chart.line".into())]
    );
}

#[test]
fn search_shows_the_palettes_shortcut_and_icons_mark_the_app_controls() {
    let metrics = metrics();
    let installed = with_commands(vec![
        InstalledCommand {
            chord_labels: vec!["⌘K".into(), "Ctrl+K".into()],
            ..installed_command(None, PALETTE_COMMAND, None)
        },
        installed_command(None, ADD_COMMAND, None),
        installed_command(None, SETTINGS_COMMAND, None),
        installed_command(None, DARK_MODE_COMMAND, Some(true)),
    ]);
    let top = top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &bar(&installed, &metrics),
    );
    let search = button(&top, "Search");
    assert_eq!(search.icon, ButtonIcon::None, "the field draws its own");
    assert_eq!(search.kind, ButtonKind::Secondary, "Search is outlined");
    assert_eq!(search.on_press, Some(Message::Search));
    assert_eq!(
        button(&top, "Indicators").icon,
        ButtonIcon::Before(Icon::PLUS)
    );
    let light = button(&top, "Light mode");
    assert_eq!(
        light.icon,
        ButtonIcon::Only(Icon::SUN),
        "dark shows the sun"
    );
    assert_eq!(
        light.on_press,
        Some(Message::Run(CommandRef::app(DARK_MODE_COMMAND)))
    );
    assert_eq!(
        button(&top, "Settings").icon,
        ButtonIcon::Only(Icon::SETTING)
    );
    // The symbol | the timeframes | Indicators, and Layout | the mode and Settings.
    assert_eq!(dividers(&top), 3);
}

#[test]
fn the_search_field_shows_its_shortcuts_keys_in_caps() {
    let metrics = metrics();
    let field_in = |metrics: &Metrics, chords: &[&str]| {
        let installed = with_commands(vec![InstalledCommand {
            chord_labels: chords.iter().map(|&chord| chord.into()).collect(),
            ..installed_command(None, PALETTE_COMMAND, None)
        }]);
        search_field(&installed, bar(&installed, metrics).fit).content
    };
    let field = |chords: &[&str]| field_in(&metrics, chords);
    let caps = |content: &Widget<'static, Message>| {
        let Widget::Stack(row) = content else {
            panic!("a row: {content:?}");
        };
        row.children.iter().find_map(|child| {
            if let Widget::KeyHint(hint) = child {
                Some(hint.keys.iter().map(ToString::to_string).collect())
            } else {
                None
            }
        })
    };
    let shown = field(&["⌘K", "Ctrl+K"]);
    assert!(has_text(&shown, "Search"));
    assert_eq!(caps(&shown), Some(vec!["⌘".to_owned(), "K".to_owned()]));
    assert_eq!(caps(&field(&[])), None, "no shortcut, no caps");
    // 180 less 9 and 3 at the ends and twice the ring's 3 leaves 162. The 15 px icon, "Search" of
    // 42.9 and three gaps of 8 leave 80.1 for the caps. A cap has 4 on each side and 4 after it,
    // and a letter in it is 5.5 wide.
    assert!(caps(&field(&["WWWWWWWWWWWW"])).is_some(), "78 wide");
    let long = field(&["WWWWWWWWWWWWW"]);
    assert_eq!(caps(&long), None, "83.5 wide, which would be cut");
    assert!(has_text(&long, "Search"));
    // A cap of one letter is as wide as a line of 13 is high, and 4 after it: 17 each.
    assert!(caps(&field(&["⌃⌥⌘K"])).is_some(), "68 wide");
    assert_eq!(caps(&field(&["⌃⌥⇧⌘K"])), None, "85 wide");
    // With 6 there, 10 at the right end leaves 81.1.
    let wide = Metrics {
        space_sm: 6.0,
        ..metrics
    };
    assert!(
        caps(&field_in(&wide, &["WWWWWWWWWWW"])).is_some(),
        "78.5 wide"
    );
    assert_eq!(caps(&field_in(&wide, &["WWWWWWWWWWWW"])), None, "84 wide");

    assert_eq!(keys("Ctrl+K"), ["Ctrl", "K"]);
    assert_eq!(keys("⇧⌘P"), ["⇧", "⌘", "P"]);
    assert_eq!(keys("⌘Space"), ["⌘", "Space"]);
    assert_eq!(keys("F1"), ["F1"]);
    assert_eq!(keys("⌘+"), ["⌘", "+"]);
    assert_eq!(keys("Ctrl++"), ["Ctrl", "+"]);
    assert_eq!(keys("Ctrl+Shift++"), ["Ctrl", "Shift", "+"]);
    assert_eq!(keys("+"), ["+"]);
}

/// A font whose strong text is twice as wide as the other, and whose no-break spaces are `space`
/// wide and hair spaces a quarter of that.
struct Uneven {
    letter: f32,
    space: f32,
}

impl Measure for Uneven {
    fn measure(&self, run: &Run<'_>) -> TextMetrics {
        let mut metrics = FixedMeasure.measure(run);
        let width = match run.content {
            "\u{a0}" => self.space,
            "\u{200a}" => self.space / 4.0,
            _ => self.letter,
        };
        let strong = run.weight == Weight::Token(WeightToken::Strong);
        #[expect(clippy::cast_precision_loss, reason = "a label has few letters")]
        let letters = run.content.chars().count() as f32;
        metrics.advance = letters * width * if strong { 2.0 } else { 1.0 };
        metrics
    }
}

#[test]
fn a_strong_button_is_as_wide_as_its_strong_label() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextMd, 10.0);
    lengths.set_length(LengthToken::MediumSpace, 5.0);
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let fit = Fit {
        width: 1_000.0,
        metrics: &metrics,
        measure: &Uneven {
            letter: 5.5,
            space: 5.5,
        },
    };
    let button = |kind| {
        Widget::Button(Button {
            key: achart_ui::Key::named("b"),
            label: "More".into(),
            icon: ButtonIcon::None,
            kind,
            on_press: Some(Message::Search),
        })
    };
    // Four characters of 5.5, twice as wide when strong, and 5 on each side.
    let strong = natural_width(&button(ButtonKind::StrongQuiet), fit);
    assert!(near(strong, 54.0), "{strong}");
    assert!(near(natural_width(&button(ButtonKind::Quiet), fit), 32.0));
}

#[test]
fn the_search_fields_label_is_filled_up_to_a_hair_space() {
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::TextMd, 13.0);
    lengths.set_length(LengthToken::MediumSpace, 6.0);
    let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
    let installed = Installed::default();
    let spaces = |space| {
        let measure = Uneven { letter: 7.5, space };
        let mut bar = bar(&installed, &metrics);
        bar.fit.measure = &measure;
        let app = app_controls(
            &single_chart_view(None),
            &LayoutState::default(),
            &bar,
            Compact::Full,
        );
        let label = &button(&app, "Search").label;
        ['\u{a0}', '\u{200a}'].map(|space| label.chars().filter(|&other| other == space).count())
    };
    // 180 less 12 for the padding and 45 for "Search" leaves 123.
    assert_eq!(spaces(10.0), [12, 1], "120, then 2.5");
    assert_eq!(spaces(9.0), [13, 2], "117, then twice 2.25");
    assert_eq!(spaces(30.0), [4, 0], "120, and 7.5 is too wide");
    assert_eq!(
        spaces(0.0),
        [200, 20],
        "spaces without a width don't go on for ever"
    );
}

#[test]
fn the_search_fields_content_lies_inside_its_button() {
    let mut lengths = Lengths::base();
    for (token, length) in [
        (LengthToken::TextMd, 10.0),
        (LengthToken::SmallSpace, 3.0),
        (LengthToken::MediumSpace, 5.0),
        (LengthToken::FocusWidth, 3.0),
        (LengthToken::IconSize, 8.0),
        (LengthToken::ThinLineWidth, 2.0),
    ] {
        lengths.set_length(token, length);
    }
    // Ten characters of 5.5 and 5 on each side: 65 wide.
    let tree = Widget::button(
        KEY_SEARCH,
        "Search\u{a0}\u{a0}\u{a0}\u{a0}",
        Message::Search,
    );
    let content = |control: f32| {
        let mut lengths = lengths.clone();
        lengths.set_length(LengthToken::ControlHeight, control);
        let metrics = Metrics::of(&lengths, &FixedMeasure, RAIL);
        let strip = Strip {
            rect: rect(0.0, 0.0, 400.0, 50.0),
            origin: Point::new(0.0, 0.0),
            width: 400.0,
            height: 50.0,
        };
        let env = Env {
            lengths: &lengths,
            measure: &FixedMeasure,
        };
        let installed = Installed::default();
        let finish = Finish::of(&installed, None, bar(&installed, &metrics).fit, &lengths);
        let mut ui = Ui::new();
        let mut top = view_strip(&mut ui, &tree, strip, false, env);
        finish_top_bar(&mut top, &mut ui, &tree, &finish, env);
        let field = ui.rect_of(&tree, KEY_SEARCH, &lengths, &FixedMeasure);
        let clip = top.commands.into_iter().find_map(|command| {
            if let Command::Clip { offset, rect, .. } = command {
                Some((offset, rect))
            } else {
                None
            }
        });
        (field.unwrap(), clip)
    };
    let (field, clip) = content(30.0);
    assert_eq!((field.x, field.width, field.height), (3.0, 65.0, 30.0));
    let (offset, clip) = clip.expect("a field's content");
    // `space.medium` 5 and the outline's 2, less the 3 that a focus ring reaches: 4. The icon has
    // half of `space.small` 3 more before it, and the last cap's own 3 is left out after it.
    assert!(near(offset.x, 3.0 + 5.5), "{offset:?}");
    assert!(near(clip.width, 65.0 - 5.5 - 1.0), "{clip:?}");
    assert!(clip.height > 0.0 && clip.height < 26.0, "{clip:?}");
    let above = offset.y - field.y;
    let below = field.y + field.height - (offset.y + clip.height);
    assert!(near(above, below), "{above} above and {below} below");

    // Search in a narrow window is no wider than twice its height.
    assert_eq!(content(32.5).1, None);
}

#[test]
fn search_is_a_field_until_the_window_is_too_narrow_for_it() {
    let metrics = metrics();
    let installed = Installed::default();
    let at = |compact| {
        let bar = bar(&installed, &metrics);
        let app = app_controls(
            &single_chart_view(None),
            &LayoutState::default(),
            &bar,
            compact,
        );
        (button(&app, "Search").icon, natural_width(&app, bar.fit))
    };
    let (_, field) = at(Compact::Full);
    assert_eq!(at(Compact::NoSource), (ButtonIcon::None, field));
    let (icon, narrow) = at(Compact::SearchIcon);
    assert_eq!(icon, ButtonIcon::Only(Icon::SEARCH));
    // 180 px at a 13 px `size.text-md`, less at most a space, against one square control.
    let short = 180.0 - metrics.control - (field - narrow);
    assert!((0.0..13.0 * 0.55).contains(&short), "{short}");
}

#[test]
fn the_mode_switch_shows_the_moon_while_light_and_hidden_commands_show_nothing() {
    let metrics = metrics();

    for on in [Some(false), None] {
        let light = with_commands(vec![installed_command(None, DARK_MODE_COMMAND, on)]);
        let top = top_bar_tree(
            &single_chart_view(None),
            &LayoutState::default(),
            &bar(&light, &metrics),
        );
        assert_eq!(
            button(&top, "Dark mode").icon,
            ButtonIcon::Only(Icon::MOON),
            "light, or unknown, shows the moon"
        );
    }

    let hidden_all = with_commands(vec![
        hidden(installed_command(None, PALETTE_COMMAND, None)),
        hidden(installed_command(None, SETTINGS_COMMAND, None)),
        hidden(installed_command(None, DARK_MODE_COMMAND, Some(true))),
    ]);
    let top = top_bar_tree(
        &single_chart_view(None),
        &LayoutState::default(),
        &bar(&hidden_all, &metrics),
    );
    let labels: Vec<_> = buttons(&top).iter().map(|b| b.label.trim_end()).collect();
    assert_eq!(
        labels,
        ["BTCUSDT", "Search"],
        "hidden commands show nothing"
    );
    assert_eq!(dividers(&top), 1, "no icons, no divider before them");
}

#[test]
fn the_source_goes_at_the_first_step() {
    let metrics = metrics();
    let installed = Installed::default();
    let mut view = single_chart_view(None);
    view.charts[0].source = Some(source_named("Kraken"));
    let has_source = |compact| {
        chart_controls(
            &view,
            &LayoutState::default(),
            &bar(&installed, &metrics),
            compact,
        )
        .iter()
        .any(|widget| has_text(widget, "Kraken"))
    };
    assert!(has_source(Compact::Full));
    assert!(
        !has_source(Compact::NoSource),
        "gone exactly at the step named for it"
    );
}

#[test]
fn the_symbol_names_its_source_muted_while_there_is_room() {
    let metrics = metrics();
    let installed = Installed::default();
    let mut view = single_chart_view(None);
    view.charts[0].source = Some(ChartSource {
        connection: Some(ConnectionState::Connected),
        ..source_named("Kraken")
    });
    let top = top_bar_tree(&view, &LayoutState::default(), &bar(&installed, &metrics));
    assert!(has_text(&top, "Kraken"));
    view.charts[0].source = Some(source_named(""));
    let top = top_bar_tree(&view, &LayoutState::default(), &bar(&installed, &metrics));
    assert_eq!(dividers(&top), 1, "an unnamed source shows nothing");
    assert!(!has_text(&top, ""));
}

/// Every text the drawing `item` writes: its content, origin and colour.
fn texts(commands: &[Command]) -> Vec<(String, Point, Paint)> {
    commands
        .iter()
        .flat_map(|command| match command {
            Command::Text {
                content,
                origin,
                color,
                ..
            } => vec![(content.clone(), *origin, *color)],
            Command::Clip { commands, .. } => texts(commands),
            Command::FillRects { .. }
            | Command::Shadow { .. }
            | Command::FillTriangles { .. }
            | Command::Segments { .. }
            | Command::Polyline { .. }
            | Command::StrokeRects { .. } => Vec::new(),
        })
        .collect()
}

fn item_texts(item: &Item) -> Vec<(String, Point, Paint)> {
    match item {
        Item::Drawing { commands, .. } => texts(commands),
        Item::Charts { .. } | Item::Panel { .. } => Vec::new(),
    }
}

fn changed(chart: &mut WindowChart, percent: Option<&str>, direction: ChangeDirection) {
    chart.readout = Some(ViewReadout {
        value: "100.0".into(),
        change: Some(ReadoutChange {
            amount: "+1.5".into(),
            percent: percent.map(Into::into),
            direction,
            since: ChangeSince::Day,
        }),
    });
}

/// The texts the readout over `chart` writes, on [`metrics`].
fn readout_texts(chart: &WindowChart) -> Vec<(String, Point, Paint)> {
    let readout = readout_item(
        chart,
        rect(0.0, 0.0, 800.0, 600.0),
        &metrics(),
        &FixedMeasure,
    )
    .expect("readout");
    item_texts(&readout.item)
}

/// A Kraken chart of `timeframe`.
fn kraken_chart(timeframe: &str) -> WindowChart {
    WindowChart {
        source: Some(source_named("Kraken")),
        ..sample_chart(1, "BTCUSDT", timeframe, None)
    }
}

#[test]
fn the_last_prices_line_keeps_right_of_the_widest_readout_so_far() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    let mut room = |charts: Vec<WindowChart>| {
        let view = sample_view(0, charts, Vec::new(), KeyboardTarget::Shell);
        let viewed = shell.view(&view, &Lengths::base(), &FixedMeasure).unwrap();
        let mut widths = viewed.items.iter().filter_map(|item| match item {
            Item::Charts { header_width, .. } => Some(*header_width),
            Item::Drawing { .. } | Item::Panel { .. } => None,
        });
        widths.next().expect("the charts")
    };
    let at = |timeframe: &str, price: &str| {
        let mut chart = kraken_chart(timeframe);
        chart.readout = sample_chart(1, "", "", Some(price)).readout;
        chart
    };
    let first = room(vec![at("1h", "94,200.00")]).unwrap();
    let step = Metrics::of(&Lengths::base(), &FixedMeasure, RAIL).space_lg;
    assert!(first >= 9.0 && near(first % step, 0.0), "{first}");
    assert_eq!(
        room(vec![at("1h", "9.00")]),
        Some(first),
        "it doesn't move back"
    );
    let long = "94,200,000,000,000.00";
    let wider = room(vec![at("1h", long)]).unwrap();
    assert!(wider > first);
    assert_eq!(room(vec![at("1h", "9.00")]), Some(wider));
    // Other bars start anew, and so does another chart.
    let anew = room(vec![at("4h", "9.00")]).unwrap();
    assert!(anew < wider);
    room(vec![at("4h", long)]);
    let other = WindowChart {
        id: ChartId(2),
        ..at("4h", "9.00")
    };
    assert_eq!(room(vec![other.clone()]), Some(anew));
    // With two charts there is no readout.
    assert_eq!(room(vec![at("1h", "9.00"), other]), None);
}

#[test]
fn the_readout_writes_the_change_after_the_price_coloured_by_its_direction() {
    let mut chart = kraken_chart("1h");
    changed(&mut chart, Some("+1.52%"), ChangeDirection::Up);
    let found = readout_texts(&chart);
    assert_eq!(found[1].0, "Kraken · 1h", "the source and timeframe");
    let (price, change) = (&found[2], &found[3]);
    assert_eq!(change.0, "+1.5 +1.52%");
    // The price starts 16 in and is 5 characters of 32 px at 0.55 wide; `space.medium` 8 after.
    assert!(near(change.1.x, 16.0 + 5.0 * 32.0 * 0.55 + 8.0));
    assert!(near(change.1.y, price.1.y), "on the price's baseline");
    assert_eq!(change.2, Paint::Token(ColorToken::UpText));
    let since = &found[4];
    assert_eq!(since.0, "1 day", "what the change is measured from");
    // The change is 11 characters of `size.text-md`.
    let change_w = 11.0 * metrics().text_md * 0.55;
    assert!(near(since.1.x, change.1.x + change_w + 8.0));
    assert!(near(since.1.y, price.1.y));
    assert_eq!(since.2, Paint::Token(ColorToken::TextMuted));

    if let Some(readout) = &mut chart.readout
        && let Some(change) = &mut readout.change
    {
        change.amount = "-1.5".into();
        change.percent = Some("-1.52%".into());
    }
    let found = readout_texts(&chart);
    assert_eq!(
        found[3].0, "\u{2212}1.5 \u{2212}1.52%",
        "a minus is as wide as the plus"
    );

    changed(&mut chart, None, ChangeDirection::Down);
    chart.source = None;
    let found = readout_texts(&chart);
    assert_eq!(found[1].0, "1h");
    assert_eq!(found[3].0, "+1.5", "no percent from a zero before");
    assert_eq!(found[3].2, Paint::Token(ColorToken::DownText));

    assert_eq!(change_color(ChangeDirection::Up), ColorToken::UpText);
    assert_eq!(change_color(ChangeDirection::Down), ColorToken::DownText);
    assert_eq!(change_color(ChangeDirection::Flat), ColorToken::TextMuted);
}

#[test]
fn the_readout_names_whichever_of_source_and_timeframe_there_is() {
    let mut chart = kraken_chart("");
    changed(&mut chart, None, ChangeDirection::Flat);
    let found = readout_texts(&chart);
    assert_eq!(found[1].0, "Kraken");
    assert_eq!(
        found[3].2,
        Paint::Token(ColorToken::TextMuted),
        "no move is muted"
    );
    chart.source = None;
    let found = readout_texts(&chart);
    assert_eq!(
        found.len(),
        4,
        "the symbol, the price, the change and its period: {found:?}"
    );
}

#[test]
fn the_readout_says_what_its_change_is_measured_from() {
    for (since, text) in [
        (ChangeSince::Bar, "1 bar"),
        (ChangeSince::SessionClose, "Prev. close"),
        (ChangeSince::Day, "1 day"),
    ] {
        let mut chart = kraken_chart("1h");
        changed(&mut chart, None, ChangeDirection::Up);
        let change = chart.readout.as_mut().unwrap().change.as_mut();
        change.unwrap().since = since;
        assert_eq!(readout_texts(&chart)[4].0, text);
    }
}

#[test]
fn connection_states_read_as_short_words_and_warn_when_not_trying() {
    let read: Vec<_> = [
        ConnectionState::Connected,
        ConnectionState::Connecting,
        ConnectionState::Reconnecting,
        ConnectionState::Offline,
        ConnectionState::Error,
    ]
    .into_iter()
    .map(|state| (connection_label(state), connection_color(state)))
    .collect();
    assert_eq!(
        read,
        [
            ("Connected", ColorToken::TextMuted),
            ("Connecting", ColorToken::TextMuted),
            ("Reconnecting", ColorToken::TextMuted),
            ("Offline", ColorToken::Warning),
            ("Failed", ColorToken::Warning),
        ]
    );
}

#[test]
fn the_zone_reads_as_its_city_and_a_short_offset() {
    let zone = |name: &str, offset: &str| ZoneLabel {
        name: name.into(),
        offset: offset.into(),
    };
    assert_eq!(zone_label(&ZoneLabel::utc()), "UTC");
    assert_eq!(
        zone_label(&zone("America/New_York", "UTC-05:00")),
        "New York UTC−5"
    );
    assert_eq!(
        zone_label(&zone("Europe/Berlin", "UTC+02:00")),
        "Berlin UTC+2"
    );
    assert_eq!(
        zone_label(&zone("Asia/Kolkata", "UTC+05:30")),
        "Kolkata UTC+5:30"
    );
    assert_eq!(
        zone_label(&zone("America/Argentina/Buenos_Aires", "UTC−03:00")),
        "Buenos Aires UTC−3"
    );
    assert_eq!(zone_label(&zone("", "UTC+10:00")), "UTC+10");
    assert_eq!(zone_label(&zone("Etc/Fixed", "")), "Fixed");
    assert_eq!(
        zone_label(&zone("Atlantic/Reykjavik", "UTC+00:00")),
        "Reykjavik UTC+0"
    );
    assert_eq!(
        zone_label(&zone("Pacific/Chatham", "UTC+12:45:30")),
        "Chatham UTC+12:45:30",
        "minutes and seconds stay when they aren't zero"
    );
    assert_eq!(
        short_offset("GMT+1"),
        "GMT+1",
        "only the engine's form is shortened"
    );
    assert_eq!(short_offset("UTC"), "UTC");
    assert_eq!(short_offset("UTC*02:00"), "UTC*02:00");
}

#[test]
fn the_status_bar_writes_the_source_its_state_and_the_zone() {
    let metrics = metrics();
    let bar = rect(0.0, 500.0, 400.0, 21.0);
    let mut chart = sample_chart(1, "BTCUSDT", "1h", None);
    chart.source = Some(ChartSource {
        connection: Some(ConnectionState::Error),
        ..source_named("Kraken")
    });
    let commands = status_commands(
        bar,
        Some(&chart),
        RightEnd {
            mark: None,
            zone: &ZoneLabel::utc(),
        },
        &metrics,
        &FixedMeasure,
    );
    assert_eq!(
        commands[0],
        Command::FillRects {
            color: ColorToken::Surface1.into(),
            rects: vec![bar],
        }
    );
    let Command::Segments { segments, .. } = &commands[1] else {
        panic!("a divider along the top: {:?}", commands[1]);
    };
    // Half the 2 px divider down, so it lies inside the bar.
    assert_eq!(
        segments[..],
        [[Point::new(0.0, 501.0), Point::new(400.0, 501.0)]]
    );
    let found = texts(&commands);
    // Under the divider, a 10 px line in the middle of the other 19.
    let baseline = 500.0 + 2.0 + 4.5 + 10.0 * 0.8;
    let small = |chars: f32| chars * 10.0 * 0.55;
    assert_eq!(found[0].0, "Kraken");
    assert!(near(found[0].1.x, 12.0) && near(found[0].1.y, baseline));
    assert_eq!(found[0].2, Paint::Token(ColorToken::TextMuted));
    assert_eq!(found[1].0, "Failed");
    assert!(near(found[1].1.x, 12.0 + small(6.0) + 12.0));
    assert_eq!(found[1].2, Paint::Token(ColorToken::Warning));
    assert_eq!(found[2].0, "UTC");
    assert!(near(found[2].1.x, 400.0 - 12.0 - small(3.0)));
    assert!(near(found[2].1.y, baseline));
}

#[test]
fn the_status_bar_leaves_out_what_it_doesnt_know() {
    let metrics = metrics();
    let bar = rect(0.0, 500.0, 400.0, 21.0);
    let mut chart = sample_chart(1, "BTCUSDT", "1h", None);
    chart.source = Some(source_named("Sample"));
    let found = texts(&status_commands(
        bar,
        Some(&chart),
        RightEnd {
            mark: None,
            zone: &ZoneLabel::utc(),
        },
        &metrics,
        &FixedMeasure,
    ));
    let words: Vec<_> = found.iter().map(|text| text.0.as_str()).collect();
    assert_eq!(words, ["Sample", "UTC"], "no report, no state");
    let found = texts(&status_commands(
        bar,
        None,
        RightEnd {
            mark: None,
            zone: &ZoneLabel::utc(),
        },
        &metrics,
        &FixedMeasure,
    ));
    assert_eq!(found.len(), 1, "the zone alone");
}

#[test]
fn a_window_with_a_chart_shows_the_status_bar_and_an_empty_one_doesnt() {
    let lengths = lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    let viewed = shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let status = shell.windows[&WindowId(0)]
        .geometry
        .status
        .expect("a chart has a status bar");
    let Some(Item::Drawing {
        regions, commands, ..
    }) = viewed.items.first()
    else {
        panic!("the chrome drawing first");
    };
    assert!(regions.contains(&status), "the status bar takes its clicks");
    assert!(texts(commands).iter().any(|text| text.0 == "UTC"));

    let empty = sample_view(1, Vec::new(), Vec::new(), KeyboardTarget::Shell);
    shell.view(&empty, &lengths, &FixedMeasure).unwrap();
    assert_eq!(shell.windows[&WindowId(1)].geometry.status, None);
}

#[test]
fn menus_open_below_the_bar_anywhere_in_the_window() {
    let strip = Strip {
        rect: rect(0.0, 0.0, 1200.0, 44.0),
        origin: Point::new(15.0, 25.0),
        width: 1170.0,
        height: 32.0,
    };
    assert_eq!(
        window_bounds(&single_chart_view(None), strip),
        Rect {
            x: -15.0,
            y: -25.0,
            width: 1200.0,
            height: 800.0,
        }
    );

    let lengths = lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let top_bar = shell.windows[&WindowId(0)].geometry.top_bar;
    let layout_x = {
        // Layout sits after Search in the app group at the bar's right.
        let chrome = &shell.windows[&WindowId(0)];
        let right = top_bar.origin.x + top_bar.width - chrome.metrics.ring;
        let layout_w = text_width("Layout", 13.0, &FixedMeasure) + 16.0 + 4.0 + 8.0;
        right - layout_w / 2.0
    };
    click(
        &mut shell,
        Point::new(layout_x, top_bar.origin.y + 3.0 + 8.0),
        &lengths,
    );
    let popover = shell.windows[&WindowId(0)]
        .top_popover
        .expect("Layout opens its menu");
    // Below the 26 px button, which sits the ring's 3 into the strip.
    assert!(
        popover.y >= top_bar.origin.y + 3.0 + 26.0,
        "the menu opens below its button: {popover:?}"
    );
    assert!(popover.x + popover.width <= 1200.0, "and inside the window");
}

#[test]
fn toggle_tools_hides_without_a_tool_plugin_and_shows_with_one() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(Installed::default()).unwrap();
    shell.installed(Installed::default()).unwrap();
    assert_eq!(
        shell.actions.availability,
        [
            TOGGLE_TOOLS_COMMAND,
            MODE_COMMAND,
            Part::Ticket.command(),
            Part::Positions.command(),
        ]
        .map(|command| (command.to_owned(), Availability::Hidden)),
        "reported once, not again while it holds"
    );
    let tools = Installed {
        tools: vec![ToolPlugin {
            plugin: "tool.line".into(),
            name: "Line".into(),
            icon: None,
        }],
        ..Installed::default()
    };
    shell.installed(tools).unwrap();
    assert_eq!(
        shell.actions.availability.last(),
        Some(&(TOGGLE_TOOLS_COMMAND.to_owned(), Availability::Enabled))
    );

    let mut refused: Workstation<Recorder> = Workstation::default();
    refused.actions.refuse_availability = true;
    refused.installed(Installed::default()).unwrap();
    refused.installed(Installed::default()).unwrap();
    assert_eq!(
        refused.actions.availability.len(),
        8,
        "a refused report is tried again with the next Installed"
    );
}

/// Installed with the app's mark, titled "Candles removed".
fn with_mark() -> Installed {
    with_commands(vec![InstalledCommand {
        title: "Candles removed".into(),
        ..installed_command(None, "plugins.removed", None)
    }])
}

#[test]
fn the_removed_mark_sits_before_the_zone_in_danger() {
    let metrics = metrics();
    let bar = rect(10.0, 500.0, 400.0, 21.0);
    let zone = ZoneLabel::utc();
    assert_eq!(
        removed_mark(bar, &Installed::default(), &zone, &metrics, &FixedMeasure),
        None,
        "nothing required is removed"
    );
    let mark = removed_mark(bar, &with_mark(), &zone, &metrics, &FixedMeasure).unwrap();
    let small = |chars: f32| chars * 10.0 * 0.55;
    // The triangle as high as a line, `space.small` and the words.
    let width = 10.0 + 4.0 + small(15.0);
    let x = 410.0 - 12.0 - small(3.0) - 12.0 - width;
    assert!(near(mark.rect.x, x) && near(mark.rect.width, width));
    assert!(near(mark.rect.y, 500.0) && near(mark.rect.height, 21.0));

    let commands = status_commands(
        bar,
        None,
        RightEnd {
            mark: Some(&mark),
            zone: &zone,
        },
        &metrics,
        &FixedMeasure,
    );
    let found = texts(&commands);
    assert_eq!(found[0].0, "Candles removed");
    assert!(near(found[0].1.x, x + 10.0 + 4.0));
    assert!(near(found[0].1.y, 500.0 + 2.0 + 4.5 + 10.0 * 0.8));
    assert_eq!(found[0].2, Paint::Token(ColorToken::Danger));
    assert_eq!(found[1].0, "UTC");
    let Some(Command::Clip { commands, .. }) = commands.last() else {
        panic!("the texts in a clip");
    };
    // Drawn on a 16 by 16 grid in a square as high as the line, in the middle under the divider.
    let at = |(gx, gy): (f32, f32)| Point::new(x + gx / 16.0 * 10.0, 506.5 + gy / 16.0 * 10.0);
    let triangle = [(8.0, 2.5), (14.0, 13.5), (2.0, 13.5), (8.0, 2.5)];
    let bar = [(8.0, 6.5), (8.0, 10.5)];
    for (command, expected) in commands.iter().zip([&triangle[..], &bar[..]]) {
        let Command::Polyline { points, stroke } = command else {
            panic!("two lines first: {command:?}");
        };
        assert_eq!(stroke.color, Paint::Token(ColorToken::Danger));
        assert_eq!(points.len(), expected.len());
        for (point, &grid) in points.iter().zip(expected) {
            let wanted = at(grid);
            assert!(
                near(point.x, wanted.x) && near(point.y, wanted.y),
                "{point:?}"
            );
        }
    }
}

#[test]
fn pressing_the_removed_mark_runs_the_apps_command() {
    let lengths = lengths();
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(with_mark()).unwrap();
    let view = single_chart_view(None);
    shell.view(&view, &lengths, &FixedMeasure).unwrap();
    let rect = shell.windows[&WindowId(0)].mark.clone().unwrap().rect;
    let inside = Point::new(rect.x + 1.0, rect.y + 1.0);
    let moved = send(
        &mut shell,
        pointer_event(PointerAction::Moved, inside),
        &lengths,
    );
    assert_eq!(moved.cursor, Cursor::Hand);
    assert!(!moved.used, "a move does nothing");
    let released = PointerAction::Released(PointerButton::Primary);
    send(&mut shell, pointer_event(released, inside), &lengths);
    let beside = Point::new(rect.x - 1.0, rect.y + 1.0);
    let pressed = PointerAction::Pressed(PointerButton::Primary);
    send(&mut shell, pointer_event(pressed, beside), &lengths);
    assert!(shell.actions.calls.is_empty(), "{:?}", shell.actions.calls);

    let handled = send(&mut shell, pointer_event(pressed, inside), &lengths);
    assert!(handled.used);
    let run = Recorded::RunCommand {
        window: WindowId(0),
        plugin: None,
        id: "plugins.removed".into(),
        node: None,
    };
    assert_eq!(shell.actions.calls.len(), 1);
    for (phase, runs) in [(TouchPhase::Started, 2), (TouchPhase::Ended, 2)] {
        let touch = Event::Input(Input::Touch(TouchEvent {
            finger: 1,
            phase,
            point: inside,
        }));
        send(&mut shell, touch, &lengths);
        assert_eq!(shell.actions.calls.len(), runs, "only as it lands");
    }
    assert_eq!(shell.actions.calls, [run.clone(), run]);

    shell.installed(Installed::default()).unwrap();
    shell.view(&view, &lengths, &FixedMeasure).unwrap();
    assert_eq!(
        shell.windows[&WindowId(0)].mark,
        None,
        "gone once it's back"
    );
}

#[test]
fn the_readout_shows_no_price_once_what_draws_it_is_removed() {
    let lengths = lengths();
    let readout = |installed: Installed| {
        let mut shell: Workstation<Recorder> = Workstation::default();
        shell.installed(installed).unwrap();
        let view = single_chart_view(Some("1,499"));
        let viewed = shell.view(&view, &lengths, &FixedMeasure).unwrap();
        let texts: Vec<_> = viewed.items.iter().flat_map(item_texts).collect();
        let shows = |text: &str| texts.iter().any(|(content, ..)| content == text);
        assert!(shows(&view.charts[0].symbol), "the symbol stays");
        shows("1,499")
    };
    let lost = installed_command(None, "plugins.prices-removed", None);
    assert!(readout(Installed::default()), "nothing is removed");
    assert!(readout(with_mark()), "a chart still has its prices");
    assert!(!readout(with_commands(vec![lost])), "it may be the volume");
}
