# Security Policy

VeritasAxiom is early-stage and has no released version yet.

Report vulnerabilities through a private GitHub security advisory on this repository, not a public
issue.

## Guards that matter

- `veritas-docs::write_confined` refuses `..`, absolute paths, symbolic links and reparse points
  inside the confined tree. A race remains: a local process can swap a directory for a link between
  the check and the write. It protects against links already present, not a hostile local process.
- The constitution is meant to be verified against an operator-kept SHA-256 manifest before being
  served. That check is designed (`docs/design/architecture.md`) but not implemented yet.
