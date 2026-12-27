# Operator guide

[Quick start](../README.md#try-it) · [Client coverage](maturity/enforcement-coverage.md) · [Security policy](../SECURITY.md)

## Install from source

From the checkout root, with Rust 1.95 and a native C toolchain, build the CLI and put it
on your Cargo bin path. The demo uses a separate debug build under `target/debug`.

```bash
cargo install --locked --path crates/veritas-engine
command -v veritas-engine
```

If the second command prints nothing, add Cargo's bin directory (usually `$HOME/.cargo/bin`)
to your shell's `PATH`. For the standalone library server, use
`cargo install --locked --path crates/veritas-knowledge`.

## Prepare the rules

Review the [reference constitution](../constitution/) before trusting it. Keep the manifest
outside the repository in a directory the agent cannot write. A path under your home directory
by itself provides no isolation from an agent running as your user. See the
[ai-jail setup](design/ai-jail.md) for one way to restrict writes.

For a first setup on Linux or macOS, run this in Bash from the checkout root. The subshell
refuses to overwrite an existing manifest. Use a new filename when reviewing a policy update.

```bash
export VERITAS_CONSTITUTION="$PWD/constitution"
export VERITAS_MANIFEST="$HOME/.config/veritas/MANIFEST.sha256"
(
  set -euC
  mkdir -p "$(dirname "$VERITAS_MANIFEST")"
  cd "$VERITAS_CONSTITUTION"
  if command -v sha256sum >/dev/null; then
    sha256sum *.md
  else
    shasum -a 256 *.md
  fi > "$VERITAS_MANIFEST"
)
```

The flag interface needs both paths explicitly, even with the two variables exported.
Check the manifest and decision tables before changing your client configuration.

```bash
veritas-engine --constitution "$VERITAS_CONSTITUTION" --manifest "$VERITAS_MANIFEST" --check
veritas-engine --constitution "$VERITAS_CONSTITUTION" --manifest "$VERITAS_MANIFEST" --explain 'git push'
```

A mismatch stops startup. Inspect the differences before approving a new manifest.
For the reference rules the check prints `ok: 40 cells checked, no violations`.
The count can change when the operator adds rules.

## Choose an integration

For MCP alone, register the first command below with your client and supply absolute paths.
Use the second command if you only want the constitution and library tools. In the examples
below, angle brackets mark values to replace and `...` stands for the constitution and
manifest flags.

```text
veritas-engine    --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]
veritas-knowledge --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]
```

`veritas-engine` serves `decide`, `route`, `infer`, `infer_explain`, `calc`, `knowledge` and
`constitution_get`. With `--library` it also serves `library_query`, `skill_get` and `library_write`.

The repository's [Claude Code MCP entry](../.mcp.json) uses `./target/debug/veritas-engine`
and the two exported paths. Build that binary with `cargo build --locked -p veritas-engine`.
It defaults to the [example library](../library/entries/).

## Connecting to Claude Code and Codex

Preview the Claude Code hooks and MCP entry without writing client settings.

```bash
veritas-engine --constitution "$VERITAS_CONSTITUTION" --manifest "$VERITAS_MANIFEST" --print-config
```

Choose one client. Installation changes your user settings across projects. For Codex,
review the hooks in `/hooks` before relying on them.

| Client | Install | Check settings | Remove |
| --- | --- | --- | --- |
| Claude Code | `veritas-engine install claude` | `veritas-engine doctor claude` | `veritas-engine uninstall claude` |
| Codex | `veritas-engine install codex` | `veritas-engine doctor codex` | `veritas-engine uninstall codex` |

To target a specific Claude settings file or supply explicit paths, use the flag form.

```text
veritas-engine --constitution <dir> --manifest <file> --apply .claude/settings.local.json
veritas-engine --constitution <dir> --manifest <file> --install claude-code   # or: codex
veritas-engine --uninstall claude-code                                        # or: codex
```

The subcommands resolve paths from flags, then `VERITAS_CONSTITUTION` and
`VERITAS_MANIFEST`. Defaults include `~/.config/veritas/MANIFEST.sha256` and the nearest
`constitution/` above the current directory.

```text
veritas-engine run [--yolo] [--no-autowire] [--no-ai-memory] <claude|codex> [-- <native args>]
```

`install` (and `--install`) also copy the constitution to `~/.local/share/veritas-axiom/constitution`
(`$XDG_DATA_HOME` honored) and point the hooks and the MCP entry at that copy, so they do not depend on
a checkout. The tree is copied only if it already matches your manifest, the copy is checked against
the manifest again before it replaces the previous one, and the previous copy is kept beside it as
`constitution.previous-<time>`. The same tree again changes nothing, and links in the tree are refused.
The manifest is not copied: it stays where you keep it. After that, `run` and `doctor` use the installed
copy from any directory (a flag or variable still wins); to publish a new constitution, change the
manifest, then run `install` again from the checkout. `uninstall` leaves the copy in place.

`run` first checks that the constitution loads (it starts nothing otherwise), then installs what is
missing, copy included, in the agent's files (`--no-autowire` skips that), then starts `ai-memory run [--yolo] <agent>`
with `VERITAS_CONSTITUTION` and `VERITAS_MANIFEST` set (`--no-ai-memory`, or no `ai-memory` on `PATH`,
starts the agent itself and maps `--yolo` to its own flag). Arguments after `--` reach the agent
unchanged. `ai-memory run`'s own options (`--new <name>`, `--workstream <name>`, `--fresh`, `--workspace`, `--project`, `--data-dir`, `--config`, `--executable`) are accepted before the agent and handed to it in order; `ai-memory` allows one launcher per workstream, so a second session in the same checkout needs `--new <name>`. A path given by flag or variable that does not exist is an error, never replaced by a
default, and a manifest inside the constitution tree is refused. Installed globally, the hooks apply to
every project the agent opens, not only this one.

`--apply` merges the four hooks into the named settings file, leaves other hooks (ai-memory's, for
example) and settings as they are, and replaces only its own earlier entries. `--install <agent>` does
the same in the agent's own files, found for you: Claude Code's `~/.claude/settings.json`, and for Codex
`$CODEX_HOME/hooks.json` (`~/.codex` when unset) plus a marked block in its `config.toml` that registers
the normal MCP server and a separate `veritas-hook` server. Codex hooks must be reviewed and trusted
in its `/hooks` interface after installation or changes; `doctor` checks the files, not hook trust.
The `config.toml` is never parsed: everything outside the block comes back byte for byte, and a
hand-written `[mcp_servers.veritas-engine]` or `[mcp_servers.veritas-hook]` table is refused.
`--uninstall <agent>` removes exactly those entries and needs neither the constitution nor the manifest
to load.

A file is written only when its content changes, atomically, keeping its mode (a symbolic link is
followed), after copying the old one to `<file>.bak-<unix time>` (owner-only; no run overwrites an
earlier backup). Running the same install again writes nothing. The constitution must load before
anything is installed. Use `.claude/settings.local.json` in one project to try it before applying it to
every project. For Claude Code the MCP entry is printed, not written.

The Codex pre-tool hook uses a synchronous MCP form to request approval for the pending call. It
rechecks policy after approval and blocks on refusal, unavailable approval or hook failure. This was
exercised on Codex 0.175.0. Other versions need separate verification of `onFailure: block`.
The tested client skipped hooks on some execution paths and omitted exit status from the
post-tool hook. Successful test runs therefore could not automatically satisfy `tests_passed`.
See [the Codex check](maturity/codex-check.md).

## Hooks for Claude Code

Use the generated configuration above for installation. This abbreviated example shows how
the four events fit together. The hooks run when Claude Code dispatches the event, even if
the agent never calls an MCP tool.

```json
{
  "hooks": {
    "PreToolUse":       [{"hooks": [{"type": "command", "command": "veritas-engine --constitution /path/constitution --manifest ~/.config/veritas/MANIFEST.sha256 --hook pre-tool-use --state ~/.local/state/veritas"}]}],
    "PostToolUse":      [{"hooks": [{"type": "command", "command": "veritas-engine ... --hook post-tool-use --state ~/.local/state/veritas"}]}],
    "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "veritas-engine ... --hook user-prompt-submit"}]}],
    "Stop":             [{"hooks": [{"type": "command", "command": "veritas-engine ... --hook stop --state ~/.local/state/veritas"}]}]
  }
}
```

- `pre-tool-use` puts each Bash command (split at `;`, `&&`, `||`, `|`, newlines, quote-aware) and
  each tool call into action classes using the lists in `constitution/COMMANDS.md`, asks the same
  `decide` with the evidence the hook itself watched in this session, and answers
  `permissionDecision: "ask"` with the reason for every outcome but `allow` and `allow_with_checks`
  (`ask_human`, `ask_owner`, and `blocked_pending` when a check owed *before* the call, such as the
  tests before a `git push`, has not been seen), or `"deny"` for an action the constitution makes
  absolute (changing itself). It never approves anything, and an outcome it does not know asks.
  **Anything not in the lists asks**, as does
  a command it cannot parse (`$(...)`, backticks, here-documents, subshells), a payload it cannot
  read and a constitution that does not load (the hook exits 0 with a question: exit 1 would let
  the call through).
- `post-tool-use` records, per session, which action classes happened and which evidence the hook
  observed itself: a plain successful `cargo test` (not `--no-run`, not piped or chained). An edit
  clears it. Claude Code does not report the exit code in the Bash response, and `PostToolUse`
  only fires on success, so success is what is observed.
- `user-prompt-submit` adds the keyword routing of the prompt to the context.
- A message says what the call would do, what is missing and what to do next. The outcome and the rule
  names are at the end, in brackets.
- Install the hooks in one place only. If a project repeats them, every message and every recorded
  decision is doubled; `veritas-engine doctor claude`, run in the project, says so.
- `stop` sends the agent back once if the constitution still owes a check the hook can observe.

Hooks and server share what the hooks observed through one state directory. Without `--state` both
use the per-user default (`$XDG_STATE_HOME/veritas`, else `~/.local/state/veritas`; on Windows
`%LOCALAPPDATA%\veritas`), so the standard setup needs no flag; `--no-state` turns sharing off. Pass
the same `--state` to both to put it elsewhere. Start the server in the project directory (Claude
Code gives a stdio server `CLAUDE_CODE_SESSION_ID`):

```json
{"mcpServers": {"veritas-engine": {"command": "veritas-engine", "args": ["--constitution",
  "/path/constitution", "--manifest", "/home/you/.config/veritas/MANIFEST.sha256", "--state",
  "/home/you/.local/state/veritas", "--epistemic", "/home/you/.local/state/veritas/epistemic"]}}}
```

Evidence is shared per session and directory. Only whole-suite runs count. In a Cargo
workspace run `cargo test --workspace` as a standalone command. Check `evidence_context`
in the `decide` response to see what counted and whether the engine compared the working
tree. Outside Git or above 20,000 files or 256 MiB, the engine may lack a fingerprint
and cannot detect external edits. See [Shared evidence](design/shared-evidence.md).

Evidence has an origin. `decide` takes the agent's `has_evidence` claims, but a check such as
`tests_passed` is satisfied only by what the hook watched, and `business_day` only by the `calc`
function bound to it; `constitution/VERIFICATION.md` lists which origin each check accepts.

`knowledge` (with `--epistemic <dir>` to keep it between runs) holds the epistemic state of claims,
evidence and conclusions: what each is, what it rests on, what a change would invalidate, what is
owed. What an agent says there is recorded as its own word and can never make something
`verified`.

The operator reaches the trusted origins with `veritas-engine ... --epistemic <dir> --attest <
request.json` (stop the server first; the store is locked while one runs). A `human` origin has to
name who answers for it. An agent cannot do this over MCP.

`--check` validates the closed matrices in [MATRIX.md](../constitution/MATRIX.md) and
enumerates every action with every subset of the evidence it owes.

Limits: paths inside a shell command are compared as written (after following a plain `cd dir`; a
write to a `~`, `$VAR` path, or after a `cd` the hook cannot resolve, asks). On Windows a Git Bash
(`/c/Users/...`) or Cygwin path is translated to the drive path before the comparison; that
translation is unit-tested but has not been run on a Windows machine. The lists are a starting point and do not make a shell safe (an allowed program can run
anything: a build script, a test). The state directory should sit outside the project.

## Classifier examples

`veritas-engine ... --eval examples.jsonl` measures the keyword classifier against requests you
labeled yourself: one JSON object per line with `text`, `skill` (`"none"` for no skill) and
`risk` (`low`, `medium`, `high`, `critical`). Keep that file outside the repository. It passes
with at least 50 examples, 85% skill accuracy, 95% risk accuracy and at most 2% of examples with a
risk lower than the label; below that, evaluate a model backend. `none` is reserved for "no skill"
and cannot name a skill. Keyword rules are facts in the constitution, for example
`keyword("drop table", risk, critical).` and `keyword(refactor, skill, refactoring).`

## Library

With `--library <dir>` the knowledge server also serves `library_query`, `skill_get` and
`library_write`. Approved entries live in `<dir>/entries/<name>.md` (markdown with a `title` and a
`kind` of `skill` or `note` in the frontmatter). An agent's `library_write` only creates
`<dir>/pending/<name>.md`, which is invisible to the other tools: you review it and move it into
`entries/` yourself, and it is searchable on the next call. The agent's `declared_by` label is never
verified, and `--author` (default `agent`) is stamped by the server.

## Activity log (main only)

Off until you provide the directory. The servers run as you, never create it and never need root:

```bash
sudo install -d -m 0750 -o "$USER" -g "$USER" /var/log/VeritasAxiom
```

It is then used by default; `--log <dir>` names another (on macOS and Windows there is no default) and
`--no-log` turns it off. Do not make it writable by others: the engine refuses such a directory, and
a link. Files are created readable by you only, rotated at 1 MiB with three kept, so no logrotate rule
is needed; delete the directory to stop. Logging failures are said once on stderr and change no answer.

What it holds, and the Observatory's timeline over it, are in
[`docs/design/observatory.md`](design/observatory.md). `veritas-engine ... --interventions` prints how
often a person was stopped and what for, from the record of decisions.

## Learned rules (main only)

`veritas-learn` looks for rules that explain examples. It evaluates every candidate with
`veritas-infer` (evaluation) and chooses clauses by sequential covering, with bounded recursion
(search); the same inputs give the same report. Nothing it finds is in force:

```text
veritas-engine ... --learn dataset.json --bias bias.json   # writes <state>/learned/<id>.json
veritas-engine ... --promote-learned <id>                  # writes <state>/proposals/<id>.md and .patch
veritas-engine ... --evaluate-learned <id> --on other.json # measures a stored report on another dataset; writes nothing
```

A report's id is the SHA-256 of its text, and the Observatory lists reports read-only. A proposal
is a `veritas` block and a patch you may apply yourself, then regenerate the manifest; the engine
applies nothing and does not touch `constitution/`. Agents have a read-only `learn` operation on
the `knowledge` tool with inline examples and a fixed budget; it stores nothing. Design and limits:
[`docs/design/learn.md`](design/learn.md); boundaries LR-1 to LR-7 in
[`docs/security-boundaries.md`](security-boundaries.md). `--list-decisions` and `--export-dataset <labels.json>` turn decisions you labeled into a dataset
(closed vocabularies only, no recorded text). `--learned export-reviewed`, `replay` and `follow-up` link decisions to what the hook saw after
them, turn your reviews into datasets and try a rule on reviewed cases before you adopt it (see
"Operational feedback" in `docs/design/learn.md`). Not built yet: exporting from the ledger, and any
measurement of whether learned rules generalize on real projects.
