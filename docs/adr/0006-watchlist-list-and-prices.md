# 0006: The app keeps the watchlist, and one source for each symbol brings its prices

- Status: accepted
- Date: 2026-12-22
- Issue: #113

## Context

The watchlist (`panel.watchlist`, VISION §2) is the first panel the app bundles. Two things
decide how it works: where a row's price comes from, and where the list lives.

A panel is a graph node that takes prices on input ports (engine ADR 0063). A node's ports are
fixed when it is built, and it waits while a port has no wire. Prices may be fetched only for a
symbol the user put on the list, and only while the panel is open.

What the sources offer: `src.kraken` has a node for one pair in one interval, with a WebSocket of
its own and one REST request when it starts. Kraken allows about 150 connection attempts from an
address in 10 minutes, and limits its OHLC requests by address and pair. No source, and no
contract of the engine, gives quotes for many symbols at once.

Adding and removing a symbol have to be steps of the undo history. The list has to outlast
closing the panel, which removes its node.

## Options

For the prices:

1. **A source node for each symbol,** wired to its row. Every source with a catalog works as it
   is, with its own reconnects and backoff. Each symbol costs a connection.
2. **A quotes node in `src.kraken`** that subscribes to many pairs on one socket. Cheaper, but it
   works for Kraken alone, and each other source would need its own version of it.
3. **The charts' sources,** as the palette's quotes read them. Free, but a symbol no chart shows
   has no price.

For the list:

1. **The panel's store,** which engine ADR 0063 suggests. It outlasts the panel, but an undo
   doesn't reach a store, and the app can't read it to start the sources.
2. **The panel's settings.** They are undoable, but they go with the node when the panel closes.
3. **A settings layer of the workspace** that the app writes under a key of its own. The graph
   keeps layers it doesn't read, saves them, and undoes their edits.

## Decision

Option 1 for the prices and option 3 for the list.

The list is one for each workspace and holds the catalog entry of each symbol, so a click opens
it on a chart, in the chart's timeframe, without asking a catalog. While any window shows the
panel, `watchlist::fit` keeps one source node for each symbol, which belongs to no chart or
window, and wires it to every open panel. When the last panel closes, the sources go in the same
undo step. The sample source's row reads the workspace's own sample node.

A source brings hourly bars where it can. A row shows the last close and its change from the last
close at least 24 hours before, the rule of the engine's price readout. The readout reads a
candle's open until the engine reads its close, so a row and a 1h chart can differ until then.

The wires are feedback edges. On a plain wire the panel would wait until every source had sent
its first rows, so one pair that never answers would keep every price from showing. A symbol
whose plugin isn't loaded has no port and shows a dash.

The list holds at most 50 symbols, a third of Kraken's connection limit, and each symbol once:
a row is named by its symbol on `symbol.1`.

The panel publishes a clicked symbol on `symbol.1` with no link group, which means the active
chart. The app opens it there and on the charts linked to it. `Windows::receive` skips a message
with no group, so the two don't both act on it. Add and remove go on `watchlist.edit.1`, and the
app names the active chart's symbol on `watchlist.active.1`.

## Consequences

- A symbol takes a WebSocket and a node. A quotes contract in the engine, with many symbols on
  one connection, would replace the source nodes without changing the list or the panel.
- The shell opens and closes panels by itself, without the sources. The app takes such a step
  back and makes its own with the sources in it, so one undo still walks both
  (`AChart::settle_watchlist`).
- An edit of the list builds the panel again, so it loses its scroll position.
- Hiding the dock with "Hide panels" keeps the panel open and its prices coming.
- The same symbol from two sources can't be listed twice.
