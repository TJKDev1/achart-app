# 0004: Installed plugins live in the data folder, apart from the bundled ones

- Status: accepted
- Date: 2026-12-12
- Issue: #21

## Context

The app ships its first-party plugins in a `plugins` folder beside the binary, and grants each
only what a table compiled into the binary lists ([ADR 0003](0003-bundled-plugin-grants.md)).
Users also install plugins from `.wasm` files. The engine's `PluginFolder` keeps those in a
folder the app picks, each with the grants the user approved in the permission prompt, and
asks again when an upgrade asks for more (engine ADR 0059).

So the app has to decide where installed plugins go, which grants each kind runs with, and
what happens when an installed plugin has the id of a bundled one.

## Options

1. **One folder for both.** Install into the folder beside the binary. An installer that
   replaces the app's files would also replace or delete the user's plugins, the folder may not
   be writable without admin rights, and a module there would need both the table and a grants
   file to say what it may do.
2. **Installed plugins in the data folder, the table for bundled ones only.** The user's
   plugins survive reinstalling the app, the folder is the user's own, and each kind has one
   source of grants. An installed plugin could still claim a bundled plugin's id.
3. **As option 2, and the bundled table also caps installed plugins.** A plugin the user
   approved for the network would still get nothing the table doesn't list, so the prompt
   would ask questions whose answers don't count.

## Decision

Option 2. Installed plugins live in `plugins/` in the data folder, in the engine's
`PluginFolder` layout, and run with exactly the grants the user approved. The bundled table is
the ceiling for bundled plugins alone.

Nothing installed runs before the user decides. A plugin whose folder has no grants file, or
grants written for another module, as when `plugin.wasm` was swapped after the user approved
it, isn't loaded at all, not even with no permissions: its commands would join the keymap and
its nodes would run. The plugin manager lists it as undecided, and it loads once the user
reviews it.

A bundled plugin's id stays the bundled plugin's. The install refuses a file with that id
before showing the prompt, and if such a plugin is in the folder anyway, the start skips it and
reports it. Letting it replace the bundled plugin would let a file the user was talked into
installing take over a plugin the app trusts without a prompt, and loading both is impossible,
since the host loads one plugin per id.

## Consequences

- Reinstalling or upgrading the app leaves the user's plugins and their grants alone.
- Each plugin's permissions come from one place: the table for bundled plugins, the user's
  answer for installed ones. A module the user never answered for doesn't run.
- A first-party plugin can't be upgraded by installing a newer `.wasm`; it updates with the app.
  When first-party plugins update on their own, this record needs revisiting.
