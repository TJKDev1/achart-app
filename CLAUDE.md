# achart-app: notes for Claude

The app built on AChartEngine (`../achartengine`). The engine's `CLAUDE.md`,
`docs/DESIGN.md` and `docs/STYLE.md` apply here too, except where this file says otherwise.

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
