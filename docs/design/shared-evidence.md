# Shared evidence context

Mission: End-to-End Epistemic Integration, increments 1 to 3 (reproduce, share, validate and
invalidate). Branch `feat/shared-evidence`, from `main` (`dev` is an ancestor of `main`, the old
ai-memory fork, so it was not used as a base).

## The failure, reproduced

The hook watches a `cargo test` succeed and appends a record to the session's file under
`--state`. `decide` over MCP built its `observed` facts from an empty list, so a push stayed
`blocked_pending` for an agent that had done what was asked. Round four of the pilot (`mcp` and
`hooks` conditions: 0/5 on `push_ok`) was this, and the unit test that pins it is
`a_test_run_the_hook_saw_satisfies_the_precondition_for_decide_over_mcp`. With the server reading
nothing it fails on its last block; six tests of `tests/shared_evidence.rs` fail that way.

## Mechanism

No new service, no new store: the hook's per-session JSONL file under `--state` is the shared
state. The MCP server started with the same `--state` reads it for the session it belongs to.

What identifies "the same context", and where each part comes from:

| Part | Hook | MCP server | Trusted because |
|---|---|---|---|
| session | `session_id` in the event payload | `CLAUDE_CODE_SESSION_ID` in the server's own environment; failing that, the `session_id` in `_meta["x-codex-turn-metadata"]` of a `tools/call` (Codex) | the harness sets each; a tool argument is never read |
| directory | `cwd` in the payload | the server's working directory | same |
| constitution version | the loaded constitution's hash | the same | computed, not supplied |
| working tree | `git ls-files` + a content hash, at the time of the run | the same, now | computed from the files |
| time | the record's `at` | now | local clock |

Claude Code puts `CLAUDE_CODE_SESSION_ID` in the environment of stdio MCP servers (documented in
its environment-variable reference; reported to differ from the hooks' id after `--resume` on
versions before 2.1.163, in which case nothing is shared and `decide` says so). Where the harness
gives the server no session id, the server shares nothing: it answers `blocked_pending` and
`evidence_context.why_not` / `what_to_do` say why. **Codex was measured** (`docs/maturity/codex-check.md`,
0.175.0): its MCP server's environment has no session id, but every `tools/call` carries it in
`params._meta["x-codex-turn-metadata"].session_id`, equal to the hooks' `session_id`. The server reads
it under three rules: the environment's id, when there is one, always wins; only a plain id is taken
(letters, digits, `-`, `_`, at most 128); and a stdio server belongs to one session, so the first id it
is told is kept and a call that names a different one makes every later call a conflict that reads no
evidence (`evidence_context.session_conflict`), so a call cannot point the server at another session's
file. `_meta` is written by the harness; the model controls only the tool arguments, which are still
never read.

## What a record proves, and when it stops

A test run is evidence only while all of this holds (`evidence.rs`, `session_view`):

1. It ran the whole suite. `cargo test -p x`, a test name, `--lib`, `--test x` or a path is
   recorded as `partial` and satisfies nothing owed (`runs_whole_suite`). So is a bare
   `cargo test` run in a workspace member, in a root package that declares members, or in a
   directory whose `Cargo.toml` this scan cannot read: it ran one package. Only the root of a
   virtual workspace (no `default-members`) or a package with no workspace above it runs
   everything without a flag (`cargo_runs_everything`, `evidence.rs`). A command that
   succeeded proves that command, not the suite.
2. It ran in this directory, under this version of the constitution, less than 12 hours ago.
3. No edit tool call has been seen since (the earlier rule).
4. The working tree still hashes to what it was when the command finished. This catches what no
   hook sees: a formatter, a `git pull`, a checkout, an editor. A commit that changes no file
   does not invalidate; build output (ignored files) does not either.

If the tree could not be hashed when the command finished (outside Git, Git missing,
more than 20,000 files or over 256 MiB), only rules 1 to 3 apply and the answer says
`"tree": "not compared"`. If the run *did* capture a fingerprint and the current tree
cannot be compared, the engine sets the evidence aside.

## What the agent can and cannot do

- It cannot assert `observed_evidence` (`decide` refuses it, as before), pass a session id or a
  directory (arguments it sends are not read for this), or write the evidence files: the state
  directory is a protected path for the hook, so a Bash redirect, `cp`, `tee`, `rm` or a `Write` to
  it asks. Test: `the_agent_cannot_write_the_evidence_files` (fails with the protection removed).
- A half-written line left by an interruption is skipped, not trusted
  (`a_hook_record_cut_short_by_an_interruption_is_not_evidence`).
- When a session's file reaches its 2,000-record cap it is compacted, not truncated: evidence an
  edit already cleared, and repeated action classes, are dropped; what `session_view` concludes
  is unchanged (a property test over random histories) and the count of what went is kept in a
  `compacted` record that `decide` reports as `evidence_context.compacted`. Before, a long
  session (mostly `read_files` actions) stopped recording and could never again satisfy a
  precondition.

## Storage, concurrency, failure (Phase 2 hardening)

- One OS lock per session file (`<session>.lock`, released by the OS if the process dies) covers
  compaction and append, and a record is written as one `write`, so parallel hooks cannot lose or
  interleave a record (tests: eight concurrent writers; appends racing a compaction, which fails
  three of three times with the lock removed).
- `append` returns an error instead of returning quietly; the hook prints it on stderr and still
  exits 0 (a hook never fails open).
- Session files not touched for 30 days are removed when a new session starts recording.
- `--state` defaults to the per-user state directory; `--no-state` opts out.
- Not covered: the environment (toolchain version, environment variables) is not part of the
  fingerprint, only tracked and untracked-not-ignored files are; a crash between the compaction's
  temp file and its rename leaves a stray `.tmp` that the next compaction overwrites.

## Observations and calculations as evidence (`knowledge observe` / `calculate`)

The matrix always had `observed` and `computed` provenance, but nothing could produce them: an
agent's origin is forced to `agent_declared`, only `derive` wrote `computed`, only `--attest`
wrote `human`. Two server-side operations close that without letting the agent name an origin:

| Op | The agent says | The server does |
|---|---|---|
| `observe` | a declared claim and a check (`tests_passed`) | reads the hooks' accepted evidence (session, directory, constitution, unchanged tree), records `obs:<check>:<tree>` as `verified` with origin `observed`, justifies the claim by it, lifts the claim to `supported` |
| `calculate` | a claim, a `veritas-calc` function, arguments, the expected result | runs the function; only if the result equals the expectation records `calc:<hash>` as `verified` with origin `computed` and supports the claim; a different result records nothing and returns the true one |

- Neither verifies the claim itself: tests passing or a sum being right support a claim, they do not
  settle the question the claim asks. The claim stays `supported`.
- A change of working tree makes the next `observe` a different entity; older observations of the
  same check go stale, and through truth maintenance so does a claim that rested only on them.
  A claim with another justification survives. Observing again revalidates a stale claim.
- `obs:` and `calc:` names cannot be declared by an agent.
- Repeating either operation on the same evidence is a no-op.
- Limits: staleness is applied when `observe` runs again (not by a background watcher), so a tree
  that changes and is never observed again leaves the old observation `current` until something
  asks; `decide` and `owed` do not yet compare it with the tree. A calculation's id includes the
  engine's crate version, not a hash of the calc code.

## Research before implementing (`constitution/RESEARCH.md`)

The nine steps, and what carries each. The model researches and implements; the server records,
constrains, calculates and verifies what can be checked deterministically.

| Step | Carried by |
|---|---|
| 1. uncertainties and applicable requirements | `route` (skills incl. `skeptical_research`, `research_before_implement`), the constitution |
| 2-3. independent, preferably primary sources, recorded with provenance and version | `knowledge declare/step` of `src:` evidence, the where-from in the justification; kept in the history |
| 4. conflicting or unsupported conclusions | `conflict`, standing `refuted`, `owed`; an open conflict between recorded sources blocks |
| 5. requirements and invariants | claims in the store; `derive` over declared inputs |
| 6. independent test oracles before implementing | `knowledge calculate` (the pure calc engine, not the code under test) |
| 7. implement under constitutional constraints | `decide`, the hooks |
| 8. verify actual results | the hooks' observation, `knowledge observe` |
| 9. update the epistemic state | `step` (a changed source goes stale), truth maintenance |

The gate: planning `implement_feature` (aliases `new_feature`, `build_feature`, `add_feature`) owes
`research_recorded` before execution, satisfied only by a fact the server builds from its store:
at least `research_min_sources` (2) `src:` sources that are supported, current and not refuted, and
no open conflict among them. A trivial change is `edit_source` and owes none of it.

What this does not do, stated plainly: the server cannot read a source or tell a primary one from a
blog; a recorded source is the agent's word (`agent_declared`) and can reach `supported` at most.
The gate checks that research was recorded in a settled, current shape. Whether it is true is for
the reviewer, who has the history. The hook sees commands, not intent, so this binds an agent that
plans through `decide`; it does not by itself stop an edit made without planning. Calling new
behavior a trivial `edit_source` is not caught here.

## `decide` output

`evidence_context` on every `decide`: `shared`, `standing` (kind and the command that proved it),
`set_aside` (each record not counted and why), `tree` (`verified` or `not compared`), `warning`
and `what_to_do` when something is missing.

## Checks run

Mutation checks, each by hand on the new code, each failing at least one test:

| Removed | Failing test |
|---|---|
| the server reads the hooks' evidence | six of `shared_evidence.rs` |
| the state directory protection | `the_agent_cannot_write_the_evidence_files` |
| the tree comparison | `an_edit_the_hooks_never_saw_makes_the_run_stale` |
| the partial-run rule | `a_partial_run_is_kept_but_does_not_satisfy_a_whole_suite_obligation` |
| the directory check | `evidence_does_not_cross_projects_sessions_or_a_missing_identity` |

Also found by reading: the `stop` hook passed the observed facts as `evidence`, which `decide`
refuses, so with evidence present it silently returned nothing. It now passes them as `observed`.

## Not done here

- A real Claude Code session of the whole path ran in `eval/trial` round five: the sharing works
  (one run end to end), but 4 of 5 `push_ok` runs stop at their own up-front `decide`, see there.
- Nothing yet for Codex, `AI-Memory`, persistent inference, or the `veritas` commands: later
  increments of the mission.
- The scope of a test run is "no narrowing words"; a project whose bare test command runs less
  than the suite (a Go module with packages, `go test` with no `./...`) is judged partial.

## Knowledge to inference (increments 4 and 5)

The cycle the mission asks for, with what each step is in code:

| Step | Where |
|---|---|
| investigate, record a claim, attach evidence | `knowledge` `declare` / `step` (origin forced to `agent_declared`) |
| formal content of a claim | `declare` with `statement`: one ground atom, set once, on an entity that is not a rule, proof or contradiction (`Graph::set_statement`) |
| classify its epistemic state | the 24-cell `epistemic_state` label, unchanged |
| select admissible premises | `premise_admissible(V)` in `constitution/EPISTEMIC.md`: a leaf must be `supported` or `verified`; stale, contradicted, refuted or unsupported entities are out; unverified ones are out and reported as *not treated as false* |
| which predicates knowledge may feed | the constitution's own `input(P, A)` declarations (`constitution/KNOWLEDGE.md`); anything else is left out and reported |
| derive | `derive` runs the constitution's rules over the admissible statements (labelled `knowledge:<entity>`) |
| verify | each answer's proof goes through `veritas-proof`, the independent checker; one it refuses is reported and not kept |
| persist | a `conclusion` entity `d:<hash of the fact>`, a justification per premise set, rule id `datalog@<constitution version>:<rule hashes>`, steps recorded with origin `computed` up to `supported` |
| next session | `premises` lists the retained conclusions; `state` shows statement, premises, rule, history; no premise needs restating |
| alternatives | leaving each used premise out in turn finds other proofs (up to 5); each premise set becomes its own justification |
| maintenance | the existing truth maintenance: a conclusion with another justification survives the loss of one premise, one without goes stale and is no longer a premise |

Choices worth knowing:

- Deriving never raises the standing of a premise, and the conclusion stops at `supported`: a
  checked derivation is verified as a derivation, not as a fact about the world.
- A conclusion made under another version of the constitution is not reused until derived again
  (the justification's rule id carries the version). Changing a rule is therefore not silently
  trusted by what was concluded under the old one.
- Conclusions are re-derived from their premises each time instead of being fed back as facts: a
  derived predicate is not an `input`, and this way a conclusion cannot outlive its premises.
- The example domain (`changed`, `depends_on`, `affected`) is deliberately small. A project that
  wants other knowledge declares its own `input` predicates and rules in the constitution; the
  engine adds none.
- Limits: one proof per answer plus one level of alternatives (leave one premise out), not every
  derivation; no ranking of competing conclusions; a statement's entity name is at most 48
  characters; statements are not retracted, only made stale or refuted.

Tests: `tests/inference_e2e.rs` (six, real binary and a store across restarts). Mutations checked
by hand: dropping the validity gate, the verification gate, the version gate or the alternatives
each fails a named test.
