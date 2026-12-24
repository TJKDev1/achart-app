//! `broker.paper`: a broker that fills orders on paper, at the prices of a live source.
//!
//! Its account knows what it holds, which orders rest, and when one fills (engine ADR 0105). That
//! part calls nothing of the engine's. The node around it hands [`Account::step`] what one update
//! brought, and writes the [`Answer`]s, the [`OpenOrder`]s and the [`Standing`] to its outputs, once
//! they are saved.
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
//! use it, but for an order by hand (see [below](#by-hand-first)). The cash and the coins are
//! therefore never below 0. What is held under the market's smallest order can't be sold until more
//! is bought.
//!
//! The steps and the smallest order come from the source, and a new account waits for them. A saved
//! one keeps those it began with, also when the exchange changes them later. An order can then be
//! finer than the market allows, which does no harm on paper.
//!
//! # Its market
//!
//! An account trades one market, and bars don't say which one they are of. A source that says it, as
//! `src.kraken` does in its second output, is checked before each price. If it is another one than
//! the account's, as after a wrong connection, the account takes no price and no new order, and the
//! log says so. What rests stays as it is, and a cancel still works. A price counts again once the
//! source has the right market, as after a gap. With a source that doesn't say it, nobody can tell.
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
//! older than one seen before is never one after an order. After a restart the account may not know
//! the newest bars it saw, so for an order by hand no bar counts that opened before its row arrived.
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
//! # Starting over
//!
//! A strategy that starts over ends its buys that rest. Its stops and its other sales stay, since they
//! guard what is held. When the broker itself starts over, as after a restart, a new wire or an update
//! that failed, its inputs begin with a reset too, but that says nothing of the strategy, so no order
//! ends. If both start over in one step, nobody can tell, and all of them stay.
//!
//! # Stops
//!
//! A position loses a stop only by a cancel, a fill, the stop's own `until` or a sale of what it
//! covers (engine ADR 0105):
//!
//! - A row that moves a stop and has no `until` keeps the lifetime of the old one. A new order in
//!   any other place lives for one bar without one, as does one at the market.
//! - A row that replaces an order is refused as late if its `until` has passed, its own or the one
//!   it takes over from a stop, so the old order stays. A new order like that ends as expired. An
//!   `until` names the last bar an order rests in by the time that opened. A strategy's row goes by
//!   the bar it comes with, and one by hand by the bar shown, whatever the clock says. Only after a
//!   gap, while it isn't known which bar is on, does the time of the row count.
//! - A sale that ended only because its time was over can still be replaced by a row that was decided
//!   on before: a strategy's that is dated no later than the last bar the sale could fill in, or one
//!   by hand from before that bar ended. The new one counts as any other: it lives one bar without an
//!   `until`, or is refused if the old one had one, and it gets only coins that no other order
//!   claims. It is as old as the sale it replaces. So a stop never comes back beside its successor,
//!   nor for another position. A buy whose time is over, and any order that filled, was cancelled or
//!   was replaced, has ended for good. The newest 30 such sales are kept.
//! - A cancel of an order whose time is over does nothing, so a row can still move a stop then.
//! - A sale placed at the market sets aside the orders that claim what it needs, and once it filled
//!   they are cut down to what is held. Those of the input that sold go first, then those of the
//!   other. Of each input the ones without a stop price go before its stops, and the newest go
//!   first. One that replaced another is as old as that one.
//! - What was set aside comes back at the next closing price once it has its coins beside the sales
//!   at the market that still wait, as when one of them is cancelled or gets smaller. The one that
//!   would be cut last comes first. Until then a row can replace it by an order as large as it was.
//!   For more, that needs coins that none of those sales counts on.
//! - An order claims nothing in a bar that is past its `until`, also for the rows and the fills
//!   that come before its end is told.
//!
//! A purchase never makes a sale that rests smaller. What is left under the market's smallest order
//! can't have a stop.
//!
//! # Targets
//!
//! What an order with a `take_profit` buys gets a target, a limit order that rests until it is
//! cancelled (engine ADR 0105). A stop and its target would sell the same coins, so they are one
//! claim, as large as the larger of the two:
//!
//! - What one of them sells comes off the other, which ends once nothing is left for it.
//! - They are cut, set aside and taken back together. A claim with a stop goes after one without.
//!   Only what a target has beyond a sale beside it that waits for the same price gives way alone.
//! - If one bar reaches both, the stop sells. A stop with a limit that is reached and can't sell yet
//!   keeps the target out of the rest of that bar, but for closing prices that arrive later.
//! - A row that places or moves a stop can have a `take_profit` too. It moves the target beside the
//!   stop, or makes one that lives as long as the stop. The price must not be there yet.
//! - At most one stop and one target rest on a claim. A limit order in the place of a stop is none of
//!   them, and shares the claim all the same.
//! - A row that moves one of them was decided on at its time. If the other sold since then, the moved
//!   one gets no more than both would still sell. The account knows its last 20 such sales. A row that
//!   could be from before an older one gets no more than what the order it names has left.
//!
//! The market says how many of a stop and a target an order may carry, and one with more is refused
//! as invalid. That is 1 on Kraken, where an order has room for one, and 2 if the source doesn't say
//! it. A stop with a `take_profit` counts as both.
//!
//! # Which goes first
//!
//! At each price the orders by hand trade before those of a strategy, whichever came first (engine ADR
//! 0105). Of each of the two the sales at the market and for one bar go first, then the others in the
//! order they came, and targets last. One that took the place of another came when its own row did.
//! Between orders by hand and a strategy's more holds:
//!
//! - A strategy's sale at the market or for one bar claims nothing against an order by hand while it
//!   waits for its price. When it trades, it sells what orders by hand leave, or ends if that is
//!   nothing. A sale by hand at the market sets aside one that is for one bar.
//! - Nor does a strategy's stop that was reached and waits, against a sale by hand at the market.
//! - A sale of a strategy neither sets aside nor cuts an order by hand, nor keeps one set aside that a
//!   sale by hand did.
//! - A strategy's buy that waits keeps the cash it claims, also against one by hand.
//!
//! # What an answer says
//!
//! That the time of an order is over goes before any other reason it ends for. Every order that can
//! only sell says that it closes, and so does a refused replacement of one. The stop and the target
//! of an order name that order by its time, and so does everything that takes their places. A stop placed alone has
//! its own time there, also when it is refused.
//!
//! An order that no account took in, since there is none yet or the prices are another market's, is
//! refused by the node alone. Such a refusal isn't saved: nothing came of the order, so after a
//! restart it is only one that nobody knows.
//!
//! The coins that are free are those that none of the open orders is there to sell, whether or not
//! an order by hand could still have them.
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
//! they sell at the market, so the user can always get out. A buy with a stop and a target counts as
//! the two it leaves. With that a saved account stays under the 64 KiB the store takes in one call.
//!
//! An input can use 200 names at one time, and the next row of that time is refused, also one that
//! sells. The stops and targets that its orders leave have names of that time too. So a strategy that
//! places 67 buys with both in one bar can send nothing more in that bar once they filled, not even a
//! sale of everything. A cancel is always taken in.
//!
//! # Saving
//!
//! A [`Ledger`] is the account with the history of its orders: every fill, end and refusal. It gives
//! an answer out only once it is stored. The store has the account and the newest part of the
//! history in one value, and the older parts in pages of 128 orders that are never changed, so a
//! history of any length is read page by page. Each value begins with a version and a checksum. One
//! that is damaged, from another version, of another market or with another id gives an error and no
//! account, so nothing writes over it. In a full store the oldest page gives way to the account.
//!
//! What was saved goes on as after a gap: the price from before counts as seen.
//!
//! The value of an account also says what it is ([`Title`]): its id, its market and the currency of its
//! cash, and what it started with. So accounts can be found and put together by what is saved, without
//! their keys. The id isn't a name, so nothing here changes when the user calls the account something
//! else.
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
//! | Sales | Can go below 0, unless `closes` is set | Cut down to what is held |
//! | Fee and slippage | None | Both |
//! | By hand before a strategy | Only the sales at the market and for one bar | Every order |
//! | A row that moves an order, from before more sales beside others than the last 20 | Counts what was sold since | Gets no more than the order has left |
//! | Many orders at once | No limit | See "Limits" |
//! | A row dated before the last one | Taken in, as history | Refused |

mod account;
mod amounts;
mod keeper;
mod ledger;
mod node;
mod orders;
mod prices;
mod settings;
mod store;
mod tables;

use achart_sdk::Settings;

use crate::node::Paper;
use crate::store::HostStore;

pub use account::{Account, Answer, OpenOrder, Reason, Standing, Step};
pub use amounts::{Costs, Market};
pub use ledger::{Ledger, News, Save, Title, Unreadable, read_page};
pub use orders::{Name, Row};
pub use prices::{Bar, Prices};

/// Nanoseconds since 1970, as the engine counts time.
pub type Time = i64;

/// The `until` of an order that rests until it fills or is cancelled.
pub const UNTIL_CANCELLED: Time = Time::MAX;

/// The broker the settings describe.
///
/// # Errors
///
/// A message naming the setting that is wrong.
fn paper_broker(settings: &Settings) -> Result<Paper<HostStore>, String> {
    settings::wanted(settings).map(|wanted| Paper::new(wanted, HostStore))
}

achart_sdk::compute_plugin!(
    paper_broker,
    id = "broker.paper",
    name = "Paper broker",
    settings = settings::SETTINGS,
    permissions = [
        achart_sdk::Permission::Orders(achart_sdk::Orders::Paper),
        // For the account.
        achart_sdk::Permission::Storage,
    ],
);
