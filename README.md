# AChart

A desktop charting and trading app for traders, built on
[AChartEngine](https://github.com/TJKDev1/achartengine). Most of the app is plugins, written
against the same public plugin API anyone can use.

> **Status:** skeleton. The app opens one window with a chart of sample bars.
> [docs/VISION.md](docs/VISION.md) describes what the app will be.

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) describes how the app works today, and
  [docs/adr](docs/adr/README.md) records the app's decisions.
- Scripts are written in [ChartScript](https://github.com/TJKDev1/chartscript).
- [docs/NEUTRALITY.md](docs/NEUTRALITY.md) lists what exchange broker programs may never change
  in the app.
- Which code lives here and which in the engine: the engine's
  [ADR 0023](https://github.com/TJKDev1/achartengine/blob/main/docs/adr/0023-open-app-and-desktop-host.md).

## Building and running

You need [rustup](https://rustup.rs). `rust-toolchain.toml` picks the Rust version and the
wasm32 target. Build the first-party plugins first, then run the app:

```sh
bash scripts/build-plugins.sh
cargo run
```

`scripts/build-plugins.sh` builds every crate in `plugins/` for `wasm32-unknown-unknown` with
the workspace's size-optimized `plugin` profile, copies each module into the `plugins` folder beside the `achart` binary, and copies the bundled
themes from `assets/themes/` into the `themes` folder beside it. It also fails if a module grows
past the size budget or holds a path from your home folder. Run it again after you change a plugin or a bundled theme.

The app keeps your preferences (`preferences.toml`), theme files and workspace in a data
folder: `%APPDATA%\AChart` on Windows, `~/Library/Application Support/AChart` on macOS, and
`$XDG_DATA_HOME/achart` (or `~/.local/share/achart`) on Linux. Theme files you add go in
`themes`, and `theme.toml` holds your changes to the theme. The app opens the workspace in
`workspaces/default` on start, with its windows and each chart's range, saves it every five
minutes if it changed, and saves it when you close the last window. If the workspace file is
damaged, the app renames the folder to `default.damaged`, with what the plugins stored in it,
and starts a new workspace; rename it back to restore it, or delete it. A workspace file the app
can't read, such as one from a newer version, stays as it is, and the app saves nothing while it
runs. To start a new workspace, quit, move or delete `workspaces/default`, and start the app
again. To start over yourself,
delete `workspaces/default/workspace.json`: the new workspace keeps what the plugins stored in
the folder. Deleting the whole folder deletes that too.

The window icons are `assets/brand/icon-16.rgba` to `icon-64.rgba`, raw pixels of the brand
mark on a teal tile, and the `.exe` icon is `assets/brand/achart.ico`, which `build.rs` embeds on
Windows. After changing the mark, run `python scripts/rasterise-icon.py`, which needs Edge,
Chrome or Chromium, and commit the new files. Building on Windows needs `rc.exe` from the Windows
SDK, which comes with the Visual Studio C++ build tools that Rust's MSVC toolchain already needs.

The checks CI runs are in `.github/workflows/ci.yml`. `lefthook install` sets up the same git
hooks as the engine: formatting, the prose check and the commit message check on commit, and
clippy, the wasm32 clippy, the tests and `cargo deny` on push.

## Plugins

Each first-party plugin is a crate in `plugins/<id>/`, licensed MIT OR Apache-2.0
([plugins/LICENSE-MIT](plugins/LICENSE-MIT), [plugins/LICENSE-APACHE](plugins/LICENSE-APACHE)),
so you can copy one to start your own. A bundled plugin also needs an entry in the table in
`crates/achart/src/bundled.rs`, which lists the permissions the app grants it: the app skips a
module whose id isn't there. `plugins/src.sample` is a source of made-up bars whose
every number comes from its settings. Its tests run its wasm build through the engine's test
harness, beside its native node. `plugins/src.kraken` is a live source of Kraken's public market
data, with a catalog of its spot pairs; [its README](plugins/src.kraken/README.md) covers
Kraken's limits and terms. `plugins/chart.candles` and `plugins/chart.line` build the engine's
candles and line as series plugins; every chart draws its source's bars with the candles.
`plugins/chart.volume` draws volume bars, which a new workspace's chart shows under the price.
`plugins/ind.ma` is a moving average and `plugins/ind.rsi` the relative strength index, which
Indicators in the top bar adds to a chart. `plugins/chart.oscillator` draws RSI between its levels.
`plugins/shell.default` provides the Workstation layout: top bar, drawing-tools rail, right panel
dock, status bar, corner price readout and chart context menu. `plugins/tool.trendline` builds the
engine's trend line as a drawing tool. `plugins/panel.watchlist` lists symbols with their live prices
in the right panel dock.

To install a plugin of your own, start the app with `cargo run -- --install <plugin.wasm>`. It
shows what the plugin asks for and installs it into `plugins` in the data folder if you approve.
Ctrl+Shift+X, or ⇧⌘X on macOS, opens the plugin manager, where you review or remove what you
installed.

## Working on the app and the engine together

Check both out side by side:

```
achart/
  achartengine/
  achart-app/
```

The app depends on the engine by git revision, pinned in `Cargo.toml`. To use your local engine
checkout instead, add this uncommitted `.cargo/config.toml` here (it's in `.gitignore`), with an
entry for each engine crate in `[workspace.dependencies]`:

```toml
[patch."https://github.com/TJKDev1/achartengine"]
achart-chart = { path = "../achartengine/crates/achart-chart" }
achart-core = { path = "../achartengine/crates/achart-core" }
achart-desktop = { path = "../achartengine/crates/achart-desktop" }
achart-draw = { path = "../achartengine/crates/achart-draw" }
achart-host = { path = "../achartengine/crates/achart-host" }
achart-host-wasmtime = { path = "../achartengine/crates/achart-host-wasmtime" }
achart-market-series = { path = "../achartengine/plugins/market-series" }
achart-sdk = { path = "../achartengine/crates/achart-sdk" }
achart-series = { path = "../achartengine/crates/achart-series" }
achart-ui = { path = "../achartengine/crates/achart-ui" }
achart-view = { path = "../achartengine/crates/achart-view" }
```

The patch changes `Cargo.lock`, so leave that change out of your commits. The git hooks,
`scripts/build-plugins.sh` and `scripts/wasm-clippy.sh` run cargo without `--locked`, so they
work with the patch. CI passes `--locked`, and fails if the committed `Cargo.lock` doesn't match
`Cargo.toml`.

## License

[GPL-3.0](LICENSE), with an [additional permission](PLUGIN-EXCEPTION.md) that lets plugins of
any licence run in the app. The engine and ChartScript are MIT OR Apache-2.0.
