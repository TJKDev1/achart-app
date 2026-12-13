# src.kraken

A live source of bars from [Kraken](https://www.kraken.com)'s public market data, with a catalog
of Kraken's spot pairs for the app's picker. It needs no account and no key.

## What it does

The node takes two settings: `pair`, Kraken's name for a spot pair such as `BTC/USD`, and
`interval`, one of 1, 5, 15 and 30 minutes, 1 and 4 hours, 1 day, 1 week and 15 days. It
outputs the engine's bar schema: `time`, `open`, `high`, `low`, `close` and `volume`, keyed by
`time`, when each bar opens. The volume is in the base currency.

On its first update it asks the REST [OHLC endpoint](https://docs.kraken.com/api/docs/rest-api/get-ohlc-data)
for the pair's history and opens the [WebSocket v2](https://docs.kraken.com/api/docs/websocket-v2/ohlc)
feed. It subscribes to the pair's `ohlc` channel without a snapshot, since the history already
holds those bars. Each trade updates the forming bar, which reaches the chart as an update of
its last row, and the first trade of a new interval appends the next bar.

If the feed drops, the node connects again after a wait that doubles from one second up to a
minute, less a random share of up to a quarter, and at least five seconds when Kraken closed
the connection itself, as during maintenance. Once the new subscription is taken, it asks the
REST API for the bars since its last one and fills the gap. A failed REST request is retried
with the same backoff.

A pair Kraken doesn't list fails the node with Kraken's message until the settings change. So
does a host that refuses the plugin's network access.

## History

Kraken's OHLC endpoint returns at most the 720 newest bars of an interval, and its `since`
parameter only drops older ones from that window. There is no way to page further back, so the
node has 720 bars at the start, 30 days of hourly bars or 12 hours of minute bars, and ignores
the engine's requests for older rows. A gap in the feed longer than 720 bars can't be filled
either, so the node then starts over from the newest 720.

## Prices

Kraken writes REST prices as decimal strings and WebSocket prices as JSON numbers. Each value
becomes the `f64` nearest to the decimal Kraken sent, through Rust's correctly rounded parser.
That keeps 15 significant digits exactly: Kraken's prices carry at most 10 decimals and its
volumes 8, so a value such as `167.44154039` comes through whole, and a longer one loses only
its digits past the 15th.

## The catalog

The catalog fetches Kraken's [AssetPairs](https://docs.kraken.com/api/docs/rest-api/get-tradable-asset-pairs)
list once each time the picker opens on it, about 650 KiB, and searches it locally. A query
matches a pair's v2 name (`BTC/USD`) or its v1 name (`XBT/USD`), ignoring case, spaces and the
`/`. Pairs whose name starts with the query come first, then the rest, each in alphabetical
order, so `btc` lists `BTC/EUR` before `ETH/BTC`. Every entry sets `pair` and offers every
interval, 1 hour first.

Reading the list takes 50 to 60% of the instructions the desktop host gives a plugin per update,
measured on 1,438 pairs in December 2026.

## Network and rate limits

The plugin asks for the network to `api.kraken.com` and `ws.kraken.com` and nothing else.

Kraken [limits its public REST endpoints](https://support.kraken.com/hc/en-us/articles/206548367-What-are-the-API-rate-limits-)
per IP address, and OHLC per IP address and pair; about one request a second stays within
them. A node makes one REST request when it starts and one after each reconnect, never more
than one a second. The catalog makes one request each time the picker opens.

Kraken's [WebSocket guide](https://docs.kraken.com/api/docs/guides/spot-ws-intro) allows about
150 connection attempts per IP address in 10 minutes and bans an address that goes over for
10 minutes. The backoff above makes at most 20 attempts in the first 10 minutes of an outage.
Each chart's node holds its own connection, so many charts open at once multiply both counts.

## Terms of use

The plugin uses Kraken's public market data API. Using it is subject to
[Kraken's terms of service](https://www.kraken.com/legal) for your region. The bars are for your
own display in AChart: don't redistribute them, publish them or build a product on them through
this plugin.

## Licence

MIT OR Apache-2.0, like every first-party plugin, so you can copy it into a plugin of your own.
