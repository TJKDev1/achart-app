//! `panel.ticket`: the order ticket. So far it is what the ticket works out, without a look (#201).
//!
//! [`Draft`] is what the user typed and chose. [`Sums`] is what that comes to on an account: the size,
//! the value, the fee and the cost, what the exits lose and gain, what is left of the stops after a
//! sale, and what is wrong with which field. Nothing here sends an order, and the broker checks each
//! one itself.
//!
//! A value that the broker doesn't give is missing here too. The ticket never fills one in, since the
//! user decides with it.

mod cash;
mod claims;
mod draft;
mod moves;
mod steps;
mod sums;

pub use claims::{Cut, Resting, cuts, sellable};
pub use draft::{Draft, Exits, Field, Kind, Side, Texts, Unit};
pub use moves::{average_range, price_move, size_move, starting_exit, starting_price};
pub use steps::Step;
pub use sums::{Exit, On, Problem, Sums, is_nothing};

#[cfg(test)]
mod tests;
