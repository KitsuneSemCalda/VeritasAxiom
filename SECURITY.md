# Security Policy

VeritasAxiom is early-stage and has no released version yet.

Report vulnerabilities through a private GitHub security advisory on this repository, not a public
issue.

## Guards that matter

- `veritas-docs::write_confined` refuses `..`, absolute paths, symbolic links and reparse points
  inside the confined tree. A race remains: a local process can swap a directory for a link between
  the check and the write. It protects against links already present, not a hostile local process.
- `veritas-constitution` loads a constitution only if every markdown file matches the operator-kept
  `MANIFEST.sha256`, no markdown file is unlisted, and the tree has no symbolic links. Any failure
  refuses the whole constitution. The manifest is trusted input: it must live where the agent cannot
  write, otherwise an agent that edits a rule can also regenerate the manifest.
