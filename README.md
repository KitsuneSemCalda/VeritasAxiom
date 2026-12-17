# VeritasAxiom

A rule-driven system that decides and verifies deterministically: a constitution and knowledge
library served over MCP, a Datalog-style inference engine, a pure calculation engine, and a lexical
classifier that routes skills and risk levels.

Status: early design. Two crates exist: `veritas-docs` (confined atomic writes, tree validation, frontmatter parsing) and
`veritas-constitution` (manifest-verified constitution loader). See [`docs/design/architecture.md`](docs/design/architecture.md).

Portions are derived from [ai-memory](https://github.com/akitaonrails/ai-memory) (MIT); see `NOTICE`.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
