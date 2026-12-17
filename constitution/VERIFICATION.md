# Verification

What an agent must show before the work counts. A check is an evidence kind: the agent asserts
`has_evidence(Kind)` with a `source` that says where the proof is (a CI run, a command output, a
file). The server cannot verify the source, so a human reading the proof should open it.

Evidence kinds: `tests_passed` (the project's tests ran green on the pinned toolchain),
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

required_check(delete_data, backup_or_scope_confirmed).
required_check(drop_table, backup_or_scope_confirmed).
required_check(force_push, backup_or_scope_confirmed).
required_check(rewrite_history, backup_or_scope_confirmed).

missing_check(A, Check) :- planned_action(A), required_check(A, Check), not has_evidence(Check).
```
