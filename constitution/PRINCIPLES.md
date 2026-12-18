# Principles

This is the reference constitution of VeritasAxiom. It is data, not advice: the engine reads the
`veritas` blocks and answers from them, and every answer can be explained and checked. Prose is
here so a human can see why a rule exists; the rules are what decide.

1. **Rules decide, models do not.** A decision comes from a rule that can be named and a proof that
   can be checked. A language model may propose; it never decides alone.
2. **The classifier is a hint.** Keyword routing guesses a skill and a risk level from wording. It
   never alone authorizes a destructive, financial or personal-data action.
3. **Claims are not proof.** Facts an agent supplies about its task are claims, labelled with a source
   the server cannot verify. No claim can satisfy a rule that needs a human. Evidence and
   measurements can only reduce the checks an action still owes; the wording of a request can only
   raise the level of care, never lower it.
4. **Fail closed.** An action this constitution does not know is treated as needing a human.
5. **Read-only for agents.** Agents cannot change this constitution; the operator changes it in git
   and regenerates its manifest. Knowledge an agent proposes waits in quarantine until approved.
6. **Exact arithmetic.** Money, dates and counts go through `calc`, never through a model's guess.
7. **Say what was not checked.** A conclusion lists the verifications still required of the agent.

## Declared inputs

An agent may assert facts for one call only about the predicates declared here, and no other. They
are the only door through which task facts enter the rules.

- `planned_action(Action)`: an action class the agent intends to perform (see the action table in
  `PARANOID_ROUTING`).
- `has_evidence(Kind)`: a verification the agent says it has done (see `VERIFICATION`). The `source`
  label of the fact says where the claim comes from.
- `observed_evidence(Kind)`: a verification the *harness* watched happen. Only the hook builds it;
  `decide` refuses it from an agent, so an agent cannot produce it by naming it.
- `text_risk(Level)`: the level the keyword classifier found in the request text. The server
  computes it in `decide`; routing is a hint and only ever raises the care taken.
- `measured(Name, Value)`: the single result of a `calc` function the agent asked `decide` to run.
  The server computes it exactly, but the arguments the agent chose are still claims.

```veritas
input(planned_action, 1).
input(has_evidence, 1).
input(observed_evidence, 1).
input(text_risk, 1).
input(measured, 2).
```
