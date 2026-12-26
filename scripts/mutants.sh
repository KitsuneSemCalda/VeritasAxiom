#!/usr/bin/env bash
# Run `cargo mutants` under a memory cap. Arguments go to it, for example: -p veritas-infer
# Some mutants allocate without end, and `--timeout` does not stop them before the machine runs out
# of memory. The kernel kills the offending test inside the scope and the run goes on.
# VERITAS_MUTANTS_MEMORY (4G), VERITAS_MUTANTS_JOBS (2) and VERITAS_MUTANTS_TIMEOUT (60, seconds)
# change the defaults.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if ! command -v systemd-run >/dev/null; then
  echo "mutants.sh: systemd-run is needed to cap memory; not running without the cap" >&2
  exit 1
fi
# Build copies are large: keep them on disk, since /tmp is often held in RAM.
tmp="${XDG_CACHE_HOME:-$HOME/.cache}/veritas-mutants-tmp"
mkdir -p "$tmp"
cargo=(cargo)
command -v mise >/dev/null && cargo=(mise x rust@1.95.0 -- cargo)
exec systemd-run --user --scope \
  -p "MemoryMax=${VERITAS_MUTANTS_MEMORY:-4G}" -p MemorySwapMax=0 -p OOMPolicy=continue -- \
  env TMPDIR="$tmp" "${cargo[@]}" mutants \
  -j "${VERITAS_MUTANTS_JOBS:-2}" --timeout "${VERITAS_MUTANTS_TIMEOUT:-60}" "$@"
