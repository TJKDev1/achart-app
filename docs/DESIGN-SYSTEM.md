# AChart design system

Status: **draft**. It comes from the style session of 2026-12-03 and the mock rounds of
2026-12-10. Decisions are marked **decided**; the rest are proposals. [VISION.md](VISION.md) §4
and §5 set the goals this serves: every level of customization, and minimal by default.

## 1. Themes and layouts are separate

A **theme** is a file of token values: colours, type, sizes, line widths, motion. A **layout
preset** says which panels are docked, which controls auto-hide and where the toolbars sit. The
user picks one of each, so any theme works with any layout (decided). Themes are customization
level 1, layouts level 3.

Every theme except Low light and Terminal has a light and a dark set of colours, and the user
picks light, dark or the system's setting (decided).

The test for the token set: every bundled theme is a plain theme file. If a theme needs code to
look right, a token is missing. A layout never checks which theme is active. A prototype
with six themes and four layouts passed this test on 2026-12-10.

A theme file has a name, the theme it builds on, the tokens that are the same in both modes, and
a `light` and a `dark` block for colours. It lists only the tokens that differ from its base,
except that a theme which changes any colour of a mode sets all of that mode's colours (§8). This
example is shortened to four colours a mode:

```json
{
  "name": "Stone",
  "base": "graphite",
  "tokens": { "radius-panel": "10px", "candle-up-body": "none", "selected-fill": "{surface-raised}" },
  "light": { "bg": "#F5F2EC", "text": "#2A2620", "up": "#056B5D", "down": "#8A2C14" },
  "dark": { "bg": "#1D1B18", "text": "#EDE7DC", "up": "#7ED3BC", "down": "#E8805C" }
}
```

`{name}` refers to another token, so `candle-up-body` can follow `up` until a theme changes it.

The values of the first six themes, as the prototype tested them, are in
[assets/themes](../assets/themes). They pass the §8 checks, and they will move to whatever format
§9 settles.

## 2. What ships

The default is **AChart with the Workstation layout** (decided).

| Theme | What it's for | What sets it apart |
|---|---|---|
| AChart | The default and the brand's face | Graphite's structure on greys with a faint teal cast: a deep teal-black in dark mode, a cool paper in light |
| Graphite | The base every theme builds on | True neutral greys, green and red candles |
| Stone | Long sessions | Warm stone greys, jade and terracotta, hollow up candles, raised selection chips |
| Swiss | Readers of tables | White or black, near-square corners, thin rules between rows instead of boxed panels, solid black selections, mono axis labels |
| Paper | Daylight, reading, print | Off-white, ink candles: hollow up, filled down; a serif price readout; dashed and dotted lines in place of hues |
| Slate | Cool screens | Slightly cool greys, crisp borders |
| Low light | Night sessions | Warm and dim; no blue light, nothing above 60% brightness |
| Terminal | Traders used to pro terminals | Amber on black, a mono face for everything |
| Clear signal | Colour-blind users | Blue up, orange down, high contrast; safe for protanopia, deuteranopia and tritanopia |
| Eastern | China, Japan and Korea | Red up, green down |
| Share | Exported screenshots | Larger price readout, symbol watermark, no grid |
| Projector | Bright rooms, screen sharing | Extra contrast, thicker lines, larger text |

Eastern swaps `up` and `down` and changes nothing else. A plugin that looks wrong under it uses
a colour where it should use a role, so Eastern runs in the plugin checks (§8).

Four layout presets ship:

- **Workstation** (the default): drawing toolbar on the left, watchlist docked on the right.
  Traders coming from other charting apps find everything where they expect it.
- **Focus**: the chart fills the window. Controls float on it in small islands that fade after
  2 s without pointer movement, and panels slide in only when called. The chart keeps a margin
  under the islands so they never cover the newest or oldest candles.
- **Native**: chart tabs sit in the title bar, and the controls follow the operating system's
  look.
- **Grid**: a visible column grid, with the open, high, low, close and indicator values set as a
  table above the chart. It draws row rules with `list-rule`, or with `divider` when a theme
  leaves `list-rule` transparent.

Every layout shows the symbol and last price large in the chart's top-left corner. That readout
and the logo (§6) are what make a screenshot recognizable as AChart.

## 3. Tokens

Tokens are named by role. A plugin asks for `down`, never for red, and a theme decides what
`down` looks like. Everything a theme leaves out comes from its base, and in the end from
Graphite.

### Colour

| Group | Tokens |
|---|---|
| Surfaces | `bg` (behind the chart), `surface` (panels), `surface-raised` (menus, popovers), `chrome` (the title bar), `divider`, `scrim` |
| Text | `text`, `text-muted`, `text-faint` |
| Interaction | `accent`, `accent-hover`, `on-accent`, `focus`, `selection`, `hover`, `track` (behind segmented controls), `control-border` |
| Market | `up`, `down`, `unchanged` |
| Candles | `candle-up-body`, `candle-up-border`, `candle-up-wick`, the same three for down; a body may be `none` (hollow) |
| Volume | `volume-up`, `volume-down` |
| Chart | `grid`, `axis-text`, `crosshair`, `last-price`, `watermark`, `drawing` (a drawing that isn't selected) |
| Series | `series-1` to `series-8`, the default colours for indicator lines in order |
| Status | `warning`, `danger`, `info` |
| Shadow | `shadow-raised`, the only shadow, for `surface-raised` |

The candle and volume tokens default to `up` and `down`, so most themes set two colours and the
candles follow. Paper and Stone set the candle tokens themselves.

`control-border` is the outline of inputs and buttons. It meets 3:1 against the surface it sits
on, where `divider` only separates areas and may be fainter.

The **accent is neutral** (decided): near-black in light mode and near-white in dark mode, with
`on-accent` the opposite. The only hues in the UI are the market roles, the status roles,
indicator lines, the host-only colours and the logo. Terminal's amber text is that theme's
`text`, not an accent. No theme uses purple, violet, indigo or magenta
anywhere, and no surface has a gradient or a tinted wash (decided).

### Selected state

With a neutral accent, a screen where every selected control is a solid black pill gets heavy.
How a selected item looks is therefore a theme choice:

| Token | What it sets | Graphite | Stone | Swiss |
|---|---|---|---|---|
| `selected-fill` | Background | `selection` | `surface-raised` | `accent` |
| `selected-edge` | Outline | none | `control-border` | none |
| `selected-text` | Text colour | `text` | `text` | `on-accent` |
| `selected-weight` | Font weight | 600 | 600 | 600 |
| `selected-mark` | Width of the bar on a selected row | 2 px | 0 | 0 |
| `selected-up`, `selected-down` | Market colours on a selected row | `up`, `down` | `up`, `down` | readable on `accent` |

By default only the main action of a view is a solid `accent` fill.

### Rules

| Token | Default | Notes |
|---|---|---|
| `list-rule` | transparent | A line between list and table rows; Swiss sets `divider` |
| `heading-rule`, `heading-rule-color` | 0 px, `divider` | A rule under section headings; Swiss sets 2 px in `text` |

### Host-only colours

`live` and `paper` mark real-money and practice trading (VISION §3), and the trust mark is the
colour and symbol the user picks at setup. The host draws them on its own layer. Plugins can't
read or use them.

- `live` is blue and appears only on host surfaces: a solid label, a 3 px stripe and a frame
  around the window. No other role in a theme shares its colour (decided). A theme that needs
  blue elsewhere, as Clear signal does for `up`, or avoids blue, as Low light does, sets another
  `live` colour. The host checks that it stays distinct from every other role.
- `paper` is neutral grey with a dashed outline and the word "Paper" (decided). Practice trading
  is always labelled, never silent, but it doesn't compete with live money for attention.

Shape tells them apart as well as colour, so the difference survives colour blindness and the
Eastern theme.

### Type

| Token | Default | Notes |
|---|---|---|
| `font-ui` | Inter | Terminal sets a mono face |
| `font-mono` | a mono face (engine #87) | Order books, code, logs |
| `font-readout` | `font-ui` | The large corner price; Paper sets a serif |
| `font-axis` | `font-ui` | Price and time labels; Swiss and Paper set `font-mono` |
| `numerals` | tabular | Every price and size, so columns line up |
| `text-xs` to `text-xl` | 11, 12, 13, 15, 18 px | One scale for all UI text |
| `price-readout`, `price-readout-weight` | 32 px, 300 | Swiss sets 40 px; Share sets it larger still |

### Size, line and motion

| Token | Default | Notes |
|---|---|---|
| `space` | 4 px | The unit every gap and padding is a multiple of |
| `density` | comfortable (1.0) | Compact (0.75) scales every `space` multiple |
| `radius-control`, `radius-panel`, `radius-popover` | 5, 8, 8 px | Three so hierarchy shows; Swiss sets 2, 0, 2 and Terminal 0 |
| `line-hairline` | 1 px | Dividers, grid |
| `line-series` | 1.5 px | Indicator lines; Projector sets 2.5 |
| `line-drawing` | 1.5 px | Trend lines, fibs |
| `candle-width` | 0.7 | Body width as a share of the bar spacing |
| `grid-dash`, `series-dash` | none | `series-dash` lists one dash pattern per series. Paper dots its grid and dashes series 2, which EMA 50 uses by default |
| `motion-fast`, `motion-normal` | 100, 200 ms | 0 when the OS asks for reduced motion |

## 4. Rules for every screen

- The chart gets the space. Chrome is `surface` with `divider` lines and no shadows; a shadow
  appears only on `surface-raised`, to show it floats.
- The accent is neutral. Nothing is coloured unless it's a market role, a status, an indicator
  line, a host-only colour or the logo.
- Selected and focused states show through fill, weight and shape, as the theme's `selected-*`
  tokens set them (§3), plus a 2 px focus ring and a heavier line with handles on a selected
  drawing.
- Text is sentence case. No all-caps words; abbreviations such as TA stay as they are, so the
  mode switch reads "TA" and "Trade".
- Prices use tabular numerals and line up on the decimal point.
- Every theme meets WCAG AA: 4.5:1 for text, 3:1 for chart lines and controls against `bg`. Grid
  lines and dividers are decoration and may be fainter.

## 5. Rules for plugins

- Read colours, sizes and fonts from tokens. Never write a colour or pixel size into a plugin.
- A plugin may add its own tokens under its id, such as `ind.rsi.overbought`, with a default that
  names a role (`down`), so a theme can restyle them and they still follow the theme by default.
- Plugins can't read or draw host-only colours, the brand teal or the logo.

## 6. Brand

The name is **AChart** (VISION §5).

**The logo** is the AC ligature (decided): the A's right stem is also the back of the C, so the
two capitals are one shape. The wordmark is "AChart" with that ligature, in the Arch version of
the lettering, which has round shoulders on h, a, r and t. The files are in [assets/brand](../assets/brand):

| File | Use |
|---|---|
| `wordmark.svg` | The full name, on a cap height of 100 units |
| `mark.svg` | The AC mark from 32 px up, including app icons |
| `mark-24.svg`, `mark-16.svg` | The mark drawn for 24 and 16 px |

All four fill with `currentColor`. Draw the mark at the size it was made for, and above 32 px
scale `mark.svg`. Keep a clear space of a quarter of the height on every side. The wordmark is at
least 16 px tall; below that, use the mark. The wordmark already contains the mark, so the two
never appear side by side.

The small marks use real curves. A shape built from whole-pixel steps looks sharp at 100% scaling
and blocky at 125% to 200%, where most screens run. A hand-fitted pixel version is worth making
only for the 16 × 16 Windows `.ico` at 100%, and it starts from the curved drawing.

**Brand teal** (decided):

| Background | Teal | Contrast |
|---|---|---|
| Light | `#0B7285` | 5.35:1 on `#FAFAFA`, 5.59:1 on white, 5.00:1 on Stone's `bg` |
| Dark | `#2EB5CC` | 7.67:1 on `#121212`, 7.03:1 on Stone's `bg` |

Both are hue 189° in HSL and 212° to 215° in OKLCH, which the §8 checks use. They are bluer
than every green `up`. Teal is for the logo and for
marketing. The UI never uses it for buttons, focus or selection, and no other colourful token
may use a hue within 10° of it (§8 says what counts as colourful). In one colour the logo is
black, white or the theme's `text`.

The logo appears in teal at the left of the host-drawn title bar, and on macOS to the right of
the window buttons. With the system title bar, it moves to the left end of the layout's top
row. The other parts of the brand are the
corner price readout, sentence-case wording and the neutral accent.

Don't stretch, outline or recolour the logo, and don't put it on a gradient.

## 7. Title bar

The host draws the title bar where it can, and each layout decides what fills it: tabs in
Native, the symbol in Focus (decided).

| System | Title bar |
|---|---|
| Windows | Drawn by the host in `chrome`. Window buttons, dragging, double-click to maximize and Snap Layouts on the maximize button all work as in a system title bar |
| macOS | The content extends under a transparent title bar and the system's window buttons stay |
| Linux | The system's title bar by default, because Wayland leaves window decorations to each app and desktop |

A "Use system title bar" setting switches every system to its own title bar. The bar belongs to
the host, not to the shell plugin, because it carries the `live` frame and the logo. With the
system title bar, the host draws the `live` frame just inside the window edge instead.

## 8. Checks

A script checks every bundled theme file:

- contrast as in §4, in light and dark;
- that no colour with OKLCH chroma above 0.04 has a hue between 250° and 340°;
- that no colour with OKLCH chroma above 0.04 comes within 10° of the brand teal's hue.
  Chroma measures how colourful a colour looks, so a near-black with a faint cast passes, where
  HSL saturation would call it strongly coloured;
- that Clear signal's `up` and `down` stay apart under simulated protanopia, deuteranopia and
  tritanopia;
- that a theme which sets any colour in a mode sets all of them, so it never mixes its own
  greys with Graphite's;
- that the file sets only known tokens.

First-party plugins are rendered under each theme, Eastern included, and a screenshot diff
catches a plugin that ignores the theme.

## 9. Open questions

- **Where the role names live.** Third-party plugins read the same names in any app on the
  engine, so the names and the theme mechanism belong in the engine (#100), and the values and
  the bundled themes in the app (ADR 0023's rule). Proposed: settle this in #100 using §3 as its
  token list.
- **Theme file format.** The prototype used JSON. TOML, like the other workspace files, or the
  engine's settings format are the alternatives.
- **A last-price tag in two colours.** Paper wants the tag green when the last bar rose and red
  when it fell, and `last-price` holds one colour.
- **Selected state per kind of control.** Swiss draws a selected option and the main button as
  the same black block, and its settings can show eight at once. Toolbar options could take a
  bold label with an underline while list rows keep the solid fill, which needs `selected-*`
  tokens for each kind.
- **Selected fill on raised panels.** Stone's selected chip uses `surface-raised`, so it vanishes
  inside a panel that is already raised, such as the command palette. A fill one step above the
  current surface would fix it.
- **Dashed drawings.** Paper tells lines apart by dash pattern, but an unselected drawing can't
  be dashed without a `drawing-dash` token.
- **The logo in Focus.** The Focus layout has no title bar content, so its screenshots don't show
  the mark. A 16 px mark in one of its islands would.
- **Trademark.** The name and logo need a trademark check and a policy that says how forks may
  use them, separate from the GPL that covers the code.
