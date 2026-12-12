# 0001: First-party plugin crates are MIT OR Apache-2.0

- Status: accepted
- Date: 2026-12-12
- Issue: #12

## Context

The app is GPL-3.0 with an additional permission ([PLUGIN-EXCEPTION.md](../../PLUGIN-EXCEPTION.md)):
plugins it loads through the plugin API may use any licence (engine ADR 0023). The engine and
its SDK are MIT OR Apache-2.0.

Most of the app is first-party plugins (VISION §3), and they are the best examples of the
plugin API that exist. Someone writing a source, an indicator or a panel will start by copying
one. If the first-party plugins were GPL, a copy would carry the GPL with it, and the plugin
exception would protect a plugin's licence only as long as its author wrote it from scratch.

## Options

1. **Everything GPL-3.0.** One licence in the repo. Copying a first-party plugin makes the
   copy GPL, which works against the exception.
2. **Plugin crates MIT OR Apache-2.0, the rest GPL-3.0.** The same licence as the engine and
   the SDK, so a copied plugin can take any licence. Two licences live in one repo, and each
   crate has to say which it uses.
3. **First-party plugins in a separate repo.** The licence boundary is a repo boundary. A
   change to the host and the plugin it needs becomes two pull requests, and the plugins can't
   share the app's workspace, lints and CI.

## Decision

Option 2. Each crate in `plugins/` sets `license = "MIT OR Apache-2.0"` itself, and
`plugins/LICENSE-MIT` and `plugins/LICENSE-APACHE` hold the texts. The workspace's default
licence, `GPL-3.0-only`, covers the app's own crates in `crates/`.

## Consequences

- Anyone can copy a first-party plugin into a plugin of their own under any licence.
- A plugin crate can't use code from the GPL crates, and doesn't need to: it depends on the SDK
  alone.
- `deny.toml` keeps the engine's permissive list for plugins and dependencies, and allows
  GPL-3.0 by name for each app crate, so a GPL dependency can't slip into a plugin.
- A new plugin crate sets its licence itself. Writing `license.workspace = true`, as the app's
  crates do, would make it GPL.
