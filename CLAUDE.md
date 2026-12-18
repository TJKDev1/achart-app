# achart-app: notes for Claude

The app built on AChartEngine (`../achartengine`). The engine's `CLAUDE.md`,
`docs/DESIGN.md` and `docs/STYLE.md` apply here too, except where this file says otherwise.

**[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) describes how the app works today**, and
[docs/VISION.md](docs/VISION.md) holds the roadmap. Update `docs/ARCHITECTURE.md` in the same PR
when a change makes a section wrong. Before changing any UI, theme, layout or plugin settings,
read [docs/DESIGN-SYSTEM.md](docs/DESIGN-SYSTEM.md) and [docs/SETTINGS.md](docs/SETTINGS.md).

## Commands

- Bundled assets: `bash scripts/build-plugins.sh` builds bundled WASM modules, checks size budgets and stages bundled themes
- Schema lint: `bash scripts/check-schemas.sh` checks bundled plugins' settings schemas against `docs/SETTINGS.md` (after `scripts/build-plugins.sh`)
- Theme check: `bash scripts/check-themes.sh` checks bundled themes, overlays and presets against `docs/DESIGN-SYSTEM.md` §8
- wasm32 lint: `bash scripts/wasm-clippy.sh` checks plugin exports that native clippy misses
- Prose: `bash scripts/check-prose.sh`
- Local engine: use an uncommitted `.cargo/config.toml` `[patch]` block as in `README.md`, and
  leave `Cargo.lock` patch edits out of commits (CI runs with `--locked`)

## UI and plugins

- Build screens with `achart-ui` widgets and theme tokens (`color.*`, `space.*`, `radius.*`,
  `width.*`, `size.*`, `font.*`). Never hardcode colours or pixel sizes in a plugin; declare a
  `plugin/<id>/<token>` defaulting to a role when the engine has none (`docs/DESIGN-SYSTEM.md` §5).
- Neutral accent only. No purple, violet, indigo or magenta, and no gradients or tinted washes
  (`docs/DESIGN-SYSTEM.md` §3).
- Minimal text: 1 to 3 words per label, sentence case, tabular numerals for prices and sizes, and
  no sentences explaining what the UI does (`docs/DESIGN-SYSTEM.md` §4). Keep engine terms
  (`layer`, `scope`, `target`, `override`, `variant`, `node`, `schema`) out of user-facing copy
  (`docs/SETTINGS.md` §11).
- Apply edits live with an Undo toast; only the trust screens ask for confirmation
  (`docs/SETTINGS.md` §1).
- Give the chart the space. Keep panels flat on `color.surface-1` with `color.divider` lines;
  avoid nested boxed cards, decorative badges, redundant headings and chrome that crowds the chart.
- Review every first-party plugin against the Definition of Done in `docs/DESIGN-SYSTEM.md` §5
  before merging.
- Verify UI changes visually: once headless PNG rendering is available, render changed screens
  under the bundled themes (including `AChart` light and dark, `Swiss` and `Red up`) and inspect
  the images before opening a PR. Until then, verify changes by running the app or note any
  unrendered UI in the PR.

## Rules

- Use only the engine's public API. If the app needs something the engine lacks, add it to the
  engine first (ADR 0023 there). Code goes in the engine when a second app on the engine would
  otherwise write it again; code that decides how AChart looks or which markets it trades on
  stays here.
- Broker programs never steer the app: follow `docs/NEUTRALITY.md`.
- This repo is public under GPL-3.0 with a plugin exception. Keys, exchange agreements and
  anything else private stay out of it, its issues and its commit messages.
- Don't add a dependency without asking first.

## CI

CI runs every check, mutation tests included, and skips the Rust jobs on a docs-only change.
Its `required` job is the one check `main` requires; the engine's `CLAUDE.md` covers how to work
with it.
