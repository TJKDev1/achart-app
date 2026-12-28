# AChart architecture

How the app is put together today, at the A0 skeleton. [VISION.md](VISION.md) describes where
it is going, and [adr/](adr/README.md) records why the app's own decisions went the way they
did. When a change makes a section here wrong, fix the section in the same pull request.

## 1. The parts

```
achart-app
├── crates/achart       the host: the `achart` binary, GPL-3.0
├── plugins/<id>        first-party plugins, one crate each, MIT OR Apache-2.0
├── plugins/account-view what the trading panels share, a library (§21)
└── test-plugins/<name> plugins only the tests load, such as a source with a catalog
```

The host is small on purpose. It finds the data folder, loads the bundled plugins, opens the
workspace, opens a window and saves. Everything a user sees inside the window is meant to come from
plugins written against the engine's public plugin API, the same API anyone can use (VISION §3).
Today that is two sources, `src.sample` and `src.kraken`, four series, `chart.candles`,
`chart.line`, `chart.oscillator` and `chart.volume`, two indicators, `ind.ma` and `ind.rsi`, a
drawing tool, `tool.trendline`, a panel, `panel.watchlist` (§19), and `shell.default`, which lays
out every window with the Workstation layout. The engine's `ChartView` lays each chart out and draws
the series the graph places on it. `broker.paper` (§20), `panel.positions` (§21) and `panel.ticket`
(§22) aren't bundled yet.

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
| `achart-palette` | The chart the command palette tells an Ask provider about (§17) |
| `achart-core` | Node ids, timestamps and the saved graph |
| `achart-draw` | Draw commands, theme tokens and input events |
| `achart-view` | The chart layout a window shows and saves (engine ADR 0058) |
| `achart-sdk` | Used by plugins only, to export a node, series or shell to the host |
| `achart-ui` | Used by `shell.default`, `panel.watchlist`, `panel.positions` and host screens (settings and trust-mark setup) for widgets built on theme tokens |
| `achart-market-series` | Used by `chart.candles` only, for the engine's candles |
| `achart-indicator-maths` | Used by `ind.rsi` only, for the maths ChartScript's `rsi` runs too |
| `achart-indicators` | Used by `ind.ma` only, for the engine's simple and exponential averages |
| `achart-host-wasmtime` | Used by tests only, to build a plugin for wasm32 and run it |
| `achart-series` | Why a series' outputs don't fit, which the notices read (§11) |

`Cargo.toml` pins every engine crate to one commit of the engine's `main`. Moving to a newer
engine is a pull request that changes the pin. The README explains how to build against a local
engine checkout instead.

When the app needs something the engine lacks, it goes into the engine first. The app doesn't
copy engine code or reach into its private modules.

## 3. Start-up

`main` in `crates/achart/src/main.rs` runs these steps in order:

1. Find the data folder (§4).
2. Create a `Host` with a fixed random seed, plugin storage in the workspace folder and storage
   for the source catalogs in the data folder (engine ADR 0067), each plugin limited to 1 MiB
   in each, then read `preferences.toml` from the data folder and hand it to the host with
   `Host::set_preferences`, before any node is added or a shell starts.
3. Load the bundled plugins the user didn't remove (§5), then the plugins they installed (§6).
4. Open the workspace, or start a new one (§7): the folder `achart --workspace <folder>` names,
   or else where the user was, the newest recent workspace that is still there and no other run
   has open, or else `workspaces/default` in the data folder, or a `default N` if other runs
   hold it (§15).
5. Open the windows the workspace saved, or one window with a new chart if it saved none. Each
   chart draws candles of the source an entry opened on it (§12), or of the sample source
   (§11), or nothing if it has neither. What steps 4 and 5 add goes in one repair, outside the
   undo history (§7).
6. Load `trust-mark.toml` from the data folder into `Host::set_trust_mark`, or open first-start
   trust mark setup if missing or unreadable (§6).
7. Set the host-reserved chords (`primary+s` to save, `primary+,` to open settings, the engine's
   default Shells chord for the plain-window escape hatch, Shift+F10 and the Menu key for keyboard Inspect, and
   F6 and Shift+F6 to cycle focus between the chart and panels),
   build the keymap and start the shell chosen in `preferences.toml`.
8. Hand the host and the app to `run_windows`, which steps the graph every 250 ms and draws.
   Every window has the brand mark as its icon (§13).

The host owns the preferences from step 2 on (engine #661). The app reads and changes them with
`preferences::of` and `preferences::of_mut` (`crates/achart/src/preferences.rs`), which wrap
`Host::preferences` and `Host::preferences_mut`. The app's settings, the picker's pins, the
keybindings and your defaults, including the host's own edits of your defaults and their undo,
all write that one `preferences.toml`. A workspace switch (§15) keeps them, because they belong
to the data folder.

The shell setting defaults to `shell.default` (Workstation) and accepts `""` for plain-window
mode. A missing configured shell falls back to `shell.default`, and then to plain-window mode,
restoring saved layout state from the workspace when present. A shell plugin that stops, as one built
with an engine from before that can't read what the host sends it, leaves the plain window with its
charts. The host's bar there names it and has Restart, the menu to pick another shell and Plugins.

The windows use the engine's theme stack (engine ADR 0060), defaulting to `achart`. The `theme`,
`overlays` and `mode` settings in `preferences.toml` read theme files from two folders: the
`themes` folder beside the executable (AChart's bundled themes, staged from `assets/themes/*.toml`
by `scripts/build-plugins.sh`) and the `themes` folder beside `preferences.toml` (themes the user
added). By default the windows follow the system's mode, and dark where the system doesn't report
one (X11). Older preference values of `default`, `light`, `dark` or `color-blind` resolve to
`achart`, keeping any saved mode or overlay. `theme.toml` beside `preferences.toml` and in the
workspace's folder hold changes on top. A theme file the app can't read is left out and reported on
stderr.

A font family a theme names is looked up in the engine's font registry, which holds Inter, then
among the system's installed fonts (the engine's `system-fonts` feature). The app registers no
font of its own, so the generic `mono` and `serif` families draw in Inter.

The app writes diagnostics to stderr. Plugin load problems, workspaces it couldn't open or
moved aside and history lost in a repair also go to the engine's `Dialogs`. The queue belongs
to `AChart` and shows the same messages over every window. A trust screen draws above them and
takes input first. Otherwise, while a message is open, only the dialog gets pointer, wheel,
touch and key events. Text input stops and the pointer becomes an arrow. Workspace and repair
warnings come first. After 29 plugin or skipped workspace reports, the last message counts the
rest. The log keeps the details; there is no log screen yet. The status bar shows the source, its
connection state and the time zone.

If preparation fails before `run_windows`, for example because a required plugin is missing or
every default workspace is taken, `FailedLaunch` opens one window with an empty host. Dismissing
the last message closes it. The process returns the original error.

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
├── recent-workspaces         the workspaces the app ran lately (§15)
├── catalogs/<id>/            what each source's catalog stored, outside every workspace
├── locks/<hash>.lock         a lock on each workspace a run has open (§15)
├── plugins
│   └── <id>
│       ├── plugin.wasm       a plugin the user installed (§6)
│       └── grants            what the user approved for it
└── workspaces
    └── <name>                a named workspace; the first is `default` (§15)
        ├── workspace.json    the graph and the windows, with each chart's layout
        ├── theme.toml        the workspace's changes to the theme, if it has any
        └── plugins/<id>/     what each plugin stored, or stores-<number>/<id>/ after a copy
```

`workspace.json` names the folder of the stores (engine ADR 0096). A copy of a workspace has its
stores in `stores-1`, as has a new one that replaces a damaged one at the start; one that replaces
it on a switch keeps `plugins`. If the folder it names is gone, the app reports that and the
plugins start without their data.

## 5. Bundled plugins

`scripts/build-plugins.sh` puts each first-party plugin's module in a `plugins` folder beside
the `achart` binary, named `<id>.wasm`. An installer will put them in the same place (#4).

Anyone who can write to that folder can drop a module into it, so being in the folder doesn't
make a plugin trusted. `bundled::table()` lists the plugins the app ships, and for each one the
permissions the app grants it and whether the app requires it. A module loads with the
permissions its manifest asks for that the table also lists, compared whole: a grant of the
network to one host doesn't cover a request for two. A swapped module that asks for more gets
no more, and a module whose id isn't in the table doesn't load at all
([ADR 0003](adr/0003-bundled-plugin-grants.md)).

The app loads the modules in byte order of their file names, so the order is the same on every
run. A module that can't be read, has no valid manifest, isn't in the table or fails to load is
skipped and reported, and the rest still load. If a required plugin is missing afterwards, the
app lists the missing plugins and stops. The log points to `scripts/build-plugins.sh`.

| Id | Grants | Required |
|---|---|---|
| `src.sample` | none | no |
| `src.kraken` | `net` to `api.kraken.com` and `ws.kraken.com`; `storage`, for its catalog's copy of the pair list | no |
| `chart.candles` | none | yes |
| `chart.line` | none | no |
| `chart.oscillator` | none | no |
| `chart.volume` | none | no |
| `ind.ma` | none | no |
| `ind.rsi` | none | no |
| `shell.default` | none | yes |
| `tool.trendline` | none | no |
| `panel.watchlist` | `bus`: publishes on `symbol.1` and `watchlist.edit.1` | no |

A series plugin loads with `Host::load_series_plugin`, as a kind of series rather than of node.
It gets no permissions whatever its row says, since the host refuses every call a series makes
(engine ADR 0065). The host keeps the settings schemas of node plugins only, so the load keeps
each series plugin's, which a new series of it starts from.

A tool plugin loads with `Host::load_tool_plugin`, as a kind of drawing, and gets no permissions
either (engine ADR 0048). The host doesn't keep its manifest, so the plugin manager reads it from
the module.

Plugins the user installs go through the permission prompt instead, and live elsewhere (§6).

**Removing and restoring (#74).** The plugin manager can remove any bundled plugin. The removed
ids are the app setting `plugins.removed` (`removal.rs`), which no settings page shows. The
manager's rows come from the table, the manifest's roles and what the graph uses
(`removal/rows.rs`), so a new bundled plugin needs only its table row, and its icon and summary for
the manager (`bundled::icon`, `bundled::summary`). To remove a `required` plugin
the user types its name. For any other, the setting `confirm-removals` says when the manager asks:
always, by risk (the default, only if something uses the plugin) or never.

Neither a removal nor a restore needs a restart (`app/removal.rs`):

- **Removing** saves the list, stops the plugin if it's the running shell, and calls
  `Host::unload_plugin_keeping`, which keeps the plugin's nodes and series in the workspace. If
  another plugin needs it, it runs until quit.
- **Restoring** loads the module, which builds the nodes again, and starts the configured shell
  if it came back. The load runs on the main thread, and the app has no module cache yet (#133),
  so the windows stall while the module compiles.

Neither is an undo step, and Undo in the manager's toast is a restore. While a plugin is removed:

- A split draws what its parent draws, so both come back with the source. Only a new window falls
  back to the sample.
- An indicator waits for the plugin of the source its chart draws, or of another indicator it
  reads. It doesn't wait for a source its chart no longer draws.
- An edit that closes a window or opens an entry on a chart changes what those charts own as if
  the plugin were there. When a chart closes, a source that another chart draws becomes that
  chart's. When an entry opens on a chart, a split that isn't linked to it keeps its symbol and the
  source it draws, and the chart gets a source of its own. A chart's indicators follow it to its
  new source. The host can't edit a node it only keeps, so the app loads
  the plugin for the edit alone, with no permissions and no step meanwhile (`AChart::with_kept`). All
  of it is in the user's own undo step. A plugin that a loaded one needs stays out, since the host
  wouldn't unload it again.
- The engine closes a pane for the shell without asking the app. So right after the shell's call
  the app takes that close back and makes it again, as one step, with the plugin loaded for it
  (`AChart::keep_closed`). With the plugin loaded the engine's close stands.

So a restore usually has nothing to put right, and undo and redo walk only the user's steps. A
restore still tidies up what such an edit couldn't, because the plugin didn't load for it
(`sources::tidy`), since a source keeps its feed even where no chart shows it. In one undo step it
gives each source without an owner to the chart that draws it, or removes it if nothing reads it,
points each chart's indicators at what the chart draws, whichever chart owned the source they read,
and removes a source its chart replaced. The user didn't make that step, so undo and redo walk it
with the one before it, and none of them makes an edit. If the tidying removed a source whose chart
closed steps earlier, one undo goes on until that chart is back, and one redo makes it all again.
If the history no longer holds that close, everything is walked back and a toast says "Couldn't
undo". The source comes back without its owner. Giving it one is an edit, which would drop what can
be redone, so the app does it at the first step with nothing to redo. Opening a workspace tidies up
in its repair (§7). Restoring Sample also gives candles to each chart that opened without a source,
as the step "Sample restored". A removed tool's drawings stay in the workspace, hidden.

At the start `removal::load` loads each removed plugin and unloads it before the workspace opens,
so the host knows its name and the app the settings schemas of its series. A removed plugin gets no
node, catalog, shell or host call. Loading a series plugin does bind it once, with its default
settings, to learn whether it's a chart type. A required plugin's module has to be there even while
the plugin is removed. Without the sample source, a new workspace's chart stays empty until the user
opens something on it. A new chart gets no volume without a source or with volume removed.

The user can restore a plugin from a chart that can't draw without it, from the palette
(`plugins.restore.<id>`), or in the manager, which its shortcut and the host bar's Plugins button
open even with no shell. A shell isn't told of the restore commands and can't run them, since it
would bring back the plugin's permissions without the user. While a required plugin is removed the
app also lists the command `plugins.removed`, titled such as "Candles removed". `shell.default`
shows it as a mark in the status bar that opens the manager. While any chart has lost its prices
with a removed plugin, required or not, the app lists `plugins.prices-removed` too. The shell's
readout then shows no number, since the engine would give another series' value, such as volume.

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
can be clicked. If the user approves, the plugin is installed and, unless a plugin with its id
already runs, starts loading. Dropping a `.wasm` file on a window would install it as the argument
does, but the engine doesn't pass dropped files on yet.

A drawing tool loads with `Host::load_tool_plugin`, which compiles it on the event loop. The
windows wait for it, and then show Installed or Install failed, never Installing. The app refuses
a tool that also has another role, and one whose id is over 55 bytes, since `tool.use.<id>` would
be too long for a command's id (`bundled::tool_problem`): the install says why and stores
nothing, and the start skips one that is already installed.

Any other module compiles on a worker thread with `Host::begin_load` (engine #519), so the windows
keep drawing, and the window the prompt was in shows the notice Installing until the engine passes
the result to `AChart::plugin_loaded`. Then the notice says Installed, and the plugin's commands
join the keymap and its catalog gets a tab in an open picker, starting if it's the current tab, or
it says Install failed and the report holds the compile error. The plugin stays installed either
way, so the manager lists it. Installing stays until no install the window shows still compiles:
when one of two ends, its result shows over Installing, which comes back after it. Plugins with
different ids compile side by side. Approving the same plugin again while it compiles starts its
load again with the new file and answers. A review in the manager while the plugin compiles starts
its load again with the new answers (`Host::cancel_load`, then `begin_load`), and a removal cancels
the load. Closing the window doesn't stop the load, since the plugin is installed already and the
next start would load it anyway; only the notice goes with the window. A switch to another workspace
mid-compile drops the window the install shows in, whose key a new window may take, so the install
still ends and is recorded but shows no notice. The bundled plugins and those installed before still
load synchronously on start (§5).

The `plugins` command, bound to Ctrl+Shift+X (⇧⌘X on macOS), opens the engine's `PluginManager`. The
app's commands go into the engine's `Keymap` with the plugins' commands, so the user can rebind the
key in `preferences.toml`. Every app command's chord holds the engine's primary modifier, `primary`
in `preferences.toml` (engine #474): Command on macOS, as its apps' shortcuts do, and Control
elsewhere. A `[keys]` line for `primary+o` binds or frees the same keys on every platform; one for
`control+o` names Control on macOS too. The manager lists the bundled plugins that loaded under
Built in, with those the user removed (§5), above the plugins the user installed. Click a name for
the plugin's page: its permissions, why it stopped if it did, and its log, which follows the host's
after every step (`Trust::read_log`), with its times in UTC. The engine's manager doesn't say where
its field for a plugin's name is, so the app reports a text area in the window's middle while the
manager is open, without which no typed text arrives.
Install closes the manager and shows how to run `achart --install plugin.wasm`. The engine's
native dialogs only pick workspace folders and share files.
After a removal or a restore the app lists the plugins again in the open manager instead of opening
a new one, since the manager ignores the rest of a double click by where and when the last press was.
Its times come from a clock that never goes back (`ManagerClock`).
From the manager the user reviews an installed plugin's permissions in the prompt or
removes the plugin. The prompt keeps the manager, which shows again as it was, such as on the
plugin's page. A review that changes what a running plugin may do applies at once:
`Host::set_approval` restarts the plugin's nodes in one undo step and its open catalog
(engine #364). If it had nodes, the window shows the Undo toast "<plugin> restarted" for that
step, and the notice "<plugin> removed from chart" if some didn't start with the new grants and
went (`AChart::restarted`). An upgrade of a running plugin takes effect at the next start.

If an update bundled the same id, deleting the skipped install leaves the bundled plugin alone.
Otherwise, after deleting an install, the manager calls `Host::unload_plugin`. The host cancels
a pending load or stops the plugin and removes its nodes and series in one undo step. The app
drops its pin, closes the picker and rebuilds the keymap. If anything left the chart, the
manager closes to show the notice and Undo toast. Undo restores chart entries without
reinstalling the plugin. The host keeps the restored nodes and wires in the workspace as on
open (§7) until the plugin is installed again.

If another loaded plugin needs a service only this plugin provides, the manager names the
dependents and asks before deleting the install. Even after confirmation the host refuses to
unload the provider. The manager closes and a notice says why it runs until quit. If the
running shell or an open repair blocks removal, the notice says the plugin stays active until
quit and the log gives the reason.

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
  whose plugin isn't loaded is left out and reported. The engine upgrades node and series settings
  on open. If it creates layers for older nodes, migrates layers or rewrites cached settings,
  the app marks the workspace unsaved so the next save keeps those changes. Every saved window
  opens again with its key, its size and place on the screen (engine #334; one on a monitor
  that's gone moves to the primary one), and its charts, each with the range the user panned and
  zoomed to, its panes, link group and symbol (engine ADR 0066). A chart that showed every bar
  still does as new bars arrive. Charts saved without series get the candles of
  §11, and a chart saved without a symbol gets its source's (`charts::name_charts`): `SAMPLE` for
  the sample source, or the symbol of a chart drawing the same source. Naming it there drops the
  saved undo steps that touched that chart. Each of the graph's charts no window shows, which an
  older file can hold (engine ADR 0066), opens in the window of its graph window after that
  window's last chart, or in a new window of its own, showing every bar, so no chart or source the
  user had is lost or runs unseen.
- **A new workspace.** With no `workspace.json`, the app adds a node of `src.sample` with the
  settings from `preferences.toml`, which also gives the workspace its copy of your defaults for
  `src.sample`, and opens one window with a chart of every bar, whose symbol is `SAMPLE`, and an
  empty watchlist beside it (§19).
- **A damaged workspace.** If `workspace.json` isn't text, isn't valid workspace JSON, or its graph
  doesn't load, what happens depends on where it is:
  - A named workspace, in the data folder's `workspaces`, holds nothing else, so its whole folder
    is renamed to `<name>.damaged`, such as `default.damaged`, or `.damaged.1`, `.damaged.2` and
    so on, never over an older one. Renaming it back restores the old workspace whole. Then the
    app starts a new workspace there and shows the old one's new path in a dialog. If the rename
    fails, the app leaves the file alone and either tries another folder or stops (§15).
  - Outside the data folder the app never moves or deletes anything; a `workspace.json` it can't
    open there is refused. The folder may be the user's own, and its `workspace.json` another
    program's file. A dialog reports the refusal. The folder stays as it was, whatever the
    reason the file didn't open: damaged, newer or another program's.
- **A workspace the app leaves alone.** A file of a format version newer than this engine reads may
  come from a newer app, and saving over it would lose what the newer app keeps. The app leaves
  the folder as it is, starts a new workspace that it never saves, and shows a notice in every
  window that shows no other, until it quits. Its report names the folder and says to move or
  delete it to start a new workspace. A file the app isn't allowed to read is left alone too.
- **A workspace another run has open.** A run never opens a workspace another run holds
  (§15). If `--workspace` names one, the run starts a new workspace it never saves, as for a
  workspace it leaves alone, and every window says so.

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

A saved workspace that has no sample node gets one added, as a new workspace does, unless the
user removed the sample source.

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
A dialog reports how many steps the repair dropped. `workspace::lays_out` reads the windows each
app edit names with the engine's `layout_edit_windows` (engine #473), which gives none for a
later tag that `Windows::walked` skips too, so such an edit never counts. A kept step of such a
tag, such as `achart-desktop.layouts.2` from a later version, is harmless: `walked` skips it, so
it can't lay a window out at all, and the windows only follow the graph.

If the graph was edited before the open, it refuses the repair. The app reports that and starts
anyway, with the fixes as ordinary steps an undo can take back.

## 8. Saving

`app::Saver` saves the graph, every window with its charts' layout, and any running shell's
saved state (`Host::save_shell_state`) into the workspace folder.

**Autosave.** Every five minutes, the app saves if the graph, the windows or the shell's saved
state changed since it last saved or opened them. For the graph it compares the graph's revision, a
counter that every edit, undo and redo moves and that new bars leave alone, so the check costs the
same however large the graph grows. The windows and shell states are a few kilobytes, so it keeps
what it saved and compares them whole; a pan, a zoom or a layout change counts, and the crosshair
doesn't. A crash loses at most five minutes of work, or more while a selected Add row shows on the
chart, since the autosave waits for it (§17). A new workspace has never been saved, so its first
autosave always writes. A failed autosave is reported, and the next one tries again. A new paper
account isn't left to the five minutes: the first step after it saves, and another one every five
seconds after a save that failed (§20).

**On close.** `MultiWindowApp::close_requested` gets the host, so closing the last window saves
there and then, and the window closes once the save is written. If that save fails, the window
stays open and the error is reported; closing it again quits without saving. Closing a window
that isn't the last closes it without a save, and the next autosave leaves it out of the
workspace. `Windows::close` removes the graph's window for it too, with its charts and the
sources and series they own (§11, §12), so the sources stop. It records the window's layout in
the same undo group, so one undo opens the window again with its charts, sources and series,
showing every bar. The pan and zoom and the window's theme layer don't come back.

**On quit.** Quit in the macOS app menu ends the app with its windows open, so
`MultiWindowApp::exiting` saves the workspace instead. It takes back the palette's preview first,
and reports a save that fails, since nothing can keep the app open by then.

## 9. Each step

Before each step the app:

- drops the step's journal, since nothing reads it yet;
- wakes every source, each node with no inputs: the sample source, which adds a bar for each
  interval that started since the last one, and the sources entries opened (§12), such as one
  whose wait to reconnect is over or whose connection went silent. A timer brings the steps, so they
  come while nothing arrives and nobody touches the app, and a source that no chart draws gets them
  too;
- while the source picker is open, sends it the query or page it waits for, steps the catalogs
  and takes their answers (§12);
- while the command palette is open, runs its Enter that waits for catalogs and ticks its
  providers (§17);
- gives the host the symbols of a watchlist on screen to quote (§19);
- takes down a series problem that showed for 5 seconds (§11), and the toast of an undo or a
  redo once it showed for 6 (§14);
- autosaves, as §8 says.

A step that fails doesn't close the app: the chart keeps the last bars it had, and the next step
tries again. The same failure at every step is reported once, until a step succeeds.

## 10. Plugins and their build

Each first-party plugin is a crate in `plugins/<id>/`, where `<id>` is the plugin's id, such as
`src.sample`. It is a `cdylib` and depends on `achart-sdk`. A series the engine already draws
natively also depends on the engine crate that has it, such as `achart-market-series`, and an
indicator on `achart-indicators` or `achart-indicator-maths`. It is licensed MIT OR Apache-2.0, so
authors can copy it into a plugin under any licence ([ADR
0001](adr/0001-plugin-crates-are-permissive.md)).

`scripts/build-plugins.sh` builds every plugin crate for `wasm32-unknown-unknown` with the
workspace's `plugin` profile, then copies each module beside both the debug and the release
binary, so `cargo run` and `cargo run --release` find them. The profile inherits `release` and
adds `opt-level = "s"`, fat LTO and `strip = "symbols"`; only the script uses it, so the native
app and the tests build as before. The `chart.*` series draw every frame, and at
`"s"` the candles' Draw took 30 to 60 % longer against engine ADR 0070's budget, so they build with
`plugin-series`, the same profile at `opt-level = 3`. The script also remaps the
workspace, cargo home and rustup home to `/achart`, `/cargo` and `/rustup` with
`--remap-path-prefix`, and fails if a module still holds `/Users/` or `$HOME`, so shipped modules
don't carry the build machine's paths in their panic messages. It gzips each module and fails if
one is over its budget:

| Plugin | Gzip budget (bytes) | Why |
|---|---|---|
| Default (`src.sample`) | 72,000 | Core, ABI and SDK baseline |
| `chart.candles` | 70,000 | Engine market-series candle drawing |
| `chart.line` | 68,000 | Single-value line series |
| `chart.oscillator` | 65,000 | The engine's line between two levels |
| `chart.volume` | 65,000 | Engine histogram drawing |
| `src.kraken` | 152,000 | Catalog, JSON reader and SDK network calls |
| `shell.default` | 198,000 | `achart-ui` widget library for the Workstation layout |
| `tool.trendline` | 38,000 | The engine's trend line; no node or settings |
| `panel.watchlist` | 171,000 | `achart-ui` widget library for the list and its menu |

Every plugin carries the engine's core, ABI and SDK, so the budget catches size creeping in while
it's still easy to take out. A change that grows a plugin for a good reason raises its budget in
the same commit and says why.

`scripts/wasm-clippy.sh` runs clippy on the plugins and the test plugins for wasm32, because the
SDK's exports exist only there. A plugin's tests run its native node and also build it for wasm32
and run that through the engine's test harness, so the module the app loads is tested too. The code
of `chart.line` is the engine's, which the engine's own `plugins/line` tests against the native
series; the app's tests check its id and settings, and that a chart draws candles through
`chart.candles`. That one wraps the engine's candles with an Up and a Down colour, each for the
body, border and wick that have none of their own, so its tests also check which part gets which
colour. `chart.volume` wraps the engine's histogram
with settings and a legend of its own, so its tests also check what it binds and draws.

A crate in `plugins/` that has no module yet says `module = false` under `[package.metadata.achart]`,
and the script and the schema lint skip it. Any other crate must build one.

To add a first-party plugin:

1. Copy `plugins/src.sample` to `plugins/<id>/` and rename the package.
2. Add a row to `bundled::table()` with only the permissions it needs.
3. Meet the plugin definition of done (DESIGN-SYSTEM §5).

## 11. The charts' series

A window's charts are the graph's charts, with the same ids, and the window's key is the id of
its graph window (engine ADR 0066). `Windows::open` adds both in one undo group with the
window's layout. A chart draws the series the graph places on it (engine ADR 0065), each a
`Series` of a kind, its settings, the outputs it reads, its owner and its placements.

Every chart gets one series of `chart.candles`, owned by the chart and placed on the first axis of
its first pane, which reads the bars of the source the chart owns, or of the sample source if it
owns none: the source's first output with a time key and `f64` columns `open`, `high`, `low` and
`close`, or its first output if none has them. It starts with the plugin's defaults under its
section of `preferences.toml` and records the schema version with those settings.
`charts::open_window` opens a window of such a chart as one undo step; opening an entry points the
candles at the entry's source in the entry's undo step (§12). `chart.line` draws the columns of a
plugin the user adds (§17).

**Moving averages.** `ind.ma` is one compute plugin with a type (SMA or EMA), a length and a source
column, which wraps the engine's `Sma` and `Ema` in `average.rs` alone. Its values are in the
column `ma` for either type, so its line keeps working when the type changes. A new chart has none.
The legend titles a line with a mark in its colour, the plugin's name and the length, as in `Moving
average 20`; naming the type waits for engine #943. A simple average sums each window afresh, so
200 bars over 10,000 rows would run out of the host's fuel for one request. `average.rs` hands a
long history over in pieces and asks for another update until it's done (`Context::update_again`).
The input comes whole with the first update and reading it costs fuel too, so that piece is smaller,
and an average can start on about 600,000 bars. A year of 1-minute bars is 525,600. While a long
average recomputes its history, its newest values are missing for a few steps.

**RSI.** `ind.rsi` is a compute plugin with a length and a source column, whose values are in the
column `rsi`, with two decimals whatever the source has. It runs `achart-indicator-maths` a bar at a
time, as ChartScript's `rsi` does, so the two agree to the bit. The node keeps the maths as it was
before the last bar, so a tick costs one bar, and a change further back works out every bar again,
20,000 bars an update (`Context::update_again`), as `ind.ma` does. Reading its input costs fuel
there too, with the same limit of about 600,000 bars. A bar without a value has no index, and the
next one carries on from the last value before it.

`chart.oscillator` draws it: the engine's line, with the band between the overbought and the
oversold level filled behind it, a line at each level, dashed unless the user picks another style,
and an axis that always holds 0 to 100. The colour and the levels are therefore the line's settings,
and the length is the node's. It is a plugin of its own because a compute plugin can't draw, and
levels in `chart.line` would show on every average and price line. The palette adds RSI in a pane of
its own at the foot of the chart, a quarter of its height, and draws it with a plain `chart.line` if
the user removed the oscillator. A chart that has an RSI already then keeps its pane, empty, until
the oscillator is back. An Ask plan draws all it adds with one kind of series, so it uses the
oscillator only if RSI is all it adds. The step of an add is named after what it adds, as in `RSI 14
added`.

**Removing an indicator.** `indicators.rs` lists the indicators of a chart: the nodes it owns that
read something, among them those the host keeps for a removed plugin. Removing one takes its series,
its node and the panes that leaves empty, in one undo step named after it, as in `EMA 20 removed`.
An indicator that reads it goes along, and the label says so first: `Remove EMA 20 with SMA 9`. If a
series or a node of another chart still reads the node, it goes to that chart. The nodes of a
removed plugin are built for the edit alone (`AChart::with_kept`), so a restore doesn't bring them
back. If any part can't go, such as a node whose plugin's file is missing, all of it stays, and the
window says `Couldn't remove EMA 20`.

Only a phrase that starts with a removal word finds a Remove row, so no other search can put one
first. `AppIntents::removals` gives them all: each indicator of the focused chart for `remove `, and
one row for every one of them. A phrase can only run a command the search has, and the search
matches every command it has with the text. So the app adds the commands for these rows only while
the text starts with a removal word (`AChart::offer_removals`), with ids and titles that no text
matches. "Remove from watchlist" comes and goes with them, after the indicators' rows, and also shows
for a text that names the watchlist, where Watchlist comes first.

While any chart has an indicator, the menu of a chart has Remove indicator, which gives that chart
the focus and opens the search on `remove `. One that the search only shows doesn't count. In a
window with several charts the rows and the toast name the chart as its tab does
(`charts::name_among`): `BTC/USD 1h`, or `BTC/USD 1h · 2` if another reads the same. An indicator's
settings page has Remove too, and goes on to its plugin's page. Hiding one, and buttons on the
legend, need the engine.

**Reconnecting.** The engine drops the wire into a node whose column its source doesn't have, and
nothing in it wires the node again. `charts::feed_readers` does: it feeds the bars a chart's candles
draw to the first input of each of the chart's nodes if nothing feeds it. When the chart opens
another source, it also moves the inputs that read the bars before. It runs when an entry opens and
after each settings edit, Reset chart and plan, in the same undo step. A node the bars can't feed,
such as an average of a volume the source lacks, starts over and shows nothing until a source or a
setting fits it again. A line that reads a column its node doesn't give, as after a reset, goes back
to the one it drew, or to the node's first.

**What a chart shows.** A new chart opens on its newest bars, 7.5 px each with room for four at the
right, and follows them (`workspace::starting_range`). So does one whose symbol or timeframe changes
while it is on fixed times. A saved chart keeps the range it had. Home shows every bar. A new
chart's price axis keeps 15% of the pane free above the prices and 7% below them
(`workspace::new_chart`), also when the shell splits it off or opens it in a new window
(`workspace::new_windows`).

**Last values.** The engine marks each series' last value: a dashed line across the pane at the
price, and a tag on the axis for it and for each average, in the line's colour. The app leaves both
on and doesn't set the time left in a bar yet.

**Volume.** A new workspace's chart also gets a series of `chart.volume`, which draws the `volume`
column of the same bars, coloured by direction with `color.volume-up` and `color.volume-down`. It
sits in the lowest 16% of the price's pane, on an axis of its own without labels whose margins
leave the rest free (engine #838), with a legend row such as "Vol 360" under the candles', in the
undo step that adds the chart. The candles come first in the graph, because the corner readout and
the first legend row are those of the pane's first series. The bars therefore draw over the
candles, and show them through their 28% opacity. A chart saved with volume in a pane of its own
keeps that pane.

`charts::show_bars` points a chart's volume at the candles' source, but never adds volume, so a
workspace saved before volume existed opens as it was, and a removed series stays away until an
undo. A chart that the shell splits off or opens in a new window has no volume: it starts with the
panes of `workspace::new_chart`, whose one axis is the price's, and the app doesn't add volume's to
it yet. If the plugin isn't loaded, a new workspace's chart has no axis for volume, and a saved
chart with volume opens without the bars. A source without a `volume` column shows no bars, and
`notice.rs` drops the problem the engine reports for it.

**Drawing.** Each window draws through `Windows::draw_window`, which calls `Host::before_frame`
to start, bind and feed every shown series, asks the running shell for the window's items (or
draws the plain-window host bar when no shell runs or the escape hatch is open), draws each chart
and docked panel, and overlays host marks. A chart draws a series again only when its frame, rows
or settings changed. Behind the series the engine draws a grid line at each axis tick, in both
directions, from `color.grid` and `dash.grid`; the app has no setting for it yet. While a trust
screen, a dialog, the search, Settings or the source picker lies over a window, it takes the pointer.
The first draw with it takes the pointer off the window (`AChart::leave_covered`), or the last chart
would keep its crosshair and stay marked for the shell.

**Shell.** `shell.default` implements the Workstation layout (DESIGN-SYSTEM §2). The top bar's left
groups, with an upright divider between each two, are the symbol, which opens a source, with the
source's name muted after it and chart tabs when the window has two or more charts; the timeframes
the chart's source has, 15m, 1h, 4h and 1D side by side and the others under More; the chart type,
one icon toggle for each chart-type command the app lists, or a label toggle for a type the shell
has no icon for, with the marked type on, which switch the active chart with the Set chart type
call, and show only while a type is marked and the active chart is the one with this window's
keyboard. The app marks the type of one chart, the focused window's, so the bar of another window
shows that type and not its own chart's; Indicators, with a plus, which runs the app's
`palette.add`; and the link menu, once there is another chart to link to or the chart is linked. Its
right group is Search, a button as wide as a field that shows a magnifier and the app palette's
shortcut as the host labels it, each key in a cap, and which runs the app's `palette` or opens the
host's palette; a Layout menu with the splits, windows, installed panels and the rail and dock
toggles; then after a divider the light or dark switch, a sun while dark and a moon while light,
which runs the app's `dark-mode`, and Settings, two sliders until `achart-ui` has a gear (engine
#1079), which runs the app's `settings`. A control whose command isn't installed, or that the app
hid, is left out. When the window is too narrow for both groups, the left group gives way in steps
until the right group fits: the source's name goes, then Search becomes an icon, then Indicators and
the chart type go, then the timeframes and More become one timeframe menu, then the link menu goes,
then the chart tabs, then the timeframe menu, and at last the symbol is cut. The shell measures each
step with the theme's lengths and the host's text measurer. Menus open below the bar anywhere in the
window (`Ui::set_popover_bounds`), and the bar's `achart-ui` area reaches `width.focus` past its
controls so a focus ring isn't cut off.

The bar and the status bar speak of one chart, the active one: the chart whose tab is chosen, or
with All chosen the one the user pressed last, whose tab is then strong and in the text colour while
the others stay muted. The bar keeps the room of the longest symbol and source among the window's
charts, so pressing another chart moves nothing. In a narrow window that room goes first. The View
says which chart has the window's keyboard, and the shell remembers it while a menu, a panel or the
shell's own field has it (`LayoutState::follow_keyboard`). The app's commands, such as Indicators
and the palette's, act on the host's focused chart, so the shell gives a chart the keyboard when its
tab is chosen or its menu opens. The host starts a reopened window at its first chart, so which one
was pressed isn't saved. If a saved tab isolates another chart, the app has the shell give that one
the keyboard once the window has been drawn (`AChart::settle_keyboard`, `claim-keyboard`), since a
View can't make shell calls. A tab says its chart's symbol, with the timeframe if another chart has
the same symbol, and its place among those that would still read the same, as `BTC/USD 1h · 2`.

While a panel is open but not on show, because the dock is hidden, the window is too narrow or
another panel is in front, the host draws a mark at the window's top right if the panel's plugin
holds a permission (engine ADR 0064). It lies over the shell's drawing and takes the clicks, so the
bar's controls end `space.small` before it (`marks.rs`). The View doesn't say where the marks are
(engine #1078), so the shell works out their widths as the engine does, and leaves the room for every
such panel, since it doesn't know which hold a permission. It leaves none for the parts of
Trade mode, or the bar would move whenever one opens or closes.

Where the design differs from `achart-ui`'s own controls, the shell works on the commands
`achart-ui` returned and leaves its layout alone (`look.rs`). It swaps theme tokens, so that labels
that don't say what is chosen are muted. It shows the chart type and the tool that are on, and a
menu that holds the chosen timeframe or link group, as the theme shows a chosen button
(DESIGN-SYSTEM §3): it fills them, leaves out their outline, adds the mark and takes the ink made
for that fill. It leaves out Search's label too, and draws the field's own content there. All of it
goes once the engine's controls look this way by themselves (engine #1048).

**Timeframes.** The host loads the timeframe a shell sets and names the chart by it, as one undo
step called "Timeframe changed" (engine ADR 0064). A source that belongs to no chart, such as the
sample that every new chart draws, goes on belonging to none. When the host refuses a timeframe it
tells the app why (`ShellEffect::TimeframeRefused`), and the app shows "No such timeframe" or
"Couldn't open". The bar offers those the View lists for the chart's source, which are the
choices of the source's setting that answers to "timeframe". A chart whose source has no such
setting gets none. A chart on a timeframe its source doesn't offer any more keeps it, as chosen, in
More. A chart that shares its source with another, linked or not, gets its own first, so the other
keeps its bars. A timeframe the source lacks leaves the chart as it is, and so do the other charts
of a link group: one never takes a name its bars don't have. For a chart without a source, or with
one that marks no such setting, the host asks the app, which shows the notice "No such timeframe". A
chart's name follows its bars: an interval changed in the settings, by search or by a plan names the
chart too, and a workspace saved with a wrong name opens with the right one. Where no name fits,
because a setting for the charts of one timeframe gives their source another, the chart says none. A
chart whose source's plugin is removed keeps its name, which nothing can check, and a restore puts a
wrong one right. A step of the history that only changed a name isn't the user's: undo and redo pass
over it, and if they still end at a wrong name, the app corrects it, which drops the redo, and the
toast then has no Redo button.

**Trade mode** (`trade.rs`). While `panel.ticket`, the order ticket, or `panel.positions` is
installed, the bar has a switch between TA and Trade for each window. No bundled plugin has either id
yet, so the switch isn't there. TA has the window as it is without them. Trade adds two parts:

- **The ticket**, below the dock's other panels: 457 px high at 13 px text, or 443 px in a low window.
  That is the design's ticket at its highest, since a shell isn't told how high a panel wants to be.
  The dock is 288 px wide with it.
- **The positions**, in a strip under the charts, beside the dock: 172 px high, or 148 px in a low
  window.

The shell knows both by their ids, since a View and Installed say only a panel's plugin. Every other
panel gets a tab in the dock's upper part, in both modes.

- Choosing Trade opens the panels the window doesn't have. A shell can only open one at a time, so it
  runs the app's `trade.open` (`app/trade.rs`), which opens them in one undo step, with the user's
  defaults as when a shell opens one. With the paper broker the app has a command for one panel and
  for none too, since the same step gives the chart's market its account (§20). An undo of that goes
  back to TA. After that the switch, each
  part's button in the bar and the × in its heading only show and hide it, so what was typed stays.
- In a small window the strip goes first, which needs 624 px beside the widest dock and leaves the
  charts 442 px of height. Then the ticket goes, which needs four rows above it and a dock of 288 px in
  a third of the space beside the rail. The button of a part without room is greyed. What is open makes
  no difference to what fits. Choosing Trade opens only the parts with room, and none in a window with
  no room for either. The others open once there is room and the user asks for them.
- "Trade mode", "Order ticket" and "Positions" are commands too. The last two do nothing in TA, and a
  part they show gets the keyboard. Positions comes bound to P. The keymap runs only for a key nothing
  else used, so a P typed into a field stays there. The manifest claims P also while no plugin for the
  positions is installed, so another plugin that wants it as its default doesn't get it.
- Without its plugin a part shows nowhere, and without both the window is in TA. All is as it was once
  the plugin is back.
- Each window's mode, and which of its parts are closed, is in version 2 of the shell's saved state.
  Version 1 reads as TA, and the shell still writes it while every open window is as it starts. A
  shell isn't told that a window closed, so the app says so (`AChart::tell_closed`, `forget-window`).

*A part draws its own heading*, as its panel's first row: `space.small`, then as high as a control. The
shell puts only the × there, a control at the row's end, `space.small` in from the panel's top right
corner, and takes the pointer there. So the panel leaves that corner free, a control and twice
`space.small` wide.

The left rail holds a pointer button, then a button for each tool plugin in Installed. A button
shows its icon. A tool whose icon `Icon::from_name` doesn't have shows its name instead, cut to 5
em. One button shows as on: the active tool's, or the pointer's while no tool is active. A tooltip
beside the rail, filled with `color.accent`, gives the whole name of the button under the mouse and
its shortcut's keys in caps, level with its button, also where it covers the readout's price or a
legend. A tool's button runs the app's `tool.use.<plugin>` command, and is greyed when there is no
such command; the pointer's makes the Set active tool call with no tool. The rail doesn't scroll, so
in a very short window the tools past its foot can be picked only from the palette or by a key. The
rail hides while no tool plugin is loaded. While no tool plugin is installed, the shell hides its
"Toggle tools" command with the Command availability call, and those of Trade mode without a panel
for it. The right dock hides while no panel is
open, and in a window that can't give it 12.5 em in a third of the space beside the rail, where a
row of the watchlist still has its whole price. A lone panel's title stands in its heading and ends
in an ellipsis where it doesn't fit. The heading shows its buttons only while the pointer is over
it, and the title gives way to them then: Close, and Add if the app has a command named after the
panel's plugin with `.add` behind it. A window has one panel of each plugin, so opening one again in
Layout shows the one it has. In a window with no room for the dock, a panel's item in Layout only
runs the app's command named after the panel's plugin, which says "Window too narrow". The status
bar along the window's foot, under a window with a chart, names the active chart's source, how its
connection stands as the source last reported it (Connected, Connecting, Reconnecting, Offline or
Failed, the last two in `color.warning`), and the View's time zone as its city and a short offset,
such as `New York UTC−5`. The app keeps its toasts and notices at the foot of the charts, above their
dates (§14). Over a single chart the shell draws a top-left price readout and moves the chart's legend
below it through the Charts item. The charts of a split have no readouts yet (#214). The readout
writes the symbol, the source's name and the timeframe, then the price, which is the close of
candles (engine ADR 0065), and its change and change in percent in `color.up-text`,
`color.down-text` or `color.text-muted` as it rose, fell or stayed, and muted after that what the
change is measured from. The engine draws the last price's line of that chart from the right of the
readout: the shell gives it the widest the readout has been, so the line doesn't move with every
price. The bars are sized from `size.control`, the height `achart-ui` draws its controls at, and
icons from `size.icon`. Restore on a chart whose bundled plugin the user removed brings it back
(§5); for any other plugin it opens the plugin manager.

**Chart types, tools and the mode.** The app lists the host's chart-type commands
(`Host::chart_type_commands`, `chart.type.<kind>`) and, for each loaded tool plugin, a
`tool.use.<plugin>` command titled with the plugin's name. While a tool is loaded it also lists
`tool.pointer`. `installed_commands` adds these to the app's own commands, and the keymap, the
palette and the shell's Installed all take that list. A chart-type command run from a key, a menu or
the palette acts on the focused chart. Each step the app tells the host which chart the user works
in (`Host::show_chart_type`) when that chart changes or its type is no longer the one marked, as
after the shell set the type of its active chart, so the marks follow the focused chart. A tool
command makes its plugin the active tool (`Host::set_active_tool`), and the pointer makes none
active. Primary+Shift+T picks the trend line and Primary+Shift+V the pointer, unless the user
changes them. The app's `dark-mode` command switches the mode setting to light or dark, opposite to
the theme's mode, or back to `system` when that is the system's mode, as a live edit with a "Light
mode" or "Dark mode" toast and Undo; the app reports it on while the theme is dark.

**Drawings.** The user picks a tool, then presses on any chart. The engine draws one drawing there,
in the pane under the press, and drops the tool. With no tool active it selects, moves, reshapes and
removes drawings (engine ADR 0038). Each of these is one step of the workspace's undo history, and
the workspace saves the drawings with the charts. Delete or Backspace removes the selected drawing
of the focused chart, and the app shows "Drawing removed" with Undo (`app/tools.rs`). The palette,
Settings and other screens over the chart take their keys first, so typing there removes nothing.
Escape drops the tool: the engine does it while a chart has the keyboard, and the app when nothing
else used the key.

A switch to another workspace drops a half-placed drawing and keeps the picked tool. A drawing whose
tool isn't loaded isn't drawn, and the workspace keeps it for when the tool is back. Drawings belong
to the chart, whatever it shows, so they stay when its symbol changes, at prices that may mean
nothing for the new one (engine #885).

**Sources' connections.** `src.sample` reports Connected from its first update. `src.kraken`
reports Connecting until its first connection succeeds or ends, Connected while a
subscription holds, Reconnecting while it waits to try again, as after 30 seconds in which Kraken
sent nothing, not even its heartbeat, and Error once the node stops,
each time it changes. A report
is a host call (Connection state, call 38), so it adds no network traffic.
Secondary-clicking a chart opens a context menu that marks a toggle command that is on with a
leading ✓, where the palette shows a dot (engine ADR 0078). It lies on the surface of every menu
(engine ADR 0103), with the row under the pointer rounded and inset. Input routes through the command
palette first while it's open (§17), then
`Windows::input` (so reserved chords, shell menus, panels and charts take keys before app
keybindings), and a keymap command runs only when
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
placed on, shows a few words on a floating panel (`panel.rs`) at its foot, such as "Candles failed"
or "Data doesn't fit". A bundled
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

**Opening an entry.** The picker and the palette send the picked entry to
`AChart::open_picked`. For a symbol, `charts::followers` finds the other charts of its link
group in every window. A chart follows with the source it owns, or the one its candles draw
if it borrows a source after a split. A chart with no source or with only the sample, shared or a
copy of its own, takes the picked entry, as does a chart using the picked plugin.

Before any edit, `picker::linked::Lookup` asks each other plugin once for the symbol, paging
until it finds the first valid entry whose `EntryKind::Symbol` equals the whole symbol, case
included. A title, id or partial match doesn't count. It uses the picker's requests and checks
and keeps only one page per source. The picker pauses its requests while these run. A pick from
the palette starts the search after the palette closes its catalogs. Browsing again, opening
another picker or palette, or leaving the workspace cancels the search. An edit, undo or redo
changes the graph's revision and invalidates the answers. Bars can keep arriving.

The picker shows "Loading" during the search, or the chart does if the pick came from the
palette. A missing catalog, failed search or missing match shows "Symbol unavailable". After
ten seconds the search times out. A change to the workspace cancels the selection. In each
case the lookup leaves the charts and history untouched.

`charts::open` opens all the entries in one undo group. `Host::open_entry` loads each in the
chart's source or adds a source the chart owns, and `show_bars` points its candles at that
source (§11). Each follower keeps its timeframe if the entry lists it, otherwise the host
uses the entry's default. Only after every chart loads does `Windows::set_symbol` publish the
symbol once on `symbol.1`. The Undo toast names the step. A refused edit abandons the group.
The picker stays open on failure and shows the reason for 5 seconds. Files and metrics open on
the picked chart alone. An entry without a symbol keeps the chart's current symbol. If the
chart has none, `charts::name_charts` uses `SAMPLE` for the sample source or copies the symbol
from another chart drawing the same source, if available. Symbols published by plugins on
the bus still go through `Windows::receive` (§17).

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
chords are `primary+z` and `primary+shift+z`, and the user can rebind them as any command. There
is one history per workspace, the graph's (engine ADR 0045), and it is saved with the workspace,
so an undo after a restart takes back the last step before it.

Each walk goes through `Host::undo_with_preferences` or `Host::redo_with_preferences`, which
also walk the changes a step made to your defaults (engine #615, #661), then hand the step's app
edits to `Windows::walked`, which lays the windows out again, before the app would apply its
own. The app records no app edits of its own yet, so any `walked` hands back come from a later
version and are skipped. A window the walk closed takes its notice and its toast with it, and
the picker closes if its window or its chart went. With nothing to walk, nothing happens.

A step that would close the last window, which only a workspace saved before the start's repair
can hold, is walked back at once, so an undo never leaves the app without a window. The app
compares the windows before the first walk with those after the second, so the window keeps its
notice and its toast. `Windows::walked` opens it again as a new window, though: its charts show
every bar, since viewports stay out of the history, and its theme layer and its charts' are gone
(engine ADR 0066).

**The toast.** After an undo the window where the key was pressed shows "Undone: symbol changed"
with a Redo button, and after a redo "Redone: …" with Undo; the button walks the other way. The
words after the colon are the step's name in the graph's history, or what the toast of an app
setting said. A step without a name shows "Undone" alone. A toast covers the chart, so the crosshair
goes while the pointer is over it, but a drag that started on the chart goes on. One toast shows at
a time, and goes after 6 seconds of the pointer being elsewhere. It stands in the middle of the
charts' lower edge, above their dates and above a series problem's notice, so it covers none of the
panels around them, where orders are placed, changed and cancelled (#202). Where something on the
chart must stay free, it goes left or up to the lowest free place. While Settings or the plugin
manager is open, it stands at the foot of the window, above the status bar. A walk that fails shows
"Couldn't undo" or "Couldn't redo" and reports the error in full. The toast keeps the graph's
revision after its walk and goes as soon as the revision moves on, so its button never walks back an
edit made after it.

Two of SETTINGS.md §10's toast rules wait: it pauses while focused, but the app has no keyboard
focus outside the picker yet, and its button has no pressed state, since a press acts at once.

## 15. Workspaces

A workspace is always saved: the app autosaves it and saves it on close (§8), and each command
here saves the workspace it leaves before it does anything else, so nothing asks about unsaved
changes (SETTINGS.md §1). If that save fails, switching and New stop and the app stays where it
is; Duplicate goes on (below).

**Where a run starts.** Without `--workspace`, a run starts where the user was: in the newest
workspace of the recent list that is still there, that no other run has open and that no newer
app wrote, which the run would hold while saving nothing. With none, it starts in `default`, or
in `default 2`, `default 3` and so on if other runs have those open, so a second run always gets
a workspace of its own and never a start screen. A run given a workspace another run has open,
by `--workspace`, starts anyway rather than show nothing: it runs a new workspace that it never
saves, with a notice in every window (§7).

The run checks each candidate before it takes it. A named one whose `workspace.json` doesn't load
is set aside then (§7); if that rename fails, the run says so and tries the next candidate. A
recent entry outside the data folder whose `workspace.json` doesn't open is refused and skipped,
and stays as it was. Only a workspace given by `--workspace` stops the run when it can't be set
aside or is refused.

**A fallback run.** A `default N` that a run makes because other runs hold `default` and each one
before it is a fallback (`Pick::Fallback`). Its saver is tentative (`Saver::tentative`): it writes
nothing, and the workspace stays out of the recent list, until the user changes the graph or the
windows past the start's repair. When the run ends with it never saved, the app takes its lock and
deletes the folder, which then holds nothing (`remove_untouched`), or only what a plugin leaves that
claimed a name, such as a paper account's, and stored nothing (`remove_empty_stores`). So the next
start goes back to `default` and a look at a second window leaves no `default 2` behind. A change counts if the saved
graph, windows or shell state differ from those the run started with, as the shell left them once
started. Where the windows are and how large doesn't count, since the system places each window as
it opens. A plugin that writes its store in a fallback run leaves the folder holding files, so it
isn't deleted; it holds no `workspace.json`, though, so when it is the lowest free `default N` the
next fallback run starts in it again, rather than leave it behind and make another.

Named workspaces live in `workspaces/<name>` in the data folder. Most users have one, `default`,
and never see the word. A name:

- can hold any character but a control, Windows' `<>:"/\|?*` and the characters that override
  or isolate the direction of text, which could make one name look like another; the joiners
  Persian and the Indic scripts need are let in;
- can't start or end with a space or a dot, so it makes a folder on every system;
- can't be one of Windows' device names, whatever follows a dot: `CON`, `PRN`, `AUX`, `NUL`,
  `CONIN$`, `CONOUT$`, `CLOCK$`, and `COM` or `LPT` with a digit, `0` and `¹²³` among them;
- can't end in `.damaged` or `.damaged.<number>`, which would look like a set-aside folder (§7);
- is at most 120 bytes of UTF-8, which leaves room for that suffix inside every system's limit.

`workspaces::NameError` says what is wrong with a name, at length for the terminal and in a
short label for the UI, such as "Name taken".

**Names that differ only in case clash.** A new name clashes with a folder of the same name in
any case, compared character by character with Unicode's lowercase and the Greek final sigma
as a sigma, on every system: Windows and macOS would refuse the second folder anyway, and Linux
would make two that look alike and collide once the data folder moves.

**One spelling for each name.** The standard library can't normalise Unicode, so a new name
refuses the characters that the composed form (NFC) joins, reorders or replaces: combining
accents and their supplements, Hangul jamo, the kana voicing marks, Arabic and Hebrew vowel
marks, the Devanagari nukta right after न, र or ळ (where it fuses into one letter), and NFC's
composition exclusions and singletons, such as U+0958 to U+095F and the Ohm sign. A nukta after
any other letter stays, so Hindi names such as बाज़ार, typed as ज and a nukta, are let in. What
that guarantees: a new name in Latin, Greek, Cyrillic, Hangul,
kana, Arabic, Hebrew or Devanagari that a keyboard typed is in NFC, so two such names that look
alike are spelled alike. Marks of other scripts get no such check.

How the user names and picks workspaces waits on the mocks of #20: the name in the title bar,
shown only once there are two or more workspaces, Home and History. Until then the app has the
commands, unbound and rebindable in `preferences.toml` and in the command palette, and the
palette's Workspaces, which list them and switch to one (§17). `workspaces::named` lists the
folders as the file system spells them, decomposed ones from macOS's older file system
included, in alphabetical order whatever the case, and `Recent::entries` the recent list; the
palette uses the first and the recent folders that are there, and Home will use both.

| Command | Does |
|---|---|
| `duplicate-workspace` | Copies to `<name> copy` (or `workspace copy`) and switches to it |
| `new-workspace` | Starts a new workspace, `workspace`, and switches to it |
| `previous-workspace` | Switches to the newest recent workspace that no other run has open |

With no way to type a name yet, the commands pick a free one: `<name> copy`, or `workspace copy`
when the workspace's own name can't take the word, and `workspace`, then `<name> copy 2`,
`workspace 2` and so on. `AChart::duplicate` and `AChart::new_workspace` take the name the
palette will ask for.

None has a default chord. Most users have one workspace, and a chord that swaps every window for
another workspace's, with no name on screen to say which, would confuse more than it saves. The
command palette lists them (§17).

**One run per workspace.** A run holds a lock on the workspace it has open, `locks/<hash>.lock`
in the data folder, where `<hash>` is the FNV-1a hash of the folder's resolved path
(`in_use.rs`). The lock lives outside the workspace so a workspace a newer app wrote gets no
file it doesn't know. A run never opens a workspace another holds: the start picks another or
saves nothing (above), and switching to one is refused, so two runs never save over each other.
The lock goes with the run, even one that crashes. Lock files are never deleted. Where the file
system can't lock, the run reports it and goes on without one.

**Duplicate.** `Host::save_workspace` writes the graph, the windows and the undo history to the
new folder and copies each plugin's store there, and the host keeps its stores there from then on
(engine ADR 0055, option 1). The app copies the workspace's `theme.toml` too. The windows stay as
they are, now saved to the copy. If the save of the workspace it leaves fails, the copy is made
anyway, since it may be the only way to keep the work, and the old folder keeps its last save.
If the copy fails before its `workspace.json` is in place, its folder goes and the app stays;
after that the host already keeps its stores there, so the folder stays. A run that saves
nothing (§7) copies the new workspace it is running and saves the copy; the folder it left alone
stays as it is.

**Switching** (`AChart::open_folder`) opens the other workspace with `workspace::switch`, which
follows §7's rules. Its windows, theme file, undo history and saver replace this one's, and the
picker and Settings close. A named workspace whose `workspace.json` is damaged is set aside and
a new one starts in its place; one elsewhere that doesn't open is refused, and the app stays in
the workspace it runs. A file the app would leave alone, such as one a newer app wrote,
is left alone, and the app stays in the workspace it runs: unlike at the start, it has one it
can save. A folder that holds no workspace is refused and the recent list forgets it. If the
other workspace's windows don't open after its graph did, the app opens the one it left again
from the save it just made (`AChart::reopen_left`). If that fails too, or the run saved nothing
to open again, every window closes and the app quits without saving, since the windows show a
graph the host no longer runs; the work was saved before the switch. A run that saved nothing,
since it left its workspace alone or another run had it, drops the new workspace it ran when it
switches, and the next workspace's first window says so.

**New workspace.** The host can open a saved workspace in place of its graph but can't start an
empty one, so `workspace::write_empty` saves an empty graph from a host of its own, with no
plugins, into the new folder, and the app switches to it. The switch's repair adds the sample
source and the first window, as at the first start, so there is nothing to undo. If the switch
fails and the app goes back, the new folder goes, its lock held until it's gone: the host runs
the graph it left again, with its stores. If the app closes instead, the host's stores may be in
the new folder, so it keeps its empty workspace rather than become a folder without one. A new
folder another run locked first, which only a run making the same workspace at the same moment
can, is deleted only if it's still empty.

**Previous** switches to the newest recent workspace other than the one this run started in or
switched to, skipping those another run has open. A run that left its workspace alone skips
that folder, which it never saved.

**Open from a folder** waits for a folder dialog in the engine (engine #478). Until then,
`achart --workspace <folder>` starts the app in any folder, and starts a new workspace there if it
holds none. A path to something that isn't a folder is refused, and so is a folder that holds
other files but no `workspace.json`, so a new workspace never mixes with the user's files; a
workspace's `theme.toml`, unfinished `*.partial` writes and the files systems leave in any folder,
such as `.DS_Store`, don't count. Nor does `plugins`, but only when it holds nothing but plugins'
stores and the files the engine keeps beside them (`achart_desktop::holds_only_stores`). A dialog reports the
refusal. A missing folder whose parent is there becomes a new workspace; if the parent is missing
too, the path is more likely a typo, and the app stops with an error.

**The recent list.** `recent::Recent` keeps up to 10 folders, newest first, each once: two paths
count as one folder if their components match or, where both exist, they resolve to the same one.
A workspace goes first when the app starts in it, switches to it or duplicates into it; a run
that saves nothing adds nothing, and a fallback run adds its workspace at its first save. The
list is state rather than a setting, so it is a file of its own, `recent-workspaces`, in UTF-8:
`version = 1`, then one absolute path a line. Each change holds a lock on
`recent-workspaces.lock` while it reads the file again, applies itself to what is there and
writes it to `recent-workspaces.<process id>.new`, renamed into place, so two runs keep each
other's entries. Where the file system can't lock, two changes at the same moment can lose one.
A file of a newer version is left as it is, and the run keeps its list in memory. A line that
isn't an absolute path is left out when it's read, and a file without a version that can't be
read is reported and replaced at the next change. A folder whose `workspace.json` is gone stays
listed as missing, which `previous-workspace` skips; switching to it fails and the list forgets
it.

## 16. Settings screen

`settings_ui` draws AChart's settings screen over a window on top of the engine's `SettingsScreen`
forms and `achart-ui` (SETTINGS.md, #16). The host-reserved `primary+,` chord (and the `settings`
app command) opens Full mode with navigation across Search (with live in-place field controls and
nearest-term suggestions), Changed, Appearance and a page for each loaded plugin with settings,
grouped as Chart, Indicators, Sources and Other. A chart's indicators are indented under their
plugin. `ShellEffect::OpenSettings` opens Quick mode for one object at `View::Primary` with an "All
settings" switch to Full mode.

`settings_ui::layout` puts the dialog between the bars that `shell.default` draws, `space.medium`
from each, and at most 820 px high. `AChart::shell_bars` measures the bars as the shell does.
Without that shell the dialog keeps `space.large` from the window's edges. Its parts are a bar with
the title and Close, the navigation on `color.surface-1`, and the page on `color.background` in a
column at most 680 px wide, under a header with its title. The heights are the design's
(`ui-mocks/settings/04-prototype.html`), so the first field is at the same height on every page of
settings; the Quick panel is tighter. Each part has its own `achart-ui` `Ui`. Its colours are
resolved for the surface it is on before they join the window's, since colours such as
`color.selected-row` depend on that surface. The navigation (`settings_ui::sidebar`) is one list per
heading, whose rows are half of `space.small` taller than a control. A page that Changed lists
something of has a dot. The search field has the engine's look for a search box, and the app draws
the outline and the ring round it and the button that clears it. While it is empty the keys that go
to it show at its right, if they fit. The bar, the navigation's pages, the header, the row of scopes
and More settings show their focus ring only after a key, because they already show what a press
did. The search field, the form and the pages without one (Appearance, Search, Changed and "Why this
value?") show theirs after a press too.

Tab goes through the bar, the navigation, the header, the row of scopes, the page and More settings,
and round; Shift+Tab goes the other way, and both skip a part with nothing to focus
(`settings_ui::tab`). A `Ui` goes round inside itself and doesn't say so. The screen leaves a part
when Tab takes the focus where it would from no focus at all. The form's own `Ui` is private, so the
screen compares two copies of it for that. Their states are the same only with the focus in the same
place, so Tab never leaves the form before its end. A value the form refuses leaves a note that
moves what a scrolled form shows, so the two are compared once more with the note in both. A Tab
that changes nothing leaves it too: the form has one widget, whose typed text that sends. While text
is being composed Tab does nothing, since a move of the focus would throw it away. A control that
goes with what it did leaves the focus beside it: Reset in a dot's card on the setting's own
control, Done in Search in its field, from where Tab goes on, and Reset on Changed or in "Why this
value?" on the widget that takes its place, or in the header if none is left. All settings in a
result goes to the first setting of the page it opens, and Escape in a result back to the search
field. What goes by a value that an edit changes, such as the text a field selects, waits until the
edit is made (`tab::Follow`), at the next draw or input. After a press the focus shows no ring on a
control the press wasn't on.

**A plugin's page** (`settings_ui::pages`) has the engine's form under the app's own header, which
`SettingsScreen::draw_in` leaves to the app. The header has the title, Remove for an indicator, and
the views: Form, Line for what an indicator's object draws, and "Why this value?". The row under the
title says whose values the page changes: This chart, which is the object's own values, All charts,
which is your defaults, or a rule for the chart's symbol or timeframe. Where a page has only one
place, such as All charts for a plugin that isn't on the chart, the row says so in words, without a
control. Appearance has the row too, for App. Another place keeps the view on show. At its right
Reset empties that layer as one undo step. The row leaves words out until it fits on one line, first
the name after Reset, and in the end cuts a chosen rule's name. It counts Reset's room also while
Reset doesn't show, so nothing in it moves when a value changes. The menu of rules is on the
switch's track, and a chosen rule becomes one of the switch's options. Under the form, More settings
shows the advanced fields of a plugin that has any. A plugin with several objects on a chart, and
any indicator, has a page for each of them under its own, which then changes all charts. From there
This chart leads back to the object the page was opened from, or to the only one. On the page of a
plugin whose objects have their own, "Why this value?" says what your defaults hold. A source no
chart owns says This source instead of This chart, since every chart that reads it shares its
values, and its plugin's page leads there only while it has some. The Quick panel is the same page
of one object without the navigation, as tall as its form. A press outside the form reaches the form
first, so a number typed there is sent before another page opens.

A colour in the form opens the engine's own picker beside its field. The dot of a changed value
sends `FormEdit::Origin`, for which the screen opens an `achart_ui::Card` (`settings_ui::origin`):
where the value was set, the value, the next one it covers, the default, and what can be done with
it. Reset takes the value out of the layer that set it. "Use on all charts" and "Only BTC charts"
send an `Action::Move`. `AChart` sets the value in your defaults, or in their rule for the chart's
symbol or its symbol and timeframe, then takes it out of the layer that had it, in one undo group.
If either fails, it writes the value the file had back and abandons the group, so the steps to undo
and redo stay as they were. Only the file can be left half done, if it can't be written any more
after the first of the two: the engine has no call yet that makes both in one write. After a move
out of the All charts page, the page goes on to the rule.

`origin.rs` offers a place only if this chart reads it, no layer between the two holds a value, and
no rule of your defaults loses by the move. The first means that a source several charts read, and a
plugin that isn't drawn on charts, have no rule to go to. This chart's own value may still cover a
default that goes from all charts to a rule. A rule may not lose its value, nor charts that the move
doesn't name: a rule for a symbol goes before one for a timeframe, so "Only BTC charts" isn't
offered while any timeframe's rule holds a value. "Only BTC 1h charts" says which charts it takes,
from a BTC rule or a 1h rule too. A default for all charts goes to a rule only if no other rule
holds one for the same charts, and if the file and the copy have the same default, since the move
takes it out of both. The checks read both places a move writes: the preferences file, which another
workspace may have changed, and this workspace's copy. The engine doesn't list the copy's rules, so
of those `Rules` asks for each timeframe an open chart or the file names. A line's column stays,
since it is one of what the line draws. The card is drawn last and takes every event while it is
open, so Escape or a press outside closes the card and not Settings. While the picker or a list of
the form is open, the form likewise hears of each input first. A colour in Search opens the same
picker, an `achart_desktop::ColourPicker` that the screen holds and draws last, and every place that
names a colour uses the form's `colour_label`.

**The preview.** The page of a plugin that draws on the chart, or of one of its objects, has a
small chart on its right, which shows what an edit does while the dialog covers the window's own.
Sources, the app's own pages, Search and the Quick panel have none, nor does a dialog too narrow to
leave the page 480 px. `settings_ui::preview` draws it with a `ChartView` of its own from the same
graph, on the newest bars and without legends, so the window's chart keeps its range and its caches.
`Host::measured_draw_parts` needs the host to itself, so `AChart::draw` draws the preview first and
the screen puts it under everything else, where an open list still covers it.

Every page shows human-readable plugin names and scope labels. A moving average on a chart goes by
its type and length, such as `EMA 20`, RSI by its name and length, and a line by what it draws, such
as `EMA 20 line`. A preset scope shows the
built-in preset's label or the user file's name without its extension. App settings read only
`SETTINGS`, so internal `[app]` keys in `preferences.toml` such as `picker.pinned` never appear in
Settings, Search or Changed. A search result whose place doesn't hold the value it shows, since
the default or another place gives it, sets that value there when it is picked or entered again, as
the engine's form does. A column setting offers the columns of what its node or series reads,
on a page of your defaults those of the chart's bars; with no chart it is a text field. A text
field commits on Enter, Done or losing the focus, and Escape drops what was typed, so a part-typed
name never reaches a node. Changed goes through every set layer of a chart's stack, including those
another covers, and leaves out a value the same as the one under it and what an average's line got
when it was added: the column it draws, and the colour and dash that tell it apart (§17). Colours
and columns go by name, such as `Series 2`.

The Appearance page and Search share controls. `settings_ui::appearance` turns the engine's text
preferences into choices by name and switches: Light or dark, Theme, and Clear signal, Red up and
Projector under Adjustments. Theme offers the seven bundled themes and the user's own files that
name a `base`; a saved theme whose file is gone stays a choice. Interface, the shell, shows once a
second one is installed or it isn't the default; the palette always has it, with None for plain
windows (§3). `AppChoices` reads the files and shells when Settings or the command palette opens
and when the plugins change, not on each draw. The palette uses the same fields and also has the
overlays' order, so `quiet grid on` still switches a user's own overlay.

Changed lists each stored preference once, under Appearance, with "App" as its place, and each
switch that is on in a row of its own beside one for the user's own overlays. A changed row on the
Appearance page has a dot and no Reset, as in the approved design; Changed has the Reset.

A text field on a plugin's page commits on Enter, Done or losing the focus, also to another page.
Another settings action discards what was typed. Switching an overlay on appends it to the stack,
and switching it off or resetting it removes just that name; clearing the order leaves the
switches. Undo restores the whole list in order, including user overlays. The first appearance
edit splits a legacy theme name into its theme, mode and overlays in one write.

Search ranks fields across pages with the palette's `match_candidate` (engine ADR 0077). It passes
the label, aliases and keywords, leaving the field's storage key out. An alias that matches another
field's label ranks as a keyword, below even a fuzzy label or alias match. Page, group and help text
matches come last. Ties keep page and field order. The results are then grouped by page, in the
order of each page's best match, and `pages::dim_unmatched` dims the pages without one in the
navigation. A colour field also answers to "colour" and "color". With no hits, Search suggests the
nearest page, group or field label, or "Theme" if none is near.

Each edit applies live without an Apply button: theme, overlay and mode edits rebuild the theme
stack immediately, shell edits swap the active shell, plugin defaults go through
`Host::set_your_defaults`, which saves them to `preferences.toml` and the workspace's copy as one
step of the history, layered chart edits update the graph in one undo group, and Reset chart clears
chart layers, object layers and applicable symbol or timeframe rules in one labeled undo group. The
lines of added plugins keep their columns and get series colours again in that group (§17); a length
typed for an average goes back to its default. Live edits show an Undo toast inside the settings
window, drawn on top of the dialog. App setting edits, which no plugin owns, keep a single-step
`PrefUndo` so Undo and Redo also reach `preferences.toml` until a newer graph edit advances the
revision. An edit of a default or a chart value to the value it already holds makes no step, since
the graph's revision doesn't move, so it shows no toast and leaves Undo with the app setting edit
before it. Trust screens always sit above Settings and take input first.

Shift+F10 or the Menu key asks `Windows::inspect_focused` what has the window's keyboard and prints the answer on
standard error, since the app has no Inspect card yet.

Some SETTINGS.md items wait on later PRs and engine issues: opening Settings as Full screen or in
its own window, presets and share-file import/export, and Inspect's card and right-click. App
settings still undo outside the history (SETTINGS.md §12).

## 17. Command palette

The command palette is the engine's (engine ADR 0075): `achart-desktop`'s `PaletteLayer` draws
it with `achart-palette` on the host's layer of one window. The app holds the layer as it holds
the trust screens (`app/palette.rs`) and wires it in.

**Opening.** The app's commands `palette`, bound to Ctrl+K (⌘K on macOS), and
`palette.commands`, bound to Ctrl+Shift+P (⇧⌘P), open it on all scopes and on the commands;
`palette.add` and `palette.ask`, `palette.symbols`, `palette.settings` and `palette.workspaces`,
unbound, open it on Add, Ask, the symbols, the settings and the workspaces. Ctrl+O stays the
source picker's (§12), which steps an entry's timeframes and reviews a source's grants, and
Ctrl+, the settings screen's. The palette's mock binds the workspaces to Ctrl+Alt+O, but no app
chord holds Alt, which is AltGr on many keyboards. `palette.pin`, bound to Ctrl+D (⌘D), pins or
unpins the source whose tab the symbols show; the mock's Ctrl+P is the picker's `pin`, and the
box takes the chord in its own window only, so it has no row. The user can rebind the palette
commands. Inside the box, the chord of the scope it shows closes it, and another scope's chord
switches to that scope. A shell's `OpenPalette` opens it too, below the shell's anchor, on the
scope it names.

**Keys.** The palette locks Settings because the window takes its shortcut before dispatch.
`PaletteLayer::apply_rebind` checks edits against the window's reserved chords and the app and
plugin commands. Keys shows conflicts, save errors and Undo. A save updates the host's
`preferences.toml`, the dispatch keymap, the shell's Installed snapshot and the palette rows.
If another writer changed the bindings first, the app uses those bindings and Keys asks the
user to try again.

**Input and drawing.** Trust screens and message dialogs take input before the palette. It takes
every event in the box's window, and a press in another window closes the box and reaches
nothing else. The box draws over the shell, the panels, the picker, Settings and the toasts, and
under messages and trust screens. A trust screen closes the box when it opens, whether the
plugin manager or the picker's Review opens it. The box closes when its window does, by a close
or an undo. The query field gets the window's input method and the pointer shape over the box.
The box's look is the engine's: a search head, rows of icon, title, end and chevron under "Best
match" and the kind groups, and a footer naming what Enter does, fitted to its rows.

**Rows.** `PaletteSources::commands` builds the rows from the app's commands and the loaded
plugins', with their chords, and the loaded compute plugins as Add rows, less the sources,
which a chart opens with a symbol. The host doesn't know which plugins are bundled or when each was
installed, so the app marks them: a plugin of the bundled table (§5) is bundled and sorts first,
and one the user installed was installed when its folder was made, or else when its `plugin.wasm`
last changed (§6). One whose times can't be read sorts last. It marks the search and Ask providers
the same way. `ind.rsi` opens in a new pane and is found by its whole name too. `ind.ma` also goes
by `MA`, and by `SMA` and `EMA`, which set its type too, so `sma
50` adds a simple average of 50 bars. An input that names a column takes only the columns of the
chart's bars, so `ema 20 clo` has no row. The rows are built when the box opens, with the ones
`app/palette/rows.rs` adds:

- **Symbols** come from the source picker's catalogs, run by a `Picker` alone
  (`Picker::catalogs_only`), so the palette and the picker share their sources, pins, pages and the
  check of each entry against its source's schema, and an entry that fails it isn't listed. On
  each change of the query the app routes it as engine ADR 0075 says (`catalog_queries`): in
  Symbols to the catalogs the picker opens with, the source the chart shows, or the first, and
  the first four pinned; with no scope, only the symbol word, to catalogs with no network;
  other scopes send nothing. In Symbols a symbol followed by a timeframe, `btc 4h` or `gold
  daily`, sends the symbol alone, since the palette reads the timeframe. A request queued for
  a catalog carries its own text, and a new query drops the requests of the catalogs it
  doesn't go to, so text typed after leaving
  Symbols never reaches a catalog that only Symbols may ask. It sends the query once the user
  stops typing, as the picker does, tells the palette which of the catalogs asked will answer,
  so Enter waits for those, and takes their pages in at each step. Opening the box over
  another window or chart stops the catalogs, so a symbol opens where the box is. The
  palette closes the picker when it opens and the picker the palette, since closing either
  stops every catalog. Picking a symbol opens it on the chart as the picker does
  (`charts::open`), in the timeframe the query named or the entry's first.

  Symbols show the picker's sources as tabs (`Sources::symbol_tabs`), in its order, Pinned
  first, built from the same `Picker` and starting no catalog. The tab the box opens on is the
  current one: the chart's source, or the first. Each query in Symbols goes to the sources
  the palette's own tab reaches (`Palette::symbol_search`), read at the time it's sent: on
  Pinned the ones above, on a source's tab that source alone, and after All sources every
  source; all of it inside Symbols, where the user searches on purpose. Moving to a tab
  (`PaletteEffect::SymbolSearchChanged`) asks again. A scope's chord inside the box and each
  open start on Pinned, since the palette resets its tab, and the app never keeps a copy. The
  pin control and `palette.pin` (`PaletteEffect::TogglePin`) pin or unpin a source in
  `picker.pinned`, as the picker does (`picker::toggle_pin_in`), and the tabs take the new
  order. A pin that can't be saved is reported and changes nothing.

  A symbol row shows a price and change (`Sources::quotes`) only when a chart of the graph shows
  that source's symbol: the last close of its candles' bars, with the column's decimals, and its
  change from the close before in percent (`app/palette/quotes.rs`). Quotes read the graph
  alone, so they ask no catalog or source for anything and send nothing anywhere; a symbol no
  chart shows has none.
- **Settings** are the app's (`crate::SETTINGS`), your defaults for each loaded plugin with
  settings, as All charts lists them, and each series' and node's on the chart the box opened
  over, the ones the settings screen's This chart lists, with their values now. A column setting
  is a choice of the columns its input has, so a phrase can't set one that doesn't exist. Setting one
  goes through the settings screen's edit (§16), with its Undo toast: your defaults through
  `Host::set_your_defaults`, a series' or a node's in its own layer. Open in settings opens the
  settings screen on the app, the series, the node or the plugin's defaults.
- **Workspaces** are the named ones (§15), then each recent folder that is there and isn't one
  of them, named by its folder, leaving out any another run has open, as `previous-workspace`
  does. The one open now is marked Current, and picking it does nothing. Picking another
  switches to it (`AChart::open_folder`). Each other row shows how many charts the workspace
  saved, which `Host::workspace_summary` reads without opening it, or no count if its file
  doesn't read. The list is read once each time the box opens. The engine shows the folder only
  when two workspaces share a name.

**Running a row.** A command row runs through `run_palette_command`: the app's own commands as a key
would run them, a plugin's on the bus and the shell's in the shell. An Add row goes through
`PaletteLayer::apply_add`. A contained plugin's form previews its node in an undo group the host
leaves open, and replaces the node as the values change. The selected Add row previews the same way
once the selection rests on it, if its plugin can do nothing outside the graph. A preview whose node
fails in a step is taken back after it (`PaletteLayer::after_step`). Add closes the group, so the
add is one undo step, which the Undo toast names. Each `f64` column of the node's outputs is drawn
by `chart.line`, or RSI's by `chart.oscillator`, in the series colour that the fewest others in its
pane use, with that colour's dash (`app/palette/series_style.rs`). Both become the line's own values
in the add's undo step, unless the user set another colour or line style for every line. An Ask plan
runs through `PaletteLayer::apply_plan` as one undo step with the palette's label, and its Command
steps through the app's callback. None of the app's commands is plannable, since none makes an
undoable edit a plan could hold, so the checks refuse such a step.

**Edits from outside.** The layer takes its preview back before any edit that doesn't come from
the palette, so the edit doesn't join the preview's undo group (`before_outside_edit`):

- input the box leaves to a window that can edit there: a key going down or repeating, which can
  run a command, undo or redo, open a menu or edit the picker or Settings; or a button or finger
  going down or up, such as a release in the box's window whose press came before it opened;
- text the input method sends a window the box isn't in, unless the window only gained or lost
  the keyboard;
- the shell's effects, such as a window it opened, before they apply;
- a symbol arriving on `symbol.1` for linked charts from a plugin with a link group, in the
  `before_edit` hook that `Windows::receive` runs just before the first symbol that changes a
  chart. The app redraws when the hook took a preview back;
- a window other than the box's closing.

A workspace switch, a duplicate or a new workspace close the box, as a trust screen does. A
click in another window, a toast's button or a menu among them, closes the box, which takes the
preview back. Each save takes it back first (`AChart::prepare_save`), since the host refuses to
write one. A preview moves the graph's revision, so what asks whether the workspace changed goes by
`AChart::content_revision`, which doesn't count previews: the autosave, a fallback run that is kept
only once the user changes it, the Undo toasts and the undo of an app setting. While the box is
open, the undo chord in its window takes the preview back and
does nothing else. An autosave due during a preview waits for it to end, and the first step
after saves, so a preview is never written to the workspace.

**Each step.** While the box is open, the app takes the chart it's over again when the graph's
revision or the chart changed: its symbol, timeframe and nodes as the chart Ask may describe,
without the nodes' inputs or the chart's rows, and the `PlanSources` an Ask answer's plan is
checked against. Then it runs the Enter that waits for loading catalogs and ticks
`PaletteProviders` with the step's time, so a search answer reaches the rows and an Ask answer
the card, and the window draws again when one does. No provider is bundled;
`test-plugins/search` is one the tests load.

**Memory only.** The palette's rows, its history and its providers' answers live in memory and
go with the run. The history keeps each row the user ran, other than a sensitive command's or a
provider's, Ask's or a plan's, for Recent and the ranking. Nor does it keep a Remove row: all
workspaces share the history, and another has another indicator by the same number. The choices the providers' rows
offer, such as "search as you type", are app settings in a schema no screen shows, which the
engine keeps in `preferences.toml`.

**Phrases.** The app's `Intents` (`app/palette/intents.rs`, the mock's SPEC §4) read a whole
phrase into the Best match row, against the same rows the user could pick, which the palette
checks again. They are tried in order, and the first that reads wins:

- a removal: `delete the ema 20`, `take off rsi`, `remove all` or `clear chart`, with a row for each
  indicator it names (§11). After `remove` the start of a name will do, and with no name it lists
  them all. `chart` means every indicator only after `clear`;
- a setting to a value: `mode dark`, `turn off live bars`, `enable live bars`, and `make it
  dark` for the one setting with that choice; an app setting or a node's. A phrase two settings
  could take reads as nothing;
- an overlay on or off, `red up on`: a bundled overlay's switch (§16), or for a file the user
  added, the Overlay order with that file added last or taken out. An overlay is a theme file
  that names no `base` (DESIGN-SYSTEM §1);
- an Add with its verb, `add rsi 21`, `plot a rsi new pane` or `put rsi on the chart`;
- a symbol at a timeframe its entry offers, `btc 4h` or `gold daily`, from the symbols listed;
- a workspace by name, `open workspace swing` or `switch to swing workspace`, not the open one,
  as "Switch to swing".

A scope reads only its own phrases. Alerts at a price, ratios and comparisons, and definitions
wait on app commands that don't exist yet (#95).

## 18. Checks

CI runs on every pull request: clippy, tests, the bundled theme check (`scripts/check-themes.sh`)
and docs on Linux, Windows and macOS; formatting, `cargo deny`, `cargo shear`, the plugin build
with its budget, the wasm32 clippy, the settings schema lint, spelling and the prose check on
Linux; and the commit message check on a pull request's commits. The schema lint
(`scripts/check-schemas.sh`, exceptions in `plugins/schema-lint.toml`) also runs as a test over
the bundled plugins, so `cargo test` catches a bad schema before CI does. `lefthook install` runs
the same checks as git hooks. Mutation tests and the slowest checks run locally.

## 19. The watchlist

`panel.watchlist` lists symbols in the shell's right dock, each with its last price and its change
over a day, or a dash without a price ([ADR 0006](adr/0006-watchlist-list-and-prices.md)).
`watchlist.rs` edits the list, `watchlist/saved.rs` keeps it in the workspace, `watchlist/rows.rs`
makes the panel's rows, and `app/watchlist.rs` has the commands and the panel's messages.

**The list** belongs to the workspace, as a state of the app's own (engine ADR 0097) that holds each
symbol's plugin and catalog entry. It reads whole or not at all, and one that doesn't read is never
written over. An add, a remove or a move is one undo step. A new workspace starts with none. If the
panel's plugin is missing, the workspace opens without it and the list stays.

**Prices** come from the sources that provide `source.quotes` (engine ADR 0102), outside the graph.
Before each step the app gives the host every listed symbol while a window has the panel on screen
(`Windows::hidden_privileged_panels`), and none otherwise, which closes the connections. After the
step it hands each open panel its rows with `Host::set_panel_data`: at once if the list or the
active chart changed, and at most every 200 ms if a price did. `src.kraken` quotes over one
WebSocket for all its pairs. A price whose source lost its connection is muted, and so is its
change. The panel's heading says why in the status bar's word for it, as in "Watchlist ·
Reconnecting", or with how many rows it holds for if others are live, as in "Watchlist · 2
reconnecting". On the charted row the app gives the colour with the rows (`rows::old_price_ink`),
since no token is muted and reads on every theme's fill (engine #929).

**In the panel** the symbol of the window's active chart is marked. A click opens a symbol on that
chart and the charts linked to it, in the chart's own timeframe where the source has it. The arrow
keys move a ring of their own, Enter opens the row it's on, Delete removes it, and Alt with an arrow
moves it. A price is whole or not there, since one without its end reads as another price. A list
too narrow for all its rows first leaves out the symbols' quote currency, as in `BTC/…`, and then
the changes, for every row alike. A row's menu adds, moves and removes. Adding opens the source
picker (§12), whose next entry joins the list.

| Command | Chord | Does |
|---|---|---|
| `panel.watchlist` | Ctrl+Shift+L (⇧⌘L) | Opens the panel in the window, brings it forward if the shell left it out, or closes it if it's on screen |
| `panel.watchlist.add` | none | Opens the picker to add a symbol |
| `panel.watchlist.remove` | none | Removes the active chart's symbol |

## 20. The paper broker

`broker.paper` holds an account that fills orders at live prices without real money (engine ADR
0105). The app can give a market such an account, but doesn't bundle the broker before the order ticket
and the positions panel, since without them nobody could use it (#199).

**The account** calls nothing of the engine's.

`Account::step` takes one update: the rows a strategy appended, then what came of the prices, then
the rows by hand. It returns an answer for each order it touched, and `open_orders` and `standing`
say what rests and what is held. Prices and sizes are whole numbers of the market's steps, and cash
is a whole number of price step times size step, so no sum drifts. Only the fee and the slippage
round, against the user. What a resting order may cost or sell is claimed, so neither cash nor coins
go below 0. The crate's docs list what differs from the engine's `BacktestBroker`.

A position keeps its stop until a cancel, a fill, the stop's own `until` or a sale of what it covers
ends it. A stop that is moved without an `until` keeps its lifetime, and one can't be moved to a
time that has passed. One that expired can still be replaced by a row that was decided on before its
end, so a row that arrives a moment late still moves the stop. When a part of what is held is sold
at the market, the orders that would sell it too are cut in the order of engine ADR 0105: first
those of the input that sold, of each input those without a stop price first, and then the newest.
At each price the orders by hand trade before a strategy's, and a strategy's sale sells only what
they leave. Of each of the two the sales at the market and for one bar go first, then the others as
they came, and targets last. The engine's `BacktestBroker` has that order too, but there only the
sales at the market and for one bar go by hand first.

An order can have a target too, a limit order that sells at a gain. A stop and its target count on
the same coins, so the two are one claim (`account/claims.rs`), as large as the larger of them:
whatever adds up what is on sale adds up claims. What one of them sells comes off the other, and if
one bar reaches both, the stop sells. A row that moves a stop can move its target or give it one. If
the target sold after that row was decided on, the moved stop is smaller by that much, for which the
account remembers its last 20 such sales. A row that could be from before an older one gets no more
than what the old stop has left. The market says how many of the two an order may carry.

`Ledger` is the account with the history of its orders: the fill, the end or the refusal of each. It
turns both into values for the plugin's store, and gives an answer out only once the save that has it
is stored. If the store refuses a save, the broker drops the ledger with what it didn't tell and
opens the account again, as after a restart. One value has the account and the newest part of the
history, and pages of 128 orders have the older parts and never change. A save gives the new pages
first and the account last, so a crash between two writes leaves the account as it was before. A full
store can make room by giving up the oldest page. Each value begins with a version and a checksum.
The account's also has its name and its market. One that is damaged, from another version or of
another market is an error without an account, so nothing writes over it. An account that starts over
has pages of its own and an empty history, so its first save fits where the old one did. The orders
that end with it are told, but not again after a restart. The old pages can be deleted once it is
saved. It still knows the rows it took in, so none counts twice. A test keeps the largest account
under the 64 KiB of one host call. For that the id and the market's name may take 200 bytes each and
the currency 20. An account with longer ones never begins, and the log says so.

A test runs random orders and prices, sometimes with a restart in between, and works out the cash,
the coins and their average cost a second time from the fills alone after every step. It also keeps
its own list of the sales that rest, and checks for each that ends or gets smaller that one of these
reasons holds, and that the orders trade in the right order. Another runs the engine's own table of what must
come of stops and targets (`achart-trading`), which every broker has to pass.

**The node** has four inputs, the bars, a strategy's `orders`, the user's `hand_orders` and the
market's terms, and the outputs of engine ADR 0105: `fills`, `hand_fills`, `open_orders`,
`positions` and `terms`. Only the bars are required. It asks for storage and for orders on paper.

- *Reading.* `keeper.rs` reads the account at the first update. Until it is read the outputs hold
  nothing but an empty list of fills, and orders wait. One that has waited for 10 seconds is refused
  at the next update, whatever the account waits for. If the read fails, nothing is written and
  orders are refused, since the next read may find an account, so a failed read never becomes a new
  account. It reads again when something else wakes it, at most every 5 seconds. A new account
  begins only if the store's keys, listed right before that, have neither the account nor a page of
  it. It is saved before it takes its first row, since a page without its account looks like one that
  was lost, and it is told once it is saved. The pages that the last save wrote, or at least the
  newest one, are read with the account. So what filled in that save is told after a restart, however
  much it was, and so are at least the last 128 orders that ended.
- *The claim.* Two windows or two running copies of the app can have the same workspace open. So the
  node claims its account when it is built (`storage::claim`) and reads it only once the answer is
  yes. A read before that could find nothing while the other node is about to save. After a no, orders
  are refused as `in-use`, cancels are dropped, since they would end what the other node placed, and it
  claims again when something new comes, at most every 5 seconds. What came with that waits for the
  answer, as the other node may be gone by then. A claim that fails, as on a share where nothing can be
  locked, is no account and not one in use.
- *An account that is lost.* An open account is claimed again every 10 seconds at most, as another
  process can get it after a save-as whose lock failed (engine ADR 0021). Nothing is saved until the
  answer is there. After a no, what wasn't saved is refused, and the account is read anew once the node
  gets it back. That doesn't find every loss, nor at once. On a live market the node notices one about
  ten seconds after the host knows of it, and later with a slow store, and until then both write. The
  host may know of it much later itself, as it looks for a lost lock ever more rarely. Without an
  update the node checks nothing. And if the other process closes again before the next check, the
  answer is yes, and the node writes over what that process saved. That takes a lock that failed and
  two processes one after the other, and it ends once the host holds the account (engine ADR 0107).
- *Its state.* The outputs say nothing before there is an account, so the node reports how far it is
  with the call that a source reports its connection with: `Connecting` while it claims or reads,
  `Connected` with an account, `Offline` while another node has it, and `Error` if it can't be read or
  can't begin, as with steps that can't be used or the prices of another market. The app reads it with
  `Host::connection_state`. That is an agreement between `broker.paper` and this app alone, and it goes
  once the host holds the account (engine ADR 0107).
- *Saving.* An answer is told only once it is saved. A save that the store refuses three times drops
  the account and reads it again, and what was saved says which orders arrived: one of them in the
  account is enough, since a save arrives whole. A new account takes no order before it is saved
  itself, since pages without an account look like one that was lost. The refusals that the
  node gives itself, without an account or for another market, aren't saved.
- *Old pages.* A reset leaves the pages of the account before behind. Once the new one is saved, and
  after each start, the node looks for them and deletes four in each update, or all at once if the
  store is full. A save that found it full waits for that look to end. Without any of those the
  account's own oldest page goes.
- *Its market.* With the setting `market_terms` a new account waits until its source says the steps
  of prices and sizes and the smallest order, so it never begins with guessed ones. If they are
  finer than 12 decimals or can't be, none begins and the log says so. A saved one keeps those it
  began with. If the source says that it has another market than the account's, the account
  takes no price and refuses new orders, and the log says so. Cancels still work.
- *Exits.* `terms` says how many of a stop and a target an order may carry, as the source of the
  prices does in a column `exits`, and an order with more is refused as invalid. `src.kraken` says 1,
  since an order there has room for one. With a source that doesn't say it, it is 2.
- *Starting over.* A strategy that starts over loses its buys that rest and keeps its stops. When the
  broker itself starts over, as after a restart or with a new wire, no order ends.
- *What is saved of an account* holds its id, its market, the currency of its cash, what it started
  with and the version of the format, so accounts can be put together later without going by their
  keys (#227). The user never sees the id.

**The market's terms** come from `src.kraken`'s second output, one row with the market's name, the
currency, the smallest order, the steps and how many exits an order may carry. The name and the currency are there from the first
update, and the numbers follow from one more request after the history, which is tried again until it
succeeds and never holds up the chart. An account keeps the steps for good, so an answer about
another pair, or with a step that can't be one, counts as a failed one. Charts don't read that output.

**An account for a market** (`broker.rs`). A market is the plugin of a chart's source and the symbol,
such as `src.kraken:BTC/USD`, and has one account in a workspace. `broker::set_up` adds it in one undo
step: the broker, a source of its own with the settings of the chart's, and the host's node for orders
by hand (`Host::connect_hand_orders`). The source has bars of 15 minutes, or the nearest it offers,
whatever the chart shows. A stop so goes on working while the chart shows another market, or is
closed. The sample's market gets no account, as each copy of that source makes up prices of its own.

Changing the chart's timeframe or symbol must never reach an account, so three things hold, each with a
test:

- The broker has no owner and owns its source (engine ADR 0098). What a node owns gets nothing of a
  chart's or a window's settings, and goes and comes back with the node.
- Both have every one of their settings on themselves, also those that are a default when they are
  added. The host takes a value that equals a default for the default itself, and the next change of
  that default would reach the account.
- No chart draws the source. The host changes the source of a chart in place, and finds it from the
  first series with a legend. So whatever draws an account's outputs has to stand behind the prices.

A broker saves an order before it answers it, in a store of its own. The account itself is a part of
the workspace, so the app saves that in the first step after an account was added, by a redo too.
Else a crash in the next five minutes would take the account and leave its answered orders behind. If
that save fails, the app tries again every five seconds.

Each time the user chooses Trade (§11), the market of the chart in use gets an account if it has none,
whichever panels open with it. The shell says so with `trade.open`, `trade.open-ticket`,
`trade.open-positions` or `trade.open-account`, for the panels that are missing and have room. Nothing
else does that by itself, so a user who only looks at another symbol gets no account there. The
command "Add paper" (`trade.add-paper`) adds one in one step. It is there only while the ticket and
the broker are installed and the chart in use shows a market without an account. If an account can't
be added, the panels open without it, and the log says why. The app can run 16 accounts at a time,
since a plugin can claim only so many names (`broker::MOST_ACCOUNTS`). One more isn't added, and the
window says "Too many paper accounts". A workspace from before the host's node for orders by hand gets
that node when it opens.

**What the panels show** (`app/trade/desk.rs`). Before each step the app compares the market of the
chart in use in each window with what the window's ticket and positions panel show. A panel gets an
account in three ways, and all three change in one call: the wires to its inputs, the app data with the
names, and the broker its orders go to. Its orders are disconnected first and connected last. So
whichever of these fails, an order never goes to another account than that of the rows beside it. If the
wires or the names fail, the panel says "Account unreadable" and the log says why. If only the last one
fails, it shows the account and can't order.

- The wires are view wires (engine ADR 0108). They are no step of the history and aren't saved, so an
  undo neither makes nor moves one, and a click on another chart loses no redo. One of the user's edits
  can take one away, so the app looks at them before each step, and only there. Between two steps the
  screen shows the account of before, and an order goes there. If the user's own wire goes into an
  input, the panel says "Account unreadable".
- A panel starts over each time it turns to an account, and the line `since` is the time of that step. It
  shows nothing of the account from before it. On a market without an account all its wires go.
- A panel shows its account at once and can't order before the user chose. They do that for one panel by
  opening it, and for all of a window by choosing Trade, picking a symbol, adding an account, or a press
  that puts another chart in use there. The workspace may come from somebody else, and an undo can bring
  back a panel that it had. A market that changes its name isn't enough, since a source can call it what
  it likes, nor is another chart in use by itself, as when the one before closes. The app keeps the
  choice until the workspace closes, for the version of the plugin that the panel had then. Another
  version starts without one, unless the plugin ships with the app.
- A panel that stopped or left its window orders nowhere, and gets everything again once it is back. The
  others of its plugin go on.
- A panel whose update failed goes on drawing the rows it had. So its orders are disconnected right after
  that step, and it is told "Account unreadable", until an update works again. The engine doesn't do that
  itself yet (TJKDev1/achartengine#1176).
- How far an account is comes from the broker's report. A broker that stopped keeps its last one, so the
  app asks for that first. "Loading" shows after half a second.
- A price counts as live (`broker/price.rs`) if the broker's own source says that it is connected, a
  price came since it did, and the last one is less than 15 minutes old. A price came if the last bar
  changed. The first change after the source connected doesn't count, since it may be its history.
  Without a live price the ticket gets the age of the last one, and takes no order at the market.

**What becomes of an order** (`app/trade/orders.rs`, the words in `orders/words.rs`). A panel only
requests an order. The app carries the requests out after each input and each step
(`Host::carry_out_panel_orders`), before anything else can end the panel's connection. It follows each
order until its end is known, and no order ends without a word:

- What was bought, sold, placed, moved or cancelled gets a toast, with Cancel while the order rests or
  waits. So does an order that hasn't been answered after half a second.
- What went wrong, as in "Not sent", a refusal or "No answer", stands in the ticket that sent the order.
  The toast says it if that ticket doesn't: it is hidden, its window was closed, it shows another
  account or can't read it, or the order was placed before, since the ticket forgets it then. An order of any other panel
  always gets the toast, as that may be somebody else's plugin.
- "No answer" stays until the user closes it. Nothing is sent again.
- A close waits for the orders that could still change the position. If some hold it up, the toast names
  them, and its Cancel cancels them. A close that goes out beside an order without an answer says so.
- To the host a broker with another setting is another broker, and it never settles what it sent to the
  one before. The app knows an account by its name and market. If those are the same, it takes the word
  of the account's rows.
- Both panels get a line `unknown` for each order whose outcome nobody knows, with its name, size and
  prices. That is also one that the broker answered and has no row of. A ticket that was built anew
  hears of its own order while that is on its way too, or it would show an empty form beside it. The line comes in the
  step in which the outcome becomes unknown.
- 30 seconds after the last news of such an order the ticket also gets a line `new-order` for it, the
  oldest first, and lets the user start another one. The first one still counts as if it went through.
- A press orders nothing while a panel in its window shows another account than on the screen, so from
  the step that changed the account until the window has drawn again. Nor does one that was held during
  that step.
- On a system that never says which window is in front, the engine lets no press order, and the toast
  says "Not sent · Window has no focus".
- Nothing asks yet whether a stop may go, so whatever would remove one is refused with "Stop stays".

An undo can go back past the step that added an account. Its orders wait then until a redo or the user
adds it again, so the toast says how many: "Undone: trade mode · 2 orders paused". If one of the accounts
hasn't said yet what rests there, it gives no number. The plugin manager
counts an account as a use of the broker and of the plugin that gives its prices.

## 21. The positions panel

`panel.positions` shows an account in four tables: its positions, its orders, its balances, and a
history of what became of its orders. The app doesn't bundle it yet, because the shell offers Trade
as soon as it is installed (§11) and no broker's outputs reach a panel before #199.

**What it reads.** Its six inputs are a broker's `positions`, `open_orders`, `fills`, `hand_fills`
and `terms` (engine ADR 0105) and the bars of the market, for the last price.
`plugins/account-view`, which the order ticket uses too, has the code that reads them and writes
their numbers, since a wrong number costs money. Its `books.rs` reads the columns by name, with the
names in one place, and asks only for those an input is nothing without. A test reads a row with every
column of the engine's schemas (`achart-trading`), so a name or a type that changes there is noticed. The app tells it the rest
as app data named `positions.market.1`, a line for each thing: the symbol and its two currencies,
whether the broker still needs a key, is still reading its account or can't read it, whether the
source is connected, the user's time zone, and the orders whose outcome nobody knows. The line of
such an order ends in `strategy` if a strategy placed it, also when it is a cancel by hand that has
no answer, since the broker's own order of that name is the one meant. `market.rs` there has the
layout.

The rows and the app's data reach the panel on two ways, and after a switch either can come first. So
the data also has the time of the step in which the app connected this account and this market. Rows
from a start of the panel before that are the last account's, and until it starts over it says
"Loading". Without the time it stays so. A step's time never goes back, so nothing old passes for new.

None of the inputs is required, in the ticket too. So a panel that moves to another account starts over
at once with empty inputs, and keeps nothing of the last one while the new broker reads its store. It
says "Loading" until the broker has said what the account holds, which orders rest and what an order
costs and may be (`Books::are_told`). The history and the price can be missing without that.

The panel only shows: it has no permission, and sends no order.

**What it claims.** A value that is missing shows as a dash. "None", "No orders" and the like are
promises, so they show only where the broker says enough to be sure. An input without data reads as
empty, so until the broker has read its account the app says so, and the panel shows no table and no
counts: "Loading" after about half a second, which the app times, and nothing before that. An order
whose outcome nobody knows, but which the broker still lists, is one row with the broker's numbers.
A stop or a target is a price only where it is sure, too. Sizes and prices are shown as they are.
All sizes of a tab have as many decimals as the longest needs, and at least 4, or those of the
market's step if it has fewer; in Balances each asset has its own number. Prices have those of the
price step, or else of the broker's own columns, and only an average is rounded to them. The bars'
decimals never round a number, since a source picks them for a legend.

**What it works out.** A position's profit or loss is before fees. That of an order that closes the
position is what filling at its price would bring, after the fee of both sides. History reads every
row of the fills once, as it arrives, because an order's end only makes sense with what rested
before and whether it was cut down. It keeps the newest 500 that aren't about resting, and the first
200 letters of an exchange's message. How we put the engine's reasons is in `reason.rs` of `account-view`, by the constants of `achart-trading`. An order that never rested was
refused, and one that had rested ended. A stop or a target that the broker makes is never refused:
it has an id from 2^32 up and, in `of`, its own time. An exchange's own message is shown as plain
text on one line.

**What it withstands.** A panel that runs out of its instructions, or whose code panics, is gone,
and the engine leaves the last picture of one whose update fails on show. Both trading panels keep
out of that: whatever is in the rows, names and settings they are handed, an update ends without an
error, and what can't be read shows as "Account unreadable", with the ticket shut. A number no
market has (2^53 and more, infinite, or not a number) reads as missing. The tests in `whatever.rs`
feed the built panels random damaged rows.

Too many rows can still end a panel, because the app gives each message 100 million instructions and
the SDK reads all of them first. Each row adds about 8,000, so a panel that starts with some 12,000
rows of fills in one input runs out. So does one with 2,048 fills that each have 300 letters of a
message that isn't in Latin letters, about 190 million. The paper broker sends neither.

No message should cost more than a quarter of those instructions, since that is time on the window's
thread too. The tests in `costs.rs` hold that with the fullest account: 2,048 rows of fills, 250
orders at rest, long names, and a history in which each message is another one and as long as a
panel shows. The shipped build draws for less than the tests' one and reads for a little more, up to
26 million. So a cell of the table is written only where it shows. Of the cells whose widths differ
only by how great their numbers are, only the widest is written to find its column's width, and of
an exchange's messages only the eight with the most letters are measured. A shorter one with wider
letters may end in "…". Three cases cost more than a quarter: both inputs of fills full (42
million), 256 orders whose outcome is unknown (32 million) and a time zone with 1,000 changes (27
million).

**How it looks.** One `achart-ui` tree lays the tabs and the table out, scrolls, sorts and takes the
input, and `draw.rs` draws them in the rectangles of its semantic tree, as in the watchlist, because
the library's table has cells of one colour that start at the left. A press on a heading sorts by it
from the least, then from the greatest, then puts the broker's order back. In a narrow strip whole
columns go, for every row alike and in the turn that `table.rs` gives them: a number is never cut,
since one without its end reads as another. If the user has scrolled a table and a row arrives above
the ones on show, those stay in place.

## 22. The order ticket

`panel.ticket` takes an order from the user, says what it comes to and asks the host for it. The app
doesn't bundle it yet: its data and the connection to a broker come first (#201, #202).
`Draft` is what the user typed and chose, and `Sums` is what that comes to on an account. It reads the
account like the positions panel (§21), and the app tells it the rest as app data named
`ticket.account.1`. A panel holds one piece of data, so this has what the positions panel's says of
the market too. The rest is the account's name, whether that is of real money or on paper, the
broker's name, whether the app is locked or the market closed, how old the last price is, the user's
maximum, and when another order may start beside one nobody knows about. `account.rs` has the layout.
Data that doesn't say which kind of account it is, is refused, and shuts the form.

**When an order goes.** `Ticket::send` is the one place. A press sends the order that the last View
showed, and only if that is still the one the user has: after any other input the ticket has to be
drawn first. An order that went leaves nothing on show to send, so a double click or a held Enter
makes one. A press that makes a field write its number out sends nothing, and it doesn't matter
whether that was Enter in the field or a click on the button, which leaves the field before it is
pressed. That press stays spent until every finger and button is up. The second press of a double
click can send a number right after the first one wrote it out. That is enough on paper, and with
real money a confirmation always comes, with the number in it. A press that ends what an input
method composes sends nothing either. "Placed" is never taken from an answer alone, but from the
broker's rows.

While the button is held down the form keeps its numbers, and the release sends what the button said
when it went down. If anything but the price changed in between, or the account doesn't take that order
any more, nothing goes. The host may take no order from a press, as from the click that brings the
window to the front. It doesn't say why, so the form stays as it was.

A press counts from where it began. One that went down on a button that was grey or said "Sending…"
sends nothing, whatever the button says by the time it ends. The host doesn't tell how every press ends:
once the pointer has left the panel, the mouse's presses are over, and once the window loses the
keyboard, all are.

**How it goes.** The ticket has the permission for orders on paper and asks with the SDK's
`request_order`, which names no broker: that is the one the app connected the panel to. The host takes
one request for each press. While `can_order` says that no broker is connected, the button is shut and
the form stays open. The host answers that only for a View and an input, so the ticket keeps the last
answer for the steps between them. An order with a price has no end (`UNTIL_CANCELLED`), as without one
it would last for one bar. Each step reads all the news of every call. "Not sent" shows only when the
host says that the order never went out.

"Sending…" shows until the broker has answered, or started over before it did. From then on only the
broker's rows say what became of the order, and one that no row names is "Outcome unknown". That an
order was refused or ended stays once a row has said it, since the broker doesn't save the refusals
it makes itself and may start over without them, until a row shows the order as placed after all. An
order in the list of open orders is placed, whatever an older row says of it. If the news fail
before the host gave the order a name, no row can be known as its own. Then only the app can settle
it: the ticket takes the name of an order the app lists as `unknown`, if that has the same side,
size and prices.

A test in the app presses the button of the real module, in the real host, until the order is in the
list of the real paper broker (`app/trade/tests/ticket.rs`).

**Whose order it is.** Another account or another market empties the draft and the fields' undo. Each
call to the host keeps the account and the market it was made for, so its news change that order and no
other, and an order nobody has heard of comes back when the user does. Until the rows of the new
account are there (§21), the form is shut and counts with none. While an order is on its way, or nobody
knows what became of it, the form is shut too. That also holds for one by hand that the app lists as
`unknown` and the broker doesn't list, as after a restart. A panel has no clock, so the app says when
"New order" may show, and beside which order. That empties the form and opens it, unless another order
keeps it shut, which the note names. The ticket never sends the old order again.

Until a row of the broker's names it, an order nobody knows about counts as if it had gone through,
whoever placed it: a buy's worst cost comes off the cash, and a sale's coins off what can be sold. One
that the ticket sent itself counts also before the app lists it, and from then on for as long as the app
does.

**What it offers is what the broker takes.** The cash is counted in whole steps of the market, with the
fee and the slippage rounded up as the broker rounds them, so 100% is all of it and no step more. A
limit counts there with the taker's fee, since it may take a price at once. A sale at the market can
sell everything held but for what other sales by hand are about to sell, and any other sale what no
resting sale claims. The account also takes a sale by hand of coins that a strategy's sale for one bar
waits to sell. The ticket doesn't offer those, so there it offers less. An account holds at most 9×10¹⁵ steps of coins, which an `f64` can count. A test
runs both against the paper account on thousands of random accounts.

**What a sale leaves.** A sale at the market makes other sales smaller, by the order in engine ADR 0105.
`cuts` says how many stops, targets and limits are left and what they cover together. The broker doesn't
say which stop is the newest, so it tries every one as the newest and names only what is the same for
all, and nothing beyond eight orders. What is said of a stop is what the stop covers, and never the
size of its target: the two are named as one only where they are left with the same. While another sale
is about to trade, nothing is named at all. A stop with a limit that the last price allows may be, since
the price may have reached the stop before and the broker doesn't say so.

**What it says of a field** is on the field, in a few words. A number is put on the market's step when
the user leaves the field, a price on the nearest one and a size on the one below, and an Enter that
changes a number that way sends nothing.

**A comma can mean two things**, so one function in `plugins/account-view` (`typed`) reads every field
with a number in trading. `0,05` and `1.250,5` can mean only one number and are read as that. `1,500`
and `1.500` are read as the app writes numbers, 1500 and 1.5. Anything else is refused, and nothing is
repaired. A number that was typed or pasted with a comma, with points for thousands or with a `k`, as in
`95k`, is written out first and never goes on the same press. Nor does one that is typed as `1.500`,
unless the field writes that number just so, as in a market whose prices have three decimals.

**How it looks.** `achart-ui` takes the input and keeps the caret, the selection and the undo. Its
widgets stand one above the other where nobody sees them, and `parts.rs` hands a press on a part to
the widget it belongs to. `draw.rs` draws the parts in the places `places.rs` gives them, because
the library's options don't share a row and its fields start at the left (engine #1126). The rows
hang from the top and the sums and the button stand at the foot, so a choice or a note moves neither
a field nor the button. In a low panel the button still stays: the room kept for what doesn't show
goes first, then the rows move closer, and then the sums go. `words.rs` has every text, each with
shorter ones for a narrow panel, so that a number shows as a whole or not at all. Only a number in a
field may be longer than its place: it gets smaller and then ends in "…", and shows its digits
around the caret while the user is in it. An order on paper has a dashed button with "Paper" on it
and a real one a filled button that says "Review live", so they never differ by colour alone.
