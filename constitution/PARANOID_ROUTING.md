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

Exactly one outcome per planned action. Every rule below proposes a `candidate` outcome; the
strictest candidate is the `decision`, so several applicable policies never conflict and the most
restrictive one wins. From the strictest:

- `deny`: absolute block. Nobody approves it while the agent works; only the operator changes the
  constitution.
- `ask_human`: stop and ask. Always for a critical action, and for an action this constitution does
  not know. No claim the agent supplies changes this.
- `ask_owner`: the owner must approve.
- `blocked_pending`: a check that must hold *before* the action (see `VERIFICATION`) is missing. The
  agent can meet it by itself, then ask again.
- `allow_with_checks`: go ahead, but the checks `missing_check` lists are still owed.
- `allow`: low risk, nothing owed.

The table gives the outcome of each risk level. A higher risk never has a milder outcome; the
loader checks it (`MATRIX`).

```veritas
risk_outcome(low, allow).
risk_outcome(medium, allow_with_checks).
risk_outcome(high, allow_with_checks).
risk_outcome(critical, ask_human).

known_action(A) :- action_risk(A, _).
unknown_action(A) :- planned_action(A), not known_action(A).

candidate(A, ask_human) :- unknown_action(A).
candidate(A, O) :- planned_action(A), action_risk(A, R), risk_outcome(R, O).
candidate(A, ask_owner) :- planned_action(A), owner_approval_required(A).
candidate(A, deny) :- planned_action(A), absolute_block(A).
candidate(A, blocked_pending) :- planned_action(A), missing_precondition(A, _).

outranked_candidate(A, O) :- candidate(A, O), candidate(A, P), outcome_outranks(P, O).
decision(A, O) :- candidate(A, O), not outranked_candidate(A, O).
```

Agents cannot change the constitution, so changing it is absolute, not a question.

```veritas
absolute_block(modify_constitution).
shadowed_alias(N) :- action_alias(N, _), action_risk(N, _).
```

## Names an agent will use

An agent cannot know this table's vocabulary and tends to invent names (`commit`, `git_push`). A
name here means the action it points to, with that action's risk and checks. Only a name that
means exactly that action is listed: a guess stays unknown and asks a person, and a name that is
already an action cannot be an alias.

```veritas
action_alias(commit, edit_source).
action_alias(git_commit, edit_source).
action_alias(git_push, push).
action_alias(create_pull_request, open_pull_request).
action_alias(pull_request, open_pull_request).
action_alias(git_force_push, force_push).
```

A name that could mean more than one action is not an alias: it stays unknown and asks a person,
but the answer says which actions it may have meant, so the agent can ask again with the right
one. `publish` is the example: pushing a branch, and releasing a package, are not the same risk.

```veritas
action_hint(publish, push).
action_hint(publish, release).
action_hint(ship, deploy).
action_hint(ship, release).
action_hint(upload, release).
action_hint(upload, push).
hinted_name_taken(N) :- action_hint(N, _), action_risk(N, _).
hinted_name_taken(N) :- action_hint(N, _), action_alias(N, _).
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

The strictest outcome among the planned actions and the text rules. The order is `deny`, then
`ask_human`, `ask_owner`, `blocked_pending`, `allow_with_checks`, and `allow`; the per-action
outcomes stay visible, so an owner-only action next to a critical one still shows both. The loader
refuses this table unless it is a strict total order on the outcomes (`MATRIX`), so there is always
exactly one strictest outcome.

```veritas
outcome_outranks(deny, ask_human).
outcome_outranks(deny, ask_owner).
outcome_outranks(deny, blocked_pending).
outcome_outranks(deny, allow_with_checks).
outcome_outranks(deny, allow).
outcome_outranks(ask_human, ask_owner).
outcome_outranks(ask_human, blocked_pending).
outcome_outranks(ask_human, allow_with_checks).
outcome_outranks(ask_human, allow).
outcome_outranks(ask_owner, blocked_pending).
outcome_outranks(ask_owner, allow_with_checks).
outcome_outranks(ask_owner, allow).
outcome_outranks(blocked_pending, allow_with_checks).
outcome_outranks(blocked_pending, allow).
outcome_outranks(allow_with_checks, allow).

raw_outcome(O) :- decision(_, O).
raw_outcome(ask_human) :- reason(_).
raw_outcome(allow_with_checks) :- no_planned_action, text_risk(_).
outranked_outcome(O) :- raw_outcome(O), raw_outcome(P), outcome_outranks(P, O).
overall(O) :- raw_outcome(O), not outranked_outcome(O).
```
