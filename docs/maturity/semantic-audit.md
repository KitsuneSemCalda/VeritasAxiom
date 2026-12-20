# Semantic and epistemic audit

Hypotheses were written as tests in `crates/veritas-engine/tests/semantic_audit.rs` before any fix.
Each test states what should hold, runs against the real binary and the real constitution, and was
checked in both directions: red without the guard, green with it.

## Confirmed and fixed

| # | Hypothesis | Result | Fix |
|---|------------|--------|-----|
| H1 | A true calculation supports an unrelated claim (`2 + 2 = 4` supported "the algorithm is thread-safe") | Confirmed | `calculate` supports only the claim whose statement is `calc("function", "args", "result")`, what was computed. Any other claim is refused, with the statement it would need. |
| H2 | A justification can pass as the engine's by naming its rule `datalog@<version>:...` | Confirmed (the claim became retained knowledge) | `Justification.engine` is set only by `derive`; `justify` always writes `false`. Provenance is a server-controlled field, not a text prefix. |
| H3 | A step can reach `supported` citing evidence nobody recorded | Confirmed | `supported` or `verified` on the verification axis needs every cited name declared as `evidence`. |
| H5 | A passing test run supports a claim about a broader property | Confirmed | `observe` supports only the claim stating `observed("check")`, bound to that check, that directory and that working tree; any other claim is refused. |
| H7 | Research recorded for one question satisfies the research obligation of another | Confirmed | `decide` takes an optional `question`; a source counts only if its statement is `source_for("<question>")`. Without a question only sources that state none count; a scoped source never counts for a request that names none. |
| H8 | An agent declares a conflict between its own claim and evidence the server computed, and the server's evidence is contradicted | Confirmed | In an open conflict, when exactly one side is server-made (a calculation, an observation, an operator attestation) only the other side is contradicted. Two server-made or two agent-made sides are both contradicted as before. |
| H4 | An axiom an agent declared becomes a premise of derivations | Confirmed | An axiom is a premise only when `verified`, which requires a trusted origin the agent cannot claim. |

The negation defect (a conclusion resting on `not p(X)` survived `p(a)`) was confirmed and fixed
earlier; see `412bde9e7`.

## Open by decision: evidence the server cannot judge

Whether a free document or note is relevant to a claim is not decidable by code. An agent can reach
`supported` (never `verified`) citing evidence it declared, and the constitution lets `supported`
claims be premises (`premise_admissible`). The operator chose to record the link without
restricting it (H6): `state` lists `evidence_links`, each cited evidence with its origin and
whether the server checked it (`computed`, `observed`) or the agent only declared it. The risk
remains until the operator decides whether agent-linked support may feed derivations.

## Consequences to know about

- Stores written before this change have no `engine` flag. Their derived conclusions read as agent
  justifications, so they are no longer retained until `derive` runs again. Nothing is lost; the
  history stays.
- Free-text evidence on other axes (freshness, and so on) is unchanged.
- Claims that `calculate` supports now carry a statement. Existing callers must declare it.

## Context, what is covered

Research is scoped to the question it answers (H7). Calculations and observations are already scoped
by what they state (H1, H5) and an observation by its working tree and directory. Not covered:
version and time range of a source, and assumptions or operational constraints as conditions of a
claim; sources recorded without any statement still satisfy a request that names no question, which
is the earlier behavior. Making the question mandatory is a constitution decision.

## Contradictions: confirmed and left open

C2. When one side of a conflict is refuted, the other side stays `contradicted` for good. It is
kept out of derivations (so nothing is concluded from it) and not taken as false, but nothing
releases it. This is the constitution's design: `standing` only moves forward and the matrix
refuses a cycle (`contradicted -> open` stops the server at start). Releasing it needs a new
standing value (for example `settled`) declared in `EPISTEMIC.md`, with its step, its evidence, its
`epistemic_state` rows and the engine's notion of a clean entity. That is the operator's decision;
`the_survivor_of_a_settled_conflict_stays_contradicted_...` records today's behavior.

Also open: a conflict carries no reason and no scope, there is no way to withdraw a conflict, and
no resolution by context or by refining a hypothesis.

## Intent operations

`assert`, `support`, `challenge` and `explain` (`src/intent.rs`) are compositions of the primitives
and call back through the same entry, so no guard is bypassed. Checked: a kind an agent has no
authority to state is refused and declares nothing; a refused `support` leaves no record; no intent
reaches `verified`; `explain` writes nothing and calls the unknown unknown. Not built: `question`,
`hypothesize` (use `assert` with kind `hypothesis`), `investigate`, `derive`, `verify`, `resolve`,
`revalidate` and `decide` by intent. `derive`, `what_if` and `decide` already exist as primitives
or tools.

### Property and fuzz checks of the intents

`tests/intent_props.rs` runs random sequences of intents mixed with hostile primitive calls on a
real server (60 sequences, a fresh store each, a fixed setup of two asserted entities) and checks,
after every call: nothing is `verified`, a refused call and every `explain` change nothing
observable, and a kind an agent may not state appears only if a primitive `declare` made it. It
also requires the generator to reach accepted calls of each intent, so it cannot pass by never
getting there. Removing the kind limit, or the evidence precheck in `support`, makes it fail.

`fuzz/fuzz_targets/knowledge_intent.rs` (in the CI matrix) drives the same operations from bytes. Its
first run found a real defect: `assert` on an entity that a primitive `step` had recorded without
declaring it declared the entity and then failed on a step it no longer needed, so a refused call
left a declaration behind. Fixed (the step is taken only from `unknown`), with a regression test.
After the fix: 2,498 executions in 91 seconds, no finding. That is a short run, not a proof.

## Not examined yet

Relations between evidence and proposition beyond calculations (`supports`,
`refutes`, `depends_on`), domain
vocabularies and an intent-level interface. These are the later phases of the mission and are open.

The guards that were added are code, not constitution rules: the constitution is read-only for the
agent and its operator has to change it. Moving H1, H3 and H4 into it is a decision for the operator.
