# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early design. Seven crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing),
`veritas-constitution` (manifest-verified loader) `veritas-knowledge` (stdio MCP server) `veritas-infer` (Datalog engine) `veritas-calc` (exact decimals, money, dates), `veritas-classify` (keyword skill and risk
routing) and `veritas-engine` (stdio MCP server: inference, `route` and `calc`).

```bash
veritas-knowledge --constitution <dir> --manifest <file>
veritas-engine    --constitution <dir> --manifest <file> [--eval <examples.jsonl>]
```

The manifest (`sha256sum` format) must live where the agent cannot write it. The committed
`.mcp.json` registers the server for Claude Code and reads the two paths from `VERITAS_CONSTITUTION`
and `VERITAS_MANIFEST` (build first with `cargo build -p veritas-knowledge`). See [`docs/design/architecture.md`](docs/design/architecture.md).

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
