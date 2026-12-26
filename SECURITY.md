# Security Policy

VeritasAxiom is pre-1.0. Report against the [latest release](https://github.com/KitsuneSemCalda/VeritasAxiom/releases/latest)
or include the commit if you tested `main`. Older releases have no defined support window.

[Report a vulnerability privately](https://github.com/KitsuneSemCalda/VeritasAxiom/security/advisories/new).
Include the operating system, client version, expected decision and a minimal reproduction
with synthetic data. Keep sensitive details out of public issues. Remove credentials, session
identifiers, private paths and Observatory URLs from examples.

## Scope

Hooks depend on the client forwarding events and trusting the installed configuration.
An MCP client can skip a tool call. Use OS isolation for untrusted code. See
[client coverage](docs/maturity/enforcement-coverage.md) and
[boundary tests](docs/security-boundaries.md) for the specific guarantees and gaps.

## Guards that matter

- `veritas-docs::write_confined` refuses `..`, absolute paths, symbolic links and reparse points
  inside the confined tree. A race remains: a local process can swap a directory for a link between
  the check and the write. It protects against links already present, not a hostile local process.
- `veritas-constitution` loads a constitution only if every Markdown file matches the operator's
  manifest, no Markdown file is unlisted, and the tree has no symbolic links. An entry that cannot be inspected
  refuses the load instead of being skipped. Fenced blocks follow CommonMark, so a `veritas` example
  shown inside a longer or tilde fence is documentation, not a rule. Any failure
  refuses the whole constitution. `veritas-knowledge` serves the text verified at startup, so edits on disk change nothing until a restart re-verifies. The manifest is trusted input and is passed separately from the tree: it must live where the agent cannot
  write, otherwise an agent that edits a rule can also regenerate the manifest.
