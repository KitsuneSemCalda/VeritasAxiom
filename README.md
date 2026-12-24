# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early, before 1.0 (latest release 0.1.5). Ten crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing),
`veritas-constitution` (manifest-verified loader) `veritas-knowledge` (stdio MCP server: constitution and library), `veritas-library` (searchable knowledge entries with quarantined agent writes), `veritas-infer` (Datalog engine with per-task facts and proof graphs) `veritas-proof` (independent proof checker) `veritas-calc` (exact decimals, money, dates, rationals and timebases, fixed-width integers), `veritas-classify` (keyword skill and risk
routing), `veritas-learn` (offline search for Datalog rules from labeled examples, no IO; its output is only ever a candidate) and `veritas-engine` (stdio MCP server: `decide`, inference, `route`, `calc` and `knowledge`, plus the operator's CLI modes).

```bash
veritas-knowledge --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]
veritas-engine    --constitution <dir> --manifest <file> [--library <dir> [--author <name>]] [--eval <examples.jsonl>]
```

`veritas-engine` is the one server to register: `decide`, `route`, `infer`, `infer_explain`,
`calc`, `knowledge`, plus `constitution_get` and, with `--library`, `library_query`, `skill_get`
and `library_write`. `veritas-knowledge` is the same constitution and library tools alone.

The manifest (`sha256sum` format) must live where the agent cannot write it. The committed
`.mcp.json` registers `veritas-engine` for Claude Code and reads the two paths from `VERITAS_CONSTITUTION`
and `VERITAS_MANIFEST` (build first with `cargo build -p veritas-engine`). See [`docs/design/architecture.md`](docs/design/architecture.md).

## Learned rules (candidates only)

`veritas-learn` looks for rules that explain examples. It evaluates every candidate with
`veritas-infer` (evaluation) and chooses clauses by sequential covering, with bounded recursion
(search); the same inputs give the same report. Nothing it finds is in force:

```bash
veritas-engine ... --learn dataset.json --bias bias.json   # writes <state>/learned/<id>.json
veritas-engine ... --promote-learned <id>                  # writes <state>/proposals/<id>.md and .patch
```

A report's id is the SHA-256 of its text, and the Observatory lists reports read-only. A proposal
is a `veritas` block and a patch you may apply yourself, then regenerate the manifest; the engine
applies nothing and does not touch `constitution/`. Agents have a read-only `learn` operation on
the `knowledge` tool with inline examples and a fixed budget; it stores nothing. Design and limits:
[`docs/design/learn.md`](docs/design/learn.md); boundaries LR-1 to LR-6 in
[`docs/security-boundaries.md`](docs/security-boundaries.md). `--list-decisions` and `--export-dataset <labels.json>` turn decisions you labeled into a dataset
(closed vocabularies only, no recorded text). Not built yet: exporting from the ledger, linking a
decision to its observed outcome, and any measurement of whether learned rules generalize on real
projects.

## Reference constitution

[`constitution/`](constitution/) is the versioned reference: principles, an action-to-risk table with
what each outcome requires, keyword routing in Portuguese and English, and the checks owed before a
task counts as done. Its version is its git history. The server refuses any tree that does not match
a manifest the operator keeps **outside** the repository, so generate it yourself, and again after
every change you approve:

```bash
mkdir -p ~/.config/veritas
(cd constitution && sha256sum *.md > ~/.config/veritas/MANIFEST.sha256)
export VERITAS_CONSTITUTION="$PWD/constitution" VERITAS_MANIFEST="$HOME/.config/veritas/MANIFEST.sha256"
```

An agent supplies facts about its task (`planned_action`, `has_evidence`) per call; no such claim can
turn a critical or owner-only action into a go.

Portions are derived from [ai-memory](https://github.com/akitaonrails/ai-memory) (MIT); see `NOTICE`.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Connecting to Claude Code and Codex

With the manifest in place (see above), the binary prints or installs its own configuration:

```bash
veritas-engine --constitution <dir> --manifest <file> --print-config          # hooks + .mcp.json entry
veritas-engine --constitution <dir> --manifest <file> --apply ~/.claude/settings.json
veritas-engine --constitution <dir> --manifest <file> --install claude-code   # or: codex
veritas-engine --uninstall claude-code                                        # or: codex
```

The same, in the shape of `ai-memory`, with the paths found for you (a flag, else
`VERITAS_CONSTITUTION` / `VERITAS_MANIFEST`, else `~/.config/veritas/MANIFEST.sha256` and the nearest
`constitution/` above the current directory):

```bash
veritas-engine run [--yolo] [--no-autowire] [--no-ai-memory] <claude|codex> [-- <native args>]
veritas-engine install <claude|codex>      # the same as --install
veritas-engine uninstall <claude|codex>
veritas-engine doctor [<claude|codex>]     # what is wired; exit 1 when something is missing or stale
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
exercised on Codex 0.175.0; older versions are not verified and must not be relied on to enforce
`onFailure: block`. A hook is a guardrail, not a sandbox: Codex does not invoke tool hooks for every
execution path. Codex still does not provide an exit status to the post-tool hook, so successful test
runs do not automatically satisfy `tests_passed`. See [the Codex check](docs/maturity/codex-check.md).

## Hooks for Claude Code

`veritas-engine --hook <event>` turns the same rules into Claude Code hooks, which (unlike MCP
tools) run whether or not the agent chooses to call them. Install them yourself, in your own
settings; this repository does not touch your `.claude/`:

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

The evidence is shared per session and directory, only counts a whole-suite run on the same
working tree (edits made outside the hooks invalidate it), and `decide` says in
`evidence_context` what it found, what it set aside and why. See
`docs/design/shared-evidence.md`.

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

`veritas-engine --check` loads the constitution, validates the closed matrices it declares in
`constitution/MATRIX.md` (finite domains, a total order of outcomes, no conflicting or missing
rows) and enumerates every action with every subset of the evidence it owes. Run it before
regenerating the manifest.

Limits: paths inside a shell command are compared as written (after following a plain `cd dir`; a
write to a `~`, `$VAR` path, or after a `cd` the hook cannot resolve, asks). On Windows a Git Bash
(`/c/Users/...`) or Cygwin path is translated to the drive path before the comparison; that
translation is unit-tested but has not been run on a Windows machine. The lists are a starting point and do not make a shell safe (an allowed program can run
anything: a build script, a test). The state directory should sit outside the project.

## Classifier examples

`veritas-engine --eval examples.jsonl` measures the keyword classifier against requests you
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
