#!/usr/bin/env bash
# Run a command (default: bash) inside ai-jail with the constitution mounted read-only.
# A `.ai-jail` file in the repository cannot do this: ai-jail imports it into the user's own
# config, deletes it, and keeps only deny/mask rules. Mounts come from trusted command-line flags.
# See docs/design/ai-jail.md.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
# The held-out evaluation labels are hidden from the agent: a classifier tuned by someone who has
# read them reports a number that means nothing (docs/design/corpus.md).
args=(--no-save-config --map constitution --mask '*.pem' --mask '.env' --mask '.env.*' --mask 'eval/corpus/heldout')
# The operator's manifest lives outside the tree. The engine and the hook read it, so it is
# mounted read-only (denying it would make the engine refuse to start inside the jail).
manifest_dir="${VERITAS_MANIFEST:+$(dirname "$VERITAS_MANIFEST")}"
manifest_dir="${manifest_dir:-$HOME/.config/veritas}"
[ -e "$manifest_dir" ] && args+=(--map "$manifest_dir")
exec ai-jail "${args[@]}" "$@"
