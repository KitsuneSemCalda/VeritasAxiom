# Epistemic matrix

What kind of thing a piece of knowledge is, and how far it can be trusted, are different questions.
The kind never changes; the state does. This file separates them and closes the states: every
combination of the attributes below has exactly one label, and knowledge moves between values only
along the steps declared here. Nobody, agent or not, promotes knowledge by saying so: a step that
confers `verified` needs an origin from the trusted list.

Open-world rule: the matrix closes the *control* vocabulary. It does not say that what is absent
from the library is false. `unknown` means nobody has looked; it is not a negative finding.

## Kinds (fixed for an entity)

`hypothesis` (registered, not yet investigable), `claim` (investigable statement), `axiom`
(accepted without proof by the operator), `evidence` (an observation or a measurement), `rule`,
`conclusion`, `proof`, `contradiction`. Only a `conclusion` or a `proof` can be *derived*: the
others are asserted.

## Attributes (orthogonal)

- `verification`: `unknown` (nobody has looked), `unverified` (stated, nothing attached),
  `supported` (evidence attached, not yet checked for origin and integrity), `verified`
  (provenance and integrity checked by an origin that is not the agent).
- `standing`: `open`, `contradicted` (something conflicts with it; an investigation is owed),
  `refuted` (a justification was invalidated or the entity was disproved).
- `freshness`: `current` or `stale` (what it rests on changed; revalidation is owed).
- `basis`: `asserted` or `derived`. A derived conclusion may rest on premises that are not
  verified: derivation is validity of form, not truth of the premises.
- `provenance`: where the support came from. `agent_declared` and `unknown` never confer
  `verified`; the rest do.

The single label of an entity is `epistemic_state(Verification, Standing, Freshness, Label)`:
refuted beats contradicted beats stale beats the verification value.

```veritas
domain(kind, hypothesis).
domain(kind, claim).
domain(kind, axiom).
domain(kind, evidence).
domain(kind, rule).
domain(kind, conclusion).
domain(kind, proof).
domain(kind, contradiction).

domain(verification, unknown).
domain(verification, unverified).
domain(verification, supported).
domain(verification, verified).

domain(standing, open).
domain(standing, contradicted).
domain(standing, refuted).

domain(freshness, current).
domain(freshness, stale).

domain(basis, asserted).
domain(basis, derived).

domain(provenance, agent_declared).
domain(provenance, unknown).
domain(provenance, observed).
domain(provenance, computed).
domain(provenance, independent).
domain(provenance, human).

domain(label, unknown).
domain(label, unverified).
domain(label, supported).
domain(label, verified).
domain(label, stale).
domain(label, contradicted).
domain(label, refuted).

derivable_kind(conclusion).
derivable_kind(proof).

trusted_origin(observed).
trusted_origin(computed).
trusted_origin(independent).
trusted_origin(human).
never_trusted(agent_declared).
never_trusted(unknown).

epistemic_state(V, refuted, F, refuted) :- domain(verification, V), domain(freshness, F).
epistemic_state(V, contradicted, F, contradicted) :- domain(verification, V), domain(freshness, F).
epistemic_state(V, open, stale, stale) :- domain(verification, V).
epistemic_state(V, open, current, V) :- domain(verification, V).

% Allowed steps. Verification and standing only move forward; freshness may go round
% (stale, revalidated, current, stale again), which is what revalidation is.
verification_step(unknown, unverified).
verification_step(unverified, supported).
verification_step(supported, verified).
standing_step(open, contradicted).
standing_step(contradicted, refuted).
standing_step(open, refuted).
freshness_step(current, stale).
freshness_step(stale, current).

% Where an entity starts on each axis.
initial_state(verification, unknown).
initial_state(standing, open).
initial_state(freshness, current).

% What the system does by itself when support is lost or two valid things conflict. Both are
% steps declared above; nothing else is done without a caller, and nothing is promoted.
invalidation_effect(freshness, stale).
conflict_effect(standing, contradicted).

% A human origin names who answers for it. The agent's own calls never carry an authority
% (the server sets them), so this is reachable only through the operator's `--attest`.
origin_needs_authority(human).

% The step that confers `verified` is the only one that asks for a trusted origin.
step_needs_trusted_origin(verification, supported, verified).

% Steps that must name the evidence they rest on. Moving to `refuted` or `contradicted` names the
% evidence that conflicts; the step that makes something stale names what changed.
step_needs_evidence(verification, unverified, supported).
step_needs_evidence(verification, supported, verified).
step_needs_evidence(standing, open, contradicted).
step_needs_evidence(standing, contradicted, refuted).
step_needs_evidence(standing, open, refuted).
step_needs_evidence(freshness, current, stale).
```

## Premises the logic may use

Knowledge enters a derivation only when it is a statement (one ground atom) and its state allows
it. A leaf has to be at least `supported`: a claim nobody has attached evidence to is `unknown` or
`unverified`, which is not the same as false, so it is left out rather than negated. Whatever is
`contradicted`, `refuted` or `stale`, or that lost its support, is out whatever its verification.
A derived conclusion is admissible while its justifications stand and were made under this
version of the rules. Deriving a conclusion does not raise the standing of its premises.

```veritas
premise_admissible(supported).
premise_admissible(verified).
```

## Constraints

```veritas
typed(derivable_kind, 1, kind).
typed(premise_admissible, 1, verification).
typed(trusted_origin, 1, provenance).
typed(never_trusted, 1, provenance).
typed(origin_needs_authority, 1, provenance).
typed(epistemic_state, 1, verification).
typed(epistemic_state, 2, standing).
typed(epistemic_state, 3, freshness).
typed(epistemic_state, 4, label).
typed(verification_step, 1, verification).
typed(verification_step, 2, verification).
typed(standing_step, 1, standing).
typed(standing_step, 2, standing).
typed(freshness_step, 1, freshness).
typed(freshness_step, 2, freshness).

refers(invalidation_effect, 2, freshness_step, 2).
refers(conflict_effect, 2, standing_step, 2).
grid3(epistemic_state, verification, standing, freshness).
partition(trusted_origin, never_trusted, provenance).
acyclic(verification_step, 1, 2).
acyclic(standing_step, 1, 2).
```
