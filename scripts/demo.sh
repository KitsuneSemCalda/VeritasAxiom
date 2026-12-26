#!/usr/bin/env bash
# Exercise the reference rules without installing hooks or using the operator's state.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p veritas-engine --target-dir target

manifest=$(mktemp "${TMPDIR:-/tmp}/veritas-demo.XXXXXXXX")
trap 'rm -f -- "$manifest"' EXIT
(
  cd constitution
  if command -v sha256sum >/dev/null; then
    sha256sum *.md
  else
    shasum -a 256 *.md
  fi
) > "$manifest"

engine=(./target/debug/veritas-engine --constitution "$PWD/constitution" --manifest "$manifest" --no-state)
"${engine[@]}" --check >&2
for command in 'git status' 'git push' 'git push --force'; do
  "${engine[@]}" --explain "$command"
done
