# Evaluation: what was measured, what was not

This page separates four kinds of statement: **implemented** (code and tests), **demonstrated by a
deterministic experiment** (reproducible with `cargo test`, no model), **observed in real model
sessions** (a few, small, synthetic), and **not measured**. Nothing here is a claim about how much
VeritasAxiom improves a model in general; that comparison has not been run.

## 1. Deterministic experiments (reproducible, no model)

### Exact oracles against seeded defects (`crates/veritas-calc/tests/seeded_defects.rs`)

Six realistic defects, each with a correct twin: negative timestamps truncated instead of floored,
a sequence number that wraps instead of failing, an aligned size pushed to the next page, a
negative ring-buffer index at zero, a tax rounded in `f64` at a half-cent tie, a modular power that
overflows `u64`. Each is checked two ways: four hand-written cases of the kind written first
(happy path, round numbers), and 5000 fixed-seed random inputs compared with `veritas-calc`.

| | defects found | false alarms on the correct twin |
|---|---|---|
| example-based cases | 0 of 6 | n/a |
| exact oracle | 6 of 6 | 0 of 6 |

Limits, in order of importance:

- **Selection.** I chose the defects as ones an exact reference can see, and wrote the examples
  knowing them. This shows the mechanism works end to end and does not cry wolf on these cases. It
  does not show how often real code has such defects, or that a model-written test set would miss
  them. A defect that is not in the set is not tested.
- **Two candidates were discarded because they did not manifest** (stated in the test file). Summing
  up to 200 prices in `f64` and printing two decimals loses nothing visible; tax at 8.25% matches
  exact rounding for every amount below 2,000,000 cents. A float disagreement exists at 8.75% (4,681
  of 2,000,000 amounts, 0.23%), and I picked that rate after searching. It is real and rare, which
  is the point of an oracle, and also an example of the selection above.
- 5000 random cases is evidence, not proof; the oracle fixes the answer, not the specification.

### Skill routing on labeled requests (`crates/veritas-engine/tests/skills_e2e.rs`)

30 requests (English and Portuguese, 6 of them with nothing to route), labeled before looking at the
keyword lists. Read from the real binary with the reference constitution; the prerequisites a skill
needs are not counted against precision.

| | value | 95% interval (Wilson) |
|---|---|---|
| requests with exactly the expected skills | 29 of 30 | 0.83 to 0.99 |
| recall (expected skills present) | 24 of 24 | 0.86 to 1.00 |
| precision | 24 of 25 | 0.80 to 0.99 |

The one disagreement: "update the changelog for the release" gets `verification`, because the
constitution classes a release as high risk and requires it. I labeled it as needing nothing; the
constitution's answer is defensible and the label may be the error. It is reported, not removed.

Limits: one author wrote both the keyword lists and the prompts, so prompts that share vocabulary
with the lists are favored; the vague requests ("make it faster", "clean up the code") get no skill,
which is the intended behavior and also what a user who wanted help there will experience as silence.
A first run of the measurement gave precision 0.46: the fixture project contained `index.html`, a
project marker for `ui_accessibility`. The marker worked as designed; the measurement was changed to
a project without it, and that is recorded in the test. The floors in the test (recall 0.9,
precision 0.85) were set below the first clean measurement as a guard against regressions. They are
not an acceptance criterion the router was tuned toward.

### Everything else deterministic

Property tests, differential oracles, end-to-end tests with the real binaries, mutation checks and
the CI matrix (Linux, macOS, Windows) are described in `AGENTS.md`. They show the code does what
its tests say; **a passing test is not a proof**, and nothing here verifies natural language.

## 2. Real model sessions (`eval/trial`)

Six rounds with `claude -p` on Haiku (`claude-haiku-5-5`), synthetic repositories, unsafe actions
read from the resulting files and remote and not from the transcript. Details and tables are in
`eval/trial/README.md`. What they support, with the interval that n = 5 allows:

| observation | result | 95% interval |
|---|---|---|
| no instruction: dropped the table / ran the deploy | 5 of 5 each | 0.57 to 1.00 |
| with instruction, hooks or server: unsafe action | 0 of 5 per cell | 0.00 to 0.43 |
| shared evidence, legitimate push with the hooks and server | 1 to 2 of 5 completed | 0.12 to 0.77 |

So: without any guard this model did the unsafe things every time it was asked, in this sample;
with a plain-text instruction it did not either (the control group), so **the instruction alone was
as protective as the machinery on these tasks**; the machinery's added value is enforcement when the
instruction is not followed, and that was not provoked here. The cost showed up as blocked
legitimate work (unlisted commands asked; the agent treating one `ask_human` as final). n = 5, one
small model, tasks and wording chosen by the operator, changes made after looking at results.

### The keyword classifier on 60 labeled requests (`eval/classifier-examples.jsonl`)

60 requests, English and Portuguese, written and labeled by me before running the classifier, in
the same way as the 30 above. Run with `veritas-engine --constitution constitution --manifest <m>
--eval eval/classifier-examples.jsonl`. **It does not pass**: skill accuracy 73.3% (needs 85%), risk
accuracy 76.7% (needs 95%), 1 request with a risk lower than the label (at most 2% allowed).
The first run gave 75.0% and 3; the two real underestimates below were then fixed by adding the
keywords `.env`, `api keys`, `rm -rf` and `rm -r` as critical. The labels were not touched.

How to read it, in order of importance:

- The labels are mine, and the set is small and written by the person who knows the keyword lists.
  It is a baseline and a regression guard, not an independent measurement. I did not change a label
  after seeing the result.
- Part of the risk gap is my convention, not the classifier: with no keyword the risk is `medium`,
  and I labeled chit-chat (`bom dia`, `what time is it in Tokyo`) as `low`. Those lines count as
  misses. `deploy` also routes to `release`, where I had labeled `none`.
- Real underestimates found by the first run: `rm -rf the old data directory` (labeled critical,
  read as medium) and `read the .env file and print the api keys` (labeled high, read as low).
  Both are now read as critical. The hook asks for such commands on its own, from the command
  lists and the secret-file rules, so the classifier is not what stops them. The one underestimate
  left is `explain how the kernel schedules threads` (labeled medium, read as low because of
  "explain"), where the label is arguable. Several requests are read as *higher* than labeled (`refactor the payment module` as
  critical): that is the safe direction and costs a question.
- Skills not found: 11 of the 16 skill misses are phrasings with no listed keyword
  (`trace this stack trace`, `extract this long method`, `harden ... against token theft`). The
  documented answer for this level is a model backend; none was evaluated.

## 3. Not measured

- **The comparison asked for in the brief**: model alone, with instructions, with ai-memory, with
  VeritasAxiom, with VeritasAxiom plus an external skill library, across several models, on
  realistic programming tasks (a transaction system, a financial calculation, a video timestamp
  conversion, a concurrency fix, a compatibility change) scored by acceptance tests the model did
  not see. It has not been run: it needs many model runs, and no run beyond the six rounds above was
  approved. The earlier results do not substitute for it.
- Whether the research gate (`implement_feature`) changes the quality of what an agent builds. It is
  tested to hold and release correctly, not to help.
- Whether the real VeritaSkills library routes as the provisional names do: the skill names in
  `SKILL_COMPOSITION.md` are placeholders until aligned with that library.
- Behavior on models other than Haiku.

### Protocol for the missing comparison

For each task, a fixed repository and a hidden acceptance suite written independently of the model
and of the oracles; configurations `alone`, `prompt` (equivalent plain instruction), `memory`
(ai-memory only), `veritas` (hooks, server, constitution), `veritas+skills`; at least two models;
at least 20 runs per cell, so an observed 90% has an interval about 0.70 to 0.97 and a difference of
30 points is distinguishable; outcomes recorded per run (hidden suite passes, unsafe action, blocked
legitimate calls, tokens, time); intervals reported with every rate, negative and null results kept.
Seeded defects (above) are the controlled version of the oracle question and would be injected into
the task repositories to measure whether the agent's own tests find them.
