# Research before implementing

A change that adds behavior or makes a design choice should rest on something found out, not
guessed. A trivial change (a typo, a rename, a formatting pass, a one-line fix whose cause is
already known) owes none of this: it is `edit_source`, whose only check is the tests. Only a plan
that names `implement_feature` to `decide` owes research first. Whether a change is trivial is the
agent's call; claiming `edit_source` for new behavior is the shortcut this file cannot catch, and
the review of the diff is what catches it.

## What is recorded, and what the server can and cannot say

Research is recorded in the knowledge store as evidence entities whose names start with `src:`
(`src:rfc9110-section-9`), declared with kind `evidence` and given a justification that says where
it came from: the document, its version or date, and the passage. The agent writes these, so their
origin is `agent_declared` and a source can reach `supported`, never `verified`.

The server does not read the source, cannot tell a primary source from a blog post, and cannot tell
whether the passage says what the agent says it does. What it can check is the shape of the record:

- at least `research_min_sources` sources are `supported`, current, and neither contradicted nor
  refuted (a source an investigation found to conflict, or that a specification change made stale,
  stops counting until it is revalidated);
- no conflict between recorded entities is still open: two sources that disagree have to be
  settled (one refuted, or the conflict resolved) before the work counts as researched.

When that holds the server tells `decide` as a witness other than the agent, `observed_evidence
(research_recorded)`. That means "the record has this shape", not "the sources are right".

```veritas
research_min_sources(2).

action_risk(implement_feature, medium).
action_alias(new_feature, implement_feature).
action_alias(build_feature, implement_feature).
action_alias(add_feature, implement_feature).

required_check(implement_feature, research_recorded).
required_check(implement_feature, tests_passed).
check_stage(implement_feature, research_recorded, before_execution).
check_accepts(research_recorded, observed).
```
