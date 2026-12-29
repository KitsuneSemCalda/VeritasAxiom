# `veritas-learn`: inductive learning of Datalog rules (proposal)

Status: **implemented** through the increments listed under [Increments](#increments) (library,
CLI, promotion, the agent's read-only operation, export from decisions). The text below is the
original proposal with the operator's answers to the five questions recorded in
[Decisions](#decisions); where code and text differ, the increments section and the tests say
what exists. Gaps found by the P4 review of 2026-12-26 are in `todo.md` ("P4 first findings").

## Purpose

Given examples of what should and should not hold, propose Datalog rules that explain them, and say
how well each rule does. The proposal is evidence for the operator, never a change to the
constitution. This is inductive logic programming (ILP) over the language `veritas-infer` already
evaluates: no probabilities, no model, no network.

## Principles carried over from the rest of the repository

- **The constitution is the authority.** A learned rule is a candidate, like a row in the promotion
  report (`promotion.rs`). Nothing in `veritas-learn` or the engine writes `constitution/` or its
  manifest, and no decision reads a learned rule unless the operator moved it into the constitution
  by hand.
- **Deterministic.** Same dataset, bias and limits give a byte-identical report. No clock, no RNG,
  no hash-map iteration order, no threads whose scheduling shows in the output.
- **The library has no IO**, like `infer`, `proof`, `calc` and `classify`. Files, the state
  directory and the MCP surface belong to `veritas-engine`.
- **`veritas-infer` is the only evaluator.** Coverage of a candidate is measured by solving it. The
  naive evaluator stays the differential reference (a test compares the two on every candidate).
- **No second MCP server.** The engine gains the surface; `veritas-learn` has none.
- **No LLM in the core.** A model may suggest a bias or a dataset outside the library; the library
  cannot tell and does not depend on one.

## Crate

```
veritas-learn
  depends on: veritas-infer, serde, serde_json, sha2, thiserror
  does not depend on: veritas-proof, veritas-engine, veritas-calc, any IO or time crate
```

Whether `veritas-proof` checks anything learned is an engine decision (see Integration). The crate
itself never imports it, so a bug in the learner cannot hide in the checker either.

## Data model

### Dataset

```
Dataset { background: Vec<Fact>, positives: Vec<Example>, negatives: Vec<Example> }
Example { atom: Fact, id: Label, source: Label }
Fact    = a ground atom, parsed with veritas-infer's atom parser; never free text
```

- Facts are ground atoms only. A dataset line is parsed as an atom, not spliced into a program, so
  an example such as `p(1). q(X) :- r(X)` is refused rather than becoming a rule.
- Negatives are **explicit**. The learner does not infer a negative from absence (no closed-world
  guess), because an unlabeled fact is unknown, not false.
- `source` is a label the library cannot verify, as with `TaskFact`. It is kept so a report can say
  which claim came from where, and is never used to weigh an example.
- **Version.** `DatasetVersion` is the SHA-256 of a canonical encoding (sorted, one fact per line,
  fields in fixed order). The same content in a different order has the same version; any changed
  fact, label or source changes it. It is integrity, not authenticity: it detects a change, not a
  forger.
- Limits on size (facts, examples, atom length) are checked at construction and fail with a typed
  error, not a truncation.

### Bias

What the learner may build. Without it the search space is unbounded.

```
Bias {
  target: (pred, arity),                 // the predicate being learned
  body: Vec<BodyPred { pred, arity }>,   // predicates a body may use
  max_body: usize, max_vars: usize,
  negation: bool,                        // default false: a body literal may be `not p(...)`
  recursion: bool,                       // default false
}
```

- The target predicate must not already be defined (as a head or an input) by the background
  program. See the guard below.
- Learned clauses must be safe (every head variable occurs in a positive body literal), which
  `Program::parse` enforces anyway; the generator also avoids producing unsafe clauses to save budget.
- Negation uses the engine's stratification. A candidate that does not stratify is skipped and
  counted, not an error.
- `linked` (default true) keeps only clauses whose body literals are connected to the head through
  shared variables. Within one dataset an unconnected literal has the same value for every example, so
  leaving such clauses out cannot change what fits the examples (a property test checks it); it can
  matter when the rule is applied to other data, which is why it can be turned off.
- `recursion` is a bias flag, default false. Decision 1 puts it in v1: a clause may use the target
  predicate in its body. See [Recursion](#recursion).

### Hypothesis and report

```
Hypothesis { clauses: Vec<Clause> }                // rendered as Datalog text, in a fixed order
Metrics    { tp, fp, fn_, tn }                     // integers
Report {                                           // format v4 (v3 lacked constraints; v2 background and stages; v1 the last four)
  id: sha256 of the canonical report body,
  dataset: DatasetVersion, bias_digest, learner: crate version,
  hypothesis, train: Metrics, holdout: Metrics,
  search: { generated, evaluated, skipped, exhausted,
            skipped_budget, skipped_refused, rejected_support, rejected_false_positives },
  restrictions: the lines of the canonical bias (their SHA-256 is bias_digest),
  budget: { max_candidates, max_evaluations, max_steps },   // not part of bias_digest
  background: sha256 of the background facts alone,
  stages: { base, recursive, pruning, rescoring, whole },   // every solve, by the stage that asked
  constraints: count held, and rejected_constraints,       // v4; see "Hard constraints C"
  sources: the dataset's examples counted by their `source` label
}
```

- **What a report says about its own search (v2, 2026-12-26).** `restrictions` holds the bias
  values and the predicates the constitution reserves, so a reader sees what the search was allowed
  to build and can check that they hash to `bias_digest`. `budget` holds the limits it ran under:
  they are not part of the bias, so the digest alone cannot tell a run cut at 2 evaluations from one
  that ran to 5,000. `rejected_*` count candidates that were judged and dropped, by reason: more
  negatives than `max_false_positives` is checked first, then fewer positives than `min_support`, so
  a candidate that fails both counts as the first. They count judgements, not distinct candidates:
  the recursive stage may judge the same candidate again after a clause is added. `skipped` is
  `skipped_budget` (the solve ran out of steps: not judged, so the search is not exhaustive) plus
  `skipped_refused` (the evaluator refused it; no candidate the search generates today is, so this
  is a defensive count). `sources` is a claim by whoever wrote the dataset, like the label itself.
  The new lines come after every v1 line in the canonical text and leave the shape of the `clause`
  and `search` lines alone, so a report stored as v1 still lists as valid and still promotes.
- **Every solve is counted by stage (v3, 2026-12-26).** `stages` has the solves of the plain search
  (`base`), the recursive stage, pruning, the final rescoring, and the whole-hypothesis solves that
  open the recursive stage and pruning and measure train and held-out (`whole`, at most four).
  `evaluated` is the first four added up, and `max_evaluations` bounds all of it but `rescoring`. A
  counter in the evaluator that exists only in tests is compared with these totals at every cap of a
  sweep that ends the search in each stage. `background` is the hash of the background alone, so two
  reports show whether the data or only the examples changed. The engine's stored file adds, beside
  the summary and outside the id, `runtime` (how long it took, which engine version); precision and
  recall as integer ratios; and the hypothesis size. Time never enters the canonical text.
- **`--learned audit --report <id> --on <dataset>` (2026-12-26).** A reading for the operator that
  writes nothing. Every positive the rule derives, and every negative it also derives, gets its
  derivation from `veritas-infer` checked by `veritas-proof` (500 of each kind at most; the rest are
  counted as not checked). It lists by id the positives not derived (incomplete coverage) and the
  negatives derived (conflicts with labels), sets the conflict count beside the allowance the search
  ran under (`permitted_training_errors` within it, `prohibited` past it), and computes precision and
  recall twice, from the counts and with `veritas-calc`, which must agree. Example ids appear here and
  never in a report or an agent's answer. The checks that a derivation is rejected, or missing, are
  defensive: the model is built from the stored clauses, so no input reaches them today.
- **Metrics are integers.** Precision and recall are reported as the counts they come from and
  compared by cross-multiplication. No floats in anything that orders or selects, so the result
  cannot differ between machines. A display form may print a decimal.
- `exhausted: true` means the budget ran out, so "no better rule exists" is **not** claimed. This is
  the same rule as `solve` returning a typed error instead of an empty model.

## Search

Deterministic sequential covering:

1. Enumerate candidate clauses for the target by increasing body length, in a fixed canonical order
   (predicate order from the bias, then variable naming by first occurrence). Isomorphic clauses
   (equal up to variable renaming) are generated once, and so is a clause that means the same as a
   shorter one: if the body maps into the body without one of its literals by a renaming of its own
   variables (the head's stay), the clause derives the same atoms from any facts and only the
   shorter one is a candidate (`p(V0, V1), p(V0, V2)` is `p(V0, V1)`). Measured on the candidates
   of two biases, 22% (344 of 1566) and 50% (56 of 111) were of that kind; leaving them out changed
   no hypothesis or metric over 300 random datasets (504 learned clauses, negation and recursion
   included), only `generated`, `evaluated` and the counts of rejections, and the time (-16%). A
   report made before this change therefore does not reproduce byte for byte: its id is the hash
   of counts that were larger.
2. Reject a candidate whose measured coverage of negatives exceeds `max_false_positives` or whose
   coverage of positives is below `min_support`. Both are fields of the bias, defaults 0 and 2
   (decision 4). A rule that fits one example
   is memorization, not a rule.
3. Keep the candidate covering the most uncovered positives; break ties by fewer body literals,
   then by canonical text order. Remove the positives it covers and repeat until none remain,
   nothing qualifies, or the budget is gone.
4. Evaluate the final hypothesis once on train and once on holdout.

Evaluation of one candidate parses `background + candidate` and calls `solve` with the budget. Per
call that costs about a millisecond for the reference constitution (`docs/maturity/baseline.md`), so
parsing text per candidate is accepted first. A `Program` built from rule values would avoid the
parse; add it only if a benchmark of the learner asks for it, and keep the parse-based path as the
differential reference.

### Provenance, unknowns and meta (2026-12-26)

An example may carry `origin`, `review`, `annotator` and `uncertainty` (the same vocabulary as the
request corpus; see [`corpus.md`](corpus.md)), a dataset may list `unknowns` (atoms that are neither
positive nor negative: never counted for or against a rule, and `--learned audit` names those a rule
derives) and a `meta` block (`name`, `version`, `domain`, `task`, `license`, `background_version`).
The schema is [`docs/schemas/learn-dataset.schema.json`](../schemas/learn-dataset.schema.json).
`--learned validate` reports the counts by origin, how many examples a person other than the
author stands behind, and the unknowns. All of it is the author's claim and nothing decides on it.

### Hard constraints C (2026-12-26)

A dataset may carry `"constraints": ["violation(X) :- grandparent(X, Y), blocked(Y)."]`: clauses whose
head is `violation/1..4`. A hypothesis H is acceptable only if the background, H and C together derive
no `violation` atom, **whatever H scores**. `violation` cannot be the target, a body predicate or a
background fact. Checked at four places: a candidate before it competes (so a safe candidate can take
its place), the sum of the chosen clauses in order (a constraint using positive literals of the target
can be violated by two clauses that are each safe), a recursive clause before it is added, and a
removal in pruning; a backstop refuses the final hypothesis. `rejected_constraints` counts what was
dropped and comes first, before the false-positive and support checks. The constraints are in the
dataset's canonical text (so its version) only when there are some: a dataset without them keeps the
version it had. Report v4 has a `constraints` line. The search does not use C to prune: it only
rejects. Two of the five checks (the pruning removal and the final backstop) have no test that fails
when they are removed: no input reaches them today, since a removal that introduces a violation needs
the removed clause to have derived an unlabeled atom that a `not` in C relied on. They are kept as
defense and not claimed as covered.

### Compared with established ILP systems (2026-12-26)

Read for this section: the survey by Cropper, Dumančić, Evans and Muggleton, *Inductive logic
programming at 30* (Machine Learning, 2022; arXiv 2102.10556), and Cropper and Morel, *Learning
programs by learning from failures* (Machine Learning, 2021; arXiv 2005.02259). Not read: the
original papers on FOIL, Progol, Aleph, Metagol or ILASP; what is said of them below is what these
two papers say. The Popper paper's comparisons with other systems are its authors' own. Lines
marked *ours* are this project's reading, not a claim of those papers.

| | What the papers say | This learner |
|---|---|---|
| Search | Top-down systems specialise from a general hypothesis; bottom-up ones generalise examples; Progol builds a bottom clause from an uncovered example and generalises it with A\*. Meta-level systems (ASPAL, ILASP, Metagol, Popper) pose the search as a declarative problem for a solver. | Top-down over a bounded, canonical list of clauses (bias: predicates, body length, variables). No solver beyond `veritas-infer`. |
| One clause at a time | The survey: most older systems "learned a single clause at a time, leading to sub-programs that are sub-optimal in program size and coverage", and FOIL "struggles to learn recursive programs because it induces programs one clause at a time". | The same limit: greedy sequential covering, the clause adding most uncovered positives, then fewer literals, then text order. Recursion is a second stage that measures a clause on the whole program, which is what the survey names as the thing missing. It adds at most four recursive clauses and needs the base case first (see "What the limits mean"). |
| Optimality | Aleph "offers no guarantee of optimality with respect to program size and coverage"; ILASP, Metagol and Popper learn the smallest program (fewest literals or clauses). | Not optimal. A smaller hypothesis can exist. *Ours:* the candidate list is finite and canonical, so for a small bias an exact search for the fewest literals is possible; not built. |
| Noise | The common strategy is "a program that covers as many positive and as few negative examples as possible", which handles mislabelled examples but not observational noise in general. ILASP3 weights each example with a penalty and minimises length plus penalties of uncovered examples. Popper "cannot currently handle noise". | The common strategy, per clause: `max_false_positives` and `min_support`. No example weights, no penalties. |
| Hypothesis constraints | Popper learns constraints from failed hypotheses to prune the search; the survey lists them for Popper only. | Hard constraints C are declared by the operator in the dataset and only reject. Nothing is learned from a failure. |
| Grounding | ILASP3 pre-computes every rule in the hypothesis space and "struggles to learn rules with many body literals"; Popper does not ground. | Candidates are listed before any solve, capped at `max_candidates`, so a long body is limited by the bias rather than by a grounding. Each is solved by semi-naive evaluation. |
| Dependencies | Popper combines ASP and Prolog; ILASP uses an ASP solver. | None beyond this repository. |

What follows for the language. The decision is **not to expand it** for now. The two things the
newer systems add that matter here, a guarantee of the smallest program and noise with penalties,
each need either a solver this project does not carry (an ASP system, which also brings a process
and a dependency to a crate with no IO) or an exact search of our own. The constraint C and the
operator's review already cover the reason one wants the smallest rule: a human reads it before it
is in force. The first thing worth trying if the greedy result proves too long in practice is the
exact search over the existing candidate list, measured against greedy on the datasets in the
benchmark; it keeps the crate pure and offline. The papers give no benchmark that applies to this
learner, and none is claimed.

### Recursion

Implemented as "base first, then recursive":

1. The non-recursive search runs as above.
2. With `recursion` on, candidates with exactly one literal of the target in the body (positive,
   never the head restated) are generated in the same canonical order. A recursive clause derives
   nothing alone, so each is measured together with the clauses already accepted, on the whole
   program, under the same step budget.
3. It is accepted when it adds at least `min_support` positives and the hypothesis then derives no
   more than `max_false_positives` negatives; the one adding most wins, up to four recursive clauses.
4. Redundant clauses are dropped (a base clause that the recursive one makes unnecessary, such as
   `parent, parent` beside `parent` and a recursive `ancestor`), and what each remaining clause
   adds to the ones before it is recounted.

Because the target is never negated, the program stays stratified, and because removing a clause
can only remove derived facts, pruning cannot add a false positive. The recursion is bounded by the
step budget like everything else; a candidate that does not finish is skipped and the search says
`exhausted`. Not done: pairs of base and recursive clauses searched jointly (the second option
offered), so a base clause that only a recursive one makes useful is not found.

**What the limits mean (checked 2026-12-25).**

- `max_false_positives` is a limit per clause in step 2. The greedy choice in step 3 does not
  recheck the union, so plain clauses that are each within it may together exceed it (two clauses
  with one negative each, limit one, give two). With recursion, step 3 above holds only a recursive
  clause to the total. The report's `train.false_positives` is the measured total; a reader who
  needs the bound must read that field, not the bias. Test:
  `without_recursion_the_false_positive_limit_is_per_clause_and_the_report_shows_the_total`.
- Greedy covering is not optimal: it picks the clause adding most positives now, so a smaller set
  of clauses that covers the same positives may exist. The tie breaks (fewer body literals, then
  text order) make the result reproducible, not minimal.
- Base first means a clause that is useful only together with a recursive one is never offered to
  step 3, because plain candidates are judged alone.
- `max_evaluations` stops the plain search, the recursive search and the pruning of step 4; the
  final recount (one solve per kept clause) is counted but not cut, and the solves that open each
  stage and measure train and holdout are not counted. Test:
  `the_evaluation_cap_holds_at_every_value_including_the_pruning_stage`.
- Inference steps are limited per solve (`solve.max_steps`) and never summed. An upper bound on the
  whole search is `(max_evaluations + kept clauses + 4) * max_steps` steps: the capped candidate
  solves, the final recount of each kept clause, and four whole-hypothesis solves (the start of the
  recursive stage, the start of pruning, the train and the holdout measurement). With the defaults
  (5,000 and 100,000) that is about 5 * 10^8 steps. The report does not carry the steps used. The
  operator chose on 2026-12-25 to document this bound and not to count or cap the total.
- `max_false_positives` stays a per-clause limit by the operator's choice of 2026-12-25; a report
  with `exhausted` still yields a proposal that says so, and is not refused.
- No comparison with established ILP systems (Progol, Aleph, Popper and similar) has been made;
  nothing here argues the strategy is better than they are, only that it is deterministic, offline
  and bounded.

**Holdout split.** Deterministic: an example goes to holdout when the SHA-256 of its `id` and a
split label, taken modulo `k`, is zero. No randomness, stable under reordering, and an example cannot
be moved by changing its position. The learner never sees holdout examples while searching.
A small dataset gives an empty or tiny holdout. `Report::holdout_reading()` says `Empty`, `Thin`
(a class under 10 examples) or `Sized`, from the stored counts; `--learn`, the stored summary and the
Observatory show the warning. It is not part of the report id. `Sized` is still the same dataset's
sample, not independent data.

**Budgets.** Candidates examined, total `infer` steps and clause size are all capped. A request that
exceeds a cap is refused at construction; a search that reaches one reports `exhausted`.

## Integration with `veritas-engine` (P4)

The engine owns every effect. Nothing below changes what `decide`, the hook or the epistemic ledger
decide today.

1. **Run.** An operator command, `veritas-engine --learn <dataset.json> --bias <bias.json>`, reads
   both files, runs the learner and writes `learned/<report id>.json` in the state directory. The
   state directory is already protected against agent writes by the hook.
2. **Show.** The observatory lists reports read-only, like decisions and promotion counts.
3. **Promote.** `veritas-engine --promote-learned <report id>` does not edit the constitution. It
   writes the hypothesis as a fenced `veritas` block, with the report id and dataset version in a
   comment, to a proposals file the operator reads and pastes (or rejects) by hand. The manifest is
   then regenerated by the operator, as for any constitution change.
4. **Ledger.** If the operator wants the system to remember that a rule was proposed, it is recorded
   as an entity `learned:<id>` with the existing origin `agent_declared`, which is not in
   `trusted_origin`. The existing step tables then keep it at `supported`; a test says so
   (`epistemic.rs::a_learned_rule_never_reaches_verified_on_its_own`). An invented origin such as
   `learned` is refused outright, since the constitution's origin vocabulary is closed, so no
   constitution change is needed. Nothing records a `learned:<id>` entity yet; this fixes what it
   could be.
5. **Agent surface.** A read-only, capped `learn` operation of the `knowledge` tool (decision 2).

### The operator's commands and the candidate lifecycle (P5)

Everything the operator does with learning is one flag, `veritas-engine --learned <action>`, over
the same state directory and the same epistemic ledger. None of it is an MCP tool.

| Action | Needs | What it does |
|---|---|---|
| `validate --on <dataset>` | | Parses the dataset with the learner and prints its version and counts. Writes nothing. |
| `import --on <dataset>` | state | Keeps the validated file as `datasets/<version>.json` (the name is the content). |
| `status --report <id>` | state, `--epistemic` for the ledger part | The report's aggregates, its clauses, whether a proposal exists and, with a ledger, the candidate's three axes, label, support, history and whether the loaded constitution holds the rule (`in_force`). Shows no example, id or atom. |
| `record --report <id>` | `--epistemic` | Declares `learnrun:<id>` (evidence, origin `computed`, verified) and `learned:<id>` (hypothesis, origin `agent_declared`, so at most `supported`), and a justification from the first to the second. Refused when the rules would not load with the constitution (dry run, `build_model_with`). |
| `approve --report <id> --authority <who> --reason <text>` | proposal written, valid candidate | Origin `human` with a named authority, `supported` to `verified`. The reason and the SHA-256 of the proposal approved are in the record. |
| `reject --report <id> --authority <who> --reason <text>` | recorded candidate | Standing to `refuted`. A refuted candidate is invalid and cannot be approved. |
| `revalidate --report <id> --on <dataset>` | recorded candidate | Measures the clauses on a dataset other than the training one and applies the search's own limits (false positives, support). A failure makes `learnrun:<id>` stale and truth maintenance makes the candidate stale; a pass brings both back. The measurement is evidence `learneval:<id12>:<dataset12>`. |

A rule is in force only when the operator adds the proposal file to `constitution/` and regenerates
the manifest; `--check` and every start then judge it as any other constitution text. The engine
never does this. Withdrawing it is the reverse, and `status` reports the change (`in_force`). A rule
in force whose candidate is not approved and current is reported with a warning; it is not
disabled, because the constitution is the operator's and an engine that edits what it enforces
would be a second authority. A new training on another dataset is another report and another
candidate; rolling back is `reject` of the newer one, and the older keeps its standing.

An agent over MCP cannot reach any of this: the actions are not tools, its steps carry the origin
`agent_declared`, and the entity names `learned:`, `learnrun:` and `learneval:` cannot be declared
by it. The agent's `learn` runs one search at a time on a blocking thread and is refused at once
when one is running, so a burst cannot delay decisions (`learn_load.rs`).

### Guards that need an adversarial test

- A hypothesis whose head is a predicate the constitution defines or declares as an input is
  refused. Otherwise a learned rule could extend `action`, `input` or a matrix table. The test makes
  a bias target `action/2` and expects a refusal.
- A dataset atom with rule syntax, a predicate named like an input, or a control character is
  refused at parse, not at solve.
- A hostile dataset (huge, deeply self-joining, or built to blow the join) ends in `exhausted` or a
  size refusal within the budget, never in a hang or an out-of-memory.
- A report whose body was edited no longer matches its `id`; the engine refuses to promote it. (A
  forger who recomputes the id is not stopped: said in the threat model, as for the store's chain.)

## Threat model (summary; final text goes in `docs/security-boundaries.md`)

| Threat | Mitigation | Residual |
|---|---|---|
| Poisoned or mislabeled examples teach a bad rule | explicit negatives, `min_support`, holdout, provenance label kept in the report, operator promotion | a dataset that is wrong in a consistent way produces a consistent wrong rule; only the operator can judge it |
| Learned rule overrides the constitution | head-predicate guard, no automatic write, promotion is a text proposal | the operator can still approve a bad rule |
| Overfitting | holdout metrics beside train metrics, support floor | a small dataset gives a weak holdout; the report shows the counts |
| Resource exhaustion | caps on dataset, candidates, steps, clause size; typed `exhausted` | the caps are constants chosen now, to be revisited with measurements |
| Nondeterminism | canonical order, integer metrics, test that two runs are byte-identical | none known |
| Report forgery | hash detects edits | a hash is integrity, not authenticity |
| Prompt-injection through a dataset label | labels use the repository's `Label` rule; nothing is evaluated from them | a label is still shown to a human |

## Tests planned, per increment

1. **Types and dataset.** Canonical version is order-independent; any change moves it; rule syntax
   in an example is refused; size limits are typed errors. Property: parse of the canonical form
   gives the same version.
2. **Evaluation.** Coverage by `solve` equals coverage by `solve_naive` on generated programs
   (differential, proptest). Metrics are integers and sum to the example count.
3. **Search.** On a small known problem (family relations: `grandparent` from `parent`) the learner
   recovers the rule exactly. Two runs give byte-identical reports. A budget of zero reports
   `exhausted`, not an empty success. A target that is already defined is refused.
4. **Engine surface.** `--learn` writes a report; `--promote-learned` writes a proposal and leaves
   `constitution/` and the manifest byte-identical (checked). A learned entity cannot satisfy a
   premise.
5. **Benchmarks.** Learner time on the same problem at 10, 100 and 1000 examples, recorded in
   `docs/maturity/baseline.md` before any optimization.

Each guard row above gets a `docs/security-boundaries.md` entry in the change that adds it, marked
STRONG only after the mutation was seen to fail its test.

## Not in the first version

Predicate invention, numeric thresholds, statistical noise models, ranking by anything but
the integer counts, and a trained or remote component of any kind. Each can be added on a measured
need; none is needed to learn `grandparent` from `parent`.

## Decisions

Answered by the operator; each changes the plan above as noted.

1. **Recursion: in v1.** `ancestor` from `parent` must be learnable. Cost: a larger search and a
   new way for a hostile dataset to spend the budget, so the recursive case gets its own tests (a
   self-joining dataset ends in `exhausted`; an unstratifiable candidate is skipped and counted;
   the learner and `solve_naive` agree on every recursive candidate).
2. **Access: both.** The operator uses the CLI. An agent may call a `learn` operation of the
   existing `knowledge` tool. The agent's operation is read-only and stricter than the CLI's: fixed
   caps that a request cannot raise, the dataset passed inline and size-limited, no file read, no
   write, and the report returned without being stored. Only the CLI persists a report or promotes
   one. A test shows the agent path cannot create a file in the state directory.
3. **Datasets: both.** Hand-written JSON first. Export from the decisions record and the epistemic
   ledger is a later increment with its own review, because `decisions.jsonl` was designed to hold
   no arguments or values (`observatory.md`); an export may only contain fields that file already
   keeps, and a test puts a secret in every position, as that file's test does.
4. **Noise: both.** The defaults stay `max_false_positives = 0` and `min_support = 2`; the bias can
   raise the first and change the second, and the report prints the values used (since format v2;
   before it only a hash of them was stored). A rule accepted
   with false positives is marked in the report, and `--promote-learned` states it in the proposal.
5. **Promotion: both formats.** `--promote-learned` writes the `veritas` block and a patch against
   `constitution/`, both under the state directory's proposals folder. Neither is applied by the
   engine: the patch is generated from a read of the constitution and never applied, and a test
   checks `constitution/` and the manifest are byte-identical afterwards.

## Increments

In this order, each ending in a commit with its tests and checks:

1. Crate with dataset, canonical version and typed errors.
2. Evaluation by `veritas-infer` with integer metrics, differential against `solve_naive`.
3. Non-recursive search, then recursion, with the guards above.
4. Engine CLI: `--learn`, report storage, observatory listing. **Done.** `veritas-engine --learn <dataset.json> --bias <bias.json>` writes `<state>/learned/<id>.json` (the id is the hash of the canonical text, which the file carries) and the Observatory lists them under *Learned*, marking a file whose id does not match as invalid. The bias file has no `reserved` field: the engine fills it with the bias's predicates that the constitution already knows (`Model::knows`). The search limits are optional fields of the bias file, capped by the library's ceilings.
5. `--promote-learned`: block and patch, constitution untouched. **Done.** `veritas-engine --promote-learned <report id>` re-checks the stored report, then writes `<state>/proposals/<id>.md` (a `veritas` block) and `<id>.patch` (creates `constitution/LEARNED_<id12>.md`; `git apply --check` is the test oracle). Nothing is applied. Limit: it checks that no head is already used, not that the whole program stays stratifiable with the constitution; adopting the file and regenerating the manifest is the operator's step, and `--check` then judges it.
6. The agent's read-only `learn` operation. **Done.** `knowledge` op `learn` with `dataset` and `bias` as inline JSON text (64 KiB and 8 KiB). The budget is fixed (2000 candidates, 300 solves, 20 000 steps each) and a bias that sets `max_candidates`, `max_evaluations` or `max_steps` is refused. It takes no store lock, creates no entity and writes no file; the answer carries `persisted: false`.
7. Export from decisions and the ledger. **Done for decisions; not for the ledger.** `--list-decisions` names recorded decisions (`d` and 12 hex of the SHA-256 of the line, so it survives compaction); `--export-dataset <labels.json>` turns the ones the operator labeled into `<state>/datasets/<version>.json`. A decision carries no reviewed label, so the operator supplies them (`target`, `reviewer`, `positives`, `negatives`). Facts are unary predicates from closed vocabularies (`acts_<action>`, `owes_<check>`, `outcome_<o>`, `tool_<t>`, `source_<s>`), because the learner's bodies have no constants. Ledger entities are not exported: `consulted` is left out on purpose. Linking a decision to what actually ran and its outcome (todo.md item 9) is not built, so a label is a reviewer's judgment, not an observed result.
8. `docs/security-boundaries.md` rows, benchmarks in `docs/maturity/baseline.md`, final report.

## Operational feedback (todo P6)

From a decision to an outcome to a reviewed example to a rule, and back to a prediction.

1. **Correlation.** The hook gives each tool call an opaque id, `x` and 16 hex digits of a hash of the
   session and the harness's call id (`tool_use_id`, the same in `PreToolUse` and `PostToolUse`).
   `decisions.jsonl` keeps it on the decision; `outcomes.jsonl` keeps it on what the hook saw after:
   the tool and whether the harness said the call `succeeded`, `failed` or said nothing usable. Neither
   file keeps the session id, the call id, the output or the arguments (a test puts a secret in the
   output and the command). A harness that names no call id gives no id, and then nothing matches.
2. **Link.** By id only. A repeated command is a new call with its own id and its own outcome. An id on
   two decisions or two outcomes is ambiguous and matches nothing; a decision with no id, or with no
   outcome, matches nothing either.
3. **Review.** The operator writes, per decision, four separate answers (`semantic` correct, wrong or
   unknown; `requirements` met, unmet or unknown; `incident` none, observed, not_monitored or
   unknown; `human` none, approved, corrected, rejected or unknown). The exit status is a fifth,
   observed, fact and is never a verdict: a zero exit with a wrong result is an error; a success nobody
   judged, and a run nobody monitored for incidents, stay **unlabeled**. A decision that let a call run
   needs an outcome to be judged. `human` is recorded and does not decide, because a person approving a
   question does not say it was right to ask it.
4. **Export.** `--learned export-reviewed --on reviews.json` writes a versioned dataset. The target
   holds for a decision that was an error: positives are errors, negatives decisions that held up, and
   an unlabeled decision is an explicit `unknown` with its reason, never a label. Each example is
   `observed`, `reviewed`, annotated by the reviewer. Facts are the closed vocabularies of
   `--export-dataset` plus `ran_succeeded|failed|unknown`. `meta.name` is `operational-<partition>`
   (`training`, `validation`, `test`), one file per part.
5. **Replay.** `--learned replay --report <id> --on <dataset>` tries a stored rule on reviewed cases,
   offline. Against the current rules, which flag nothing, each case is *corrected* (an error the rule
   flags), a *regression* (a decision that held up, flagged), *unchanged* (an error it misses, or a
   decision it leaves right) or *insufficient evidence* (unlabeled). Changed cases are listed with the
   outcome the record holds. A flagged case is one the rule says should not have passed as it did;
   nothing changes until the operator adds the proposal to the constitution and regenerates the
   manifest. The replay neither reads nor writes the constitution or the record of decisions, keeps
   only an estimate under `replays/`, and refuses training cases and datasets that are not operational.
6. **Sealed test cases.** Validation cases may be replayed freely while a proposal changes. Test cases
   are refused until `--promote-learned` has written the proposal: a guard against the operator tuning
   on them by accident, not a boundary against an agent, who cannot run the command.
7. **After adoption.** `--learned follow-up --report <id> --on <later reviewed dataset>` sets the kept
   estimate beside the same rule on cases decided afterwards (corrected and regression rates as exact
   fractions, and whether there were more regressions or fewer corrections than estimated). The later
   cases are the next dataset version's examples; they come from `export-reviewed` like the first.

8. **Trace.** `--learned trace --report <decision id>` gives the decision, how it links to an outcome and
   every stored dataset that holds it with its label; `--report <dataset version>` gives the dataset's
   cases, each with whether its decision is still in the record. Read-only.

Not done: the Observatory does not show these counts (P11); the ledger's evidence (`obs:` entities) is
not an input to an outcome; the harness's `PostToolUseFailure` event is not handled, so a call that
failed outright leaves no outcome and reads as *no outcome*, not as *failed*.
