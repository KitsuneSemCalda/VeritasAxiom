# Knowledge the logic can reason over

Statements an agent records in the epistemic store (`knowledge` with `statement`) reach the rules
only through the predicates declared as `input` here. A statement whose predicate is not declared
is left out and reported; the constitution decides what knowledge can say.

The example domain is impact analysis: what depends on what, and what a change reaches.

```veritas
input(changed, 1).
input(depends_on, 2).

affected(X) :- changed(X).
affected(Y) :- depends_on(Y, X), affected(X).
```
