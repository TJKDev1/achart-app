# 0006: The app keeps the watchlist, and the sources quote it outside the graph

- Status: accepted
- Date: 2026-12-23
- Issue: #113

## Context

The watchlist (`panel.watchlist`, VISION §2) is the first panel the app bundles. Two things decide
how it works: where a row's price comes from, and where the list lives.

Prices may be fetched only for a symbol the user put on the list, and only while the panel is on
screen. Adding, removing and moving a symbol have to be steps of the undo history, and prices
mustn't be. The list has to outlast closing the panel, which removes its node.

A first version (#121) ran a source node for each symbol and wired it to the panel. The nodes were
in the undo history, though the user never made them, and each held a connection of its own. Kraken
limits those, so the list stopped at 20 symbols. Since then a source can quote many symbols from one
instance outside the graph, and an app can hand a panel data without an edit (engine ADR 0102). An
app can also keep state of its own in the workspace (engine ADR 0097).

## Options

For the prices:

1. **The host's quotes.** The app names the entries on show, and each source with `source.quotes`
   answers them all over one connection. A source has to provide the service.
2. **A source node for each symbol,** as in #121. It works with every source that has a catalog.
3. **The charts' sources,** as the palette's quotes read them. Free, but a symbol no chart shows has
   no price.

For the list:

1. **State of the app's in the workspace.** An undo reaches it, a save writes it, and it doesn't
   depend on the panel.
2. **The panel's store.** It outlasts the panel, but an undo doesn't reach a store, and the app
   can't read it to ask for the prices.
3. **The panel's settings.** They are undoable, but they go with the node when the panel closes.

## Decision

Option 1 in both cases.

**The list** is one for each workspace. It holds the catalog entry of each symbol, so a click opens
it on a chart, in the chart's timeframe, without asking a catalog, and the entry's id names it to
its source. The state has the app's own named fields and a version, not the engine's encoding of an
entry, which may change with the engine. A source gives most of its symbols the same timeframes, so
the list keeps each set of them once: they would be most of its size. So 400 of Kraken's pairs fit
in the 64 KiB the engine allows.

A list reads whole or not at all. One of a higher version, or one with anything in it that this app
doesn't know, shows no symbols, can't be edited and is never written over, and the start says so.
Only the app writes this state, and always whole, so a list that is damaged in part doesn't come up
in practice. Keeping the parts that don't read and writing them back between the others took more
code than the rest of the list. So a change of the layout, a new field included, raises the version.

Each symbol is on the list once, whichever source it's from, since a row shows and is named by its
symbol alone.

**The prices.** Before each step the app gives the host every symbol of the list while a window has
the panel on screen, and none otherwise, which closes the sources' connections. A panel the shell
leaves out, with its dock hidden, behind another panel or in a narrow window, isn't on screen. After
the step it hands each panel its rows as text, with the numbers formatted: the panel then shows a
price as the app does everywhere, and carries no number formatting of its own. A new price waits
until 200 ms after the last rows, since each set of rows draws the window again. An edit of the list
and a change of the active chart don't wait.

A row shows a dash without a price: when its source isn't loaded, gives no quotes, hasn't answered,
or doesn't know the symbol. While a source's connection is lost, its last prices and changes stay,
muted, so the columns don't move. What became of the connection stands in the panel's heading, at
every width, in the status bar's word for it: "Watchlist · Reconnecting" if every price is old, and
"Watchlist · 2 reconnecting" if only some are, since the rows of another source go on as before. In
the rows the word is wider than a change, so it would cost every row its change or its quote
currency.

**The changes** are what the source gives. Kraken's are over exactly the last 24 hours, and the
panel's title says so. The chart's readout measures from the close of the bar 24 hours or more
before its last, so the two numbers differ, and the readout names its own period beside the change.

`src.sample` gives no quotes. A source with quotes must have a catalog, and the sample has none, so
its symbol can't be listed.

**Kraken's decimals.** Engine ADR 0102 expects a pair's decimals from Kraken's `instrument` channel.
That answer holds every pair, about 570 KiB for each connection. Kraken also writes each price of a
ticker with all its decimals, such as `49500.0`, and on 23 December 2026 the two agreed for all
1,341 pairs online. So `src.kraken` counts the decimals in the price itself.

**The panel's messages.** A clicked symbol goes on `symbol.1` with no link group, which means the
active chart. The app opens it there and on the charts linked to it. Edits go on `watchlist.edit.1`.

**Adding a symbol.** The approved design of the Workstation layout shows only rows, with no way to
add one. The shell shows the buttons of a docked panel, Add and Close, while the pointer is over its
heading. A row's menu, the palette and an empty list offer to add one too.

## Consequences

- A symbol costs no node and no connection, and prices never touch the graph, the undo history or
  the workspace file.
- A symbol from a source without `source.quotes` shows a dash, also while a chart draws its prices.
- The host quotes 500 symbols of a source. A longer list shows a dash for the rest.
- "Toggle panels" hides the dock and leaves the panel open, and its prices stop until it shows
  again. The watchlist's own command then asks the bundled shell to bring the panel forward
  (`show-panel.` and the plugin's id), which is no undo step, as "Toggle panels" is none. In a
  window with no room for the dock the shell refuses, and the app only says "Window too narrow".
  Another shell may not know the command, so there it opens a closed panel and can't bring one
  forward.
- The app and the panel share the layout of the rows, which the engine doesn't check. The panel's
  `rows.rs` documents it, and a layout an older reader can't read gets another name.
- The same symbol from two sources can't be listed twice.
- The list can't be exported or imported yet.
