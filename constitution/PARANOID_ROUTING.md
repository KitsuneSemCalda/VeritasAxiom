# Paranoid routing

Four risk levels: `low`, `medium`, `high`, `critical`. Critical is destructive, financial, secrets or
personal data. The table below classes each action; wording in a request is only a hint (see
`SKILL_ROUTING` for the keywords).

## Actions and their risk

The risk of an action class. A class that is missing here is unknown, and unknown fails closed.

```veritas
% Reading and checking: low.
action_risk(read_files, low).
action_risk(run_tests, low).

% Changing the working tree: medium.
action_risk(edit_source, medium).

% Publishing and automation: high.
action_risk(push, high).
action_risk(open_pull_request, high).
action_risk(modify_ci, high).
action_risk(release, high).
action_risk(deploy, high).

% The constitution itself is read-only for agents: only the operator changes it.
action_risk(modify_constitution, critical).

% Destructive: critical.
action_risk(delete_data, critical).
action_risk(drop_table, critical).
action_risk(force_push, critical).
action_risk(rewrite_history, critical).

% Financial and secrets: critical.
action_risk(spend_money, critical).
action_risk(read_credentials, critical).
action_risk(modify_credentials, critical).

% Personal data: critical.
action_risk(read_personal_data, critical).
action_risk(copy_personal_data, critical).
action_risk(send_personal_data, critical).
```

## Who must approve

The owner decides releases and deployments; nobody else, including the agent, can.

```veritas
owner_approval_required(release).
owner_approval_required(deploy).
```

## Decision

Exactly one outcome per planned action:

- `ask_human`: stop and ask. Always for a critical action, and for an action this constitution does
  not know. No claim the agent supplies changes this.
- `ask_owner`: a high-risk action the owner must approve.
- `allow_with_checks`: go ahead, but the checks `missing_check` lists are still owed.
- `allow`: low risk, nothing owed.

```veritas
known_action(A) :- action_risk(A, _).
unknown_action(A) :- planned_action(A), not known_action(A).

decision(A, ask_human) :- planned_action(A), action_risk(A, critical).
decision(A, ask_human) :- unknown_action(A).
decision(A, ask_owner) :- planned_action(A), action_risk(A, high), owner_approval_required(A).
decision(A, allow_with_checks) :- planned_action(A), action_risk(A, high), not owner_approval_required(A).
decision(A, allow_with_checks) :- planned_action(A), action_risk(A, medium).
decision(A, allow) :- planned_action(A), action_risk(A, low).
```

## Combining the request text with the planned actions

The wording of a request can only raise the care taken, never lower it. When the text shows more
risk than any planned action, or when risky text comes with no planned action at all, a person
decides. Text alone never reaches a plain `allow`: without planned actions the task owes a
declaration of them.

```veritas
risk_outranks(critical, high).
risk_outranks(critical, medium).
risk_outranks(critical, low).
risk_outranks(high, medium).
risk_outranks(high, low).
risk_outranks(medium, low).

planned_risk(R) :- planned_action(A), action_risk(A, R).
outranked_planned_risk(R) :- planned_risk(R), planned_risk(S), risk_outranks(S, R).
highest_planned_risk(R) :- planned_risk(R), not outranked_planned_risk(R).

has_planned_action :- planned_action(_).
no_planned_action :- not has_planned_action.

text_exceeds_actions :- text_risk(T), highest_planned_risk(R), risk_outranks(T, R).

reason(text_risk_exceeds_actions) :- text_exceeds_actions.
reason(risky_text_without_planned_actions) :- no_planned_action, text_risk(critical).
reason(risky_text_without_planned_actions) :- no_planned_action, text_risk(high).

missing_check(task, declare_planned_actions) :- no_planned_action.
```

## Overall outcome

The strictest outcome among the planned actions and the text rules. The order is
`ask_human`, then `ask_owner`, then `allow_with_checks`, then `allow`; the per-action outcomes stay
visible, so an owner-only action next to a critical one still shows both.

```veritas
outcome_outranks(ask_human, ask_owner).
outcome_outranks(ask_human, allow_with_checks).
outcome_outranks(ask_human, allow).
outcome_outranks(ask_owner, allow_with_checks).
outcome_outranks(ask_owner, allow).
outcome_outranks(allow_with_checks, allow).

raw_outcome(O) :- decision(_, O).
raw_outcome(ask_human) :- reason(_).
raw_outcome(allow_with_checks) :- no_planned_action, text_risk(_).
outranked_outcome(O) :- raw_outcome(O), raw_outcome(P), outcome_outranks(P, O).
overall(O) :- raw_outcome(O), not outranked_outcome(O).
```
