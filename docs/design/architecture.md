# VeritasAxiom: architecture (draft)

Status: design only. Source: Inkdrop notes `note:bsy_HP3d` (VeritasAxiom) and `note:HQpxLvAt` (Saas Dev Box).

## Goal

A rule-driven system that decides and verifies deterministically. ai-memory remembers; VeritasAxiom
decides which methodology applies, how paranoid to be, and checks conclusions against explicit rules.
The core is stack-agnostic: Rails, Flutter, Go and their tool lists are optional constitution/library
packs, not Rust code.

## Servers

Two MCP servers; the engine server queries the knowledge server.

| Binary | Serves | Tools (draft) |
|---|---|---|
| `veritas-knowledge` | constitution (read-only) and knowledge library (writable, with attribution) | `constitution_get`, `library_query`, `library_write`, `skill_get` |
| `veritas-engine` | the engines | `route`, `infer`, `infer_explain`, `calc` |

Supported clients in v1: Claude Code, Codex, and any generic MCP client (stdio + streamable HTTP).
Agent-specific install helpers cover Claude Code and Codex only.

## Crates

| Crate | Role |
|---|---|
| `veritas-docs` | confined atomic writes, tree validation, frontmatter (git optional, added later) |
| `veritas-constitution` | loads `.constitution/*.md` as typed rules; never written by the agent |
| `veritas-library` | knowledge library: markdown source of truth, SQLite FTS5 index (rebuildable), single-writer actor |
| `veritas-infer` | Prolog-like engine, backward and forward chaining, proof trace |
| `veritas-calc` | Pure calculations, layered: typed function library first (exact decimals, money with currency, dates and business days, aggregates), expression language on top later |
| `veritas-classify` | lexical classifier: request text to skill and risk level, from `keyword/3` facts; evaluation harness |
| `veritas-knowledge`, `veritas-engine` | the two MCP server binaries |

## Dependency rules

- `infer` may call `calc` (pure functions only). `calc` never calls back.
- `classify` outputs a route; `infer` validates it against constitution rules.
- Only the two server binaries do network IO. Engine crates are libraries with no IO.

## Inference

Backward chaining answers a query by unification and backtracking and returns the proof trace.
Forward chaining derives everything derivable from the facts, used for conformance checks.

Implemented in `veritas-infer`: bottom-up evaluation per stratum, safety and stratification checked at
parse time, a step budget, proof traces for every derived fact. Backward chaining is not
implemented; queries are answered from the computed model. `veritas-engine` builds that model once
at startup from the constitution's `veritas` blocks. It loads and verifies the constitution itself
rather than querying `veritas-knowledge` over MCP; that link is deferred.

Termination: depth-first backward chaining can loop on left-recursive rules, and forward chaining
is only guaranteed to terminate without function symbols (Datalog). So the first version is
Datalog-style (no function symbols, stratified negation) with a step budget on every query;
anything beyond that needs an explicit decision. The calculation engine carries the same step
budget, uses decimal arithmetic for money and does no IO.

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
- Library index: SQLite FTS5 with a single-writer actor.
- Platforms: Linux, macOS and Windows. Git is optional for the constitution tree.
- Constitution integrity: operator-kept SHA-256 manifest verified at load.
- Two servers: `veritas-knowledge` and `veritas-engine`.
- Inference: backward and forward chaining, Datalog-style first (revisit with a concrete rule that does not fit).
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
