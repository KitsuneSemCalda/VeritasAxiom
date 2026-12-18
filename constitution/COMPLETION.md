# Completion

A task is not complete while a check it owes is missing. Completion says nothing about whether a
human has approved a critical or owner-only action: that is `decision`, which no claim can satisfy.

```veritas
completion_blocked(A) :- missing_check(A, _).
completion_open(A) :- planned_action(A), decision(A, ask_human).
completion_open(A) :- planned_action(A), decision(A, ask_owner).
completion_open(A) :- planned_action(A), decision(A, deny).
```

`completion_blocked(Action)` lists the actions with unfinished checks. `completion_open(Action)`
lists the actions still waiting for a person.
