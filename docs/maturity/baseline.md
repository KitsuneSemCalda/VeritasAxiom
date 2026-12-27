# Baseline and findings (2026-12-19)

What was measured, with the command that measures it, and what is still unknown. Nothing here is a
maturity grade: each line is a result or a gap.

## Reconciliation (2026-12-24)

The sections below keep their dates. Some of what they say has since changed, and is listed here
instead of rewritten:

- `decide` results are now persisted (`crates/veritas-engine/src/decisions.rs`; the Observatory
  shows them) and capability discovery exists (`capability.rs`, `docs/design/capability-discovery.md`),
  so "Open" item 1 and the sentence under *Repository state* that says neither exists are out of date.
- A tenth crate, `veritas-learn`, exists, with `veritas-engine --learn`, `--promote-learned` and a
  read-only `learn` operation. Its measurements are in *Learner* and *Learning with recursion*
  below; its boundaries are LR-1 to LR-6 in `docs/security-boundaries.md`. It is **implemented and
  tested**; it is **not demonstrated** on real data: only synthetic datasets (grandparent, ancestor,
  chains) have been run.
- Join planning in `veritas-infer` and connected clause ordering in the learner are in (see
  *Join order*); coverage uses `Model::holds`.
- The Codex exit status and the unmeasured crates in "Open" were not rechecked in this pass. The
  surviving `veritas-infer` mutants were rerun on 2026-12-25 (see *Test quality*).

## After P6 to P11 (2026-12-27, `2f9fda180` plus the working tree)

Linux 7.3.10, 8 threads, Rust 1.95.0. Working-tree results, not a commit's; no CI run was observed.

format check and clippy: clean. Workspace tests: 1280 passed, 0 failed, 2 ignored (1250 before this
work). `scripts/observatory-browser.mjs`: all checks passed. Boundary mutations OB-*: 12 of 12
detected, OB-5.1 only after its test was fixed. Not run: cargo-deny (not installed), gitleaks (its
local shim fails), fuzzing, macOS and Windows.

**Latency** (`scripts/bench-decide.py`, release build, 32 MiB synthetic tree, median of 21 calls in ms;
"before" is the build of `2f9fda180`, the two "after" columns are two runs):

| Case | Backlog's figure | Before | After | After |
|---|---|---|---|---|
| `decide`, state disabled | 6.52 | 4.49 | 4.30 | 4.06 |
| `decide`, empty session evidence | 101.53 | 4.97 | 4.36 | 4.45 |
| `decide`, observed test run | 197.67 | 86.91 | 91.73 | 88.84 |
| the same, with the activity log | | | 90.49 | 88.18 |
| hook process, `git status` | | 102.37 | 111.58 | 107.90 |
| the same, with the activity log | | | 106.94 | 108.07 |

The backlog's figures come from an earlier session, so read them for the size of the change: with
no evidence the tree is not read, and with evidence it is read once instead of twice. Runs of one
build differ by up to 30% on this machine (one run of the old build gave 117 ms for the third case), so
the 5 ms the hook gained is not shown to be real, and the log's cost is below what this can measure.
What is left is reading the tree, which is what lets an unseen edit invalidate evidence.

**Workspace graph.** Unchanged and acyclic; `proof`, `calc`, `infer` and `docs` depend on no workspace
crate. The activity log is in `veritas-knowledge` because both servers already depend on it.

## Baseline of the ten crates (2026-12-24, revision `a48a6ec3d`)

Taken for the backlog's Baseline item. Linux 7.3.10, rustc and cargo 1.95.0 (the pinned
toolchain). The only dirty path was `todo.md`, the backlog itself.

**Commands and results.** `cargo fmt --all -- --check`: clean. `cargo clippy --workspace
--all-targets -- -D warnings`: no warning. `cargo test --workspace --no-fail-fast`: 1063 passed,
0 failed (every test binary reports ok; the tests that skip a program that is not installed are
counted as passed by cargo, so this number does not say how many ran their oracle). Not run in
this pass: CI on macOS and Windows, cargo-deny, the secret scan, fuzz targets, the constitution
check against the operator's manifest, mutation runs, client versions of Claude Code and Codex,
peak memory.

**Workspace graph** (`cargo metadata --no-deps`, workspace edges only; dev-dependencies are none
between workspace crates):

| Crate | Depends on (workspace) | Effects found in `src/` |
|---|---|---|
| `veritas-calc` | none | none |
| `veritas-infer` | none | none |
| `veritas-proof` | none | none |
| `veritas-classify` | infer | none |
| `veritas-learn` | infer | none |
| `veritas-docs` | none | files (confined writes) |
| `veritas-constitution` | docs | reads the tree and the manifest |
| `veritas-library` | docs | files and SQLite |
| `veritas-knowledge` | constitution, library | stdio MCP |
| `veritas-engine` | calc, classify, constitution, infer, knowledge, learn, library, proof | stdio MCP, state directory, subprocesses (git, a sandbox), the loopback Observatory |

The graph has no cycle. `veritas-proof` has no edge to `veritas-infer`, so a bug in the engine
cannot also hide in the checker (the representation of proofs is deliberately duplicated there).
A search of `infer`, `proof`, `calc`, `classify` and `learn` for `std::fs`, `std::net`,
`std::process`, `std::env`, clocks, `tokio` and `File::` found nothing outside tests. That is a
text search, not a proof of purity. The one composition point is `veritas-engine`.

**Owners of an effect.** Constitution and manifest: the operator writes, `veritas-constitution`
verifies, nothing else reads them. Rules: `infer` deduces, `proof` checks, `engine` composes.
State directory (decisions, ledger, evidence, capability registry, learned reports, proposals,
datasets): `veritas-engine` only. Library entries: `veritas-library`; an agent's proposal waits in
`pending/` until the operator approves it. Candidate rules: `veritas-learn` computes, the engine
stores the report, only the operator changes the constitution.

**Not covered here.** The per-entry-point request traces the backlog asks for (MCP, hook, CLI)
were not redone; the existing tests and the earlier sections cover parts of them. No finding is
reopened by this pass.

## Repository state

- Branch `feat/shared-evidence`, one commit ahead of `origin/feat/shared-evidence`
  (`04d1aecd7`, not pushed). Pull request 2 (this branch up to `9205875ff`) is merged into
  `origin/main`; local `main` is 26 commits behind it. `dev` is a branch inherited from ai-memory.
- The work of this session is uncommitted (about 25 files): see `git status`.
- Not available on this machine: VeritaSkills, OmaMovie, GoDB, FoxynBSD (only VeritasAxiom and
  VibeDevBox are under `~/Projects`). Codex 0.175.0 is installed and has `~/.codex/hooks.json`.
- The Capability Discovery and Capability Registry named in later missions do not exist in the
  repository. `decide` results are not persisted anywhere, so there is no decision history to draw.

## Reproducible baseline

| Check | Command | Result |
|---|---|---|
| format, lint | `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings` (pinned 1.95) | clean |
| tests | `cargo test --workspace --no-fail-fast` | 935 passed, 0 failed, 78 suites (2026-12-21, tree with the uncommitted Codex Stop work) |
| dependencies | `cargo deny check` | advisories, bans, licenses, sources ok |
| secrets | `gitleaks detect --config .gitleaks.toml` | no leaks in 5630 commits |
| fuzz | `cargo +nightly fuzz run <t> -- -max_total_time=45` for 8 targets | no crash |
| matrix | `veritas-engine --check` | 40 cells, no violations |
| remote CI | run 50428639915 (merge of PR 2) | green on Linux, macOS, Windows; fuzz green for 8 targets |

Not measured: Windows and macOS for the changes made after that run; the `--eval` accuracy against
an independent labeling; any comparison with and without VeritasAxiom beyond `eval/trial`.

## Routing and decisions on labeled data (2026-12-26, todo P4)

Method and the full tables are in [`docs/design/corpus.md`](../design/corpus.md). **There is no
independent evaluation set, so there is no verdict against the 85% / 95% / 2% targets.** What was
measured: the operator's 60 requests (regression) 73.3% skill, 76.7% risk, 1 underestimate; 172
model-written English and Portuguese requests (not independent) 22 of 28 skills and 20 of 28 risks
on the test part with 5 underestimates, 13 of 20 and 10 of 20 on the adversarial part with 10
underestimates; 39 decision cases, 37 as the constitution says, none blocked in error, two
adversarial requests let through by text alone. Learned word rules (102 training requests) are worse
than the keyword list on every part but one cell of one request. Peak memory of the largest
report run was 17 MB.

## Test quality (mutation testing, `cargo-mutants`)

Counting tests says little: the commit that added `tests/{unit,integration,e2e}.rs` to every
library crate added 4661 lines. Mutation testing asks whether they detect a changed program.

- `veritas-proof` (the independent checker): 52 mutants, 47 caught, 3 unviable, **2 survived**
  (constant and wildcard matching in `unify`). Two tests were added; a rerun of the 7 `unify`
  mutants gives 7 caught.
  Full rerun on 2026-12-25 (working tree on `f61affca5`, cargo-mutants 27.1.0, 52 of 52 tested, exit 0):
  48 caught, 4 unviable, **0 survived**, 0 timeouts. It says nothing about graphs the checker is never
  given (see the open item on omitted negative dependencies in `todo.md`).
- `veritas-infer`: 222 mutants, 156 caught, **21 survived**, 21 unviable, 24 timed out (11 minutes).
  8 survivors are in `Program::join`, the memory bound added in `04d1aecd7` (the `max_steps / 8`
  comparison and the `&&` and `!` around it); 13 are elsewhere in `lib.rs` (lines 904, 951) and in
  `parse.rs` (lines 25, 75-85). The engine's tests therefore leave real behavior of the engine and
  its parser unchecked. A timeout is counted by the tool as a detection, not as proof of one.
- Other crates: not run.

### Rerun of the `veritas-infer` mutants (2026-12-25, `f61affca5` plus working-tree tests, Rust 1.95.0)

`scripts/mutants.sh -p veritas-infer` (cargo-mutants 27.1.0, 2 jobs, 60 s timeout, 4 GB cap). The
crate now has 277 mutants (222 in the first run). The first run stopped after 219 of them without
an error in its log, so the 58 untested ones, all in `parse.rs`, were run again with `--file`.
Results are by file; nothing was rerun on `lib.rs` after the new tests below.

| File | Mutants | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| `lib.rs` (first run, before the new tests) | 150 | 120 | 6 | 4 | 20 |
| `parse.rs` (second run, with all new tests but `every_anonymous_variable_is_distinct`) | 127 | 109 | 1 | 8 | 8 |

`parse.rs` also has one mutant (`59:32`, `+` to `-`) that the tool labels `Failure` although its
test run failed (exit 101, 22 tests): counted as detected, the label is unexplained.

Disposition of the 7 survivors:

| Mutant | Disposition |
|---|---|
| `lib.rs:224` `\|\|` to `&&` in `usable` | Real: a literal without arguments was planned as unusable. Killed by `a_literal_without_arguments_is_joined_as_soon_as_it_can_be_looked_up` (seen to fail with the mutation by hand). |
| `lib.rs:1143` guard in `render_rule` | Real: `_` printed as its internal name. Killed by `a_rule_with_an_anonymous_variable_renders_it_as_an_underscore` (seen to fail by hand). |
| `parse.rs:208` `+=` to `*=` in `Parser::term` | **Real defect class**: every `_` would get the same name, so `q(_, _)` would require equal arguments. Killed by `every_anonymous_variable_is_distinct` (seen to fail by hand). |
| `lib.rs:668` `!=` to `==` in `Program::join` | Judged equivalent, not proven: the first literal never moves, so the mutant only makes `reordered` always true. On an unreordered plan that picks the least premises instead of the first found, and both are the same because the tables are sorted. `plan.rs` compares planned and written proofs and did not distinguish them. |
| `lib.rs:782` `<` to `<=` in `Program::join` | Judged equivalent, not proven: equal premises give the same binding, so the same rule and absences. |
| `lib.rs:1096` `>` to `>=` and `==` in `stratify` | Equivalent in verdict (the same programs are accepted and refused). Only the predicate the error names changes: `p` against `q` for `p :- not q. q :- not p.`, both on the cycle. Not pinned, since the choice is incidental. |

The earlier survivors in `parse.rs` (lines 59, 97, 98) are caught by `a_colon_without_a_dash_is_a_syntax_error`
and `a_newline_inside_a_string_counts_as_a_line`. Of the eight `Program::join` survivors of the
2026-12-22 run, six are caught by assertions (`the_partial_binding_bound_is_exact_at_its_edge` and the
step edge tests), one times out (`709`, the step counter) and the last two are the equivalents above;
the old line numbers moved, so this mapping is by function and mutation, not by line.

Timeouts (4 in `lib.rs`, 8 in `parse.rs`) are mutants that loop (`i += 1` to `i *= 1` in the lexer,
the step counter in `join`, the fixpoint test in `stratify`). The tool counts a timeout as a
detection; that does not show that an assertion failed, so they are kept apart here. Workspace
after these tests (`cargo test --workspace --no-fail-fast`, 1.95.0): 1,092 passed, 0 failed, 1 ignored.

## Inference performance (`cargo run --release -p veritas-infer --example bench`)

Medians of five runs (three for `--scaling`), one machine, 2026-12-22. Semi-naive against the naive
reference; both give the same answer count in every workload (the example asserts it).

| Workload | Answers | Semi-naive before | Semi-naive after | Naive (unchanged) |
|---|---|---|---|---|
| chain 150, linear recursion | 11 325 | 111 ms | 39 ms | 11.6 s |
| chain 40, doubly recursive | 820 | 51 ms | 20 ms | 111 ms |
| join 400 x 400 on 50 keys | 3 200 | 14 ms | 8.4 ms | 26 ms |
| negation over reach, 600 nodes | 597 | 1.8 ms | 1.6 ms | 2.6 ms |

Scaling on the linear chain (`--scaling`): nodes 75, 150, 300, 600 took 17, 105, 700 ms and 5.6 s
before (about n^2.7 while the answers grow as n^2), and 3, 12, 64 and 361 ms after.

Cause, read in `Program::join`: for every partial binding the join scanned the whole table of the
next literal. The tables are sorted maps, so a known first argument is one contiguous range. The fix is
that range lookup on the semi-naive path only; the naive evaluator still scans and stays the reference.
Not done, because nothing measured asks for it: indexes on other columns, symbol interning, or avoiding the clone of the premises per candidate (the remaining cost grows as about n^2.5).

### Join order (2026-12-24)

`Program::solve` now plans the order in which the positive literals of a body are joined; the naive
loop and `solve_unplanned` keep the written order. The rule is conservative: the first literal stays
first, the next is the first remaining one that shares a bound variable, has a constant first
argument or has no variables, otherwise the first remaining. A body whose written order already
joins each literal to the previous ones keeps it exactly (a property test checks that the same step
budget succeeds or fails for both), and the proof does not move: premises are reported in the order
written, and of several derivations of a fact the one the written order finds first is kept
(compared proof by proof on generated bodies with negation and recursion).

| Workload | Answers | Semi-naive, planned | As written | Naive |
|---|---|---|---|---|
| chain 150, linear recursion | 11 325 | 40 ms | 39 ms | 11.0 s |
| chain 40, doubly recursive | 820 | 25 ms | 24 ms | 123 ms |
| join 400 x 400 on 50 keys | 3 200 | 9.4 ms | 9.3 ms | 30 ms |
| unrelated literals first, 120 | 120 | 0.61 ms | 16.4 ms | 144 ms |
| negation over reach, 600 nodes | 597 | 1.8 ms | 1.7 ms | 2.5 ms |

Only a body written with a bad order gains (27x on the fifth line); the others are unchanged, as
they should be. The learner gains nothing more: it already writes each candidate in a connected
order, and its search timings after this change (0.07, 0.55 and 1.3 s for 10, 50 and 200 chains)
match those before it. What is left of its skipped candidates (9 and 89) is a body whose parts meet
only through the head, a product that is part of the answer, and joins on a second column, which
have no index. Neither is addressed; nothing measured asks for an index yet.

### Steps of the recursive rule (2026-12-24, revision `b23a75708`)

Steps are not exposed, but the budget is exact (`the_step_budget_is_exact_at_its_edge`), so the
number a solve uses is the smallest `max_steps` that succeeds, found by bisection. A chain of n
`parent` edges has n(n+1)/2 `ancestor` answers. Release build, one machine; the script was a
disposable crate outside the repository, so this section is the record.

| Recursive rule | Steps per answer, n = 25 to 200 | n = 200 |
|---|---|---|
| `parent(X,Y), ancestor(Y,Z)` (right) | 3.0 | 60 300 |
| `ancestor(X,Y), parent(Y,Z)` (left) | 2.0 | 40 200 |
| `ancestor(X,Y), ancestor(Y,Z)` (double) | 13 to 142, growing | 2 855 520 |

Planned and unplanned use the same steps on all three. The naive loop needs 139 425 for n = 25 and
2 151 350 for n = 50 on the right rule.

Why the right rule costs more than the left. `plan` keeps the first written literal first, so the
right rule scans all of `parent` once per round (rounds x |parent|) and looks `ancestor` up in the
delta by its first argument. That is invisible on a bare chain, where rounds x |parent| is about the
number of answers, and shows when `parent` holds facts that the recursion never reaches (chain of
100, 5 050 answers, k unrelated `parent` edges):

| k | right | left | right / left |
|---|---|---|---|
| 0 | 15 150 | 10 100 | 1.5x |
| 1 000 | 117 150 | 12 100 | 9.7x |
| 10 000 | 1 035 150 | 80 800 | 12.8x |
| 50 000 | 5 115 150 | 400 800 | 12.8x |

The learner writes every recursive candidate in the right form (`connected_order` sorts the body
predicates before the target), so it is the form exposed to this.

Tried and reverted: starting the join from the literal restricted to the delta. It makes the left
rule cheap, but on the right rule `edge(X, Y)` is then looked up by `Y`, its second column, and
scans the whole table per delta tuple: `the_first_argument_lookup_keeps_a_long_closure_inside_the_default_budget`
fails (chain 150, right form, over the default million steps; it takes about 34 000 as it is). No
fixed join order wins both shapes while only the first column is indexed. Not done: an index on the
bound column, built per solve. Nothing measured asks for it: the cost needs many base facts outside
the recursion relative to its depth, and no workload here has that shape.

### Limits and what happens when one is reached (2026-12-24, revision `a5f133c3f`)

The solver's limits are deterministic: steps, not time. No wall-clock limit applies to a solve or
a decision; the only ones found in the engine are the 5 s capability probe and the hook timeout
the client sets. Display caps shorten an answer and say so; they never stop a computation.

| Limit | Value | Kind | When reached | Edge test |
|---|---|---|---|---|
| `Limits::max_steps` | 1 000 000 | budget | `InferError::BudgetExceeded`; the server refuses to start on it; `infer` and `decide` answer an MCP `invalid_params` error naming the budget; the learner skips the candidate and reports `exhausted` | `the_step_budget_is_exact_at_its_edge`; `a_decision_at_the_edge_of_its_budget_fails_closed_or_is_the_same_decision` |
| partial bindings of one join | max(steps / 8, 1 024) | budget (memory) | the same error | `the_partial_binding_bound_is_exact_at_its_edge` |
| `infer` answers | 200 | display | `truncated: true`, `count` is the real total | `the_answer_cap_is_exact_at_its_edge` |
| `derive` answers | 20 | display | `truncated: true` | `derive_keeps_twenty_answers_and_says_when_there_were_more` |
| `derive` alternatives | 5 | search bound | `alternatives_search_cut: true` when premises were left to try; `alternatives_exhaustive` is always `false` | `the_alternative_search_says_when_it_stopped_at_its_bound` |

Not examined in this pass: the input caps (`MAX_TASK_FACTS`, `MAX_FACT_BYTES`, `MAX_ACTIONS`,
`MAX_MEASUREMENTS`), the evidence file and tree caps, `MAX_EDGES` in the epistemic graph, and the
learner's own caps. An error in the leave-one-out solves of `derive` also sets `alternatives_search_cut`
(`derive.rs`); no test makes a solve there exhaust the budget.

What the first row means for a decision. The reference constitution's rules fit in 147 steps and one
decision of `push` and `deploy` needs 372, against the default 1 000 000. On a budget between the two
the server starts and the decision is an error, never one made from a partial model (mutating
`decide` to fall back to the rules alone makes the test fail). At 372 the decision equals the one at
the default budget. On the wire the error is `invalid_params` for budget exhaustion as for bad input,
so a client reads the message to tell them apart. Not changed: it is a contract.

Peak memory at the default budget, release build, one machine (`VmHWM`), programs written to fill the
limits:

| Program | Time | Peak RSS | Result |
|---|---|---|---|
| `p(X,Y) :- n(X), m(Y)`, 350 x 350 (122 500 bindings, under the 125 000 bound) | 0.49 s | 171 MiB | 122 500 answers |
| the same at 360 x 360 (129 600) | 0.22 s | 139 MiB | budget exhausted |
| three literals, 49 x 49 x 49 (117 649 bindings) | 0.54 s | 165 MiB | solved |
| `anc` over a chain of 550 edges | 1.6 s | 250 MiB | 151 525 answers |

The binding bound is what keeps the first three below about 170 MiB; without it a 360 x 360 join would
keep every partial binding with its premises. These are the largest programs the default budget lets
through in these shapes, not a bound on memory in general: the chain row is bounded by steps, and
its footprint depends on how many facts and premises the program keeps.

### Learning with recursion (2026-12-24)

`ancestor` over a chain of n edges, every ordered pair positive and every other pair negative, one
fifth of the examples held out, recursion on, bodies of up to two literals, default limits. The
search finds two clauses (`parent(V0, V1)` and a recursive one) and derives every training positive:

| Edges | Time | Candidates solved | Skipped | Exhausted |
|---|---|---|---|---|
| 6 | 35 ms | 126 | 0 | no |
| 10 | 99 ms | 126 | 0 | no |
| 14 | 212 ms | 126 | 0 | no |

### The path a real call takes (`cargo run --release -p veritas-engine --example bench_constitution`)

Median of 21 runs, same machine, 2026-12-23, reference constitution. Re-measured the synthetic
workloads above on the same day: chain 150 took 32 ms (naive 11.1 s), the 600-node scaling chain 889 ms.

| Step | Median |
|---|---|
| load and verify the constitution | 0.5 ms |
| parse, solve and validate every block (once, at start) | 5-6 ms |
| re-solve with two per-call facts | 1.2-1.4 ms |
| query one predicate on the solved model | about 1 µs |

Finding: the constitution costs milliseconds at start and about a millisecond per call, so no
optimization of `veritas-infer` is justified by the real workload. The synthetic chains only matter
for a library that grows by orders of magnitude. The example refuses to time a call whose facts were
rejected. Optimization stays closed until a measured workload asks for it.

### Learner (`cargo run --release -p veritas-learn --example bench_learn`)

Median of 7 runs, same machine, 2026-12-23.

Measuring one clause, `chosen(X) :- item(X).`, with one positive example per fact. `eval::read` asked
`Model::query` about each example, which scans the predicate's whole table; it now asks the new
`Model::holds`, which looks the tuple up.

| Examples | Before | After |
|---|---|---|
| 1 000 | 20.9 ms | 3.6 ms |
| 2 000 | 70.8 ms | 7.2 ms |
| 4 000 | 272 ms | 17.4 ms |
| 8 000 | 1.90 s | 39.6 ms |

The cost went from about n^2 to proportional to the examples. The reviewer's figures for the same
workload (17.7, 73.5 and 269 ms at 1 000, 2 000 and 4 000) match the "before" column.

A whole search for `grandparent` over chains of four people (3 facts and 2 examples each), default
limits, 1 262 candidates generated and evaluated:

| Chains | Time | Candidates skipped | Exhausted |
|---|---|---|---|
| 10 | 0.54 s | 0 | no |
| 50 | 5.3 s | 180 | yes |
| 200 | 10.7 s | 672 | yes |

The search time is not the example count any more. It is candidates that run into the 100 000-step
budget: each is skipped and marks the search `exhausted` (reported, not hidden).

First guess, since disproved: that these were clauses joining literals with no variable in common.
`Bias::linked` (default on) now leaves those out, which costs nothing on the examples (a property
test shows identical train and holdout metrics with it on and off), but it removed only 212 of 1 262
candidates and the search at 50 chains went from 5.3 s to 4.8 s, still with 152 skipped.

Cause, found with a probe on the 50-chain dataset: `veritas-infer` joins body literals in the order
they are written. `grandparent(V0, V1) :- parent(V2, V0), parent(V1, V3), parent(V3, V2).` is
connected, yet its first two literals share no bound variable, so they form 150 x 150 partial
bindings before the third filters them, which passes the join's cap of `max_steps / 8` bindings.
The same clause with its literals in a connected order is cheap. So the cost is the join order of a
generated body, which neither the generator (it orders literals by predicate) nor the evaluator
(it keeps the written order, and the naive reference must) controls.

First fix, in the learner (2026-12-24): each candidate is written with its positive literals in a
connected order (the first mentions a head variable, each next one shares a variable with those
already placed, negated literals last), and its non-head variables are renamed to the smallest
spelling, so a clause reached by two orders of its literals is generated once. `veritas-infer` is
unchanged. 1 262 candidates became 200 (219 before the canonical renaming, which found one more
duplicate that an independent brute-force check caught).

| Chains | Time before | Time after | Skipped before | Skipped after |
|---|---|---|---|---|
| 10 | 0.54 s | 0.07 s | 0 | 0 |
| 50 | 5.3 s | 0.48 s | 180 | 9 |
| 200 | 10.7 s | 1.2 s | 672 | 89 |

What is left is not order: a body whose parts meet only through the head (`parent(V0, V2),
parent(V1, V3)`) is a product by nature, and a join on a second column has no index. The second
step, planning the join inside `veritas-infer`, is measured against these numbers.
`max_steps` now counts tuples examined, which are fewer: a program that exhausted the budget before can
finish, the reverse cannot happen. The property `semi_naive_equals_naive` runs 400 cases and did **not**
catch a deliberately wrong lookup at that size (it did at 30 000, `PROPTEST_CASES=30000`); the
deterministic test `looking_up_by_first_argument_gives_the_answers_a_full_scan_gives` catches it.

## Findings

1. **Negation made a kept conclusion outlive its cause (fixed).** A conclusion derived with
   `not blocked(X)` recorded only its positive premises, so after `blocked(a)` became supported it
   stayed `valid`. Reproduced first (`inference_e2e::a_conclusion_that_rested_on_an_absence_...`
   failed), then `derive::revalidate` re-runs the rules over what is admissible and makes stale what
   no longer follows, through the existing `truth_maintenance` step. Also covered: an alternative
   derivation keeps the conclusion; the loss survives a restart and reaches an agent-written
   justification that rested on it; withdrawing the blocker lets it be derived and trusted again
   (this needed `derive` to make a stale conclusion current again). Removing the call makes two of
   the four tests fail.
2. **Stale documentation (fixed).** `AGENTS.md` and `closed-matrix.md` said CI had never been seen
   running; it has, green on three platforms.
3. **A flaky test (fixed).** `hook_attack::a_missing_or_broken_manifest_makes_the_hook_ask` failed
   28 of 360 runs under load on the original tree: the hook refuses before reading stdin and the
   test unwrapped the broken pipe. It now tolerates only that error: 0 of 360.
4. **Classifier below its own thresholds.** `eval/classifier-examples.jsonl`: skill 73.3%, risk
   76.7%, 1 underestimate. See `evaluation.md`.

5. **A justification id ignored the rules (fixed, 2026-12-21).** `derive` identified a justification by
   conclusion and premises only. After the constitution changed, deriving again produced the same id,
   the new justification was dropped as a duplicate, and the conclusion stayed "derived under another
   version" for good. The id now covers version, rules, premises and conclusion. Test failed first.
6. **Alternative proofs (fixed, 2026-12-21).** Each alternative inherited the rules of the first proof,
   and one found by leaving a premise out could rest on a negated condition that is true only in that
   smaller world. Now each carries its own rules, the negated conditions are checked against the full
   fact set, and the output says `alternatives_exhaustive: false` and whether the bounded search was cut
   (`alternatives_search_cut`, also set when a search errored). Test failed first.
7. **Error swallowed into an empty answer (refuted as a gap).** `decide::column` turns a failed query
   into an empty list and `Model::query` answers an undefined predicate with no rows. The check was
   tried (refuse when the constitution lacks a predicate `decide` reads): for the reference constitution
   the cell check already refuses to start without `unknown_action`; `decide` already fails when `overall`
   does not have exactly one value; `derive` with no `premise_admissible` admits nothing. The guard was
   removed as code without a caller. Left open: `Model::query` cannot tell an undefined predicate from an
   empty one, and the `unwrap_or_default` calls in `epistemic.rs` (hash of a record that cannot be
   serialized, which `serde_json` does not fail on for these types) and `knowledge.rs` (`climb`, an
   unknown target counts as the lowest level) were read and not changed.

## Open, in the order they block other work

1. Persist decisions (needed by any decision view, audit or timeline).
2. Capability model for commands, replacing the static list for unknown tools.
3. Codex compatibility (coverage by version: `enforcement-coverage.md`): payloads were captured on 0.175.0; test exit status remains unavailable
   to `PostToolUse`, and the approval adapter still needs coverage beyond the measured client and
   platform. See `codex-check.md`.
4. ~~The 21 surviving mutants in `veritas-infer`~~ rerun on 2026-12-25: 3 real ones killed, 4 judged equivalent (see *Test quality*).
5. Mutation runs for `veritas-calc`, `veritas-classify`, `veritas-library`, `veritas-engine`.

## Epistemic file cost (2026-12-24, 7552c6d82+)

`cargo test --release -p veritas-engine --lib store::tests::cost -- --ignored --nocapture` on Linux,
Rust 1.95.0, one run (not a median), entities declared one change at a time:

| Entities | File | One change (clone + append + sync) | Restart (replay) |
|---:|---:|---:|---:|
| 100 | 21 KB | 43 µs | 0.87 ms |
| 1,000 | 213 KB | 0.43 ms | 6.6 ms |
| 5,000 | 1.07 MB | 2.9 ms | 29.9 ms |
| 20,000 | 4.32 MB | 15.4 ms | 125 ms |

Both grow linearly: `Store::change` clones the whole store per transaction. At the sizes a session
produces (hundreds of records) the cost is under a millisecond, so no checkpoint or SQLite is
justified by this measurement; revisit if a file passes about 20,000 entities. Limits: one run, one
machine, only `declare` changes, tmpfs-or-disk effects of `sync_data` not separated.

## Workspace verification (2026-12-24, 57a3e32e1)

Linux (omarchy), Rust 1.95.0 via `mise x rust@1.95.0`, clean work tree:

- `cargo fmt --all -- --check`: pass.
- `cargo clippy --workspace --all-targets -- -D warnings`: pass.
- `cargo test --workspace --no-fail-fast`: 1,073 passed, 0 failed, 1 ignored (the cost measurement in
  `store_tests.rs`, run by hand). The 1,000 of `071edf91b` grew by the tests of todo items 1 and 2.

Not run here: macOS and Windows, `VERITAS_REQUIRE_TOOLS=1`, cargo-deny, the secret scan and the fuzz
targets (CI covers them; none was observed for this revision).

## Workspace graph (2026-12-24, be2ced5f3)

From `cargo metadata --format-version 1 --no-deps`; internal dependencies of every kind (no
`dev-` or `build-` edge exists between workspace crates):

| Crate | Depends on (workspace) |
|---|---|
| `veritas-docs`, `veritas-infer`, `veritas-proof`, `veritas-calc` | none |
| `veritas-classify`, `veritas-learn` | `veritas-infer` |
| `veritas-constitution`, `veritas-library` | `veritas-docs` |
| `veritas-knowledge` | `veritas-constitution`, `veritas-library` |
| `veritas-engine` | `calc`, `classify`, `constitution`, `infer`, `knowledge`, `learn`, `library`, `proof` |

Checked against AGENTS.md: the graph is acyclic; `veritas-proof` does not depend on `veritas-infer`
(its only external dependency is `sha2`); `veritas-calc` does not call back into `infer`; the engine
crates `infer`, `proof`, `calc`, `classify` have no IO crates among their dependencies (`serde_json`,
`sha2` and `thiserror` only). `veritas-engine` is the one crate that composes the rest. Not done:
the per-entry-point traces and storage details in domain code (the rest of the todo bullet).

**Duplicate models (checked 2026-12-24, text search of `pub struct|enum`).** `Term`, `Atom`,
`Literal` and `Rule` are defined twice, in `veritas-infer` and in `veritas-proof`. This is the
deliberate duplication named above: the checker must not share code with the engine. `Value` exists
only in `infer`. `veritas-learn` has its own `Fact` and `Clause` (candidate-side types, built on
`infer` types; not a copy of the engine's). No other model is duplicated across crates.
**Imports of workspace crates (use statements in `src/`).** `classify` and `learn` import only
`infer`; `knowledge` imports `constitution` and `library`; `library` imports `docs`; `engine` imports
`infer` most (19 sites), then `classify` and `constitution` (5 each), `learn` (2), `knowledge` (1).
`calc`, `proof`, `docs`, `constitution` and `infer` import no workspace crate except `docs` in
`constitution`. Not done: overlapping responsibilities. `veritas-engine/src` is the one crate that
touches the filesystem and SQLite-adjacent state (`store.rs`, `decisions.rs`, `learned.rs`,
`evidence.rs`, `capability.rs`, ...); its largest files are `main.rs` (1,400 lines), `hook.rs`
(1,235) and `lib.rs` (1,105). File size alone is no finding.



#### Learner, rechecked 2026-12-26 (todo.md item 4)

`cargo run --release -p veritas-learn --example bench_learn`, median of 7 runs, same machine, two
runs shown where they differ (timings moved by up to 2x between runs; the counts did not).

Measuring one clause, `chosen(X) :- item(X).`

| Examples | Run 1 | Run 2 |
|---|---|---|
| 1 000 | 2.9 ms | 3.6 ms |
| 2 000 | 5.6 ms | 7.2 ms |
| 4 000 | 13.7 ms | 15.1 ms |
| 8 000 | 36.1 ms | 31.8 ms |

Still proportional to the examples (the original 17.7, 73.5 and 269 ms at 1 000, 2 000 and 4 000 were
quadratic). A whole search now reports every solve by stage (`stages`: base, recursive, pruning,
rescoring, whole-hypothesis), checked against a counter in the evaluator that the search does not
write:

| Search | Time (run 1 / run 2) | Generated | Skipped | Exhausted | Solves: base, recursive, pruning, rescoring, whole |
|---|---|---|---|---|---|
| grandparent, 10 chains | 26 / 49 ms | 120 | 0 | no | 120, 0, 0, 0, 2 |
| grandparent, 50 chains | 357 / 377 ms | 120 | 9 | yes | 120, 0, 0, 0, 2 |
| grandparent, 200 chains | 834 / 808 ms | 120 | 52 | yes | 120, 0, 0, 0, 2 |
| ancestor (recursion), 6, 10, 14 edges | 27 to 194 ms | 71 | 0 | no | 24, 93, 3, 2, 4 |

The 1 262 candidates of 2026-12-23 are 120 generated now. The generator changed since (linked bodies,
canonical order, literals that add nothing left out); the drop was not attributed to one of them. The skips at 50 and 200 chains are still candidates that
reach the step budget, and still mark the search exhausted.

Memory and the worst case (`crates/veritas-learn/tests/memory.rs`, release): the largest dataset the
format accepts (10 000 background facts, 10 000 positives and 10 000 negatives, recursion and negation
on) with 30 evaluations took 2.5 s and a peak of 67 MB (17 MB at start); with the default limits
it took 194 s, peak 88 MB, and ended `exhausted` (392 base and 1 003 recursive solves). Memory is
small; time is not: the limits are step counts, the library has no clock, so the default budget on
the largest input is minutes. An operator who needs less sets `max_evaluations` or `max_steps` in the
bias file. The agent's `learn` is capped far below this (2 000 candidates, 300 solves).

Against `solve_naive`: `evaluation_agrees_with_the_naive_reference` (`eval_tests.rs`, property test)
gives the same coverage for any subset of a pool with recursion and negation, labeled positive and
negative, under budgets of 40, 400 and a million steps, and requires that the fast loop may finish
where the naive one cannot, never the reverse; `recursive_hypotheses_measure_the_same_under_the_naive_loop`
(`search_tests.rs`) does the same for whole searches. Not measured: memory.
