# AChart architecture

How the app is put together today, at the A0 skeleton. [VISION.md](VISION.md) describes where
it is going, and [adr/](adr/README.md) records why the app's own decisions went the way they
did. When a change makes a section here wrong, fix the section in the same pull request.

## 1. The parts

```
achart-app
├── crates/achart       the host: the `achart` binary, GPL-3.0
├── plugins/<id>        first-party plugins, one crate each, MIT OR Apache-2.0
└── test-plugins/<name> plugins only the tests load, such as a source with a catalog
```

The host is small on purpose. It finds the data folder, loads the bundled plugins, opens the
workspace, opens a window and saves. Everything a user sees inside the window is meant to come
from plugins written against the engine's public plugin API, the same API anyone can use
(VISION §3). Today that is two sources, `src.sample` and `src.kraken`, two series,
`chart.candles` and `chart.line`, and `shell.default`, which lays out every window with the
Workstation layout. The engine's `ChartView` lays each chart out and draws the series the graph
places on it.

Code goes in the engine when a second app on the engine would otherwise write it again; code
that decides how AChart looks or which markets it trades on stays here (engine ADR 0023). When
neither test settles it, the code starts here and moves once a second app needs it.

## 2. The engine boundary

The app uses only the engine's public API, through these crates:

| Crate | What the app takes from it |
|---|---|
| `achart-desktop` | The window and event loop (`run_windows`, `MultiWindowApp`), the wasmtime host, workspaces, file storage for plugins, preferences, the theme stack |
| `achart-chart` | The chart view each window shows (`ChartView`), the draw budget, and the problems of the series it draws |
| `achart-host` | Plugin manifests, permissions and settings schemas |
| `achart-core` | Node ids, timestamps and the saved graph |
| `achart-draw` | Draw commands, theme tokens and input events |
| `achart-view` | The chart layout a window shows and saves (engine ADR 0058) |
| `achart-sdk` | Used by plugins only, to export a node, series or shell to the host |
| `achart-ui` | Used by `shell.default` and host screens (settings and trust-mark setup) for widgets built on theme tokens |
| `achart-market-series` | Used by `chart.candles` only, for the engine's candles |
| `achart-host-wasmtime` | Used by tests only, to build a plugin for wasm32 and run it |
| `achart-series` | Used by tests only, to build the problem of a series whose outputs don't fit |

`Cargo.toml` pins every engine crate to one commit of the engine's `main`. Moving to a newer
engine is a pull request that changes the pin. The README explains how to build against a local
engine checkout instead.

When the app needs something the engine lacks, it goes into the engine first. The app doesn't
copy engine code or reach into its private modules.

## 3. Start-up

`main` in `crates/achart/src/main.rs` runs these steps in order:

1. Find the data folder (§4) and read `preferences.toml` from it.
2. Create a `Host` with a fixed random seed, plugin storage in the workspace folder and storage
   for the source catalogs in the data folder (engine ADR 0067), each plugin limited to 1 MiB
   in each.
3. Load the bundled plugins (§5), then the plugins the user installed (§6).
4. Open the workspace, or start a new one (§7).
5. Open the windows the workspace saved, or one window with a new chart if it saved none. Each
   chart draws candles of the source an entry opened on it (§12), or of the sample source
   (§11). What steps 4 and 5 add goes in one repair, outside the undo history (§7).
6. Load `trust-mark.toml` from the data folder into `Host::set_trust_mark`, or open first-start
   trust mark setup if missing or unreadable (§6).
7. Set the host-reserved chords (`primary+s` to save, `primary+,` to open settings, and the
   engine's default Shells chord for the plain-window escape hatch), build the keymap and start the
   shell chosen in `preferences.toml`.
8. Hand the host and the app to `run_windows`, which steps the graph every 250 ms and draws.
   Every window has the brand mark as its icon (§13).

The shell setting defaults to `shell.default` (Workstation) and accepts `""` for plain-window
mode. A missing configured shell falls back to `shell.default`, and then to plain-window mode,
restoring saved layout state from the workspace when present.

The windows use the engine's theme stack (engine ADR 0060), defaulting to `achart`. The `theme`,
`overlays` and `mode` settings in `preferences.toml` read theme files from two folders: the
`themes` folder beside the executable (AChart's bundled themes, staged from `assets/themes/*.toml`
by `scripts/build-plugins.sh`) and the `themes` folder beside `preferences.toml` (themes the user
added). By default the windows follow the system's mode, and dark where the system doesn't report
one (X11). Older preference values of `default`, `light`, `dark` or `color-blind` resolve to
`achart`, keeping any saved mode or overlay. `theme.toml` beside `preferences.toml` and in the
workspace's folder hold changes on top. A theme file the app can't read is left out and reported on
stderr.

Problems the app can carry on after, such as a damaged preferences line or a module that won't
load, are written to stderr. There is no status bar or log screen yet. A problem it can't carry
on after, such as a missing required plugin, ends the app with an error.

## 4. The data folder

| System | Folder |
|---|---|
| Windows | `%APPDATA%\AChart` |
| macOS | `~/Library/Application Support/AChart` |
| Linux and the BSDs | `$XDG_DATA_HOME/achart`, or `~/.local/share/achart` |

`data_folder.rs` works this out from environment variables with the standard library. An empty
or relative value counts as unset, so a stray value can't put the data under whatever folder
the app started in. If the variable a system needs is missing, the app stops with an error.
The rules live in the app until a second app on the engine needs them
([ADR 0002](adr/0002-no-new-dependencies-in-a0.md)).

Inside it:

```
<data folder>
├── preferences.toml          the app's settings and each plugin's
├── trust-mark.toml           the user's trust mark, outside every plugin and workspace (§6)
├── catalogs/<id>/            what each source's catalog stored, outside every workspace
├── plugins
│   └── <id>
│       ├── plugin.wasm       a plugin the user installed (§6)
│       └── grants            what the user approved for it
└── workspaces
    └── default
        ├── workspace.json    the graph and the windows, with each chart's layout
        └── plugins/<id>/     what each plugin stored
```

There is one workspace, `default`, until the app can open others (#20).

## 5. Bundled plugins

`scripts/build-plugins.sh` puts each first-party plugin's module in a `plugins` folder beside
the `achart` binary, named `<id>.wasm`. An installer will put them in the same place (#4).

Anyone who can write to that folder can drop a module into it, so being in the folder doesn't
make a plugin trusted. `bundled::table()` lists the plugins the app ships, and for each one the
permissions the app grants it and whether the app can start without it. A module loads with the
permissions its manifest asks for that the table also lists, compared whole: a grant of the
network to one host doesn't cover a request for two. A swapped module that asks for more gets
no more, and a module whose id isn't in the table doesn't load at all
([ADR 0003](adr/0003-bundled-plugin-grants.md)).

The app loads the modules in byte order of their file names, so the order is the same on every
run. A module that can't be read, has no valid manifest, isn't in the table or fails to load is
skipped and reported, and the rest still load. If a required plugin is missing afterwards, the
app stops and says to run `scripts/build-plugins.sh`.

| Id | Grants | Required |
|---|---|---|
| `src.sample` | none | yes |
| `src.kraken` | `net` to `api.kraken.com` and `ws.kraken.com`; `storage`, for its catalog's copy of the pair list | no |
| `chart.candles` | none | yes |
| `chart.line` | none | no |
| `shell.default` | none | yes |

A series plugin loads with `Host::load_series_plugin`, as a kind of series rather than of node.
It gets no permissions whatever its row says, since the host refuses every call a series makes
(engine ADR 0065). The host keeps the settings schemas of node plugins only, so the load keeps
each series plugin's, which a new series of it starts from.

Plugins the user installs go through the permission prompt instead, and live elsewhere (§6).

## 6. Installed plugins and the trust screens

A plugin the user installs lives in `plugins/<id>/` in the data folder, as the engine's
`PluginFolder` keeps it: `plugin.wasm` and `grants`, what the user approved in the permission
prompt (engine ADR 0059). The two kinds of plugin stay apart
([ADR 0004](adr/0004-installed-plugins-apart-from-bundled.md)). The bundled table is the ceiling
for the bundled plugins only, and an installed plugin runs with exactly what the user approved,
read from its `grants`. An installed plugin can't take the id of a bundled one: the install
refuses it, and if one is there anyway, the start skips it and reports it.

On start, `installed::load` loads every installed plugin after the bundled ones, with its stored
grants. One that doesn't read or load is skipped and reported, as a bundled one is. Nothing
installed runs before the user decides: a plugin with no grants file, or with grants written for
another module, as when its `plugin.wasm` was swapped after the user approved it, stays unloaded,
and the plugin manager lists it as undecided until the user reviews it. One whose grants were
written for its module but ask for less than its manifest runs with what the user approved, and
the report says to review it.

`achart --install <plugin.wasm>` reads the file and opens the engine's `PermissionPrompt`,
starting from what the user approved for an earlier version. A trust screen is drawn in the
window with the keyboard, or the first window while another app has it, and only that window's
input reaches it. While it's open, the other windows' input goes nowhere, so nothing around it
can be clicked. If the user approves,
the plugin is installed and, unless a plugin with its id already runs, loaded at once. Dropping a
`.wasm` file on a window would do the same, but the engine doesn't pass dropped files on yet.

The `plugins` command, bound to Ctrl+Shift+X (⇧⌘X on macOS), opens the engine's `PluginManager`. The
app's commands go into the engine's `Keymap` with the plugins' commands, so the user can rebind the
key in `preferences.toml`. Every app command's chord holds the engine's primary modifier, `primary`
in `preferences.toml` (engine #474): Command on macOS, as its apps' shortcuts do, and Control
elsewhere. A `[keys]` line for `primary+o` binds or frees the same keys on every platform; one for
`control+o` names Control on macOS too. The manager lists the bundled plugins that loaded under
Built in (`trust::bundled_rows`), each with its version and the permissions the bundled table gives
it, above the plugins the user installed. Built-in rows have no actions until #73 decides what the
user may do with them. From the manager the user reviews an installed plugin's permissions in the
prompt or removes the plugin. A review that changes what a running plugin may do applies at once:
`Host::set_approval` restarts the plugin's nodes in one undo step and its open catalog
(engine #364). If it had nodes, the window shows the Undo toast "<plugin> restarted" for that
step, and the notice "<plugin> removed from chart" if some didn't start with the new grants and
went (`AChart::restarted`). The host can't unload a plugin, so a removal or an upgrade of a running
plugin takes effect at the next start, and the app says so.

**The trust mark (#31).** On first start, before any plugin install prompt or normal window
interaction, the app shows a host-drawn trust mark setup screen (`trust_mark/setup.rs`) built on
`achart-ui` and theme tokens. The user picks a symbol (validated by the engine's `TrustMark::new`)
and an opaque `#RRGGBB` colour, sees the badge as every trust screen will draw it, and confirms
with Save trust mark. Confirmation saves `trust-mark.toml` in the data folder beside
`preferences.toml` (`trust_mark.rs`) via an atomic rename, calls `Host::set_trust_mark`, and
passes the mark to every `PermissionPrompt` (install and review) and `PluginManager` so a plugin
that draws a lookalike screen can't show it (VISION §3, engine ADR 0064). If `trust-mark.toml` is
missing or unreadable on startup, setup opens again, replacing the file when confirmed, and any
`--install` argument runs once setup finishes.

## 7. Opening the workspace

`workspace::open` decides what the app runs:

- **A saved workspace.** If `workspace.json` exists and opens, the graph is the saved one. A node
  whose plugin isn't loaded is left out and reported. Every saved window opens again with its key,
  its size and place on the screen (engine #334; one on a monitor that's gone moves to the primary
  one), and its charts, each with the range the user panned and zoomed to, its panes, link group
  and symbol (engine ADR 0066). A chart that showed every bar still does, as new bars arrive. A
  chart saved without series, as every chart was before the app drew them, gets the candles of
  §11, and a chart saved without a symbol gets its source's (`charts::name_charts`): `SAMPLE` for
  the sample source, or the symbol of a chart drawing the same source. Naming it there drops the
  saved undo steps that touched that chart. Each of the graph's charts no window shows, which an
  older file can hold (engine ADR 0066), opens in the window of its graph window after that
  window's last chart, or in a new window of its own, showing every bar, so no chart or source the
  user had is lost or runs unseen.
- **A new workspace.** With no `workspace.json`, the app adds a node of `src.sample` with the
  settings from `preferences.toml`, and opens one window with a chart of every bar, whose
  symbol is `SAMPLE`.
- **A damaged workspace.** If `workspace.json` isn't text, isn't valid workspace JSON, or its graph
  doesn't load, the app renames the workspace's folder to `default.damaged`, or `.damaged.1`,
  `.damaged.2` and so on, so an older damaged one is never overwritten. The plugins' stores go with
  it, so a save of the new workspace can't replace or drop them, and renaming the folder back
  restores the old workspace whole. Then it starts a new workspace, reports where the folder went,
  and shows a passing notice. If the rename fails too, the app stops rather than overwrite a file it
  couldn't read.
- **A workspace the app leaves alone.** A file of a format version newer than this engine reads may
  come from a newer app, and saving over it would lose what the newer app keeps. The app leaves
  the folder as it is, starts a new workspace that it never saves, and shows a notice in every
  window that shows no other, until it quits. Its report names the folder and says to move or
  delete it to start a new workspace. A file the app isn't allowed to read is left alone too.

**Where the stores are before the open** (`workspace::stores_before_open`). With no
`workspace.json`, the host keeps the plugins' stores in the folder's `plugins` from the start,
so stores already there, such as those a save wrote before a crash stopped it ahead of
`workspace.json`, are kept and used: a first save from elsewhere would delete them (engine
ADR 0055). With a `workspace.json`, the host exists before the app knows whether it may write
in the folder, so the stores start in `unsaved/<process id>` in the data folder. Opening the
workspace switches the stores to its folder. A new workspace in place of a damaged one is saved
as soon as its window opens, which copies the stores to its folder and switches them there, so
a crash can't lose them; if that save fails, the first autosave tries again.

A run that starts with its stores in `unsaved` holds a lock on `unsaved/<process id>.lock`
while it lives and deletes its folder and lock file when it quits (`unsaved.rs`). At the start
it empties its own folder, left by an earlier run with its process id, then deletes every other
run's folder and lock file whose lock it can take, so a crashed run's leftovers go. Once it
holds a lock it checks that the file is still the one at that path (its device and inode on
Unix), since a sweep may delete it and another run make it again meanwhile, and tries again,
up to four times; on Windows, lock files are opened so that nobody can delete one while it's
open (`unsaved/windows.rs`). Where the file system can't lock, as on some network shares, or the
tries run out, the run reports it and carries on without the sweep.

A saved workspace that has no sample node gets one added, as a new workspace does.

**The repair.** What the app adds or changes at the start goes in one repair (engine ADR 0045):
the sample source, the candles, the charts adopted into windows and a new workspace's first
window. Its edits change the graph but leave no undo step, so the user's first undo takes back
the latest step the workspace saved, and nothing undoes a new workspace's only window.
`workspace::open` starts the repair right after `Host::open_workspace`, before any other edit,
since the graph refuses one after that, and `open_windows` in `main.rs` ends it once the windows
are open.

The saved steps were recorded against the graph without the repair, so ending it drops those
that no longer apply. The graph finds the steps that name what the repair's edits touched, such
as the add of a chart that now has candles. The layouts are the app's, so `workspace::end_repair`
also drops each step with a layout app edit (`achart-desktop.layouts.1`, engine ADR 0066) that
names a window which adopted a chart: undoing or redoing it would lay that window out without
the chart. A dropped step takes every step beyond it, so the repair is the floor of the history.
The app reports how many steps it dropped. `workspace::lays_out` reads the windows each app edit
names with the engine's `layout_edit_windows` (engine #473), which gives none for a later tag
that `Windows::walked` skips too, so such an edit never counts. A kept step of such a tag,
such as `achart-desktop.layouts.2` from a later version, is harmless: `walked` skips it, so it
can't lay a window out at all, and the windows only follow the graph.

If the graph was edited before the open, it refuses the repair. The app reports that and starts
anyway, with the fixes as ordinary steps an undo can take back.

## 8. Saving

`app::Saver` saves the graph, every window with its charts' layout, and any running shell's
saved state (`Host::save_shell_state`) into the workspace folder.

**Autosave.** Every five minutes, the app saves if the graph, the windows or the shell's saved
state changed since it last saved or opened them. For the graph it compares the graph's revision,
a counter that every edit, undo and redo moves and that new bars leave alone, so the check costs
the same however large the graph grows. The windows and shell states are a few kilobytes, so it
keeps what it saved and compares them whole; a pan, a zoom or a layout change counts, and the
crosshair doesn't. A crash loses at most five minutes of work. A new workspace has never been
saved, so its first autosave always writes. A failed autosave is reported, and the next one tries
again.

**On close.** `MultiWindowApp::close_requested` gets the host, so closing the last window saves
there and then, and the window closes once the save is written. If that save fails, the window
stays open and the error is reported; closing it again quits without saving. Closing a window
that isn't the last closes it without a save, and the next autosave leaves it out of the
workspace. `Windows::close` removes the graph's window for it too, with its charts and the
sources and series they own (§11, §12), so the sources stop. It records the window's layout in
the same undo group, so one undo opens the window again with its charts, sources and series,
showing every bar. The pan and zoom and the window's theme layer don't come back.

## 9. Each step

Before each step the app:

- drops the step's journal, since nothing reads it yet;
- wakes every source, each node with no inputs: the sample source, which adds a bar for each
  interval that started since the last one, and the sources entries opened (§12), such as one
  whose wait to reconnect is over;
- while the source picker is open, sends it the query or page it waits for, steps the catalogs
  and takes their answers (§12);
- takes down a series problem that showed for 5 seconds (§11), and the toast of an undo or a
  redo once it showed for 6 (§14);
- autosaves, as §8 says.

A step that fails doesn't close the app: the chart keeps the last bars it had, and the next step
tries again. The same failure at every step is reported once, until a step succeeds.

## 10. Plugins and their build

Each first-party plugin is a crate in `plugins/<id>/`, where `<id>` is the plugin's id, such as
`src.sample`. It is a `cdylib` and depends on `achart-sdk`. A series the engine already draws
natively also depends on the engine crate that has it, such as `achart-market-series`. It is
licensed MIT OR Apache-2.0, so authors can copy it into a plugin under any licence
([ADR 0001](adr/0001-plugin-crates-are-permissive.md)).

`scripts/build-plugins.sh` builds every plugin crate for `wasm32-unknown-unknown` in release
mode, then copies each module beside both the debug and the release binary, so `cargo run` and
`cargo run --release` find them. It also gzips each module and fails if one is over its budget:

| Plugin | Gzip budget (bytes) | Why |
|---|---|---|
| Default (`src.sample`) | 72,000 | Core, ABI and SDK baseline |
| `chart.candles` | 70,000 | Engine market-series candle drawing |
| `chart.line` | 68,000 | Single-value line series |
| `src.kraken` | 152,000 | Catalog, JSON reader and SDK network calls |
| `shell.default` | 198,000 | `achart-ui` widget library for the Workstation layout |

Every plugin carries the engine's core, ABI and SDK, so the budget catches size creeping in while
it's still easy to take out. A change that grows a plugin for a good reason raises its budget in
the same commit and says why.

`scripts/wasm-clippy.sh` runs clippy on the plugins and the test plugins for wasm32, because the
SDK's exports exist only there. A plugin's tests run its native node and also build it for wasm32
and run that through the engine's test harness, so the module the app loads is tested too. The
series plugins' code is the engine's, which the engine's own `plugins/candles` and
`plugins/line` test against the native series; the app's tests check their ids and settings,
and that a chart draws candles through `chart.candles`.

To add a first-party plugin:

1. Copy `plugins/src.sample` to `plugins/<id>/` and rename the package.
2. Add a row to `bundled::table()` with only the permissions it needs.
3. Meet the plugin definition of done (DESIGN-SYSTEM §5).

## 11. The charts' series

A window's charts are the graph's charts, with the same ids, and the window's key is the id of
its graph window (engine ADR 0066). `Windows::open` adds both in one undo group with the
window's layout. A chart draws the series the graph places on it (engine ADR 0065), each a
`Series` of a kind, its settings, the outputs it reads, its owner and its placements.

Every chart gets one series of `chart.candles`, owned by the chart and placed on the first axis
of its first pane, which reads the bars of the source the chart owns, or of the sample source
if it owns none: the source's first output with a time key and `f64` columns `open`, `high`,
`low` and `close`, or its first output if none has them. It starts with the plugin's defaults under its section of `preferences.toml`.
`charts::open_window` opens a window of such a chart as one undo step; opening an entry points
the candles at the entry's source in the entry's undo step (§12). `chart.line` is bundled for
the series that draw one value, such as another symbol compared on a chart, and nothing places
one yet.

**Drawing.** Each window draws through `Windows::draw_window`, which calls `Host::before_frame`
to start, bind and feed every shown series, asks the running shell for the window's items (or
draws the plain-window host bar when no shell runs or the escape hatch is open), draws each chart
and docked panel, and overlays host marks. A chart draws a series again only when its frame, rows
or settings changed.

**Shell.** `shell.default` implements the Workstation layout (DESIGN-SYSTEM §2): a top bar with
source opening, chart tabs, timeframe, link group, layout and panel menus, a collapsible left
toolbar rail, a collapsible right panel dock that hides when no panels are open, a top-left price
readout over single charts (omitted in multi-chart split views where `WindowView` exposes no
per-pane rectangles), which moves the chart's legend below it through the Charts item, and a chart
context menu, which marks a toggle command that is on with a leading ✓, as the palette does
(engine ADR 0078). Input routes through `Windows::input` first (so reserved chords, shell menus,
panels and charts take keys before app keybindings), and a keymap command runs only when
`Routed::used` is false. When the shell opens a new window or splits a chart,
`AChart::apply_shell_effect` attaches candles from the parent chart's source or the sample source.
`Saver` snapshots the shell's binary layout state with `Host::save_shell_state` alongside the graph
and windows.

**Budget.** The host times each Draw with `monotonic_clock`, outside the journal, against the
engine's budget of 2 ms (`DRAW_BUDGET_NANOS`). A series over it in 60 frames running is reported
as a problem, and `run_windows` ends each frame once every window drew.

**Problems.** A series that can't start, bind, read its outputs or draw, or that runs over its
budget, is a problem the series instances keep until the app takes them, after each window
draws. The whole message goes to stderr. Each window that shows the series, by the charts it is
placed on, shows a few words on a raised surface at its foot, such as "Candles failed" or "Data
doesn't fit", in the theme's surface, border and text tokens (DESIGN-SYSTEM §4). A bundled
series goes by its name, and any other by "Series" until manifests carry a name for people
(engine #444). A problem that lasts until the series' kind, settings or outputs change (it
can't start, its kind is missing, Bind fails, or its outputs don't fit) stays until the series
binds again or goes. A failed Feed or Draw, or a slow Draw, shows for 5 seconds. A Draw that
fails the same way again isn't reported again until a Draw works.

A debug build optimizes the engine crates on the host's side of a Draw, so the budget measures
what a release build does there and "Candles slow" isn't a false alarm while developing.

## 12. The source picker

The `open` command, bound to Ctrl+O (⌘O on macOS), opens the source picker in the window with
the keyboard, on the chart that has its focus (#1, engine ADR 0067). That chord opens a file in
nearly every app, and here it opens what a source can load. The user can rebind it in
`preferences.toml`, as any command.

**Sources.** The picker has a tab for each loaded plugin that provides `source.catalog` in a
version `^0.1` takes, from `Bus::providers`: the pinned ones first, in pin order, then the rest
in the order of their ids. It opens at the tab of the source the chart shows, or the first. It
starts that source's catalog and those of the first four pinned sources with
`Host::open_catalog`, with the plugin's section of `preferences.toml` as your defaults, and asks
each for its first page. Each catalog runs a plugin instance and may reach the network, so the
catalogs of later pins, and of other tabs, start when the user moves to them. Closing the
picker stops them all with `Host::close_catalogs`. Each catalog keeps its store in
`catalogs/<id>` in the data folder, outside every workspace. A tab shows the plugin's id until
manifests carry a name for people (engine #444).

**Pins.** The `pin` command, bound to Ctrl+P (⌘P on macOS), and a secondary click on a tab pin the
tab after the pinned ones, or unpin it, and the tabs take their new order at once (#37). `pin` is
an app command like `open`, so the user can rebind it. It acts only while the picker is open: the
app looks it up in the keymap before the picker takes its window's keys. It is a toggle (engine
ADR 0078): while the picker is open, `AChart::sync_toggles` sets it on or off with
`Host::set_app_command_state` by whether the tab the user is on is pinned, and clears it when the
picker closes, so menus and the palette can mark it. The pins are the app setting `picker.pinned`
in `[app]` of `preferences.toml`: plugin ids in pin order, between spaces.
It lives in a schema of its own, `picker::PICKER_STATE`, which the app doesn't pass to the settings
pages, since users never see ids (SETTINGS.md §1). The picker writes it alone with
`Preferences::set_app_value`, and takes it out with `reset_app_value` once nothing is pinned, so a
pin leaves the rest of `[app]` as it was (engine #480). A pin whose plugin isn't loaded keeps its
place and has no tab. When the user removes a plugin in the plugin manager, its pin goes too, since
no tab is left to unpin it from. A bundled source can be pinned like any other. A pinned tab has a
small square in the accent colour in its top right corner. If the file can't be written, the pins
stay as they were and the status line says Not saved for 5 seconds.

**Searching and paging.** What the user types goes out to the tab the user is on at the first step
that passes without a key, so a burst of keys sends one query. Each tab keeps its own list, for the
query it was asked; moving to a tab whose list is for another query asks it again. Each request asks
for 50 entries, and the next page is asked for once the highlight is 10 rows from the end of the
list. The app checks each entry against the plugin's settings schema (`check_entry`) and shows one
that fails faint; it can't be opened. The engine reads no clock, so the app keeps the time: a page
not answered 10 seconds after it went out shows as Unavailable, and its `Reply` is dropped, which
drops an answer that comes later. A source's problem shows as a "Needs …" label (Needs network,
Needs storage, Needs API keys and so on), Not allowed, Unavailable, Failed, or Didn't start after a
restart that failed, with the source's message after it. Enter tries again when nothing is listed. A
catalog that stopped, such as one that trapped, starts again with the next request.

**Refusals.** When a catalog answers `Denied` after the host refused one of its calls for want of a
permission (`Host::catalog_refused_permissions`, engine #481), the status line names the first
permission refused, such as Needs network or Needs storage, with the source's message, and a Review
control at its right end, in the accent colour (#41, engine ADR 0067, ADR 0059). A `Denied` with no
such refusal is only the source's word: the line shows Not allowed and its message, with no Review,
and Enter tries again. The message is plain text: the picker takes out control characters, line
breaks and the bidirectional marks, embeddings, overrides and isolates, and clips it where Review
starts, so a message can't break the line, reorder it or draw over the control. A click on Review,
or Enter when nothing is listed, opens the permission prompt for the plugin, as the plugin manager's
Review does; with entries listed, Enter opens the highlighted one. A notice on the line, such as
Can't review, leaves the control, and Enter still reviews. The picker stays open under the prompt,
and shows again as it was when the prompt closes. If the plugin can't be reviewed, such as one no
longer installed, the status line says Can't review. A bundled plugin's grants come from the bundled
table, so its line has no Review, and Enter tries again. A review that changes what the plugin may
do applies at once (#57): `Trust::settle` calls `Host::set_approval`, which restarts the plugin's
nodes and its open catalog with the new grants, and `Picker::regranted` asks the new catalog for the
query's first page. The requests the old catalog held fail later and reach no tab; the picker
dropped them. A catalog that doesn't start again shows Didn't start. The restart of the plugin's
nodes is a step of the history, so the window offers its Undo toast, as the plugin manager's review
does.

**Keys.** Typing searches, Backspace deletes, the arrows, Page Up, Page Down, Home and End move the
highlight, Left and Right choose the highlighted entry's timeframe, Tab and Shift+Tab move between
sources, Ctrl+P (⌘P on macOS) pins or unpins a source, Enter opens the entry and Escape closes the
picker. A click on an entry opens it, a click on a tab moves to it, a secondary click on a tab pins
it, the wheel moves the highlight and a click outside closes the picker. Only the picker's window
sends it input; the other windows work as before.

**Opening an entry.** `charts::open` makes one undo step of three edits. `Host::open_entry`
loads the entry in the chart's source, or adds a new source the chart owns if it has none, so the
sample source stays for the other charts, and sets a symbol entry's symbol and timeframe on the
chart. The chart's candles then read the new source's bars (§11); a source of another plugin
in the chart's place takes them over by itself. An entry that names no symbol leaves the chart's,
or gives a chart with none its source's (`charts::name_charts`), as a new or split chart gets. Last, `Windows::set_symbol` sets the symbol on
the charts linked to the chart and publishes it on `symbol.1`. One undo takes all three back.
Loading the symbol in linked charts' own sources is #27. If the entry doesn't open, the picker
stays open and shows why in a few words for 5 seconds, and the whole error goes to stderr.

**Drawing.** The picker is drawn as a popover over the chart: a tab for each source on a track, the
search field with the 2 px focus ring, up to 12 entries with `color.list-rule` between them and a
status line, in the theme's surface, selected-row and selected-option tokens (DESIGN-SYSTEM §3, §4).
When the tabs don't all fit, the strip moves so the chosen one shows. `picker::draw` reads only a
snapshot of the picker, so it can move to an `achart-ui` panel once panels exist (engine #300, #303)
without changing the model.

## 13. The window icon

Every window shows the brand mark in white on a rounded tile of the brand teal (DESIGN-SYSTEM
§6), which reads on light and dark title bars alike, in its title bar and, on Windows, the
taskbar. macOS and Wayland take the icon from the app bundle and the `.desktop` file instead,
which the installers will add (#4).

The app has no image crate ([ADR 0002](adr/0002-no-new-dependencies-in-a0.md)), so
`scripts/rasterise-icon.py` rasterises the tiles once with a headless Edge or Chrome, decodes
each PNG with Python's standard library, and writes raw 8-bit RGBA: `assets/brand/icon-16.rgba`
from `mark-16.svg`, `icon-24.rgba` and `icon-32.rgba` from `mark-24.svg`, and `icon-48.rgba` and
`icon-64.rgba` from `mark.svg`, each from the mark drawn for its size. The binary includes all
five with `include_bytes!` and passes them to the engine's `WindowIcon::with_rgba`. On Windows
the engine gives the title bar the smallest image that fills 16 pixels times the display's
scale, and the taskbar the smallest that fills 32 times it. So the title bar shows the 16 at
100% and the 24 at 125% and 150%, and the taskbar the 32 at 100% and the 48 at 125% and 150%,
each as drawn rather than a larger tile shrunk.

The same script writes `assets/brand/achart.ico`, the icon of the `.exe` itself, which Explorer,
the Start menu and shortcuts show. It holds the tile at 16, 24, 32, 48, 64 and 256 pixels, each
drawn from the mark made for its size (DESIGN-SYSTEM §6) and stored as a PNG. On Windows,
`crates/achart/build.rs` embeds it with `winresource`
([ADR 0005](adr/0005-winresource-for-the-exe-icon.md)), along with version info: the product
name and file description "AChart", and the version from Cargo.toml. The build fails if the
resource compiler does. On other systems the build script does nothing.

Run the script again after the mark changes, and commit the new files.

## 14. Undo and redo

The `undo` command, bound to Ctrl+Z (⌘Z on macOS), takes back the workspace's last step, and
`redo`, bound to Ctrl+Shift+Z (⇧⌘Z), makes the last step taken back again (SETTINGS.md §6). Both
chords are `primary+z` and `primary+shift+z`, and the user can rebind them as any command. There is one history per workspace, the
graph's (engine ADR 0045), and it is saved with the workspace, so an undo after a restart takes
back the last step before it.

Each walk goes through `Host::undo_with_preferences` or `Host::redo_with_preferences`, which
also walk the changes a step made to your defaults in `preferences.toml` (engine #615), then hands
the step's app edits to `Windows::walked`, which lays the windows out again, before the app would
apply its own. The app records no app edits of its own yet, so any `walked` hands back come from a
later version and are skipped. A window the walk closed takes its notice and its toast with it,
and the picker closes if its window or its chart went. With nothing to walk, nothing happens.

A step that would close the last window, which only a workspace saved before the start's repair
can hold, is walked back at once, so an undo never leaves the app without a window. The app
compares the windows before the first walk with those after the second, so the window keeps its
notice and its toast. `Windows::walked` opens it again as a new window, though: its charts show
every bar, since viewports stay out of the history, and its theme layer and its charts' are gone
(engine ADR 0066).

**The toast.** After an undo the window where the key was pressed shows "Undone" with a Redo
button, and after a redo "Redone" with Undo; the button walks the other way. One toast shows at a
time, centred above the window's foot and above a series problem's notice, and goes after 6
seconds of the pointer being elsewhere. A walk that fails shows "Couldn't undo" or "Couldn't
redo" and reports the error in full. The toast keeps the graph's revision after its walk and
goes as soon as the revision moves on, so its button never walks back an edit made after it.
SETTINGS.md's toast names the action, as in "Undone: hollow up candles"; the history's steps
carry no names yet, so the toast says only "Undone" until they do.

Two of SETTINGS.md §10's toast rules wait: it pauses while focused, but the app has no keyboard
focus outside the picker yet, and its button has no pressed state, since a press acts at once.

## 15. Settings screen

`settings_ui` draws AChart's settings screen over a window on top of the engine's
`SettingsScreen` forms and `achart-ui` (SETTINGS.md, #16). The host-reserved `primary+,` chord
(and the `settings` app command) opens Full mode with sidebar navigation across Search (with live
in-place field controls and nearest-term suggestions), Changed, App, This chart (every series owned
by the focused chart plus every node owned by it or feeding its series) and All charts (every
loaded plugin with a settings schema). `ShellEffect::OpenSettings` opens Quick mode for one object
at `View::Primary` with an "All settings" switch to Full mode.

Every page shows human-readable plugin names and jargon-free scope labels. App settings read only
`SETTINGS`, so internal `[app]` keys in `preferences.toml` such as `picker.pinned` never appear in
Settings, Search or Changed. Changed enumerates every set layer across a chart's stack, including
overridden values, so no non-default setting is hidden.

Each edit applies live without an Apply button: theme, overlay and mode edits rebuild the theme
stack immediately, shell edits swap the active shell, plugin defaults go through
`Host::set_your_defaults`, which saves them to `preferences.toml` and the workspace's copy as one
step of the history, layered chart edits update the graph in one undo group, and Reset chart
clears chart layers, object layers and applicable symbol or timeframe rules in one labeled undo
group. Live edits show an Undo toast inside the settings window, drawn on top of the dialog. App
setting edits, which no plugin owns, keep a single-step `PrefUndo` so Undo and Redo also reach
`preferences.toml` until a newer graph edit advances the revision. An edit of a default or a chart
value to the value it already holds makes no step, since the graph's revision doesn't move, so it
shows no toast and leaves Undo with the app setting edit before it. Trust screens always sit
above Settings and take input first.

Some SETTINGS.md items wait on later PRs and engine issues: opening Settings as Full screen or in
its own window, presets and share-file import/export, and pixel-level Inspect. App settings still
undo outside the history (SETTINGS.md §12).

## 16. Checks

CI runs on every pull request: clippy, tests, the bundled theme check (`scripts/check-themes.sh`)
and docs on Linux, Windows and macOS; formatting, `cargo deny`, `cargo shear`, the plugin build
with its budget, the wasm32 clippy, the settings schema lint, spelling and the prose check on
Linux; and the commit message check on a pull request's commits. The schema lint
(`scripts/check-schemas.sh`, exceptions in `plugins/schema-lint.toml`) also runs as a test over
the bundled plugins, so `cargo test` catches a bad schema before CI does. `lefthook install` runs
the same checks as git hooks. Mutation tests and the slowest checks run locally.
