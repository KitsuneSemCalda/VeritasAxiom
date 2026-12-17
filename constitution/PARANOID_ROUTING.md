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
