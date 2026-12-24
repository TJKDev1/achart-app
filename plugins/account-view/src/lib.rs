//! What the trading panels share: how they read an account and its market, and how they write its
//! numbers. A wrong number costs money, so there is one place to get it right.
//!
//! It is a library and no plugin of its own. A panel reads a broker's outputs with [`books::Books`],
//! gets the rest from the app as [`market::Broker`], writes with [`numbers`] and [`reason`], and draws
//! with a [`pen::Pen`]. A field with a number is read with [`typed`].

pub mod books;
pub mod market;
pub mod numbers;
pub mod pen;
pub mod reason;
pub mod typed;

#[cfg(test)]
extern crate self as achart_plugin_account_view;

#[cfg(test)]
mod tests;
