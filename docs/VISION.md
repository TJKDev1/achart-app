# achart-app: vision

Status: **draft**, from the brainstorm of 2026-11-30, with design and brand decisions from
2026-12-10 in §5. Nothing here is built yet. Decisions are marked
**decided**; the rest are proposals.

## 1. What the app is

A desktop charting and trading app for **traders** (decided). It covers the features in §2, with a UI
built on a design system and its own brand.

There is no deadline, so v1 aims at close to everything in this document (decided). Work still goes in
order (§9).

The engine terms used here (node, port, edge, sink, bus, role, fuel) are defined in the engine's
[DESIGN.md](https://github.com/TJKDev1/achartengine/blob/main/docs/DESIGN.md), §4 to §8. Fuel is the
instruction budget a plugin gets per call; it stops when the budget runs out.

## 2. Feature baseline

The features v1 covers:

| Area | Features |
|---|---|
| Data | Crypto exchanges (Kraken, OKX, Bybit, Hyperliquid, Coinbase, Binance and more), Alpaca and IBKR for stocks, a local candle store, timeframe building |
| Chart | Candles with body, wick and border colours; volume; compare; log and percent scales; replay; legend; high and low of the bigger period; market-session shading |
| Indicators | MA, BB, RSI, ADX, Ichimoku, auto-anchored VWAP, visible-range volume profile, oscillators. Each has Inputs, Style and Visibility per timeframe. Study sets toggle a saved group with one click |
| Drawings | Trend line, channel, fib with every level editable, rectangle, text, brush. Templates for new drawings, visibility per timeframe |
| Scripting | A safe indicator language with an editor and AI write, fix, convert and explain |
| AI | Analysis over several timeframes, a sentiment report, warnings before macro events |
| Trading | Order ticket, TP1 and TP2, dragging orders on the chart, positions, orders, balances, history, a maximum order value, keys in the OS keyring |
| App | Home page (movers, macro calendar, favourites), watchlist, alerts, several windows restored on restart, a mode per window for charts only (TA, technical analysis) or trading (Trade), type to search, app lock, themes, onboarding, signed updates |

## 3. The app is mostly plugins

**Decided.** The app is a small host plus first-party plugins that use the engine's public plugin API,
the same one third parties use. The first-party plugins are **WASM from the start**: the app waits for
the engine's SDK instead of writing native stand-ins (decided).

```
achart-app
├── host (trusted, can't be replaced)
└── plugins/ (first-party)
    ├── shell.default          the whole UI layout
    ├── chart.candles, chart.line, chart.vrvp ...
    ├── ind.ma, ind.rsi, ind.bb, ind.ichimoku, ind.avwap ...
    ├── tool.trendline, tool.fib, tool.brush ...
    ├── src.kraken, src.okx, src.hyperliquid ...   market data
    ├── broker.kraken, broker.okx ...              trading
    ├── panel.watchlist, panel.ticket, panel.positions, panel.home ...
    ├── svc.symbol-search, svc.calendar, svc.sessions
    ├── script.chartscript     the scripting language
    └── ai.analysis, ai.sentiment
```

Trading is the `broker.*` plugins plus the ticket and positions panels. A window in TA mode has those
switched off.

Users can uninstall first-party plugins, with warnings, where practical (decided):

- Indicators, drawing tools, panels and exchanges can be removed freely.
- A plugin that others depend on, such as `script.chartscript`, shows what will break before it goes.
- The shell and the default chart series can only be replaced, because the app needs one of each.
- "Restore defaults" in the host reinstalls the bundled set.

### What the host keeps

These screens are the trust boundary. The host draws them itself, so no plugin can stand in for them.

| Screen | Contents |
|---|---|
| Permission prompt | What a plugin asks for, in plain words. On updates, only what changed |
| Order confirmation | Exchange, account, live or paper (practice money), size, value, profit or loss at TP and SL, and the plugin or script that asked |
| Plugin manager | Installed plugins, permissions, CPU and memory use, logs, disable and uninstall |
| Key entry | API keys go from host fields straight to the keyring |
| App lock, crash and safe mode | "Plugin X stopped: ran out of fuel", with restart or disable |
| Panic button | Cancel every order and stop every strategy, on a key no plugin can take |

A plugin could draw a fake confirmation inside its own panel. Two defences:

1. Host screens draw on a layer above every plugin canvas, and plugins can't draw there.
2. At setup the user picks a **trust mark**, a symbol and a colour. Every host screen shows it, and
   plugins can't read it, so a fake screen lacks it.

```
┌─ ◆ (your mark) ── Confirm order ─────────── Live money ─┐
│  Requested by   ChartScript "MA cross"  (strategy)      │
│  Exchange       Kraken Futures · main account           │
│  Buy 0.25 BTC-PERP   market   ≈ $24,180                 │
│  Stop   $94,200   −$603      Take   $99,800   +$1,207   │
│  Reward : risk   2.0 : 1                                │
│                                                         │
│           [ Cancel ]            [ Confirm  (54 s) ]     │
└─────────────────────────────────────────────────────────┘
```

Only the host may use the `color.live` colour, for the Live money label above and a marker in the window frame.

## 4. Customization levels

Each level includes the ones before it. Every level saves
as files in the workspace folder (engine ADR 0010), so anything can be shared, compared and reset.

| Level | Name | What users change | Built on |
|---|---|---|---|
| 0 | Preferences | Theme, density, language, time zone, candle colours, number formats | App settings |
| 1 | Design tokens | Every colour, font, size, radius, spacing and motion speed; themes as files; overrides per chart or panel | Theme tokens (engine #100) |
| 2 | Object settings | Inputs, Style and Visibility for every indicator, drawing and series; templates; study sets; settings per timeframe or symbol | Settings schemas (engine #96) |
| 3 | Layout | Docking, editable toolbars, windows, link groups for symbol, timeframe and crosshair, key bindings, context menus, command palette | `shell` role and the bus |
| 4 | No-code logic | Alert builder, "when X do Y" automations, conditional colours, a visual editor for the dataflow graph | The typed graph and `sink` |
| 5 | Scripting | ChartScript (§6), with hot reload and AI help; "edit as script" on built-ins | `script.chartscript` |
| 6 | Plugins | WASM plugins for chart types, tools, panels, sources and brokers | Every plugin role, with permissions |
| 7 | Shells | A whole different UI on the same plugins | `shell` role |

At every level:

- **Inspect.** Right-click a pixel to see the node, plugin, setting and theme token that drew it.
- **Reset.** Each setting has its own defaults, and safe mode starts the app without user
  customization.
- **Share.** A theme, layout, study set, script or plugin is one file or folder.

## 5. Design and brand

Minimal by default (decided). The name is **AChart** (decided), next to the engine, AChartEngine. No
trademark or domain check has been done yet. Store listings and installers can add a description:
"AChart: charting and trading".

The logo is the AC ligature in brand teal, and the default theme is AChart (decided). The
themes, tokens, logo files and title bar are specified in [DESIGN-SYSTEM.md](DESIGN-SYSTEM.md).

Direction:

- The chart takes the screen. Everything around it is neutral grey with thin dividers, raised
  surfaces stand apart by a step of grey and a border, and controls stay faint until hovered.
- The accent is neutral, near-black or near-white, so it can't be mistaken for up, down, warning
  or live (decided). Teal belongs to the logo and never to UI controls.
- Use Inter, which the engine ships, with tabular numerals for every price, and a bundled mono
  face for order books, code and logs (engine #87).
- Colours are named by role (`color.up`, `color.down`, `color.accent`, `color.text-muted`,
  `color.warning`), and a theme maps each role to a value. Scripts and plugins use the roles, so
  a theme restyles everything. `color.live` and `color.paper` belong to the host
  (DESIGN-SYSTEM §3).
- WCAG AA contrast, colour-blind-safe up and down overlays, a command palette for every action,
  compact and comfortable densities.

## 6. ChartScript

ChartScript is a new language with its own repo (decided). Its grammar uses words that users of
TradingView's Pine Script know: one run per bar, `close[1]` for the bar before, and names like `sma`,
`ema` and `crossover`. The AI's convert button moves scripts over from Pine.

Decided so far:

- Conditions read as English: `if … then … else`.
- Blocks use braces.
- `when` handles events such as crossings and fills, next to `if`.

The proposals are in the full draft in the [ChartScript repo](https://github.com/TJKDev1/chartscript). The main ones:

- A script runs once per bar and again on every tick of the open bar. `let` starts fresh on every bar,
  and `state` carries over.
- A backtest only sees what live trading would have known: other timeframes give closed bars, and
  `when` waits for the bar to close unless it says `on tick`.
- Alerts and orders only go inside `when`, and each fires at most once per bar.
- Colours are theme roles. `input` becomes the node's settings schema, `plot` an output port, and
  `bars(1d)` an edge from a resample node.
- Scripts compile to bytecode for a VM inside a WASM plugin, which gives them the sandbox and
  determinism. A language server (LSP) gives completion, hover and errors.

```
indicator "RSI signal" in pane

input length = 14 in 2..=200 "Length"
input upper  = 70 "Overbought"
input lower  = 30 "Oversold"

let r = rsi(close, length)

plot(r, "RSI", color: if r > upper then down else if r < lower then up else muted)
hline(upper, "Overbought", style: dashed)
hline(lower, "Oversold", style: dashed)

when crossover(r, lower) {
    alert("RSI back above {lower}")
}
```

### Strategies

Strategies can be ChartScript or full plugins (proposed). Both become a `strategy` node that sends
order intents (buy and sell requests) to a broker: an exchange plugin when live, the backtest
simulator otherwise. Backtests, replay, results and safety limits then serve both.

```
strategy "MA cross" on chart, capital: 10_000, fees: 0.05%

input fast = 20
input slow = 50
let f = ema(close, fast)
let s = ema(close, slow)
let stop_dist = atr(14) * 2

when crossover(f, s) {
    enter(long, size: 25%, stop: stop_dist, take: 3R)
}
when crossunder(f, s) {
    exit(long)
}
```

| | ChartScript strategy | Plugin strategy |
|---|---|---|
| For | Rules on indicators | Machine learning, portfolios, outside data |
| Default | Backtest and paper only | What its manifest declares |

To trade live, a script needs what a plugin that declares `orders: live` needs: an opt-in for that
script, host confirmations and the host's maximum order value.

## 7. Marketplace

Not decided. The plugin manifest should be designed for one now, because changing it later is costly.

1. Install from a file or URL: themes, layouts, scripts, plugins.
2. A free community index: a git repository of manifests. Submissions come by pull request, packages
   are signed, builds are reproducible, and every update shows its permission changes.
3. A verified tier: plugins asking for `orders: live`, `secrets` or wide `net` get reviewed by hand
   and can be switched off remotely.
4. Paid listings, if ever, which bring payments, refunds and possibly financial regulation.

## 8. What the engine needs first

Open issues on the engine (TJKDev1/achartengine):

| Issue | For |
|---|---|
| #95 Rust plugin SDK | Every first-party plugin |
| #96 Settings schemas and generated forms | Level 2, every settings window |
| #97 Long-lived network connections | Live exchange data and trading |
| #98 Versioned service contracts | Plugins that use each other, uninstall warnings |
| #99 AI service behind a permission | The AI features |
| #100 Theme tokens | Levels 1 and up, the brand |
| #19 Strategy and backtest broker | Its order intents must suit ChartScript strategies too |

## 9. Order of work

Proposed order. Each step ends in a build someone can use:

1. Host and charting
2. Indicators, drawings and ChartScript
3. Data sources
4. Trading
5. AI
6. Marketplace stage 1

Until the SDK exists, app work goes into the host, the design system, the brand and the ChartScript
grammar.
