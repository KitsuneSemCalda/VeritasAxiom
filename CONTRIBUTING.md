# Contributing to VeritasAxiom

Start with the [demo](README.md#try-it) and the [architecture](docs/design/architecture.md).
The [backlog](todo.md) lists open work and the evidence needed to close each item.

## Report a problem

[Open an issue](https://github.com/KitsuneSemCalda/VeritasAxiom/issues/new/choose) with the
release or commit, OS, client version, a minimal example and the expected and actual results.
For a surprising hook decision, include the relevant fields from `--explain` with synthetic
paths and arguments. It echoes the command and skips session evidence.
[Report security concerns privately](SECURITY.md).

## Test a change

Use the pinned Rust 1.95 toolchain and a native C compiler. Some tests use Git, SQLite,
ripgrep, sort, uniq and sed. Linux CI requires the external test programs.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
bash scripts/demo.sh
```

For a behavior change, include a regression test. For a protection, show that removing it
makes the adversarial test fail and update the relevant [boundary row](docs/security-boundaries.md).
Use [scripts/mutants.sh](scripts/mutants.sh) for mutation testing on Linux. The script limits
memory because a mutant can allocate faster than a timeout can stop it.

Keep the operator's manifest and local state out of Git. Use temporary copies of the rules
for tests. See [AGENTS.md](AGENTS.md) for the repository's engineering conventions.

## Submit a pull request

Keep the change focused. Explain the behavior, why it matters and what you tested. Call out
changes to policy, stored data or client configuration. Document user-visible changes under
[Unreleased](CHANGELOG.md#unreleased).

## Review a binary build

The manual [Build CLI packages workflow](.github/workflows/packages.yml) builds the selected
revision on Linux, macOS and Windows. Each artifact contains a tarball and a SHA-256 checksum.
The filename identifies the Rust host and source commit. After downloading and unzipping one
artifact, run `sha256sum -c *.tar.gz.sha256` (or `shasum -a 256 -c *.tar.gz.sha256` on macOS)
in its directory before extraction. The archive includes both binaries, the reference
constitution, license and attribution. Review the rules and create your own manifest as
described in the [operator guide](docs/operator-guide.md#prepare-the-rules).
Only the owner decides whether to publish a release.
