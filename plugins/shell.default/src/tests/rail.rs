//! Tests of the drawing-tools rail: its buttons, which one is on, and their tooltips.

use achart_sdk::Shell as _;
use achart_sdk::core::WindowId;
use achart_sdk::draw::input::{Input, PointerAction};
use achart_sdk::draw::theme::{ColorToken, LengthToken, Lengths, Mode, Theme, ThemeFile};
use achart_sdk::draw::{Command, Length, Paint, Point, Rect};
use achart_sdk::host::command::Availability;
use achart_sdk::shell::{Installed, InstalledCommand, Item, ToolPlugin, WindowView};
use achart_ui::{Axis, Button, ButtonIcon, ButtonKind, Icon, Widget};

use super::details::{installed_command, text_origins};
use super::top_bar::paints;
use super::{
    FixedMeasure, Recorded, Recorder, click, near, pointer_event, rail_button, sample_chart, send,
    single_chart_view,
};
use crate::Workstation;
use crate::chrome::{CommandRef, Message, OVERLAY_STEP, caps_width};
use crate::layout::{Metrics, contains, text_width};
use crate::rail::{Tool, rail_tree, tip_item, tools, written_labels};
use crate::surface::Env;

/// An app command, a panel's command and two tool plugins: Trend line with a command, and an
/// unnamed one, the active tool, whose only command is disabled.
pub(super) fn with_tools() -> Installed {
    Installed {
        panels: Vec::new(),
        commands: vec![
            installed_command(None, "tool.fake", None),
            InstalledCommand {
                chord_labels: vec!["Ctrl+Shift+V".into()],
                ..installed_command(None, "tool.pointer", None)
            },
            installed_command(Some("panel.watchlist"), "line", None),
            installed_command(Some("tool.fib"), "fib", None),
            InstalledCommand {
                availability: Availability::Hidden,
                ..installed_command(None, "tool.use.tool.fib", None)
            },
            installed_command(Some("tool.trendline"), "draw", None),
            InstalledCommand {
                title: "Trend line".into(),
                chord_labels: vec!["Ctrl+Shift+L".into()],
                ..installed_command(None, "tool.use.tool.trendline", None)
            },
        ],
        tools: vec![
            ToolPlugin {
                plugin: "tool.trendline".into(),
                name: "Trend line".into(),
                icon: Some("trend-line".into()),
            },
            ToolPlugin {
                plugin: "tool.fib".into(),
                name: String::new(),
                icon: None,
            },
        ],
        active_tool: Some("tool.fib".into()),
    }
}

fn metrics() -> Metrics {
    Metrics::of(&Lengths::base(), &FixedMeasure, &[])
}

fn buttons(tools: &[Tool]) -> Vec<Button<'static, Message>> {
    let Widget::Stack(rail) = rail_tree(tools, &metrics(), &FixedMeasure) else {
        panic!("expected rail column");
    };
    assert_eq!(rail.axis, Axis::Column);
    rail.children
        .into_iter()
        .map(|child| {
            let Widget::Button(button) = child else {
                panic!("the rail holds buttons only");
            };
            button
        })
        .collect()
}

/// A shell with the fixture's tools, viewed once.
fn viewed_shell() -> Workstation<Recorder> {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(with_tools()).unwrap();
    view(&mut shell);
    shell
}

fn view(shell: &mut Workstation<Recorder>) -> Vec<Item> {
    shell
        .view(&single_chart_view(None), &Lengths::base(), &FixedMeasure)
        .unwrap()
        .items
}

fn point_at(shell: &mut Workstation<Recorder>, action: PointerAction, point: Point) -> bool {
    send(shell, pointer_event(action, point), &Lengths::base()).redraw
}

/// The words of the open tooltip and then its keys, with where the first starts.
fn tip(shell: &mut Workstation<Recorder>) -> Option<(Vec<String>, Point)> {
    let items = view(shell);
    let commands = items.iter().find_map(|item| match item {
        Item::Drawing {
            step: OVERLAY_STEP,
            commands,
            regions,
        } => {
            assert!(regions.is_empty(), "the chart keeps the pointer under it");
            Some(commands)
        }
        Item::Drawing { .. } | Item::Charts { .. } | Item::Panel { .. } => None,
    })?;
    let words = text_origins(commands);
    let first = words.first()?.1;
    let words = words.into_iter().map(|(word, _)| word.to_owned());
    Some((words.collect(), first))
}

/// The box that a tooltip's `commands` fill first.
fn box_of(commands: &[Command]) -> Rect {
    let Some(Command::FillTriangles { color, triangles }) = commands.first() else {
        panic!("a filled shape: {commands:?}");
    };
    assert_eq!(*color, Paint::Token(ColorToken::Accent));
    let points = || triangles.iter().flatten();
    let least = |of: fn(&Point) -> f32| points().map(of).fold(f32::MAX, f32::min);
    let most = |of: fn(&Point) -> f32| points().map(of).fold(f32::MIN, f32::max);
    let (x, y) = (least(|point| point.x), least(|point| point.y));
    Rect {
        x,
        y,
        width: most(|point| point.x) - x,
        height: most(|point| point.y) - y,
    }
}

#[test]
fn tools_are_the_installed_plugins_with_their_icon_and_shortcut() {
    assert_eq!(
        tools(&with_tools()),
        [
            Tool {
                plugin: "tool.trendline".into(),
                label: "Trend line".into(),
                icon: Some(Icon::TREND_LINE),
                shortcut: Some("Ctrl+Shift+L".into()),
                command: Some(CommandRef::app("tool.use.tool.trendline")),
                active: false,
            },
            Tool {
                plugin: "tool.fib".into(),
                label: "tool.fib".into(),
                icon: None,
                shortcut: None,
                command: None,
                active: true,
            },
        ],
        "each runs the app's command that makes it the active tool, never the plugin's own"
    );
}

#[test]
fn a_tool_whose_icon_the_set_lacks_shows_its_name() {
    let mut installed = with_tools();
    installed.tools[0].icon = Some("from-a-newer-set".into());
    let found = tools(&installed);
    assert_eq!(found[0].icon, None);
    assert_eq!(written_labels(&found), ["Trend line", "tool.fib"]);
    assert_eq!(buttons(&found)[1].icon, ButtonIcon::None);
    assert_eq!(
        written_labels(&tools(&with_tools())),
        ["tool.fib"],
        "a tool with an icon doesn't widen the rail"
    );
}

#[test]
fn a_long_name_is_cut_and_the_rail_still_shows_in_a_narrow_window() {
    let mut installed = with_tools();
    let name = "Pitchfork-with-every-line";
    installed.tools[1].name = name.into();
    let metrics = metrics();
    let written = buttons(&tools(&installed))[2].label.to_string();
    let start = written.strip_suffix('\u{2026}').expect("an ellipsis");
    assert!(name.starts_with(start) && !start.is_empty(), "{written}");
    let width = |text: &str| text_width(text, metrics.text_md, &FixedMeasure);
    assert!(width(&written) <= metrics.rail_label_w);
    let one_more: String = name.chars().take(start.chars().count() + 1).collect();
    assert!(
        width(&format!("{one_more}\u{2026}")) > metrics.rail_label_w,
        "no more is cut than must be: {written}"
    );

    let long = Metrics::of(&Lengths::base(), &FixedMeasure, &[name]);
    let widest = metrics.rail_label_w + 2.0 * metrics.space_md;
    assert!(near(
        long.rail_w - metrics.rail_w,
        widest - metrics.rail_control
    ));

    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(installed).unwrap();
    view(&mut shell);
    let pitchfork = rail_button(&shell, 2);
    point_at(&mut shell, PointerAction::Moved, pitchfork);
    assert_eq!(tip(&mut shell).unwrap().0, [name], "whole in the tooltip");
}

#[test]
fn the_rail_marks_the_active_tool_or_else_the_pointer() {
    let mut installed = with_tools();
    let shown = buttons(&tools(&installed));
    let kinds: Vec<_> = shown.iter().map(|button| button.kind).collect();
    assert_eq!(
        kinds,
        [ButtonKind::Quiet, ButtonKind::Quiet, ButtonKind::On],
        "the active tool is on, and the pointer isn't"
    );
    assert_eq!(shown[0].icon, ButtonIcon::Only(Icon::CURSOR));
    assert_eq!(shown[0].on_press, Some(Message::UsePointer));
    assert_eq!(shown[1].icon, ButtonIcon::Only(Icon::TREND_LINE));
    assert_eq!(
        shown[1].on_press,
        Some(Message::Run(CommandRef::app("tool.use.tool.trendline")))
    );
    assert_eq!(shown[2].on_press, None, "greyed while the app hides it");
    assert_ne!(shown[0].key, shown[1].key);
    assert_ne!(shown[1].key, shown[2].key);

    installed.active_tool = None;
    let kinds: Vec<_> = buttons(&tools(&installed))
        .iter()
        .map(|button| button.kind)
        .collect();
    assert_eq!(
        kinds,
        [ButtonKind::On, ButtonKind::Quiet, ButtonKind::Quiet]
    );
}

#[test]
fn the_button_that_is_on_looks_as_the_theme_shows_what_is_chosen() {
    use ColorToken::{
        PaletteSelectedRow, SelectedOption, SelectedOptionEdge, SelectedOptionUnderline,
        SelectedRowMark,
    };
    for (underline, mark, expected) in [
        (0.0, 2.0, vec![PaletteSelectedRow, SelectedRowMark]),
        (2.0, 0.0, vec![PaletteSelectedRow, SelectedOptionUnderline]),
        (0.0, 0.0, vec![SelectedOption, SelectedOptionEdge]),
    ] {
        let mut lengths = Lengths::base();
        lengths.set_length(LengthToken::SelectedOptionUnderlineWidth, underline);
        lengths.set_length(LengthToken::SelectedRowMarkWidth, mark);
        let mut shell: Workstation<Recorder> = Workstation::default();
        let mut installed = with_tools();
        // The pointer is on, since the active tool's button is greyed.
        installed.active_tool = None;
        shell.installed(installed).unwrap();
        let viewed = shell
            .view(&single_chart_view(None), &lengths, &FixedMeasure)
            .unwrap();
        let Some(Item::Drawing { commands, .. }) = viewed.items.first() else {
            panic!("the strips");
        };
        let mut strips = commands.iter().filter_map(|command| {
            if let Command::Clip { commands, .. } = command {
                Some(paints(commands))
            } else {
                None
            }
        });
        let rail = strips.nth(1).expect("the rail after the top bar");
        // The icons draw in the text's colours.
        let icons = [
            ColorToken::Text,
            ColorToken::TextMuted,
            ColorToken::SelectedOptionText,
            ColorToken::PaletteText,
        ]
        .map(Paint::Token);
        let button: Vec<Paint> = rail
            .iter()
            .filter(|(what, color)| ["fill", "line"].contains(what) && !icons.contains(color))
            .map(|&(_, color)| color)
            .collect();
        let expected: Vec<Paint> = expected.into_iter().map(Paint::Token).collect();
        assert_eq!(button, expected, "{underline} under and a mark of {mark}");
    }
}

/// The fill of the button that is on, whose corners are square, in the strip of `item` within
/// `area`.
fn chosen_fill(item: &Item, area: Rect) -> Option<Rect> {
    let Item::Drawing { commands, .. } = item else {
        return None;
    };
    let strips = commands.iter().filter_map(|command| {
        if let Command::Clip {
            commands, offset, ..
        } = command
        {
            Some((commands, *offset))
        } else {
            None
        }
    });
    let mut fills = strips.flat_map(|(commands, offset)| {
        commands.iter().filter_map(move |command| {
            if let Command::FillRects { color, rects } = command
                && *color == Paint::Token(ColorToken::PaletteSelectedRow)
            {
                rects.first().map(|rect| Rect {
                    x: offset.x + rect.x,
                    y: offset.y + rect.y,
                    ..*rect
                })
            } else {
                None
            }
        })
    });
    fills.find(|fill| contains(area, Point::new(fill.x, fill.y)))
}

#[test]
fn a_later_button_takes_its_click_where_it_is_drawn() {
    let tool = |number: usize| ToolPlugin {
        plugin: format!("tool.{number}"),
        name: format!("Tool {number}"),
        icon: Some("trend-line".into()),
    };
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::SelectedRowMarkWidth, 2.0);
    // Square corners, so the fill is one rectangle.
    lengths.set_length(LengthToken::SmallRadius, 0.0);
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell
        .installed(Installed {
            commands: (1..=4)
                .map(|number| installed_command(None, &format!("tool.use.tool.{number}"), None))
                .collect(),
            tools: (1..=4).map(tool).collect(),
            active_tool: Some("tool.4".into()),
            ..Installed::default()
        })
        .unwrap();
    let viewed = shell
        .view(&single_chart_view(None), &lengths, &FixedMeasure)
        .unwrap();
    let rail = shell.windows[&WindowId(0)].geometry.rail.unwrap();
    let drawn = chosen_fill(&viewed.items[0], rail.rect).expect("the active tool's fill");
    let control = shell.windows[&WindowId(0)].metrics.rail_control;
    assert!(near(drawn.width, control) && near(drawn.height, control));
    let middle = rail_button(&shell, 4);
    assert!(near(drawn.x + control / 2.0, middle.x));
    assert!(near(drawn.y + control / 2.0, middle.y), "{drawn:?}");

    for corner in [1.0, control - 1.0] {
        shell.actions.calls.clear();
        let point = Point::new(drawn.x + corner, drawn.y + corner);
        click(&mut shell, point, &lengths);
        let [Recorded::RunCommand { id, .. }] = shell.actions.calls.as_slice() else {
            panic!("{:?} at {corner}", shell.actions.calls);
        };
        assert_eq!(id, "tool.use.tool.4", "at {corner}");
    }
}

#[test]
fn the_bar_and_the_rail_start_on_whole_pixels_in_every_bundled_theme() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/themes");
    let mut count = 0;
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let name = path.file_stem().unwrap().to_str().unwrap();
        // Low light has no light mode, which only changes colours anyway.
        let theme = ThemeFile::parse(name, &text).unwrap();
        let lengths = Lengths::from_theme(&Theme::from_layers(Mode::Dark, vec![theme.layer]));
        let mut shell: Workstation<Recorder> = Workstation::default();
        shell.installed(with_tools()).unwrap();
        shell
            .view(&single_chart_view(None), &lengths, &FixedMeasure)
            .unwrap();
        let geometry = shell.windows[&WindowId(0)].geometry;
        for (what, origin) in [
            ("bar", geometry.top_bar.origin),
            ("rail", geometry.rail.unwrap().origin),
        ] {
            assert!(
                near(origin.x, origin.x.round()) && near(origin.y, origin.y.round()),
                "the {what} in {name}: {origin:?}"
            );
        }
        count += 1;
    }
    assert!(count > 5, "{count} themes");
}

#[test]
fn a_tooltip_stays_level_with_its_button_over_a_price() {
    let mut shell: Workstation<Recorder> = Workstation::default();
    shell.installed(with_tools()).unwrap();
    let chart = sample_chart(1, "BTC/USD", "1h", Some("94,200"));
    let view = WindowView {
        charts: vec![chart],
        ..single_chart_view(None)
    };
    shell.view(&view, &Lengths::base(), &FixedMeasure).unwrap();
    for index in 0..=2 {
        let button = rail_button(&shell, index);
        point_at(&mut shell, PointerAction::Moved, button);
        let viewed = shell.view(&view, &Lengths::base(), &FixedMeasure).unwrap();
        let tip = viewed.items.iter().find_map(|item| match item {
            Item::Drawing {
                step: OVERLAY_STEP,
                commands,
                ..
            } => Some(box_of(commands)),
            Item::Drawing { .. } | Item::Charts { .. } | Item::Panel { .. } => None,
        });
        let tip = tip.expect("a tooltip");
        let off = tip.y + tip.height / 2.0 - button.y;
        assert!(off.abs() <= 0.5, "button {index}: {off} off");
    }
}

#[test]
fn clicking_the_pointer_makes_no_tool_active() {
    let mut shell = viewed_shell();
    let pointer = rail_button(&shell, 0);
    click(&mut shell, pointer, &Lengths::base());
    assert_eq!(shell.actions.calls, [Recorded::SetActiveTool(None)]);
}

#[test]
fn a_tool_takes_a_click_down_to_its_buttons_foot() {
    let mut shell = viewed_shell();
    let middle = rail_button(&shell, 1);
    let control = shell.windows[&WindowId(0)].metrics.rail_control;
    let foot = Point::new(middle.x, middle.y + control / 2.0 - 1.0);
    click(&mut shell, foot, &Lengths::base());
    let [Recorded::RunCommand { id, .. }] = shell.actions.calls.as_slice() else {
        panic!("one command: {:?}", shell.actions.calls);
    };
    assert_eq!(id, "tool.use.tool.trendline");
}

#[test]
fn a_tooltip_comes_from_its_buttons_left_edge_on() {
    let mut shell = viewed_shell();
    let middle = rail_button(&shell, 1);
    let left = middle.x - shell.windows[&WindowId(0)].metrics.rail_control / 2.0;
    for (x, shows) in [(left - 0.5, false), (left + 0.5, true)] {
        point_at(&mut shell, PointerAction::Moved, Point::new(x, middle.y));
        assert_eq!(
            tip(&mut shell).is_some(),
            shows,
            "{x}, the edge is at {left}"
        );
    }
}

#[test]
fn a_tooltip_names_the_button_under_the_pointer_with_its_shortcut() {
    let mut shell = viewed_shell();
    assert_eq!(tip(&mut shell), None, "none until the pointer is there");
    let rail = shell
        .windows
        .values()
        .next()
        .unwrap()
        .geometry
        .rail
        .unwrap();
    let mut heights = Vec::new();
    for (index, words) in [
        (0, vec!["Pointer", "Ctrl", "Shift", "V"]),
        (1, vec!["Trend line", "Ctrl", "Shift", "L"]),
        (2, vec!["tool.fib"]),
    ] {
        let button = rail_button(&shell, index);
        assert!(point_at(&mut shell, PointerAction::Moved, button));
        let (shown, at) = tip(&mut shell).expect("a tooltip");
        assert_eq!(shown, words);
        assert!(at.x > rail.rect.x + rail.rect.width, "beside the rail");
        assert!((at.y - button.y).abs() < 13.0, "level with its button");
        heights.push(at.y);
    }
    assert!(heights.is_sorted_by(|above, below| above < below));

    let below = Point::new(rail.origin.x + 10.0, rail.rect.y + rail.rect.height - 10.0);
    assert!(contains(rail.rect, below));
    assert!(point_at(&mut shell, PointerAction::Moved, below));
    assert_eq!(tip(&mut shell), None, "no button there");
}

/// The tooltip of the button `index` of the fixture's rail in `lengths`.
fn placed(index: usize, lengths: &Lengths) -> Vec<Command> {
    let shell = viewed_shell();
    let strip = shell.windows[&WindowId(0)].geometry.rail.unwrap();
    let env = Env {
        lengths,
        measure: &FixedMeasure,
    };
    let metrics = Metrics::of(lengths, &FixedMeasure, &[]);
    let item = tip_item(index, &with_tools(), strip, &metrics, env).unwrap();
    let Item::Drawing { commands, .. } = item else {
        panic!("a drawing");
    };
    commands
}

#[test]
fn a_tooltip_fits_its_words_and_keys_beside_the_middle_of_its_button() {
    let shell = viewed_shell();
    let rail = shell.windows[&WindowId(0)].geometry.rail.unwrap();
    let lengths = Lengths::base();
    let metrics = metrics();
    let width = |text: &str| text_width(text, metrics.text_xs, &FixedMeasure);
    let (pad_x, pad_y) = (metrics.space_md - 1.0, metrics.space_sm - 1.0);
    let left = rail.rect.x + rail.rect.width + metrics.space_sm;

    let drawn = placed(1, &lengths);
    let named = box_of(&drawn);
    let words = text_origins(&drawn);
    let height = (metrics.line_md + 2.0 * pad_y).ceil();
    assert!(near(named.x, left) && near(named.height, height));
    let middle = named.y + height / 2.0;
    assert!((middle - rail_button(&shell, 1).y).abs() <= 0.5);
    assert!(near(named.y, named.y.round()), "sharp edges");

    // A cap is as wide as its key and `space.small` on each side, and a square at least.
    let cap = |key: &str| (width(key) + 2.0 * metrics.space_sm).max(metrics.line_md);
    let mut x = left + pad_x + width("Trend line") + metrics.space_sm;
    assert_eq!(words.len(), 4, "{words:?}");
    assert_eq!(words[0].0, "Trend line");
    assert!(near(words[0].1.x, left + pad_x));
    for ((key, at), expected) in words[1..].iter().zip(["Ctrl", "Shift", "L"]) {
        assert_eq!(*key, expected);
        assert!(near(at.x, x + (cap(key) - width(key)) / 2.0), "{key}");
        x += cap(key) + metrics.space_sm;
    }
    // The box ends on a whole pixel, `space.medium` less a line after the last cap.
    let over = named.x + named.width - (x - metrics.space_sm + pad_x);
    assert!((-0.01..1.0).contains(&over), "{over}");
    assert!(near(named.width, named.width.round()));
    // `FixedMeasure` has the letters' middle 0.3 of their size above the baseline.
    for (word, at) in &words {
        assert!(near(at.y, middle + 0.3 * metrics.text_xs), "{word}");
    }

    let unbound = placed(2, &lengths);
    assert_eq!(unbound.len(), 2, "a box and its words");
    let shape = box_of(&unbound);
    let bare = width("tool.fib") + 2.0 * pad_x;
    assert!(near(shape.width, bare.ceil()));
    assert!(near(shape.height, (metrics.line_xs + 2.0 * pad_y).ceil()));
}

#[test]
fn a_tooltips_last_key_is_whole_with_a_wide_focus_ring() {
    // Not 2, where a sum and a product of the ring's two sides are the same.
    let ring = 11.0;
    let mut lengths = Lengths::base();
    lengths.set_length(LengthToken::FocusWidth, ring);
    let drawn = placed(1, &lengths);
    let Some(Command::Clip { offset, rect, .. }) = drawn.last() else {
        panic!("the caps: {drawn:?}");
    };
    let metrics = Metrics::of(&lengths, &FixedMeasure, &[]);
    let keys = ["Ctrl", "Shift", "L"].map(String::from);
    let first = offset.x + ring;
    let end = first + caps_width(&keys, &metrics, &FixedMeasure) + ring;
    assert!(near(offset.x + rect.x + rect.width, end));
}

#[test]
fn a_tooltip_is_one_fill_with_its_words_and_keys_in_the_ink_made_for_it() {
    let drawn = placed(1, &Lengths::base());
    let on_accent = Paint::Token(ColorToken::OnAccent);
    let found = paints(&drawn);
    let (_, inks) = found.split_first().unwrap();
    assert!(inks.len() > 6, "four words and three outlines: {inks:?}");
    assert!(inks.iter().all(|(_, color)| *color == on_accent));
    for command in &drawn {
        if let Command::Text { size, .. } = command {
            assert_eq!(*size, Length::Token(LengthToken::TextXs));
        }
    }

    // Its corners follow the theme's.
    let corner = |radius: f32| {
        let mut lengths = Lengths::base();
        lengths.set_length(LengthToken::SmallRadius, radius);
        let drawn = placed(1, &lengths);
        let shape = box_of(&drawn);
        let Some(Command::FillTriangles { triangles, .. }) = drawn.first() else {
            panic!("a shape");
        };
        triangles
            .iter()
            .flatten()
            .any(|point| near(point.x, shape.x) && near(point.y, shape.y))
    };
    assert!(corner(0.0) && !corner(4.0));
}

#[test]
fn a_tooltip_shows_across_the_row_of_its_button() {
    let mut shell = viewed_shell();
    let chrome = shell.windows.values().next().unwrap();
    let rail = chrome.geometry.rail.unwrap();
    let ring = chrome.metrics.ring;
    let y = rail_button(&shell, 0).y;
    let left = rail.origin.x + ring;
    let right = left + rail.inner_width(ring);
    assert!(ring > 0.0);
    // The named tool makes the row wider than the pointer's square button, so no hover changes
    // at its right end: the redraw is for the tooltip.
    for (x, shown, redraws) in [
        (left - ring / 2.0, false, false),
        (right - 1.0, true, true),
        (right - 2.0, true, false),
        (right + ring / 2.0, false, true),
    ] {
        let redrawn = point_at(&mut shell, PointerAction::Moved, Point::new(x, y));
        assert_eq!(redrawn, redraws, "at {x}");
        assert_eq!(tip(&mut shell).is_some(), shown, "at {x}");
    }
}

#[test]
fn a_tooltip_goes_on_a_press_and_when_the_pointer_leaves() {
    use achart_sdk::draw::input::Button::Primary;
    let mut shell = viewed_shell();
    let button = rail_button(&shell, 1);
    let away = Point::new(600.0, 300.0);
    point_at(&mut shell, PointerAction::Moved, button);
    assert!(tip(&mut shell).is_some());
    point_at(&mut shell, PointerAction::Pressed(Primary), button);
    assert_eq!(tip(&mut shell), None, "it doesn't cover what the press did");
    point_at(&mut shell, PointerAction::Released(Primary), button);
    assert_eq!(tip(&mut shell), None, "nor come back on the release");
    point_at(&mut shell, PointerAction::Moved, button);
    assert!(tip(&mut shell).is_some());
    assert!(point_at(&mut shell, PointerAction::Moved, away));
    assert_eq!(tip(&mut shell), None, "the pointer went to the chart");
}

#[test]
fn input_other_than_the_pointers_leaves_the_tooltip() {
    use crate::rail::tip_after;
    use achart_sdk::draw::input::{Key, KeyEvent, KeyState, Modifiers, NamedKey};
    let shell = viewed_shell();
    let rail = shell
        .windows
        .values()
        .next()
        .unwrap()
        .geometry
        .rail
        .unwrap();
    let key = Input::Key(KeyEvent {
        key: Key::Named(NamedKey::Shift),
        unmodified: Key::Named(NamedKey::Shift),
        state: KeyState::Pressed,
        modifiers: Modifiers::NONE,
    });
    assert_eq!(
        tip_after(&key, Some(1), rail, &metrics(), &tools(&with_tools())),
        Some(1)
    );
}
