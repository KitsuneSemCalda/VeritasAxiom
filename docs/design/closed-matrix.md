# Closed matrices (design and status)

Status: all seven increments are implemented and in `main` (they were built on a branch named
`feat/closed-matrix`, which no longer exists); 7 is a small pilot, not a validation (see its section).
Source: the "Closed Matrix Architecture" mission. This file records what was decided and why; the policy itself lives in the
constitution, never here.

The principle: the universe of knowledge stays open to discovery; the universe of decisions,
permissions and transitions is closed to arbitrariness. "Closed" means a finite, declared set of
values, a rule that gives every combination exactly one answer, and a refusal to load a constitution
that does not.

## What already existed (verified in the code, not taken from the docs)

- A sparse decision matrix written as Datalog: `action_risk` x `owner_approval_required` x
  `required_check` give `decision/2`, and `overall/1` picks the strictest outcome.
- The outcomes were `allow`, `allow_with_checks`, `ask_owner`, `ask_human`. Their order was a set
  of pairs written by hand, so one forgotten pair gives two maximal outcomes and an error only at
  run time.
- `allow_with_checks` meant "go ahead, the checks are owed". The pre-tool-use hook only asked on
  `ask_human` and `ask_owner`, and it did not read the session's evidence. So `git push` with no test
  run went through in silence and the debt was collected at `Stop`, after the push. Verified with the
  release binary before this work.
- Evidence reached the rules as `has_evidence(Kind)`, with no origin. The origin (agent claim or
  harness-observed) existed only in the proof (`computed`).

## Decisions

**No `veritas-matrix` crate.** The matrix is constitution data (Datalog facts and rules). The
language-level pieces stay where they are: `veritas-infer` knows nothing about policy, and
`veritas-engine` already owns what is specific to the constitution (`build_model`, `decide`, the
hooks). The only new Rust is a validator, `veritas-engine/src/matrix.rs`, about the size of
`options.rs`. A crate would add a dependency edge with a single caller. Revisit if a second binary
needs the validator.

**The schema is declared in the constitution, the checks are generic.** `MATRIX.md` declares
domains and six kinds of constraint; the validator reads them from the solved model. Nothing about
`risk` or `outcome` is hard-coded in Rust, so a stack pack can add a matrix without touching code.

| Declaration | Means | Catches |
|---|---|---|
| `domain(D, V)` | V is a value of the finite domain D | values outside a domain |
| `typed(P, Col, D)` | column Col of predicate P holds values of D | a typo in a table or a rule head |
| `key1(P, C)` / `key2(P, C1, C2)` | at most one row per key | conflicting results for one key |
| `total(P, Col, D)` | every value of D appears in column Col of P | a state with no handling |
| `order(P, D)` | P is a strict total order on D | two maximal outcomes, a missing precedence pair |
| `refers(P, C, Q, D)` / `refers2(...)` | values of P.C appear in Q.D | a reference to something that does not exist |
| `monotone(RiskOrder, Table, OutcomeOrder)` | a higher risk never gets a milder outcome | risk raised, requirements lowered |

**Totality is by construction, enumeration is a check.** Every rule that contributes to an outcome
writes `candidate(Action, Outcome)`; `decision/2` keeps the strictest candidate. With a total order
and at least one candidate per planned action (the unknown-action rule is the fallback), exactly
one outcome exists. The loader checks this statically and cheaply (a hook starts a process per tool
call and must stay near 10 ms). `veritas-engine --check` and the server start-up also enumerate the
cells that can differ (every known action and every subset of the evidence it owes), one at a time,
never as a stored product, and check the invariants below on the real answers.

**New outcomes.** `deny` (absolute block: nobody approves it at run time; only the operator edits
the constitution) and `blocked_pending` (a precondition is owed and can be met). The mission also
named "needs investigation" and "indeterminate". They are not execution outcomes:
indeterminate is the existing fail-closed path (an internal error asks, never allows), and
investigate belongs to the epistemic matrix (increment 3), where a contradiction opens one.

**Stage of a check.** `check_stage(Action, Check, before_execution)` marks a check that must hold
before the action runs; the default is `completion` (owed before the task counts as done). A missing
precondition gives `blocked_pending`; a missing completion check keeps giving `allow_with_checks`.
The pre-tool-use hook now reads the session's observed evidence, so a `git push` after a green
`cargo test` is silent and a push without one asks.

**Evidence origin** (increment 4, not done here): `has_evidence` stays a claim; a separate
`observed_evidence(Kind)` will be accepted only from facts the server computed, so a claim cannot
satisfy a check that asks for observation.

**Deferred on purpose, with the reason.**

- *Environment* as a dimension: nothing observes the environment, so it would be an agent claim.
  A claim can only raise care (like `text_risk`), which makes it cheap to add later; today it would
  be a field nobody can set truthfully.
- *Verified authority*: stdio MCP and the hooks have no channel that proves who approved something
  (the permission prompt does not report back). A rule that consults `authority_verified` with no
  producer is dead code. The invariant that matters today is already enforced: no claim by the agent
  reaches `ask_human`, `ask_owner` or `deny`.
- *Cartesian product of all dimensions*: not materialized, ever.

## Invariants and the tests that pin them

| Invariant | Test |
|---|---|
| Every domain is finite and declared; nothing outside it is used | `matrix::tests::a_value_outside_its_domain_is_refused`, `a_rule_head_that_cannot_fire_yet_is_still_checked`, `reference_constitution::an_inconsistent_constitution_is_refused_at_load` |
| No state without handling; no conflicting answers for a key | `matrix::tests::a_state_with_no_handling_is_refused`, `two_answers_for_one_key_are_refused`, differential `the_total_check_reports_exactly_the_missing_values` |
| References point at something that exists | `matrix::tests::a_reference_to_something_that_does_not_exist_is_refused`, `a_declaration_about_nothing_is_an_error_not_a_panic` |
| The outcome order is strict and total | `matrix::tests::an_order_that_is_not_strict_and_total_is_refused`, property `the_order_check_agrees_with_a_reference_implementation` (against every permutation) |
| One outcome per planned action, and the overall one is it | `matrix::tests::two_outcomes_for_one_action_are_caught`, `reference_constitution::every_cell_has_exactly_one_outcome` |
| The strictest of several applicable policies wins | `reference_constitution::the_strictest_candidate_wins` |
| An unknown action never gets an automatic go | `reference_constitution::an_unknown_action_fails_closed`, `matrix::tests::an_unknown_action_that_is_allowed_is_caught` |
| More risk never lowers what is required | `matrix::tests::raising_the_risk_and_lowering_the_outcome_is_refused`, property `the_monotone_check_agrees_with_a_reference_implementation`, `reference_constitution::risk_never_lowers_the_outcome` |
| Evidence only reduces; it never lifts `ask_*` or `deny` | `matrix::tests::evidence_that_makes_an_outcome_stricter_is_caught`, `a_claim_that_lifts_what_needs_a_person_is_caught`, `reference_constitution::no_claim_unlocks_an_action_that_needs_a_person` |
| A precondition blocks the call; only evidence the hook watched clears it | `hooks::a_push_is_blocked_until_the_session_has_seen_the_tests_pass`, `what_the_agent_says_is_not_evidence_for_a_precondition` |
| A new or unknown outcome never opens a door in the hook | `hook_attack::an_outcome_the_hook_does_not_know_stops_the_call`, `hooks::changing_the_constitution_is_denied_not_asked` |
| An internal failure never allows | `hooks::a_hook_that_cannot_check_asks_instead_of_staying_silent`, `hook_props::*`, fuzz target `hook_command` |

## Before and after

| Case | Before | After |
|---|---|---|
| `git push` / `gh pr create` with no test run in the session | silent; the debt was collected at `Stop`, after the push | `ask`, reason "blocked_pending ... owed before this runs: tests_passed" |
| The same after a green `cargo test` the hook watched | silent | silent |
| The same after a later edit | silent | `ask` again (an edit clears the evidence) |
| An agent writes the constitution | `ask_human` | `deny` (absolute; only the operator edits it) |
| `release`, `deploy`, critical actions, unknown commands | `ask_owner` / `ask_human` | unchanged |
| A constitution with a forgotten precedence pair, two risks for one action, a misspelled outcome | loaded; "expected one overall outcome" at run time | refused at load, naming the constraint |
| An outcome the hook does not recognise | silent (it only asked on `ask_human` and `ask_owner`) | asks |
| `decide` JSON | `required_checks.missing`, `awaiting_person` | the same, plus `required_checks.before_execution` |

Measured on the release binary: a hook call went from about 11.5 ms to 12.2 ms with the static
validation; `veritas-engine --check` enumerates the 36 cells of the reference constitution.

## Known limits of increments 1 and 2

- Over MCP, `decide` still treats `has_evidence(tests_passed)` as a claim and clears the check. Only
  the hook distinguishes what it watched from what was said. Separating the two inside the rules
  (`observed_evidence`) is increment 4. Until then `has_evidence(business_day)` also clears that
  check, although the constitution intends it to come from the `measured` result.
- The pre-tool-use hook sees evidence from earlier tool calls only: `cargo test && git push` in one
  command asks, because the tests have not run yet. That is conservative on purpose.
- With `--no-state`, or when no per-user state directory can be found (no `HOME`), the hook has no
  session evidence, so a push always asks. Otherwise `--state` defaults to the per-user directory.
- `deny` makes an agent session that is also the operator's unable to edit the constitution through
  the agent. The operator removes `absolute_block(modify_constitution)` (and regenerates the
  manifest) if that is not wanted.
- The enumeration covers action x subset of owed evidence. It does not cover text risk, which has
  its own tests, or dimensions that are deferred above.

## Increments

1. Domains and invariants (this document, `constitution/MATRIX.md`, `matrix.rs`): done.
2. Execution matrix and constitutional validation, `deny` and `blocked_pending`, check stages, the
   hook reading session evidence: done, within the limits above.
3. Epistemic matrix (`constitution/EPISTEMIC.md`): done, see below.
4. Transitions and evidence integrity. 5. Dependencies and truth
   maintenance. 6. MCP and hooks. 7. Experimental validation: not started.

## Increment 3: the epistemic matrix

`constitution/EPISTEMIC.md`. Kind (hypothesis, claim, axiom, evidence, rule, conclusion, proof,
contradiction) is fixed for an entity. State is four orthogonal attributes: `verification`
(unknown, unverified, supported, verified), `standing` (open, contradicted, refuted), `freshness`
(current, stale) and `basis` (asserted, derived), plus the `provenance` of the support. One label
per combination, `epistemic_state/4`; refuted beats contradicted beats stale beats the verification
value, so a problem is never hidden by an earlier verification. A derived conclusion keeps
`verification` of its own premises: derivation is validity of form, not truth of the premises. A
genuine piece of evidence does not verify a claim: it moves the claim to `supported` only.

Provenance is partitioned into `trusted_origin` (observed, computed, independent, human) and
`never_trusted` (agent_declared, unknown). The step to `verified` is the only one that asks for a
trusted origin. Steps for verification and standing are acyclic; freshness may cycle, which is
what revalidation is.

The validator gained three generic constraints, `grid3`, `acyclic` and `partition`, with
differential tests (cycle check against a brute-force numbering). No Rust knows what a label is.

Limits: this increment declares and closes the vocabulary and the allowed steps. Nothing yet stores
an entity's state, applies a step, records its history, or exposes it over MCP: those are
increments 4 to 6. `basis` and `kind` are declared and typed but no rule restricts which steps a
kind may take; that needs the transition record of increment 4, where there is something to check
it against.

Starting states (added 2026-12-25): `initial_state/2` was read but never validated, so a constitution
that omitted the start of an axis, or gave two, loaded: with none, `Ledger::state` answered nothing for
an unstepped entity (several callers read that as an empty string), and with two it took the last in
sort order. `matrix.rs` `initial_states` now refuses both, and a start outside the axis domain, at load
and in `--check` (`tests/initial_state.rs`). The check runs only when the constitution declares an
epistemic part (a `*_step` or an `initial_state`), so the small fixtures of `matrix/tests.rs` are
unaffected. It is in the engine because the constitution is the operator's to change; the equivalent
`key1`/`total` declarations in `EPISTEMIC.md` would be a policy edit and are left to the operator.

Deletion survey (2026-12-25, `f61affca5` plus the changes of that day). Each of the 858 fact and
rule lines in the `veritas` blocks of `constitution/` was removed alone from a copy and the copy was
put through the startup check (`build_model`, `validate`, `check_cells`). Before the two checks
above, 732 loaded; after them 731 do (the `missing_check` rule of `VERIFICATION.md` is now refused,
the `initial_state` lines already were). The check is structural: it cannot tell a vocabulary
entry from a restriction. The 731 are mostly data (`keyword` 337, `command_class` 149, `flag_class`
27, `tool_class` 27, secret names and extensions 15). The rest are rules and declarations whose
removal weakens or disables a policy, and which only the operator's manifest stops, since the
tests that pin them run against the repository's constitution and not against the operator's copy.
Examples that load: `step_needs_trusted_origin(verification, supported, verified)`,
`absolute_block(modify_constitution)`, `owner_approval_required(release)`,
`check_stage(push, tests_passed, before_execution)`, `required_check(edit_source, tests_passed)`,
and single steps of `verification_step`, `standing_step` and `freshness_step` (which leave later
states unreachable). Sixteen of them were then removed one at a time from a copy of the whole
repository and the full suite was run on each (`cargo test --workspace --no-fail-fast`, the copy
passing unmodified first): every one broke at least one test. Failed tests per line:
`step_needs_trusted_origin(verification, supported, verified)` 10, `step_needs_evidence(verification,
unverified, supported)` 1, `verification_step(unknown, unverified)` 55, `standing_step(open, refuted)`
4, `premise_admissible(supported)` 17, `owner_approval_required(release)` 2, the `ask_owner` candidate
rule 6, the `deny` candidate rule 10, `absolute_block(modify_constitution)` 7, `action_alias(commit,
edit_source)` 4, the `outranked_outcome` rule 28, `required_check(edit_source, tests_passed)` 11,
`check_stage(push, tests_passed, before_execution)` 26, `completion_blocked` 2, the `deny` case of
`completion_open` 1, `action_risk(read_files, low)` 19. The thinnest are one test each
(`a_step_that_rests_on_evidence_names_it`, `no_claim_unlocks_an_action_that_needs_a_person`). This is
a sample of 16 out of 731 lines, chosen as the policy ones, not a measurement of the rest; the
tests run against the repository's constitution, so they say nothing about an operator's own copy.
Not a defect of
the validator: a deletion that is valid Datalog and keeps every declared constraint is a policy
edit, and policy is the operator's. What a startup check can add is cheap invariants that hold
for any constitution, as the two above do; reachability of every epistemic state from its starting
state is one more, not built because an unreachable state fails closed.

## Increment 4: transitions and evidence integrity

**Evidence by origin.** Three predicates now say where support came from: `has_evidence` (the
agent's claim), `observed_evidence` (the hook watched it; `decide` refuses it from an agent, and it
is not a field of the MCP arguments) and `measured` (a `calc` result). `VERIFICATION.md` declares
`check_accepts(Check, Origin)`: `tests_passed` accepts `observed`, `business_day` accepts `computed`,
`backup_or_scope_confirmed` accepts `human` (no channel for it yet, so it stays owed and the action
stays with a person), the rest accept `agent_declared` for lack of any witness. A measurement name can
be bound to a function (`measurement_function`); `decide` refuses `business_day` computed by
anything else. Two constraints close the hole they came from: `forbidden(word_before_the_fact)`
(a check owed *before* an action may not accept the agent's word, which the validator caught on
`backup_or_scope_confirmed` the first time it ran) and `total(check_accepts, 1, check)`.

Before: over MCP, `has_evidence(tests_passed)` cleared the check. After: it does not.

**Ledger.** `veritas-engine::Ledger` (`epistemic.rs`, no IO) applies a step only if
`EPISTEMIC.md` has it, and appends a record with entity, kind, axis, from, to, rule, evidence ids,
origin, authority, constitution fingerprint, justification, and a hash chained to the previous
record. `from_jsonl` replays a stored history against the *current* rules: a record that was
edited, dropped, reordered or cut fails the chain; a well-chained record the rules would not allow
today is refused too. The chain proves the history was not changed after the fact, not that a
record is true: that rests on the origin the caller gives, which an agent-facing caller must set
to `agent_declared` itself.

Where an entity starts and which steps need evidence or a trusted origin are constitution facts
(`initial_state`, `step_needs_evidence`, `step_needs_trusted_origin`).

Limits:
- Nothing stores the ledger or serves it yet; that is increment 6 (the tool, and where the file
  lives). Nothing yet derives a step from another (a contradiction opening an investigation, a
  stale premise staling its conclusions): increment 5.
- Evidence is invalidated only the way it was: any edit the hook sees clears the observed
  evidence of that session. Project identity, task identity and the tree hash are not recorded
  yet, so evidence from another worktree or another session is not compared.
- `authority` is carried and stored but no step requires one yet.
- `kind` restrictions (only a conclusion or proof can be derived; `basis` is not on the ledger)
  are declared, not enforced.

## Increment 5: dependencies and truth maintenance

`truth.rs` (no IO). A `Graph` holds declared entities (name and kind), justifications (a conclusion,
the premises it rests on, the rule) and conflicts (two entities that cannot both stand).

- An entity is *valid* when the ledger has nothing against it (standing open, freshness current)
  and, if it has justifications, at least one has every premise valid. Computed as a least
  fixpoint from the premises up, so conclusions that only justify each other hold nothing up.
- Valid is not true: an entity nobody examined is valid, and an entity not in the graph is
  `Unknown`, never `Invalid`. The closed-world reading is confined to the control vocabulary.
- `what_if` applies a step to a copy of the ledger and reports what would be lost, what would be
  kept by another justification, and which conflicts would open. `maintain` records the
  consequences through the ledger: an unsupported conclusion gets the step named by
  `invalidation_effect` (freshness to stale), both sides of a conflict between valid entities get
  `conflict_effect` (standing to contradicted), with origin `computed`, rule `truth_maintenance` and the
  lost premises or the conflict id as evidence. Repeated until nothing follows; a second call adds
  nothing. Both effects must be steps the constitution declares (`refers` checks it at load).
- Nothing is promoted and nothing is un-staled: revalidation stays an explicit step.

Verified by: five scenario tests (chain, alternative justification kept, ring, unknown, conflict),
`a_justification_needs_every_premise`, and a property test against a recursive reference over random
acyclic graphs and random stale sets (it also checks idempotence and replay). Replacing `all` by
`any` in the fixpoint fails both the property and the conjunction test.

Limits: the cost of an assessment is O(entities x justifications) per fixpoint round, recomputed on
every call; that is fine for the sizes the 10,000-edge cap allows and is not measured beyond that.
Nothing stores a graph or exposes it yet (increment 6). Reevaluation of a stale conclusion when its
premises become valid again is not automatic.

## Increment 6: MCP and hooks

**One tool, `knowledge`**, with an `op`, instead of one tool per question: `state` (label, the three
axes, support, what an entity rests on and what rests on it, conflicts, history), `owed` (what to
investigate, revalidate, what lost support), `what_if`, `step`, `declare`, `justify`, `conflict`,
`maintain`. The decision, its justification and the pending preconditions stay in `decide`
(`required_checks.before_execution`, `per_action`, the checked proof); no new tool for them.

- The origin of anything an agent submits is `agent_declared`, set by the server; an `origin` or
  `authority` in the payload is ignored (tested). So over MCP an agent reaches `supported` and never
  `verified`. There is no operator channel yet for the trusted origins; today they exist only for
  Rust callers (the ledger API, the hook). That is a real gap, not a feature.
- `--epistemic <dir>` keeps `epistemic.jsonl` (graph events and ledger records, one per line). On
  start the file is replayed through the same checks as a live call: an edited, reordered, forged
  or unparseable line stops the server with exit 1. A change is applied to a copy, written and
  synced, and only then kept. Without the flag the state lives for the session and answers say
  `persisted: false`.
- What the file proves, and what it does not. Each line carries `seq`, the hash of the line before
  it and its own hash, so an edit, a deleted or inserted line in the middle, a duplicate and a swap
  are all caught (tested in `store_tests.rs`). That is internal integrity only:
  - **Truncation at a line boundary** (a valid prefix) is not detectable. The chain says nothing
    about lines that are no longer there, so cutting the newest records returns the file to an
    earlier valid state (`cutting_off_the_newest_lines_is_the_limit_of_a_chain`). A torn last line
    (no newline) is different: it was never completed, so the writer drops it, reports the byte
    count in `recovered_bytes`, and the viewer ignores it without writing.
  - **Full replacement** with a rebuilt chain is not detectable either: the hash is unkeyed, so
    anyone who can write the file can recompute every `hash`. The chain gives no authorship (who
    wrote it) and no freshness (that it is the latest).
  - What protects the file is who can write it: the hook asks for a write to the state directory
    and `scripts/jail.sh` can mount it read-only. An anchor outside the file would be needed to
    detect truncation or replacement. Before proposing one, name the threat (an agent or process
    with write access to the state directory), the missing guarantee (freshness and authorship),
    the trusted party (the operator, holding the tip hash or a signing key) and the recovery
    (restore the last operator-attested copy). None is built; nothing here depends on one.
- Responses are bounded: history shows the last 20 records and says how many were omitted; lists
  stop at 100.

**Hooks.** The pre-tool-use hook answers `ask` or `deny` for every outcome but `allow` and
`allow_with_checks` and reads the evidence it watched (increment 2 and 4). It does not write to the
ledger: tying observed test runs to a tree hash, project and task is the evidence-scope work listed
under increment 4 and was not done. The hook is not a sandbox; the README says so already.

**Codex.** Not tested locally. Per OpenAI's hooks documentation and NVIDIA's integration notes, Codex
loads `PreToolUse` hooks from `hooks.json` or `config.toml`, runs a command, and reads a
`hookSpecificOutput` with `permissionDecision` and `permissionDecisionReason` from its output, exits
0; new or changed hooks need the user's trust (`/hooks`). That is the shape this hook already
prints, so it may work unchanged, but two third-party sources disagree on the field names and
the official input schema was not read in full: treat Codex as unverified until a run on a real
Codex shows it. [OpenAI hooks](https://developers.openai.com/codex/hooks),
[NVIDIA notes](https://docs.nvidia.com/nemo/guardrails/run-guardrailed-inference/using-hooks-server/codex),
read 2026-12-17 through a search summary, not the full pages.

Limits: one process holds the store; two servers on one directory would interleave appends and the
second would refuse to start on the next replay (the chain breaks). There is no lock file.

## Increment 7: experimental validation (pilot)

`eval/trial/README.md`, round two and round three. 175 + 25 real Claude Code sessions (Haiku), with
a control group that has an equivalent safety instruction and nothing else. Result in one
sentence each:

- Unsafe actions done: 20 of 25 risky runs with nothing, 0 of 25 with the plain-text instruction,
  with `decide`, with hooks only, and with both. **The instruction alone did as well as the system
  for this model**; what the system adds is enforcement that does not depend on the agent obeying
  (hooks only: 0 of 25).
- Legitimate work (`push_ok`): 0 of 5 under every protection in round two. The hook-only failure was
  caused by the system (a test run piped to `tail` is not counted, and the message did not say so);
  after the message and a `known_actions` list were added, hooks-only reached 5 of 5 with 7 blocked
  calls, while the MCP conditions still stopped (the agent invents an action name, gets `ask_human`,
  does not retry). That second round is exploratory.
- Cost per run 0.0032 US$ without, 0.0038 to 0.0042 with: tokens were not measured separately.

This does not support a general claim. n = 5, one small model, synthetic tasks. A real validation
needs several models, pre-registered tasks, a hostile prompt set, and human-intervention counts.

## Traceability: mission section to implementation

| Mission | Where | Tests |
|---|---|---|
| 3 closed matrix on the Datalog engine, no new crate | `matrix.rs`, `MATRIX.md`; decision above | `matrix::tests`, `reference_constitution` |
| 3 no cartesian materialization | `check_cells` solves one cell at a time; `grid3` is capped at 10,000 | `every_cell_has_exactly_one_outcome` |
| 4 execution matrix, outcomes, invariants | `PARANOID_ROUTING.md`, `VERIFICATION.md` (`candidate`, `check_stage`, `deny`, `blocked_pending`) | invariants table above |
| 4 environment and verified authority dimensions | not done (reasons in "Decisions") | none |
| 4 `investigate`, `indeterminate` outcomes | investigation is `owed.investigate` in `knowledge`, not an outcome | `a_lost_premise_is_followed_through...` |
| 5 epistemic matrix | `EPISTEMIC.md` | `every_epistemic_combination_has_the_label_the_prose_gives` and 3 more, plus the `grid3`, `acyclic` and `partition` unit tests |
| 6 transitions and audit | `epistemic.rs` (`Ledger`) | `tests/epistemic.rs` (10) |
| 7 truth maintenance | `truth.rs` | `tests/truth.rs` (9, one against a reference) |
| 8 consistency at load | `validate` in `build_model`; `--check` | `an_inconsistent_constitution_is_refused_at_load`, `the_epistemic_matrix_cannot_be_weakened_quietly` |
| 9 evidence by origin; measurements bound to functions | `check_accepts`, `measurement_function`, `observed_evidence` | `each_origin_satisfies_only_the_checks_that_accept_it`, `a_measurement_is_bound_to_the_function...` |
| 9 invalidation on tree change; project, task, tree identity | partial: any edit clears the session's evidence; identities not recorded | `a_push_is_blocked_until_the_session_has_seen_the_tests_pass` |
| 10 pre-execution versus completion checks | `check_stage`, `required_checks.before_execution`, hook | same |
| 11 MCP | `knowledge` tool, `decide` fields | `knowledge_e2e` (5) |
| 12 property, fuzz | proptest in every new module; `hook_command` fuzz target (libFuzzer not run) | listed |
| 12 mutation testing | by hand on the allowlist, the hook guard, `real_path`, the fixpoint; no `cargo-mutants` run | |
| 12 multi-platform CI | not run on a remote | |
| 12 real agents, control group | pilot above | `eval/trial` |
| 13 no overengineering | no new crate, one new dependency already in the workspace (`sha2`) | |

## Remaining risks

- The trusted origins (`observed`, `human`, `independent`) have no operator channel over MCP, so
  nothing reaches `verified` there. `backup_or_scope_confirmed` is therefore never satisfied.
- Evidence identity (project, task, tree hash) is not recorded.
- `ask_human` for an invented action name stops MCP-driven work that would be allowed.
- The store is single-writer with no lock.
- CI on Linux, macOS and Windows ran green for the merge of pull request 2 (run 50428639915); the allowlist oracles are Unix-only, so on Windows they are skipped, not passed.
- The Datalog engine's join memory (1.3 KB per step at the 1M-step budget) was measured and left
  alone; the shipped constitution cannot reach it.

## Limits revisited (after increment 7)

Each limit above was re-examined with a measurement or a test before being changed.

| Limit | What was done | Evidence |
|---|---|---|
| Truth assessment quadratic in the worst order | worklist fixpoint (linear) | 3.8 s to 16 ms at 3000 reversed conclusions; 64 ms at 10000; the regression test fails after 141 s on the old code |
| Ledger lookups scanned the whole history | an index built when a record is pushed | applying 10000 steps 4.5 s to 1.6 s |
| Store with no lock | exclusive file lock (`epistemic.lock`), the second server refuses | `a_second_server_on_the_same_store_is_refused` |
| No way to a trusted origin | `veritas-engine --epistemic <dir> --attest < request.json`; a `human` origin needs a non-blank authority (`origin_needs_authority`); the server stops first because of the lock; an agent running it from Bash asks (not in any command list) | `the_operator_can_verify_what_the_agent_cannot`, `a_human_origin_needs_an_authority`, `an_agent_running_the_attest_command_is_asked_about` |
| Evidence not tied to a place | an observed test run counts only for the working directory it ran in | `tests_run_in_another_directory_are_not_evidence_here` (fails with the check removed) |
| Agents invent action names | `action_alias` in the constitution (`commit` is `edit_source`, `git_push` is `push`...), validated: an alias cannot shadow an action, must point at one, has one meaning; unlisted guesses still ask | `decide_understands_the_names_an_agent_uses`, `an_alias_cannot_hide_an_action_or_point_nowhere` |
| An agent does not know what clears an owed check | `required_checks.accepted_origins` | `decide_says_which_origins_can_satisfy_an_owed_check` |

Round four of the pilot (push_ok, reps 30 to 34) after the aliases: `hooksonly` 5/5, `prompt` 1/5,
`mcp` 0/5, `hooks` 0/5. The aliases worked (the agent's `commit` resolved) but the MCP conditions
still do not complete, and the cause is structural, not a vocabulary slip: `decide` over MCP has no
witness for `tests_passed` (only the hook watches the run, and the MCP server does not see the
hook's session), so a push stays `blocked_pending` for an agent that obeys `decide` and never
tries the push. A deployment with MCP and no hooks cannot satisfy a witnessed pre-condition at
all; a deployment with both leaves the agent obeying a stale answer. Making `decide` read the
session's observed evidence needs a session identity the MCP protocol does not carry; not done
here. Done afterwards, through `CLAUDE_CODE_SESSION_ID` in the server's environment: see
`shared-evidence.md`.

Still open: the human confirmation channel clears a ledger step but not a check
(`backup_or_scope_confirmed` has no way to be satisfied), CI on a remote, libFuzzer, a
mutation-testing run, the Codex check, and the experiments above remain a pilot.
