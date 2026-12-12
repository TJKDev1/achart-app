#!/usr/bin/env bash
# Decides whether a CI run needs the Rust jobs, and what the mutants job compares against. A copy
# of the engine's script. Writes two outputs to $GITHUB_OUTPUT:
#
# - `code`: `false` when every file the change touches is documentation that no code reads, and
#   `true` otherwise. A manual run, a new branch, or a base commit the checkout doesn't have runs
#   everything.
# - `base`: the commit to diff against, or empty when there is none (a new branch, or a manual
#   run without one). The mutants job tests the whole workspace when it is empty.
#
# Usage: BASE=<sha> HEAD_SHA=<sha> EVENT=<event name> scripts/ci-changes.sh
set -euo pipefail

docs_only='^(docs/|[^/]+\.md$|LICENSE$)'
base=
if [ -n "$BASE" ] && [ "$BASE" != 0000000000000000000000000000000000000000 ] \
  && git cat-file -e "$BASE^{commit}" 2>/dev/null; then
  base=$(git rev-parse "$BASE^{commit}")
fi

code=true
if [ "$EVENT" != workflow_dispatch ] && [ -n "$base" ]; then
  changed=$(git diff --name-only "$base" "$HEAD_SHA")
  if [ -n "$changed" ] && ! grep -qvE "$docs_only" <<<"$changed"; then
    code=false
  fi
fi

echo "code=$code"
echo "base=$base"
{
  echo "code=$code"
  echo "base=$base"
} >>"${GITHUB_OUTPUT:-/dev/null}"
