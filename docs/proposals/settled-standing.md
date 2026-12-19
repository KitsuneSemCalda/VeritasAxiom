# Proposal: a `settled` standing, for the survivor of a settled conflict

Status: proposed, for the operator. Nothing in `constitution/` was changed.

## The problem

When two valid entities conflict, both become `contradicted`. If an investigation then refutes one,
the other stays `contradicted` for good: it is kept out of derivations and not taken as false, but
nothing releases it (audit finding C2, `semantic-audit.md`). Going back to `open` is not an option:
`acyclic(standing_step, 1, 2)` makes the server refuse to start with `contradicted -> open`.

## The change to `constitution/EPISTEMIC.md`

Add a value that is reached only forward, so the matrix stays acyclic. Four additions, each next to
its siblings:

```
domain(standing, settled).                                       % with the other standing values

epistemic_state(V, settled, stale, stale) :- domain(verification, V).     % next to the open rows
epistemic_state(V, settled, current, V) :- domain(verification, V).

standing_step(contradicted, settled).                            % next to the other standing steps
standing_step(settled, refuted).

step_needs_evidence(standing, contradicted, settled).            % the conflict that was settled
step_needs_evidence(standing, settled, refuted).
```

In prose: `settled` means a conflict put this entity in question and the investigation ended in its
favour (the other side was refuted); it is labelled like an `open` entity, by its verification.

### What was checked

On a copy of the constitution with exactly these lines and a regenerated manifest,
`veritas-engine --check` answers `ok: 40 cells checked, no violations`, so the matrix accepts it
(grid, domains, references and acyclicity). That is all that was checked.

### Not checked, and needed to make it work

The constitution alone does nothing. The engine does not yet:

1. Treat `settled` as clean. `Graph::clean` accepts only `standing == open`, so a settled entity
   would still be invalid and out of derivations.
2. Apply the step. `maintain` would have to move a contradicted entity to `settled` when every
   conflict that put it in question has a refuted side, and only when the constitution declares the
   step.
3. Decide a later conflict. A settled entity can never be contradicted again (that would be a cycle),
   yet it would be valid, so a new conflict with it would be open with nobody to contradict, and
   `maintain` would ask the ledger for a step it refuses. Options: contradict only the other side;
   or leave a conflict between two settled entities open and owed to a person. The first is the
   simpler; both need a test.
4. Update `tests/reference_constitution.rs`, which pins what the constitution says.

The tests to write first: the survivor is `settled` and usable as a premise again; it stays
`contradicted` when only one of several conflicts is settled; a later conflict with it does not
break `maintain`; the history keeps both steps.

## The alternative

Keep standing forward-only and model recovery as a **new entity** related to the old one, as the
mission suggests when a transformation changes meaning: the contradicted claim stays in the history
and a successor is declared and supported on its own. No constitution change, but the survivor has
to be re-established by hand.

## Decision for the operator

Whether to add `settled` (a constitution change plus the engine work above), or to keep the limit and
use successor entities.
