# Proposal: maturity profiles chosen by the rules

Status: proposed, for the operator. Nothing in `constitution/` was changed. The block below was
loaded on a copy by `crates/veritas-engine/tests/proposals.rs`, which reads it from this file.

## Where things are today

| Layer | What holds it now | Owner | What may change it |
|---|---|---|---|
| Constitutional core | `EPISTEMIC.md`, `MATRIX.md`, `absolute_block` | operator | an edit and a new manifest |
| Normative policy | `PARANOID_ROUTING.md`, `VERIFICATION.md`, `COMPLETION.md` | operator | an edit and a new manifest |
| Project constitution | nothing separate: one constitution is loaded per process | operator | starting the engine with another one |
| Maturity profiles | nothing | operator | this proposal |
| Verification strategy | `required_check`, `check_stage`, `check_accepts` | operator | an edit and a new manifest |
| Empirical knowledge | the ledger, the hooks' evidence | the server and the hooks | an observation, a computation, an attested step |
| Learned hypotheses | reports and proposals in the state directory | operator | `--learned`, `--promote-learned`; read by no decision |

Precedence is by strictness and not by layer: every rule proposes a `candidate` outcome and the
strictest wins, so a lower layer can add a check and can never take one away.

An operation has exactly one constitution. A server holds the version it loaded until it is
restarted, a hook loads it anew on each call, and evidence recorded under one version is not read
under another (`tests/adapters.rs`, `a_version_change_never_mixes_...`).

## The rules

A profile only ever **adds** checks. The mandatory ones stay where they are, so no signal, wrong or
forged, can lower anything below what holds without this proposal. Each signal counts on its own:
there is no score, and size in lines is not a signal.

```veritas
input(project_signal, 3).   % project_signal(Signal, Value, Freshness)

signal(criticality).
signal(architecture).
signal(exposure).
signal(dependencies).
signal(coverage).
signal(interfaces).
signal(evidence).
signal(regressions).
signal(change_rate).

% The one value of each signal that does not call for more care.
signal_calm(criticality, low).
signal_calm(architecture, simple).
signal_calm(exposure, internal).
signal_calm(dependencies, few).
signal_calm(coverage, high).
signal_calm(interfaces, stable).
signal_calm(evidence, good).
signal_calm(regressions, rare).
signal_calm(change_rate, low).

% A signal is clear when a current reading says calm and no current reading says anything else.
% Missing, stale, conflicting and never-heard-of values are all not clear.
signal_read_calm(S) :- project_signal(S, V, current), signal_calm(S, V).
signal_read_other(S) :- project_signal(S, V, current), signal(S), not signal_calm(S, V).
signal_clear(S) :- signal_read_calm(S), not signal_read_other(S).
signal_unclear(S) :- signal(S), not signal_clear(S).
project_unclear(yes) :- signal_unclear(_).

project_profile(guarded) :- project_unclear(yes).
project_profile(routine) :- signal(criticality), not project_unclear(yes).

% What each profile adds. `routine` adds nothing.
profile_check(guarded, push, diff_reviewed).
profile_check(guarded, release, diff_reviewed).
required_check(A, C) :- project_profile(P), profile_check(P, A, C).
```

`signal_unclear(S)` is the reason for the choice, and the proof of `project_profile(P)` records the
readings and the rules, so the same inputs always select the same profile and say why.

## Each signal

| Signal | Source that could be read | Goes stale | What it cannot say |
|---|---|---|---|
| criticality | the operator's statement | when the operator changes it | it is a judgment, not a measurement |
| architecture | dependency graph of the workspace | on a manifest change | coupling inside a crate |
| exposure | the operator's statement; listening sockets and published packages can only raise it | on a change of deployment | what an attacker reaches in practice |
| dependencies | the lock file | on a lock file change | how good they are |
| coverage | a coverage or mutation report tied to a tree | when the tree changes | whether the tests check the right thing |
| interfaces | public API differences between tags | on a release | private formats others depend on |
| evidence | share of claims `verified` or `supported` and current in the ledger | on any ledger step | the truth of a supported claim |
| regressions | reviewed outcomes (`--learned export-reviewed`) | with time | the ones nobody noticed |
| change_rate | commits touching the part being changed | with time | the size of the next change |

## What was tested, on a copy

- The block loads, every matrix cell holds, and every base decision is the same or stricter.
- With nothing known the profile is `guarded`; with all nine calm it is `routine`.
- Two projects that differ in exposure only get different profiles.
- For each signal alone: another value, a stale reading, a conflicting reading and an unknown word
  each give `guarded`.
- An agent cannot supply a signal to `decide`: the tool refuses any fact but `has_evidence`.

## Not built, and needed before it does anything

Nothing reads the signals. `decide` would have to be given `project_signal` facts by the server,
from files the hook protects, with the project's identity; until then adopting the block puts
every project in `guarded`. That is safe, and it is also just a rule that a push owes a read diff.
Building the readers first, without a decision here, would be code without a caller.

## Decisions for the operator

1. Whether profiles are wanted at all, or whether the extra check should simply hold always.
2. Which checks `guarded` adds.
3. Who states `criticality` and `exposure`, and where that statement is kept.
4. Each adoption: the reason, who reviewed it, and the version to go back to. Going back is
   restoring the files and their manifest; the version string is then the old one again, and what
   was recorded under the withdrawn version is set aside.
