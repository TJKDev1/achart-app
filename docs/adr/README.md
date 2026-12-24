# Decision records

Each page here records one decision that belongs to the app: the problem, the options, what we
chose and what follows from it. Decisions every app on the engine needs are recorded in the
engine's [docs/adr](https://github.com/TJKDev1/achartengine/tree/main/docs/adr) instead, and
"engine ADR 0023" in these docs means one of those.

[ARCHITECTURE.md](../ARCHITECTURE.md) describes the app as it is; a record explains how a part
of it was decided. A later record can supersede an earlier one, and its status line says so.

To record a decision, copy the [template](0000-template.md) to the next free number and add a
line below.

| Record | Decision |
|---|---|
| [0001](0001-plugin-crates-are-permissive.md) | First-party plugin crates are MIT OR Apache-2.0, while the app is GPL-3.0 |
| [0002](0002-no-new-dependencies-in-a0.md) | No new dependencies in A0; the data folder lookup starts in the app |
| [0003](0003-bundled-plugin-grants.md) | Bundled plugins get only the permissions in a compiled-in table |
| [0004](0004-installed-plugins-apart-from-bundled.md) | Installed plugins live in the data folder, apart from the bundled ones, with the user's grants only |
| [0005](0005-winresource-for-the-exe-icon.md) | `winresource` embeds the icon and version info in the Windows `.exe` |
| [0006](0006-watchlist-list-and-prices.md) | The app keeps the watchlist in the workspace, and the sources quote it outside the graph |
| [0007](0007-live-trading-is-part-of-the-app.md) | The app itself trades for real, with a module for each exchange. Paper brokers, tickets and strategies stay plugins |
