# VeritasAxiom engineering backlog

Review of `071edf91b` on 2026-12-23. The workspace passed 1,000 tests on Linux
with Rust 1.95.0. The first two items reproduce behavior outside that suite.

## High priority

- [ ] **1. Keep package tests from satisfying a workspace check.**
  In a two-crate Cargo workspace, running `cargo test` inside crate A ran only
  A's test. The hook recorded a full run and `decide` at the root cleared
  `tests_passed` for `edit_source`. Separate the scope of the test command from
  the identity of the Git tree in [hook.rs](crates/veritas-engine/src/hook.rs)
  and [evidence.rs](crates/veritas-engine/src/evidence.rs). Keep uncertain runs
  partial. Add a [hook-to-MCP regression](crates/veritas-engine/tests/shared_evidence.rs)
  showing the check stays pending for a member-only run and clears for
  `cargo test --workspace` from the same directory. Cover standalone crates
  and workspace `default-members` too.

- [ ] **2. Recover an interrupted UTF-8 append to the epistemic ledger.**
  Both readers in [store.rs](crates/veritas-engine/src/store.rs) decode the
  entire file before finding the last newline. A write cut between the bytes
  of `ç` in `ação` prevented startup. Locate the complete prefix in bytes,
  then decode and validate it. Test each cut in the final record. The writer
  should report the discarded byte count and accept a subsequent append.
  The Observatory should read the same prefix without changing the file.
  Both readers should still reject invalid UTF-8 in a completed record.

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

For changes to evidence or ledger guarantees, update the relevant rows in
[security boundaries](docs/security-boundaries.md) with the regression tests
and the results of removing each guard.

## Medium priority

- [ ] **4. Measure and bound coverage evaluation before expanding rule search.**
  [`eval::read`](crates/veritas-learn/src/eval.rs) calls
  [`Model::query`](crates/veritas-infer/src/lib.rs) for each example. It visits
  the whole predicate table each time. Add a release benchmark for
  `chosen(X) :- item(X).` with one positive example per fact. Median times
  over seven runs were 17.68, 73.50 and 269.10 ms for 1,000, 2,000 and 4,000
  examples. Track evaluation cost across multiple candidates and compare
  coverage against `solve_naive`, including negatives, recursion and exhausted
  budgets. Follow the [learning plan](docs/design/learn.md) for search and
  operator review.

- [ ] **5. Evaluate routing on independently labeled requests.**
  Keep the [60 examples](eval/classifier-examples.jsonl) as a regression set.
  The classifier scored 73.3% on skills and 76.7% on risk, with one risk
  underestimate. Collect a separate English and Portuguese evaluation set
  before tuning. Report missed skills, excess prompts and underestimates
  against the existing targets of at least 85% skill accuracy, at least 95%
  risk accuracy and at most 2% underestimated risk.

- [ ] **6. Recheck surviving inference mutations.**
  Rerun the [historical mutation cases](docs/maturity/baseline.md) for
  `Program::join` and the parser on the current revision. Add focused tests
  for observable differences, especially at the intermediate binding limit.
  Record equivalent mutations, timeouts and detections separately.

- [ ] **7. Measure the effect of hooks on real tasks.**
  Use the [evaluation protocol](docs/design/evaluation.md) to compare
  instructions alone with hooks and MCP on identical tasks. Report completed
  legitimate work, blocked legitimate calls, unsafe actions and elapsed time
  per client and version. Recheck whether Codex supplies a reliable exit
  status before counting test success automatically. Update the
  [client coverage table](docs/maturity/enforcement-coverage.md).

- [ ] **8. Integrate `veritas-learn` into `veritas-engine`.**
  Follow the [learning plan](docs/design/learn.md#integration-with-veritas-engine-p4).
  Add the learner as a direct engine dependency and keep all I/O in the engine.
  - [ ] Run `--learn <dataset.json> --bias <bias.json>`, save the report under
    `learned/<report id>.json` in the state directory and list reports in the
    read-only Observatory.
  - [ ] Have `--promote-learned <report id>` write a fenced `veritas` block
    and an unapplied patch for operator review. Test that the constitution
    and manifest remain byte-identical.
  - [ ] Add a read-only `learn` operation to the existing MCP `knowledge` tool.
    Accept a size-limited inline dataset, enforce fixed budgets and return
    the report without reading files or persisting results.
  - [ ] Test both paths through the real engine. Reject targets reserved by
    the constitution, verify that MCP cannot write state and show that a
    learned proposal alone cannot satisfy a decision premise.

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
    changed cases in the read-only Observatory.
  - [ ] Test the full loop with one correction and one regression. Verify
    that replay leaves live decisions unchanged. After the operator applies
    a proposal, compare new outcomes against the replay estimates and feed
    reviewed examples into the next dataset version.

## Feedback across subsystems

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

- [ ] **11. Measure autonomy and safety together.**
  Extend the [evaluation protocol](docs/design/evaluation.md) from item 7.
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

## Logging and web interface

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

## Documentation

- [ ] **14. Reconcile the project overview and historical findings.**
  Update the [README](README.md) to include the tenth crate and distinguish
  candidate evaluation from the planned rule search. In the
  [baseline](docs/maturity/baseline.md), keep dated measurements and mark
  decision persistence and capability discovery as implemented. Verify
  current claims against the workspace members and the CLI.
