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
//! user. What a coin cost on average rounds to the nearest step of cash, and only at a buy that
//! follows a sale of a part. A price between two steps, as from a source with more decimals than
//! its market, rounds up for a buy and down for a sale. A size rounds down.
//!
//! What a resting buy may cost and what a resting sale may sell is claimed, and no other order can
//! use it. The cash and the coins are therefore never below 0. What is held under the market's
//! smallest order can't be sold until more is bought.
//!
//! An order fills whole. Only a buy that got a worse price than it counted with can lack cash. It
//! is then cut down to what the cash pays for, and the rest ends. So there is no order here that
//! filled in part and rests, as there is at a real exchange, and an order's stop never grows.
//!
//! # Prices
//!
//! An order fills by the table of engine ADR 0049 in the bars after the one it was placed in. In
//! the bar it was placed in, and after a gap, a reset or a revise of the bars, it fills only at a
//! closing price that arrives in a later step, since that bar's high and low may be older. A bar
//! older than one seen before is never one after an order.
//!
//! An order for one bar lives by the bars that are shown, also after a jump back to an older one:
//! it ends when the second new bar after its own arrives. Its own is the one shown at its placing,
//! or the one a strategy decided on if that is later. For one placed after a gap, before a price
//! arrives, the first bar after the gap is the one shown. A new bar that a jump goes on at counts too,
//! though the order can use only its closing price, so a source that jumps at every bar doesn't
//! keep it resting. A bar without a price the order needs never counts.
//!
//! The stop-limit order is where this differs from ADR 0049 itself. There, one whose stop is
//! reached inside a bar and whose limit doesn't allow that price rests from the next bar. Here it
//! also fills at that bar's later closing prices, which are known to come after the stop.
//!
//! # Names
//!
//! A row with a name that was used is skipped without an answer (engine ADR 0049), since an answer
//! would be read as one about the first order. A replacement has the id of the order it replaces
//! and the time of its own row, so a strategy can replace an order once a bar.
//!
//! A row dated before the last one of its input is refused, unless an order of that name rests. The
//! names of ended orders from before that aren't kept, so such an answer can be about one of them.
//!
//! # Limits
//!
//! At most 200 orders rest besides replacements of them, 50 more if they sell, and 50 more again if
//! they sell at the market, so the user can always get out. An input can place 250 orders at one
//! time. With that a saved account stays under the 64 KiB the store takes in one call.
//!
//! # Saving
//!
//! A [`Ledger`] is the account with the history of its orders: every fill, end and refusal. It gives
//! an answer out only once it is stored. The store has the account and the newest part of the
//! history in one value, and the older parts in pages of 128 orders that are never changed, so a
//! history of any length is read page by page. Each value begins with a version and a checksum. One
//! that is damaged, from a newer version or of another market gives an error and no account, so
//! nothing writes over it. In a full store the oldest page gives way to the account.
//!
//! What was saved goes on as after a gap: the price from before counts as seen.
//!
//! # What differs from the engine's `BacktestBroker`
//!
//! | | `BacktestBroker` | This account |
//! |---|---|---|
//! | Bars | Worked out again whenever they change | Seen once, as they arrive |
//! | In the bar an order was placed in | Doesn't fill | Fills at a closing price |
//! | An order for one bar | Ends with the next bar | Ends when the bar after that arrives |
//! | A stop-limit order whose stop is reached inside a bar | Rests from the next bar | Fills at that bar's later closing prices too |
//! | Cash | No limit | A buy needs it |
//! | Sales | Can go below 0 | Cut down to what is held |
//! | Fee and slippage | None | Both |
//! | Orders by hand, replacing, the stop of an order | None | As in engine ADR 0105 |
//! | A row dated before the last one | Taken in, as history | Refused |

mod account;
mod amounts;
mod ledger;
mod orders;
mod prices;

pub use account::{Account, Answer, OpenOrder, Reason, Standing, Step};
pub use amounts::{Costs, Market};
pub use ledger::{Ledger, News, Save, Unreadable, read_page};
pub use orders::{Name, Row};
pub use prices::{Bar, Prices};

/// Nanoseconds since 1970, as the engine counts time.
pub type Time = i64;

/// The `until` of an order that rests until it fills or is cancelled.
pub const UNTIL_CANCELLED: Time = Time::MAX;
