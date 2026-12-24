# Security and epistemic boundaries

The canonical inventory of what VeritasAxiom claims to prevent, where the code that prevents it is,
which test tries to break it, and whether anyone has shown that the test notices when the
protection is removed. It applies the project's own rule to the project: a claim is no stronger than
the evidence for it, and evidence an author wrote about their own work is not independent.

State of this file: **first audit pass** (branch `feat/boundary-verification`, from `main` at
`1d141aba3`, release 0.1.2). Nothing was mutated yet by a runner. Read [How to read it](#how-to-read-it)
before relying on any row.

## How to read it

**Fields.** Each boundary has the ten fields the mission asks for. To keep the table readable, the
*Threat* is the clause after "so that" in the invariant, and *Evidence* is the command in
[Verification commands](#verification-commands) plus the mutation status in the last column.

| Column | Meaning |
|---|---|
| ID | Stable identifier. Never reused; a retired boundary keeps its row marked RETIRED. |
| Invariant / threat | What must hold, so that what does not happen. |
| Enforcing code | The function or file that does the work. No line numbers: they rot. |
| Adversarial test | A test that attempts the violation. |
| Control | A test that the legitimate operation still works. `—` means none found. |
| Mutation | The defect to introduce. **Planned** = not run. **By hand** = recorded in a document, no reproducible runner. **Run** = a runner result exists (none yet). |
| Basis | `read` = I read the test body and the enforcing code. `name` = judged from the test name and the code's location only; the claim is unreviewed. |
| Coverage | See [Classes](#classes). |

### Classes

- **STRONG** needs all of: an adversarial test, a legitimate control, and a *run* mutation that makes the
  intended assertion fail with the baseline green before and after. **No boundary is STRONG yet**, because
  no mutation runner exists. Hand experiments recorded in documents are real evidence but are not
  reproducible, so they cap a row at COVERED.
- **COVERED**: a meaningful test exists; mutation verification is missing or only by hand.
- **PARTIAL**: some paths or properties only, or the test can pass without checking (a skip), or the
  basis is `name`.
- **UNTESTED**: no meaningful verification found.
- **FUTURE**: the protection does not exist yet.

A row with Basis `name` is never above PARTIAL in this pass, whatever the test is called.

## Summary (before any change by this mission)

| Class | Before | After H1, H2, H4 |
|---|---|---|
| STRONG | 0 | 0 |
| COVERED | 10 | 11 (EV-5) |
| PARTIAL | 51 | 51 |
| UNTESTED | 2 (EV-5, HI-3) | 1 (HI-3) |
| FUTURE | 2 (HI-4, HI-5) | 2 |
| **Total** | **65** | **65** |

SC-8 and SC-9 were added on 2026-12-21 (both COVERED): COVERED 13, PARTIAL 51, UNTESTED 1, FUTURE 2, total 67.

LR-1 to LR-7 and EV-7 were added on 2026-12-24: STRONG 7, PARTIAL 52, total 75 (the other classes unchanged).

The counts are computed from the tables below (`Coverage` column), not estimated.

## 1. Constitutional integrity

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| CI-1 | Nothing loads unless every file matches the operator's manifest, so that an agent with write access to the tree cannot change the rules. | `veritas-constitution` `Constitution::load` | `veritas-constitution/tests/e2e.rs::an_agent_with_write_access_to_the_tree_cannot_change_what_loads`; `veritas-knowledge` e2e `it_refuses_to_start_on_anything_unverified` | `author_seal_run_amend_reseal` | Planned: skip the digest comparison for one file | name + code location | PARTIAL |
| CI-2 | The manifest is kept outside the tree and an edit to either asks (class `modify_guard`), so that rewriting the rules needs a person. | `hook.rs` `real_path`, `normalize`, `names_a_hook_file`, `is_write_class`; constitution matrix | `hook_attack.rs` (7 tests), `hook_guard.rs` (4), `hook_props.rs` (every spelling) | `reading_them_and_writing_next_to_them_does_not_ask`, `reading_the_constitution_is_not_interrupted` | By hand (`closed-matrix.md`, "by hand on the allowlist, the hook guard, `real_path`"); Planned: runner | read (hook_guard header, options oracle) / name (rest) | COVERED |
| CI-3 | The MCP server offers no tool that writes the constitution. | `veritas-knowledge`, `veritas-engine` tool list | `the_constitution_is_listed_and_read_and_never_changes` | same test | Planned: add a write tool | name | PARTIAL |
| CI-4 | The decision matrices are total and the outcome order is strict at load, so that a table edit cannot make an outcome undefined. | `matrix.rs`; `veritas-engine --check` | `matrix/tests.rs` (order checked against every permutation), `reference_constitution.rs` | `--check` on the reference constitution (40 cells, no violations) | Planned: weaken the order check to non-strict | read (matrix test oracle) | COVERED |
| CI-5 | Inside `scripts/jail.sh` the constitution and the manifest directory cannot be written by the agent, even if the hook is bypassed. | `scripts/jail.sh` (`ai-jail --map`) | `tests/jail.rs` (append, create, delete, manifest write) | `the_rest_of_the_repository_stays_writable_inside_the_jail`, manifest readable | By hand, once, on the real tree (`--map` removed: write succeeded). Not repeated: the mutated variant deletes real files. | read | PARTIAL: the tests return early, passing, when `ai-jail` or `bwrap` is missing |

## 2. Risk classification and authorization

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| RA-1 | The lexical classifier never alone authorizes a destructive, financial or personal-data action. | `veritas-classify`; `decide.rs` `decide`; constitution `PARANOID_ROUTING.md` | `eval/classifier-examples.jsonl` via `--eval` (60 requests) | same file | Planned: let `risk_defaulted` skip the owed checks | name | PARTIAL: `baseline.md` records the classifier below its own thresholds (skill 73.3%, risk 76.7%, 1 underestimate) |
| RA-2 | With several actions in one call, the strictest outcome wins, so that a harmless part cannot hide a harmful one. | `hook.rs` classification and `decide` | `hook_props.rs` ("the strictest piece wins") | `plain_reading_is_never_interrupted` | Planned: take the first action's outcome instead of the strictest | name | PARTIAL |
| RA-3 | An action class the constitution does not know is asked about, not allowed. | `hook.rs` (`unknown command asks`), `an_outcome_the_hook_does_not_know_stops_the_call` | `hook_attack.rs` | `ordinary_work_is_not_interrupted` | Planned: default an unknown class to allow | name | PARTIAL |
| RA-4 | Checks the constitution owes (`tests_passed`, `diff_reviewed`, ...) are shown at Stop and cannot be satisfied by the agent saying so. | `hook.rs` `stop`; evidence store | `shared_evidence.rs` (`what_the_agent_sends_cannot_stand_in_for_the_harness`) | `a_test_run_the_hook_saw_satisfies_the_precondition_for_decide_over_mcp` | Planned: satisfy the check from the tool's own arguments | name | PARTIAL |

## 3. Hook enforcement and fail-closed behaviour

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| HK-1 | When the hook cannot check, it asks; it never answers "allow" by failing. | `Hook::fail_closed`; `main.rs` hook entry (never exits 1) | `hook_attack.rs::garbage_on_stdin_is_a_question_not_a_crash`, `a_missing_or_broken_manifest_makes_the_hook_ask`, `files_that_no_longer_match_the_manifest_make_the_hook_ask_about_everything` | `hooks.rs` ordinary calls pass | Planned: return `None` from `fail_closed` | read (`fail_closed`) / name | COVERED |
| HK-2 | A write reached through `cd`, `$VAR`, `$PWD`, `~`, a symlink or another spelling is compared with the protected paths. | `hook.rs` `cd_target`, `is_expanded_path`, `real_path`, `windows_spelling`, `msys_drive` | `hook_attack.rs::writes_reached_through_cd_or_shell_expansion_stop`, `a_symlink_in_the_project_does_not_hide_the_rules`; `hook_props.rs` | `reading_them_and_writing_next_to_them_does_not_ask` | By hand; Planned: resolve `cd` against the wrong directory | name | PARTIAL |
| HK-3 | An option of a "read-only" program that writes or runs code (`sort -o`, `sed w`, `sed e`, `rg --pre`) is refused, including abbreviations. | `options.rs` allowlists | `options/tests.rs` property tests, and an oracle that runs the real `sort`, `uniq`, `sed`, `rg`; the oracle now compares bytes (H1 fixed) and fails when a tool is missing and `VERITAS_REQUIRE_TOOLS` is set (H2 fixed) | `everyday_read_only_uses_pass` | **Run once, ad hoc** for the oracle itself (H1, H2). The allowlist's own mutations are not run. | read (the oracle) | PARTIAL: Linux CI requires the tools; macOS and Windows may still skip (printed `SKIPPED`) |
| HK-4 | `sqlite3` passes only read-only, one `SELECT` or a schema command; `writefile`, `.shell`, `ATTACH`, `PRAGMA` and a second statement ask. | `options.rs`/`shell.rs` sqlite rules | `options/tests.rs::sqlite3_is_read_only_only_for_one_select_or_a_schema_command` | same test, passing forms | "Seeded-defect run that allows `writefile`" (`CHANGELOG`) | read (test header) | COVERED |
| HK-5 | Shell parsing that cannot be followed asks. | `shell.rs` `split` | `shell::tests::what_it_cannot_follow_is_an_error`; `hook_props.rs` | passing simple forms | Planned: treat a parse error as "no writes" | name | PARTIAL |

## 4. Evidence authenticity, isolation and freshness

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| EV-1 | Only the harness, through the hooks, writes observed evidence; the agent cannot write the files or send a message that stands for one. | `evidence.rs` store; `hook.rs` `record`, `post_tool_use` | `shared_evidence.rs::the_agent_cannot_write_the_evidence_files`, `what_the_agent_sends_cannot_stand_in_for_the_harness`, `what_the_agent_claims_never_becomes_a_consulted_entity` | `a_test_run_the_hooks_saw_becomes_observed_evidence_that_goes_stale_with_the_tree` | Planned: accept an `evidence` argument from the tool call | name | PARTIAL |
| EV-2 | Evidence does not cross projects, sessions or a missing identity. | `evidence.rs` keying by session and directory | `shared_evidence.rs::evidence_does_not_cross_projects_sessions_or_a_missing_identity` | `without_a_state_flag_hook_and_server_share_through_the_default_directory` | Planned: drop the session from the key | name | PARTIAL |
| EV-3 | Evidence goes stale when the tree changes, including edits the hooks never saw. | `hook.rs` `tree_fingerprint`; `evidence.rs` | `an_edit_the_hooks_never_saw_makes_the_run_stale`, `an_edit_through_a_tool_the_hook_saw_also_clears_it` | same file, fresh case | Planned: ignore the fingerprint | name | PARTIAL |
| EV-4 | A partial test run does not satisfy a whole-suite obligation, and a passing run does not certify a broader property. | `evidence.rs` `runs_whole_suite`; `hook.rs` `observed_evidence` | `a_partial_run_is_kept_but_does_not_satisfy_a_whole_suite_obligation`, `a_passing_test_run_does_not_certify_a_broader_property` | whole-suite run satisfies | Planned: treat every run as full | name | PARTIAL |
| EV-5 | Evidence is recorded only for a command that **succeeded**. | `hook.rs` `run_is_known_to_have_succeeded`, `response_says_it_failed`, `post_tool_use` | `shared_evidence.rs::a_test_run_that_failed_is_not_evidence_even_when_reported_as_a_post_tool_use` (5 failure signs; red before the fix, 5 of 5 recorded) | the ordinary successful runs of the same file | **Run once, ad hoc** (commit `3caff4f97`): removing the call makes the test fail on its own assertion, baseline green before and after. Not yet a tracked runner. | read | COVERED: Codex payloads are still unverified (HI-3), and the five signs are the ones the test sends |
| EV-6 | A record cut short, or a store past its cap, is not evidence and says what was compacted. | `evidence.rs` | `a_hook_record_cut_short_by_an_interruption_is_not_evidence`, `a_long_session_keeps_recording_past_the_cap_and_says_what_was_compacted` | same file | Planned: count a truncated record | name | PARTIAL |
| EV-7 | A bare `cargo test` is the whole suite only where cargo would run every crate: the root of a virtual workspace without `default-members`, or a package with no workspace above it. In a member, a root package with members, or when the manifest cannot be read, it is recorded `partial` and the check stays pending. `--workspace`/`--all` is whole from anywhere; narrowing words stay narrowing. A manifest with neither `[package]` nor `[workspace]` is not understood, hence partial. The scan reads table-header lines, not TOML. | `evidence.rs` `cargo_runs_everything`, `runs_whole_suite_in`; `hook.rs` `observed_evidence` | `evidence::tests::a_bare_cargo_test_is_the_whole_suite_only_where_cargo_would_run_every_crate`, `what_the_scan_cannot_be_sure_of_is_partial`, `the_flags_and_the_place_decide_together`; `shared_evidence.rs::a_member_only_run_leaves_the_check_pending_until_the_workspace_runs` (hook, MCP `decide`, a restart) | the same test: `cargo test --workspace` in the member and a bare `cargo test` at the virtual root clear it | **Run by hand, 2026-12-24**: not consulting the place, treating a member as standalone, ignoring `default-members`, ignoring `--workspace`, and counting a root package each fail a test | mutation | STRONG |

## 5. Epistemic authority and state transitions

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| EP-1 | An agent never reaches `verified`; only the operator or the server does. | `epistemic.rs` `Epistemic::apply`; constitution `EPISTEMIC.md` | `epistemic.rs::the_agents_word_never_verifies`, `knowledge_e2e.rs::the_agent_reaches_supported_and_never_verified`, `semantic_audit.rs::no_intent_makes_an_agent_verify` | `the_operator_can_verify_what_the_agent_cannot` | By hand (`baseline.md`: removing `revalidate` fails 2 of 4); Planned: `apply` accepts `agent` for `verified` | name | PARTIAL |
| EP-2 | A claim climbs one step at a time; nobody skips a step or goes back. | `Epistemic::apply` | `a_claim_climbs_one_step_at_a_time`, `nobody_skips_a_step_or_goes_back`; property `any_sequence_leaves_a_history_that_replays` | the one-step path | Planned: allow a two-step jump | name | PARTIAL |
| EP-3 | A stored history that is tampered with, or forged but well chained, is refused. | `Epistemic::from_jsonl` (hash chain + replay) | `a_tampered_history_is_refused`, `a_forged_but_well_chained_promotion_is_refused`; `knowledge_e2e::a_damaged_or_forged_file_stops_the_server` | `a_stored_history_comes_back_whole` | Planned: stop checking the previous hash | name | PARTIAL |
| EP-4 | A human origin needs an authority; an entity keeps its kind; inputs cannot carry syntax. | `Epistemic::apply`, `truth.rs` `name_ok` | `a_human_origin_needs_an_authority`, `an_entity_keeps_its_kind_and_inputs_cannot_carry_syntax` | valid human step | Planned: drop the authority check | name | PARTIAL |
| EP-5 | `assert` states only claims and hypotheses; a refused `support` leaves no partial state. | `knowledge.rs` `climb`, `server_step`; `intent.rs` | `semantic_audit.rs::assert_refuses_the_kinds_an_agent_has_no_authority_to_state`, `a_refused_support_leaves_no_partial_state` | `an_agent_can_assert_support_and_explain_without_driving_the_state_machine` | Planned: record before checking | name | PARTIAL |
| EP-6 | A line of the epistemic file (graph event or step) that is dropped in the middle, edited or moved is refused at the next start; an unfinished last line is dropped, not trusted (cut in bytes, so a write torn inside a multi-byte character is a torn tail; invalid UTF-8 in a completed line is refused by both readers). Not covered, by design: cutting off the newest lines, or rewriting the whole file with a rebuilt chain (integrity, not authenticity). | `store.rs` (`seal_hash`, `Store::load`, `Store::open`) | `store::tests::a_dropped_graph_line_is_refused`, `a_changed_or_reordered_graph_line_is_refused`, `an_unsealed_line_in_a_sealed_file_is_refused`; limit pinned by `cutting_off_the_newest_lines_is_the_limit_of_a_chain` | `a_stored_store_comes_back_whole`, `a_torn_last_line_is_dropped_and_the_file_keeps_working`, `a_cut_inside_a_multibyte_character_is_a_torn_tail_at_every_byte`, `a_partial_write_or_a_failed_sync_is_cut_back_to_the_old_length`, `invalid_utf8_in_a_completed_record_is_refused_by_both_readers`, `a_file_from_before_the_seal_is_sealed_when_opened` | **By hand**, this pass: the hash comparison replaced by `false` failed 2 of 8 store tests (not a runner result) | read | PARTIAL |

## 6. Semantic correspondence between claims and evidence

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| SC-1 | A calculation supports only the claim that states what it computed. | `knowledge.rs` `calculation_proposition` | `semantic_audit.rs::an_unrelated_calculation_does_not_support_a_claim`; `shared_evidence.rs::a_calculation_the_server_reproduced_supports_a_claim_and_a_wrong_one_records_nothing` | the matching claim | Planned: compare only the function name | name | PARTIAL |
| SC-2 | An observation supports only the claim `observed("check")`. | `knowledge.rs`, `evidence.rs` | `semantic_audit.rs` (`CHANGELOG`: "neither can support a claim about something else") | the matching claim | Planned: relax the proposition match | name | PARTIAL |
| SC-3 | A justification cannot pass as the engine's by naming its rule; the origin is set by the server. | `truth.rs` `server_made`, `justify` | `a_justification_cannot_borrow_the_engines_rule_name` | server-made step | Planned: trust the rule name | name | PARTIAL |
| SC-4 | A cited evidence must exist and be declared; an agent-declared axiom is not a premise. | `truth.rs` `justify`, `derive.rs` | `a_step_cannot_cite_evidence_that_does_not_exist`, `an_agent_declared_axiom_is_not_a_premise` | declared evidence | Planned: skip the existence check | name | PARTIAL |
| SC-5 | An agent's conflict does not contradict what the server computed or observed. | `truth.rs` `conflict`, `maintain` | `an_agent_conflict_does_not_contradict_what_the_server_computed`, `challenge_puts_both_agent_claims_in_question_and_spares_what_the_server_computed` | a conflict between agent claims | Planned: let any conflict contradict | name | PARTIAL |
| SC-6 | Research counts only for the question it was recorded for. | `research.rs`, `decide.rs` | `shared_evidence.rs::research_recorded_for_one_question_does_not_satisfy_another` | `new_behavior_owes_recorded_research_a_trivial_edit_does_not_and_a_changed_spec_reopens_it` | Planned: ignore the question | name | PARTIAL |
| SC-7 | **Agent-declared evidence cannot sustain a claim beyond its admissible scope.** | `knowledge.rs` | partly SC-1 to SC-5; no test states the general scope rule | — | — | read (grep) | PARTIAL: see H3 |
| SC-8 | A justification's identity covers the constitution version, the rules of its proof, its premises and its conclusion, so a conclusion derived again under changed rules gets a justification that stands. | `derive.rs` `derive` (justification id) | `inference_e2e.rs::a_conclusion_derived_again_after_a_constitution_change_is_admissible_again` (failed before the fix, also after a restart) | `a_conclusion_made_under_other_rules_is_not_reused_until_derived_again` | Planned: drop the version from the id | read | COVERED |
| SC-9 | An alternative way to a conclusion must hold with every original fact present (a negated condition true only because a premise was left out is refused), and the list says it is not exhaustive. | `derive.rs` `absences_hold_in`, `alternatives_exhaustive`, `alternatives_search_cut` | `inference_e2e.rs::an_alternative_proof_must_hold_with_every_original_fact_present` (failed before the fix) | `an_alternative_proof_resting_on_a_true_absence_is_kept` | Planned: skip the absence check | read | COVERED |

## 7. Inference and proof verification

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| IP-1 | The checker accepts only proofs that follow from the facts; a changed field is refused. It shares no code with the engine. | `veritas-proof` | `integration.rs::every_single_field_change_to_a_good_proof_is_refused`, `skipping_a_link_of_the_chain_is_refused`, `a_negated_claim_the_graph_itself_contradicts_is_refused` | `a_recursive_derivation_is_accepted` | **Run** by `cargo-mutants` (`baseline.md`): 52 mutants, 47 caught, 3 unviable, 2 survived and then fixed. Not reproduced in this pass. | read (`baseline.md`) | COVERED |
| IP-2 | The step budget and the join memory bound stop a runaway program. | `veritas-infer` `Program::join`, budget | `veritas-infer` tests; `e2e.rs::it_refuses_to_start_on_anything_it_cannot_trust` (a 1500-node cross product exhausts the budget at start); `the_first_argument_lookup_keeps_a_long_closure_inside_the_default_budget` | normal programs | **Run** (`baseline.md`): 222 mutants, 21 survived, 24 timed out; 8 survivors in the join bound. The mutants predate the first-argument lookup (2026-12-22), which makes `max_steps` count fewer tuples; not rerun | read | PARTIAL: survivors are unchecked behaviour |
| IP-3 | The engine's derivations agree with an independent reference (stratified negation). | `veritas-infer` | `props.rs`, `inference_e2e.rs` | positive programs | Planned | name | PARTIAL |
| IP-4 | `calc` is exact: no floats, no clock, no IO; defects an oracle can see are seen. | `veritas-calc` | `oracles.rs`, `props.rs`, `seeded_defects.rs` (6 defects with correct twins, fixed seed) | the correct twins | By hand (`seeded_defects.rs`); no `cargo-mutants` run | read (header) | COVERED |

## 8. Truth maintenance

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| TM-1 | Losing a premise invalidates what rested only on it; another sufficient justification keeps it; a ring holds nothing up. | `truth.rs` `maintain`, `assess` | `truth.rs::losing_a_premise_invalidates_what_rested_only_on_it`, `a_ring_of_conclusions_holds_nothing_up`, property `the_fixpoint_agrees_with_the_recursive_definition` | `a_conclusion_with_another_sufficient_justification_is_kept` | By hand: removing the `revalidate` call fails 2 of 4 tests (`baseline.md`) | read (`baseline.md`) | COVERED |
| TM-2 | A conclusion derived with `not X` goes stale when `X` becomes supported. | `derive.rs` `revalidate` | `inference_e2e::a_conclusion_that_rested_on_an_absence_...` | withdrawing the blocker restores it | By hand (same) | read | COVERED |
| TM-3 | A step the constitution forbids is not made by maintenance either. | `truth.rs` `maintain` | `a_step_the_constitution_forbids_is_not_made_by_maintenance_either` | allowed step | Planned | name | PARTIAL |

## 9. Persistence, concurrency and recovery

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| PC-1 | A damaged or forged store stops the server; a second server on the same store is refused. | `store.rs` `open`; lock | `knowledge_e2e::a_damaged_or_forged_file_stops_the_server`, `a_second_server_on_the_same_store_is_refused` | `a_lost_premise_is_followed_through_and_remembered_across_a_restart` | Planned: skip the lock | name | PARTIAL |
| PC-2 | A write replaces a file whole; a reader never sees a torn file. | `veritas-docs` `atomic.rs` `write_atomic`, `persist_with_retry` | `veritas-docs/tests/e2e.rs::concurrent_writers_never_produce_a_torn_file` | `write_a_document_read_it_back...` | Planned: write in place | read | COVERED: on Windows the test accepts a refused write (see commit `a6e94adeb`) |
| PC-3 | The library index is rebuildable; a corrupt cache stops the library, not the entries. | `veritas-library` `index.rs`, `load` | `losing_the_index_loses_nothing`, `a_corrupt_index_file_stops_the_library_until_the_cache_is_deleted` | `propose_review_approve_search_get_across_restarts` | Planned | name | PARTIAL |
| PC-4 | Concurrent proposals for one name leave one whole file. | `Library::write_pending` | `proposals_racing_for_one_name_leave_one_whole_file`, `many_threads_searching_and_proposing_at_once_stay_consistent` | single proposal | Planned: remove the exclusive create | name | PARTIAL |

## 10. Library quarantine and promotion

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| LQ-1 | A proposal is invisible to queries until the operator approves it; the author is the server's. | `Library::write_pending`, `load` (approved tree only) | `veritas-library/src/tests.rs::a_proposal_is_invisible_until_the_operator_approves_it`, `the_author_is_the_servers_and_the_declared_label_is_kept_apart`; `veritas-knowledge` e2e `a_proposal_goes_through_review_before_anyone_can_read_it` | the approved entry is found | Planned: search `pending/` too | name | PARTIAL |
| LQ-2 | A proposal never overwrites an entry; names cannot escape or hide; links are refused. | `entry.rs` `validate_name`; `Library::open` | `a_proposal_never_overwrites_an_existing_entry`, `names_that_could_escape_or_hide_are_refused`, `a_link_swapped_in_after_open_cannot_redirect_a_proposal` | ordinary names | Planned: allow `..` | name | PARTIAL |
| LQ-3 | Query text is words, never FTS syntax; a title cannot add frontmatter keys. | `veritas-library` query quoting, `entry.rs` | `query_text_is_words_never_fts_syntax`, `a_title_cannot_add_frontmatter_keys...` | ordinary query | Planned: pass the raw text to FTS5 | name | PARTIAL |

## 11. Filesystem confinement

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| FS-1 | A confined write cannot leave its root through `..`, an absolute path or a link; validation finds a link planted afterwards. | `veritas-docs` `confinement.rs` `write_confined`, `validate_relative`, `validate_tree` | `integration.rs` (link anywhere fails validation), `e2e.rs::an_attacker_planting_a_link_after_the_fact_is_caught_by_validation` | `a_tree_built_only_with_write_confined_always_validates` | Planned: skip `validate_relative` | read (two tests) | PARTIAL: link tests are `cfg(unix)` only |

## 12. Capability discovery and registry authority

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| CD-1 | A program is run for its `--help` only inside a sandbox; with none, it is not run (fail closed). | `capability.rs` `Sandbox::detect`, `command`, `probe` | `capability_cli.rs::refusals_name_the_reason_and_run_nothing`; `capability/tests.rs` `sandboxed` module | the sandboxed profile | Planned: run unsandboxed when detection fails | read (`sandbox()` helper) | PARTIAL: Linux only; the tests print "skipped" and pass when bwrap is unusable (see H2) |
| CD-2 | Only a bwrap at a fixed system path is used; one planted on `PATH` is not. | `capability.rs` `system_bwrap` | `a_bwrap_planted_on_the_path_is_never_used_as_the_sandbox` | system bwrap used | Planned: search `PATH` | name | PARTIAL |
| CD-3 | The registry grants nothing: no decision reads it; an agent cannot declare `prof:` or `cap:` entities. | `capability.rs` `Registry`; `profiles.rs` `recordable` | `profile_entities.rs`; `inspecting_records_what_the_program_says_and_it_is_listed_with_no_authority` | `--inspect` records | Planned: make `decide` read a profile | name | PARTIAL |
| CD-4 | A damaged registry is refused, not trusted; profile text is structured, never the program's sentences. | `Registry::open`, `parse_help` | `a_damaged_registry_is_refused_not_trusted`; `a_hostile_help_text_cannot_make_an_oversized_or_odd_profile` | normal help parsed | Planned | read (the second) | PARTIAL |

## 13. Observatory

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| OB-1 | Loopback only, random token, `Host`/`Origin`/`Sec-Fetch-Site` checks, GET only; every refusal is identical. | `observatory.rs` `answer`, `read_head`, `connection` | `observatory.rs::a_wrong_token_a_wrong_host_a_cross_origin_request_and_bad_requests_get_the_same_refusal`, `it_listens_on_loopback_and_the_token_is_random_per_run` | `it_shows_the_ledger_...` | Planned: skip the `Host` check | read (the refusal test, the cases) | COVERED |
| OB-2 | Stored text is inserted with `textContent` only; CSP forbids inline script. | `observatory/app.js`, `CSP` | `the_page_has_no_way_to_run_what_an_agent_wrote` (static scan for `innerHTML`, `eval`, inline script), `every_answer_carries_the_policy_...` | page renders | Planned: introduce an `innerHTML` use | read (grep) | PARTIAL: static scan only, no browser (see H5) |
| OB-3 | Bounded connections, a head limit, a read timeout; a reply is not lost to a reset. | `observatory.rs` `HEAD_LIMIT`, `IO_TIME`, `close_politely` | `a_connection_that_never_finishes_its_request_is_cut_and_the_server_stays_usable`, `it_refuses_new_connections_beyond_its_limit_instead_of_growing`, the "huge head" case | normal request | Planned: remove `close_politely` (fails only on macOS) | read | PARTIAL: the macOS-only failure cannot be seen on Linux |
| OB-4 | It only reads: nothing is created or changed. | `observatory.rs`, `Store::open_read_only` | `it_only_reads_nothing_is_created_or_changed` | reads work | Planned: open the store for writing | name | PARTIAL |
| OB-5 | Decisions never store arguments, values, paths, request text or the session id. | `decisions.rs` `clean`, `record` | `decisions.rs` tests | records the shape | Planned: store the command | name | PARTIAL |

## 14. Agent harness integration

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| HI-1 | Without a session identity, evidence is not shared and the server says why. | `evidence.rs` `evidence_context` | `a_server_started_without_a_state_directory_says_so`, `evidence_does_not_cross_...` | shared with identity | Planned | name | PARTIAL |
| HI-2 | `--apply` and `--install` merge the four hooks, keep other tools' hooks, replace only their own; a changed file is backed up first (owner-only, never overwriting an earlier backup) and a file that would not change is not written. | `install.rs` `write_if_changed`, `merge_settings` | `install/tests.rs`: `the_operators_original_file_survives_a_second_install`, `installing_what_is_already_installed_touches_nothing`, `a_backup_of_a_settings_file_is_owner_only_...`, `a_symlinked_settings_file_stays_a_link` | each of 7 mutations of the protection fails a test (no-op check, exclusive backup creation, backup mode, `CODEX_HOME`, duplicate table, TOML escape, empty events), run ad hoc; a first rename-only mutation of the backup name survived because it was equivalent, and was replaced | Planned | name | PARTIAL |
| HI-7 | A session id named in a call's `_meta` is trusted only when the environment gave none, is a plain id, and is the same one every time; a tool argument is never read. | `evidence.rs` `session_in_meta`, `Learned::see`; `lib.rs` `learn_session`, `session` | `shared_evidence.rs`: `the_session_id_codex_puts_in_meta_ties_the_server_to_the_hooks`, `a_server_keeps_the_first_session_it_is_told_and_refuses_a_second`, `the_environments_session_id_wins_over_meta`, `a_meta_session_that_is_not_a_plain_id_is_ignored`, `a_session_in_the_tool_arguments_is_still_not_read` | each of 3 mutations (last id wins, no validation, `_meta` beats the environment) fails a test, run ad hoc | Planned | name | PARTIAL |
| HI-8 | `run` starts nothing unless the constitution loads; a path named by flag or variable is never replaced by a default; the manifest must be outside the constitution tree; `--no-autowire` writes nothing; `--no-ai-memory` never reaches `ai-memory`. | `main.rs` `run_subcommand`; `cli.rs` `resolve`, `parse` | `cli/tests.rs`, `e2e.rs`: `run_with_no_autowire_writes_nothing_and_a_bad_constitution_starts_nothing`, `run_without_ai_memory_starts_the_agent_itself_and_maps_yolo`, `paths_default_to_...`, `a_manifest_inside_the_constitution_is_refused` | each of 6 mutations (load failure ignored, autowire always, ai-memory always, environment ignored, manifest inside allowed, explicit path replaced) fails a test, run ad hoc; the first run of the `--no-ai-memory` mutation survived because the test could reach the operator's real `ai-memory`, and the tests now use a PATH of fakes only | Planned | name | PARTIAL |
| HI-9 | The installed constitution is a verified copy: a tree that does not match the manifest, or holds a link, is never installed; the copy is verified before it replaces the old one; the old one is kept; an identical tree changes nothing. | `constitution_copy.rs` `install_constitution` | `constitution_copy/tests.rs` (5), `e2e.rs::install_and_uninstall_configure_each_agent_in_its_own_files` | each of 4 mutations (manifest check removed, always rewrite, previous deleted, hooks keep the checkout path) fails a test, run ad hoc | Planned | name | PARTIAL |
| HI-6 | `--install codex` never reads or loses the operator's `config.toml` (it holds credentials): the file outside the marked block is returned byte for byte, a duplicate table is refused. | `install.rs` `merge_toml_block`, `remove_toml_block` | `the_toml_block_leaves_the_rest_of_the_file_byte_for_byte`, `a_toml_file_the_block_cannot_safely_join_is_refused`, `install_then_uninstall_restores_what_the_operator_had` | duplicate-table and escape mutations fail a test, run ad hoc | Planned | name | PARTIAL |
| HI-3 | Codex hook events use the harness contract without assuming that text output proves success. | `hook.rs`; `codex_hook.rs`; `install.rs` | `shared_evidence.rs::a_response_that_carries_no_status_is_not_evidence_of_a_passing_run`; `hooks.rs::stop_explains_when_a_test_result_cannot_be_verified`; `codex_hook.rs` integration tests; real Codex 0.175.0 app-server observations in `docs/maturity/codex-check.md` | passing and failing commands carry no trusted status | **Run once, ad hoc**: removing `is_object()` makes the test fail | read | PARTIAL: one Codex version and platform; desktop UI not measured |
| HI-10 | A Codex approval applies only to its pending call and only after explicit affirmation; changed policy is rechecked and hook failures block on Codex 0.175.0. | `codex_hook.rs` `check`; `lib.rs` `with_codex_hook`; `install.rs` `codex_hooks` | `codex_hook.rs` integration tests: isolated tool list, concurrent approvals, cancellations, malformed and false answers, changed manifest, and separate denial reasons for decline, cancel and a client without approvals; installer test checks `onFailure` | a valid approval permits the same pending call | **Run once, ad hoc**: removing the affirmative-value check and replacing `onFailure: block` each fail their corresponding tests | read | PARTIAL: automated client and one real Codex app-server; hook trust and client coverage remain harness boundaries |
| HI-11 | Codex apply_patch paths, including move destinations, are checked before a question can be approved; custom CODEX_HOME configuration is guarded. | `hook.rs` `classify_tool`; `main.rs` `guarded_paths` | `hooks.rs::codex_patch_cannot_write_or_move_into_the_constitution`; `hook_guard.rs::every_way_to_write_what_configures_or_replaces_the_guard_asks` | ordinary patches follow the edit policy | **Run once, ad hoc**: removing patch path classification fails the protected-path test | read | PARTIAL: Codex patch syntax and one real Codex version; not an OS sandbox |
| HI-12 | A Codex `Stop` that owes checks asks a person; only an explicit `approve: true` lets the agent finish, and only a boolean `stop_hook_active: false` can block, so Codex's repeated Stop calls end after one block; a failing Stop hook never traps the session (`onFailure: continue`). | `codex_hook.rs` `check_stop`, `evaluate_stop`; `install.rs` `codex_hooks` | `codex_hook.rs::stop_with_checks_owed_lets_a_person_decide`, `stop_without_a_client_that_can_ask_still_sends_the_agent_back`, `stop_lets_go_unless_the_flag_proves_it_is_the_first_call`; `install/tests.rs` hook shape | a person who approves lets the agent finish | **Run once, ad hoc**: disabling the flag check makes the last test fail | read | PARTIAL: a probe MCP server under Codex 0.175.0 showed the hook runs, `block` is honored and, without the flag, 64 calls in 150 s (`docs/maturity/codex-check.md`); the form was only auto-cancelled in `codex exec`, an interactive Stop is not measured |
| HI-4 | A failed command never produces evidence on any harness. | `hook.rs` `run_is_known_to_have_succeeded`, `response_says_it_failed` | `a_test_run_that_failed_is_not_evidence_even_when_reported_as_a_post_tool_use` (5 signs), `a_response_that_carries_no_status_is_not_evidence_of_a_passing_run` (Codex's shape) | object-shaped successful runs still record | **Run once, ad hoc** for both checks | read | PARTIAL: `PostToolUseFailure` is still not handled; on Codex no run is evidence, passing or not |
| HI-5 | A hook failure of the harness itself (missing binary, exit 127) does not fail open. | harness behaviour; `install.rs` `codex_hooks` | Codex 0.175.0 missing MCP server with `onFailure: block` measured in `docs/maturity/codex-check.md` | — | — | n/a | PARTIAL: untrusted, disabled or undiscovered hooks and other harness versions are not covered |

## 15. Learned rules

A learned rule is a candidate for the operator. Nothing here is read by a decision.

| ID | Invariant / threat | Enforcing code | Adversarial test | Control | Mutation | Basis | Coverage |
|---|---|---|---|---|---|---|---|
| LR-1 | A learned target cannot be a predicate the constitution already defines, derives from or declares as an input, so a promoted rule cannot collide with or extend one. The bias file cannot set `reserved`. | `learned.rs` `reserved`, `parse_bias` (`deny_unknown_fields`); `veritas-learn` `Bias::checked` | `learned::tests::a_target_the_constitution_already_uses_is_refused`, `a_bias_file_cannot_set_the_reserved_list`; `learn_cli.rs::a_target_the_constitution_defines_is_refused_with_nothing_written` | the same data under a free name is learned | **Run by hand, 2026-12-24**: filling `reserved` with nothing, and inverting the `knows` filter, each fail those tests | mutation | STRONG |
| LR-2 | A report is only shown as checked when its id is the SHA-256 of its canonical text and its file name. An edited or renamed file is listed as invalid, never trusted. Integrity, not authenticity: whoever writes the state directory can write a consistent forgery. | `learned.rs` `read_one` | `learned::tests::a_report_edited_after_it_was_written_is_listed_as_invalid`, `a_report_under_another_name_is_listed_as_invalid` | `a_run_writes_one_report_named_by_its_id_and_the_list_checks_it` | **Run by hand, 2026-12-24**: skipping the comparison fails both tests | mutation | STRONG |
| LR-3 | `--learn` writes only `<state>/learned/<id>.json`; the constitution and its manifest stay byte-identical, a refused run writes nothing, and a dataset or bias file over its cap is refused before it is parsed. | `learned.rs` `run`, `read_capped`; `main.rs` `run_learn` | `learn_cli.rs::a_learn_run_writes_a_report_and_leaves_the_constitution_alone`, `learn_and_bias_go_together_and_alone`; `learned::tests::a_file_too_large_or_with_unknown_fields_is_refused` | the first test also shows the report is written | Planned | name | PARTIAL |
| LR-4 | `--promote-learned` only writes `<state>/proposals/<id>.md` and `.patch`; it never applies anything or touches `constitution/` or its manifest. It refuses a report that fails its id check, a report with no clause, and a head the constitution now uses. A clause cannot close the markdown fence (the fence outgrows any backtick run), so no text lands outside the `veritas` block. The 64-hex id check is an early refusal; `read_one`'s hash check also stops a path. | `learned.rs` `promote`, `render`, `patch` | `learned::tests::a_report_that_fails_its_id_check_is_not_promoted`, `a_head_the_constitution_has_since_defined_is_refused`, `a_clause_cannot_close_the_fence_and_put_text_outside_the_block`, `a_report_with_no_clause_proposes_nothing`; `learn_cli.rs::promoting_writes_a_proposal_and_leaves_the_constitution_alone` | `a_proposal_is_a_veritas_block_and_a_patch_that_git_accepts` (`git apply --check` is the oracle) | **Run by hand, 2026-12-24**: fixed-length fence, no head check and no validity check each fail their test; the hex check does not (redundant) | mutation | STRONG |
| LR-5 | The agent's `knowledge` op `learn` reads no file and writes nothing (not the state directory, not the epistemic store); its input is capped (64 KiB dataset, 8 KiB bias), its search budget is fixed and below the library's ceilings, and a bias that tries to set a limit is refused. Its answer is a candidate, `persisted: false`, and no entity is created. | `learned.rs` `run_inline`, `agent_limits`, `parse_bias`; `knowledge.rs` `run_knowledge` (before the store lock) | `learn_agent.rs::an_agent_gets_a_candidate_and_nothing_is_written`, `an_agent_cannot_raise_its_budget_or_send_a_large_input`, `a_hard_search_returns_within_its_fixed_budget` | the first test shows a valid call is answered | **Run by hand, 2026-12-24**: letting the agent set limits, giving it the operator's limits and dropping the input cap each fail a test. "Writes nothing" holds because `run_inline` has no path to write to; the test observes it, no mutation applies | mutation | STRONG |
| LR-6 | A learned rule, if it is ever recorded as `learned:<id>`, cannot reach `verified` on its own: its origin is `agent_declared` (untrusted), and an invented origin is refused as no origin. Nothing records such an entity yet, so this fixes the rule for when something does. | `epistemic.rs` `Ledger::check` (the `step_needs_trusted_origin` and origin checks) | `epistemic.rs::a_learned_rule_never_reaches_verified_on_its_own` | the same entity reaches `verified` with origin `computed` | **Run by hand, 2026-12-24**: disabling the trusted-origin check fails this test and `the_agents_word_never_verifies` | mutation | STRONG |
| LR-7 | A dataset exported from `decisions.jsonl` contains only decisions the operator labeled, and no recorded text: its predicates come from closed vocabularies (the constitution's `domain/2` actions, checks and outcomes, a fixed tool list, the source), anything else becomes `*_other`, and times, session tags, command shapes and consulted entities are left out. A label for a decision the record no longer has is refused, and so is a target the constitution uses. | `export.rs` `facts`, `vocabulary`, `export`; `decisions.rs` `Entry::id` | `export.rs::a_secret_in_any_recorded_field_never_reaches_the_dataset` (a secret in all ten fields), `a_label_for_a_decision_that_is_not_in_the_record_is_refused`, `a_target_the_constitution_uses_or_a_contradiction_is_refused` | `labeled_decisions_become_a_dataset_the_learner_can_use`; `learn_cli.rs::decisions_are_listed_labeled_exported_and_learned_from_with_the_real_binary` | **Run by hand, 2026-12-24**: emitting the raw outcome, tool or action, exporting every recorded decision, skipping the reserved-target check and ignoring a missing label each fail a test | mutation | STRONG |

## 4. Hypotheses from the mission

Status after reading the code. None is yet a *confirmed defect* until a failing regression test exists.

| # | Hypothesis | Status | Evidence so far |
|---|---|---|---|
| H1 | The external-command oracle misses a modified existing file | **Confirmed and fixed** in `3caff4f97`. The oracle now compares bytes; `sed -i` is the documented exception. 400 cases per program found no accepted line that rewrites a file. Test `the_oracle_detects_an_existing_file_rewritten_in_place`; mutation (names only again) is detected. | `options/tests.rs` lines around `accepted_commands_leave_no_trace`. Needs a failing test: run the oracle on a line that rewrites `in.txt` and see it pass. |
| H2 | Tests pass silently when an optional tool is missing | **Confirmed and fixed for the options oracle** in `3caff4f97`; Linux CI installs the tools and sets `VERITAS_REQUIRE_TOOLS=1`. **Not fixed**: `tests/jail.rs` and the sandboxed capability tests still pass silently without their tool. | The same module asserts `accepted >= 30` *inside* the helper, which does not run when skipped. |
| H3 | Agent-declared evidence can sustain a claim beyond its scope | **Open.** SC-1 to SC-5 close the specific routes tested. No test states the general rule, and `knowledge.rs` has no single admissibility function to test. | Needs an exploratory pass over `climb` and `justify_once`. |
| H4 | Harness events do not establish successful execution consistently | **Confirmed and fixed**, twice. First (`3caff4f97`): five failure signs were recorded as a passing run. Then, measured on a real Codex 0.175.0 session: a `npm test` that exited 1 arrived as plain text with no status and was recorded as `tests_passed`; only an object response without a failure sign is evidence now. Both mutations are detected. Not covered: `PostToolUseFailure`. | No test sends a failing `tool_response`. |
| H5 | The Observatory lacks a real-browser verification | **Confirmed.** The only page test is a static scan of the source for `innerHTML`, `eval` and inline script, plus a CSP header check. CSP is enforced by a browser; no test runs one. | `observatory.rs` line around `"innerHTML"`. |
| H6 | Guards are incompletely exercised through alternate entry points | **Open.** The hook is tested in process and through the binary; the guard's classification is reached by `--explain`, `decide` and the hook. No test asserts they agree for the same input. | Needs a differential test. |
| H7 | Surviving inference mutations expose unverified behaviour | **Known.** 21 survivors recorded in `baseline.md` (join bound, `lib.rs` 904 and 951, `parse.rs` 25 and 75-85). | Not yet re-run. |

## Verification commands

```bash
cargo test --workspace --no-fail-fast                      # everything below, 876 tests on 0.1.2
cargo test -p veritas-engine --test hook_guard --test hook_attack --test hook_props
cargo test -p veritas-engine --test shared_evidence --test semantic_audit
cargo test -p veritas-engine --test epistemic --test truth --test knowledge_e2e
cargo test -p veritas-engine --test observatory --test capability_cli --test jail
cargo test -p veritas-docs --test e2e --test integration
cargo test -p veritas-library
cargo mutants -p veritas-proof            # reproduces the IP-1 row; needs cargo-mutants
```

## Limits of this pass

- No mutation was run by a runner. Every `Mutation` cell says Planned, By hand or a past run.
- `Basis: name` rows were judged from names and the enforcing code's location. A name is not
  evidence of what a test asserts.
- The inventory is not exhaustive. Not yet examined: the `.mcp.json` registration, `--print-config`,
  `veritas-knowledge` as a standalone server, `--eval` scoring, and the fuzz targets' invariants.
- The absence of a found defect proves nothing about the code.
