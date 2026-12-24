# AChart design system

Status: **draft**. It comes from the style session of 2026-12-03, the mock rounds of
2026-12-10 and engine ADRs 0060 and 0061 of 2026-12-12. Decisions are marked **decided**; the
rest are proposals. [VISION.md](VISION.md) §4 and §5 set the goals this serves: every level of
customization, and minimal by default.

## 1. Themes, overlays, presets and layouts

A **theme** is a file of token values: colours, type, sizes, line widths, dashes, motion. An
**overlay** is a smaller file meant to lie on any theme, such as one that swaps the up and down
colours. A **preset** is an overlay that only sets knobs, such as one for projectors. A
**layout** says which panels are docked, which controls auto-hide and where the toolbars sit. The
user picks one theme, any number of overlays and presets, and one layout, so any theme works
with any layout (decided). Picking them is customization level 0; writing or changing a theme,
overlay or preset is level 1, and a layout level 3.

A theme names the theme it builds on with `base`, and an overlay or a preset names none, since
it lies on whichever theme is chosen. The app tells them apart by that alone: a theme file with
no `base` is offered as an overlay, such as by the palette's `red up on`.

The engine builds the result as a stack of layers (engine ADR 0060), from the bottom: the
engine's base, the themes the chosen theme builds on, then the theme, the overlays in order, the user's changes,
the workspace's changes, then changes for one window or pane. The topmost layer that sets a token
wins, and the settings screens show which layer that was, with a reset for each token.

Every theme except Low light and Terminal has a light and a dark set of colours, and the user
picks light, dark or the system's setting (decided).

The test for the token set: every bundled theme is a plain theme file. If a theme needs code to
look right, a token is missing. A layout never checks which theme is active. A prototype
with six themes and four layouts passed this test on 2026-12-10.

A theme file is the engine's format: one `name = value` per line, valid TOML. Lines before any
section apply to both modes, and `[light]` and `[dark]` hold what differs. A theme lists only
what differs from the theme it builds on. Most themes set the knobs `knob.canvas` and `knob.ink`
and let the greys follow, and set single tokens only where a knob doesn't reach:

```toml
about.name = "Stone"
about.author = "AChart"
about.version = "1.0"
about.license = "CC0-1.0"
about.description = "Warm stone greys for long sessions."

base = "graphite"
knob.roundness = 1.25
color.candle-up-body = "#00000000"
color.track = "{surface}"
color.selected-option = "{surface+1}"

[light]
knob.canvas = "#f5f2ec"
knob.ink = "#2a2620"
color.up = "#056b5d"
color.down = "#8a2c14"

[dark]
knob.canvas = "#1d1b18"
knob.ink = "#ede7dc"
color.up = "#7ed3bc"
color.down = "#e8805c"
```

`{name}` refers to another token, so `color.candle-up-body` follows `color.up` until a theme
changes it, and `{surface+1}` is one step above whatever surface the control sits on. Colours are
hex or, for those who want lightness and hue as numbers, `oklch()`; nobody has to know OKLCH to
write a theme. The `about.` lines name the theme, its author, version and licence for the theme
picker and for sharing.

The bundled themes, overlays and presets live in [assets/themes](../assets/themes) as TOML theme
files in this format with the engine's token names, staged beside the binary by
`scripts/build-plugins.sh` and checked in CI by `scripts/check-themes.sh` (#7). Themes can set
`plugin/<id>/<token>` values once the engine supports plugin tokens (TJKDev1/achartengine#256).

## 2. What ships

The default is **AChart with the Workstation layout** (decided).

| Theme | What it's for | What sets it apart |
|---|---|---|
| AChart | The default and the brand's face | Graphite's structure on greys with a faint teal cast: a deep teal-black in dark mode, a cool off-white in light |
| Graphite | The base every theme builds on | True neutral greys, green and red candles |
| Stone | Long sessions | Warm stone greys, jade and terracotta, hollow up candles, outlined selection chips |
| Swiss | Readers of tables | White or black, near-square corners, thin rules between rows instead of boxed panels, solid black selected rows, underlined options, mono axis labels |
| Print | Daylight, reading, print | Off-white, ink candles: hollow up, filled down; a serif price readout; dashed and dotted lines in place of hues |
| Low light | Night sessions | Warm and dim; no blue light, nothing above 60% brightness |
| Terminal | Traders used to pro terminals | Amber on black, a mono face for everything |

| Overlay or preset | What it does |
|---|---|
| Clear signal | Blue up, orange down, high contrast; safe for protanopia, deuteranopia and tritanopia. It builds on the engine's `color-blind` layer, so safe mode keeps that layer under it, and it replaces that layer's reddish purple series colour |
| Red up | Red up, green down, as markets in China, Japan and Korea read them; it swaps the colours of whatever theme it lies on |
| Projector | A preset for bright rooms and screen sharing: more contrast, thicker lines, larger text |

Red up writes `color.up = "below({color.down})"` and the reverse, and the same for a selected row's
two, so it works on every theme and changes nothing else. A plugin that looks wrong under it uses a
colour where it should use a role, so Red up runs in the plugin checks (§8).

Screenshots for sharing are an export setting, not a theme: the export dialog offers a larger
price readout, the symbol watermark and hiding the grid, on top of whatever theme is active.

Four layouts ship:

- **Workstation** (the default): drawing toolbar on the left, watchlist docked on the right. Traders
  coming from other charting apps find everything where they expect it. The top bar is 40 px high, a
  control and three times `space.small`. At its left are the symbol in `weight.strong` with its
  source muted, the timeframes as a segmented control, the chart type, Indicators and the link
  group, with upright dividers between the groups; at its right are Search as a 180 px field with
  the palette's shortcut in key caps, the Layout menu, and the light or dark switch and Settings as
  icons. Labels that don't say what is chosen are muted, but not Indicators, the bar's one action on
  the chart. The left rail, 44 px wide, holds a pointer and the drawing tools as icons, and hides
  while no tool is loaded. The active tool, the chart type and a menu that holds the chosen
  timeframe or link group look as the theme shows a chosen button (§3). While All is chosen among
  the chart tabs, the tab of the chart the user pressed last is in the text colour: the bar acts on
  that chart. A tooltip is filled with `color.accent` and written in `color.on-accent` and
  `size.text-xs`, with the shortcut in key caps. The right dock stays hidden until a panel fills it.
  A status bar in `size.text-xs` along the foot names the source, its connection and the time zone,
  and while a required plugin is removed marks it in `color.danger`, as in "Candles removed". A
  control whose feature doesn't exist yet is left out. In a narrow window the source's name goes
  first, then the search field becomes an icon, then the rest of the left side goes from its end,
  the chart tabs and the timeframes last, so Search, Layout and Settings always fit. A symbol is cut
  only when it stands there alone.
- **Focus**: the chart fills the window. Controls float on it in small islands that fade after
  2 s without pointer movement, and panels slide in only when called. An island doesn't fade
  while keyboard focus is inside it or a screen reader is running, and with reduced motion it
  hides without animating. The chart keeps a margin under the islands so they never cover the
  newest or oldest candles.
- **Native**: chart tabs sit in the title bar, and the controls follow the operating system's
  look.
- **Grid**: a visible column grid, with the open, high, low, close and indicator values set as a
  table above the chart. It draws row rules with `color.list-rule`, or with `color.divider` when a
  theme leaves `color.list-rule` transparent.

Every layout shows the symbol and last price large in the chart's top-left corner. That readout
and the logo (§6) are what make a screenshot recognizable as AChart.

## 3. Tokens

Tokens are named by role. A plugin asks for `color.down`, never for red, and a theme decides what
`color.down` looks like. Everything a theme leaves out comes from what it builds on, and in the
end from the engine's base.

The engine names every token a second app on the engine would also draw, including the tokens the
engine's trust screens draw. Engine ADR 0061 lists each with its default. A token only
AChart draws belongs to the plugin that draws it: the corner price readout's size is the shell's
`"plugin/shell.default/readout-size"`. The tables below give the groups.

### Knobs

Knobs move many tokens at once (engine ADR 0060): `knob.canvas` and `knob.ink`, the two ends of
every grey; `knob.contrast`; `knob.roundness`; `knob.density`; `knob.weight` for line widths;
`knob.text-scale`; `knob.motion`; and `knob.fill-opacity`. The Adjust page of the settings shows
them next to `color.up`, `color.down` and `color.accent`.

### Colour

| Group | Tokens |
|---|---|
| Surfaces | `color.background` (behind the chart) and `color.surface-1` for docked panels; `color.surface-2` for everything that floats, in both modes: menus, popovers, dialogs and search (engine ADR 0103); `color.surface-3` and `color.surface-4` for what stands out on a floating panel, such as a hovered control; `color.chrome` (the title bar), `color.divider`, `color.scrim` |
| Text | `color.text`, `color.text-muted`, `color.text-faint` (disabled controls, and the scales in AChart) |
| Interaction | `color.accent`, `color.accent-hover`, `color.on-accent`, `color.focus`, `color.hover`, `color.track` (behind segmented controls), `color.border` (the outline of inputs and buttons) |
| Market | `color.up`, `color.down`, `color.neutral` for marks such as candles; `color.up-text`, `color.down-text` for prices and changes written in them |
| Candles | `color.candle-up-body`, `color.candle-up-border`, `color.candle-up-wick`, the same three for down; a body of `#00000000` is hollow |
| Volume | `color.volume-up`, `color.volume-down` |
| Chart | `color.grid`, `color.axis-text`, `color.crosshair`, `color.last-price` with `color.last-price-up` and `color.last-price-down`, `color.watermark`, `color.drawing` (a drawing that isn't selected) |
| Series | `color.series-1` to `color.series-8`, the default colours for indicator lines in order: yellow, rose, teal, olive, orange, dusty rose, green and grey. Low light and Clear signal set their own |
| Status | `color.warning`, `color.danger`, `color.info` |
| Rules | `color.list-rule`, `color.heading-rule` |
| Host-only | `color.live`, `color.paper` |

The candle tokens default to `color.up` and `color.down`, so most themes set two colours and the
candles follow. Graphite sets the volume tokens to the same two at 28% opacity, so the candles show
through the bars drawn over them, and volume follows Red up. AChart in light mode uses 30% and 25%,
and Swiss 25%. Print uses its text ink instead, at 20% for rising bars and 45% for falling ones. Print and Stone set the candle tokens themselves, and
Print sets `color.last-price-up` and `color.last-price-down` so the last-price tag shows the last
bar's direction. How wide a candle body is, 0.7 of the bar spacing by default, is a setting of the
candle series, not a theme token, because it decides where the series puts the bodies.

In light mode docked panels are a little darker than the chart, and what floats, such as menus,
cards, dialogs and search, is on `color.surface-2`, which is lighter than the chart: white in AChart.
In Swiss the chart is white too, so there a shadow and an edge set them apart. Dark mode gets lighter
with each step (engine ADR 0103). The app draws its own floating panels with `panel.rs`, so they get
the same step, corners, shadow and edge as the engine's. Settings is a page in a frame, and keeps
`color.background` in both modes. A toast is filled with `color.accent`, so it stands out from all of
them.

`color.up-text` and `color.down-text` are what prices and changes are written in. In AChart and
Swiss they are the candles' own green and red, which reach 4.5:1 up to `color.surface-3`. A theme
whose candles are too faint for text mixes them toward its ink, as Graphite does. A selected row's
up and down follow the text's in most themes. Swiss sets its own, as the design does, because its
solid row needs a lighter or darker pair than the chart. Red up and Clear signal set these two as
well, so they still change them, and `theme-check` makes sure of it.

AChart and Swiss follow the approved design. Their greys are mixes of the canvas and the ink, or of
the canvas and a warm grey for Swiss's lines in light mode, so Projector's contrast and a new canvas
still move them. AChart's scales are fainter than its other text, and a hovered row is about half as
strong as a selected one.

Some values differ from the design on purpose:

- **Status:** both themes keep Graphite's warning and info colours.
- **Lines in light mode:** AChart's dividers and Swiss's outlines are a little darker, so that the
  engine finds no contrast too low on any surface.
- **Swiss's docked panels** are one small step from the chart, where the design uses the same colour
  for both, so the surface ladder isn't flat. Its accent in dark mode is Graphite's.

`color.grid` stays faint, near 1.1:1 against the background in most themes, so the lines don't
compete with the candles. Print's dots cover a quarter of each line and take a stronger colour.

`color.border` meets 3:1 against the surface it sits on, where `color.divider` only separates
areas and may be fainter. Both are mixed from `{surface}`, so an outline is as strong on a dialog as
on a panel. Terminal and Low light set a fixed `color.border` instead.

Blue is kept for `color.live` (decided), so Graphite's lines and those of the themes that follow it
have none. The first line is yellow, because teal is close to rising candles. Orange isn't second,
because it is close to yellow for someone who doesn't see red and green apart. The second line, rose,
is dark in light mode, because a brighter one is close to the teal line for the same person. A line
that follows the order stores its token and changes with the theme. A colour of the user's own is
stored as it is.

The **accent is neutral** (decided): near-black in light mode and near-white in dark mode, with
`color.on-accent` the opposite. The only hues in the UI are the market roles, the status roles,
indicator lines, the host-only colours and the logo. Terminal's amber text is that theme's
`color.text`, not an accent. No theme uses purple, violet, indigo or magenta anywhere, and no
surface has a gradient or a tinted wash (decided). Graphite sets `color.series-1` to
`color.series-8` and `color.info` itself, since the engine's defaults don't follow these rules,
and every theme builds on Graphite.

### Surfaces and selected state

In dark mode surfaces are a ladder, each step a little further from the canvas toward the ink. In
light mode step 2 turns back to lighter than the canvas, and steps 3 and 4 go on from there. A
control's hover and selected colours may name `{surface+1}`, one step above the surface the control
sits on, so a selected chip stands out the same way on the chart, in a panel and in the command
palette. That holds in dark mode. In light mode `{surface+1}` of a docked panel is lighter than the
panel, so selected rows and tracks are a wash of ink there, a little darker than whatever is under
them.

With a neutral accent, a screen where every selected control is a solid black pill gets heavy.
How a selected item looks is therefore a theme choice, and rows and options choose separately. A
**row** is an item in a list or table; an **option** is one choice in a group, such as a
segmented control. By default only the main action of a view and a toast are a solid
`color.accent` fill.

A **chosen button** stands alone and stays on, such as the active drawing tool in the rail or the
chart type in the top bar. It looks as the theme shows what is chosen:

- a theme that underlines options, such as Swiss, fills it with `color.palette-selected-row` over
  the underline;
- a theme that marks its rows, such as AChart and Graphite, fills it with
  `color.palette-selected-row`, with a mark of `width.selected-row-mark` in
  `color.selected-row-mark` on it: at the left in the rail, at the foot in the top bar;
- a theme with neither, such as Stone, raises it on `color.selected-option` with
  `color.selected-option-edge` around it.

The approved design has the fill alone. The fill is a wash that sits close to the bar and to
`color.hover`, so on its own it would tell the chosen button apart by far less than the 3:1 that §4
asks. The 2 px mark is there for that, and is an intended difference from the design.

On `color.palette-selected-row` the button's label and icon are in `color.palette-text`, which is
readable on it. On `color.selected-option` they keep `color.selected-option-text`.

| Token | Graphite | Stone | Swiss |
|---|---|---|---|
| `color.selected-row` | `{surface+1}`, or an 8% wash of ink in light mode | the same | `{color.accent}` |
| `color.selected-row-text` | `{color.text}` | `{color.text}` | `{color.on-accent}` |
| `color.selected-row-up`, `-down` | fitted from `color.up-text`, `color.down-text` | the same | readable on `color.accent` |
| `width.selected-row-mark` | 2 px | 0 | 0 |
| `color.selected-row-mark` | `{color.accent}` | | |
| `color.track` | `{surface+1}`, or a 7% wash of ink in light mode | `{surface}` | as Graphite |
| `color.selected-option` | `{surface}`, cut out of the track | `{surface+1}`, raised on a flat group | transparent |
| `color.selected-option-edge` | `{color.border}` | `{color.border}` | transparent |
| `color.selected-option-text` | `{color.text}` | `{color.text}` | `{color.text}` |
| `width.selected-option-underline` | 0 | 0 | 2 px |
| `color.selected-option-underline` | `{color.text}` | | `{color.text}` |
| `weight.selected` | 600 | 600 | 600 |

Steps of the ladder sit close together, so a selected option also shows by its outline and its
weight, and a selected row by its mark.

### Rules

| Token | Default | Notes |
|---|---|---|
| `color.list-rule` | transparent | A line between list and table rows; Swiss sets `{color.divider}` |
| `width.heading-rule`, `color.heading-rule` | 0 px, `{color.divider}` | A rule under section headings; Swiss sets 2 px in `{color.text}` |

### Host-only colours

`color.live` and `color.paper` mark real-money and paper trading (VISION §3). The host draws
them outside every plugin's area, which is what makes them trustworthy. A plugin's draw command
that names one is refused, no other token may refer to them, and only the engine, AChart's bundled
themes and overlays, and the user's own changes may set them. A workspace or pane file can't, and
neither can a theme from a gallery. The trust mark, the colour and symbol the user picks at setup,
is drawn the same way.

- `color.live` is a blue between 225° and 249° of OKLCH hue, clear of both the teal and the purple
  band (§8), and appears only on host surfaces: a solid label, a 3 px stripe and a frame around
  the window. No other role in a theme shares its colour (decided). A theme or overlay that needs
  blue elsewhere, as Clear signal does for `color.up`, or avoids blue, as Low light does, sets
  another `color.live` colour. The host checks that it stays distinct from every other role.
- `color.paper` is neutral grey with a dashed outline and the word "Paper" (decided). Paper trading
  is always labelled, never silent, but it doesn't compete with live money for attention.

Shape tells them apart as well as colour, so the difference survives colour blindness and the
Red up overlay.

### Type

| Token | Default | Notes |
|---|---|---|
| `font.ui` | `"Inter, ui"` | Terminal sets a mono face |
| `font.mono` | `"mono"`, a bundled mono face | Order books, code, logs |
| `font.axis` | `{font.ui}` | Price and time labels; Swiss and Print set `{font.mono}` |
| `weight.text`, `weight.strong` | 400, 600 | |
| `size.text-xs` to `size.text-xl` | 11, 12, 13, 15, 18 px | One scale for all UI text; the engine's defaults are 10 to 16, and AChart's themes set these |
| `"plugin/shell.default/readout-font"` | `{font.ui}` | The large corner price; Print sets a serif |
| `"plugin/shell.default/readout-size"`, `"plugin/shell.default/readout-weight"` | 32 px, 300 | Swiss sets 40 px; the export setting sets it larger still |

A font token lists families in order and ends with `ui`, `mono` or `serif`; the engine adds `ui`
if it's missing. A family that is neither registered by the app nor installed is skipped, so a
theme still draws. Every price and size uses tabular numerals, so columns line up; that is a rule
for every screen, not a token.

### Size, line, dash and motion

| Token | Default | Notes |
|---|---|---|
| `space.small`, `space.medium`, `space.large` | 4, 8, 16 px | Every gap and padding; `knob.density` scales them, and the Compact density preference sets it to 0.75 |
| `radius.small`, `radius.medium`, `radius.large` | 4, 4, 8 px | Controls, then floating panels, so hierarchy shows; the engine's default for the first is 2; `knob.roundness` scales them. Swiss sets a roundness near 0 and Terminal 0 |
| `width.thin` | 1 px | Dividers, grid and candle strokes; 1.5 px with Projector |
| `width.line` | 2 px | Series and indicator lines; 3 px with Projector |
| `width.drawing` | 2 px | Trend lines, fibs |
| `dash.grid`, `dash.crosshair`, `dash.drawing`, `dash.series-1` to `dash.series-8` | `"none"`, and `"4 4"` for the crosshair | In multiples of the line width. Print dots its grid, dashes series 2, which EMA 50 uses by default, and keeps its crosshair solid |
| `motion.fast`, `motion.normal`, `motion.slow` | 100, 200, 300 ms | 0 when the OS asks for reduced motion |

## 4. Rules for every screen

- The chart gets the space. The panels around it are `color.surface-1` with `color.divider`
  lines. A floating panel stands apart by its surface, a soft shadow and a faint edge.
- The accent is neutral. Nothing is coloured unless it's a market role, a status, an indicator
  line, a host-only colour or the logo.
- Selected and focused states show through fill, weight and shape, as the theme's selected
  tokens set them (§3), plus a 2 px focus ring and a heavier line with handles on a selected
  drawing.
- Text is sentence case. No all-caps words; abbreviations such as TA stay as they are, so the
  mode switch reads "TA" and "Trade".
- Prices use tabular numerals and line up on the decimal point.
- Minimal text (decided). Labels are 1 to 3 words. No sentence describes what the UI itself
  does; a clear label and a live result do that. A toast is a few words plus Undo. Help shows
  only on hover, on keyboard focus or behind a `?` button. Count the words on each screen and
  cut what isn't needed.
- Every theme meets WCAG AA: 4.5:1 for text, 3:1 for chart lines and controls against
  `color.background`. Grid lines and dividers are decoration and may be fainter.
- Settings screens follow [SETTINGS.md](SETTINGS.md) (decided): the four tiers, the scopes, the
  dot, presets and reset, sharing, the components, the words and the task budgets.

## 5. Rules for plugins

- Read colours, sizes, fonts and dashes from tokens. Never write a colour or pixel size into a
  plugin.
- A plugin may declare its own tokens, such as RSI's `overbought`, with a default that names a
  role (`{color.down}`), so a theme can restyle them and they still follow the theme by default.
  A theme names them as `"plugin/<plugin>/<token>"`.
- Plugins can't draw with the host-only tokens, and the verified tier refuses plugins that use the
  brand teal or the logo.

### Definition of done

A first-party plugin is done when it meets the customization principles of VISION §4. Review
each item before merging the plugin, and again when it changes:

- [ ] Every visual property is a token: a role it reads, or a token it declares with a default
  that names a role (TJKDev1/achartengine#256).
- [ ] Every behaviour a user might want to change is a setting in its schema, with the UX
  information the settings UI needs: a short label, a unit on numbers, a range, its importance,
  its group and what it depends on.
- [ ] Every setting can be overridden at each scope the layered settings offer: your defaults,
  the workspace, one chart, one symbol or timeframe.
- [ ] Its presets are files in the share format, and built-in presets hold inputs only, never
  colours.
- [ ] The settings UI can show which layer set each value, with a reset for each.
- [ ] Every action is a command in the command palette, with a keybinding the user can change.
- [ ] A user's presets and settings survive the plugin's updates: its schema carries a version
  and a migration, or a deliberate break that keeps what fits.
- [ ] Everything the user set can be exported and imported.
- [ ] Its settings pass the schema lint (#28) and a review against the settings rules
  ([SETTINGS.md](SETTINGS.md)) and the minimal-text rule (§4).
- [ ] It looks right under every bundled theme and Red up (§8).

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
| Light | `#0B7285` | 5.35:1 on `#FAFAFA`, 5.59:1 on white, 5.00:1 on Stone's background |
| Dark | `#2EB5CC` | 7.67:1 on `#121212`, 7.03:1 on Stone's background |

Both are hue 189° in HSL and 212° to 215° in OKLCH, which the §8 checks use. They are bluer
than every green `color.up`. Teal is for the logo and for marketing. The UI never uses it for buttons, focus or selection, and no other colourful token
may use a hue within 10° of it (§8 says what counts as colourful). In one colour the logo is
black, white or the theme's `color.text`.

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
| Windows | Drawn by the host in `color.chrome`. Window buttons, dragging, double-click to maximize and Snap Layouts on the maximize button all work as in a system title bar |
| macOS | The content extends under a transparent title bar and the system's window buttons stay |
| Linux | The system's title bar by default, because Wayland leaves window decorations to each app and desktop |

A "Use system title bar" setting switches every system to its own title bar. The bar belongs to
the host, not to the shell plugin, because it carries the `color.live` frame and the logo. With the
system title bar, the host draws the `color.live` frame just inside the window edge instead.

## 8. Checks

`scripts/check-themes.sh` (`theme-check`) checks every bundled theme in each mode it supports,
alone and with the bundled overlays and presets:

- contrast as in §4;
- that candle bodies, borders and wicks follow the resolved up and down colours, including
  under Red up. Stone and Print keep hollow up bodies, and Print uses text ink for the rest;
- that the volume tokens are the resolved up and down colours at a lower opacity, including under
  Red up, or text ink in Print, and differ from each other;
- that `color.line` follows `color.series-1` and `dash.series-1` stays solid. Candle strokes
  (`width.thin`) and lines (`width.line`) measure 1 and 2 px, or 1.5 and 3 px with Projector;
- that a chosen button (§3) isn't taken for a hovered one: its underline, mark or outline stands 3:1
  against its own fill, the bar and `color.hover` on it. In AChart and Swiss the two fills differ as
  well. Its label reaches 4.5:1 on its fill;
- that no colour with OKLCH chroma above 0.04 has a hue between 250° and 340°;
- that no colour with OKLCH chroma above 0.04 comes within 10° of the brand teal's hue;
- that each series colour stays apart from the next, and the first four from each other, in normal
  sight and under simulated protanopia, deuteranopia and tritanopia. Low light and Clear signal
  are exempt until their own lines are fixed (#180);
- that a series colour stays apart from `color.up` and `color.down`, and reaches 4.5:1 against
  `color.background`, because the legend writes a line's values in it. The same two are exempt;
- that Clear signal's `color.up` and `color.down` stay apart under simulated protanopia,
  deuteranopia and tritanopia;
- that the engine reports no warnings for the file: no unknown names, no dropped values, no flat
  surface ladder and no host-only mark collision;
- that the theme-specific rules hold: neutral `color.accent`, `color.live` in 225°–249° on
  standard themes, Low light dim (<= 60% channel brightness, no blue light) and dark-only,
  Terminal monospace and zero-radius and dark-only, Red up swapping `color.up` and `color.down`,
  and Projector setting knobs only.

Chroma measures how colourful a colour looks, so a near-black with a faint cast passes, where HSL
saturation would call it strongly coloured.

The checker reads resolved tokens. To catch a plugin that ignores them, render it under each
theme, Red up included, and compare screenshots. CI doesn't run that visual check yet.

## 9. Open questions

- **The logo in Focus.** The Focus layout has no title bar content, so its screenshots don't show
  the mark. A 16 px mark in one of its islands would.
- **Trademark.** The name and logo need a trademark check and a policy that says how forks may
  use them, separate from the GPL that covers the code.
