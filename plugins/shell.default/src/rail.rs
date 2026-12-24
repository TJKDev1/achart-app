//! The left rail: a pointer button, then one button for each drawing tool, and the tooltip that
//! names the button under the pointer with its shortcut (DESIGN-SYSTEM §2).
//!
//! One of the buttons always shows as on: the active tool's, or the pointer's while no tool is
//! active. A tool shows its manifest's icon, or its name when the set has no such icon.

use std::borrow::Cow;

use achart_sdk::draw::input::{Input, PointerAction};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Length, Paint, Point, Rect, Weight, shadow};
use achart_sdk::shell::{Installed, InstalledCommand, Item};
use achart_ui::{Area, Axis, Button, ButtonIcon, ButtonKind, Gap, Icon, Key, Stack, Ui, Widget};

use crate::chrome::{
    BASELINE_RATIO, CommandRef, Message, OVERLAY_STEP, app_command, caps_width, float, keys,
    text_command,
};
use crate::layout::{Metrics, Strip, contains, cut, text_width};
use crate::look::inked;
use crate::surface::Env;

/// The prefix of the app's command that makes a tool plugin the active tool, which the plugin's
/// id follows, as in `tool.use.tool.trendline`.
pub(crate) const TOOL_USE_PREFIX: &str = "tool.use.";
/// The app's command that makes no tool active, whose shortcut the pointer's tooltip shows.
pub(crate) const POINTER_COMMAND: &str = "tool.pointer";
/// The pointer button's name.
const POINTER_LABEL: &str = "Pointer";
const KEY_POINTER: Key = Key::named("rail.pointer");

/// One drawing tool in the rail: a tool plugin `Installed` lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tool {
    /// The tool plugin's id.
    pub(crate) plugin: String,
    /// Its name, or its id without one.
    pub(crate) label: String,
    /// Its manifest's icon, if the set has it.
    pub(crate) icon: Option<Icon>,
    /// The first chord that runs [`command`](Self::command), as the platform writes it.
    pub(crate) shortcut: Option<String>,
    /// What pressing it runs: the app's `tool.use.<plugin>`, which makes it the active tool, or
    /// `None` while the app doesn't offer that.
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
        .map(|tool| {
            let id = format!("{TOOL_USE_PREFIX}{}", tool.plugin);
            let command = app_command(installed, &id);
            Tool {
                plugin: tool.plugin.clone(),
                label: if tool.name.is_empty() {
                    tool.plugin.clone()
                } else {
                    tool.name.clone()
                },
                icon: tool.icon.as_deref().and_then(Icon::from_name),
                shortcut: shortcut(command),
                command: command.map(|_| CommandRef::app(&id)),
                active: installed.is_active_tool(&tool.plugin),
            }
        })
        .collect()
}

/// The names the rail writes, which decide its width: those of the `tools` without an icon.
pub(crate) fn written_labels(tools: &[Tool]) -> Vec<&str> {
    tools
        .iter()
        .filter(|tool| tool.icon.is_none())
        .map(|tool| tool.label.as_str())
        .collect()
}

/// Builds the rail: the pointer, then one button per tool, in a column. A tool the app offers no
/// command for is greyed, and a name too long for the rail is cut.
pub(crate) fn rail_tree(
    tools: &[Tool],
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Widget<'static, Message> {
    let pointer = Widget::Button(Button {
        key: KEY_POINTER,
        label: Cow::Borrowed(POINTER_LABEL),
        icon: ButtonIcon::Only(Icon::CURSOR),
        kind: kind(!tools.iter().any(|tool| tool.active)),
        on_press: Some(Message::UsePointer),
    });
    let buttons = tools.iter().map(|tool| {
        Widget::Button(Button {
            key: tool_key(tool),
            label: Cow::Owned(match tool.icon {
                Some(_) => tool.label.clone(),
                None => cut(&tool.label, |text| {
                    text_width(text, metrics.text_md, measure) <= metrics.rail_label_w
                }),
            }),
            icon: tool.icon.map_or(ButtonIcon::None, ButtonIcon::Only),
            kind: kind(tool.active),
            on_press: tool.command.clone().map(Message::Run),
        })
    });
    Widget::Stack(Stack {
        axis: Axis::Column,
        gap: Gap::Small,
        padding: Gap::None,
        children: std::iter::once(pointer).chain(buttons).collect(),
    })
}

/// The rail's buttons, and the one of them that shows as on.
pub(crate) struct Rail {
    pub(crate) tree: Widget<'static, Message>,
    pub(crate) on: Key,
}

/// The key of the button that shows as on.
pub(crate) fn active_key(tools: &[Tool]) -> Key {
    tools
        .iter()
        .find(|tool| tool.active)
        .map_or(KEY_POINTER, tool_key)
}

/// The key of `tool`'s button.
fn tool_key(tool: &Tool) -> Key {
    Key::named(&format!("tool:{}", tool.plugin))
}

/// Which of the buttons for `tools` in `strip` shows its tooltip after `input`, given the one
/// that `shown` says did before. Moving onto a button shows its tooltip; a press, or moving off
/// the buttons, hides it.
pub(crate) fn tip_after(
    input: &Input,
    shown: Option<usize>,
    strip: Strip,
    metrics: &Metrics,
    tools: &[Tool],
) -> Option<usize> {
    let Input::Pointer(pointer) = input else {
        return shown;
    };
    match pointer.action {
        PointerAction::Moved => {
            // The pointer's button comes before the tools'.
            (0..=tools.len())
                .find(|&index| contains(button_row(strip, metrics, index), pointer.point))
        }
        PointerAction::Pressed(_) | PointerAction::Left => None,
        PointerAction::Released(_) => shown,
    }
}

/// What the tooltip of the rail's button `index` says: its name, and its shortcut if it has one.
fn tip_words(index: usize, installed: &Installed) -> Option<(String, Option<String>)> {
    let Some(tool) = index.checked_sub(1) else {
        let command = app_command(installed, POINTER_COMMAND);
        return Some((POINTER_LABEL.to_owned(), shortcut(command)));
    };
    let tool = tools(installed).into_iter().nth(tool)?;
    Some((tool.label, tool.shortcut))
}

/// The tooltip of the rail's button `index`, drawn right of the rail in `strip`, level with the
/// button: a filled box of `color.accent` with its words in `size.text-xs`, and its shortcut's keys in caps. It takes no
/// pointer events, so they still reach the chart under it.
pub(crate) fn tip_item(
    index: usize,
    installed: &Installed,
    strip: Strip,
    metrics: &Metrics,
    env: Env<'_>,
) -> Option<Item> {
    let (label, shortcut) = tip_words(index, installed)?;
    let keys = shortcut.as_deref().map(keys).unwrap_or_default();
    // `space.small` and `space.medium` less a thin line, so the box is as large as an outlined one.
    let inset = Point::new(
        metrics.space_md - metrics.thin,
        metrics.space_sm - metrics.thin,
    );
    let label_w = text_width(&label, metrics.text_xs, env.measure);
    let (caps_w, line) = if keys.is_empty() {
        (0.0, metrics.line_xs)
    } else {
        // `space.small` stands before the first cap, and not after the last.
        (caps_width(&keys, metrics, env.measure), metrics.line_md)
    };
    let height = (line + 2.0 * inset.y).ceil();
    let button = button_row(strip, metrics, index);
    let bounds = Rect {
        x: strip.rect.x + strip.rect.width + metrics.space_sm,
        y: (button.y + (button.height - height) / 2.0).round(),
        width: (label_w + caps_w + 2.0 * inset.x).ceil(),
        height,
    };
    let start = Point::new(bounds.x + inset.x, bounds.y + height / 2.0);
    let baseline = start.y + metrics.line_xs * (BASELINE_RATIO - 0.5);
    let mut commands = vec![
        rounded(bounds, start, metrics.radius, ColorToken::Accent.into()),
        text_command(
            &label,
            Point::new(start.x, baseline),
            Length::Token(LengthToken::TextXs),
            ColorToken::OnAccent,
            Weight::Token(WeightToken::Text),
        ),
    ];
    if !keys.is_empty() {
        let at = Point::new(start.x + label_w + metrics.space_sm, start.y);
        commands.push(key_caps(keys, at, metrics, env));
    }
    Some(Item::Drawing {
        step: OVERLAY_STEP,
        commands,
        regions: Vec::new(),
    })
}

/// `rect` filled with `color`, with corners of `radius`. Its triangles meet at `inside`, any point of
/// it.
pub(crate) fn rounded(rect: Rect, inside: Point, radius: f32, color: Paint) -> Command {
    Command::FillTriangles {
        color,
        triangles: shadow::fan(inside, &shadow::rounded_outline(rect, radius)),
    }
}

/// `keys` in caps as `achart-ui` draws them, in `color.on-accent`, from `at`, the middle of their left
/// edge.
fn key_caps(keys: Vec<String>, at: Point, metrics: &Metrics, env: Env<'_>) -> Command {
    // `achart-ui` keeps a focus ring's reach free around what it draws.
    let width = caps_width(&keys, metrics, env.measure) + 2.0 * metrics.ring;
    let area = Area {
        width,
        height: metrics.control,
        focused: false,
    };
    let hint: Widget<'_, Message> = Widget::key_hint(keys, "");
    let frame = Ui::new().view(&hint, area, env.lengths, env.measure);
    Command::Clip {
        offset: Point::new(at.x - metrics.ring, at.y - frame.height / 2.0),
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width,
            height: frame.height,
        },
        commands: inked(frame.commands, ColorToken::OnAccent),
    }
}

/// Where button `index` of the rail in `strip` is, in the window. The rows are as `achart-ui` lays
/// them out with [`rail_lengths`](crate::layout::rail_lengths), inset by a focus ring's reach. An icon's
/// button is only the square at the left of its row, which is wider when a tool shows its name.
fn button_row(strip: Strip, metrics: &Metrics, index: usize) -> Rect {
    Rect {
        x: strip.origin.x + metrics.ring,
        y: strip.origin.y + metrics.ring + float(index) * (metrics.rail_control + metrics.rail_gap),
        width: strip.inner_width(metrics.ring),
        height: metrics.rail_control,
    }
}

/// The first chord that runs `command`.
fn shortcut(command: Option<&InstalledCommand>) -> Option<String> {
    command
        .and_then(InstalledCommand::shortcut)
        .map(str::to_owned)
}

/// How a button looks: on for the active one.
const fn kind(active: bool) -> ButtonKind {
    if active {
        ButtonKind::On
    } else {
        ButtonKind::Quiet
    }
}
