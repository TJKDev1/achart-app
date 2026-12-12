# 0002: No new dependencies in A0, and the data folder lookup starts in the app

- Status: accepted
- Date: 2026-12-12
- Issue: #11

## Context

The A0 skeleton needs a place for the user's preferences and workspaces. Each system has its own
folder for app data: `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and the
XDG Base Directory rules on Linux and the BSDs. Crates such as `dirs` and `directories` find
these folders, but the app adds no dependency without asking (CLAUDE.md), and every dependency
is a crate to audit, keep licensed and keep up to date.

The engine's `achart-desktop` takes folders from the app and reads no environment variable or
platform folder itself (engine ADR 0059). Engine ADR 0023 says code goes in the engine when a
second app on the engine would otherwise write it again, and that when this isn't clear yet the
code starts in the app.

## Options

1. **A crate such as `dirs`.** Well tested on every system. A new dependency, and more than the
   app needs: it knows a dozen folders, and the app uses one.
2. **The standard library, in the app.** A few dozen lines and a table of tests. The app has to
   follow the systems' rules itself, such as treating a relative `XDG_DATA_HOME` as unset.
3. **The standard library, in `achart-desktop`.** Every app on the engine would share it. No
   second app exists yet, so the engine would be guessing at what one needs.

## Decision

No new dependencies in milestone A0: the skeleton uses the engine's crates and the standard
library alone. For the data folder that means option 2. `crates/achart/src/data_folder.rs` reads
the environment variables, and `System` makes each system's rule testable on any system.

The lookup moves to `achart-desktop` once a second app on the engine needs it, under engine
ADR 0023's rule.

## Consequences

- `Cargo.lock` holds only the engine and what the engine needs, which keeps `cargo deny` and
  reviews small.
- The app owns the data folder rules and their tests, including empty and relative variables
  and a missing `HOME`.
- A later milestone that needs a dependency asks for it in its issue and records the choice
  here, so this record doesn't become a reason to write a crate's worth of code by hand.
