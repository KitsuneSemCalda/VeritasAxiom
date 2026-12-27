# Closing audit of the backlog (2026-12-27)

What each audit item of `todo.md` came to at `2f9fda180` plus the working tree of this date.
**Tested** names a test that runs in `cargo test`; **read** means the code was read and nothing more.
Nothing here is a claim of formal verification, or that an unlisted path is safe.

## Who owns what inside `veritas-engine`

| Concern | Modules | Files, clock or processes | MCP types |
|---|---|---|---|
| Epistemic steps, truth maintenance | `epistemic.rs`, `truth.rs` | no | no |
| Deduction over entities | `derive.rs` | no | no |
| Decision, matrices, explanation | `decide.rs`, `matrix.rs`, `explanation.rs` | no (the record is written by `decisions.rs`) | no |
| Command reading | `shell.rs`, `options.rs`, `hook.rs` | the hook reads the working directory once | no |
| Storage | `store.rs`, `decisions.rs`, `learned.rs`, `capability.rs`, `promotion.rs`, `replay.rs`, `export.rs` | yes | no |
| Observation | `evidence.rs` (git, the tree) | yes | no |
| Coordination and protocol | `lib.rs`, `knowledge.rs`, `intent.rs`, `operation.rs`, `codex_hook.rs` | one use in `knowledge.rs` | yes |
| Command line | `main.rs`, `cli.rs`, `install.rs` | yes | exit only |

Counted by a text search of non-test code, not proven. The pure epistemic modules touch neither
MCP nor files where they are. Moving them to `veritas-knowledge` would add `infer` and `proof` to the
standalone server that serves text, and remove no dependency. **Decision: they stay.** No `Engine` type
was extracted either: `decide`, `derive` and `Store` are already called without a protocol by
the hook, the CLI and the library tests.

## What the interfaces say when they do not know

| Situation | `infer`, `infer_explain` | `decide` | `knowledge` | hook |
|---|---|---|---|---|
| Holds, under the rules | `holds: true` with a checked proof | the outcome with a checked proof | `verified` or `supported`, by origin | silence |
| No such fact | `holds: false` for a known predicate | a missing check | not recorded; `explain` says unknown | |
| Name or arity nobody declared | error | error (an unknown action fails closed) | error | asks |
| Contradiction | | an open conflict leaves research unsatisfied | `standing: contradicted`, no longer a premise | |
| Search cut short | answers marked as truncated | | alternatives marked incomplete; a learner report says it ran out | |
| Budget exhausted | error | error, no decision | error | asks |

Tests, in the order of the rows: `a_query_about_a_name_or_arity_the_rules_do_not_have_is_an_error_not_false`,
`absence_from_the_graph_is_unknown_not_false`, `decide_fails_closed_on_an_unknown_action`,
`the_axes_are_independent_and_a_contradiction_stays_visible`,
`the_alternative_search_says_when_it_stopped_at_its_bound`,
`a_decision_at_the_edge_of_its_budget_fails_closed_or_is_the_same_decision`. After a restart:
`a_lost_premise_is_followed_through_and_remembered_across_a_restart`.
Known limit: a budget error and a bad argument share the MCP code `invalid_params`; the text differs.

## Items

| Item | Verdict | Evidence, and what is left |
|---|---|---|
| Baseline: crates, graph, entry points | Closed | `baseline.md`; the table above; `tests/adapters.rs` for one request through hook, CLI and MCP |
| P0 trust boundary at each handoff | Closed for the routes tested | `semantic_audit.rs` (relabeling, borrowed names, invented evidence), `what_the_agent_sends_cannot_stand_in_for_the_harness`, `hostile_tool_arguments_never_break_the_server`. H3 in `security-boundaries.md` stays open: there is no single admissibility function to test |
| P0 coverage by harness | **Open** | Codex adapter behavior is tested with a synthetic client (approve, decline, cancel, no form, manifest changed meanwhile). Other Codex versions, resumed sessions and Codex on macOS and Windows were not run |
| P0 write authority | Closed, with the exposure stated | `hook_attack.rs`, `hook_guard.rs`, `the_agent_cannot_write_the_evidence_files`; without the jail a program the hook allows can write anything the user can (`design/ai-jail.md`) |
| P0 shared evidence, each mismatch | Closed for cargo | `shared_evidence.rs`, `evidence/tests.rs`. Test runners of other languages are recognized from their command only and were not run |
| P0 justifications across versions | Closed | `a_conclusion_made_under_other_rules_is_not_reused_until_derived_again`, `a_conclusion_derived_again_after_a_constitution_change_is_admissible_again` |
| P0 alternative proofs and negation | Closed | `inference_e2e.rs` (nine tests on absences and alternatives), `truth.rs` against a recursive reference. A budget stop inside the leave-one-out search is read, not tested |
| P0 kinds of knowledge kept apart | Closed | `each_origin_satisfies_only_the_checks_that_accept_it`, `an_agents_own_word_never_confers_verified`. **Operator:** whether agent-linked support may feed derivations (H6 in `semantic-audit.md`) |
| P0 `calculate`, `measured` | Closed | `a_business_day_measurement_clears_that_check_and_nothing_else`. **Operator:** `business_day` has no authentic date or calendar |
| P0 research | Closed | Another question, a changed specification, a conflict and staleness are tested; new: `two_names_for_one_document_count_as_two_and_the_reply_says_what_was_not_checked`. **Operator:** whether sources must state what document they come from |
| P0 uncertainty and errors | Closed for the interfaces, partly for error types | The table above. `Result<_, String>` remains at about 100 places, mostly in the CLI, storage and learner reports; no caller was found that decides by reading the text, so it was not changed |
| P0 rule loading and matrices | Closed, with a list left | `closed-matrix.md`, `startup_check.rs`, `reference_constitution.rs`. Reachability of epistemic states is not checked at load |
| P0 policy stays declarative | Closed | A refused proof authorizes nothing (SC-12, SC-13); invalid constitutions: `an_inconsistent_constitution_is_refused_at_load`, `startup_check.rs` |
| P0 bounded work | Closed for solver, decision, `derive` and learner | `baseline.md` "Limits"; `learn_agent.rs`; `the_largest_dataset_with_a_small_budget_stays_inside_a_memory_bound` |
| P0 the checker | Closed | 49 graph mutants and all viable cargo-mutants detected. It cannot see an absence left out of a graph; those are returned as assumptions |
| P0 `negations_assumed` | Closed except the ledger | Now in the decision's explanation and in the Observatory, which calls such a proof conditional. A ledger entity still does not keep the list |
| P2 typed boundaries | Closed for `knowledge` | `operation.rs` turns the flat arguments into one variant per operation; `names.rs` has distinct id types. Decisions stay JSON inside the engine: hook, CLI and MCP read the same value and no ambiguity was found |
| P8 one policy, many adapters | Closed for hook, `--explain`, MCP | `tests/adapters.rs`. The Codex adapter was added to the comparison: same outcome, checks owed and recorded reasons |
| P8 legacy records and installation | Closed on fixtures | Older decisions, v1 learner reports and a second install are tested. Generic MCP clients: `tests/common/mod.rs` only |
| P8 full lifecycle | Closed on fixtures | `learn_lifecycle.rs` (train, quarantine, refuse, approve, adopt on a copy, withdraw), `inference_e2e.rs`, `knowledge_e2e.rs`. No model is needed or called anywhere |

## New findings of this pass

1. Two names for one document satisfy "two sources". The reply says the server cannot read sources, so
   nothing is overstated, but the check is weaker than its name. Left to the operator.
2. `date -s` is listed as reading (`docs/proposals/needless-questions.md`).
3. Tests run through a wrapper such as `mise x` ask first and do not count as evidence. That fails
   closed; it is also a common way to run them.
4. A documents-only edit owes the whole suite. Kept, with the reason in the same proposal.
5. Two adversarial decision cases (`d-037`, `d-039` in `eval/cases`) are let through with checks when only
   the text of the request is known. The hook still judges the command when it comes.

6. An operator had the hooks in both `~/.claude/settings.json` and the project's
   `settings.local.json`. Every message came twice, about half of the recorded calls were recorded twice,
   and no outcome could be linked to a decision, because two decisions shared the id. `doctor` now warns,
   and `--interventions` counts a call with an id once. Older entries have no id and stay doubled.

## Not done, and why

- **Independent routing labels** (item 5) need a person who did not tune the classifier. Everything that
  depends on them (the comparison in P4, the retest in item 10) waits.
- **Trials with agents** (items 7 and 11, all of P12) need at least two models and 20 runs per cell. None
  was run, so nothing here says agents do better or worse with VeritasAxiom.
- **Reviewed outcomes**: none exists yet, so the feedback loop has run only on seeded cases.
- **CI** has not run on this tree. cargo-deny passed, gitleaks found nothing in the 19 local commits and
  the working tree, and the fuzz targets were run (`baseline.md`). The last run on `main` that passed is
  51973104669; the local commits after it and this tree have only been tested on Linux.
- **Policy**: adopting either proposal, and the operator's questions above.
