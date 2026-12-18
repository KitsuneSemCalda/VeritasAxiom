# Verification

What an agent must show before the work counts. A check is an evidence kind: the agent asserts
`has_evidence(Kind)` with a `source` that says where the proof is (a CI run, a command output, a
file). The server cannot verify the source, so a human reading the proof should open it.

A check is done when the agent claims the evidence, or when a measurement the server computed says
so (`business_day`, below). Evidence kinds: `tests_passed` (the project's tests ran green on the pinned toolchain),
`diff_reviewed` (the diff was read in full), `workflow_reviewed` (a change to CI was read for
permissions and secrets), `backup_or_scope_confirmed` (for a destructive action: a backup exists or
the exact scope was confirmed). The last is shown to the human who decides; it never replaces them.

## Checks owed per action

```veritas
required_check(edit_source, tests_passed).
required_check(push, tests_passed).
required_check(open_pull_request, tests_passed).
required_check(open_pull_request, diff_reviewed).
required_check(modify_ci, workflow_reviewed).
required_check(release, tests_passed).
required_check(deploy, tests_passed).

% Releases and deployments go out on a business day. The agent asks `decide` to run
% `date.is_business_day` with the date and the holidays, and names the result `business_day`.
required_check(release, business_day).
required_check(deploy, business_day).

required_check(delete_data, backup_or_scope_confirmed).
required_check(drop_table, backup_or_scope_confirmed).
required_check(force_push, backup_or_scope_confirmed).
required_check(rewrite_history, backup_or_scope_confirmed).

% A check is done only by an origin the constitution accepts for *that* check. What the agent
% says (`has_evidence`) counts only where `agent_declared` is accepted; a result the hook watched
% (`observed_evidence`) where `observed` is; a `calc` result (`measured`) where `computed` is.
check_done(Check) :- has_evidence(Check), check_accepts(Check, agent_declared).
check_done(Check) :- observed_evidence(Check), check_accepts(Check, observed).
check_done(Check) :- measured(Check, true), check_accepts(Check, computed).

% What may satisfy each check. The tests are watched by the hook; the business day is computed.
% The rest has no witness yet: until a channel for human confirmation exists, the agent's word is
% accepted for them, and only for checks that are owed after the action (see below).
check_accepts(tests_passed, observed).
check_accepts(business_day, computed).
check_accepts(diff_reviewed, agent_declared).
check_accepts(workflow_reviewed, agent_declared).
check_accepts(backup_or_scope_confirmed, human).
check_accepts(declare_planned_actions, agent_declared).

% A measurement is bound to the function allowed to produce it: naming a result `business_day`
% is not enough, and `decide` refuses a measurement whose name is bound to another function.
measurement_function(business_day, "date.is_business_day").

% No check owed before the action may be satisfied by the agent's own word.
word_before_the_fact(Check) :- check_accepts(Check, agent_declared), check_stage(_, Check, before_execution).

missing_check(A, Check) :- planned_action(A), required_check(A, Check), not check_done(Check).
```

## When a check is owed

A check is owed *after* the action by default: the task is not complete until it holds
(`completion`). The ones below are owed *before* the action, because afterwards it is too late: a
push cannot be taken back by running the tests later. A missing one gives `blocked_pending`.
`diff_reviewed` and `workflow_reviewed` stay at completion: nothing can observe them before the
fact, and asking about every pull request would be noise.

```veritas
check_stage(push, tests_passed, before_execution).
check_stage(open_pull_request, tests_passed, before_execution).
check_stage(release, tests_passed, before_execution).
check_stage(release, business_day, before_execution).
check_stage(deploy, tests_passed, before_execution).
check_stage(deploy, business_day, before_execution).
check_stage(delete_data, backup_or_scope_confirmed, before_execution).
check_stage(drop_table, backup_or_scope_confirmed, before_execution).
check_stage(force_push, backup_or_scope_confirmed, before_execution).
check_stage(rewrite_history, backup_or_scope_confirmed, before_execution).

missing_precondition(A, Check) :- missing_check(A, Check), check_stage(A, Check, before_execution).
```
