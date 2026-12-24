//! `broker.paper`: a broker that fills orders on paper, at the prices of a live source.
//!
//! This is its account: what it holds, which orders rest, and when one fills (engine ADR 0105). It
//! calls nothing of the engine's. The node around it (#199) hands [`Account::step`] what one update
//! brought, and writes the [`Answer`]s, the [`OpenOrder`]s and the [`Standing`] to its outputs.
//!
//! # A step
//!
//! A step takes in the strategy's rows, then the prices, then the rows by hand. So an order a
//! strategy decided on at a bar's close fills at the open of the next bar, as in engine ADR 0049,
//! and an order by hand never fills at a price from the step that brought it.
//!
//! # Amounts
//!
//! A price is a whole number of the market's price steps, a size a whole number of its size steps,
//! and cash a whole number of price step times size step. So a price times a size is exact, and no
//! sum drifts however long the account runs. Only a fee and slippage round, always against the
//! user. A price between two steps, as from a source with more decimals than its market, rounds up
//! for a buy and down for a sale. A size rounds down.
//!
//! What a resting buy may cost and what a resting sale may sell is claimed, and no other order can
//! use it. The cash and the coins are therefore never below 0. What is held under the market's
//! smallest order can't be sold until more is bought.
//!
//! An order fills whole. Only a buy that got a worse price than it counted with can lack cash. It is
//! then cut down to what the cash pays for, and the rest ends. So there is no order here that filled
//! in part and rests, as there is at a real exchange, and an order's stop never grows.
//!
//! # Prices
//!
//! An order fills by the table of engine ADR 0049 in the bars after the one it was placed in. In
//! the bar it was placed in, and after a gap, a reset or a revise of the bars, it fills only at a
//! closing price that arrives in a later step, since that bar's high and low may be older.
//!
//! # What differs from the engine's `BacktestBroker`
//!
//! | | `BacktestBroker` | This account |
//! |---|---|---|
//! | Bars | Worked out again whenever they change | Seen once, as they arrive |
//! | In the bar an order was placed in | Doesn't fill | Fills at a closing price |
//! | An order for one bar | Ends with the next bar | Ends when the bar after that arrives |
//! | A stop-limit order whose stop is reached during a bar | Rests from the next bar | Fills at that bar's later closing prices too |
//! | Cash | No limit | A buy needs it |
//! | Sales | Can go below 0 | Cut down to what is held |
//! | Fee and slippage | None | Both |
//! | Orders by hand, replacing, the stop of an order | None | As in engine ADR 0105 |
//! | A row dated before the last one | Taken in, as history | Refused |

mod account;
mod amounts;
mod orders;
mod prices;

pub use account::{Account, Answer, OpenOrder, Reason, Standing, Step};
pub use amounts::{Costs, Market};
pub use orders::{Name, Row};
pub use prices::{Bar, Prices};

/// Nanoseconds since 1970, as the engine counts time.
pub type Time = i64;

/// The `until` of an order that rests until it fills or is cancelled.
pub const UNTIL_CANCELLED: Time = Time::MAX;
