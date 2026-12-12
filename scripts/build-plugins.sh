#!/usr/bin/env bash
# Builds every first-party plugin in plugins/ for wasm32 and puts the modules where the app loads
# its bundled plugins: a `plugins` folder beside the `achart` binary. Both the debug and the
# release binary get them, so `cargo run` and `cargo run --release` both find them. Each module is
# named after its crate's folder, which is the plugin's id, such as `src.sample.wasm`.
#
# It also checks each module's release build against a size budget, gzipped, as the engine does
# for its SMA plugin. Every plugin carries the engine's core, ABI and SDK, so the budget catches
# code size creeping in while it's still easy to take out. When a change grows a plugin for a good
# reason, raise the budget in the same commit and say why in the message.
#
# Arguments go on to cargo, such as `--locked`, which CI passes. Leave it out with the README's
# local [patch], which changes Cargo.lock.
#
# Usage: scripts/build-plugins.sh [cargo argument...]   (needs cargo and gzip)
set -euo pipefail

# About 10% above src.sample, which was 64,963 bytes when the budget was set.
budget=72000
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}

ids=()
packages=()
for manifest in plugins/*/Cargo.toml; do
  ids+=("$(basename "$(dirname "$manifest")")")
  packages+=("$(sed -n 's/^name = "\(.*\)"$/\1/p' "$manifest" | head -n 1)")
done

args=()
for package in "${packages[@]}"; do args+=(-p "$package"); done
cargo build --release --target wasm32-unknown-unknown "${args[@]}" "$@"

over=0
mkdir -p "$target/debug/plugins" "$target/release/plugins"
for i in "${!ids[@]}"; do
  id=${ids[$i]}
  wasm="$target/wasm32-unknown-unknown/release/${packages[$i]//-/_}.wasm"
  size=$(gzip -9c "$wasm" | wc -c | tr -d ' ')
  echo "$id: $size bytes gzipped (budget $budget)"
  if [ "$size" -gt "$budget" ]; then
    echo "error: $id is over the size budget by $((size - budget)) bytes" >&2
    over=1
  fi
  cp "$wasm" "$target/debug/plugins/$id.wasm"
  cp "$wasm" "$target/release/plugins/$id.wasm"
done
exit "$over"
