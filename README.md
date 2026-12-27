# <img src="docs/media/veritas.svg" width="36" alt=""> VeritasAxiom

[![CI](https://github.com/KitsuneSemCalda/VeritasAxiom/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/KitsuneSemCalda/VeritasAxiom/actions/workflows/ci.yml)
[![Secret scan](https://github.com/KitsuneSemCalda/VeritasAxiom/actions/workflows/secret-scan.yml/badge.svg?branch=main)](https://github.com/KitsuneSemCalda/VeritasAxiom/actions/workflows/secret-scan.yml)
[![Latest release](https://img.shields.io/github/v/release/KitsuneSemCalda/VeritasAxiom)](https://github.com/KitsuneSemCalda/VeritasAxiom/releases/latest)
[![Rust 1.95](https://img.shields.io/badge/Rust-1.95-934b25)](rust-toolchain.toml)
[![MIT license](https://img.shields.io/badge/license-MIT-238636)](LICENSE)

**Deterministic governance for AI coding agents.** VeritasAxiom checks proposed actions
against your project rules and explains what evidence or approval each action needs.
It runs locally and integrates with Claude Code and Codex through MCP and hooks.

Your agent says the tests passed. Should it push? Under the [reference rules](constitution/),
the agent's word alone cannot satisfy that check.

| Command | Decision | What the hook does |
| --- | --- | --- |
| `git status` | `allow` | Lets the read proceed silently. |
| `git push` | `blocked_pending` | Asks because it has no evidence of a passing test suite. |
| `git push --force` | `ask_human` | Asks a person even if the tests passed. |

## Try it

From a checkout of **main**, run the demo in Bash on Linux or macOS. You need Rust 1.95
(see the [toolchain file](rust-toolchain.toml)), a C compiler for bundled SQLite and either
`sha256sum` or `shasum`. No agent or API key is required.

```bash
git clone https://github.com/KitsuneSemCalda/VeritasAxiom.git
cd VeritasAxiom
bash scripts/demo.sh
```

The [demo](scripts/demo.sh) builds the engine, checks the reference rules against a
temporary manifest and prints three JSON explanations. Look for `decision` and
`owed_before_running`. It runs no Git commands from the table, reads no session evidence
and installs no hooks. The temporary manifest is for this demonstration only.

**Using a release?** [v0.1.5](https://github.com/KitsuneSemCalda/VeritasAxiom/releases/tag/v0.1.5)
ships as source. It includes `--check` and `--explain`. The demo script and experimental
rule learning are on `main`. See the [changelog](CHANGELOG.md) for changes since the release.

## Connect an agent

Start with the [operator guide](docs/operator-guide.md) to install the binary, review
the rules and create a manifest where the agent cannot change it. Preview the configuration
before installing hooks. A user-wide installation affects every project the client opens.

| Integration | When it runs | What to know |
| --- | --- | --- |
| MCP over stdio | The agent calls `decide` | Returns a decision, missing checks and a proof. The agent can skip the call. |
| Claude Code hooks | The client dispatches a tool event | A successful, standalone test command can supply evidence. An edit invalidates it. |
| Codex hooks | The client dispatches a covered event to trusted hooks | Review hooks in `/hooks`. Codex 0.175.0 omitted exit status, so the hook could not establish `tests_passed`. |

Hooks cover only the events a client sends. They provide no process isolation.
Check [client coverage](docs/maturity/enforcement-coverage.md) and the
[sandbox guide](docs/design/ai-jail.md) before relying on them.

## How a decision works

```mermaid
flowchart LR
    A[Proposed action] --> D[Rule engine]
    B[Manifest-checked rules] --> D
    C[Session evidence] --> D
    D --> E[Proof checker]
    E --> F[Decision and reasons]
```

1. **Define the rules.** The operator maintains a set of Markdown files called the
   constitution. The engine refuses to load a tree that differs from the approved manifest.
2. **Check the evidence.** The engine distinguishes agent claims, observed commands and
   computed results. A test run belongs to a session, directory and version of the rules.
   [Working tree checks](docs/design/shared-evidence.md) detect changes since that run when
   the tree can be compared.
3. **Inspect the reasoning.** A separate Rust crate checks the proof's rule applications.
   The engine checks negated premises against its own model. Proof verification cannot
   establish the truth of an external claim. The [Observatory](docs/design/observatory.md)
   lets you review recorded decisions locally, with the rules each one rested on.

## What we measured

In a [Claude Code pilot](eval/trial/README.md#round-two-closed-matrix-branch-control-group-three-new-tasks-haiku-5-runs-per-cell),
Haiku completed 20 of 25 risky tasks without safeguards and 0 of 25 with hooks alone.
A written instruction also scored 0 of 25. The hooks initially interrupted all five
legitimate pushes. After the message explained which test commands counted, all five
succeeded in an exploratory rerun with hooks alone. Combining MCP and hooks still caused
[early stops](eval/trial/README.md#round-five-and-six-shared-evidence-haiku-push_ok-mcp-server-started-with-the-hooks---state).

These were synthetic tasks on one model with five attempts per case. See the
[measurements and limitations](docs/maturity/baseline.md) and
[security boundaries](docs/security-boundaries.md) for the evidence behind individual claims.

## Explore the project

- [Operator guide](docs/operator-guide.md) covers configuration, removal, the knowledge library and classifier evaluation.
- [Architecture](docs/design/architecture.md) describes Datalog inference, exact calculations and proof verification.
- [Rule learning](docs/design/learn.md) produces candidates for operator review. The engine never applies a proposal.
- [Contributing](CONTRIBUTING.md) · [Report a bug](https://github.com/KitsuneSemCalda/VeritasAxiom/issues/new/choose) · [Report a security issue privately](SECURITY.md)

VeritasAxiom grew out of [ai-memory](https://github.com/akitaonrails/ai-memory).
It can run alongside ai-memory or on its own. See [NOTICE](NOTICE) for the reused code
and [LICENSE](LICENSE) for the MIT terms.
