# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early design. Six crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing),
`veritas-constitution` (manifest-verified loader) `veritas-knowledge` (stdio MCP server) `veritas-infer` (Datalog engine) `veritas-calc` (exact decimals, money, dates) and `veritas-engine` (stdio MCP server: inference and `calc`).

```bash
veritas-knowledge --constitution <dir> --manifest <file>
veritas-engine    --constitution <dir> --manifest <file>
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
