# src.kraken

A live source of bars from [Kraken](https://www.kraken.com)'s public market data, with a catalog
of Kraken's spot pairs for the app's picker. It needs no account and no key.

## What it does

The node takes two settings: `pair`, Kraken's name for a spot pair such as `BTC/USD` (the older
names `XBT` and `XDG` work too, as `BTC` and `DOGE`), and
`interval`, one of 1, 5, 15 and 30 minutes, 1 and 4 hours, 1 day, 1 week and 15 days. Its first
output has the engine's bar schema: `time`, `open`, `high`, `low`, `close` and `volume`, keyed by
`time`, when each bar opens. The volume is in the base currency. The second names the
[market](#the-market) and has the terms of an order there, for a broker.

On its first update it asks the REST [OHLC endpoint](https://docs.kraken.com/api/docs/rest-api/get-ohlc-data)
for the pair's history and opens the [WebSocket v2](https://docs.kraken.com/api/docs/websocket-v2/ohlc)
feed. It subscribes to the pair's `ohlc` channel without a snapshot, since the history already
holds those bars. Each trade updates the forming bar, which reaches the chart as an update of
its last row, and the first trade of a new interval appends the next bar. The feed sends nothing
for an interval without trades, where the history has a flat bar at the last close with no
volume, so the node adds the same flat bars when a trade skips intervals.

If the feed drops, the node notes its last bar and connects again after a wait that doubles
from one second up to a minute, less a random share of up to a quarter, and at least five
seconds when Kraken closed the connection itself, as during maintenance. The wait starts over
only once a subscription has held for a minute, so a feed that Kraken takes and drops at once
still backs off. Once the new subscription is taken, the node asks the REST API for the bars
since the one it noted and fills the gap, even if the new feed has sent bars by then. The
history never overwrites a bar the current feed has sent, since the feed's is newer. A failed
REST request is retried with the same backoff, and after Kraken's rate limit or throttle answer
no sooner than five seconds.

A pair Kraken doesn't list fails the node with Kraken's message until the settings change. So
does a host that refuses the plugin's network access.

A connection can go silent without ending, as after the computer slept or a router dropped it. Kraken
sends a heartbeat every second while a connection has a subscription, also for a pair that nobody
trades, so 30 seconds without any message count as a dropped feed. Nothing arrives to say so: the
node notices it because the app updates every source at each of its steps, four times a second.

The node tells the app how its connection stands whenever that changes, for the status bar:
connecting until its first connection succeeds or ends, connected while a subscription holds,
reconnecting while it waits to try again, and failed once the node stops. The report is a call
to the app, not to Kraken, so it adds no network traffic.

## History

Kraken's OHLC endpoint returns at most the 720 newest bars of an interval, and its `since`
parameter only drops older ones from that window. There is no way to page further back, so the
node has 720 bars at the start, 30 days of hourly bars or 12 hours of minute bars, and ignores
the engine's requests for older rows. A gap in the feed longer than 720 bars can't be filled
either, so the node then drops the bars before the gap and keeps the newest 720 and what the
feed has sent since.

## Prices

Kraken writes REST prices as decimal strings and WebSocket prices as JSON numbers. Each value
becomes the `f64` nearest to the decimal Kraken sent, through Rust's correctly rounded parser.
That keeps 15 significant digits exactly: Kraken's prices carry at most 11 decimals and its
volumes 8, so a value such as `167.44154039` comes through whole, and a longer one loses only
its digits past the 15th.

The REST history writes every price with all of the pair's decimals, `47942.0` for BTC/USD, so
the node counts them there and declares them on its price columns. That takes no setting and no
extra request. Volumes have 5 or 8 decimals, too many to read, so the volume column declares as
many as show a typical volume with four significant digits: none for millions of DOGE, one for
hundreds of BTC. The typical volume is the median of the first history's bars that traded. A bar
with far less volume than that can show as 0. Until the history comes, the feed's bars show as
many decimals as each value needs.

## The market

Bars don't say which market they are of, and a broker has to know the steps of its prices and sizes and
its smallest order. The node's second output has all of that in one row. The terms are from the
[AssetPairs](https://docs.kraken.com/api/docs/rest-api/get-tradable-asset-pairs) answer for the pair
alone, about 1 KiB:

| Column | From |
|---|---|
| `time` | When the node started |
| `market` | `src.kraken:` and the pair, such as `src.kraken:BTC/USD` |
| `currency` | The pair's quote, such as `USD` |
| `min_size` | `ordermin`, in the base currency |
| `min_value` | `costmin`, in the quote currency. Missing if the pair has none |
| `size_step` | The last of `lot_decimals` decimals |
| `price_step` | `tick_size`, or the last of `pair_decimals` decimals for a pair without one |

The row is there from the node's first update, with the market and the currency, so a broker never gets
a bar before it knows whose it is. The numbers are missing until the answer comes. The node asks once
each time it starts, after the history, so a chart never waits for it. A request that fails is tried
again after the same waits as the history's, for as long as the node runs, and never stops the chart. If
Kraken changes the terms, the node has the new ones once it starts again.

## Quotes

For a watchlist the plugin quotes many pairs at once (engine ADR 0102): each pair's last price and its
change since 24 hours before, from the WebSocket's
[`ticker`](https://docs.kraken.com/api/docs/websocket-v2/ticker) channel. One connection carries every
pair, and the plugin tells Kraken only of those that join or leave the list. It opens the connection
while the app shows a list, and closes it after.

Kraken writes a ticker's prices with all of the pair's decimals too, `49500.0`, so the quote's decimals
are counted there. A pair that didn't trade in 24 hours has a last price of 0, which counts as none. If
the connection ends, or brings nothing for 30 seconds as with a chart's node, the plugin connects again
after the same waits and asks for the whole list.

## The catalog

The catalog lists Kraken's pairs from the [AssetPairs](https://docs.kraken.com/api/docs/rest-api/get-tradable-asset-pairs)
answer, about 650 KiB, and searches them locally. It keeps the names, about 30 KiB, in its own
store, apart from every workspace, and answers from that copy the next time the picker opens. A
copy older than a day still answers while the catalog fetches a new list in the background. A
query
matches a pair's v2 name (`BTC/USD`) or its v1 name (`XBT/USD`), ignoring case, spaces and the
`/`. Pairs whose name starts with the query come first, then the rest, each in alphabetical
order, so `btc` lists `BTC/EUR` before `ETH/BTC`. Every entry sets `pair` and offers every
interval, 1 hour first.

Reading the full answer takes 50 to 60% of the instructions the desktop host gives a plugin per
update, measured on 1,438 pairs in December 2026, which is one more reason to keep the copy.

## Network and rate limits

The plugin asks for the network to `api.kraken.com` and `ws.kraken.com` and no other host, and
for storage, which only the catalog uses, for its copy of the pair list.

Kraken [limits its public REST endpoints](https://support.kraken.com/hc/en-us/articles/206548367-What-are-the-API-rate-limits-)
per IP address, and OHLC per IP address and pair; about one request a second stays within
them. A node makes two REST requests when it starts, for the bars and for the pair's terms, and one
after each reconnect, never more than one a second. The catalog makes one request a day at most, unless its stored copy is lost.

Kraken's [WebSocket guide](https://docs.kraken.com/api/docs/guides/spot-ws-intro) allows about
150 connection attempts per IP address in 10 minutes and bans an address that goes over for
10 minutes. The backoff above makes at most 20 attempts in the first 10 minutes of an outage.
Each chart's node holds its own connection, so many charts open at once multiply both counts. The quotes
hold one more, whatever the length of the list.

## Terms of use

The plugin uses Kraken's public market data API. Using it is subject to
[Kraken's terms of service](https://www.kraken.com/legal) for your region. The bars are for your
own display in AChart: don't redistribute them, publish them or build a product on them through
this plugin. The plugin marks its quotes as not for redistribution, so the engine stops a plugin that
receives them from sending them out.

## Licence

MIT OR Apache-2.0, like every first-party plugin, so you can copy it into a plugin of your own.
