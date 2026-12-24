//! Trade mode: the places of the order ticket in the dock and of the positions in a strip under the
//! charts, and the controls that show them.
//!
//! The shell knows both by their plugins' ids, since neither a View nor Installed says where a panel
//! belongs. Any other panel gets a tab in the dock's upper part, in both modes. A window is in TA mode
//! until the user chooses Trade, and Trade is offered only while one of the two is installed.
//!
//! Closing a part hides it, so what was typed in it stays, and undo has no step for it.

use std::borrow::Cow;

use achart_sdk::core::WindowId;
use achart_sdk::draw::Rect;
use achart_sdk::draw::input::Input;
use achart_sdk::panel::Handled;
use achart_sdk::shell::{Installed, Item, KeyboardTarget, ShellCall, ShellCallAnswer, WindowView};
use achart_ui::{Button, ButtonIcon, ButtonKind, Icon, Key, MenuItem, Widget};

use crate::chrome::{CHROME_STEP, CommandRef, Message, draw_strip, group, has_app_command};
use crate::layout::{Geometry, close_strip};
use crate::surface::{Env, drive, from_ui, ignored, map_cursor, view_strip};
use crate::{Actions, Workstation, panel_item};

/// The shell's command that switches a window between TA and Trade.
pub(crate) const MODE_COMMAND: &str = "toggle-trade";
/// The app's command that opens the panels of both parts, as one undo step.
pub(crate) const OPEN_PARTS_COMMAND: &str = "trade.open";

/// The app's command that opens the panels of the parts `missing`, as one undo step. An app offers those
/// for one part or none if there is more to do with that step, such as a paper account.
pub(crate) fn open_command(missing: &[Part]) -> &'static str {
    match missing {
        [] => "trade.open-account",
        [Part::Ticket] => "trade.open-ticket",
        [Part::Positions] => "trade.open-positions",
        _ => OPEN_PARTS_COMMAND,
    }
}

pub(crate) const KEY_TRADE: Key = Key::named("top.trade");
pub(crate) const KEY_TICKET: Key = Key::named("top.ticket");
pub(crate) const KEY_POSITIONS: Key = Key::named("top.positions");

/// A place that Trade mode has for one panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// The order ticket, below the other panels in the dock.
    Ticket,
    /// The positions, in a strip under the charts.
    Positions,
}

impl Part {
    pub(crate) const ALL: [Self; 2] = [Self::Ticket, Self::Positions];

    /// The plugin whose panel goes there.
    pub(crate) const fn plugin(self) -> &'static str {
        match self {
            Self::Ticket => "panel.ticket",
            Self::Positions => "panel.positions",
        }
    }

    /// The shell's command that shows or closes it in a window in Trade mode.
    pub(crate) const fn command(self) -> &'static str {
        match self {
            Self::Ticket => "toggle-ticket",
            Self::Positions => "toggle-positions",
        }
    }

    /// The part whose plugin is `plugin`, if that is installed.
    pub(crate) fn of(plugin: &str, installed: &Installed) -> Option<Self> {
        let part = Self::ALL.into_iter().find(|part| part.plugin() == plugin)?;
        part.is_in(installed).then_some(part)
    }

    /// Whether its plugin is installed.
    pub(crate) fn is_in(self, installed: &Installed) -> bool {
        let mut plugins = installed.panels.iter().map(|panel| panel.plugin.as_str());
        plugins.any(|plugin| plugin == self.plugin())
    }

    const fn key(self) -> Key {
        match self {
            Self::Ticket => KEY_TICKET,
            Self::Positions => KEY_POSITIONS,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Ticket => "Order ticket",
            Self::Positions => "Positions",
        }
    }

    const fn close_name(self) -> &'static str {
        match self {
            Self::Ticket => "Close ticket",
            Self::Positions => "Close positions",
        }
    }

    const fn hide_name(self) -> &'static str {
        match self {
            Self::Ticket => "Hide ticket",
            Self::Positions => "Hide positions",
        }
    }
}

/// How a part of a window in Trade mode is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Showing {
    Shown,
    /// Closed by the user, or in a dock that is hidden.
    Closed,
    /// The window is too small for it.
    NoRoom,
    /// Its plugin isn't installed.
    Missing,
}

/// What the top bar's controls for trading show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TradeBar {
    /// The window is in TA mode.
    Off,
    /// The window is in Trade mode, with these parts.
    On { ticket: Showing, positions: Showing },
}

impl TradeBar {
    /// Each part whose plugin is installed, and how it is. None in TA mode.
    fn parts(self) -> impl Iterator<Item = (Part, Showing)> {
        let parts = match self {
            Self::Off => [
                (Part::Ticket, Showing::Missing),
                (Part::Positions, Showing::Missing),
            ],
            Self::On { ticket, positions } => {
                [(Part::Ticket, ticket), (Part::Positions, positions)]
            }
        };
        parts
            .into_iter()
            .filter(|&(_, showing)| showing != Showing::Missing)
    }
}

/// Whether a panel for trading is installed, without which Trade isn't offered.
pub(crate) fn is_offered(installed: &Installed) -> bool {
    Part::ALL.into_iter().any(|part| part.is_in(installed))
}

/// The switch between TA and Trade, and in Trade before it the buttons of the parts if they `have_room`,
/// each a group of the bar.
pub(crate) fn controls(bar: TradeBar, have_room: bool) -> Vec<Widget<'static, Message>> {
    let mode = Widget::segmented(
        KEY_TRADE,
        "Mode",
        vec![Cow::Borrowed("TA"), Cow::Borrowed("Trade")],
        usize::from(bar != TradeBar::Off),
        |chosen| Message::SetTrade(chosen > 0),
    );
    let parts = bar.parts().filter(|_| have_room);
    let buttons: Vec<_> = parts
        .map(|(part, showing)| part_button(part, showing))
        .collect();
    let buttons = (!buttons.is_empty()).then(|| group(buttons));
    buttons.into_iter().chain([mode]).collect()
}

/// The button that shows and closes `part`, greyed in a window too small for it. The shell turns the
/// ticket's icon ([`look::upright`](crate::look::upright)).
fn part_button(part: Part, showing: Showing) -> Widget<'static, Message> {
    Widget::Button(Button {
        key: part.key(),
        label: Cow::Borrowed(part.name()),
        icon: ButtonIcon::Only(Icon::PANE),
        kind: if showing == Showing::Shown {
            ButtonKind::On
        } else {
            ButtonKind::Off
        },
        on_press: (showing != Showing::NoRoom).then_some(Message::TogglePart(part)),
    })
}

/// The Layout menu's items for trading, for a bar without room for the controls: the other mode, and
/// each part that shows. The menu lists them among the panels too, which opens them.
pub(crate) fn menu_items(bar: Option<TradeBar>) -> Vec<MenuItem<'static, Message>> {
    let Some(bar) = bar else {
        return Vec::new();
    };
    let mode = if bar == TradeBar::Off {
        MenuItem::action("Trade mode", Message::SetTrade(true))
    } else {
        MenuItem::action("TA mode", Message::SetTrade(false))
    };
    let shown = bar
        .parts()
        .filter(|&(_, showing)| showing == Showing::Shown);
    let hide = shown.map(|(part, _)| MenuItem::action(part.hide_name(), Message::TogglePart(part)));
    [mode].into_iter().chain(hide).collect()
}

/// The button that closes `part`, at the end of the heading the part draws itself.
pub(crate) fn close_button(part: Part) -> Widget<'static, Message> {
    Widget::icon_button(
        Key::named(part.command()),
        Icon::CLOSE,
        part.close_name(),
        Message::TogglePart(part),
    )
}

/// A part on show, its panel's node and its place.
type Shown = (Part, u64, Rect);

impl<A> Workstation<A> {
    /// What the top bar's controls for trading show in `window` with `geometry`, or `None` while Trade
    /// isn't offered.
    pub(crate) fn trade_bar(&self, window: WindowId, geometry: &Geometry) -> Option<TradeBar> {
        let showing = |part: Part| {
            if !part.is_in(&self.installed) {
                Showing::Missing
            } else if geometry.part(part).is_some() {
                Showing::Shown
            } else if geometry.fits(part) {
                Showing::Closed
            } else {
                Showing::NoRoom
            }
        };
        let bar = if self.is_trading(window) {
            TradeBar::On {
                ticket: showing(Part::Ticket),
                positions: showing(Part::Positions),
            }
        } else {
            TradeBar::Off
        };
        is_offered(&self.installed).then_some(bar)
    }

    /// Whether `window` is in Trade mode, which it is only while Trade is offered.
    pub(crate) fn is_trading(&self, window: WindowId) -> bool {
        let layout = self.state.trade.get(&window);
        layout.is_some_and(|layout| layout.on) && is_offered(&self.installed)
    }

    /// The node of the panel open for `part` in `window`, on show or not, if its plugin is installed.
    fn open_part(&self, window: WindowId, part: Part) -> Option<u64> {
        let node = self.parts.get(&(window, part)).copied();
        node.filter(|_| part.is_in(&self.installed))
    }

    /// Whether `window` has a panel for `part`, or is about to.
    fn has_part(&self, window: WindowId, part: Part) -> bool {
        let is_opening = self.opening.contains(&(window, part)) && part.is_in(&self.installed);
        is_opening || self.open_part(window, part).is_some()
    }

    /// Whether `window` shows `part` if it has the room, and for the ticket if its dock isn't hidden.
    pub(crate) fn wants_part(&self, window: WindowId, part: Part) -> bool {
        let layout = self.state.trade.get(&window);
        layout.is_some_and(|layout| layout.on && !layout.is_closed(part))
            && self.has_part(window, part)
    }

    /// The parts of `window` that `geometry` has a place for.
    pub(crate) fn shown_parts(&self, window: WindowId, geometry: &Geometry) -> Vec<Shown> {
        let shown = |part: Part| {
            let node = self.open_part(window, part)?;
            Some((part, node, geometry.part(part)?))
        };
        Part::ALL.into_iter().filter_map(shown).collect()
    }

    /// The panels of the parts `shown` in `window`, each with the button that closes it above it.
    pub(crate) fn part_items(
        &mut self,
        window: WindowId,
        shown: Vec<Shown>,
        env: Env<'_>,
    ) -> Vec<Item> {
        let Some(chrome) = self.windows.get_mut(&window) else {
            return Vec::new();
        };
        // The pointer that pressed a button leaves without the button hearing of it.
        chrome
            .part_uis
            .retain(|&part, _| shown.iter().any(|&(other, ..)| other == part));
        let mut items = Vec::new();
        for (part, node, place) in shown {
            items.push(panel_item(node, place));
            let close = close_strip(place, &chrome.metrics);
            let ui = chrome.part_uis.entry(part).or_default();
            let button = view_strip(ui, &close_button(part), close, false, env);
            items.push(Item::Drawing {
                step: CHROME_STEP,
                commands: draw_strip(close, None, button.commands),
                regions: vec![close.rect],
            });
        }
        items
    }
}

impl<A: Actions> Workstation<A> {
    /// Whether `window` last had room for the panel of `plugin`, shown or not.
    pub(crate) fn fits_panel(&self, window: WindowId, plugin: &str) -> bool {
        let part = Part::of(plugin, &self.installed);
        self.windows.get(&window).is_none_or(|chrome| {
            let geometry = &chrome.geometry;
            part.map_or(geometry.fits_dock, |part| geometry.fits(part))
        })
    }

    /// Takes `window` to Trade mode, or to TA. The first time it opens a panel for each part, one undo
    /// step. A part without room is left out, and choosing Trade again, its button or its command opens
    /// it once there is room. The app hears of each time that Trade is chosen, if it has a command for
    /// that.
    pub(crate) fn set_trade(&mut self, window: WindowId, on: bool) {
        self.state.trade.entry(window).or_default().on = on;
        if !on {
            return;
        }
        let fitting = Part::ALL.map(|part| {
            let fits = part.is_in(&self.installed) && self.fits_panel(window, part.plugin());
            fits.then_some(part)
        });
        let mut missing = Vec::new();
        for part in fitting.into_iter().flatten() {
            let has_part = self.has_part(window, part);
            let layout = self.state.trade.entry(window).or_default();
            if !has_part {
                layout.set_closed(part, false);
                missing.push(part);
            }
            // The ticket is in the dock, which can be hidden.
            self.state.show_panels |= part == Part::Ticket && !layout.is_closed(part);
        }
        // Only the app can open several in one undo step, or do more in the same one.
        let command = open_command(&missing);
        if has_app_command(&self.installed, command) {
            let opening = missing.into_iter().map(|part| (window, part));
            self.opening.extend(opening);
            self.run_command(window, &CommandRef::app(command));
            return;
        }
        for part in missing {
            let _node = self.open_panel_for(window, part);
        }
    }

    /// Shows `part` in `window`, in Trade mode, opening a panel if there is none, and returns its node.
    pub(crate) fn show_part(&mut self, window: WindowId, part: Part) -> Option<u64> {
        let layout = self.state.trade.entry(window).or_default();
        layout.on = true;
        layout.set_closed(part, false);
        self.state.show_panels |= part == Part::Ticket;
        if self.has_part(window, part) {
            return self.open_part(window, part);
        }
        self.open_panel_for(window, part)
    }

    fn open_panel_for(&mut self, window: WindowId, part: Part) -> Option<u64> {
        let plugin = part.plugin();
        let Ok(ShellCallAnswer::Node(node)) = self.call(ShellCall::OpenPanel { window, plugin })
        else {
            return None;
        };
        // Known before the next View lists it, so that a second command doesn't open another.
        self.parts.insert((window, part), node);
        Some(node)
    }

    /// Closes `part` of `window` if it's on show, and shows it otherwise, which returns its node. TA
    /// mode has no parts.
    pub(crate) fn toggle_part(&mut self, window: WindowId, part: Part) -> Option<u64> {
        if !self.is_trading(window) || !self.fits_panel(window, part.plugin()) {
            return None;
        }
        let is_reachable = part != Part::Ticket || self.state.show_panels;
        if is_reachable && self.wants_part(window, part) {
            let layout = self.state.trade.entry(window).or_default();
            layout.set_closed(part, true);
            return None;
        }
        self.show_part(window, part)
    }

    /// Runs the command of `part` in `window`. A part it shows gets the keyboard, as there is no press
    /// on it to take it there.
    ///
    /// # Errors
    ///
    /// If its plugin isn't installed.
    pub(crate) fn run_part_command(&mut self, window: WindowId, part: Part) -> Result<(), String> {
        if !part.is_in(&self.installed) {
            return Err(format!("{} isn't installed", part.plugin()));
        }
        if let Some(node) = self.toggle_part(window, part) {
            drop(self.call(ShellCall::KeyboardTarget {
                window,
                target: KeyboardTarget::Panel(node),
            }));
        }
        Ok(())
    }

    /// Follows the panels of parts that opened or closed without the shell: a new one, as after a redo,
    /// shows in Trade mode, and with the last one gone, as after an undo, the window is back in TA. A
    /// window seen for the first time keeps the saved choice, and so does one whose parts' plugins
    /// aren't installed, for when they are again.
    pub(crate) fn follow_parts(&mut self, view: &WindowView) {
        let window = view.window;
        self.opening.retain(|&(opening, _)| opening != window);
        let is_new = !self.windows.contains_key(&window);
        let is_open = |shell: &Self| {
            let mut parts = Part::ALL.into_iter();
            parts.any(|part| shell.open_part(window, part).is_some())
        };
        let was_open = is_open(self);
        for part in Part::ALL {
            let mut panels = view.panels.iter();
            let panel = panels.find(|panel| panel.plugin == part.plugin());
            let is_in = part.is_in(&self.installed);
            let Some(node) = panel.map(|panel| panel.node) else {
                if is_in {
                    self.parts.remove(&(window, part));
                }
                continue;
            };
            let before = self.parts.insert((window, part), node);
            if is_in && !is_new && before != Some(node) {
                let layout = self.state.trade.entry(window).or_default();
                layout.set_closed(part, false);
                layout.on = true;
                // The ticket is in the dock, which can be hidden.
                let fits = self.fits_panel(window, part.plugin());
                self.state.show_panels |= part == Part::Ticket && fits;
            }
        }
        if was_open && !is_new && !is_open(self) {
            self.state.trade.entry(window).or_default().on = false;
        }
    }

    pub(crate) fn handle_close_input(
        &mut self,
        (window, part): (WindowId, Part),
        input: &Input,
        env: Env<'_>,
    ) -> Handled {
        let Some(chrome) = self.windows.get_mut(&window) else {
            return ignored();
        };
        let Some(place) = chrome.geometry.part(part) else {
            return ignored();
        };
        let close = close_strip(place, &chrome.metrics);
        let ui = chrome.part_uis.entry(part).or_default();
        let response = drive(ui, &close_button(part), close, input, env);
        for message in response.messages {
            self.apply_message(window, message);
        }
        from_ui(response.used, response.redraw, map_cursor(response.cursor))
    }
}

/// `view` with only the panels that have tabs in the dock, and not those of the parts, which have places
/// of their own. Without its plugin a part shows nowhere, and is there again once the plugin is.
pub(crate) fn without_parts(view: &WindowView) -> WindowView {
    let is_part = |plugin: &str| Part::ALL.into_iter().any(|part| part.plugin() == plugin);
    let mut rest = view.clone();
    rest.panels.retain(|panel| !is_part(&panel.plugin));
    rest
}
