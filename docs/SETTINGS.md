# AChart settings

Status: **decided** (#15). These are the rules for every settings
surface in AChart: the app's own settings, the theme and every plugin's settings. They build on
engine [ADR 0062][0062], which decides how settings layer, resolve, migrate and travel; where
this file and the ADR disagree, the ADR wins, and [§12](#12-what-adr-0062-doesnt-give) lists
what the UX needs that the ADR doesn't give yet. [DESIGN-SYSTEM.md](DESIGN-SYSTEM.md) §4 applies
throughout, minimal text above all.

[0062]: https://github.com/TJKDev1/achartengine/blob/main/docs/adr/0062-layered-settings-presets-and-sharing.md

## 1. Principles

- **One value per setting.** A field shows the value that applies, never a list of candidates.
- **Live, with no Apply button.** An edit shows on the chart as soon as it is valid. A number is
  checked on Enter or blur, never mid-typing; an invalid one gets a danger border and one line
  of message, and the chart keeps its last good value. A drag, such as a held colour picker, is
  one edit (engine ADR 0065).
- **Presets before tweaks.** Where a plugin has presets, they come above its fields.
- **Names, never ids.** Users see "RSI" and "Kraken". Plugin ids, setting keys, version ranges
  and the share format's version appear only in Inspect's muted second line and the File view.
- **Nothing asks first.** Applying a preset, a reset, a removal and an import happen at once and
  show a toast with Undo. Only the trust screens confirm.
- **The panic key and the trust screens always work**, whatever settings surface is open.

## 2. Four tiers

Each tier shows more than the one before and uses the same field rows.

| Tier | Opens from | Shows |
|---|---|---|
| On the object | Click an indicator line, a drawing or a legend name | A popover with the first primary fields, at most three, the scope control and "All settings" |
| Quick panel | Double-click the object, or "Settings" in its menu | Presets, then the primary view (ADR 0062's primary fields), the scope control, "Reset RSI" and "All settings" |
| Full page | "All settings", the toolbar or Ctrl+K | Every field by group, inputs before style; advanced fields behind "More settings" under the others; search, Changed and History |
| Advanced | The page's view switch: Form, Why this value?, File | Every layer that holds a value, the workspace and window layers, "Other symbol or timeframe…", and the raw share file |

The popover stays inside the chart, where it covers the fewest points of the series being
edited, and nested pickers open beside it. The quick panel docks on the right in Workstation; in
layouts without a dock, such as Focus, it opens in its own column beside the chart and never
covers a series. Enter in a popover confirms, closes it and returns focus to the object.

An advanced field the user has set shows in the full view also while "More settings" is closed, so
a set value is never hidden. The engine's form doesn't do that yet (§12).

## 3. Where the settings open

The settings page is one surface the host draws (engine ADR 0064) in one of three modes:

- **Dialog**, the default. It dims the app and carries a small preview of the chart's newest bars
  beside the settings of what the chart draws.
- **Full screen** fills the main window below its title bar and keeps the preview. Esc or the
  collapse button returns to the dialog.
- **Window**, its own window beside the main one. The main window stays live and undimmed, so
  the real chart is the preview and the form takes the full width. Esc, Tab and Ctrl+Z act on it
  only while it has focus. Pop-in returns it to the dialog; the system's own controls maximise
  it. It remembers its size, position and monitor, and comes to the front if it is already
  open.

The dialog starts 8 px below the toolbar and ends 8 px above the status bar, so it covers none of
their labels, and is at most 820 px high.

Every page of settings has one head: the title, with the views at its right, then "Change for" with
the scope and Reset, then a line. The first field is at the same height on every page.

Tab goes through the bar, the navigation, the page's header, the row that says whose values it
changes, the fields and More settings, then round. Shift+Tab goes the other way.

The dialog header holds expand and pop-out icon buttons; Ctrl+Shift+O pops out. App ›
Appearance › "Open settings as" offers **Last used** (the default), Dialog, Full screen and
Window. On Last used the header shows the mode buttons and the app remembers the last mode. A
fixed mode hides expand, pop-out and pop-in. Ctrl+K's "Settings: open as …" still switches for
the session.

Other large surfaces, such as the plugin manager and the script editor, open the same way when
they come.

The dialog is useful in windows from 560 px wide: every row fits there, with a long rule's name cut
short. In a narrower one labels break inside their words.

## 4. Hiding buttons

Every button in the app's chrome has "Hide this button" in its right-click menu: search, the
timeframes, Indicators, TA/Trade, settings, the drawing tools and the settings header's mode
buttons. Hidden buttons are listed in App › Appearance › Hidden buttons and in Changed, each
with Show. Their commands stay in Ctrl+K. This is customization level 3 (VISION §4).

## 5. Scopes

Users see a few scopes, never the engine's stack.

| Users see | ADR 0062's layer |
|---|---|
| This chart | On an object (popover, quick panel, Inspect): the object's own values (layer 7). On the full page: the chart's values for every node of the plugin (layer 5) |
| This source | In place of This chart for a source no chart owns, such as Sample: its values reach every chart that reads it |
| All charts | Your defaults (layer 2) |
| BTC-PERP charts, BTC-PERP 1h charts, 1h charts | Your defaults' variants for the symbol, the timeframe or both |
| App | Settings outside any chart: appearance, hidden buttons, "Open settings as", the keymap. These are preferences, not plugin layers |
| Workspace "Name" | The workspace's values (layer 3); advanced view only |
| Window | Never offered. The advanced view lists it only when something set it |
| Preset "Fast" | The preset the object follows (layer 6) |

The scope control is a segmented control: This chart · All charts, plus one menu segment with
"BTC-PERP charts", "BTC-PERP 1h charts" and "Other symbol or timeframe…". "This chart" hovers as
"This chart, any symbol". The chart's own symbol and timeframe variants appear only in the advanced
view. Where there is only one scope, the page says it in words in the control's place. App settings
show no scope control and say "App" wherever a scope shows: the page's head, Changed, History, the
dot's card.

Precedence follows ADR 0062: a narrower scope beats a variant of a broader one. A value set on
this chart beats "BTC-PERP charts", because the user set it while looking at this chart.

### Edits go to the scope being edited

Each surface edits one scope, ADR 0062's target layer. The popover and quick panel open on This
chart, the full page on All charts. Switching scope moves no values; it changes where the next
edit goes.

A field shows the value that applies here at that scope. When a narrower layer wins here, the
row says so under the field, with a link to that scope:

> Set for BTC-PERP 15m charts: 9 bars · Edit there

## 6. The dot, presets, reset and undo

### The dot

One quiet 6 px dot, in one style for every layer. On a field row it means that some layer sets the
value, also to the plugin's default: typing the default keeps the dot, since the value is now
pinned, and Reset removes it. The navigation and Changed show only values that differ, so a page
gets its dot for those alone. Legend names have the dot too.

Hovering or focusing the dot opens its card: where the value is set, "Default 14 bars", then one
vertical list of actions: Reset, "Use on all charts", "Only BTC-PERP charts", "Only BTC-PERP 1h
charts". "Use on all charts" moves the value up: it sets All charts and removes it from this chart,
in one step. From the page for All charts, the page goes on to the rule that has the value now. An
action is offered only where something here reads the place, no value between the two covers it, and
no rule loses its value or charts that the action doesn't name: "Only BTC charts" would take BTC
charts from a rule for a timeframe. "Use on all charts" replaces the default for all charts. The
column a line draws stays with the line. In the legend the dot sits raised after the name and its
card lists what changed on that line.

### Presets

A preset is a named set of values for one plugin (ADR 0062), or for an indicator and its line.
Presets are radio rows with their values ("7 bars, 80/20"), the same in the quick panel and on
the page. A preset sets exactly what it holds. Built-in presets hold inputs only, so they never
touch colours; a user's or shared preset that holds colours says so in its row. Applying one
shows "Applied Fast" with Undo.

An indicator's preset covers the inputs of the line that draws it too: the length in "7 bars,
80/20" is `ind.rsi`'s, and the levels are `chart.oscillator`'s. This isn't built yet, since the
engine's presets hold the values of one plugin (TJKDev1/achartengine#1058).

On an object, applying a preset makes the object follow it, and removes the object's own values
that the preset sets. At All charts, applying a preset copies its values into your defaults.

### Reset

- **Reset** in the dot's card removes the value from the layer that set it.
- **Reset RSI** on the quick panel and the page removes the plugin's values at the scope being
  edited. It takes back what the view shows: on Form RSI's length and source, and on Line the
  line's values, its levels among them.
- **Reset chart** removes every value that applies to this chart: the chart's values, its
  objects' own values, their variants, and the symbol and timeframe rules that apply here. The
  rules also reach other charts with that symbol or timeframe, so the toast names them: "Chart
  reset · also BTC-PERP charts". It is in the chart menu (`⋯`), in Changed's header and in
  Ctrl+K, and shows whenever Changed lists a value it would remove.

### Remove

An indicator's page has **Remove** in its header, with `space.large` between it and the views. It is
muted, and has an outline only while the pointer or the focus is on it. It takes the indicator off
the chart, with a toast that says so and Undo, and the page goes on to the plugin's. If another
indicator reads it, the button says what goes along: "Remove with SMA 9", or "Remove with 2 others".
In a narrow window "Why this value?" is "Why?", and if the title still has no room Remove goes; the
search and the chart's menu have it too.

### Undo and History

Ctrl+Z undoes the workspace's last edit, ADR 0045's one history per workspace: settings, presets,
drawings, imports. Settings › History lists every settings edit with its scope, newest first, and
each entry has its own Undo; it also lists the edits to All charts and App, which live in files
outside the workspace. The toast's Undo covers the last action, wherever it happened, and after
an undo the toast offers Redo ("Undone: hollow up candles").

## 7. Search, Changed, "Why this value?" and Inspect

**Search** finds fields across every plugin and App. Ctrl+F, or ⌘F on macOS, goes to it from
anywhere in the dialog, also from an open list, dot's card or colour picker, which it closes. The
empty field shows those keys. A search already there is selected, so typing replaces it. The Quick
panel has no search. Labels and aliases match even when the letters appear in order with gaps. These
matches rank above keywords, followed by matches in the page name, group or help. Results are
grouped by page, the page of the best match first, each with where its changes apply and a way to
the whole page. They can be edited in place. While a search shows, the navigation dims the pages
without a result, and changes nothing else. With no results, search suggests the nearest term, or a
common one if none is near.

**Changed** lists every value that isn't a default, grouped by page (Appearance, Candles, EMA 50),
each with the default, where it is set and Reset. A filter shows all of them, This chart or All
charts; the last includes the symbol and timeframe rules that apply here ("BTC-PERP 1h charts").
Changed also lists hidden buttons. The light or dark choice is a setting like any other and shows
here. A value the same as the one it covers changes nothing and isn't listed: an average added as
`EMA 20` keeps its length even where 20 is the default.

**Why this value?** is the page's advanced view: a table of each field's value and where it is set.
A row opens to the values that one covers, the next to apply first, each with Reset (ADR 0062's
`Resolved::setters`). On a page for all charts it lists your defaults as the preferences file has
them, as the form there does; a workspace that keeps its own copy of them may use another value.

**Inspect.** Right-click any pixel, or press Shift+F10 or Menu on a focused object. The card names the
object, the setting and the token that drew it. Actions, in order: "Change for this chart", "Edit
theme", "Show in settings". A candle offers "Change for this chart" first too. "Show in settings"
opens the page with the field flashed.

## 8. Sharing and import

Every kind shares in ADR 0062's one format, the TOML dialect of theme files, with the extension
`.achart` and a header that names the kind. A setup is a folder of such files; everything else is
one file. Fonts and images aren't shared. A file holds only the values that were set, never local
fields. The share dialog and the File view show the same text. Authors aren't signed in v1, so
the author shows as plain text.

An import always previews first, in user words, each change a line the user can untick:

- "Adds the Scalper layout"
- "Changes 14 colours", with old and new swatches
- "Switches RSI to Scalper (9 bars)", its own choice
- "Needs VWAP bands, which isn't installed" with **Get VWAP bands**, which opens Plugins. A file
  never installs anything: the install is the user's own click in the plugin manager, and the
  values for that plugin wait until it is there.

The three changes ADR 0062 marks apart show as their own lines, each with a warning icon: a change
upstream of a live broker's orders, a change to a text field of a plugin with network access, and
an added object whose plugin holds permissions. What the reader left out, such as local fields,
keybindings or grants, collapses into one line ("2 security settings left out") that opens to one
plain line each. An import is one undo step.

## 9. Updates

When a plugin update resets settings (ADR 0062's migration report), the chart and the page show
one line:

> RSI updated · Smoothing reset to Wilder · [Restore] [OK]

Restore sets the old value back where it fits the new schema; without a value that fits, only OK
shows. "RSI updated" opens its History entry. The file the migration read is kept as ADR 0062's
backup beside it, listed in Settings › Backups with Restore and Delete, until the user deletes
it.

## 10. Components

One set, used on every settings surface. Nothing else draws settings.

| Component | Rules |
|---|---|
| Dot | §6. 6 px, grows to 8 on hover or focus and opens its card; faint on a disabled row |
| Popover | 120 ms fade and 4 px rise in, 90 ms out, none under reduced motion. Flips at an edge, traps focus, closes on Esc or outside click |
| Toast | A few words plus Undo, or Redo after an undo; pauses while hovered or focused; hides after 6 s; one at a time. Inside the settings window when it is open, at the lower edge of the charts above their dates otherwise |
| Colour picker | The field's default role first, then eight theme colours with a check on the current one, the name of the hovered colour above them, and a plain hex field holding the current colour. Arrow keys move |
| Segmented control | Two to four options. Selected follows the theme's `selected-option` tokens (DESIGN-SYSTEM.md §3) with no width change; the 2 px ring is for focus only. Arrow keys move and select |
| Field row | Label left, control right, at every width. `?` on hover when the field has help; help as a tooltip on Tab focus or a `?` click, never on a focus the app moves. States: set (dot), set at another scope (note, §5), error, disabled (its switch is off; `?` and steppers faint), search match, flash |

The supporting pieces have one style each: button (primary, secondary, quiet, icon), number
field, preset list, switch, select, notice, sheet, dialog, nav list, search field and key cap.
Every control has rest, hover, focus-visible, pressed and disabled states. Sheets open in 180 ms.

Controls by setting type, from the schema:

| Type | Control |
|---|---|
| Integer, number | Number field with steppers and the unit after it; a slider beside it when the schema gives a slider range |
| Bool | Switch |
| Choice | Segmented control for two to four options, select for more |
| Colour | Colour picker |
| Line style | Select of solid, dashed, dotted and the theme's dashes |
| Text | Text field |

A field with a `when` sits in the same group as the field it depends on, and dims while that
field is off. Help shows only on demand; a field whose help would repeat its label has none.

## 11. Words

Labels are 1 to 3 words, in sentence case. Numbers carry units, with tabular figures. No sentence
explains what the UI does.

The nouns we keep: **Preset** (values for one plugin), **Layout** (windows and charts),
**Workspace** (everything open, saved as one). Users never see "layer", "scope", "target",
"override", "variant", "node" or "schema".

| Situation | Words |
|---|---|
| Scopes | This chart, All charts, BTC-PERP charts, BTC-PERP 1h charts, Other symbol or timeframe…, App |
| The default | Default 14 bars |
| A narrower value wins | Set for BTC-PERP 15m charts: 9 bars · Edit there |
| Dot card | Reset, Use on all charts, Only BTC-PERP charts |
| Resets | Reset, Reset RSI, Reset chart |
| Page | All settings, Changed, History, Backups, Why this value?, File, More settings, Fewer settings |
| Opening | Open settings as: Last used, Dialog, Full screen, Window |
| Chrome | Hide this button, Show, Hidden buttons |
| Inspect | Change for this chart, Edit theme, Show in settings |
| Toasts | Length 21 bars, Red up on, Dark mode, Applied Fast, Chart reset, Imported Scalper, Undone: hollow up candles |
| Import | Get VWAP bands, 2 security settings left out |
| Update | RSI updated · Smoothing reset to Wilder, Restore, OK |
| Appearance | Light or dark |

Indicator choices use traders' terms: SMA, EMA, WMA.

## 12. What ADR 0062 doesn't give

These rules need things the engine doesn't provide yet. Each needs an engine issue or a change to
the rule.

- **A form with no node.** The full page edits a plugin at All charts, often with no object of it
  in view. ADR 0062 builds a form for one node, so "applies here" and the "Edit there" note need
  the current chart as context for a form whose target is your defaults.
- **Undo across files.** An edit of your defaults is one step of the workspace's history with its
  change to the preferences file, and `undo_with_preferences` takes both back (engine #615). Only
  app settings stay outside the history, so their Undo writes the file back itself.
- **Reset chart in one step.** It removes values from the workspace's layers and from your
  defaults' symbol and timeframe rules, which live in the preferences file. ADR 0062 has no single
  undoable edit across both.
- **The mode the settings open in.** ADR 0064's Open settings call takes a target and a view, not
  dialog, full screen or window.
- **Notes under a field.** "Set for BTC-PERP 15m charts: 9 bars · Edit there" (§5) goes between the
  form's rows, and an app can't put one there.
- **Set advanced fields.** The form hides them with the other advanced fields (§2).
- **Inspect.** ADR 0062 tells the form which layer set a value, but nothing maps a pixel to the
  setting and token that drew it.

## 13. Task budgets

Tested once the settings UI exists (#16). A click is a press on a control; typing a value doesn't
count.

| Task | Budget | Path |
|---|---|---|
| Change the RSI period | 1 click | Click the line; the popover opens with the period focused |
| Change it for BTC only | 3 clicks | Click the line, open the scope menu, pick "BTC-PERP charts" |
| Reset everything changed on a chart | 2 clicks | `⋯`, Reset chart |
| See where a value comes from | 1 hover | The dot's card |
| Use a chart's change on all charts | 2 clicks | The dot, Use on all charts |

The schema lint (#28) checks the rules a schema can show; the rest are review items in the plugin
definition of done (DESIGN-SYSTEM §5).
