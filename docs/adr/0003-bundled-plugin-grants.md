# 0003: Bundled plugins get only the permissions in a compiled-in table

- Status: accepted
- Date: 2026-12-12
- Issue: #11

## Context

The app ships its first-party plugins as wasm modules in a `plugins` folder beside the binary.
A plugin the user installs gets the permission prompt, and the engine keeps what the user
approved (engine ADR 0059, #21). A bundled plugin should start without a prompt, because the
user installed it with the app.

The folder isn't a trust boundary. Another program or a careless copy can put a module there,
or swap one for a module that asks for more, such as the network or secrets. Whatever decides a
bundled plugin's permissions must not come from that folder.

## Options

1. **Grant whatever a bundled module's manifest asks for.** No table to keep. A swapped module
   gets every permission it asks for without a prompt.
2. **Sign the bundled modules and check the signature.** Strong, but it needs signing keys, a
   verifier and release tooling, which arrive with installers and plugin signatures (#4,
   TJKDev1/achartengine#130).
3. **A table compiled into the binary** of each bundled plugin's id and the permissions the app
   grants it. A module loads with the permissions its manifest asks for that the table also
   lists, and a module whose id isn't in the table doesn't load.

## Decision

Option 3, in `crates/achart/src/bundled.rs`. Each permission must match whole: a grant of the
network to one host doesn't cover a request for two hosts. The table also marks the plugins the
app can't start without, so a missing one stops the app with a message saying how to build
them.

## Consequences

- A swapped module runs with no more than the real plugin would. A dropped-in module doesn't
  run at all.
- Adding a first-party plugin means adding a row to the table, and a reviewer sees every
  permission the app grants in one place.
- A module that asks for less than its row runs with less: the table is a ceiling.
- Signatures can be added later on top of the table without changing what it grants.
