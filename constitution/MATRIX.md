# Matrix

The decision tables of this constitution are closed: every value comes from a finite, declared
domain; every combination has exactly one answer; and a constitution that breaks that is not used.
This file declares the domains and the constraints. `veritas-engine` reads them when it loads the
constitution and refuses to start if any is violated, naming the rule. Nothing here decides an
action; `PARANOID_ROUTING` and `VERIFICATION` do. This file only says what those tables must look
like.

The constraints, each with what it catches:

- `domain(Name, Value)`: `Value` belongs to the finite domain `Name`.
- `typed(Pred, Column, Domain)`: column `Column` (from 1) of `Pred` holds values of `Domain`, in
  facts and in rule heads. Catches a misspelled action, risk or outcome.
- `key1(Pred, C)`, `key2(Pred, C1, C2)`: at most one row per key. Catches two answers for one key.
- `total(Pred, Column, Domain)`: every value of `Domain` appears in that column. Catches a state
  with no handling.
- `order(Pred, Domain)`: `Pred` is a strict total order on `Domain` (irreflexive, asymmetric,
  transitive, and every pair is ordered). Catches two maximal outcomes.
- `refers(P, C, Q, D)`, `refers2(P, C1, C2, Q, D1, D2)`: the values in `P` also appear in `Q`.
  Catches a reference to something that does not exist.
- `grid3(Pred, D1, D2, D3)`: `Pred` has four columns; every combination of the first three, drawn
  from the domains, has exactly one row. Catches a missing or doubled cell of a table keyed by
  three attributes (`EPISTEMIC.md`).
- `acyclic(Pred, From, To)`: the graph from column `From` to column `To` has no cycle. Catches a
  transition table that lets knowledge go back to a state it left.
- `partition(P, Q, Domain)`: unary `P` and `Q` are disjoint and together cover `Domain`. Catches an
  origin that is both trusted and untrusted, or neither.
- `forbidden(Pred)`: `Pred` has no rows. A rule derives the bad case, and this says it must not
  happen: the check owed before an action accepting the agent's own word is the case in use.
- `monotone(RiskOrder, Table, OutcomeOrder)`: if one risk outranks another, its outcome in `Table`
  is the same or stricter. Catches raising the risk and lowering what is required.

## Domains

```veritas
domain(outcome, allow).
domain(outcome, allow_with_checks).
domain(outcome, blocked_pending).
domain(outcome, ask_owner).
domain(outcome, ask_human).
domain(outcome, deny).

domain(risk, low).
domain(risk, medium).
domain(risk, high).
domain(risk, critical).

domain(stage, before_execution).
domain(stage, completion).

domain(check, tests_passed).
domain(check, research_recorded).
domain(check, diff_reviewed).
domain(check, workflow_reviewed).
domain(check, backup_or_scope_confirmed).
domain(check, business_day).
domain(check, declare_planned_actions).

domain(action, A) :- action_risk(A, _).
```

## Constraints

```veritas
typed(action_risk, 2, risk).
typed(risk_outcome, 1, risk).
typed(risk_outcome, 2, outcome).
typed(candidate, 2, outcome).
typed(decision, 2, outcome).
typed(required_check, 2, check).
typed(check_stage, 2, check).
typed(check_stage, 3, stage).
typed(outcome_outranks, 1, outcome).
typed(outcome_outranks, 2, outcome).
typed(risk_outranks, 1, risk).
typed(risk_outranks, 2, risk).

key1(action_risk, 1).
key1(risk_outcome, 1).
key2(check_stage, 1, 2).

total(risk_outcome, 1, risk).

order(outcome_outranks, outcome).
order(risk_outranks, risk).

monotone(risk_outranks, risk_outcome, outcome_outranks).

refers(owner_approval_required, 1, action_risk, 1).
refers(absolute_block, 1, action_risk, 1).
refers(required_check, 1, action_risk, 1).
refers2(check_stage, 1, 2, required_check, 1, 2).

typed(action_alias, 2, action).
key1(action_alias, 1).
refers(action_alias, 2, action_risk, 1).
forbidden(shadowed_alias).
typed(action_hint, 2, action).
refers(action_hint, 2, action_risk, 1).
forbidden(hinted_name_taken).

typed(check_accepts, 1, check).
typed(check_accepts, 2, provenance).
total(check_accepts, 1, check).
forbidden(word_before_the_fact).
```
