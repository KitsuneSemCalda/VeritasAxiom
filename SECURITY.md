# Security Policy

VeritasAxiom is early-stage and before 1.0. The latest release is 0.1.2 (tags `v0.1.1` and `v0.1.2`);
no support window for older releases is defined, so report against the latest.

Report vulnerabilities through a private GitHub security advisory on this repository, not a public
issue.

## Guards that matter

- `veritas-docs::write_confined` refuses `..`, absolute paths, symbolic links and reparse points
  inside the confined tree. A race remains: a local process can swap a directory for a link between
  the check and the write. It protects against links already present, not a hostile local process.
- `veritas-constitution` loads a constitution only if every markdown file matches the operator-kept
  the manifest, no markdown file is unlisted, and the tree has no symbolic links. The tree walk is strict: an entry that cannot be inspected
  refuses the load instead of being skipped. Fenced blocks follow CommonMark, so a `veritas` example
  shown inside a longer or tilde fence is documentation, not a rule. Any failure
  refuses the whole constitution. `veritas-knowledge` serves the text verified at startup, so edits on disk change nothing until a restart re-verifies. The manifest is trusted input and is passed separately from the tree: it must live where the agent cannot
  write, otherwise an agent that edits a rule can also regenerate the manifest.
