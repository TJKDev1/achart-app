# achart-app: vision

Status: **draft**, from the brainstorm of 2026-11-30, with design and brand decisions from
2026-12-10 in §5 and the customization principles of 2026-12-12 in §4. The A0 skeleton is
built ([ARCHITECTURE.md](ARCHITECTURE.md)); the rest is not. Decisions are marked **decided**;
the rest are proposals.

## 1. What the app is

A desktop charting and trading app for **traders** (decided). It covers the features in §2, with a UI
built on a design system and its own brand.

There is no deadline, so v1 aims at close to everything in this document (decided). Work still goes in
order (§9).

The engine terms used here (node, port, edge, sink, bus, role, fuel) are defined in the engine's
[DESIGN.md](https://github.com/TJKDev1/achartengine/blob/main/docs/DESIGN.md), §4 to §8. Fuel is the
instruction budget a plugin gets per call; it stops when the budget runs out.

## 2. Feature list

What v1 covers, as the first-party plugins that provide it. Most rows are still plans: the Milestone
column says when each is due (§9), and only `src.sample`, `src.kraken`, the first of the
`src.<exchange>` row, `chart.candles`, `chart.volume`, `chart.line` as a plain line,
`chart.oscillator`, `ind.rsi`, `ind.ma` without its weighted average, `tool.trendline` without rays
and horizontal lines and `panel.watchlist` without custom columns exist today. The role is the
engine's plugin role (engine DESIGN §6.1).

The Levels column lists the customization levels of §4 at which a user changes that plugin.
Every plugin also follows the app's preferences, such as time zone and number format, and can
be replaced by another plugin of its role, so the column shows level 0 only where a preference
belongs to the plugin, such as candle colours, and never shows level 6.

| Plugin | Role | What it does | Milestone | Levels |
|---|---|---|---|---|
| `src.sample` | source | Made-up bars from its settings alone, for trying the app offline | A0 | 2 |
| `shell.default` | shell | The window's whole layout: Workstation, Focus, Native and Grid, toolbars, docking, the TA and Trade modes | A1 | 0, 1, 2, 3 |
| `chart.candles` | series | Candles with their own body, wick and border colours, hollow or filled | A1 | 0, 1, 2, 4 |
| `chart.line` | series | Line, area and step series, and other symbols compared on one chart in percent | A1 | 1, 2, 4 |
| `chart.oscillator` | series | A line between two levels on an axis from 0 to 100, for RSI and others like it | A2 | 1, 2, 4 |
| `chart.volume` | series | Volume bars under the price, coloured by direction | A1 | 1, 2 |
| `chart.vrvp` | series | Volume profile of the visible range, with its point of control and value area | A2 | 1, 2 |
| `ind.ma` | compute | Simple, exponential and weighted moving averages | A2 | 1, 2, 4, 5 |
| `ind.bb` | compute | Bollinger Bands | A2 | 1, 2, 4, 5 |
| `ind.rsi` | compute | RSI, whose levels `chart.oscillator` draws | A2 | 1, 2, 4, 5 |
| `ind.adx` | compute | ADX with the directional lines | A2 | 1, 2, 4, 5 |
| `ind.ichimoku` | compute | The Ichimoku cloud | A2 | 1, 2, 4, 5 |
| `ind.avwap` | compute | VWAP anchored where the user clicks, or anchored by itself at a session or swing | A2 | 1, 2, 4, 5 |
| `ind.oscillators` | compute | MACD, stochastic and the other common oscillators | A2 | 1, 2, 4, 5 |
| `ind.period-range` | compute | The high and low of the day, week or month on a smaller timeframe | A2 | 1, 2, 4, 5 |
| `svc.sessions` | service | Market sessions and their opening hours, for shading on the chart | A2 | 1, 2 |
| `tool.trendline` | tool | Trend lines, rays and horizontal lines | A2 | 1, 2, 3 |
| `tool.channel` | tool | Parallel channels | A2 | 1, 2, 3 |
| `tool.fib` | tool | Fibonacci retracement and extension, every level editable | A2 | 1, 2, 3 |
| `tool.rectangle` | tool | Rectangles for zones | A2 | 1, 2, 3 |
| `tool.text` | tool | Notes on the chart | A2 | 1, 2, 3 |
| `tool.brush` | tool | Freehand drawing | A2 | 1, 2, 3 |
| `panel.replay` | panel | Replay: play the bars back from a chosen time, at a chosen speed | A2 | 1, 2, 3 |
| `script.chartscript` | compute, strategy | ChartScript (§6) with its editor, hot reload and "edit as script" for built-ins | A2 | 2, 5 |
| `src.<exchange>` | source | Live and historical bars from each crypto exchange, such as Kraken, OKX, Bybit, Hyperliquid, Coinbase and Binance, and stocks from Alpaca and IBKR | A3 | 2 |
| `svc.candle-store` | service | A local store of fetched bars, so charts open without fetching again | A3 | 2 |
| `svc.calendar` | service | The macro calendar | A3 | 2 |
| `panel.watchlist` | panel | Symbol lists with price, change and custom columns | A3 | 1, 2, 3 |
| `panel.alerts` | panel | Alerts on price, drawings and indicators, and the "when X do Y" builder | A3 | 1, 2, 3, 4 |
| `panel.home` | panel | The home page: movers, the macro calendar and favourites | A3 | 1, 2, 3 |
| `broker.paper` | broker | Orders, positions and balances with practice money, filled at a source's live prices. Live orders are the app's own (§3) | A4 | 2 |
| `panel.ticket` | panel | The order ticket, with stop loss, TP1 and TP2 | A4 | 1, 2, 3 |
| `panel.positions` | panel | Positions, open orders, balances and history; orders drag on the chart | A4 | 1, 2, 3 |
| `ai.analysis` | compute | Analysis over several timeframes, and help writing, fixing, converting and explaining scripts | A5 | 2 |
| `ai.sentiment` | compute | A sentiment report for a symbol | A5 | 2 |
| `ai.events` | service | A warning before macro events that may move a position | A5 | 2 |
| `panel.gallery` | panel | Finding and installing shared themes, presets, layouts, scripts and plugins | A6 | 1, 2, 3 |

Indicators, drawings and series also get templates, study sets that switch a saved group on
with one click, and visibility per timeframe. These come from the layered settings of §4, so
each plugin declares them instead of building them.

The host provides the rest: the command palette (engine ADR 0075: drawn by `achart-desktop` via
`achart-palette` on its own layer, searching every source's catalog in `@`, fed by plugins through
`palette.search` and `palette.ask`, and extended with AChart's `Intents` for alerts at a price,
ratios and definitions), the trust screens (§3), several windows restored on restart with a
TA or Trade mode each, app lock, the trust mark, keys in the OS keyring, a maximum order value,
live trading, onboarding and signed updates.

## 3. The app is mostly plugins

**Decided.** The app is a small host plus first-party plugins that use the engine's public plugin API,
the same one third parties use. The first-party plugins are **WASM from the start**: the app waits for
the engine's SDK instead of writing native stand-ins (decided).

```
achart-app
├── host (trusted, can't be replaced)
│   └── live trading       a module for each exchange: Kraken, OKX ...
└── plugins/ (first-party)
    ├── shell.default          the whole UI layout
    ├── chart.candles, chart.line, chart.vrvp ...
    ├── ind.ma, ind.rsi, ind.bb, ind.ichimoku, ind.avwap ...
    ├── tool.trendline, tool.fib, tool.brush ...
    ├── src.kraken, src.okx, src.hyperliquid ...   market data
    ├── broker.paper                               practice trading
    ├── panel.watchlist, panel.ticket, panel.positions, panel.home ...
    ├── svc.calendar, svc.sessions
    ├── script.chartscript     the scripting language
    └── ai.analysis, ai.sentiment
```

Trading is the ticket and positions panels, with `broker.paper` for practice money and the app itself
for real money. A window in TA mode has them switched off.

**Live trading is part of the app** (decided, [ADR 0007](adr/0007-live-trading-is-part-of-the-app.md)).
Each exchange is a module of the host's own code, which builds, signs and sends the orders. It is
listed with the plugins and can be switched off there. The paper broker, the ticket, the positions
panel, strategies and price sources stay plugins, which can ask for an order and never send one. The
cost is that an exchange for live trading can only be added in the app's own code, with a release,
and that it is switched off rather than removed.

Users can uninstall first-party plugins, with warnings, where practical (decided):

- Indicators, drawing tools, panels, price sources and the paper broker can be removed freely.
- A plugin that others depend on, such as `script.chartscript`, shows what will break before it goes.
- The shell and the default chart series are **required**, but can be removed too, once the user
  types their name under a warning of what stops working. Without the shell a window has only the
  host's bar, and without the series a chart draws no bars. A mark in the status bar stays while
  a required plugin is removed.
- Restore brings back one plugin, with the work that used it, and "Restore defaults" the bundled
  set. The setting Confirm removals says which other removals ask first: Always, By risk or
  Required only.

### What the host keeps

These screens are the trust boundary. The host draws them itself, so no plugin can stand in for them.

| Screen | Contents |
|---|---|
| Permission prompt | What a plugin asks for, in plain words. On updates, only what changed |
| Order confirmation | Exchange, account, live or paper (practice money), size, value, profit or loss at TP and SL, and the plugin or script that asked |
| Plugin manager | Installed plugins, permissions, CPU and memory use, logs, disable and uninstall |
| Key entry | API keys go from host fields straight to the keyring |
| App lock, crash and safe mode | "Plugin X stopped: ran out of fuel", with restart or disable |
| Panic button | "Cancel all" cancels every order but the stop-losses and stops every strategy, on a key no plugin can take and with the app locked too. "Stops too" then cancels the rest |
| Command palette | Search commands, symbols across every source's catalog, settings, workspaces and plugin providers, run plans, and open trust reviews without plugins seeing typed text (engine ADR 0075) |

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
| 1 | Design tokens | Every colour, font, size, radius, spacing and motion speed; themes as files; overrides per chart or panel | Theme tokens and layers (engine ADRs 0039 and 0060) |
| 2 | Object settings | Inputs, Style and Visibility for every indicator, drawing and series; templates; study sets; settings per timeframe or symbol | Settings schemas (engine ADR 0040), layered by engine #267 |
| 3 | Layout | Docking, editable toolbars, windows, link groups for symbol, timeframe and crosshair, key bindings (including the command palette's), context menus | `shell` role, keymap and the bus |
| 4 | No-code logic | Alert builder, "when X do Y" automations, conditional colours, a visual editor for the dataflow graph | The typed graph and `sink` |
| 5 | Scripting | ChartScript (§6), with hot reload and AI help; "edit as script" on built-ins | `script.chartscript` |
| 6 | Plugins | WASM plugins for chart types, tools, panels, sources and paper brokers | Every plugin role, with permissions |
| 7 | Shells | A whole different UI on the same plugins; shells open and place the command palette (call 33) without drawing it | `shell` role |

At every level:

- **Inspect.** Right-click a pixel to see the node, plugin, setting and theme token that drew it.
- **Reset.** Each setting has its own defaults, and safe mode starts the app without user
  customization.
- **Share.** A theme, layout, study set, script or plugin is one file or folder.

### Principles

**Decided.** Every first-party plugin meets these, and DESIGN-SYSTEM §5 turns them into a
checklist.

**One mechanism.** Customization comes from the engine's layered settings
(TJKDev1/achartengine#267), the same stack of layers themes use (engine ADR 0060). A plugin
declares its settings, tokens, presets and commands, and the engine and host do the layering,
the forms, the reset and the sharing. A plugin that builds its own settings store or share
format is a bug.

**Good defaults, depth on demand.** A user who never opens a setting gets a good app. The one or
two things people change most come first, and the rest waits in the full page or the advanced
view.

**Shared things are data.** A theme, preset, layout, study set or whole setup is a file of
values. It never installs a plugin, runs code, carries a broker ID (NEUTRALITY.md) or touches
the trust screens. Importing one shows a preview of what it changes and what it needs first,
and can be undone.

**Settings carry versions.** Each plugin's settings have a schema version, and an update
migrates the old values. When a plugin breaks its settings on purpose, everything that still
fits carries over, each setting that no longer fits resets on its own, the user is told what
was reset, and the original file stays as it was.

**One share format.** Every kind of shared file uses the same readable format, with a header
that names its kind, author, version and the plugins it needs.

## 5. Design and brand

Minimal by default (decided). The name is **AChart** (decided), next to the engine, AChartEngine. No
trademark or domain check has been done yet. Store listings and installers can add a description:
"AChart: charting and trading".

The logo is the AC ligature in brand teal, and the default theme is AChart (decided). The
themes, tokens, logo files and title bar are specified in [DESIGN-SYSTEM.md](DESIGN-SYSTEM.md).

Direction:

- The chart takes the screen. Everything around it is neutral grey with thin dividers, floating
  panels stand apart by their surface, a soft shadow and a faint edge, and controls stay faint until
  hovered.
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

```chartscript
chartscript 1
indicator "RSI signal" in pane

input length = 14 from 2 to 200 "Length"
input upper  = 70 from 50 to 100 "Overbought"
input lower  = 30 from 0 to 50 "Oversold"

let r = rsi(close, length)

plot(r, "RSI", color: if r > upper then down else if r < lower then up else muted)
hline(upper, "Overbought", dash: dashed)
hline(lower, "Oversold", dash: dashed)

when crossover(r, lower) {
    alert("RSI back above {lower}")
}
```

### Strategies

Strategies can be ChartScript or full plugins (proposed). Both become a `strategy` node that sends
order intents (buy and sell requests) to a broker: the app's own when live, a paper broker or the
backtest simulator otherwise. Backtests, replay, results and safety limits then serve both.

```chartscript
chartscript 1
strategy "MA cross" on chart, capital: 10_000, fees: 0.05%, slippage: 0.02%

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

Decided 2026-12-12. The marketplace is an index of plugins and of the share files from §4. It
lists them but never owns them: anything it lists can also be installed from a file or URL.

People browse, preview and install inside the app. A theme, preset or layout can be tried on live
and undone before it is installed.

### Two kinds of item

| | Data | Code |
|---|---|---|
| Items | Themes, presets, layouts, study sets, setups | WASM plugins, ChartScript scripts |
| Runs code | Never | Yes |
| Review | Format and content checks | Signed, and built reproducibly from public source |
| Updates | Apply straight away | Show permission changes first (engine ADR 0059) |

Plugins asking for `orders: live`, `secrets` or wide `net` are in the verified tier: reviewed by
hand before they are listed, and again whenever an update changes those permissions. A plugin that
steals exchange keys or places orders would do more harm than anything else in the marketplace,
so this split comes first.

### Stages

1. **Files and URLs.** Install a package or share file someone sent you.
2. **Community index** (A6). A git repository of manifests that takes submissions by pull request.
   CI builds a static catalogue that the app downloads. No server, no accounts.
3. **Verified tier and revocation.** The index publishes a list of revoked packages. Revoking only
   switches a package off, never changes it, and the app always says why.
4. **Accounts**, for the official launch: publishing from the app, ratings and reviews, settings
   sync. The ranking formula is public, and nobody can pay for a place in it (NEUTRALITY rule 8).
5. **Paid items**, after accounts. They bring payments, refunds, tax, and in some countries
   financial rules for selling strategies or signals. Until then a listing may link to the
   author's own sales or sponsor page, and achart handles no money.

The project will need funding one day, and paid items are one way to get it. That is still open.

### What has to be right now

The formats outlive every stage, so they are fixed before any outside plugin exists:

- Every package and share file names its kind (data or code), author, version, licence and content
  hash.
- An author is a signing key. Accounts will be linked to keys, not replace them, so packages signed
  before accounts existed still verify.
- Prices and terms belong to the listing in the index, not to the package, so paid items need no
  format change.

Engine #130 (signatures, versions, dependencies) and #267 (the share format) carry this.

## 8. What the engine needs first

The engine has the plugin SDK, settings schemas, live network connections, service contracts and
theme tokens, and engine ADR 0023 moved the desktop host into the engine as `achart-desktop`.
The app waits on these open engine issues (TJKDev1/achartengine) today:

| Issue | For |
|---|---|
| #267 Layered plugin settings, presets and sharing | §4's principles, the settings UI and shared files (#15, #16, #17) |
| #252 Theme layers, knobs and derived tokens, and #257 the desktop's theme stack | AChart's themes and overlays (#7) |
| #256 Plugin theme tokens | A plugin's own tokens (DESIGN-SYSTEM §5) |
| #269 The shell role, #268 the panel role and widgets, #60 layouts | `shell.default` and every panel (#18) |
| #270 A series renderer role | `chart.candles` and the other series (#19) |
| #273 Sources that list and search what they can load | The source and symbol picker (#1) |
| #251 and #59 Installing plugins and keeping grants | The permission prompt and plugin manager (#21) |
| #243, #276 and #278 Saving windows and layouts, saving at last close, a revision counter | Open, save and recent workspaces (#20) |
| #61 Settings, themes and keybindings | Level 3 and the settings screens |
| #231 to #234 HTTP, WebSocket and server-sent events backends, and the keychain | Live data (A3) and trading (A4) |
| #271 A window icon | The app icon (#22) |
| #260 to #264 Developer tools | Plugin developer mode (#9) |
| #99 An AI service behind a permission | The AI plugins (A5) |
| #130 Plugin signatures, versions and dependencies | The marketplace (A6) and uninstall warnings |
| #87 Fonts the app brings | The mono face and scripts Inter lacks |

## 9. Order of work

Each milestone ends in a build someone can use. The issues for each are in the
[milestones](https://github.com/TJKDev1/achart-app/milestones).

| Milestone | What it adds |
|---|---|
| A0 Skeleton | The workspace on the engine, the `achart` binary with one chart, the first plugin and its build, CI, and these docs |
| A1 Host and charting | The shell, chart series, themes, settings, layouts and workspaces as the user sees them, the trust screens, the symbol picker and the plugin developer mode |
| A2 Indicators, drawings and ChartScript | The first-party indicators and drawing tools, a menu to add them, and `script.chartscript` |
| A3 Data sources | Exchange source plugins with live data |
| A4 Trading | The paper broker, the order ticket, positions and order confirmation, then live orders on a first exchange |
| A5 AI | AI analysis behind a permission |
| A6 Marketplace | Installing from files and URLs, and the community index (§7 stages 1 and 2) |
| Release | Installers, signing and updates |
