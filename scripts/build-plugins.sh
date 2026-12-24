#!/usr/bin/env bash
# Builds every first-party plugin in plugins/ for wasm32, stages the modules into a `plugins`
# folder beside both the debug and release `achart` binaries, and stages `assets/themes/*.toml`
# into a `themes` folder beside them so `cargo run` and `cargo run --release` find both. Each
# plugin module is named after its crate's folder, which is the plugin's id, such as
# `src.sample.wasm`.
#
# The modules build with the workspace's `plugin` profile, which optimizes for size, links with
# fat LTO and strips symbols. The series that draw every frame build with `plugin-series`, the
# same at full speed (see `profile_for` and Cargo.toml). Paths under the workspace, the cargo home and the rustup home are
# remapped to `/achart`, `/cargo` and `/rustup`, so the panic messages in shipped modules don't
# hold the build machine's home folder, and the script fails if a module still does.
#
# It also checks each module's release build against a size budget, gzipped, as the engine does
# for its SMA plugin. Every plugin carries the engine's core, ABI and SDK, so the budget catches
# code size creeping in while it's still easy to take out. When a change grows a plugin for a good
# reason, raise its budget in the same commit and say why in the message. A plugin without a
# budget of its own below gets the default.
#
# Arguments go on to cargo, such as `--locked`, which CI passes. Leave it out with the README's
# local [patch], which changes Cargo.lock.
#
# Usage: scripts/build-plugins.sh [cargo argument...]   (needs cargo and gzip)
set -euo pipefail

# About 10% above src.sample, which was 64,963 bytes when the budget was set.
default_budget=72000

# The budget of plugin $1.
budget_for() {
  case $1 in
    # About 10% above its 138,061 bytes when the budget was set. It holds a source node and a
    # catalog node, a JSON reader for Kraken's answers, the SDK's network, storage and service
    # calls, and Rust's float parser for Kraken's decimal prices.
    src.kraken) echo 152000 ;;
    # About 10% above their 63,495 and 61,835 bytes after engine updates added theme-token
    # series settings, legend paints, and 1M-row level-of-detail support. Each holds the
    # engine's series code and the SDK's series exports, and no node.
    chart.candles) echo 70000 ;;
    chart.line) echo 68000 ;;
    # About 10% above its 59,286 bytes when the budget was set. It holds the engine's histogram
    # and the SDK's series exports, and no node.
    chart.volume) echo 65000 ;;
    # About 10% above its 58,746 bytes when the budget was set. It holds the engine's line and the
    # SDK's series exports, and no node.
    chart.oscillator) echo 65000 ;;
    # About 10% above its 180,286 bytes when the budget was set. It carries `achart-ui`'s widget
    # library for the Workstation top bar, toolbar rail and dock headers, plus the SDK's shell
    # exports.
    shell.default) echo 198000 ;;
    # About 10% above its 34,262 bytes when the budget was set. A tool has no node or settings.
    tool.trendline) echo 38000 ;;
    # About 10% above its 155,775 bytes when the budget was set. It carries `achart-ui`'s widget
    # library, for the list and its menu.
    panel.watchlist) echo 171000 ;;
    *) echo "$default_budget" ;;
  esac
}

# The cargo profile of plugin $1.
profile_for() {
  case $1 in
    chart.candles | chart.line | chart.oscillator | chart.volume) echo plugin-series ;;
    *) echo plugin ;;
  esac
}
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}

ids=()
packages=()
for manifest in plugins/*/Cargo.toml; do
  # A crate that says it has no module yet, under [package.metadata.achart].
  if grep -q '^module = false$' "$manifest"; then continue; fi
  ids+=("$(basename "$(dirname "$manifest")")")
  packages+=("$(sed -n 's/^name = "\(.*\)"$/\1/p' "$manifest" | head -n 1)")
done

# Add the remaps to any rustflags already set, such as CI's `-D warnings`. The encoded form keeps
# paths with spaces in one piece, and cargo reads it before RUSTFLAGS.
root=$(pwd -P)
remaps=(
  "--remap-path-prefix=$root=/achart"
  "--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
  "--remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup"
)
flags=()
if [ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]; then
  IFS=$'\x1f' read -r -a flags <<<"$CARGO_ENCODED_RUSTFLAGS"
elif [ -n "${RUSTFLAGS:-}" ]; then
  read -r -a flags <<<"$RUSTFLAGS"
fi
flags+=("${remaps[@]}")
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; printf '%s' "${flags[*]}")
export CARGO_ENCODED_RUSTFLAGS

for profile in plugin plugin-series; do
  args=()
  for i in "${!ids[@]}"; do
    if [ "$(profile_for "${ids[$i]}")" = "$profile" ]; then args+=(-p "${packages[$i]}"); fi
  done
  if [ "${#args[@]}" -gt 0 ]; then
    cargo build --profile "$profile" --target wasm32-unknown-unknown "${args[@]}" "$@"
  fi
done

over=0
mkdir -p "$target/debug/plugins" "$target/release/plugins"
for i in "${!ids[@]}"; do
  id=${ids[$i]}
  wasm="$target/wasm32-unknown-unknown/$(profile_for "$id")/${packages[$i]//-/_}.wasm"
  size=$(gzip -9c "$wasm" | wc -c | tr -d ' ')
  budget=$(budget_for "$id")
  echo "$id: $size bytes gzipped (budget $budget)"
  if [ "$size" -gt "$budget" ]; then
    echo "error: $id is over the size budget by $((size - budget)) bytes" >&2
    over=1
  fi
  for home in /Users/ "$HOME"; do
    if grep -a -q -F "$home" "$wasm"; then
      echo "error: $id holds the path $home; check the --remap-path-prefix flags above" >&2
      over=1
    fi
  done
  cp "$wasm" "$target/debug/plugins/$id.wasm"
  cp "$wasm" "$target/release/plugins/$id.wasm"
done

# Stage bundled themes beside both binaries, clearing stale files if a theme is renamed or removed.
for profile in debug release; do
  mkdir -p "$target/$profile/themes"
  rm -f "$target/$profile/themes"/*.toml
  cp assets/themes/*.toml "$target/$profile/themes/"
done
exit "$over"
