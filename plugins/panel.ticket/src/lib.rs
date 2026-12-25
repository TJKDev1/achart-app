//! `panel.ticket`: the order ticket.
//!
//! [`Draft`] is what the user typed and chose. [`Sums`] is what that comes to on an account: the size,
//! the value, the fee and the cost, what the exits lose and gain, what is left of the stops after a
//! sale, and what is wrong with which field. The panel shows both and asks for the order (the `ticket`
//! module). It asks only for what the user has seen, once for a press, and the broker checks each order
//! itself. No key and no address goes through it, and it reads no network and no store.
//!
//! A value that the broker doesn't give is missing here too. The ticket never fills one in, since the
//! user decides with it.

use achart_sdk::{Orders, Permission, Settings};

mod account;
mod cash;
mod claims;
mod draft;
mod draw;
mod form;
mod moves;
mod order;
mod parts;
mod places;
mod steps;
mod sums;
mod ticket;
mod words;

pub use claims::{Cut, Resting, cuts, sellable};
pub use draft::{Draft, Exits, Field, Kind, Side, Texts, Unit};
pub use moves::{average_range, price_move, size_move, starting_exit, starting_price};
pub use steps::Step;
pub use sums::{Exit, On, Problem, Sums, is_nothing};

/// Builds the panel, which has no settings.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the SDK's panel functions return a Result"
)]
fn order_ticket(_settings: &Settings) -> Result<ticket::Ticket, String> {
    Ok(ticket::Ticket::new())
}

achart_sdk::panel_plugin!(
    order_ticket,
    id = "panel.ticket",
    name = "Order ticket",
    // To copy a number out of a field, and to ask for an order when the user presses the button.
    permissions = [Permission::Clipboard, Permission::Orders(Orders::Paper)]
);

#[cfg(test)]
mod tests;
