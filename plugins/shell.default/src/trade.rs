//! Trade mode: the order ticket's place in the dock, and the controls that show it.
//!
//! The shell knows the ticket by its plugin's id, since neither a View nor Installed says where a
//! panel belongs. Any other panel gets a tab in the dock's upper part, in both modes. A window is in
//! TA mode until the user chooses Trade, and Trade is offered only while a ticket is installed.
//!
//! Closing the ticket hides it, so what was typed in it stays, and undo has no step for it.

use std::borrow::Cow;

use achart_sdk::shell::Installed;
use achart_ui::{Button, ButtonIcon, ButtonKind, Icon, Key, MenuItem, Widget};

use crate::chrome::Message;

/// The plugin whose panel is the order ticket.
pub(crate) const TICKET: &str = "panel.ticket";
/// The shell's command that switches a window between TA and Trade.
pub(crate) const MODE_COMMAND: &str = "toggle-trade";
/// The shell's command that shows or closes the order ticket of a window in Trade mode.
pub(crate) const TICKET_COMMAND: &str = "toggle-ticket";

pub(crate) const KEY_TRADE: Key = Key::named("top.trade");
pub(crate) const KEY_TICKET: Key = Key::named("top.ticket");
const KEY_CLOSE_TICKET: Key = Key::named("dock.close-ticket");

/// The ticket of a window in Trade mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ticket {
    Shown,
    /// Closed by the user, or in a dock that is hidden.
    Closed,
    /// The window is too small for it.
    NoRoom,
}

/// What the top bar's controls for trading show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TradeBar {
    /// The window is in TA mode.
    Off,
    /// The window is in Trade mode, with its ticket.
    On(Ticket),
}

/// Whether a panel for trading is installed, without which Trade isn't offered.
pub(crate) fn is_offered(installed: &Installed) -> bool {
    installed.panels.iter().any(|panel| panel.plugin == TICKET)
}

/// The switch between TA and Trade, and in Trade before it the button of the ticket if it `has_room`,
/// each a group of the bar.
pub(crate) fn controls(bar: TradeBar, has_room: bool) -> Vec<Widget<'static, Message>> {
    let mode = Widget::segmented(
        KEY_TRADE,
        "Mode",
        vec![Cow::Borrowed("TA"), Cow::Borrowed("Trade")],
        usize::from(bar != TradeBar::Off),
        |chosen| Message::SetTrade(chosen > 0),
    );
    let ticket = match bar {
        TradeBar::On(ticket) if has_room => Some(ticket_button(ticket)),
        TradeBar::On(_) | TradeBar::Off => None,
    };
    ticket.into_iter().chain([mode]).collect()
}

/// The button that shows and closes the ticket, greyed in a window too small for it. The shell turns
/// its icon ([`look::upright`](crate::look::upright)).
fn ticket_button(ticket: Ticket) -> Widget<'static, Message> {
    Widget::Button(Button {
        key: KEY_TICKET,
        label: Cow::Borrowed("Order ticket"),
        icon: ButtonIcon::Only(Icon::PANE),
        kind: if ticket == Ticket::Shown {
            ButtonKind::On
        } else {
            ButtonKind::Off
        },
        on_press: (ticket != Ticket::NoRoom).then_some(Message::ToggleTicket),
    })
}

/// The Layout menu's items for trading, for a bar without room for the controls: the other mode, and
/// the ticket while it shows. The menu lists it among the panels too, which opens it.
pub(crate) fn menu_items(bar: Option<TradeBar>) -> Vec<MenuItem<'static, Message>> {
    match bar {
        None => Vec::new(),
        Some(TradeBar::Off) => vec![MenuItem::action("Trade mode", Message::SetTrade(true))],
        Some(TradeBar::On(ticket)) => {
            let mode = MenuItem::action("TA mode", Message::SetTrade(false));
            let close = MenuItem::action("Hide ticket", Message::ToggleTicket);
            let is_shown = ticket == Ticket::Shown;
            [mode]
                .into_iter()
                .chain(is_shown.then_some(close))
                .collect()
        }
    }
}

/// The button that closes the ticket, at the end of the heading the ticket draws itself.
pub(crate) fn close_button() -> Widget<'static, Message> {
    Widget::icon_button(
        KEY_CLOSE_TICKET,
        Icon::CLOSE,
        "Close ticket",
        Message::ToggleTicket,
    )
}
