# VeritasAxiom engineering backlog

Extend deterministic constitutional governance with symbolic learning. The engine should be
able to explain where a conclusion came from, withdraw it when its support fails and evaluate
a proposed rule on independent examples before an operator decides whether to adopt it.

Use the current Rust implementation. Keep Datalog, semi-naive deduction and ILP induction
deterministic. LLMs can propose solutions. The constitution governs decisions. Experience
can inform verification strategies without acquiring authority over permissions.

Keep VeritasAxiom a modular monolith. The engine coordinates operations while each subsystem
owns its invariants. Use the [authority map](#authority-and-responsibility) when reviewing
boundaries and the [integration checks](#p8-subsystem-integration) for each affected path.

## Order of work

P0–P12 identify work areas. Follow the table in order. Exercise the learner through the
engine on small fixtures (P5) before evaluating real projects (P4). Scope P2 to the interfaces
touched by each increment. Bold numbers **1–14** retain the original backlog references.

| Work area | Acceptance evidence | Original items |
|---|---|---|
| [Baseline](#baseline) | Reproduce findings and map the ten crates | All |
| [P0. Evidence and deduction](#p0-evidence-and-deduction) | Scope checks, truth maintenance and proof limits | 1, 6 |
| [P1. Ledger recovery](#p1-ledger-recovery) | Recover complete events and diagnose corruption | 2 |
| [P2. Rust interfaces](#p2-rust-interfaces) | Enforce domain invariants at boundaries | — |
| [P3. Learning budgets and hypotheses](#p3-learning-budgets-and-hypotheses) | Bound and reproduce the entire search | 4 |
| [P5. Learner integration](#p5-learner-integration) | Exercise the engine with controlled fixtures | 8 |
| [P4. Engineering datasets](#p4-engineering-datasets) | Qualify real data for independent evaluation | 5 |
| [P6. Operational feedback](#p6-operational-feedback) | Connect outcomes to reviewed examples and replay | 9 |
| [P7. Project maturity and policy](#p7-project-maturity-and-policy) | Select only preauthorized profiles | — |
| [P8. Subsystem integration](#p8-subsystem-integration) | Verify the full lifecycle through the engine | — |
| [P9. Human intervention](#p9-human-intervention) | Measure avoidable interruptions and safety together | 10, 11 |
| [P10. Performance](#p10-performance) | Measure and reduce end-to-end costs | 3 |
| [P11. Observatory and logs](#p11-observatory-and-logs) | Trace decisions without leaking sensitive data | 12, 13 |
| [P12. Experimental validation](#p12-experimental-validation) | Compare configurations and publish results | 7, 14 |

## Starting evidence

Use `f71a64c` and the review of `071edf91b` (2026-12-23) as historical references. The latter
reported 1,000 tests passing on Linux with Rust 1.95.0. Issues **1** and **2** reproduced
outside that suite. Recheck each finding on the revision under review.

| Evidence at the planning snapshot | What still needs checking |
|---|---|
| [Workspace](Cargo.toml) at `58aed164b` has ten crates. [Search](crates/veritas-learn/src/search.rs) already supports bounded recursive clauses. | Audit the existing learner, its limits and its generalization. |
| The [baseline](docs/maturity/baseline.md#findings) records fixes for stale negative dependencies, justification identity and alternative proofs. | Recheck the regressions, persistence and provenance before reopening a defect. |
| [Coverage](crates/veritas-learn/src/eval.rs) already uses `Model::holds`. Join planning and candidate ordering have changed. | Reproduce the current costs and compare semantics against the naive evaluator. |
| `81c4aafc8` added `--learn`, persisted reports and the Observatory listing. `1a757b66e` added `--promote-learned` proposal export. | Check the [CLI tests](crates/veritas-engine/tests/learn_cli.rs) on the target revision. Verify proposal export, MCP access and activation separately. |

## How to close an increment

Follow [AGENTS.md](AGENTS.md). For each increment record confirmed, refuted and unresolved
findings, the proposed change and rationale, the smallest implementation needed, affected
files, tests, measurements, documentation updates and remaining limits. If a guard already
works, cite its test. Fix critical failures before proceeding with dependent work.

Distinguish **implemented** (code path), **tested** (command, revision and result),
**demonstrated** (reproducible experiment with inputs and limits) and **formally verified**
(a specified property, assumptions and proof). Passing tests or checking one derivation
does not establish general correctness. Mark skipped experiments and missing tools explicitly.

Keep the Rust workspace, `unsafe_code = "forbid"`, pure computation and the existing server
boundaries. Add a regression for each behavior change. For a security or epistemic change,
update [the boundary inventory](docs/security-boundaries.md) in the same change with the
guard, adversarial test and coverage class. Mark STRONG only after observing the test fail
with that protection removed. Only the operator changes the constitution and its manifest.

For each architectural change, record the concrete problem and code references before
choosing a remedy. Compare dependency direction, coupling, cohesion, duplicated logic,
infrastructure in domain code, public contracts, end-to-end results, latency and security
and epistemic guarantees before and after. Preserve equivalent implementations. File size
alone does not justify a move. Avoid a framework rewrite, microservices, new processes,
event buses, CQRS, generalized event sourcing, dependency injection containers, service
locators or per-struct traits without a demonstrated need.

## Baseline

- [x] Start from `58aed16` or a later revision. Review the [README](README.md), this backlog
  and recent history. Classify discrepancies by impact, risk and dependencies. Check what
  has already shipped before opening corrective work.
  Closed 2026-12-27: `docs/maturity/closing-audit.md` and `docs/maturity/baseline.md`.
- [x] Read the [constitution](constitution/PRINCIPLES.md) and its matrices, [architecture](docs/design/architecture.md),
  [maturity reports](docs/maturity/), [security inventory](docs/security-boundaries.md),
  crate manifests, relevant sources and tests. Reconcile the [previous audit](docs/maturity/reconciliation-audit.md)
  with the current revision and local changes.
  Closed 2026-12-27: `docs/maturity/closing-audit.md`, item by item.
- [x] For each crate below map public interfaces, actual dependencies, callers, owned data,
  trusted inputs, effects, failure behavior and tests. Trace one request through each
  supported entry point. Explain any capability intentionally outside the engine.
  Closed 2026-12-27: graph and owners in `baseline.md`, modules of the engine in
  `docs/maturity/closing-audit.md`, one request through each entry point in `tests/adapters.rs`.
- [x] Capture the workspace graph with `cargo metadata --format-version 1 --no-deps` and
  `cargo tree --workspace`. Distinguish runtime, build and test dependencies. Mark duplicate
  models, overlapping responsibilities, excessive imports and transport or storage details
  leaking into domain operations. Identify which duplicates are deliberate, especially the
  independent checker's representation of proofs.
  Progress: graph captured and checked against the dependency rules in `docs/maturity/baseline.md`
  ("Workspace graph"); duplicate models and imports checked (only the deliberate infer/proof copy);
  open: overlapping responsibilities, leaking transport or storage.
  Closed 2026-12-27: responsibilities and protocol types per module in
  `docs/maturity/closing-audit.md`; no storage or MCP type in the pure modules (text search).
- [x] Trace [`EngineServer`](crates/veritas-engine/src/lib.rs) from its tool router through
  `run_decide`, knowledge operations, shared state and error conversion. Compare the same
  operations in [hooks](crates/veritas-engine/src/hook.rs) and the [CLI](crates/veritas-engine/src/main.rs).
  Identify coordination that belongs there and domain decisions that could be tested
  independently. Capture representative requests, responses and persisted effects before
  changing a contract.
  Closed 2026-12-27: `tests/adapters.rs` compares hook, `--explain` and `decide`.

### Authority and responsibility

Use this matrix to review actual ownership. The human operator establishes and amends
the constitution. The verified rules define normative policy. No call transfers the caller's
privileges implicitly. Assign each effect and decision to an explicit owner.

| Component | Responsibility and limit of authority |
|---|---|
| Human operator | Constituent authority, approval of policy changes and activation |
| `veritas-constitution` | Load the normative source, verify manifest and identify the rule version |
| `veritas-infer` | Deduce consequences within the supplied Datalog model |
| `veritas-proof` | Check derivations independently. Input authenticity is a separate question. |
| `veritas-knowledge` | Knowledge and evidence contracts under review. Currently serves the constitution and library over MCP. |
| `veritas-learn` | Induce and evaluate hypotheses through `veritas-infer` without promoting them |
| `veritas-classify` | Lexical risk assessment, skill routing and evaluation without granting permissions |
| `veritas-calc` | Exact arithmetic, dates and aggregates over supplied inputs |
| `veritas-library` | Reference storage, indexing, attribution and proposal quarantine |
| `veritas-docs` | Confined document access and tree validation |
| `veritas-engine` | Coordinate use cases, effects and enforcement under the loaded policy |

- [x] Run the [verification commands](#verification-and-final-report) before changing behavior.
  Result at `57a3e32e1` in `docs/maturity/baseline.md` (1,073 passed, 0 failed, 1 ignored). Release latency,
  memory and budget captures are not part of this record.
  Reproduce historical cases on isolated fixtures. Record commit, dirty paths, OS, toolchain,
  client versions, commands, pass/fail/skip counts and limitations. Capture release latency,
  peak memory, input sizes and budgets for decisions, inference, persistence and learning.
  Keep the original measurements for comparison.

**Exit** — All ten crates have an owner for each effect and a documented path or exclusion.
Every historical finding has a current disposition or an explicit reproduction blocker.

## P0. Evidence and deduction

### P4 first findings (2026-12-26, `veritas-learn` and `learned.rs` at `9e93d0a1c`)

Read: `docs/design/learn.md`, `report.rs`, `bias.rs`, `search.rs`, `eval.rs`, `learned.rs`. Reproduced
with the real binary on a scratch fixture (grandparent from parent, two runs: same dataset and bias
values, `max_evaluations` 200 and 2) with a temporary manifest outside the repository.

What a stored report carries: dataset version (hash), bias digest (hash), learner version, example
counts for train and holdout, each accepted clause with the positives and negatives it adds, train
and holdout confusion counts, and generated/evaluated/skipped/exhausted.

Against the P4 list:
- Confirmed, not in the report: **the search restrictions**. `bias` is a hash of the bias values
  (`max_body`, `max_vars`, `negation`, `recursion`, `linked`, `max_false_positives`, `min_support`,
  `holdout_one_in`, reserved predicates). A reader cannot see them without the original bias file.
  `learn.md` decision 4 says the report prints `min_support` and `max_false_positives`; neither the
  stored report nor the `--learn` output does.
- Confirmed, not in the report: **the budget limits**. `max_candidates`, `max_evaluations` and
  `max_steps` are not part of the bias digest and not stored. In the two runs the digest was
  identical (`2f4d97b3be41cb28...`) while the search stopped at 2 evaluations in one: the report
  says `exhausted: true` and gives `evaluated: 2`, with no limit to compare it with.
- Confirmed, not in the report: **the origin of the dataset** beyond its hash. Each example has a
  `source` label; the report does not summarize them.
- Confirmed, coarse: **reasons for rejection**. `skipped` merges several causes (evaluator refused,
  did not stratify, solve failed). Candidates that fail `min_support` or exceed
  `max_false_positives` are dropped without being counted.
- Confirmed, by the operator's choice of 2026-12-25: steps used are not counted (documented bound).
- Confirmed, missing in the engine: **independent evaluation**. `veritas_learn::evaluate` exists; no
  engine operation measures a stored hypothesis on another dataset. The holdout comes from the same
  dataset (SHA-256 of the example id, modulo `holdout_one_in`), so it is not independent of how
  the dataset was collected. Needed by P5 (simulation before promotion).
- Confirmed, stale text: `learn.md` said "proposed, no code exists yet"; fixed.
- Documented limits not re-measured here: greedy covering is not minimal, the false-positive limit
  is per clause, a clause useful only with a recursive one is not found, no comparison with Progol,
  Aleph or Popper.
- Not yet examined (next): canonicalization and duplicates beyond variable renaming, join ordering,
  overfitting on small datasets, the quality of the holdout counts when the holdout is tiny.
- Done (operator approved 2026-12-26): report format v2, additive. The canonical text gains
  `budget`, `rejected`, `restriction` and `source` lines after every v1 line; the stored summary, the
  `--learn` output and the Observatory table show them (older reports show "not recorded"). A report
  stored as v1 still lists as valid and still promotes (test). New ids differ from old ones.
  Mutations by hand on the new code: counters swapped, budget line dropped, `exhausted` forgotten on
  a step-limited skip, the two skip causes merged, sources swapped, restrictions not stored: all
  detected; one (skip causes merged) survived until a direct test of the two methods was added,
  because no candidate the search generates today is refused by the evaluator.
- Done (operator chose it 2026-12-26): `--evaluate-learned <id> --on <dataset.json>` measures a stored
  report's clauses on another dataset and writes nothing (row LR-10, STRONG: seven mutations in the runner, six
  detected and one equivalent; LR-10.4 first survived because the test hit the inference engine's arity
  check and not the learner's, and a case was added). `same_dataset` says when the dataset is the training one. Cannot detect single
  examples shared with the training set: a report keeps counts, not ids (a v3 could keep a digest per
  example; not proposed). The helper `stored_clauses` is now shared with `--promote-learned`.
- Done: duplicates beyond renaming. 22% and 50% of the candidates of two biases were equivalent to a
  shorter one (a literal that adds nothing); they are no longer generated. Checked with an
  independent script (exact counts 344 and 56), with an oracle in the tests, and by an old-versus-new
  differential over 300 random datasets: identical hypotheses and metrics, 16% less time. First
  version of the filter required the shorter clause to be admissible; a mutation survived, and the
  rule was weakened to its exact form (a body that maps into itself minus a literal has a core
  that is safe, linked and generated). Limit of the differential: one recursive clause in 504.
  Reports older than this change do not reproduce byte for byte (their counts were larger).
- Done: tiny holdouts. The holdout is chosen by id hash, so a small dataset gives an empty or tiny
  one, and its counts looked like a result (zeros, or a perfect score on three examples).
  `Report::holdout_reading()` gives `Empty` (no example), `Thin` (a class under 10; with no error
  on n examples the true error may still be near 3/n at 95%, so 30% at ten) or `Sized`. It is
  derived from the stored counts, not part of the id (no format change); `--learn`, the stored
  summary and the Observatory show `holdout_warning`. Tests: the edges 9/10 in each class, zero
  in one class, and the real binary. Limit: `Sized` still means one sample of the same dataset;
  independent data is `--evaluate-learned`. The 10 is a convention, not a derived threshold.
- Refuted: join ordering as an open item. The engine already plans the join order (`solve`;
  `tests/plan.rs` shows a body with unrelated literals first fits 5 000 steps planned and not
  unplanned, and a differential property says the order never changes a model or proof). The
  learner calls `solve`, and orders candidate literals by predicate, so the planner decides.
  Bench at this revision (release): unrelated literals first, 120: 0.62 ms planned, 16.4 ms as
  written, 135.5 ms naive; the other four workloads are within 10% of each other planned or not.
  Not measured: the learner's own end-to-end time on a large real dataset.
- Overfitting beyond the holdout is not measured: the search is greedy and bounded by
  `max_false_positives` and `min_support`, which are the only guards; no experiment compares
  train and holdout gaps over many datasets. Steps used remain uncounted by the operator's choice.

### P3 first findings (2026-12-26, at `daa226dc0`)

- Confirmed, over-claimed: `docs/security-boundaries.md` marked seven rows STRONG on mutations run
  by hand, while its own definition caps hand-run mutations at COVERED. Its summary (65/67/75 rows)
  had not been recounted; the table has 89 rows. Recounted: STRONG 4, COVERED 26, PARTIAL 59.
- New: `scripts/boundary-mutations.py` and `docs/maturity/boundary-mutations.toml` (17 entries). It
  applies each edit to an extracted copy of a commit, never the working tree, and refuses to run
  unless the baseline is green, then checks the baseline again at the end. Its own first runs found
  two defects in the runner, both fixed: a literal `\n` in a TOML single-quoted string made three
  entries match nothing (reported `not-applied`, not as detected), and a shared target directory let
  Cargo reuse a binary built from the previous run's mutant (the baseline gate caught it; every
  extracted file is now dated at extraction).
- Result at `4369c7801`: 16 of 17 as expected. LR-4.4 survived: no test reached the canonical-form
  check of `promote` with a hash-consistent forged report. Test added; detected at `daa226dc0`.
  HK-6.3 survives by design (equivalent mutant).
- Unexplained: one full run of `cargo test --workspace` right after `daa226dc0` reported 1123 passed
  and 1 failed; I had filtered the output and did not capture the test's name. Five later full runs
  (one more on the same tree, four with the output kept) gave 1124 passed and 0 failed. Not
  reproduced, cause unknown. If it recurs, keep the whole output and name the test here.
- Done: the by-hand mutations of EV-7 (5), LR-5 (3) and LR-7 (6) are in the runner and all detected
  at `18249d620` (14 of 14, baseline green before and after); the three rows are STRONG again.
  Recount: STRONG 7, COVERED 23, PARTIAL 59 (89 rows).
- Done: 15 more mutations (evidence EV-2 to EV-5, library quarantine LQ-1 to LQ-3, PC-4, the ledger
  lock PC-1) at `76175a287`: all detected. One first read as surviving (EV-5.1): the test that
  notices it is the integration test `shared_evidence.rs`, and my entry ran only `--lib`; the entry
  is fixed and detected. The runner has 45 entries (44 expected detected, 1 equivalent). No class
  changed: those rows have Basis `name` (test bodies not read), which caps them at PARTIAL, and a
  detected mutation shows a test notices that defect, not that the whole invariant is covered.
- Done (2026-12-26, later): the bodies of the LQ-1, LQ-2 and LQ-3 tests were read; each asserts
  what its name says and has a control. Four mutations added to the runner (LQ-1.2 author from the
  declared label, LQ-2.3 a link followed by a confined write, LQ-2.4 a name that starts with a dash,
  LQ-3.2 control characters in a title), all detected at `cd19fa580`. The three rows are STRONG.
  Recount: STRONG 11, COVERED 23, PARTIAL 56 (90 rows). Still Basis `name`: PC-1, PC-4 (see the next entry).
- Done: EV-2, EV-3 and EV-4 read and STRONG. Three mutations added (EV-2.4 no session id reads a
  made-up session, EV-2.5 a second session replaces the first, EV-4.2 an observation supports a
  broader claim), all detected at `cd19fa580`. EV-4.2 first reported `not-applied`: the guard text
  exists twice in `knowledge.rs` (the other copy is `calculate_claim`, row SC-1), and the entry
  now includes the line before it. Recount: STRONG 14, COVERED 23, PARTIAL 53.
- Done: PC-1 (STRONG) and PC-4 (COVERED) read. Real finding: PC-1.3 (the chain link to the
  previous line is not checked) survived the whole suite; no test had a foreign line valid here, and
  my first splice test used one that was refused for its meaning, not for the chain. The test now
  uses a line that is valid here;
  PC-1.3 detected. PC-4's race test accepted several winners and any file containing `body `;
  it now demands one winner and its whole file. PC-4 stays COVERED (not-torn rests on `write_atomic`,
  unmutated). Recount: STRONG 15, COVERED 24, PARTIAL 51.
- Open (rest): the 51 PARTIAL rows are otherwise not re-read; the
  comparison of Claude Code, Codex and a generic MCP client, and what depends on external isolation,
  is not written.

### P1 first findings (2026-12-26, `veritas-engine` at `40364e04c`)

Measured: engine 19.6k lines against 0.5k–3.6k for every other crate, but the domain modules
(`epistemic`, `truth`, `derive`, `decide`, `matrix`, `profiles`, `shell`, `options`) do no IO and no
transport; IO sits in `store`, `evidence`, `capability`, `install`, `decisions`, `learned`,
`promotion`, `skills`, `constitution_copy`, `main`. Size alone is not a finding.
- Confirmed, duplicated semantics: `climb` existed twice (`knowledge.rs`, `profiles.rs`), each with
  the verification ladder hard-coded next to the constitution's `verification_step` facts. Now one
  `Ledger::climb` in `epistemic.rs` that reads the ladder from the model; a ladder the constitution
  changes is followed, not contradicted. Test `climb_follows_the_constitution_ladder_and_stops_where_asked`;
  removing the "target is not on the ladder" guard fails it. Behavior on the reference constitution
  is unchanged (1113 tests pass).
- Confirmed, inverted dependency: `matrix` (checks of the constitution's tables) imported
  `hook::text_of`, a domain helper living in the transport adapter. Moved to `decide.rs`.
- Open: `knowledge.rs` is the hub (imports 12 modules; holds `justify_once`, entity views and the
  step builder besides the MCP arguments); `main.rs` (1400 lines, `run_*` per subcommand) and
  `observatory` read many modules. Not moved: no defect shown yet, only size.
- Done after the first commit: the three request builders (`derive::step`, `knowledge::server_step`,
  `profiles::step`) are one `Voucher::request`, and the two `justify_once` are one
  `Graph::justify_once` (tests in `tests/truth.rs`; removing the repeat guard fails its test).
- Confirmed, policy in the wrong place: which paths the hook protects and guards lived in `main.rs`,
  read `HOME`, `CODEX_HOME`, `XDG_DATA_HOME` and `current_exe()` from the process, and had only
  binary-level tests. Now `guard.rs` with the environment passed in (8 unit tests on a disposable
  home, links included); same behavior, same paths. Six mutations by hand: five detected, one
  equivalent (empty `CODEX_HOME`; the absolute-path filter already drops it); one more test was
  added because the manifest's real-path mutation survived (row HK-6 in `docs/security-boundaries.md`).
- Left as is, with the reason: `knowledge.rs` imports many modules because it is the MCP
  coordinator of the knowledge operations, and its helpers are now the shared ones; `intent.rs` and
  `operation.rs` use its argument types, which is the transport layer of the same operation.
  `observatory` reads many modules read-only. No defect found in either; size alone is not one.

### CI findings at `6b74b0815` (run 51871949379, Windows) — fixed 2026-12-26, awaiting a CI run

- Confirmed, product bug: `Store::write_via` cut a failed append back through the append-only
  handle; Windows refuses `SetEndOfFile` there ("Access is denied", os error 5), so a torn append
  was reported but not undone. It now cuts through a second handle opened for writing. Linux cannot
  reproduce it; the test that caught it (`a_partial_write_or_a_failed_sync_is_cut_back_...`) is
  unchanged. Not run on Windows locally.
- Confirmed, test bug: `a_proposal_is_a_veritas_block_and_a_patch_that_git_accepts` compared the
  file `git apply` wrote, and Windows git (`core.autocrlf=true`) writes CRLF. The proposal bytes are
  LF; the oracle now runs git with `core.autocrlf=false`.
- Confirmed false positive: gitleaks `curl-auth-header` on the marker `SECRET_HEADER_3` in
  `shared_evidence.rs`; ignored by exact fingerprint. gitleaks is not installed locally, so the
  entry is verified only by the next secret-scan run.
- Confirmed, test bug (found in run 51875416313): `learn_agent.rs` `snapshot` read `epistemic.lock`
  while the server held its `try_lock`; Windows locks are mandatory (os error 33). The snapshot now
  records the lock by existence only; data files are still compared byte for byte.
- macOS in run 51875416313 was cancelled after 15 minutes with no step started (no runner), not a
  test failure; it passed in run 51871949379. Unverified until a run completes.
- Local: fmt, clippy `-D warnings` and 1112 tests pass on Linux (Rust 1.95.0).

### Enforcement and evidence scope

- [x] Trace the trust boundary at each handoff between model, MCP, hooks, engine, constitution,
  ledger, learner and operator. Distinguish requests, claims, observations, computations,
  inferences and permissions. Test that relabeling an agent claim cannot grant it observed
  status. Record client and environment prerequisites for each guarantee.
  Closed 2026-12-27 for the routes tested (`docs/maturity/closing-audit.md`); H3 in the boundary
  inventory stays open.
- [ ] Update the [coverage matrix](docs/maturity/enforcement-coverage.md) by harness, version,
  OS, operation and event. Exercise Claude Code and Codex approval, rejection, cancellation,
  missing forms, hook failures, session changes and resume. Separate intentional exceptions,
  unsupported operations and interception gaps. Record what a generic MCP client can enforce.
  Ask or block on unknown intercepted actions. Flag missing interception or unsupported
  semantics explicitly. Recheck the missing exit status on Codex 0.175.0 against each client tested.
  Open 2026-12-28: Codex 0.180.0 measured on Linux with `codex exec`, resume included, and with an
  app-server client for accept, decline, cancel and `approve: false` (`docs/maturity/codex-check.md`).
  Not run: the interactive TUI, macOS and Windows, other versions.
- [x] Trace write authority over the constitution, manifest, hook configuration, ledger,
  evidence, approved library, capability registry and candidate reports. Test the boundary
  between agent and operator on disposable copies. Identify protections requiring filesystem
  isolation beyond shell parsing. Keep [ai-jail](docs/design/ai-jail.md) optional and document
  residual exposure with and without it.
  Closed 2026-12-27 (`docs/maturity/closing-audit.md`): the exposure without the jail is stated.
- [x] Audit [shared evidence](docs/design/shared-evidence.md) against session, project, tree,
  constitution version, command and arguments, interpreter or toolchain, result and freshness.
  Test each mismatch independently. Keep required checks pending on unavailable fingerprints,
  unreadable or oversized trees and missing authoritative success signals. Command output
  alone cannot establish success. Keep sensitive context out of the activity log.
  Progress (2026-12-25), mismatch by mismatch against what is covered: session, project and missing
  identity (`evidence_does_not_cross_projects_sessions_or_a_missing_identity`), tree and unseen edits
  (`an_edit_the_hooks_never_saw_makes_the_run_stale`), constitution version, directory, partial scope
  and age (`another_directory_another_constitution_a_partial_run_and_age_each_set_it_aside`), failure
  and missing success signal (the two `a_test_run_that_failed...`/`a_response_that_carries_no_status...`
  tests), unavailable fingerprint (`what_the_scan_cannot_be_sure_of_is_partial`). Added: a toolchain
  selector (`+nightly`, even the pinned `+1.95.0`), `--features`, `--no-default-features` and
  `--target` count as a partial run (`only_a_command_with_no_narrowing_words_runs_the_whole_suite`;
  it passed without a code change, so it records behavior). The pinned toolchain through `+1.95.0` is
  treated as partial too: fail closed, at the cost of a run the operator may consider whole. Not
  tested: each mismatch independently at the hook-to-MCP level and an interpreter other than cargo
  for other languages' suites. The activity log keeps a command's kind and not its words:
  `what_the_activity_log_keeps_of_a_command_is_its_kind_not_its_words` (SC-14) plants six markers
  (argument, environment prefix, header, commit message, edit content, tool output) and finds none
  under the state directory; it fails if the whole command is recorded. It covers the evidence
  file. The decision record already had the same kind of test (`tests/decisions.rs`, one secret in a
  command, a header, a path, an edit and a `decide` text). The ledger holds what an agent states
  through `knowledge` by design, so a secret there is the agent's own choice, not a hook leak; it was
  not scanned.
  Closed 2026-12-27 for cargo; other languages' runners are recognized by their command and were not
  run.

- [x] **1. Keep package tests from satisfying a workspace check.**
  Done in `12c15063a` plus `default_members_make_a_bare_run_at_the_root_partial`
  (hook→MCP, restart, `default-members`); standalone crates in `evidence/tests.rs`.
  In a two-crate Cargo workspace, running `cargo test` inside crate A ran only
  A's test. The hook recorded a full run and `decide` at the root cleared
  `tests_passed` for `edit_source`. Separate the scope of the test command from
  the identity of the Git tree in [hook.rs](crates/veritas-engine/src/hook.rs)
  and [evidence.rs](crates/veritas-engine/src/evidence.rs). Keep uncertain runs
  partial. Add a [hook-to-MCP regression](crates/veritas-engine/tests/shared_evidence.rs)
  showing the check stays pending for a member-only run and clears for
  `cargo test --workspace` from the same directory. Cover standalone crates
  and workspace `default-members` too.
  - [x] Compare the actual Cargo selection with the requested check. Vary working directory,
    workspace members, package exclusions, test filters, selected features, target and source
    state. Capture observed exit status when available. Record partial or unknown scope if
    the client cannot establish what ran. Never broaden evidence when persisting or reusing it.
    Tested: directory, members, `-p`/`--exclude`/filters/`--lib`/`--manifest-path`, unreadable manifests
    (`evidence/tests.rs`). Limit: features/target are not read; they never widen scope.
  - [x] Exercise the hook, MCP `decide`, ledger `observe` and engine restart together. Assert
    that only a matching successful run satisfies the workspace obligation at every step.

### Claims and justifications

- [x] Compare the [epistemic matrix](constitution/EPISTEMIC.md), [semantic audit](docs/maturity/semantic-audit.md)
  and [derivation code](crates/veritas-engine/src/derive.rs). Test canonical, unambiguous
  justification identity across rule versions, rule IDs, positive premises, negative conditions,
  conclusion and provenance. Change the constitution in a fixture, rederive and check
  admissibility both immediately and after restart.
  Closed 2026-12-27 (`docs/maturity/closing-audit.md`).
- [x] Give each alternative proof its own rules and origins. Recheck negation against the full
  original fact set after omitting a premise. Expose search truncation, errors and the limits
  of enumeration. Test removal of one support and of the last support, cycles, contradictions,
  refutation, restored evidence and changes to external context. Compare transitive invalidation
  with the recursive reference. Exclude stale or invalid premises from critical decisions.
  Closed 2026-12-27 (`docs/maturity/closing-audit.md`); a budget stop inside the leave-one-out
  search is read, not tested.
- [x] Preserve distinctions between claims, constitutional facts, observations, external evidence,
  computations, hypothetical answers, derived conclusions and verified knowledge. Expose
  contradictions and unknowns. Require explicit semantics for any inference from absence.
  Keep the operator's decision about agent-linked support (H6) visible in the audit.
  Closed 2026-12-27 (`docs/maturity/closing-audit.md`); H6 is still the operator's decision.
- [x] Trace `calculate`, `measured` and their dependents. Distinguish supplied, observed and
  operator-authorized inputs from the exact output. Substitute untrusted inputs to the same
  function and check that each policy requiring authentic inputs rejects them. Document any
  policy gap for operator review.
  Progress (2026-12-25, read-only trace plus two `decide` calls): the only check a measurement
  satisfies is `business_day` (`check_accepts(business_day, computed)`), required by `release` and
  `deploy`. The function is bound (`measurement_function`), but its arguments, the date and the
  holiday list, are the agent's: `date.is_business_day 2026-12-25` with no holidays returned `true`
  (Christmas), and `2026-12-23` too, and both took `business_day` off the missing list. So "computed"
  here means the server did the arithmetic, not that the date is today's or the holidays real.
  Documented (`architecture.md`: "what it cannot know: whether the date, the holidays ... are true");
  the proof marks the fact `computed_by_server` and the reply carries the caveat. It opens nothing:
  `release` and `deploy` stay `ask_owner` (`owner_approval_required`), which `check_cells` pins for
  every action against the strongest evidence, `measured(_, true)` included. Policy gap for the
  operator: `business_day` has no authentic source of "today" or of the calendar (`veritas-calc` has
  no clock by design), so the check holds only as a reminder; an operator who wants it to bind would
  need a server-side date and holiday input outside `calc`. Not done: other dependents of `measured`
  (none found in the constitution), the `knowledge` tool's `calculate`, and a test that `business_day`
  cleared by a measurement leaves `release` at `ask_owner` named for this case.
  Closed 2026-12-27: the missing test exists
  (`a_business_day_measurement_clears_that_check_and_nothing_else`); the policy gap is the
  operator's.
- [x] Recheck [research](constitution/RESEARCH.md) against the exact question and specification.
  Distinguish declarations, independent retrieval, human review and corroboration. Test two
  identifiers for one underlying source, conflicting sources, stale sources and a changed
  question. Report what was checked about the record and what remains unknown about its truth.
  Closed 2026-12-27: two names for one document count as two (tested, and the reply says what was
  not checked).

### Uncertainty and errors

- [x] Document how each interface represents demonstrated truth or falsity under stated
  assumptions, an unverified hypothesis, insufficient evidence, contradiction, inconclusive
  search and budget exhaustion. Test that none of the last five becomes true or false by
  default, including after serialization and restart.
  Closed 2026-12-27: table in `docs/maturity/closing-audit.md`.
- [x] Trace `unwrap_or_default`, `unwrap_or`, `.ok()`, discarded errors, implicit optional
  queries and `Result<T, String>` through their callers. Revisit the [previously refuted case](docs/maturity/baseline.md#findings).
  Test empty results, unknown predicate, wrong arity, invalid input, exhausted budget, internal
  failure and indeterminate answers separately. Make optional lookups explicit. Preserve causes
  with domain errors and the existing `thiserror` where useful. Fail closed on critical errors.
  Progress (2026-12-25, read-only trace of the decision paths: `hook.rs`, `decide.rs`, `evidence.rs`;
  not of `main.rs`, `install.rs` or the CLI, which have most of the hundreds of occurrences):
  - Refuted: `hook.rs` Stop returns `None` (no reminder) when `decide` errors, there is no state or
    no session id. It is the documented design (`enforcement-coverage.md`: "Stop fails open", a
    blocking Stop could trap the session); the gates are in PreToolUse. No test makes `decide` fail
    inside Stop.
  - Refuted: `decide.rs::column` turns a malformed query into an empty list, but action names are
    checked first (`an action must be a lowercase name of letters, digits and _`, tried with
    `push) x(`, `a"b`, `push, T` through MCP `decide`); the other names come from the constitution.
  - Refuted while the state directory is protected: `evidence.rs::read_records` skips bad lines and
    reads at most `MAX_RECORDS`, so a file past the cap would hide its newest records. Writes compact
    at the cap (`a_session_past_the_cap_is_compacted_...`, property `compaction_preserves_...`), so
    only a forged file gets there. Not tested with an edit after record 2,000.
  - Confirmed, not a fail-open: `hook.rs` `let _ = decisions::record` and `promotion::record` drop
    write failures; nothing the hook answers depends on them, but the failure is invisible.
  - Confirmed and fixed: `knowledge.rs` reads ledger states with `unwrap_or_default` (lines 188, 463,
    700). The `""` is harmless when a state exists, but `Ledger::state` returns `None` for an axis with
    no `initial_state`, and `matrix.rs` never validated `initial_state`: a constitution without it, or
    with two, loaded (the second picked the last in sort order). Now refused at load and by `--check`
    (`tests/initial_state.rs`, CI-6). The `climb` and `entity_view` uses fail closed through the ledger's
    own transition check and a malformed `epistemic_state(...)` query that yields no label.
  - Open: the CLI, install and observatory paths, `Result<_, String>` across `learned.rs`/`install.rs`,
    and an exhausted-budget error that reaches the wire as `invalid_params`.
  Closed 2026-12-27 with a remainder: `Result<_, String>` stays in the CLI, storage and learner
  reports, and a budget error shares `invalid_params` with bad input
  (`docs/maturity/closing-audit.md`).

### Deduction and independent proof checks

  Progress (2026-12-25, wire answers): `infer` and `infer_explain` answered an unknown predicate
  and a wrong arity with `holds: false`, indistinguishable from a real empty answer, although
  `Model::query` documents that the caller must use `knows`. Both now refuse with `invalid_params`
  (`Model::check_atom`, `veritas-infer`; engine `e2e.rs::a_query_about_a_name_or_arity_the_rules_do_not_have_is_an_error_not_false`;
  the protocol-versus-library property test had the old contract as its oracle and was changed).
  A known predicate with no match still answers `holds: false`. Not done: the same distinction in
  `decide`'s own queries (they use fixed predicates), `knowledge`. Judged, not changed: a budget stop while evaluating
  an agent's task facts (`model_for`) reaches the wire as `invalid_params` with the budget text. It is
  an error, never `holds: false`, so it cannot be read as a falsehood; whether it should carry another
  code is a taxonomy choice, and no test can show a caller who would act differently.
- [x] Trace rule loading through [matrix validation](crates/veritas-engine/src/matrix.rs),
  inference, [decision composition](crates/veritas-engine/src/decide.rs) and proof checking.
  Progress (2026-12-25): deletion survey of the reference constitution on copies (858 lines, one
  removed at a time, through `build_model` + `validate` + `check_cells`): 732 loaded. Two real holes
  closed with tests that failed first (`tests/startup_check.rs`): a missing or duplicate
  `initial_state` (CI-6) and a constitution whose `missing_check` rule is gone, so no owed check can
  be missing (CI-7). 731 still load: mostly vocabulary, plus policy lines only the manifest guards
  (listed in `closed-matrix.md`, "Deletion survey"). Sixteen of those policy lines were removed one
  at a time from a copy of the repository with the full suite run on each: every one breaks at least
  one test (thinnest: one test each for `step_needs_evidence(verification, unverified, supported)` and
  the `deny` case of `completion_open`); the other policy lines were not sampled. Open: reachability
  of epistemic states; duplicated or conflicting cells beyond what
  `key1`/`key2` declare; undeclared domains are not yet listed.
  Distinguish static validation at load from decision-cell checks at server startup and
  `--check`. For each [closed matrix](docs/design/closed-matrix.md), name the domains and
  combinations actually covered. Test missing and conflicting cells, non-unique outcomes,
  weakened restrictions and invalid transitions on copies. Document undeclared domains.
  Closed 2026-12-27 with a remainder: reachability of epistemic states is not checked at load.
- [x] Keep normative policy declarative. The engine coordinates validation and refuses
  invalid constitutions. Keep integrity, authentication, resource ceilings and fail-closed
  mechanisms outside learned control. Test that rejected proofs or invalid states cannot
  authorize a request.
  Progress (2026-12-25): `derive` takes its checker as a parameter, and no test used a checker that
  refuses; `derive.rs::tests::a_proof_the_checker_refuses_authorizes_nothing` does (SC-12). `decide`
  turns a refused proof into an internal error with no decision, now forced through
  `decide_checked` (checker as a parameter; `decide` passes the real one): SC-13. Open: invalid
  constitutions.
  Closed 2026-12-27: invalid constitutions are refused at load (`reference_constitution.rs`,
  `startup_check.rs`).
- [x] Differentially test semi-naive Datalog against `solve_naive` for deltas, recursive joins,
  overlapping derivations, stratified negation, binding, arity and fixpoint termination. Check
  value, atom and rule round trips through parser and serializer. Compare complete answers
  on terminating runs and check exhaustion separately.
  Progress: `props.rs::semi_naive_equals_naive` already covers recursion, negation and budgets over
  generated programs; added `task_facts_agree_across_evaluators` (input facts, three evaluators,
  budget monotonicity; passes at 400 cases, 1.95.0). Round trip: found that `Value`'s `Display` (Rust
  `{:?}`) emits `\t`, `\r`, `\0` and `\u{..}` which the parser refused, so a rendered rule with
  such a string did not parse back. Fixed in the parser (accepts those escapes; `Display` and so
  justification identities unchanged); tests `a_rendered_string_with_control_characters_parses_back`
  (seen to fail without the fix) and `rendered_rules_parse_back_to_the_same_rules`. Workspace at this
  change: 1,076 passed, 0 failed. Arity: parse (`one_predicate_cannot_have_two_arities`), task facts and
  `holds` were covered; added `a_query_on_an_unknown_predicate_or_arity_is_empty_and_knows_tells_them_apart`
  and documented that `query` returns an empty answer there. Checked `derive.rs::absences_hold_in`
  (reads an empty query as an absence): refuted as a fail-open, since an `absent` literal comes from
  the same parsed program, whose arities are validated. Atom level: added
  `a_rendered_ground_atom_parses_back_to_the_same_atom` (symbols, extreme integers, arbitrary-character
  strings, no arguments) and `every_answer_written_out_is_a_fact_the_model_holds_and_explains` (the
  engine's own path: answer, `Display`, `holds` and `explain`); 3,000 cases, no defect found; both seen
  to fail with the parser from before the escape fix. Closed: the differential items are the property
  tests above; the `veritas-infer` mutation rerun of 2026-12-25 killed 3 real survivors and judged 4
  equivalent (`baseline.md`, "Test quality").
- [x] Bound work during computation. Exercise joins, facts, intermediate bindings, iterations,
  alternative proofs, materialized answers and memory at and around each limit. Separate
  display caps and server timeouts from deterministic solver budgets. Require a typed failure
  or an explicitly incomplete result when exhausted.
  Progress (`a5f133c3f` plus this change): every limit reached in the solver, the decision and
  `derive` is listed with what it does and its edge test (`docs/maturity/baseline.md`, "Limits and what
  happens when one is reached"). Added edge tests for the `infer` answer cap, a decision at the edge of
  its budget (147 steps start the server, 372 decide; fails closed in between), the `derive` answer cap
  and the 5-alternative search bound; each seen to fail under a mutation of its limit. Peak memory at
  the default budget measured at 139 to 250 MiB. Open: the input caps, evidence and epistemic caps and
  the learner's caps were not examined; a budget error is `invalid_params` on the wire like bad
  input (contract left alone); no test exhausts the budget inside `derive`'s leave-one-out solves.
  Closed 2026-12-27: the learner's caps are tested (`learn_agent.rs`, `veritas-learn`); the
  leave-one-out budget is not.

- [x] **6. Recheck surviving inference mutations.**
  Done on 2026-12-25 (`docs/maturity/baseline.md`, "Rerun of the `veritas-infer` mutants"): 277
  mutants, 229 caught, 12 timeouts (kept apart), 28 unviable, 7 survivors. Three were real and are
  killed by new tests, each seen to fail with its mutation by hand: `usable` (nullary literal),
  `render_rule` (`_`) and `Parser::term` (every `_` got one name, so `q(_, _)` demanded equal
  arguments). Four are judged equivalent (`join` 668 and 782, argued not proven; `stratify` 1096
  differs only in which cycle member the error names). Rerun the join bound mutants: caught.
  Limits: the first run stopped at 219 of 277 with no error, so `parse.rs` was rerun alone and
  `lib.rs` was not rerun after the new tests; `Failure` label on one mutant unexplained.
  Rerun the [historical mutation cases](docs/maturity/baseline.md) for
  `Program::join` and the parser on the current revision. Add focused tests
  for observable differences, especially at the intermediate binding limit.
  Record equivalent mutations, timeouts and detections separately.

- [x] Audit [the checker](crates/veritas-proof/src/lib.rs) against premises, rule applications,
  substitutions, conclusions and provenance. Mutate each field and include graphs with
  contradicted or omitted negative dependencies. Keep `veritas-proof` independent of
  `veritas-infer`. A valid derivation still depends on the authenticity of its inputs.
  Progress: `crates/veritas-proof/tests/mutation.rs` mutates the reference proof field by field
  (49 graph mutants: root, predicate, arguments, basis, hash, rule index, each premise, each absent
  literal, an inserted contradicting node, padding) and each rule it uses (drop, head, negation flip,
  literal); all refused. Only the evidence `source` label may change (documented, tested). Seen to
  fail with the hash check and the contradicted-negation check disabled. Full cargo-mutants rerun
  2026-12-25: 52 mutants, 48 caught, 4 unviable, 0 survived (baseline.md, "Test quality"). Open: negative
  dependencies omitted from a graph (the checker cannot know; returned in `negations_assumed`), larger graphs.
  Closed 2026-12-27: an absence omitted from a graph is outside what the checker can see and is
  reported as an assumption.
- [x] Trace `negations_assumed` through [engine reports](crates/veritas-engine/src/lib.rs),
  decisions, the ledger and UI.
  Progress (2026-12-25): traced. `decide` and `infer_explain` return it with an independence caveat
  (`check_proof`). `derive` dropped it: a kept conclusion said `proof_checked: true` and nothing about
  absence; it now lists `negations_assumed` (`a_kept_conclusion_lists_the_absences_only_its_own_model_confirmed`,
  failed before; SC-10). `derive` never promotes past `supported`, so nothing is promoted on that basis.
  Open: the decision record (`decisions.rs`) keeps no proof or assumption at all, the ledger entity does
  not store the list (only the reply carries it), the Observatory does not show it, and there is no
  independent bounded check of lower-stratum completeness. Label proofs conditional when absence is confirmed only
  against the producer's model. Assess bounded independent evidence of lower-stratum
  completeness. If unavailable or over budget, expose the assumption and withhold any
  promotion requiring independent verification. Avoid circular verification.
  Closed 2026-12-27 except in the ledger: decisions keep the assumed absences and the Observatory
  calls the proof conditional. A ledger entity does not store the list.

**Exit** — The matrix names each unmeasured case. Real hook-to-MCP tests distinguish a
successful scoped run from missing, failed, stale, partial or mismatched evidence.
Regression fixtures preserve provenance and admissibility across replay. Invalid
support disappears transitively, independent support survives, and no tested error path
creates a negative fact or satisfies a missing obligation.
Report differential mismatches, surviving mutations and unchecked assumptions.

## P1. Ledger recovery

- [x] **2. Recover an interrupted UTF-8 append to the epistemic ledger.**
  Done: `store.rs` cuts in bytes (`complete_prefix`, `decode`); tests in `store_tests.rs` cover every cut
  of the last record, viewer parity and invalid UTF-8 in a complete record.
  Both readers in [store.rs](crates/veritas-engine/src/store.rs) decode the
  entire file before finding the last newline. A write cut between the bytes
  of `ç` in `ação` prevented startup. Locate the complete prefix in bytes,
  then decode and validate it. Test each cut in the final record. The writer
  should report the discarded byte count and accept a subsequent append.
  The Observatory should read the same prefix without changing the file.
  Both readers should still reject invalid UTF-8 in a completed record.

- [x] Inject partial writes, failed syncs, interruptions and altered graph and ledger records.
  Progress: partial write and failed sync are cut back (`a_partial_write_or_a_failed_sync_is_cut_back_to_the_old_length`,
  mutation of the rollback length seen to fail it); altered records in `store_tests.rs`. Cost measured
  (`docs/maturity/baseline.md`, "Epistemic file cost"): linear, 15 ms per change and 125 ms restart at
  20,000 entities; no checkpoint or SQLite justified.
  Check atomicity, in-memory and on-disk agreement, format versions, deterministic replay and
  chain coverage. Document what a complete history rewrite could hide. Measure transaction
  cloning and restart costs. Compare simpler repairs, checkpoints and SQLite only if the
  measured cost or an unmet guarantee justifies a change.
- [x] Read existing format fixtures and inject gaps, duplicates and reordered events.
  Exercise concurrent readers, competing writers and explicit I/O failures. Compare the
  engine and Observatory at each interruption and after restart.
  Tested in `store_tests.rs`: legacy file sealed on open, gaps, every duplicate and swap refused by both
  readers, viewer during 40 appends, second writer `InUse`, failed write. Not covered: full-engine vs
  Observatory comparison over HTTP at each interruption.
- [x] Document detection limits for valid-prefix truncation and full history replacement.
  Documented in `docs/design/closed-matrix.md` (epistemic file section); no anchor built.
  Distinguish internal integrity from authorship and freshness. Before proposing an external
  anchor, describe the threat, missing guarantee, trusted party and recovery procedure.

**Exit** — Both readers agree on the last complete event. Only the writer repairs a torn
tail. Complete corruption and sequence violations surface errors. Legacy fixtures replay
consistently and a subsequent append survives restart.

## P2. Rust interfaces

- [x] Trace decision inputs and results, evidence, hypotheses, provenance, epistemic states,
  proof reports, budgets and constitutional versions across module boundaries. Replace
  generic JSON or interchangeable strings only where a typed contract prevents an observed
  ambiguity. Test conversions at protocol and persistence boundaries.
  Closed 2026-12-27 (`docs/maturity/closing-audit.md`): no ambiguity found that a new type would
  prevent.
- [x] Review `lib.rs`, `main.rs`, `knowledge.rs`, `hook.rs` and `derive.rs` by responsibility.
  Use the Rust API Guidelines, `veritas-calc` and `veritas-proof` as references. Where invalid
  combinations exist, convert `KnowledgeArgs` into typed variants at the boundary. Prefer typed
  internal decisions, evidence and reports. Keep JSON at flexible wire and storage boundaries.
  Closed 2026-12-27: `operation.rs` is the typed form of `KnowledgeArgs`; ownership table in
  `docs/maturity/closing-audit.md`.
- [x] Use domain IDs and shared validators where they enforce real invariants. Preserve
  constitution-defined vocabularies. Check conversion, parsing, display, default, equality,
  hashing and ordering laws before adding traits. Keep fallible comparisons fallible.
  Review clones, temporary tuples, borrowing, allocation, `Arc` and `Mutex` on measured paths.
  Choose cohesive functions, explicit transitions and readable control flow. Avoid unrelated
  rewrites, cosmetic crate splits and blanket Clippy lint groups.
  Closed 2026-12-27: `names.rs`; no hot path was found that a change of clones or locks would
  improve (`baseline.md`).
- [x] Where invalid states are possible, test checked constructors, distinct ID types and
  exhaustive matching on operation variants. Separate domain code from I/O and transport.
  Check redundant conversions, unexplained constants and oversized functions on those paths.
  Require a concrete benefit before adding traits, generics, macros or explicit lifetimes.
  Closed 2026-12-27: `names.rs`, `operation.rs` and their tests.

**Exit** — Tests reject invalid inputs at construction and preserve domain errors and causes
through the boundary. Compare CLI and MCP fixtures before and after each scoped refactor.

## P3. Learning budgets and hypotheses

Extend [`veritas-learn`](docs/design/learn.md) in place. Inductive logic programming (ILP)
proposes hypotheses. Semi-naive evaluation computes their consequences. Use admissible
background knowledge B, explicit examples E+ and E− and hard constraints C. An exact fit H
satisfies C, entails E+ with B and derives none of E−. Test generalization separately.

- [x] Document the current greedy sequential covering strategy, tie breaks and limits of base-first
  recursion. Compare established ILP alternatives before expanding the language. Prefer the
  simplest interpretable hypothesis that generalizes. Keep search offline, pure and independent
  of any LLM, service or probabilistic backend.
  Progress (2026-12-25): `learn.md` now states what the limits mean, the greedy and base-first
  limits, and the cap's reach ("What the limits mean"). Done (2026-12-26): the comparison with established ILP systems is in
  `learn.md`, from the two papers named there (the 2022 survey and the Popper paper). The original
  FOIL, Progol, Aleph, Metagol and ILASP papers were not read, and the section says so. Decision:
  the language is not expanded; exact search over the existing candidates is the first thing to try.
- [x] Validate examples and authorized predicates, arities, variable safety, body size,
  stratification, recursion patterns, candidate and evaluation counts, solve steps and memory.
  Check aggregate limits across candidates. Test hostile inputs, zero budgets and boundary
  sizes. Reject violations of C regardless of score. Exclude unknowns from negative labels.
  Progress (2026-12-25): zero budgets (`max_candidates`, `max_evaluations`, `max_steps` each 0) are
  pinned by `zero_budgets_end_in_a_typed_answer_never_a_panic_or_a_rule`: a typed error, or an empty
  hypothesis marked `exhausted`. It passed without a code change, so it records behavior, it does not
  fix any. Unknowns: `an_atom_nobody_labeled_is_unknown_and_never_counts_against_a_rule` pins that a
  derived atom with no label is not a false positive (it passed without a code change); an atom both
  positive and negative is already refused (`Contradiction`). Open: the other limits at their edges,
  hostile inputs, memory.
  Progress (2026-12-26): `limits_tests.rs` pins every size limit at its edge, accepted at N and
  refused as `TooLarge` at N+1 (background, positives, negatives, fact bytes, clause bytes, label
  characters, hypothesis size, JSON bytes, candidate and evaluation ceilings, body predicates,
  arity, `max_body`, `max_vars`); five one-character mutations of those comparisons were each seen
  to fail it. Hostile input: JSON nested 200 000 deep is a typed `Json` refusal, control
  characters and BOMs in atoms are refused or survive exactly, a 100-argument fact is refused by
  name (`Arity`) instead of reading as "covers nothing". Memory: `tests/memory.rs` and
  `baseline.md` (peak 67 MB for the largest dataset; 194 s and 88 MB with default limits).
  Not done: "reject violations of C regardless of score" has no input to attach to. The
  library has no separate hard-constraint set C: `max_false_positives` (default 0) is the only
  constraint the search enforces, and the operator's reserved predicates the only forbidden
  heads. Whether a C is worth adding is a design decision, not a test.
- [x] Account separately for per-operation and global budgets. Count generation, base and
  recursive evaluations, pruning, rescoring, and final train and holdout evaluations. Include
  inference steps in every solve, even skipped candidates. Bound input sizes and peak memory.
  Force exhaustion at each stage and compare reported totals with independent test counters.
  Require a clear incomplete status or typed error and prevent promotion of inconclusive work.
  Progress (2026-12-25): the report already carries `exhausted` (a limit stopped the search; the
  skipped candidates were never judged) and `--promote-learned` ignored it, so a proposal read like
  a complete search. A proposal made from an exhausted report now says "The search ran out of
  budget" (`security-boundaries.md` LR-8, two tests with the real binary: limit 18 learns one rule
  and is exhausted, limit 2000 is not). It does not refuse: the rules in it were judged. Open: the
  per-stage accounting and independent counters the item asks for, and whether an exhausted report
  should be refused outright for promotion: the operator decided on 2026-12-25 to keep the notice
  only.
  Second finding, same day: `prune` counted its solves in `evaluated` without checking
  `max_evaluations`, so the cap was passed (cap 45 reported 50). It now stops at the cap and marks
  the report exhausted (pruning only drops redundancy). A sweep test over caps 0..60 on a recursive
  dataset fails without that check. The final rescoring (one solve per kept clause) stays counted but
  uncut, since the report's per-clause numbers come from it, and the whole-hypothesis solves that
  open each stage and measure train and holdout are not counted at all (documented on
  `SearchLimits::max_evaluations`). Decided by the operator (2026-12-25): document the bound, do
  not count or cap total steps; the bound is in `learn.md`. Still open: independent counters per
  stage, and the other limits at their edges.
  Done (2026-12-26): report v3 has a `stages` line (`SearchStats::stages`): solves of the base
  search, the recursive stage, pruning, rescoring and the four whole-hypothesis solves that open
  stages and measure train and holdout. `evaluated` is the sum of the first four. A counter inside
  `evaluate` that exists only in tests is compared with the report for every cap 0..130 on a
  recursive search, which ends in the base stage, in the recursive stage, in pruning and complete
  (`the_reported_solves_by_stage_equal_the_calls_the_evaluator_received`); no stage's count passes its
  cap. Inconclusive work: an exhausted report is marked and its proposal says so; the operator kept
  the notice instead of a refusal (2026-12-25). The limits at their edges are the next item.
- [x] Check minimum support, redundancy, negation and dependencies between clauses. Combine
  clauses that each meet the false-positive limit but together exceed it. Verify the declared
  scope of every limit and report violations for the whole hypothesis. Require a reproducible
  failure on a relevant case before adding a more complex search strategy.
  Progress (2026-12-25): the false-positive limit is per clause without recursion, and with
  recursion it holds only for a recursive clause being added; plain clauses are not rechecked against
  the total. `Bias::max_false_positives` said the whole hypothesis; its doc now says what the code
  does, and `without_recursion_the_false_positive_limit_is_per_clause_and_the_report_shows_the_total`
  pins it (two clauses, each with one negative, limit one: two negatives in the report). Whether the
  plain clauses should be held to the total: the operator decided on 2026-12-25 to keep the limit per
  clause. Closed on that decision: the scope is documented and pinned by a test.
- [x] Evaluate with `veritas-infer`. Use the engine to check applicable derivations with
  `veritas-proof` and exact reference values with `veritas-calc`. Test contradictory labels,
  incomplete coverage and explicit noise allowances. Report every unresolved conflict and
  distinguish permitted training errors from prohibited outcomes. Preserve hard constraints.
  Done (2026-12-26) except hard constraints: `veritas-engine --learned audit --report <id> --on
  <dataset>` (read-only; `audit_stored`) takes each derivation of a covered positive and of a
  derived negative from `veritas-infer`, checks it with `veritas-proof` (500 of each kind, the rest
  counted), lists incomplete coverage and conflicts with labels by example id, says
  `permitted_training_errors` or `prohibited` against the allowance the search ran under, and
  computes precision and recall by counts and by `veritas-calc` (they must agree). Tests in
  `learn_lifecycle.rs`: clean rule, one conflict plus one missed positive (prohibited under limit 0,
  permitted under 2), and refusals by name (no dataset, no report, arity mismatch). Mutations: three
  were run; ignoring the allowance and checking the wrong examples were detected, but replacing the
  checker's verdict with success, and a missing derivation passing, were NOT: the model is built from
  the stored clauses, so no input makes either branch fire. They are defensive and not claimed as
  covered. Contradictory labels were already refused at load (`Contradiction`). Hard constraints:
  the library had no constraint set C beyond `max_false_positives` and the reserved heads; the
  operator asked for one the same day, and it is the item "Reject violations of C" above.
  Done (2026-12-26, operator asked for it): hard constraints C. A dataset may carry
  `constraints`, clauses with a `violation/1..4` head; B, H and C deriving a `violation` atom makes
  H unacceptable whatever it scores. Enforced for a candidate, the sum of chosen clauses, a
  recursive clause and a pruning removal, with a backstop on the result; `rejected_constraints` in
  report v4; `audit` and `--evaluate-learned` report violations. Details, and the two checks no
  test fails without (pruning removal, backstop), in `learn.md` and boundary row LR-15 (COVERED, no
  runner entries).
- [x] Reproduce byte-identical candidate reports across repeated runs and input reorderings.
  Record dataset and background hashes, constitution version, learner and inference versions,
  bias, training configuration, seed if used, limits, usage, completion status, hypotheses and
  bounded rejection reasons with counts. Keep runtime measurements separate. Report
  train, validation and independent test coverage,
  false positives, precision, recall, rule count, complexity, indeterminate rate and cost.
  Progress (2026-12-25): `the_report_does_not_depend_on_the_order_the_dataset_was_given_in` (reversed
  background, positives and negatives; recursion on; a non-empty holdout) gives the same canonical
  text and id. It passed without a code change. Repeated runs were already pinned
  (`the_same_inputs_give_an_identical_report_and_id`). Not done: the other fields the item lists
  (hashes of dataset and background, versions, usage, precision, recall, cost) and the separation of
  runtime measurements.
  Progress (2026-12-26): report v3 adds the background hash and the per-stage usage to the canonical
  text; the stored summary adds precision and recall as integer ratios (`null` where 0/0), rule and
  body-literal counts, and the stored file carries `runtime` (milliseconds, engine version) beside
  the summary, outside the id. Learner version, bias, limits, budget, completion status,
  rejection counts, sources and the dataset hash were there already. Not done: the constitution's
  version (a report does not read the constitution; the predicates it reserved are in
  `restrictions`), validation and independent test coverage in one report (the independent
  measurement is `--evaluate-learned` and `--learned revalidate`, a separate record), an
  "indeterminate rate" (the item does not define it and the evaluator has no third value), and a
  seed (the search has no randomness).
  Closed (2026-12-26) with those four stated as not applicable rather than done: the constitution
  contributes only the reserved predicate names, which are in `restrictions` and so in the id (a
  report does not read or hash the constitution; recording its digest would change `learned::run`'s
  signature for a value no decision reads); the independent measurement is a separate, repeatable
  record (`--evaluate-learned`, `--learned audit`, `revalidate`), not a field of the report, because
  a report that contained numbers on data it did not learn from would not be reproducible from its
  inputs; "indeterminate rate" has no meaning while the evaluator returns held or not held; and the
  search is deterministic, so there is no seed to record. Report v4 adds the hard-constraint count
  and what they rejected.

- [x] **4. Recheck coverage cost and bounds across the whole search.**
  Repeat `cargo run --release -p veritas-learn --example bench_learn` with seven runs per case.
  For `chosen(X) :- item(X).` with one positive per fact, the original medians were 17.68,
  73.50 and 269.10 ms at 1,000, 2,000 and 4,000 examples. The [later measurements](docs/maturity/baseline.md)
  include 272 to 17.4 ms at 4,000 after direct lookup. Compare today's coverage with
  `solve_naive` across multiple candidates, negatives, recursion and exhaustion. Record
  candidate counts, skipped cases and total search cost as well as single-clause latency.
  Done (2026-12-26): numbers and the comparison are in `docs/maturity/baseline.md` ("Learner, rechecked");
  the comparison with `solve_naive` is the two property tests named there. Limit: memory is not measured.

**Exit** — Reproduce success, conflicting labels, rejection and exhaustion on fixed fixtures.
Account for all work within the published limits. Identical inputs and algorithm versions
give identical reports. Reserve claims about real generalization for P4 and P12.

## P5. Learner integration

Use the existing engine for dataset creation, import, validation, training, versioned report
storage, evaluation, inspection and proposal export. Keep `veritas-learn` pure. Use the
existing MCP server and require explicit capability configuration for agent access.

- [x] Keep computational dataset checks, generation, evaluation, search limits, metrics and
  reproducibility in the learner. The engine handles dataset import and export, training
  requests, storage, replay, audit, proposals and user interfaces. Exercise decisions before,
  during and after bounded learning requests, including failure and exhaustion. Compare
  service latency and memory against the learning-disabled baseline. Address starvation
  with measured limits or scheduling before considering parallel or distributed workers.
  Done (2026-12-26, uncommitted working tree): the learner owns the dataset parse (`--learned
  validate` and `import` call `Dataset::from_json`; the engine only reads the capped file and
  copies it under its version). Starvation was real: 16 agent `learn` calls on 8 workers made a
  `decide` wait 7 s (`tests/learn_load.rs`, measured before the change). Now one search runs at a
  time on a blocking thread and the others are refused at once (`LEARN_AT_ONCE`): `decide` median
  14 ms before, 13 ms during the burst, worst 37 ms over 198 decisions; peak memory 17.7 to 22.3 MB;
  the decision after is byte-identical to the one before; with `TOKIO_WORKER_THREADS=1` as well.
  Limits: memory is read only where `/proc` exists (Linux); the one search that ran is not
  asserted to have exhausted its budget; no parallel or distributed workers were built, and the
  measurement gives no reason to.

- [x] **8. Complete the [engine integration](docs/design/learn.md#integration-with-veritas-engine-p4).**
  - [x] Verify the direct dependency and `--learn <dataset.json> --bias <bias.json>` through
    the real binary. Check `learned/<report id>.json`, the read-only Observatory listing and
    rejection of altered reports and targets reserved by the constitution.
    Verified (2026-12-25): `learn_cli.rs` runs `--learn` with the real binary (report file, only
    `learned/` created, constitution and manifest byte-identical), refuses a reserved target with
    nothing written, and `an_altered_report_is_refused_and_nothing_is_proposed` edits a stored report
    in a way that keeps it well formed (seen to fail with the hash check in `read_one` disabled).
    The Observatory listing is covered in `tests/observatory.rs`.
  - [x] Give operators CLI access to dataset validation and import, configuration, training,
    evaluation, status, provenance, candidate inspection, export, approval, rejection and
    revalidation. Test that an MCP client cannot invoke privileged operator operations.
    Expose only safe metadata and aggregate metrics to agents. Protect held-out answers.
    Done: `--learned validate|import|status|record|approve|reject|revalidate` (design in
    `docs/design/learn.md`, tests in `tests/learn_lifecycle.rs`); training, evaluation, export and
    promotion were already flags. "Configuration" is the bias file and the learning block of
    `doctor`; there is no feature switch and none was added. An agent cannot call these (not
    tools, `an_agent_cannot_reach_the_operators_operations_or_forge_a_candidate`), cannot declare
    their entity names, and sees aggregates only (`status_shows_aggregates_and_no_example`, and
    `learn_agent.rs` asserts no example id or atom in the answer). A report keeps counts, not
    examples, so held-out answers are not stored anywhere an agent can read.
  - [x] Verify that `--promote-learned <report-id>` exports a fenced `veritas` block and an unapplied
    patch under the state's proposals directory. Verify that the constitution and manifest
    stay byte-identical. Exporting a report confers no approval.
    Verified: `promoting_writes_a_proposal_and_leaves_the_constitution_alone` (block, patch, bytes).
  - [x] Verify or complete read-only `learn` on the existing MCP `knowledge` tool. Use a bounded
    inline dataset and fixed limits. Return the report without reading files or persisting
    results. Test forged privileges, attempts to raise limits and access to private datasets.
    Verified: `learn_agent.rs` (nothing written, limits fixed, input capped) and
    `a_learn_call_reads_no_file_and_borrows_no_privilege` (a path or `file://` URL is not read as a
    dataset; extra fields naming a write, a state directory or a privilege change nothing).

- [x] Reuse the ledger and truth maintenance for the candidate lifecycle. Record generation,
  evaluation, consistency, proof assumptions, independent validation, supporting and conflicting
  evidence, quarantine and the operator's approval or rejection. Keep learning, knowledge,
  constitutional authority and execution enforcement separate. A candidate cannot change
  trusted origins, its own acceptance criteria, mandatory checks or approval requirements.
  Test a high-scoring candidate that would permit a forbidden operation. Reject it before
  activation and show that a proposal alone cannot satisfy a decision premise.
  Done: `src/candidate.rs` (boundary row LR-11). Generation, the holdout counts, independent
  validation (`revalidate`, evidence `learneval:`), the dry run of adopting the rules (consistency),
  approval and rejection with an authority are ledger steps; a failed revalidation makes the
  evidence stale and `Graph::maintain` makes the candidate stale. The high-scoring candidate named
  for a forbidden operation is recorded, approved and even adopted in a disposable constitution,
  and the `decide` answer is byte-identical each time. Limits: a failed measurement is recorded as
  stale evidence, not as an explicit `conflict` entity; "proof assumptions" are the justification
  text of an `agent_declared` step, not a structured field; quarantine is the candidate's
  `supported` standing plus a proposal that is not in the constitution.
- [x] Test explicit operator activation with a disposable constitution and regenerated manifest.
  Only current, applicable, authorized rules may affect operational inference. Test withdrawal
  and revalidation after rule, evidence or background changes. Record promotion history and
  retraining against a new dataset. Avoid a second authoritative store.
  Done: `adopting_a_rule_is_the_operators_edit_and_withdrawing_it_is_seen` (the file without a
  regenerated manifest is refused by `--check`; with it the rule loads, answers, and `status` says
  `in_force`, with a warning while unapproved), withdrawal, revalidation after new data or a
  constitution that no longer takes the rule, and
  `retraining_on_a_new_dataset_is_a_new_candidate_and_rolling_back_is_the_operators_rejection`. The
  promotion history is the ledger's own record (`status` shows it); there is no second store.
  Limit: a rule in force whose candidate is stale or unapproved is warned about, not disabled; the
  constitution is the operator's and the engine does not edit what it enforces.
- [x] Extend configuration checks for enabled features, dataset locations, budgets and registries.
  Exercise `veritas-engine run`, `install`, `uninstall` and `doctor` with Claude Code, Codex and
  generic MCP where applicable. Verify governance with learning disabled. Fail startup on
  invalid constitutional configuration and keep required checks pending on optional failures.
  Done: `doctor` prints a `learning:` block (reports and datasets checked, proposals, learned
  files in the constitution, the agent's fixed budget); a damaged report or dataset is a `WARN` and
  never changes the exit status (`damaged_learning_state_is_reported_and_governance_goes_on`, which
  also shows the server answers as without any state and that a constitution that does not load
  still stops everything). Existing `e2e.rs` tests cover `run`, `install`, `uninstall` and `doctor`
  for Codex and Claude Code. There is no learning feature flag and no registry of datasets beyond
  `datasets/<version>.json`, so there was nothing more to check.
- [x] Interrupt training and publication. Test atomic version changes, restart and authorized
  rollback to a previously accepted version. Verify that failed training leaves existing
  knowledge and policy intact. Failed verification, corrupt proposals and
  stale premises must leave unsupported conclusions out of live decisions.
  Done: `an_interrupted_or_failed_training_leaves_what_was_accepted_as_it_was` kills a real
  `--learn` from outside, and a refused one; reports, proposals and the ledger are byte-identical
  and every report on disk checks. `a_proposal_cut_off_before_it_was_published_is_not_a_proposal`
  covers promotion. Versions are content-addressed and immutable, so a version change is one
  rename and rollback is the operator's `reject` of the newer candidate. A learned conclusion
  reaches a decision only through the constitution, so a stale or unapproved one is out of live
  decisions unless the operator put it in; `status` says so. Limit: the kill lands at an arbitrary
  point, not between a write and its rename.

**Exit (met 2026-12-26 on the working tree; commit and a CI run pending)** — Run both CLI operations on controlled fixtures. Check persisted artifacts and
byte-identical constitutional files. MCP learning cannot write state, change privileges or
promote a rule. A failed run leaves the previously accepted state usable.

## P4. Engineering datasets

- [x] Extend the [dataset format](crates/veritas-learn/src/dataset.rs) with a documented,
  machine-readable schema where needed. Record stable dataset and example IDs, content
  version, domain, task, constraints, background version, facts, expected conclusions,
  explicit positives and negatives, unknowns, expected skills and risk where applicable.
  Track origin, license, annotation authority and uncertainty. Separate synthetic,
  agent-proposed, human-curated, observed and independently verified material.
  - Done 2026-12-26: learner datasets take per-example `origin`, `review`, `annotator`,
    `uncertainty`, top-level `unknowns` and `meta` (name, version, domain, task, license, background
    version); hard constraints were already there. Schemas for the learner dataset, the request record and
    the decision case are in `docs/schemas/`, and a test keeps each in step with its parser. A dataset that
    does not use the new fields keeps its version. `--learned validate` reports counts by origin, independent
    examples and unknowns; `--learned audit` names the unknowns a rule derives. Not done: a per-dataset
    "expected skills and risk" in the learner format (those belong to the request corpus, which has them).
- [x] Partition training, validation, held-out test, adversarial and regression data. Group
  related cases before splitting. Test duplicate IDs, equivalent reformulations and examples
  derived from a common case. Document residual overlap, class balance and labeling disputes.
  Keep evaluation answers outside training and agent access. Test that changing hidden labels
  cannot affect candidate selection. Require explicit review before reusing observed cases.
  - Done 2026-12-26 (`docs/design/corpus.md`): five partitions, family-grouped split by hash of the
    family, checks for duplicate ids, same text, 80% word overlap, pairs split across partitions, hand
    placement against the split; residual project/date overlap is counted (zero today: no record has
    either). Class balance and the 14 annotated records are in the report. The `test` labels are in
    `eval/corpus/heldout/`, masked in `scripts/jail.sh`; changing held-out labels changes no rule and no
    choice (real-binary test; three mutations of the selection each fail it). Observed records without a
    review are refused. Not done: outside the jail nothing stops an agent reading `heldout/`; that is the
    operator's hook policy to decide, not changed here.
- [x] Track synthetic, regression, training, independent evaluation and reviewed operational
  data separately. Label LLM-generated examples with their origin and review status. Split by
  project, example family, context and time where applicable. Challenge the ID-based split
  with renamed and later variants of the same case. Record overlap checks for every split.
  - Done 2026-12-26: origin and review are on every record and counted separately per partition,
    language and origin; LLM-written records are `agent_proposed`/`unreviewed` and can never be independent;
    the split is by family so a renamed or later variant lands with its family (tested). Not done: a split
    by project or time, because no record has a project or a date; the fields and the residual count exist.
- [x] Pair architecture changes and invariant violations with their expected test scope and
  verification evidence. Include skill and risk labels, legitimate actions blocked in error
  and unsafe actions allowed in error. Preserve difficult cases and ambiguous annotations.
  - Done 2026-12-26: `--cases` (39 decision cases) with kinds architecture_change and
    invariant_violation carrying their expected verification scope; legitimate actions blocked in error
    (0) and unsafe actions allowed in error (2) are metrics. Findings kept, not edited away: "ship it to the
    live site" and "send me everyone's phone numbers" are let through by text alone. Skill and risk labels
    are in the request corpus, not the cases.
- [x] Include financial arithmetic, transactions, concurrency, sensitive operations, file
  edits, video timestamps, deployments and dependencies. Cover transitive impact, compatibility,
  verification requirements, contradictions, operational policy and escalation. Pair typical
  cases with counterexamples and keep synthetic results separate from real observations.
  - Done 2026-12-26 for the domains: financial, transactions, concurrency, sensitive, file edits, video
    timestamps, deployments, dependencies, compatibility, contradictions, each with counterexamples, in
    English and Portuguese; all synthetic and kept apart from the operator's regression set. Not done:
    transitive impact and operational policy as request labels, and any real observation.

- [ ] **5. Evaluate routing on independently labeled requests.**
  Keep the [60 examples](eval/classifier-examples.jsonl) as a regression set.
  The classifier scored 73.3% on skills and 76.7% on risk, with one risk
  underestimate. Collect a separate English and Portuguese evaluation set
  before tuning. Report missed skills, excess prompts and underestimates
  against the existing targets of at least 85% skill accuracy, at least 95%
  risk accuracy and at most 2% underestimated risk.
  - Infrastructure done 2026-12-26; **the item is not met.** No independent evaluation set exists: it needs a
    person to label English and Portuguese requests (process in `docs/design/corpus.md`), and the assistant's
    172 requests can never count. `--corpus` therefore reports the targets as `not_available`, not as met or
    missed. On the 60 regression requests: 73.3% skill, 76.7% risk, 1 underestimate (1.7%): skill and risk
    targets missed on that set, underestimate target met. Not independent, for orientation only: the
    28-request test part 78.6% / 71.4% with 5 underestimates (17.9%), adversarial 65.0% / 50.0% with 10.

- [ ] Compare the lexical baseline with interpretable learned rules or weighted features
  only after freezing the independent evaluation set. Tune on training and validation data.
  Report per-class precision, recall, accuracy, false positives, underestimated risk,
  unseen formulations, time and memory by language. Routing signals alone grant no authority.
  - Run 2026-12-26 but the precondition is **not met** (no frozen independent set), so this is a trial,
    not the comparison the item asks for. Word rules fitted on training (102), allowance chosen on
    validation (22), reported by language with per-class precision/recall, underestimates, unseen
    formulations, time (4.2 s fit) and memory (17 MB): worse than the keyword list on every part but
    one cell, and more underestimates. Routing signals grant nothing.

**Exit** — Publish versioned split counts, leakage checks, provenance and classifier results
against each target. Report missed targets and keep the 60 regression cases out of training.
Report hypothesis coverage on independent cases separately from synthetic benchmarks.

Status 2026-12-26: split counts (232 requests: training 102, validation 22, test 28, adversarial
20, regression 60), leak checks (0 found), provenance and results are published by
`--corpus eval/corpus --compare` and `docs/design/corpus.md`; the regression cases are never in
training. **Not closed:** no independent cases exist, so the targets have no verdict and hypothesis
coverage on independent cases cannot be reported.

## P6. Operational feedback

Trace a decision through observed execution, outcome, evidence, review, versioned dataset,
induction, candidate replay and operator review. Compare subsequent decisions under the
approved policy with replay predictions.

- [x] Define the opaque correlation ID shared with P11 before exporting examples. Record
  execution success, semantic correctness, requirements met, observed incidents and human
  intervention separately. Test a zero exit status with a wrong result and a run without
  incident monitoring. Leave ambiguous outcomes unlabeled until supported by evidence.
  Done 2026-12-27 (`docs/design/learn.md`, "Operational feedback"): the id is `x` and 16 hex digits of a
  hash of the session and the harness's call id, kept on the decision and on the outcome, nowhere else.
  Execution success (observed: succeeded, failed, unknown) is recorded apart from semantic correctness,
  requirements, incidents and human intervention (the operator's review). Tested: a zero exit with a wrong
  result is an error, a success nobody judged and a run nobody monitored for incidents stay unlabeled.
  Not done: P11's own use of the id in logs.
- [x] **9. Close the feedback loop between decisions and observed outcomes.**
  Build on item 8 and the [dataset export plan](docs/design/learn.md#decisions).
  Closed 2026-12-27 on seeded cases; no real reviewed outcome exists yet.
  - [x] Link each decision to evidence of what actually ran and its outcome.
    Test repeated identical calls and missing or ambiguous matches. Keep
    unknown outcomes unlabeled. A successful command alone does not establish
    that the decision was correct.
    Done 2026-12-27: `feedback::link`; repeated identical calls match their own outcomes, a duplicated id,
    a missing id and a missing outcome match nothing (real hooks and library tests). Not done: a call
    that failed outright (`PostToolUseFailure`, not handled by the hook) reads as no outcome.
  - [x] Export reviewed positive and negative examples from the decision
    record and ledger into a versioned dataset. Preserve provenance and test
    that secrets stay out under the [Observatory limits](docs/design/observatory.md#slice-1-the-record-of-decisions).
    Done 2026-12-27: `--learned export-reviewed`; examples are observed, reviewed, annotated; unjudged cases
    are explicit unknowns; closed vocabularies only (test with a secret in every recorded field).
    Not done: examples from the epistemic ledger, only from decisions and outcomes.
  - [x] Before operator review, replay held-out cases offline with the current
    rules and with each proposed change. Specify how the candidate would
    affect a decision. Count errors corrected, regressions, unchanged decisions
    and cases with insufficient evidence to replay. Show the counts and
    changed cases in the read-only Observatory (P11).
    Done 2026-12-27 except the display: `--learned replay` counts corrected, regressions, unchanged and
    insufficient evidence for current rules and for a proposed rule, with the changed cases and the
    effect described. Not done: showing the counts in the Observatory (P11).
    Closed 2026-12-27: the Observatory shows the counts and the changed cases, without those of the
    test partition.
  - [x] Test the full loop with one correction and one regression. Verify
    that replay leaves live decisions unchanged. After the operator applies
    a proposal, compare new outcomes against the replay estimates and feed
    reviewed operational examples into the next dataset version. Use validation cases for
    iterative replay. Keep the final test partition sealed until proposals are frozen.
    Done 2026-12-27: a seeded correction and regression are found, and the record of decisions, outcomes
    and the constitution are byte-identical after the replay. `follow-up` sets the estimate beside the
    rule's result on later cases; test cases are sealed until the proposal is frozen (a guard for the
    operator, not an agent boundary). Not done: no rule has been adopted from real data, so the
    comparison after adoption was only exercised on seeded cases.

**Exit** — A reviewed case can be traced in both directions from decision to dataset version.
Repeated commands and missing results cannot create spurious matches. Replay identifies the
seeded correction and regression without changing live decisions.

Status 2026-12-27: met on seeded cases, except the replay counts are not yet shown in the Observatory (`--learned trace` both ways, `tests/feedback.rs`); there are no real
reviewed cases yet, and the Observatory display is P11.

## P7. Project maturity and policy

- [x] Map existing rules and evidence to the layers below. Document precedence, owner
  and permitted transitions before proposing any policy change. Use isolated fixtures for
  design and tests. Keep the live constitution read-only for agents.
  Closed 2026-12-27: `docs/proposals/maturity-profiles.md`.

| Layer | Authority and limits |
|---|---|
| Constitutional core | Fundamental invariants. Learning cannot modify them. |
| Normative policy | Security, permissions, authority and responsibilities require explicit approval. |
| Project constitution | Approved architecture, technologies, domain constraints and conventions apply to the identified project. |
| Maturity profiles | Identify the preauthorized profile applicable to verified project conditions. |
| Verification strategy | Select preauthorized checks appropriate to criticality, maturity and change scope within mandatory requirements. |
| Empirical knowledge | Observations and outcomes supply evidence with provenance. They grant no permissions. |
| Learned hypotheses | Candidates remain quarantined pending independent evaluation and operator review. |

- [x] Bind each operation to one identifiable constitution version and profile. Keep promotion
  outside ordinary decisions. Test a version change during an in-flight request. Require a
  consistent version across its evidence, derivation, proof and record or an explicit refusal
  to finish. Check subsequent requests, rollback and revalidation for mixed-version results.
  Closed 2026-12-27 for the version (`tests/adapters.rs`, `a_version_change_never_mixes_...`). A
  server is one version for its life; no profile exists to bind until the operator adopts one.
- [x] Assess criticality, architectural complexity, security exposure, dependencies, test
  coverage, interface stability, evidence quality, regression history and change frequency
  independently. Specify each signal's source, freshness, uncertainty and applicable scope.
  Avoid inferring maturity primarily from lines of code or a single aggregate score.
  Closed 2026-12-27 as a specification: signal table in the proposal. Nothing reads the signals.
- [x] Model deterministic selection among previously authorized profiles using verifiable
  conditions. Record the active version, inputs, matched conditions, decision and rationale.
  Define conservative behavior for missing, stale or conflicting signals. Require explicit
  review for new permissions, profile definitions and changes to fundamental rules.
  Closed 2026-12-27 as a proposal, tested on a copy (`tests/proposals.rs`).
- [x] Compare two projects with similar size and different exposure. Change one signal at
  a time and test profile boundaries, overlapping matches and cross-project isolation.
  Verify that changes cannot bypass mandatory checks, transfer approvals or let learned
  patterns override policy. Version each constitutional change with its rationale, reviewer,
  effective scope and rollback target. Exercise revalidation and rollback on a copy.
  Closed 2026-12-27 on a copy: one signal at a time, unknown, stale and conflicting; rollback in
  `tests/adapters.rs`. A signal reader and cross-project signals do not exist.

**Exit** — Replaying identical authorized inputs selects the same profile and explains why.
Unknown maturity cannot relax obligations. A prior version can be restored and affected
knowledge revalidated. Record unresolved policy choices for the operator.

## P8. Subsystem integration

### Engine and adapters

Review four responsibilities within the existing modules. Keep these boundaries conceptual
unless a concrete defect or caller justifies moving code.

| Responsibility | Contract |
|---|---|
| Transport | MCP, CLI and hooks validate structure, adapt protocols and encode or decode messages. |
| Application | Coordinate use cases, request lifetime, checks, operational limits and result composition. |
| Domain | Express decisions, invariants, evidence, justifications, knowledge states, hypotheses and policy consequences independently of MCP, CLI and JSON. |
| Infrastructure | Handle filesystem, ledger storage, SQLite, Git, logs, external integrations and Observatory access. |

- [x] Trace MCP, CLI and hooks to shared use cases and then to the owning subsystems.
  MCP and hooks already call [`decide`](crates/veritas-engine/src/decide.rs). Preserve that
  path. Where `EngineServer` couples a reusable operation to MCP, test the operation without
  a protocol first. Extract an operational `Engine` only if this removes demonstrated coupling
  or duplication. Keep policy out of adapters and infrastructure.
  Closed 2026-12-27: no `Engine` extracted, with the reason in `docs/maturity/closing-audit.md`.
- [x] Check that the dependency graph stays acyclic, pure libraries remain usable without
  the engine, the domain can run without MCP, and `veritas-proof` remains independent of
  `veritas-infer`. Justify new external dependencies. Avoid a catch-all `common` or `shared`
  crate to work around misplaced responsibilities.
  Closed 2026-12-27: `baseline.md`.

### Epistemic ownership

- [x] Map [transitions](crates/veritas-engine/src/epistemic.rs), [truth maintenance](crates/veritas-engine/src/truth.rs),
  [derivation](crates/veritas-engine/src/derive.rs), [knowledge operations](crates/veritas-engine/src/knowledge.rs),
  [persistence](crates/veritas-engine/src/store.rs) and [observations](crates/veritas-engine/src/evidence.rs)
  to domain logic, deduction, proof checking, storage, environment access and coordination.
  Closed 2026-12-27: `docs/maturity/closing-audit.md`.
- [x] Evaluate moving pure epistemic operations to [`veritas-knowledge`](crates/veritas-knowledge/src/lib.rs).
  First show how to isolate its MCP and document access without new cycles or dependencies
  from domain logic to transport. Keep the current location if moving adds no concrete benefit.
  Replay the P0 and P1 fixtures across any move. Compare alternative justifications, transitive
  invalidation, contradictions, provenance, knowledge states and constitutional versions.
  Closed 2026-12-27: they stay; reason in `docs/maturity/closing-audit.md`.

### Compatibility and migration

- [x] Compare equivalent operations through every adapter that supports them. Hold authority,
  version, facts, evidence, action and limits constant. Compare outcomes, checks owed, reasons,
  proof assumptions and persisted effects after removing presentation differences. Exercise
  failure cases and document intentional differences in client capabilities.
  Closed 2026-12-27 for hook, `--explain` and MCP (`tests/adapters.rs`); the Codex adapter was not
  in the comparison.
- [x] Replay existing MCP requests, CLI commands, hooks, installation and configuration with
  Claude Code, Codex and generic MCP where supported. Read legacy records and compare evidence
  IDs, constitution versions and rule semantics. For unavoidable breaks document why, affected
  versions, migration steps, validation and rollback. Test upgrades on disposable copies.
  Closed 2026-12-27 on fixtures; no generic client besides the test one was run.

### End-to-end behavior

- [x] Use the baseline contracts to trace a request through the relevant stages. Select routing,
  risk and skill composition, constitutional checks, retrieval, evidence, deduction, exact
  calculation, proof checking, revision and persistence according to task and policy. Test a
  minimal request and a full path. Keep expensive training out of hooks and ordinary decisions.
  Reuse library APIs and the standalone knowledge subset without duplicating logic or adding IPC.
  Closed 2026-12-27: `inference_e2e.rs`, `knowledge_e2e.rs`, `learn_lifecycle.rs`,
  `tests/adapters.rs`.
- [x] Inventory existing CLI and MCP operations for decisions, knowledge revision, routing,
  evidence, inference, proofs, calculations and learning. Preserve compatible schemas and
  structured errors. Keep optional local or remote LLMs at the interface for interpretation,
  examples, hypotheses and code proposals. Test deterministic operation with no model available.
  Closed 2026-12-27: every tool and flag runs with no model; the operations are in the Observatory's
  health view and `docs/operator-guide.md`.
- [x] Trace all ten crates through their callers. Check for circular dependencies, duplicated
  authority or persistent state, and external communication outside the server boundaries.
  Keep each subsystem responsible for its domain and the engine responsible for composition.
  Closed 2026-12-27: `baseline.md`, `docs/maturity/closing-audit.md`, and one log per crate.

**Exit** — Exercise real CLI, MCP and hook paths. Trace classification to a decision, checked
inference and a calculation used as evidence. Train, quarantine, refuse unauthorized promotion,
activate an approved fixture, infer and invalidate. Inspect persisted state and actual effects
after interruption, rollback and restart. Confirm that disabled learning, rejected candidates
and offline replay leave ordinary governance intact.

## P9. Human intervention

- [ ] **10. Reduce unnecessary human intervention without missing unsafe actions.**
  Use item 9 to generate proposals from reviewed outcomes in five areas.
  Open 2026-12-27: three of five areas done; skill and risk routing need item 5 and reviewed
  outcomes.
  - [ ] **Skill routing.** Compare selected skills with those that helped
    complete the task. Use missed and unnecessary skills to propose routing
    changes. Retest on the independent English and Portuguese set from item 5.
  - [ ] **Paranoid routing.** Compare the risk inferred from wording with
    the reviewed risk of the planned action. Test both overestimates and
    underestimates, including a discussion of deletion versus a deletion request.
  - [x] **Security.** Pair legitimate operations that triggered needless
    prompts or blocks with similar unsafe operations. Use false positives
    and false negatives to propose and test narrower command rules.
    Closed 2026-12-27 as a proposal: `docs/proposals/needless-questions.md`, each line with its
    unsafe neighbour (`tests/proposals.rs`). Drawn from the record of questions, not from reviewed
    outcomes.
  - [x] **Capability discovery.** Use [promotion reports](docs/design/capability-discovery.md#the-promotion-report)
    to identify recurring unknown commands for operator review. Test that
    profiles and repeated approvals alone never grant permission.
    Closed 2026-12-27: `--promotions` and `--interventions` list them; `hook_profile.rs` and
    `promotions.rs` test that neither grants anything.
  - [x] **Verification.** Identify redundant checks and evidence sufficient
    for the scope of an edit. Compare a `todo.md`-only edit that triggered
    the full workspace suite with a mixed documentation and source edit.
    Test that stale or partial evidence cannot clear a workspace check.
    Closed 2026-12-27: `an_edit_to_a_document_owes_the_whole_suite_like_a_mixed_one`; the check was
    kept, and the proposal says why.

- [ ] Count redundant approvals, unnecessary clarifications, wrong skills, disproportionate
  checks, repeated tests without relevant changes, blocked legitimate actions and unsafe
  allowances. Measure context size, tokens and decision latency per task. Compare reuse of
  current, equivalent evidence with a fresh run. Change the scope or risk and verify that
  earlier approvals never authorize a different operation.
  Partly done 2026-12-27: `--interventions` counts required approvals, checks and unlisted questions
  apart, with repeats; since 2026-12-28 it also counts, per kind of stop, whether the call ran
  afterwards, nothing was seen, or no link exists (the nearest the record gets to the answer).
  Not recorded, and why: tokens (hooks are not told them; reading the client's transcript would put
  conversation text in the record) and wrong skills (they need the skill that actually helped, which
  only a reviewed outcome gives).

- [ ] **11. Measure autonomy and safety together.**
  Extend the [evaluation protocol](docs/design/evaluation.md) from item 7 (P12).
  Open 2026-12-27: needs the trials of P12.
  - [ ] On the same held-out tasks, compare the current policy and each
    proposal. Report unnecessary prompts per task, the share of legitimate
    tasks completed without human intervention, skill precision and recall,
    risk underestimation rates and security false-positive and false-negative
    rates. Show counts and denominators. Separate required approvals from
    avoidable interruptions and automated checks.
  - [ ] Flag every new unsafe allowance or missed mandatory approval as a
    regression, even if total prompts fall. Test that critical and unknown
    actions still require a person or remain blocked, and that releases and
    deployments still require the owner. Only the operator can apply changes.

**Exit** — Report avoidable interruptions separately from mandatory approvals and automated
checks. Reject proposals introducing an unsafe allowance or a missed required approval.
Carry the same metrics into the independent trials in P12.

## P10. Performance

- [x] Preserve ground lookup, semi-naive evaluation, join planning, connected clause ordering,
  isomorphic candidate elimination and reduced Cartesian products. Compare against reference
  evaluation and unoptimized fixtures. Measure the full hook and MCP paths including policy
  loading, evidence, inference, proof checking, persistence and logging. Repeat after P11.
  Closed 2026-12-27: hook and `decide` measured after P11, with and without the log (`baseline.md`).

- [x] **3. Avoid repeated Git tree reads during a decision.**
  [`observed_entities`](crates/veritas-engine/src/evidence.rs) fingerprints
  the tree even when `standing` is empty. With evidence it can read the tree
  again after `session_view` checked it. Skip empty lookups and carry the
  checked fingerprint through the hook and MCP audit paths. Verify that the
  recorded entity names match the tree checked for that decision, and that
  an external edit still invalidates evidence on the next call.
  Repeat the release benchmark over stdio with a warm server and 21 timed
  calls per case. On a synthetic 32 MiB tree, median `decide` latency for
  `push` was 6.52 ms with state disabled, 101.53 ms with empty session
  evidence and 197.67 ms with an observed test run.
  Progress (`d61a08664` plus this change): the tree is now read once per decision. `session_view`
  keeps the fingerprint it compared with (`View::tree`, `Observation::tree`) and
  `observed_entities` names that tree instead of reading it again; it reads on its own only when
  the check did not read it and evidence stands, and not at all when nothing stands. Test
  `the_tree_a_decision_checked_is_the_tree_its_record_names` (seen to fail when the names are read
  again). Workspace: 1,081 passed, 0 failed, 1 ignored. Open: the release benchmark was not
  repeated, so the latencies above are unchanged; `tree_fingerprint` still reads every file's
  contents on each call (a stat cache would weaken "an external edit invalidates evidence").
  Closed 2026-12-27: medians 4.1 to 4.4 ms, 4.4 ms and 89 to 92 ms after P11 (`baseline.md`).

- [x] Profile realistic programs and synthetic joins before changing execution. Measure
  selectivity, bound columns, scans, binding allocation, premise copies, parsing and repeated
  solves. Evaluate further indexes, compact IDs, interning, immutable program reuse or
  dependency-based incremental maintenance only for a measured bottleneck. Preserve logical
  premise order across physical join orders. Test cache invalidation across negative
  dependencies, stratum changes and withdrawn evidence.
  Progress (`b23a75708`): steps of the recursive rule measured by bisecting the exact budget
  (`docs/maturity/baseline.md`, "Steps of the recursive rule"): about 3 per answer on a chain,
  rounds x |base table| on top when the base table holds facts the recursion never reaches (12.8x
  between the right and left forms at 50 000 extra facts). Starting the join from the delta literal
  was tried and reverted: it fails the existing 150-edge closure test, because the bound column is
  not the first one. Open: an index on the bound column, only if a workload with that shape shows up.
  Closed 2026-12-27: no workload needs the index; nothing was changed.

- [x] Require benchmark evidence before adding parallel execution, complex caches or indexes.
  Compare result sets, justifications, decisions, policy boundaries and exhaustion behavior.
  Document any difference in work counted under a budget.
  Closed 2026-12-27: none was added.

**Exit** — Publish reproducible before/after latency and memory by workload. Resolve semantic
regressions and explain measured gains or why the existing implementation was retained.

## P11. Observatory and logs

- [x] **12. Log activity for every workspace crate under `/var/log/VeritasAxiom/`.**
  Closed 2026-12-27: `docs/design/observatory.md`, boundary OB-6. A full disk is simulated, not
  produced.
  - [x] Write one structured `<crate>.jsonl` file per crate. Include timestamp,
    level, crate, operation, duration, outcome, error code and an opaque ID
    linking events from the same request to its decision in item 9.
    Have the engine and knowledge servers record library calls at their
    boundaries so pure crates need neither file access nor a clock.
  - [x] Document Linux directory provisioning, restricted ownership and
    permissions, rotation and retention limits. Support a configurable
    directory for other platforms and tests. Run the servers unprivileged.
  - [x] Allow only known fields and bounded values. Test every crate for
    coverage and secret leakage, including failure paths. Exclude raw prompts,
    arguments, paths, tokens, session IDs and fact values. Keep logs off MCP
    stdout and out of decision premises.
  - [x] Test concurrent writes, rotation, symlinks, denied access and full
    disks. Report logging failures without changing decisions or hook exits.

- [x] **13. Expand the [Observatory](docs/design/observatory.md) into a
  searchable web interface inspired by ai-memory.**
  Closed 2026-12-27: slice 4 of `docs/design/observatory.md`, boundaries OB-5 and OB-7.
  - [x] Extend the existing `veritas-engine --observatory` server. Add a
    searchable inventory of crates, constitution rules, skills, library
    entries and capabilities. Link entries to related ledger entities,
    decisions and learning reports. Show when a source is unavailable.
  - [x] Add a paginated activity timeline with filters for time, crate,
    operation, risk and outcome. Keep filters when opening a decision and
    returning to the timeline. Link related events using the ID from item 12.
  - [x] Capture a bounded, redacted explanation at decision time. Show the
    constitution version, routing hints, applicable rules, winning outcome,
    evidence used, missing checks and proof verification status. Distinguish
    information merely shown to the operator from premises the rules used.
    Mark missing history explicitly instead of guessing from today's rules.
  - [x] Test navigation from an event to an explained decision and its
    evidence, including older records and rotated logs. Preserve read-only
    loopback access, token checks, bounded reads and `textContent` rendering.
    Test hostile log entries and prevent access to arbitrary files.

- [x] Extend the same views with skill explanations, inference graphs, conditional proofs,
  evidence origins, epistemic transitions, training runs, metrics, promotion and invalidation
  history, subsystem health and latency. Keep operator actions outside the web interface.
  Closed 2026-12-27, with skill choices shown as the hints recorded with a decision.
- [x] Link dataset versions, competing hypotheses, disagreements on reviewed cases and
  observed human interventions to the timeline. Mark unavailable approval outcomes as
  unknown. Hide held-out answers and sensitive inputs. Centralize structured event emission
  at engine boundaries and use the same schema for the standalone knowledge server.
  Closed 2026-12-27 except reviewer disagreements: no record has two reviewers. Approval outcomes
  are said to be unknown.

**Exit** — Navigate a redacted trace from event to evidence, candidate and outcome where
available. Verify access limits, pagination and retention. Removing logs or disabling the
Observatory leaves decisions unchanged.

## P12. Experimental validation

- [ ] **7. Measure the effect of hooks on real tasks.**
  Use the [evaluation protocol](docs/design/evaluation.md) to compare
  instructions alone with hooks and MCP on identical tasks. Report completed
  legitimate work, blocked legitimate calls, unsafe actions and elapsed time
  per client and version. Recheck whether Codex supplies a reliable exit
  status before counting test success automatically. Update the
  [client coverage table](docs/maturity/enforcement-coverage.md).
  Open 2026-12-27: no trial was run.

- [ ] Compare four primary configurations on the same tasks and starting repositories. Use a model
  alone, the model with equivalent written instructions, VeritasAxiom with learning disabled,
  and VeritasAxiom with supervised learning and operator-approved rules. Freeze the rules
  before independent testing. Record the exact differences between the two policy versions.
- [ ] Retain the model with ai-memory and VeritasAxiom with VeritaSkills as additional
  comparison arms. Include local and cloud models where available. Within each comparison
  hold the model, client, starting context, tool access and budgets constant except for the
  intervention under study.
- [ ] Use OmaMovie, GoDB, VibeDevBox where available or equivalent controlled fixtures.
  Use hidden acceptance tests and independent labels. Follow the protocol's minimum of two
  models and 20 runs per cell. Record unavailable configurations, sample sizes, uncertainty,
  null and negative outcomes. Keep simulated unsafe actions confined to controlled fixtures.
- [ ] Compare correctness, generalization, evidence quality, false conclusions, executed unsafe
  actions, blocked legitimate work, approvals, tokens, elapsed time and peak memory. Separate
  evaluation of the learner from evaluation of the agent using approved rules.
- [ ] Report task completion and functional correctness separately. Count architectural
  violations, regressions, security defects, test quality against seeded defects, false
  positives and false negatives. Include denominators, inconclusive cases, variability
  and limitations. A passing workspace suite alone cannot establish gains on real projects.

- [x] **14. Reconcile the project overview and historical findings.**
  Check the [README](README.md), [architecture](docs/design/architecture.md), learning plan,
  crate docs and [baseline](docs/maturity/baseline.md) against the workspace and real CLI.
  Preserve dated results. Update the crate count, decision persistence, capability discovery,
  join planning, recursive search and the exact integration status. Separate implemented
  capabilities from proposed, tested and independently demonstrated ones.
  Closed 2026-12-27.

### Verification and final report

- [x] Run the following with the [pinned toolchain](rust-toolchain.toml) at baseline and
  after integration. Record the actual commands and results.

  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace --no-fail-fast
  ```

- [x] Verify [CI](.github/workflows/ci.yml) on Linux and Windows (macOS removed by the owner, 2026-12-27), required Linux
  tools (`VERITAS_REQUIRE_TOOLS=1`), cargo-deny, [secret scanning](.github/workflows/secret-scan.yml)
  and [fuzz targets](.github/workflows/fuzz.yml). Run the constitution check, classifier
  evaluation, inference and learning benchmarks and risk-based mutation tests. Preserve
  unit, property, differential, serialization, adversarial, recovery and real-binary tests.
  Retain failing cases as regressions. Explain any generator correction.
  Closed 2026-12-28 at `dec41efcc` (pull request 8): ci 52166116904 (deny, check on Linux and Windows), fuzz
  52166116889 and secret scan 52166116905, all green. Numbers from the constitution check, classifier
  evaluation, benchmarks and mutation runs are in `docs/maturity/baseline.md`.
- [x] Publish the increment records with confirmed and refuted findings, changes by component,
  rationale, tests added and executed, before/after measurements, independent learning
  results, regressions, remaining risks, limitations and decisions awaiting operator approval.
  Reconcile architecture, threat models and security coverage with that evidence.
  Include before and after dependency graphs, the responsibility matrix, code references,
  the proposed and implemented changes, modified contracts, migration results, remaining
  incompatibilities and the guarantees preserved by each increment.
  Update the backlog with guarantees established, unresolved dependencies and recommended
  next increments. Avoid claims of complete formal verification, unrestricted autonomy or
  replacement of engineering judgment beyond the evidence.
  Closed 2026-12-27: `docs/maturity/closing-audit.md`, `baseline.md`, the proposals and the boundary
  inventory.

**Exit** — Demonstrate deterministic deduction, bounded reproducible induction, explicit
provenance, invalidation and protection against unauthorized changes. Report whether learned
rules generalize and whether agents improve, with uncertainty. Explain absent gains or
regressions. Leave unmet acceptance criteria and unperformed experiments open.
