# Changelog

## Unreleased

### Fixed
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
