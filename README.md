# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early design. Three crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing),
`veritas-constitution` (manifest-verified loader) and `veritas-knowledge` (stdio MCP server).

```bash
veritas-knowledge --constitution <dir> --manifest <file>
```

The manifest (`sha256sum` format) must live where the agent cannot write it. See [`docs/design/architecture.md`](docs/design/architecture.md).

Portions are derived from [ai-memory](https://github.com/akitaonrails/ai-memory) (MIT); see `NOTICE`.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
