#!/usr/bin/env bash
# Checks every bundled theme, overlay and preset in assets/themes/ against docs/DESIGN-SYSTEM.md §8 (#7).
#
# Arguments go on to cargo, such as `--locked`.
#
# Usage: scripts/check-themes.sh [cargo argument...]
set -euo pipefail

cd "$(dirname "$0")/.."
cargo run --bin theme-check "$@" -- assets/themes
