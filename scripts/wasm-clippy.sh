#!/usr/bin/env bash
# Runs clippy on every plugin in plugins/ for wasm32. The SDK's exports exist only there, so the
# native clippy run never sees the code they expand to.
#
# Usage: scripts/wasm-clippy.sh
set -euo pipefail

cd "$(dirname "$0")/.."
args=()
for manifest in plugins/*/Cargo.toml; do
  args+=(-p "$(sed -n 's/^name = "\(.*\)"$/\1/p' "$manifest" | head -n 1)")
done
cargo clippy "${args[@]}" --target wasm32-unknown-unknown --locked -- -D warnings
