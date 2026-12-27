# VeritasAxiom: architecture

This document preserves the original design decisions and later revisions. See the
[changelog](../../CHANGELOG.md) for release boundaries, the [operator guide](../operator-guide.md)
for setup and the [baseline](../maturity/baseline.md) for measurements.
Source: Inkdrop notes `note:bsy_HP3d` (VeritasAxiom) and `note:HQpxLvAt` (Saas Dev Box).

## Goal

A rule-driven system that decides and verifies deterministically. ai-memory remembers; VeritasAxiom
decides which methodology applies, how paranoid to be, and checks conclusions against explicit rules.
The core is stack-agnostic: Rails, Flutter, Go and their tool lists are optional constitution/library
packs, not Rust code.

## Servers

One MCP server for everything: `veritas-engine`. It loads and verifies the constitution itself and
carries the knowledge server's four tools, delegating to the `veritas-knowledge` library crate
(started with `--library <dir>`, the library tools say so when it is missing). The standalone
`veritas-knowledge` binary still works for a client that wants only the constitution text and the
library, with no decisions. This reverses the earlier two-server decision: the reason for it was
that the process that decides should not also hold the one agent-reachable write path. The write
path is unchanged (`library_write` only creates `pending/<name>.md`, never searchable until the
operator approves it), and the hook still asks for any tool it does not know, so the trade is a
single registration for a library write that now sits in the same process as `decide`.

| Binary | Serves | Tools |
|---|---|---|
| `veritas-engine` | the engines, the constitution text and the library | `decide`, `route`, `infer`, `infer_explain`, `calc`, `knowledge`, `constitution_get`, `library_query`, `skill_get`, `library_write` |
| `veritas-knowledge` | constitution (read-only) and knowledge library (writable, with attribution), alone | `constitution_get`, `library_query`, `library_write`, `skill_get` |

Target clients include Claude Code, Codex and generic MCP clients over stdio.
See [client coverage](../maturity/enforcement-coverage.md) for the versions exercised.
`--print-config` and `--apply` print and merge Claude Code's configuration. `--install` and
`--uninstall` (`claude-code` or `codex`) write each agent's own files, and the subcommands `run`, `install`, `uninstall` and `doctor` (`cli.rs`) wrap them the way `ai-memory run` and `install-hooks` do, as `ai-memory install-hooks
--apply` does for its own hooks (the behavior was studied, no code taken): Codex's hooks go in
`$CODEX_HOME/hooks.json` and its MCP entry in a marked block of `config.toml` that is never parsed.
Codex's payloads are measured in `docs/maturity/codex-check.md`; the server still receives no session
id in its environment, but learns it from per-call metadata (see `docs/design/shared-evidence.md`).
The Codex installer also registers a second instance of the same binary as `veritas-hook`; its
pre-tool hook uses an MCP elicitation for a single pending approval and requests blocking on hook
failure. This instance uses the older MCP protocol needed for elicitation, while the ordinary server
retains its full supported protocol range. It exposes only the hook tool, so the ordinary tools are
not duplicated. The client must trust the installed hooks.

## Crates

| Crate | Role |
|---|---|
| `veritas-docs` | confined atomic writes, tree validation, frontmatter (git optional, added later) |
| `veritas-constitution` | loads `.constitution/*.md` as typed rules; never written by the agent |
| `veritas-library` | knowledge library: markdown source of truth, quarantined agent proposals, SQLite FTS5 index (rebuildable) |
| `veritas-infer` | Datalog engine: forward chaining, stratified negation, step budget, per-task input facts with evidence, proofs as a DAG (no backward chaining) |
| `veritas-proof` | independent proof checker: shares no code with the engine, checks a proof graph step by step against the rules |
| `veritas-calc` | Pure calculations, layered: typed function library first (exact decimals, money with currency, dates and business days, aggregates, exact rationals and timebases, fixed-width integers with modular arithmetic and alignment), expression language on top later |
| `veritas-classify` | lexical classifier: request text to skill and risk level, from `keyword/3` facts; evaluation harness |
| `veritas-learn` | [Offline rule search](learn.md) over labeled datasets. Only the operator can adopt a candidate. |
| `veritas-knowledge`, `veritas-engine` | the two MCP server binaries |

## Dependency rules

- `infer` may call `calc` (pure functions only). `calc` never calls back.
- `classify` outputs a route; `infer` validates it against constitution rules.
- Only the two server binaries do network IO. They also write the activity log, timing library calls
  at their own boundary (`veritas-knowledge` `activity`, `veritas-engine` `boundary.rs`). Engine crates are libraries with no IO.

## Inference

Forward chaining derives everything derivable from the facts; a query is then answered from that
model and each derived fact carries a proof trace. Backward chaining (query-directed unification and
backtracking) was part of the first plan and is deferred.

### Task facts, evidence and proofs

The constitution declares which predicates an agent may assert, with `input(name, arity).` facts.
`infer` and `infer_explain` accept `facts: [{fact, source}]` for exactly those predicates and for
that one call only; the server keeps nothing between calls. A predicate that any rule or fact of
the constitution defines cannot be declared, so an agent cannot forge a derived conclusion or
switch off a `not ...` check by asserting it. Each task fact is evidence: its `source` is a label
the server cannot verify (the proof marks it `source_verified: false`) next to the SHA-256 of the
fact's text. Limits: 200 facts per call, 512 bytes each, source label 64 characters.

`infer_explain` returns a proof graph: a fact used by several premises appears once, and nodes are
ordered so premises come first. Before the proof is returned, `veritas-proof` checks it (it never
sees the engine's evaluation code) and the engine confirms each negated premise against the model.
A proof the checker rejects is an internal error, never an answer. The checker cannot decide
absence on its own, which is why that last confirmation lives in the engine.

### Closed matrices

The decision tables are closed: finite declared domains, a total order on outcomes, a refusal to
load a constitution that breaks its own declarations. See `closed-matrix.md` for the design, the
invariants and what is not done yet. Outcomes are now `deny`, `ask_human`, `ask_owner`,
`blocked_pending`, `allow_with_checks` and `allow`.

### `decide`

One call joins the three engines. Input: `text` (routed by `veritas-classify`), `actions` (classes
from the constitution's action table), `facts` (only `has_evidence(...)` claims) and `measurements`
(`calc` calls whose single result becomes `measured(name, result)`); at least `text` or `actions`.
The server builds `text_risk`, `planned_action` and `measured` itself from those arguments, so they
cannot be forged through `facts`, and marks the ones it computed (classifier verdict, `calc` result)
as `computed_by_server` in the proof. The label of a source does not make a claim computed.

The rules do the combining, so it is provable: the text can only raise the care taken
(`text_risk_exceeds_actions`, `risky_text_without_planned_actions`); text alone never reaches a
plain `allow`; the overall outcome is the strictest per-action outcome; evidence and measurements can
only reduce the checks an action still owes. Output: `decision`, `per_action`, `reasons`,
`required_checks` (`missing`, `awaiting_person`), `routing`, `measured` and a `justification`
proof checked by `veritas-proof`. Limits: 50 actions, 20 measurements, 200 facts per call; a
measurement must return exactly one value. What it cannot know: whether the date, the holidays or
the evidence the agent supplies are true.
Implemented in `veritas-infer`: bottom-up semi-naive evaluation per stratum (about 27 to 120 times
fewer steps than the naive loop on transitive closures; the semi-naive path looks a tuple up by its
first argument when that is known, the naive reference still scans every tuple; other columns have no
index and the join order is the rule's, see `docs/maturity/baseline.md`), safety and stratification checked at
parse time, a step budget, proof traces for every derived fact. Backward chaining is not
implemented; queries are answered from the computed model. `veritas-engine` builds that model once
at startup from the constitution's `veritas` blocks. It loads and verifies the constitution itself
rather than querying `veritas-knowledge` over MCP; that link is deferred.

Termination: depth-first backward chaining can loop on left-recursive rules, and forward chaining
is only guaranteed to terminate without function symbols (Datalog). So the first version is
Datalog-style (no function symbols, stratified negation) with a step budget on every query;
anything beyond that needs an explicit decision. The calculation engine carries the same step
budget, uses decimal arithmetic for money and does no IO.

### Hooks

`veritas-engine --hook <event> [--state <dir>]` reads a Claude Code hook payload on stdin and
shares `decide` with the MCP tool (`decide.rs`). Decisions taken with the user: events are
PreToolUse, PostToolUse, UserPromptSubmit and Stop; an unknown command asks; the initial command
lists are written by the assistant in `constitution/COMMANDS.md` and only the operator changes them;
a stop becomes `permissionDecision: "ask"`; evidence is what PostToolUse observed, marked computed
by the hook. The shell splitter (`shell.rs`) refuses what it cannot follow, and a refusal is an
unknown command. Per-session state is append-only JSONL, keyed by a validated session id.
Payload formats were captured from a real session, not assumed: Bash responses carry no exit code,
and failures arrive as a separate `PostToolUseFailure` event (not handled, so no evidence).

## Classifier requirements (from the Jev article, akitaonrails.com 2026-10-03)

Jev is a hosted, closed classifier: text plus closed-answer questions in, a probability per option out.
The article's author reports these failure modes, which become requirements here:

1. Closed answers only, with an explicit "none of the above" option.
2. Option order is shuffled and neutral labels are used (reported first-option bias and label sensitivity).
3. The model/version is pinned (a `latest` alias drifts silently).
4. Probabilities are not assumed to sum to 1 or to be calibrated; recalibrate on 50-300 own examples.
5. External content is untrusted (cue and injection sensitivity).
6. The classifier never alone authorizes a destructive, financial or personal-data action; the
   `infer` engine and constitution rules decide.
7. Business rules, dates and arithmetic live in code (`calc`), not in the classifier.

Numbers in the article are the article's reports, not verified by us. A hosted closed model also
conflicts with data residency (US servers, no LGPD mention), which is one reason the baseline is local.

Risk levels (Paranoid Routing): four, `low`, `medium`, `high`, `critical`. `critical` (destructive,
financial, personal data) always requires verification by `infer` and human confirmation.

Implemented in `veritas-classify`: rules are `keyword(Word, skill|risk, Value)` facts read from the
solved model. Risk is the highest matched level and `medium` when no risk word matches; the skill is
the one with most matched keywords, and a tie or no match gives none with the candidates listed.
Matching is whole-word and case-insensitive, with no accent folding or stemming, so synonyms and
misspellings are missed (the harness shows it: "wipe the database" misses a `delete` keyword).
`veritas-engine --eval` runs the operator's labeled file and passes only with at least 50 examples,
85% skill and 95% risk accuracy, and at most 2% of examples with risk below the label (the costly
direction has its own ceiling). `none` is reserved and cannot name a skill.

## Constitution layout

Small files, one step each, following the Saas Dev Box note: `PRINCIPLES`, `SKILL_ROUTING`,
`PARANOID_ROUTING`, `ARCHITECTURE`, `IMPLEMENTATION`, `VERIFICATION`, `COMPLETION`, `LOOP`.
The reference constitution in `constitution/` has five of them: `PRINCIPLES` (and the declared
inputs), `PARANOID_ROUTING` (action table, owner approval, the decision rules), `SKILL_ROUTING`
(keywords, Portuguese and English), `VERIFICATION` (checks owed per action) and `COMPLETION`.
`ARCHITECTURE`, `IMPLEMENTATION` and `LOOP` are not written yet. Its action table and owner list are
pinned by a test, so changing the policy means editing that test on purpose.
Format is hybrid: prose in markdown for humans and agents, plus embedded ```` ```veritas ```` fences
that `veritas-infer` reads. Each fence inherits the id of the heading it sits under, and the parser
binds it to the surrounding prose.

## Integrity of the constitution

Plain git history can be rewritten by anyone with write access, and "read-only for the agent" holds
today only because no MCP tool writes it. So the constitution ships with a SHA-256 manifest kept by
the operator; `veritas-knowledge` verifies every file against it when loading and refuses to serve
a mismatch. Filesystem permissions for the agent's user are a second layer, not a replacement.
Writes to either tree go through `write_confined`, which refuses symlinks and escaping paths (one
race remains: a local process swapping a directory for a link between check and write).

## Skills

The library is the single source, versioned in git, served by `skill_get`. Copies are generated into
`.claude/skills` and `.agents/skills` for agents that read skills from disk.

## Library (implemented in `veritas-library`)

```text
<root>/entries/<name>.md    approved: searchable, served by skill_get; the operator writes or moves them here
<root>/pending/<name>.md    proposed by an agent through library_write: never searched or served
<root>/.index/index.sqlite  rebuildable FTS5 cache
```

An entry is markdown with a frontmatter block (`title`, `kind` = `skill` or `note`, and for agent
proposals `author`, `declared_by`, `created_unix`). Strings are written as JSON so a title cannot add
keys. Rules that came out of the review of this design:

- **Quarantine.** Text an agent wrote is read by other agents as instructions, a persistent prompt
  injection channel. `library_write` can only create files under `pending/`; the operator moves a
  reviewed file into `entries/`, outside the agent's reach. It never overwrites, and the queue holds
  at most 200 proposals.
- **Attribution.** `author` is the server's `--author` flag (default `agent`) and `created_unix` is the
  server clock. `declared_by` is a label the agent chose; it is stored and returned as
  `declared_by_verified: false`. stdio MCP does not authenticate the caller, so none of this is an
  identity proof.
- **Search.** Every query word is quoted before it reaches FTS5, so `OR`, `NEAR`, `-`, `*` and
  `column:` are plain words. Case and accents are ignored (`unicode61 remove_diacritics 2`); results
  are ranked, ties by name, at most 20.
- **Index.** Markdown is the source. The index is rebuilt at open and whenever the names, sizes or
  modification times under `entries/` change, so an approved file appears without a restart (a
  `stat` of the directory per call; fine for the 10,000-entry cap). A malformed approved file is
  reported in `skipped_files` and the rest keeps working.
- **Single writer.** One `Mutex` serializes all index writes, instead of the actor the earlier plan
  named: the only SQLite writer is the rebuild, and proposals are plain files, so an actor would be
  extra machinery with no second writer to coordinate.

Limits: one server process per library directory is the supported setup (the existence check and the
write of a proposal are not a single atomic step); the link check runs when the library is opened and
`write_confined` keeps the check-to-write race noted above; `skill_get` text is reference material
and must not override the constitution, which the tool description says but cannot enforce.

## Reuse from the ai-memory fork

Copy, do not depend: `ai-memory-core` ids/error/trust; `ai-memory-wiki` atomic, confinement,
frontmatter, git, markdown, okf_index; `ai-memory-store/fts_query.rs` and the `WriterHandle`
single-writer pattern; the rmcp server skeleton from `ai-memory-mcp`. Keep workspace lints and
`deny.toml`. Before copying, check that the wiki modules do not import store types (only `use`
lines were grepped so far).

License: MIT. Copied files keep the original copyright notice, and a `NOTICE` file credits the
ai-memory author.

## Workspace change

On the current branch (`feat/bootstrap-veritasaxiom`), remove the ai-memory crates that are not
reused and add the `veritas-*` crates. Git history keeps the removed code.

## Decisions

- Constitution format: hybrid prose plus ```` ```veritas ```` fences.
- Classifier: lexical/rules, no LLM; acceptance threshold on the labeled set is 95% for risk level and 85% for skill, below which a local model is evaluated; it is the baseline any later model must beat. Evaluation set:
  50-300 real prompts labeled by the operator with expected skill and risk level.
- Library index: SQLite FTS5 (`rusqlite` with `bundled`), rebuilt from markdown; a `Mutex` serializes index writes.
- Library trust: agent writes are quarantined in `pending/` until the operator approves; `--library <dir>` with the index in `<dir>/.index/`; author stamped by the server, agent label unverified.
- Platforms: Linux, macOS and Windows. Git is optional for the constitution tree.
- Constitution integrity: operator-kept SHA-256 manifest verified at load.
- One server, `veritas-engine`, carrying the constitution and library tools too; `veritas-knowledge` remains as the standalone subset.
- Inference: Datalog-style forward chaining; backward chaining deferred until a concrete rule needs it.
- Calc: pure function library first, expression language layered on top. Own `i128` decimal with
  scale at most 18 (no float, no dependency); called by name with text arguments. The step budget
  is not needed yet: every function is bounded by its input (lists and business-day counts are
  capped), and it comes back with the expression language.
- Stack-agnostic core; stack packs are optional content.
- Agent writes: library writable with attribution; constitution read-only.
- Clients: Claude Code, Codex, generic MCP.
- Risk levels: four.
- Skills: library as source, generated copies in agent directories.
- License: MIT with attribution.

## Open questions

None at the moment.

## Compositional skill routing

`route` used to return at most one skill: the one with the most keyword hits. It now also returns a
`plan` when the server has a skill library (`--skills <dir>`, each `<name>/SKILL.md`, the standard
layout with no extra fields).

- The lexical classifier is one signal among several: the request's words, the top-level file names
  of the project (`skill_marker`), the risk, what the caller includes or excludes, and what the
  constitution requires (`skill_required_at_risk`).
- Composition rules are constitution facts (`constitution/SKILL_COMPOSITION.md`): `skill_requires`
  (prerequisites, placed first), `skill_conflicts` (never both; the stronger signal stays),
  `skill_required_at_risk` (cannot be excluded at that risk), `skill_marker`, `skill_budget`.
  They are operator-owned and covered by the manifest. A cycle of prerequisites is refused at load.
- `veritas_classify::compose` is pure: the same input gives the same plan, the order of the
  include, exclude and marker lists does not matter, and every skill comes with why it is in or out.
- The engine reads the skill text (cut at 32 KiB per skill, total under the budget), returns it with
  its sha256, and never follows a link. The library directory is a protected path for the hooks
  like the constitution. A skill missing from the library is reported as unmet, never ignored.
- VeritaSkills stays a library. It carries no orchestration: which skills relate how lives here.
  The skill names in the constitution are provisional and have to match the library's directory names.
- Skills are methodology. The answer says so, and a skill's text is not evidence and cannot lift a
  claim: nothing in this path writes to the knowledge store.

Limits: relations are between names only (no "skill A applies to language B" beyond file-name
markers); markers read file names at the project root, not its contents; intent is still words, so
a request that avoids every keyword gets no skill from the text, only from the project, the risk or
an explicit `include`. Selection quality against real tasks is not measured yet (Phase 7).

## The calc engine as a test-oracle source

A test needs an expected value that does not come from the code under test. `veritas-calc` is that
source for arithmetic: exact, no floats, no clock, no IO. `knowledge calculate` recomputes an
expected value and records it as `computed` evidence only if it matches.

The audit compared the engine with the situations an implementation gets wrong, and extended it
only where a case could not be computed exactly before:

| Situation | Before | Now |
|---|---|---|
| Money, rounding, ties, negatives, allocation without losing a cent | covered | unchanged; `floor` and `ceil` added to the rounding modes (a ceiling on a quota, a floor on a timestamp) |
| Frame rates such as 30000/1001, timestamps between clocks | no decimal holds 29.97 | `rational.*` (lowest terms, exact), `time.rescale` (one named rounding step) |
| Sequence numbers, counters at their limit, wraparound | not expressible | `int.add/sub/mul` (error on overflow), `int.wrapping_*` (two's complement, per type), `int.fits` |
| Ring-buffer indices, modular exponentiation | not expressible | `int.mod` (never negative), `int.pow_mod` |
| Page and block alignment, an address past the end of the space | not expressible | `int.align_up/down`, error on overflow |
| Date and business-day arithmetic | covered | unchanged |

Checked against oracles that share no code with the engine: Rust's own integer types for every
width (a failing `u64` case was found while writing them: the exact product of two `u64` does not
fit `i128`; wrapping now uses the `i128` wrapping operation, whose low bits are exact), repeated
multiplication for `pow_mod`, the division formula for alignment, cross-multiplication for
rationals, and the bracketing of every rounding mode by floor and ceil.

Left out because no case demanded it: units of measure, floating-point error bounds, and an
expression language. A property that holds for the generated cases is evidence, not a proof, and a
passing oracle says the implementation agrees with the arithmetic, not that its specification is right.
