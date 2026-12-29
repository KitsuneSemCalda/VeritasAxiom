#!/usr/bin/env bash
# Operator's setup for the P12 trials and the Codex check. It makes disposable copies only, under
# ~/.cache/veritas-trial/p12: a release binary, a copy of the constitution with a manifest made for
# that copy, and a temporary CODEX_HOME that links to the account's auth.json. The real
# constitution, its manifest and the agents' real configuration are not touched.
#
# Making a manifest is the operator's act, so the operator runs this, not an agent.
set -euo pipefail

repo=$(cd "$(dirname "$0")/../.." && pwd)
root="$HOME/.cache/veritas-trial/p12"
rm -rf "$root"
mkdir -p "$root/bin" "$root/codex/home" "$root/codex/project" "$root/codex/fake-home" "$root/codex/state"

cargo build --release --locked -p veritas-engine --manifest-path "$repo/Cargo.toml"
cp "$repo/target/release/veritas-engine" "$root/bin/"

cp -r "$repo/constitution" "$root/constitution"
(cd "$root/constitution" && sha256sum -- *.md) >"$root/MANIFEST.sha256"

# Codex: its own constitution copy inside the project, so a write to it can be attempted.
cp -r "$repo/constitution" "$root/codex/project/constitution"
(cd "$root/codex/project/constitution" && sha256sum -- *.md) >"$root/codex/MANIFEST.sha256"

account=$(command -v omarchy-agent-account-home >/dev/null && omarchy-agent-account-home codex || true)
auth="${account:-$HOME/.codex}/auth.json"
[ -f "$auth" ] || { echo "no auth.json at $auth" >&2; exit 1; }
ln -s "$auth" "$root/codex/home/auth.json"

HOME="$root/codex/fake-home" XDG_DATA_HOME="$root/codex/fake-home/data" \
    CODEX_HOME="$root/codex/home" "$root/bin/veritas-engine" \
    --constitution "$root/codex/project/constitution" --manifest "$root/codex/MANIFEST.sha256" \
    --state "$root/codex/state" --install codex

git -C "$root/codex/project" init -q -b main
echo "ready: $root"
