# `veritas-learn`: inductive learning of Datalog rules (proposal)

Status: **proposed**. No code exists. Nothing here is decided until the operator approves the
questions at the end.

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
- `recursion` is off for the first version (see Increments).

### Hypothesis and report

```
Hypothesis { clauses: Vec<Clause> }                // rendered as Datalog text, in a fixed order
Metrics    { tp, fp, fn_, tn }                     // integers
Report {
  id: sha256 of the canonical report body,
  dataset: DatasetVersion, bias_digest, learner: crate version,
  hypothesis, train: Metrics, holdout: Metrics,
  search: { candidates_examined, candidates_skipped, steps_used, exhausted: bool }
}
```

- **Metrics are integers.** Precision and recall are reported as the counts they come from and
  compared by cross-multiplication. No floats in anything that orders or selects, so the result
  cannot differ between machines. A display form may print a decimal.
- `exhausted: true` means the budget ran out, so "no better rule exists" is **not** claimed. This is
  the same rule as `solve` returning a typed error instead of an empty model.

## Search

Deterministic sequential covering:

1. Enumerate candidate clauses for the target by increasing body length, in a fixed canonical order
   (predicate order from the bias, then variable naming by first occurrence). Isomorphic clauses
   (equal up to variable renaming) are generated once.
2. Reject a candidate whose measured coverage of negatives exceeds `max_false_positives` (default 0)
   or whose coverage of positives is below `min_support` (default 2). A rule that fits one example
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

**Holdout split.** Deterministic: an example goes to holdout when the SHA-256 of its `id` and a
split label, taken modulo `k`, is zero. No randomness, stable under reordering, and an example cannot
be moved by changing its position. The learner never sees holdout examples while searching.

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
   as an entity `learned:<id>` whose origin is not in `trusted_origin`. The existing step tables then
   make it unable to satisfy a premise on its own; a test says so.
5. **Agent surface.** Open question 2.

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

Recursion, predicate invention, numeric thresholds, statistical noise models, ranking by anything but
the integer counts, and a trained or remote component of any kind. Each can be added on a measured
need; none is needed to learn `grandparent` from `parent`.

## Questions for the operator

1. **Scope of v1.** Non-recursive clauses with optional negation, as above. Is recursion needed
   (`ancestor`) in the first version? It enlarges the search and the way a hostile dataset can spend
   the budget.
2. **Agent access.** Should an agent be able to run a bounded, read-only `learn` operation through
   the existing `knowledge` tool (no persistence, report returned), or is learning operator-only
   through the CLI? Recommended: operator-only first; add the tool operation later if a use appears.
3. **Where datasets come from.** Hand-written JSON by the operator, or also exported from the
   decisions record and the epistemic ledger? The export touches data that was designed to hold no
   arguments or values (`observatory.md`), so it needs its own review.
4. **Defaults.** `max_false_positives = 0` and `min_support = 2`. Keep, or does the operator want
   noise tolerance from the start?
5. **Promotion format.** A fenced block in a proposals file the operator pastes by hand (as
   proposed), or a patch file for `git apply`.
