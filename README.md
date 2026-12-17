# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early design. Eight crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing),
`veritas-constitution` (manifest-verified loader) `veritas-knowledge` (stdio MCP server: constitution and library), `veritas-library` (searchable knowledge entries with quarantined agent writes), `veritas-infer` (Datalog engine with per-task facts and proof graphs) `veritas-proof` (independent proof checker) `veritas-calc` (exact decimals, money, dates), `veritas-classify` (keyword skill and risk
routing) and `veritas-engine` (stdio MCP server: `decide`, inference, `route` and `calc`).

```bash
veritas-knowledge --constitution <dir> --manifest <file> [--library <dir> [--author <name>]]
veritas-engine    --constitution <dir> --manifest <file> [--eval <examples.jsonl>]
```

The manifest (`sha256sum` format) must live where the agent cannot write it. The committed
`.mcp.json` registers the server for Claude Code and reads the two paths from `VERITAS_CONSTITUTION`
and `VERITAS_MANIFEST` (build first with `cargo build -p veritas-knowledge`). See [`docs/design/architecture.md`](docs/design/architecture.md).

## Reference constitution

[`constitution/`](constitution/) is the versioned reference: principles, an action-to-risk table with
what each outcome requires, keyword routing in Portuguese and English, and the checks owed before a
task counts as done. Its version is its git history. The server refuses any tree that does not match
a manifest the operator keeps **outside** the repository, so generate it yourself, and again after
every change you approve:

```bash
mkdir -p ~/.config/veritas
(cd constitution && sha256sum *.md > ~/.config/veritas/MANIFEST.sha256)
export VERITAS_CONSTITUTION="$PWD/constitution" VERITAS_MANIFEST="$HOME/.config/veritas/MANIFEST.sha256"
```

An agent supplies facts about its task (`planned_action`, `has_evidence`) per call; no such claim can
turn a critical or owner-only action into a go.

Portions are derived from [ai-memory](https://github.com/akitaonrails/ai-memory) (MIT); see `NOTICE`.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Classifier examples

`veritas-engine --eval examples.jsonl` measures the keyword classifier against requests you
labeled yourself: one JSON object per line with `text`, `skill` (`"none"` for no skill) and
`risk` (`low`, `medium`, `high`, `critical`). Keep that file outside the repository. It passes
with at least 50 examples, 85% skill accuracy, 95% risk accuracy and at most 2% of examples with a
risk lower than the label; below that, evaluate a model backend. `none` is reserved for "no skill"
and cannot name a skill. Keyword rules are facts in the constitution, for example
`keyword("drop table", risk, critical).` and `keyword(refactor, skill, refactoring).`

## Library

With `--library <dir>` the knowledge server also serves `library_query`, `skill_get` and
`library_write`. Approved entries live in `<dir>/entries/<name>.md` (markdown with a `title` and a
`kind` of `skill` or `note` in the frontmatter). An agent's `library_write` only creates
`<dir>/pending/<name>.md`, which is invisible to the other tools: you review it and move it into
`entries/` yourself, and it is searchable on the next call. The agent's `declared_by` label is never
verified, and `--author` (default `agent`) is stamped by the server.
