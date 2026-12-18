#!/usr/bin/env bash
# Lints every first-party plugin's compiled ABI 11 settings schema against docs/SETTINGS.md (#28).
# Run scripts/build-plugins.sh first so target/release/plugins holds the built .wasm modules.
#
# Arguments go on to cargo, such as `--locked`.
#
# Usage: scripts/check-schemas.sh [cargo argument...]
set -euo pipefail

cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}
cargo run --bin schema-lint "$@" -- \
  --plugins-dir plugins \
  plugins/schema-lint.toml \
  "$target/release/plugins"
