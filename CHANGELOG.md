# Changelog

## Unreleased

### Added
- `veritas-learn` searches for candidate rules from labeled examples. The operator can
  export labeled decisions, inspect reports and generate a proposal for manual review.
  Agents can try a bounded, read-only search through `knowledge`.
- The Codex Stop hook uses MCP to ask a person about outstanding checks.
- The [local demo](scripts/demo.sh) explains three Git commands without running them.

### Changed
- The epistemic store now chains graph events and ledger steps together. **Back up the
  store before upgrading.** On first open the writer seals older records automatically.
  A truncated final line is discarded during recovery.
- Proof reports distinguish independent checks from negations confirmed against the
  engine's own model. The engine reads the working tree at most once per evidence check.

### Fixed
- A bare `cargo test` in a workspace member or a workspace with default members no
  longer counts as evidence of a whole-workspace run.
- The store can undo a partial append on Windows. Recovery also handles an incomplete
  UTF-8 character at the end of the file.
- The inference parser accepts the escapes emitted when displaying values.

## 0.1.5

**Versioning.** The pre-1.0 policy under 0.1.1 numbers this as a patch, including the changed
Codex hook behavior. The existing single-server `Setup::mcp_toml` API is retained.

### Fixed
- Codex rejected `PreToolUse`'s `permissionDecision: ask` and could proceed without an approval.
  Its installed hook now uses a separate MCP server to show a per-call approval form, blocks on
  refusal or hook failure, and rechecks the policy after approval. Claude Code keeps its existing
  hook format. Codex 0.175.0 was exercised with the app server and CLI; older versions are not
  verified. Hooks must be trusted in Codex and do not cover every tool path.
- Codex `apply_patch` paths, including move destinations, are checked against protected paths;
  custom `CODEX_HOME` hook configuration is guarded even when the harness strips that environment
  variable from MCP servers.
- Codex installation checks for conflicting MCP tables before changing hooks. It preserves the
  operator's configuration outside the managed block and refuses duplicate Veritas tables.

### Limits
- Codex 0.175.0 still omits command exit status from `PostToolUse`, so a successful test run cannot
  automatically establish `tests_passed`. The hook's MCP server uses the older MCP protocol that
  permits server-initiated elicitation; the normal server retains its existing protocol support.

## 0.1.4

**Versioning.** The pre-1.0 policy under 0.1.1 applies: a patch. By a SemVer reading the new
subcommands and flags under Added would be a minor.

### Added
- `run` hands the options of `ai-memory run` (`--new`, `--workstream`, `--fresh`, ...) on to it; a
  second session in a checkout whose workstream is taken needs `--new <name>`.
- `install` and `run` (and `--install`) copy the constitution to `~/.local/share/veritas-axiom/` and
  point the hooks and the MCP entry at the copy, after checking it against the operator's manifest
  twice; the copy it replaces is kept. With no flag or variable, `run` and `doctor` use the installed
  copy.
- Subcommands `run`, `install`, `uninstall` and `doctor`, in the shape of `ai-memory`. `run <claude|codex>`
  checks that the constitution loads, wires the agent (unless `--no-autowire`) and starts
  `ai-memory run` for it, or the agent itself. Paths come from a flag, then `VERITAS_CONSTITUTION` /
  `VERITAS_MANIFEST`, then `~/.config/veritas` and the nearest `constitution/`. The flag form is
  unchanged, so installed hooks keep working.
- `--install <claude-code|codex>` and `--uninstall <claude-code|codex>`: write the hooks, and for Codex
  the MCP entry, into the agent's own files (`$CODEX_HOME` honored). The Codex `config.toml` is never
  parsed; a marked block is inserted, replaced or removed and the rest returns byte for byte.
  `--uninstall` works when the constitution does not load.

### Fixed
- On Codex the MCP server could not be tied to the hooks' session: it gets no environment variable
  for it. It now reads the id Codex writes in every `tools/call`
  (`_meta["x-codex-turn-metadata"].session_id`, measured on 0.175.0), so `decide` and `knowledge observe`
  share the hooks' evidence there. The environment's id wins when there is one, only a plain id is
  taken, and a server keeps the first id it is told: a call naming another session reads nothing
  (`evidence_context.session_conflict`).
- `--apply` copied the file to `<file>.bak` on every run, so a second run replaced the operator's
  original with the already-merged file. A file is now written only when it changes, after a
  `<file>.bak-<unix time>` backup that is owner-only and never overwrites an earlier one; the write is
  atomic, keeps the file's mode and follows a symbolic link.

## 0.1.3

**Versioning.** The pre-1.0 policy under 0.1.1 applies: a patch. By a SemVer reading the hook change
under Changed behavior would be a minor.

### Changed behavior
- The hook records a test run as evidence only when the harness's response is an object with no sign
  of failure (`interrupted`, `is_error`, a non-zero `exit_code` or `exitCode`, an `error`). A response
  that is not an object states no status and is not evidence. Found by running Codex 0.175.0, which
  sends the output as text and delivers a command that exited 1 as an ordinary `PostToolUse`: a failing
  `npm test` was recorded as `tests_passed`. On Codex the agent now stays owed `tests_passed` until a
  person provides it. Claude Code is unchanged. See `docs/maturity/codex-check.md`.

### Fixed
- The options oracle (`sort`, `uniq`, `sed`, `rg`, `sqlite3` against the real programs) compared only
  file names, so a command that rewrote an existing file left no trace for it; it compares bytes now
  (`sed -i`, which the hook asks about as `edit_source`, is the exception).
- Tests that need an external program passed without checking anything when it was missing. With
  `VERITAS_REQUIRE_TOOLS` set they fail, and otherwise print `SKIPPED`. Linux CI installs `ripgrep` and
  `sqlite3` and sets it. `tests/jail.rs` and the sandboxed capability tests still skip silently.

### Added
- `docs/security-boundaries.md` (61 boundaries, none yet STRONG), `docs/maturity/codex-check.md` and
  `docs/maturity/reconciliation-audit.md` (first pass, incomplete).
- `AGENTS.md` asks for the boundary inventory to change with the code that enforces a boundary.

### Documentation corrected
- `README.md` (nine crates, not eight; not "early design"), `SECURITY.md` (releases exist),
  `docs/design/architecture.md` (no Codex installer), `docs/design/closed-matrix.md` (the branch is
  gone), `docs/design/shared-evidence.md` (Codex measured).

## 0.1.2

**Versioning.** The pre-1.0 policy under 0.1.1 applies: this is numbered as a patch. By a SemVer
reading it would be a minor (many additions) and the join memory cap under Fixed is stricter behavior.

### Added

- `scripts/jail.sh`: runs an agent in ai-jail with `constitution/` and the manifest's directory
  read-only, and `*.pem` and `.env*` masked. A second layer under the hook, not part of what
  decides. A committed `.ai-jail` cannot do this: ai-jail imports it into the user's config, deletes
  it and drops read-only maps. See `docs/design/ai-jail.md`; `crates/veritas-engine/tests/jail.rs`.
- `--scan`, `--inspect <program>` and `--capabilities`: discover the programs on the `PATH` and what
  they say about themselves. A program is run, for its `--help`, only in a bubblewrap sandbox with no
  network, no home directory and limits on time and output, and not at all where there is none; the
  registry is information and grants nothing. See `docs/design/capability-discovery.md`.
- The hook's question about a command the lists do not cover now says what is known about the
  program: its profile (structured and checked, never the program's own sentences), a note that the
  profile is of another file, or that there is none. It changes no decision.
- `--promotions`: the command shapes the hook was asked about at least three times, as candidates for
  the operator to add to `COMMANDS.md`. Only the shape is counted (program, a profiled subcommand,
  flag names): arguments and values are never stored. Nothing is added to the constitution.
- `--explain <command line>`: why a command would be passed, asked about or denied (classes, the
  rule's outcome for each, checks owed, what is known about its programs). Runs nothing, records
  nothing, and gives the hook's own answer from the same code path.
- `--refresh`: read again, in the sandbox, the profiles whose program changed. It never profiles a
  program that has none, keeps the old profile when a new one cannot be had, and reads at most 25 a
  run.
- Program profiles as epistemic entities: `prof:<program>:<digest>` evidence (what the file printed,
  observed by the server, `verified`) and a `cap:<program>` claim (it does what its help says, never
  above `supported`). Both go stale when the file changes. Recorded by `--inspect` and `--refresh`
  with `--epistemic`, or by the `profiles` operation of the `knowledge` tool when a server holds the
  ledger; an agent cannot declare those names.
- A record of decisions (`decisions.jsonl` in the state directory): every hook decision and every
  `decide`, as the shape of the command, the action classes, the outcome of each and the checks
  owed. Arguments, values, paths, request text, the working directory and the session id are never
  kept. It is read by nobody that decides. See `docs/design/observatory.md`.
- `--observatory [--port <n>]`: a read-only local page over the ledger, the record of decisions, the
  program profiles and the promotion candidates. Loopback only, a random token in the address,
  `Host`/`Origin`/`Sec-Fetch-Site` checks, `GET` only, no inline script, bounded connections and
  lists. It reads the ledger without its lock and changes nothing. Adds `getrandom` as a direct
  dependency (already in the lockfile).
- Decisions record the ledger entities they consulted (`consulted`: `obs:` evidence the hooks saw,
  `cap:`/`prof:` profiles of the programs asked about), and the Observatory links each decision to
  the entities that still exist and lists, on an entity, the decisions that consulted it.
- The hook asks before a write to what decides whether it runs: the settings files that name hooks
  (`.claude/settings*.json`, `.codex/hooks.json`) in any project and the user's, the ai-memory hook
  scripts, the installed engine, and the manifest's directory (class `modify_guard`, unknown to the
  constitution, so a person decides). Found by testing the hooks next to ai-memory's, where they
  could be rewritten without a question. See `docs/maturity/ai-memory-compatibility.md`.

- `knowledge` operations by intent: `assert`, `support`, `challenge` and `explain`. They are built on
  the existing operations and keep every guard of them; each answers with the result, why, the
  evidence used, what was affected, what it does not establish, what is owed and what to do next.
  `assert` states only claims and hypotheses; `support` checks all the evidence before it records
  anything; an agent still never reaches `verified`.
- `knowledge state` returns `evidence_links`: each evidence cited toward support, its origin and
  whether the server checked it or only the agent declared it.
- `decide` takes an optional `question`; research counts only for the question it was recorded for.
- `veritas-engine` is now the one MCP server: it also serves `constitution_get` and, with
  `--library <dir> [--author <name>]`, `library_query`, `skill_get` and `library_write` (the library
  tools answer "start the server with --library" without it). `veritas-knowledge` still works alone.
  The committed `.mcp.json` registers only `veritas-engine`. `--print-config` includes `--library`.
- `veritas-engine --print-config` prints the Claude Code hooks (`settings.json`) and the MCP entry
  (`.mcp.json`) for a constitution that loads; `--apply <settings.json>` merges the four hooks into
  that file, keeping other tools' hooks and settings, replacing only its own earlier entries, and
  leaving the previous file as `<file>.bak`.
- `sqlite3` is read-only for the hook when it opens with `-readonly` and runs one `SELECT` of listed
  words and functions or a schema dot-command (`.tables`, `.schema`, ...). `writefile()`,
  `.shell`, `.output`, `ATTACH`, `PRAGMA` and a second statement still ask. Checked against the real
  `sqlite3` (an accepted line leaves no file) and by a seeded-defect run that allows `writefile`.
- `eval/classifier-examples.jsonl`: 60 labeled requests for `--eval`. The keyword classifier does
  not pass it (see `docs/design/evaluation.md`).

### Changed
- Hook, Windows: a Git Bash (`/c/Users/x`) or Cygwin (`/cygdrive/c/x`) path is read as the drive
  path it names before it is compared with the constitution and manifest. Unit-tested for the
  translation; not run on Windows.

### Fixed

- Observatory: a request head over the limit got its 431 status but could lose the body on macOS,
  because the socket was closed with unread request bytes and the reset discarded the reply. A reply
  is now followed by a bounded drain (1 s, 1 MiB) before the connection closes.
- A calculation supports only the claim that states what it computed (`calc("function", "args",
  "result")`), and an observation only the claim `observed("check")`; neither can support a claim
  about something else.
- A justification can no longer pass as the engine's by naming its rule: the origin is a field the
  server sets. A cited evidence must be declared, an axiom an agent declared is not a premise, and an
  agent's conflict no longer contradicts what the server computed or observed. Stores written before
  this need `derive` run again. See `docs/maturity/semantic-audit.md`.
- Hook: a write reached through `cd dir && ...` (a relative path under the new directory), a
  `$VAR`/`$PWD`/`~` path, or a write after a `cd` the hook cannot resolve (`cd`, `cd -`, `cd $X`)
  was not compared with the protected constitution and manifest paths. Each is now read under the
  starting directory and the one `cd` led to, and an expanded write target asks.
- `veritas-infer`: the step budget did not bound memory. A three-way join over 100 facts per
  predicate held 1.19 GB at the default budget before stopping (2.3 s); a join now also stops with
  `BudgetExceeded` past `max_steps / 8` partial bindings (at least 1 024): 162 MB and 0.25 s in the
  same case. A join with a wide intermediate result that fit the step budget but not this cap now
  fails; raise `max_steps`.

## 0.1.1

**Versioning policy.** Before 1.0 this project numbers every release as a patch, including
backward-compatible additions and changes to default behavior; the entries below say which is which.
By a SemVer reading, the "Changed behavior" section would be a minor or major bump. The owner chose 0.1.1.

**Tags.** The repository inherited tags `v0.1.1` to `v0.1.3` from ai-memory (upstream). They were
removed locally (none existed on the remote) so that `v0.1.1` names this release. To restore them:
`git tag v0.1.1 beba8a6e3f81058deedd4f48320a9755c0263b12`, `git tag v0.1.2
aa611a84096b84131dc9d62f5d5726cb8d612b1c`, `git tag v0.1.3 28e1a3af17b366abc5ca9898ae5cdc7c76498a55`
(annotated tag objects; commits `2226e5427`, `d6ab03c86`, `97dbd0162`).

### Changed behavior
- Evidence state is persistent by default (`$XDG_STATE_HOME/veritas`, `~/.local/state/veritas`,
  `%LOCALAPPDATA%\veritas`); `--no-state` opts out. Passing both `--state` and `--no-state` is an error.
- Planning `implement_feature` (aliases `new_feature`, `build_feature`, `add_feature`) is
  `blocked_pending` until research is recorded (`constitution/RESEARCH.md`); `edit_source` is unaffected.
- The hook checks each Bash command under two readings of backslashes (POSIX and literal) and unions
  the actions, so Windows-style paths cannot hide a protected path.
- `uniq` is accepted by the allowlist only with its operand last.
- `decide` over MCP and the hook read the same evidence, scoped by session, directory, git work tree,
  constitution version and tree fingerprint; evidence recorded with a tree hash is set aside when the
  current tree cannot be hashed.

### Added
- Evidence store: per-session lock, one write per record, compaction (never silent loss; reported as
  `evidence_context.compacted`), pruning of sessions older than 30 days.
- `knowledge`: `observe` (hook-observed test runs become `observed` evidence), `calculate` (a
  `veritas-calc` result reproduced by the server becomes `computed` evidence), `derive` with an
  independent proof check; agents cannot declare `obs:` or `calc:` entities.
- Compositional skill routing: `route` returns a `plan` (ordered skills with reasons, prerequisites,
  conflicts, size budget, real `SKILL.md` content and hash) from a library given with `--skills`.
  Rules live in `constitution/SKILL_COMPOSITION.md`; the skill names there are placeholders until
  aligned with the real skill library.
- Research gate: `research_recorded`, satisfied by at least two supported, current, unrefuted `src:`
  sources with no open conflict (the server checks the shape of the record, not the truth of a source).
- `veritas-calc`: `rational.*`, `time.rescale`, `int.*` (checked, wrapping, `mod`, `pow_mod`, alignment),
  rounding modes `floor` and `ceil`. Still pure.
- `.gitattributes` (LF for rules and sources), tests and fuzz seeds for all of the above,
  `docs/design/evaluation.md`.

### Fixed
- Windows: verbatim and 8.3 path spellings, CRLF checkouts, `LockFileEx` needing a write handle.
- A subdirectory working directory produced an empty tree fingerprint.
- A justification written by an agent could make an unsupported claim a premise of `derive`.
- Fuzz: the `hook_command` target failed LeakSanitizer on its own intentional leaks.

### Verified
Linux, macOS and Windows CI (fmt, clippy `-D warnings`, tests), `cargo-deny`, gitleaks (5,626
commits) and eight fuzz targets (45 s each in CI; 803,281 local `calc_call` executions).

### Not done / limits
- No comparison of model configurations has been run (see `docs/design/evaluation.md`); the real
  sessions so far are n = 5 per cell on one small model.
- The research gate cannot read sources; it binds agents that plan through `decide`.
- The skill library's real names are not yet aligned with `SKILL_COMPOSITION.md`.
- Environment (toolchain, variables) is not part of the tree fingerprint.
- `derive` does not report a partial failure across several store changes.
