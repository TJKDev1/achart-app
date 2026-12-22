//! The left rail: a pointer button, then one button for each drawing tool, and the tooltip that
//! names the button under the pointer with its shortcut (DESIGN-SYSTEM §2).
//!
//! One of the buttons always shows as on: the active tool's, or the pointer's while no tool is
//! active. A tool shows its manifest's icon, or its name when the set has no such icon.

use std::borrow::Cow;

use achart_sdk::draw::input::{Input, PointerAction};
use achart_sdk::draw::text::Measure;
use achart_sdk::draw::theme::{ColorToken, LengthToken, WeightToken};
use achart_sdk::draw::{Command, Dash, Length, Paint, Point, Rect, Stroke, Weight};
use achart_sdk::shell::{Installed, InstalledCommand, Item};
use achart_ui::{Axis, Button, ButtonIcon, ButtonKind, Gap, Icon, Key, Stack, Widget};

use crate::chrome::{
    BASELINE_RATIO, CommandRef, Message, OVERLAY_STEP, app_command, float, text_command,
};
use crate::layout::{Metrics, Strip, contains, text_width};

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

/// The labels the rail must be wide enough for: those of the `tools` it shows by name.
pub(crate) fn written_labels(tools: &[Tool]) -> Vec<&str> {
    tools
        .iter()
        .filter(|tool| tool.icon.is_none())
        .map(|tool| tool.label.as_str())
        .collect()
}

/// Builds the rail: the pointer, then one button per tool, in a column. A tool the app offers no
/// command for is greyed.
pub(crate) fn rail_tree(tools: &[Tool]) -> Widget<'static, Message> {
    let pointer = Widget::Button(Button {
        key: KEY_POINTER,
        label: Cow::Borrowed(POINTER_LABEL),
        icon: ButtonIcon::Only(Icon::CURSOR),
        kind: kind(!tools.iter().any(|tool| tool.active)),
        on_press: Some(Message::UsePointer),
    });
    let buttons = tools.iter().map(|tool| {
        Widget::Button(Button {
            key: Key::named(&format!("tool:{}", tool.plugin)),
            label: Cow::Owned(tool.label.clone()),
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

/// Which button's tooltip shows after `input` on the rail in `strip`, if `shown` did before: the
/// one under a moving pointer, and none once it presses or leaves. `buttons` counts the
/// pointer's button too.
pub(crate) fn tip_after(
    input: &Input,
    shown: Option<usize>,
    strip: Strip,
    metrics: &Metrics,
    buttons: usize,
) -> Option<usize> {
    let Input::Pointer(pointer) = input else {
        return shown;
    };
    match pointer.action {
        PointerAction::Moved => {
            (0..buttons).find(|&index| contains(button_row(strip, metrics, index), pointer.point))
        }
        PointerAction::Pressed(_) | PointerAction::Left => None,
        PointerAction::Released(_) => shown,
    }
}

/// The tooltip of the rail's button `index`, right of the rail in `strip`: its name and the
/// shortcut, if it has one. It takes no pointer, so the chart under it still does.
pub(crate) fn tip_item(
    index: usize,
    installed: &Installed,
    strip: Strip,
    metrics: &Metrics,
    measure: &dyn Measure,
) -> Option<Item> {
    let (label, shortcut) = if index == 0 {
        let command = app_command(installed, POINTER_COMMAND);
        (POINTER_LABEL.to_owned(), shortcut(command))
    } else {
        let tool = tools(installed).into_iter().nth(index - 1)?;
        (tool.label, tool.shortcut)
    };
    let width_of = |text: &str| text_width(text, metrics.text_sm, measure);
    let button = button_row(strip, metrics, index);
    let height = metrics.line_sm + 2.0 * metrics.space_sm;
    let shortcut_x = metrics.space_md + width_of(&label) + metrics.space_md;
    let content_end = shortcut.as_deref().map_or(shortcut_x, |text| {
        shortcut_x + width_of(text) + metrics.space_md
    });
    let bounds = Rect {
        x: strip.rect.x + strip.rect.width + metrics.space_sm,
        y: button.y + (button.height - height) / 2.0,
        width: content_end,
        height,
    };
    let baseline = bounds.y + metrics.space_sm + metrics.line_sm * BASELINE_RATIO;
    let text = |content: &str, x: f32, color| {
        text_command(
            content,
            Point::new(bounds.x + x, baseline),
            Length::Token(LengthToken::TextSm),
            color,
            Weight::Token(WeightToken::Text),
        )
    };
    let mut commands = vec![
        Command::FillRects {
            color: ColorToken::Surface2.into(),
            rects: vec![bounds],
        },
        Command::StrokeRects {
            stroke: Stroke {
                color: Paint::Token(ColorToken::Border),
                width: Length::Token(LengthToken::ThinLineWidth),
                dash: Dash::SOLID,
            },
            rects: vec![bounds],
        },
        text(&label, metrics.space_md, ColorToken::Text),
    ];
    commands.extend(shortcut.map(|keys| text(&keys, shortcut_x, ColorToken::TextMuted)));
    Some(Item::Drawing {
        step: OVERLAY_STEP,
        commands,
        regions: Vec::new(),
    })
}

/// The rail's row that holds button `index`, in the window: `achart-ui` stacks buttons one control
/// high with `space.small` between them, a focus ring's reach inside its area. An icon's button is
/// the square at the row's left, which fills the row unless a tool shows its name.
fn button_row(strip: Strip, metrics: &Metrics, index: usize) -> Rect {
    Rect {
        x: strip.origin.x + metrics.ring,
        y: strip.origin.y + metrics.ring + float(index) * (metrics.control + metrics.space_sm),
        width: strip.inner_width(metrics.ring),
        height: metrics.control,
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
