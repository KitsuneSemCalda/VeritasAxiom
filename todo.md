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

- [ ] Start from `58aed16` or a later revision. Review the [README](README.md), this backlog
  and recent history. Classify discrepancies by impact, risk and dependencies. Check what
  has already shipped before opening corrective work.
- [ ] Read the [constitution](constitution/PRINCIPLES.md) and its matrices, [architecture](docs/design/architecture.md),
  [maturity reports](docs/maturity/), [security inventory](docs/security-boundaries.md),
  crate manifests, relevant sources and tests. Reconcile the [previous audit](docs/maturity/reconciliation-audit.md)
  with the current revision and local changes.
- [ ] For each crate below map public interfaces, actual dependencies, callers, owned data,
  trusted inputs, effects, failure behavior and tests. Trace one request through each
  supported entry point. Explain any capability intentionally outside the engine.
- [ ] Capture the workspace graph with `cargo metadata --format-version 1 --no-deps` and
  `cargo tree --workspace`. Distinguish runtime, build and test dependencies. Mark duplicate
  models, overlapping responsibilities, excessive imports and transport or storage details
  leaking into domain operations. Identify which duplicates are deliberate, especially the
  independent checker's representation of proofs.
  Progress: graph captured and checked against the dependency rules in `docs/maturity/baseline.md`
  ("Workspace graph"); duplicate models and imports checked (only the deliberate infer/proof copy);
  open: overlapping responsibilities, leaking transport or storage.
- [ ] Trace [`EngineServer`](crates/veritas-engine/src/lib.rs) from its tool router through
  `run_decide`, knowledge operations, shared state and error conversion. Compare the same
  operations in [hooks](crates/veritas-engine/src/hook.rs) and the [CLI](crates/veritas-engine/src/main.rs).
  Identify coordination that belongs there and domain decisions that could be tested
  independently. Capture representative requests, responses and persisted effects before
  changing a contract.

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

### Enforcement and evidence scope

- [ ] Trace the trust boundary at each handoff between model, MCP, hooks, engine, constitution,
  ledger, learner and operator. Distinguish requests, claims, observations, computations,
  inferences and permissions. Test that relabeling an agent claim cannot grant it observed
  status. Record client and environment prerequisites for each guarantee.
- [ ] Update the [coverage matrix](docs/maturity/enforcement-coverage.md) by harness, version,
  OS, operation and event. Exercise Claude Code and Codex approval, rejection, cancellation,
  missing forms, hook failures, session changes and resume. Separate intentional exceptions,
  unsupported operations and interception gaps. Record what a generic MCP client can enforce.
  Ask or block on unknown intercepted actions. Flag missing interception or unsupported
  semantics explicitly. Recheck the missing exit status on Codex 0.175.0 against each client tested.
- [ ] Trace write authority over the constitution, manifest, hook configuration, ledger,
  evidence, approved library, capability registry and candidate reports. Test the boundary
  between agent and operator on disposable copies. Identify protections requiring filesystem
  isolation beyond shell parsing. Keep [ai-jail](docs/design/ai-jail.md) optional and document
  residual exposure with and without it.
- [ ] Audit [shared evidence](docs/design/shared-evidence.md) against session, project, tree,
  constitution version, command and arguments, interpreter or toolchain, result and freshness.
  Test each mismatch independently. Keep required checks pending on unavailable fingerprints,
  unreadable or oversized trees and missing authoritative success signals. Command output
  alone cannot establish success. Keep sensitive context out of the activity log.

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

- [ ] Compare the [epistemic matrix](constitution/EPISTEMIC.md), [semantic audit](docs/maturity/semantic-audit.md)
  and [derivation code](crates/veritas-engine/src/derive.rs). Test canonical, unambiguous
  justification identity across rule versions, rule IDs, positive premises, negative conditions,
  conclusion and provenance. Change the constitution in a fixture, rederive and check
  admissibility both immediately and after restart.
- [ ] Give each alternative proof its own rules and origins. Recheck negation against the full
  original fact set after omitting a premise. Expose search truncation, errors and the limits
  of enumeration. Test removal of one support and of the last support, cycles, contradictions,
  refutation, restored evidence and changes to external context. Compare transitive invalidation
  with the recursive reference. Exclude stale or invalid premises from critical decisions.
- [ ] Preserve distinctions between claims, constitutional facts, observations, external evidence,
  computations, hypothetical answers, derived conclusions and verified knowledge. Expose
  contradictions and unknowns. Require explicit semantics for any inference from absence.
  Keep the operator's decision about agent-linked support (H6) visible in the audit.
- [ ] Trace `calculate`, `measured` and their dependents. Distinguish supplied, observed and
  operator-authorized inputs from the exact output. Substitute untrusted inputs to the same
  function and check that each policy requiring authentic inputs rejects them. Document any
  policy gap for operator review.
- [ ] Recheck [research](constitution/RESEARCH.md) against the exact question and specification.
  Distinguish declarations, independent retrieval, human review and corroboration. Test two
  identifiers for one underlying source, conflicting sources, stale sources and a changed
  question. Report what was checked about the record and what remains unknown about its truth.

### Uncertainty and errors

- [ ] Document how each interface represents demonstrated truth or falsity under stated
  assumptions, an unverified hypothesis, insufficient evidence, contradiction, inconclusive
  search and budget exhaustion. Test that none of the last five becomes true or false by
  default, including after serialization and restart.
- [ ] Trace `unwrap_or_default`, `unwrap_or`, `.ok()`, discarded errors, implicit optional
  queries and `Result<T, String>` through their callers. Revisit the [previously refuted case](docs/maturity/baseline.md#findings).
  Test empty results, unknown predicate, wrong arity, invalid input, exhausted budget, internal
  failure and indeterminate answers separately. Make optional lookups explicit. Preserve causes
  with domain errors and the existing `thiserror` where useful. Fail closed on critical errors.

### Deduction and independent proof checks

- [ ] Trace rule loading through [matrix validation](crates/veritas-engine/src/matrix.rs),
  inference, [decision composition](crates/veritas-engine/src/decide.rs) and proof checking.
  Distinguish static validation at load from decision-cell checks at server startup and
  `--check`. For each [closed matrix](docs/design/closed-matrix.md), name the domains and
  combinations actually covered. Test missing and conflicting cells, non-unique outcomes,
  weakened restrictions and invalid transitions on copies. Document undeclared domains.
- [ ] Keep normative policy declarative. The engine coordinates validation and refuses
  invalid constitutions. Keep integrity, authentication, resource ceilings and fail-closed
  mechanisms outside learned control. Test that rejected proofs or invalid states cannot
  authorize a request.
- [ ] Differentially test semi-naive Datalog against `solve_naive` for deltas, recursive joins,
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
  to fail with the parser from before the escape fix. Open: only the differential and mutation items
  below.
- [ ] Bound work during computation. Exercise joins, facts, intermediate bindings, iterations,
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

- [ ] **6. Recheck surviving inference mutations.**
  Rerun the [historical mutation cases](docs/maturity/baseline.md) for
  `Program::join` and the parser on the current revision. Add focused tests
  for observable differences, especially at the intermediate binding limit.
  Record equivalent mutations, timeouts and detections separately.

- [ ] Audit [the checker](crates/veritas-proof/src/lib.rs) against premises, rule applications,
  substitutions, conclusions and provenance. Mutate each field and include graphs with
  contradicted or omitted negative dependencies. Keep `veritas-proof` independent of
  `veritas-infer`. A valid derivation still depends on the authenticity of its inputs.
  Progress: `crates/veritas-proof/tests/mutation.rs` mutates the reference proof field by field
  (49 graph mutants: root, predicate, arguments, basis, hash, rule index, each premise, each absent
  literal, an inserted contradicting node, padding) and each rule it uses (drop, head, negation flip,
  literal); all refused. Only the evidence `source` label may change (documented, tested). Seen to
  fail with the hash check and the contradicted-negation check disabled. Open: negative dependencies
  omitted from a graph (the checker cannot know; returned in `negations_assumed`), larger graphs.
- [ ] Trace `negations_assumed` through [engine reports](crates/veritas-engine/src/lib.rs),
  decisions, the ledger and UI. Label proofs conditional when absence is confirmed only
  against the producer's model. Assess bounded independent evidence of lower-stratum
  completeness. If unavailable or over budget, expose the assumption and withhold any
  promotion requiring independent verification. Avoid circular verification.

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

- [ ] Trace decision inputs and results, evidence, hypotheses, provenance, epistemic states,
  proof reports, budgets and constitutional versions across module boundaries. Replace
  generic JSON or interchangeable strings only where a typed contract prevents an observed
  ambiguity. Test conversions at protocol and persistence boundaries.
- [ ] Review `lib.rs`, `main.rs`, `knowledge.rs`, `hook.rs` and `derive.rs` by responsibility.
  Use the Rust API Guidelines, `veritas-calc` and `veritas-proof` as references. Where invalid
  combinations exist, convert `KnowledgeArgs` into typed variants at the boundary. Prefer typed
  internal decisions, evidence and reports. Keep JSON at flexible wire and storage boundaries.
- [ ] Use domain IDs and shared validators where they enforce real invariants. Preserve
  constitution-defined vocabularies. Check conversion, parsing, display, default, equality,
  hashing and ordering laws before adding traits. Keep fallible comparisons fallible.
  Review clones, temporary tuples, borrowing, allocation, `Arc` and `Mutex` on measured paths.
  Choose cohesive functions, explicit transitions and readable control flow. Avoid unrelated
  rewrites, cosmetic crate splits and blanket Clippy lint groups.
- [ ] Where invalid states are possible, test checked constructors, distinct ID types and
  exhaustive matching on operation variants. Separate domain code from I/O and transport.
  Check redundant conversions, unexplained constants and oversized functions on those paths.
  Require a concrete benefit before adding traits, generics, macros or explicit lifetimes.

**Exit** — Tests reject invalid inputs at construction and preserve domain errors and causes
through the boundary. Compare CLI and MCP fixtures before and after each scoped refactor.

## P3. Learning budgets and hypotheses

Extend [`veritas-learn`](docs/design/learn.md) in place. Inductive logic programming (ILP)
proposes hypotheses. Semi-naive evaluation computes their consequences. Use admissible
background knowledge B, explicit examples E+ and E− and hard constraints C. An exact fit H
satisfies C, entails E+ with B and derives none of E−. Test generalization separately.

- [ ] Document the current greedy sequential covering strategy, tie breaks and limits of base-first
  recursion. Compare established ILP alternatives before expanding the language. Prefer the
  simplest interpretable hypothesis that generalizes. Keep search offline, pure and independent
  of any LLM, service or probabilistic backend.
- [ ] Validate examples and authorized predicates, arities, variable safety, body size,
  stratification, recursion patterns, candidate and evaluation counts, solve steps and memory.
  Check aggregate limits across candidates. Test hostile inputs, zero budgets and boundary
  sizes. Reject violations of C regardless of score. Exclude unknowns from negative labels.
- [ ] Account separately for per-operation and global budgets. Count generation, base and
  recursive evaluations, pruning, rescoring, and final train and holdout evaluations. Include
  inference steps in every solve, even skipped candidates. Bound input sizes and peak memory.
  Force exhaustion at each stage and compare reported totals with independent test counters.
  Require a clear incomplete status or typed error and prevent promotion of inconclusive work.
- [ ] Check minimum support, redundancy, negation and dependencies between clauses. Combine
  clauses that each meet the false-positive limit but together exceed it. Verify the declared
  scope of every limit and report violations for the whole hypothesis. Require a reproducible
  failure on a relevant case before adding a more complex search strategy.
- [ ] Evaluate with `veritas-infer`. Use the engine to check applicable derivations with
  `veritas-proof` and exact reference values with `veritas-calc`. Test contradictory labels,
  incomplete coverage and explicit noise allowances. Report every unresolved conflict and
  distinguish permitted training errors from prohibited outcomes. Preserve hard constraints.
- [ ] Reproduce byte-identical candidate reports across repeated runs and input reorderings.
  Record dataset and background hashes, constitution version, learner and inference versions,
  bias, training configuration, seed if used, limits, usage, completion status, hypotheses and
  bounded rejection reasons with counts. Keep runtime measurements separate. Report
  train, validation and independent test coverage,
  false positives, precision, recall, rule count, complexity, indeterminate rate and cost.

- [ ] **4. Recheck coverage cost and bounds across the whole search.**
  Repeat `cargo run --release -p veritas-learn --example bench_learn` with seven runs per case.
  For `chosen(X) :- item(X).` with one positive per fact, the original medians were 17.68,
  73.50 and 269.10 ms at 1,000, 2,000 and 4,000 examples. The [later measurements](docs/maturity/baseline.md)
  include 272 to 17.4 ms at 4,000 after direct lookup. Compare today's coverage with
  `solve_naive` across multiple candidates, negatives, recursion and exhaustion. Record
  candidate counts, skipped cases and total search cost as well as single-clause latency.

**Exit** — Reproduce success, conflicting labels, rejection and exhaustion on fixed fixtures.
Account for all work within the published limits. Identical inputs and algorithm versions
give identical reports. Reserve claims about real generalization for P4 and P12.

## P5. Learner integration

Use the existing engine for dataset creation, import, validation, training, versioned report
storage, evaluation, inspection and proposal export. Keep `veritas-learn` pure. Use the
existing MCP server and require explicit capability configuration for agent access.

- [ ] Keep computational dataset checks, generation, evaluation, search limits, metrics and
  reproducibility in the learner. The engine handles dataset import and export, training
  requests, storage, replay, audit, proposals and user interfaces. Exercise decisions before,
  during and after bounded learning requests, including failure and exhaustion. Compare
  service latency and memory against the learning-disabled baseline. Address starvation
  with measured limits or scheduling before considering parallel or distributed workers.

- [ ] **8. Complete the [engine integration](docs/design/learn.md#integration-with-veritas-engine-p4).**
  - [ ] Verify the direct dependency and `--learn <dataset.json> --bias <bias.json>` through
    the real binary. Check `learned/<report id>.json`, the read-only Observatory listing and
    rejection of altered reports and targets reserved by the constitution.
  - [ ] Give operators CLI access to dataset validation and import, configuration, training,
    evaluation, status, provenance, candidate inspection, export, approval, rejection and
    revalidation. Test that an MCP client cannot invoke privileged operator operations.
    Expose only safe metadata and aggregate metrics to agents. Protect held-out answers.
  - [ ] Verify that `--promote-learned <report-id>` exports a fenced `veritas` block and an unapplied
    patch under the state's proposals directory. Verify that the constitution and manifest
    stay byte-identical. Exporting a report confers no approval.
  - [ ] Verify or complete read-only `learn` on the existing MCP `knowledge` tool. Use a bounded
    inline dataset and fixed limits. Return the report without reading files or persisting
    results. Test forged privileges, attempts to raise limits and access to private datasets.

- [ ] Reuse the ledger and truth maintenance for the candidate lifecycle. Record generation,
  evaluation, consistency, proof assumptions, independent validation, supporting and conflicting
  evidence, quarantine and the operator's approval or rejection. Keep learning, knowledge,
  constitutional authority and execution enforcement separate. A candidate cannot change
  trusted origins, its own acceptance criteria, mandatory checks or approval requirements.
  Test a high-scoring candidate that would permit a forbidden operation. Reject it before
  activation and show that a proposal alone cannot satisfy a decision premise.
- [ ] Test explicit operator activation with a disposable constitution and regenerated manifest.
  Only current, applicable, authorized rules may affect operational inference. Test withdrawal
  and revalidation after rule, evidence or background changes. Record promotion history and
  retraining against a new dataset. Avoid a second authoritative store.
- [ ] Extend configuration checks for enabled features, dataset locations, budgets and registries.
  Exercise `veritas-engine run`, `install`, `uninstall` and `doctor` with Claude Code, Codex and
  generic MCP where applicable. Verify governance with learning disabled. Fail startup on
  invalid constitutional configuration and keep required checks pending on optional failures.
- [ ] Interrupt training and publication. Test atomic version changes, restart and authorized
  rollback to a previously accepted version. Verify that failed training leaves existing
  knowledge and policy intact. Failed verification, corrupt proposals and
  stale premises must leave unsupported conclusions out of live decisions.

**Exit** — Run both CLI operations on controlled fixtures. Check persisted artifacts and
byte-identical constitutional files. MCP learning cannot write state, change privileges or
promote a rule. A failed run leaves the previously accepted state usable.

## P4. Engineering datasets

- [ ] Extend the [dataset format](crates/veritas-learn/src/dataset.rs) with a documented,
  machine-readable schema where needed. Record stable dataset and example IDs, content
  version, domain, task, constraints, background version, facts, expected conclusions,
  explicit positives and negatives, unknowns, expected skills and risk where applicable.
  Track origin, license, annotation authority and uncertainty. Separate synthetic,
  agent-proposed, human-curated, observed and independently verified material.
- [ ] Partition training, validation, held-out test, adversarial and regression data. Group
  related cases before splitting. Test duplicate IDs, equivalent reformulations and examples
  derived from a common case. Document residual overlap, class balance and labeling disputes.
  Keep evaluation answers outside training and agent access. Test that changing hidden labels
  cannot affect candidate selection. Require explicit review before reusing observed cases.
- [ ] Track synthetic, regression, training, independent evaluation and reviewed operational
  data separately. Label LLM-generated examples with their origin and review status. Split by
  project, example family, context and time where applicable. Challenge the ID-based split
  with renamed and later variants of the same case. Record overlap checks for every split.
- [ ] Pair architecture changes and invariant violations with their expected test scope and
  verification evidence. Include skill and risk labels, legitimate actions blocked in error
  and unsafe actions allowed in error. Preserve difficult cases and ambiguous annotations.
- [ ] Include financial arithmetic, transactions, concurrency, sensitive operations, file
  edits, video timestamps, deployments and dependencies. Cover transitive impact, compatibility,
  verification requirements, contradictions, operational policy and escalation. Pair typical
  cases with counterexamples and keep synthetic results separate from real observations.

- [ ] **5. Evaluate routing on independently labeled requests.**
  Keep the [60 examples](eval/classifier-examples.jsonl) as a regression set.
  The classifier scored 73.3% on skills and 76.7% on risk, with one risk
  underestimate. Collect a separate English and Portuguese evaluation set
  before tuning. Report missed skills, excess prompts and underestimates
  against the existing targets of at least 85% skill accuracy, at least 95%
  risk accuracy and at most 2% underestimated risk.

- [ ] Compare the lexical baseline with interpretable learned rules or weighted features
  only after freezing the independent evaluation set. Tune on training and validation data.
  Report per-class precision, recall, accuracy, false positives, underestimated risk,
  unseen formulations, time and memory by language. Routing signals alone grant no authority.

**Exit** — Publish versioned split counts, leakage checks, provenance and classifier results
against each target. Report missed targets and keep the 60 regression cases out of training.
Report hypothesis coverage on independent cases separately from synthetic benchmarks.

## P6. Operational feedback

Trace a decision through observed execution, outcome, evidence, review, versioned dataset,
induction, candidate replay and operator review. Compare subsequent decisions under the
approved policy with replay predictions.

- [ ] Define the opaque correlation ID shared with P11 before exporting examples. Record
  execution success, semantic correctness, requirements met, observed incidents and human
  intervention separately. Test a zero exit status with a wrong result and a run without
  incident monitoring. Leave ambiguous outcomes unlabeled until supported by evidence.
- [ ] **9. Close the feedback loop between decisions and observed outcomes.**
  Build on item 8 and the [dataset export plan](docs/design/learn.md#decisions).
  - [ ] Link each decision to evidence of what actually ran and its outcome.
    Test repeated identical calls and missing or ambiguous matches. Keep
    unknown outcomes unlabeled. A successful command alone does not establish
    that the decision was correct.
  - [ ] Export reviewed positive and negative examples from the decision
    record and ledger into a versioned dataset. Preserve provenance and test
    that secrets stay out under the [Observatory limits](docs/design/observatory.md#slice-1-the-record-of-decisions).
  - [ ] Before operator review, replay held-out cases offline with the current
    rules and with each proposed change. Specify how the candidate would
    affect a decision. Count errors corrected, regressions, unchanged decisions
    and cases with insufficient evidence to replay. Show the counts and
    changed cases in the read-only Observatory (P11).
  - [ ] Test the full loop with one correction and one regression. Verify
    that replay leaves live decisions unchanged. After the operator applies
    a proposal, compare new outcomes against the replay estimates and feed
    reviewed operational examples into the next dataset version. Use validation cases for
    iterative replay. Keep the final test partition sealed until proposals are frozen.

**Exit** — A reviewed case can be traced in both directions from decision to dataset version.
Repeated commands and missing results cannot create spurious matches. Replay identifies the
seeded correction and regression without changing live decisions.

## P7. Project maturity and policy

- [ ] Map existing rules and evidence to the layers below. Document precedence, owner
  and permitted transitions before proposing any policy change. Use isolated fixtures for
  design and tests. Keep the live constitution read-only for agents.

| Layer | Authority and limits |
|---|---|
| Constitutional core | Fundamental invariants. Learning cannot modify them. |
| Normative policy | Security, permissions, authority and responsibilities require explicit approval. |
| Project constitution | Approved architecture, technologies, domain constraints and conventions apply to the identified project. |
| Maturity profiles | Identify the preauthorized profile applicable to verified project conditions. |
| Verification strategy | Select preauthorized checks appropriate to criticality, maturity and change scope within mandatory requirements. |
| Empirical knowledge | Observations and outcomes supply evidence with provenance. They grant no permissions. |
| Learned hypotheses | Candidates remain quarantined pending independent evaluation and operator review. |

- [ ] Bind each operation to one identifiable constitution version and profile. Keep promotion
  outside ordinary decisions. Test a version change during an in-flight request. Require a
  consistent version across its evidence, derivation, proof and record or an explicit refusal
  to finish. Check subsequent requests, rollback and revalidation for mixed-version results.
- [ ] Assess criticality, architectural complexity, security exposure, dependencies, test
  coverage, interface stability, evidence quality, regression history and change frequency
  independently. Specify each signal's source, freshness, uncertainty and applicable scope.
  Avoid inferring maturity primarily from lines of code or a single aggregate score.
- [ ] Model deterministic selection among previously authorized profiles using verifiable
  conditions. Record the active version, inputs, matched conditions, decision and rationale.
  Define conservative behavior for missing, stale or conflicting signals. Require explicit
  review for new permissions, profile definitions and changes to fundamental rules.
- [ ] Compare two projects with similar size and different exposure. Change one signal at
  a time and test profile boundaries, overlapping matches and cross-project isolation.
  Verify that changes cannot bypass mandatory checks, transfer approvals or let learned
  patterns override policy. Version each constitutional change with its rationale, reviewer,
  effective scope and rollback target. Exercise revalidation and rollback on a copy.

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

- [ ] Trace MCP, CLI and hooks to shared use cases and then to the owning subsystems.
  MCP and hooks already call [`decide`](crates/veritas-engine/src/decide.rs). Preserve that
  path. Where `EngineServer` couples a reusable operation to MCP, test the operation without
  a protocol first. Extract an operational `Engine` only if this removes demonstrated coupling
  or duplication. Keep policy out of adapters and infrastructure.
- [ ] Check that the dependency graph stays acyclic, pure libraries remain usable without
  the engine, the domain can run without MCP, and `veritas-proof` remains independent of
  `veritas-infer`. Justify new external dependencies. Avoid a catch-all `common` or `shared`
  crate to work around misplaced responsibilities.

### Epistemic ownership

- [ ] Map [transitions](crates/veritas-engine/src/epistemic.rs), [truth maintenance](crates/veritas-engine/src/truth.rs),
  [derivation](crates/veritas-engine/src/derive.rs), [knowledge operations](crates/veritas-engine/src/knowledge.rs),
  [persistence](crates/veritas-engine/src/store.rs) and [observations](crates/veritas-engine/src/evidence.rs)
  to domain logic, deduction, proof checking, storage, environment access and coordination.
- [ ] Evaluate moving pure epistemic operations to [`veritas-knowledge`](crates/veritas-knowledge/src/lib.rs).
  First show how to isolate its MCP and document access without new cycles or dependencies
  from domain logic to transport. Keep the current location if moving adds no concrete benefit.
  Replay the P0 and P1 fixtures across any move. Compare alternative justifications, transitive
  invalidation, contradictions, provenance, knowledge states and constitutional versions.

### Compatibility and migration

- [ ] Compare equivalent operations through every adapter that supports them. Hold authority,
  version, facts, evidence, action and limits constant. Compare outcomes, checks owed, reasons,
  proof assumptions and persisted effects after removing presentation differences. Exercise
  failure cases and document intentional differences in client capabilities.
- [ ] Replay existing MCP requests, CLI commands, hooks, installation and configuration with
  Claude Code, Codex and generic MCP where supported. Read legacy records and compare evidence
  IDs, constitution versions and rule semantics. For unavoidable breaks document why, affected
  versions, migration steps, validation and rollback. Test upgrades on disposable copies.

### End-to-end behavior

- [ ] Use the baseline contracts to trace a request through the relevant stages. Select routing,
  risk and skill composition, constitutional checks, retrieval, evidence, deduction, exact
  calculation, proof checking, revision and persistence according to task and policy. Test a
  minimal request and a full path. Keep expensive training out of hooks and ordinary decisions.
  Reuse library APIs and the standalone knowledge subset without duplicating logic or adding IPC.
- [ ] Inventory existing CLI and MCP operations for decisions, knowledge revision, routing,
  evidence, inference, proofs, calculations and learning. Preserve compatible schemas and
  structured errors. Keep optional local or remote LLMs at the interface for interpretation,
  examples, hypotheses and code proposals. Test deterministic operation with no model available.
- [ ] Trace all ten crates through their callers. Check for circular dependencies, duplicated
  authority or persistent state, and external communication outside the server boundaries.
  Keep each subsystem responsible for its domain and the engine responsible for composition.

**Exit** — Exercise real CLI, MCP and hook paths. Trace classification to a decision, checked
inference and a calculation used as evidence. Train, quarantine, refuse unauthorized promotion,
activate an approved fixture, infer and invalidate. Inspect persisted state and actual effects
after interruption, rollback and restart. Confirm that disabled learning, rejected candidates
and offline replay leave ordinary governance intact.

## P9. Human intervention

- [ ] **10. Reduce unnecessary human intervention without missing unsafe actions.**
  Use item 9 to generate proposals from reviewed outcomes in five areas.
  - [ ] **Skill routing.** Compare selected skills with those that helped
    complete the task. Use missed and unnecessary skills to propose routing
    changes. Retest on the independent English and Portuguese set from item 5.
  - [ ] **Paranoid routing.** Compare the risk inferred from wording with
    the reviewed risk of the planned action. Test both overestimates and
    underestimates, including a discussion of deletion versus a deletion request.
  - [ ] **Security.** Pair legitimate operations that triggered needless
    prompts or blocks with similar unsafe operations. Use false positives
    and false negatives to propose and test narrower command rules.
  - [ ] **Capability discovery.** Use [promotion reports](docs/design/capability-discovery.md#the-promotion-report)
    to identify recurring unknown commands for operator review. Test that
    profiles and repeated approvals alone never grant permission.
  - [ ] **Verification.** Identify redundant checks and evidence sufficient
    for the scope of an edit. Compare a `todo.md`-only edit that triggered
    the full workspace suite with a mixed documentation and source edit.
    Test that stale or partial evidence cannot clear a workspace check.

- [ ] Count redundant approvals, unnecessary clarifications, wrong skills, disproportionate
  checks, repeated tests without relevant changes, blocked legitimate actions and unsafe
  allowances. Measure context size, tokens and decision latency per task. Compare reuse of
  current, equivalent evidence with a fresh run. Change the scope or risk and verify that
  earlier approvals never authorize a different operation.

- [ ] **11. Measure autonomy and safety together.**
  Extend the [evaluation protocol](docs/design/evaluation.md) from item 7 (P12).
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

- [ ] Preserve ground lookup, semi-naive evaluation, join planning, connected clause ordering,
  isomorphic candidate elimination and reduced Cartesian products. Compare against reference
  evaluation and unoptimized fixtures. Measure the full hook and MCP paths including policy
  loading, evidence, inference, proof checking, persistence and logging. Repeat after P11.

- [ ] **3. Avoid repeated Git tree reads during a decision.**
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

- [ ] Profile realistic programs and synthetic joins before changing execution. Measure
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

- [ ] Require benchmark evidence before adding parallel execution, complex caches or indexes.
  Compare result sets, justifications, decisions, policy boundaries and exhaustion behavior.
  Document any difference in work counted under a budget.

**Exit** — Publish reproducible before/after latency and memory by workload. Resolve semantic
regressions and explain measured gains or why the existing implementation was retained.

## P11. Observatory and logs

- [ ] **12. Log activity for every workspace crate under `/var/log/VeritasAxiom/`.**
  - [ ] Write one structured `<crate>.jsonl` file per crate. Include timestamp,
    level, crate, operation, duration, outcome, error code and an opaque ID
    linking events from the same request to its decision in item 9.
    Have the engine and knowledge servers record library calls at their
    boundaries so pure crates need neither file access nor a clock.
  - [ ] Document Linux directory provisioning, restricted ownership and
    permissions, rotation and retention limits. Support a configurable
    directory for other platforms and tests. Run the servers unprivileged.
  - [ ] Allow only known fields and bounded values. Test every crate for
    coverage and secret leakage, including failure paths. Exclude raw prompts,
    arguments, paths, tokens, session IDs and fact values. Keep logs off MCP
    stdout and out of decision premises.
  - [ ] Test concurrent writes, rotation, symlinks, denied access and full
    disks. Report logging failures without changing decisions or hook exits.

- [ ] **13. Expand the [Observatory](docs/design/observatory.md) into a
  searchable web interface inspired by ai-memory.**
  - [ ] Extend the existing `veritas-engine --observatory` server. Add a
    searchable inventory of crates, constitution rules, skills, library
    entries and capabilities. Link entries to related ledger entities,
    decisions and learning reports. Show when a source is unavailable.
  - [ ] Add a paginated activity timeline with filters for time, crate,
    operation, risk and outcome. Keep filters when opening a decision and
    returning to the timeline. Link related events using the ID from item 12.
  - [ ] Capture a bounded, redacted explanation at decision time. Show the
    constitution version, routing hints, applicable rules, winning outcome,
    evidence used, missing checks and proof verification status. Distinguish
    information merely shown to the operator from premises the rules used.
    Mark missing history explicitly instead of guessing from today's rules.
  - [ ] Test navigation from an event to an explained decision and its
    evidence, including older records and rotated logs. Preserve read-only
    loopback access, token checks, bounded reads and `textContent` rendering.
    Test hostile log entries and prevent access to arbitrary files.

- [ ] Extend the same views with skill explanations, inference graphs, conditional proofs,
  evidence origins, epistemic transitions, training runs, metrics, promotion and invalidation
  history, subsystem health and latency. Keep operator actions outside the web interface.
- [ ] Link dataset versions, competing hypotheses, disagreements on reviewed cases and
  observed human interventions to the timeline. Mark unavailable approval outcomes as
  unknown. Hide held-out answers and sensitive inputs. Centralize structured event emission
  at engine boundaries and use the same schema for the standalone knowledge server.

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

- [ ] **14. Reconcile the project overview and historical findings.**
  Check the [README](README.md), [architecture](docs/design/architecture.md), learning plan,
  crate docs and [baseline](docs/maturity/baseline.md) against the workspace and real CLI.
  Preserve dated results. Update the crate count, decision persistence, capability discovery,
  join planning, recursive search and the exact integration status. Separate implemented
  capabilities from proposed, tested and independently demonstrated ones.

### Verification and final report

- [ ] Run the following with the [pinned toolchain](rust-toolchain.toml) at baseline and
  after integration. Record the actual commands and results.

  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace --no-fail-fast
  ```

- [ ] Verify [CI](.github/workflows/ci.yml) on Linux, macOS and Windows, required Linux
  tools (`VERITAS_REQUIRE_TOOLS=1`), cargo-deny, [secret scanning](.github/workflows/secret-scan.yml)
  and [fuzz targets](.github/workflows/fuzz.yml). Run the constitution check, classifier
  evaluation, inference and learning benchmarks and risk-based mutation tests. Preserve
  unit, property, differential, serialization, adversarial, recovery and real-binary tests.
  Retain failing cases as regressions. Explain any generator correction.
- [ ] Publish the increment records with confirmed and refuted findings, changes by component,
  rationale, tests added and executed, before/after measurements, independent learning
  results, regressions, remaining risks, limitations and decisions awaiting operator approval.
  Reconcile architecture, threat models and security coverage with that evidence.
  Include before and after dependency graphs, the responsibility matrix, code references,
  the proposed and implemented changes, modified contracts, migration results, remaining
  incompatibilities and the guarantees preserved by each increment.
  Update the backlog with guarantees established, unresolved dependencies and recommended
  next increments. Avoid claims of complete formal verification, unrestricted autonomy or
  replacement of engineering judgment beyond the evidence.

**Exit** — Demonstrate deterministic deduction, bounded reproducible induction, explicit
provenance, invalidation and protection against unauthorized changes. Report whether learned
rules generalize and whether agents improve, with uncertainty. Explain absent gains or
regressions. Leave unmet acceptance criteria and unperformed experiments open.
