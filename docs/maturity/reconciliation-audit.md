# Reconciliation audit: documentation, constitution, implementation, tests

**Status: first pass, incomplete.** It records the baseline, the order of authority, and the
discrepancies that were checked against the code or a command. It is not a claim that the rest is
consistent: the sections under "Not yet examined" were not read in full.

Mission: find which artifact is wrong and correct that layer, not make the documents agree with the
code at any cost.

## 1. Baseline

| Item | Value |
|---|---|
| Branch | `feat/boundary-verification` |
| Commit at the start of this pass | `b2a6e5412` (on `main` at `1d141aba3`, release 0.1.2) |
| Workspace version | 0.1.2, nine crates (`Cargo.toml` members) |
| Toolchain | pinned `1.95` (`rust-toolchain.toml`). The shell's own `cargo --version` reports Arch's 1.100.1; the commands below were run with `mise x rust@1.95.0 --`, in a separate target directory |
| `cargo fmt --all -- --check` | pass |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass |
| `VERITAS_REQUIRE_TOOLS=1 cargo test --workspace --no-fail-fast` | 879 passed, 0 failed, none skipped on this machine (`sort`, `uniq`, GNU `sed`, `rg`, `sqlite3`, `ai-jail` and `bwrap` are installed here) |
| `cargo deny check` | **not run**: `cargo-deny` is not installed on this machine. CI's `deny` job passed on `1d141aba3` |
| `veritas-engine --check` | pass (40 cells, no violations), release binary 0.1.2 |
| `veritas-engine --eval eval/classifier-examples.jsonl` | **fails by design of the threshold**: skill 73.3% (needs 85%), risk 76.7% (needs 95%), 1 underestimate; exit 1 |
| Platforms actually tested | Linux (this machine). macOS and Windows only through CI on `1d141aba3` and on the commits before it; not re-run by this pass |

Local results carry the limits in `docs/maturity/baseline.md`: one machine, one author, no
independent reviewer.

## 2. Order of authority

When two artifacts disagree, the higher one decides what is intended and the lower one is the
candidate for correction. Two artifacts at the same level that disagree are reported, not resolved.

1. Explicit decisions by the operator (in the conversation, in a commit message the operator approved).
2. The constitution (`constitution/`), operator-owned; this pass proposes nothing to it.
3. Architectural decisions (`docs/design/`, `AGENTS.md` rules).
4. Executable contracts: tests, the matrix checked at load.
5. The implementation.
6. Descriptive documentation (`README.md`, `SECURITY.md`, `docs/maturity/`).
7. Historical records and measurements (`CHANGELOG.md` past releases, `baseline.md` runs, `eval/`).

A passing test does not make the tested behavior right; it only says the code and the test agree.

## 3. Traceability matrix (checked items)

Status vocabulary: **consistent**, **outdated**, **incorrect**, **incomplete**, **unverified**,
**conflicting**. Disposition: what was done in this pass.

| ID | Claim | Source | Intended contract | Implementation / evidence | Status | Disposition |
|---|---|---|---|---|---|---|
| R-01 | "Eight crates exist" | `README.md` status paragraph | The workspace crates | `Cargo.toml` has nine members, and the same paragraph lists nine names | incorrect | Documentation defect: now "Nine crates exist" |
| R-02 | "Status: early design" | `README.md` | Maturity of the project | Two tags (`v0.1.1`, `v0.1.2`), every crate in the design is written, 879 tests | outdated | Now "early, before 1.0 (latest release 0.1.2)". Not a claim of stability |
| R-03 | "no released version yet" | `SECURITY.md` | The security policy names what is supported | Tags `v0.1.1` and `v0.1.2`; GitHub release `v0.1.2` published on 2026-12-20 | incorrect | Documentation defect: names the latest release; says no support window for older releases is defined (it is not, so nothing was invented) |
| R-04 | `architecture.md` is "(draft)", "Status: design only" | `docs/design/architecture.md` | The document records design decisions | Every crate it describes exists and is released | outdated | The decisions were kept; the status says so and points to `docs/maturity/` for what is measured. The file was not rewritten to match the code |
| R-05 | "Agent-specific install helpers cover Claude Code and Codex only" | `docs/design/architecture.md` | The installer's reach | `--print-config` prints Claude Code's hooks and the MCP entry and `--apply` merges the hooks into a Claude Code `settings.json`; `grep -i codex` in `install.rs` finds nothing; `main.rs` only guards `~/.codex/hooks.json` as a protected path | incorrect | Documentation defect: Claude Code only; Codex has no helper and its hook payloads are uncaptured |
| R-06 | "all seven increments are on `feat/closed-matrix`" | `docs/design/closed-matrix.md` | Where the work lives | No such branch exists locally or on `origin`; `matrix.rs` and the matrix tests are in `main` | outdated (historical) | The original name is kept, with a note that the work is in `main` and the branch is gone |
| R-07 | CI "green ... for the merge of pull request 2 (run 50428639915)" | `AGENTS.md`, `baseline.md` | Latest known CI state | Runs `50628760830` (PR 3) and `50630299937` (PR 4) on `main` are green | outdated | `AGENTS.md` now also cites run `50630299937`. `baseline.md` row 27 is a historical measurement and was left as it was |
| R-08 | The tools the server offers: `decide`, `route`, `infer`, `infer_explain`, `calc`, `knowledge`, `constitution_get`, and with `--library` `library_query`, `skill_get`, `library_write` | `README.md` | The MCP tool list | The server connected to this session lists exactly these ten tools; `tests/e2e.rs` exercises `tools/list` | consistent | None. Observed through this session's MCP connection, not re-derived from `lib.rs` |
| R-09 | The keyword classifier fails its thresholds | `docs/design/evaluation.md`, `baseline.md` finding 4 | The classifier is a hint, never an authorization (`AGENTS.md` rule) | Re-measured today: 73.3%, 76.7%, 1 underestimate, `FAIL`, exit 1; 28 lines listed | consistent | None. The set is labeled by the author who knows the keyword lists, as the document says; this is a regression guard, not an independent measurement |
| R-10 | "No `cargo-mutants` run" for the hook guard | `docs/design/closed-matrix.md` row 12 | State of mutation testing | Still true for the guard. `baseline.md` records runs for `veritas-proof` and `veritas-infer` only. Three ad hoc mutations were run in this mission (see `docs/security-boundaries.md`) | consistent | None |
| R-11 | Hook evidence comes from "what PostToolUse observed" | `docs/design/architecture.md` | Evidence is only for a command that succeeded | `post_tool_use` did not read `tool_response` and recorded a test run for an interrupted or failing command | **incorrect (implementation)** | **Implementation defect (H4)**. Regression test written first and seen failing 5 of 5; fixed in `3caff4f97`; mutation (check not called) detected. Not covered: Codex payloads, `PostToolUseFailure` |
| R-12 | The options oracle checks that "an accepted command line leaves no trace" | `AGENTS.md` ("Testing layers") | An accepted line creates no file and runs nothing | The oracle compared only file names, so a rewrite of an existing file passed (H1); the tests passed silently without their tool (H2) | **incorrect (test)** | **Test defect**. Both reproduced with failing tests first; fixed in `3caff4f97` and `b2a6e5412`; mutations detected. The `jail.rs` and capability-sandbox tests still skip silently (see section 5) |
| R-13 | "Codex has not been verified" / Codex is a target client | `docs/design/shared-evidence.md`, `architecture.md` | Which Codex behavior is known | Measured on Codex 0.175.0 (`docs/maturity/codex-check.md`): the guard's `deny` works; the MCP server gets no session id; `tool_response` is text and failures carry no status, so a failing `npm test` was recorded as passing | **incorrect (implementation)** and now measured | **Implementation defect** found by running Codex. Regression test written first and seen failing; fixed; mutation detected. The shared-evidence document now cites the measurement. Codex still has no installer and no automated test |

## 4. Hypotheses from the mission, checked so far

| Hypothesis | Result |
|---|---|
| README crate count versus the workspace | Confirmed (R-01) and corrected |
| Release status in `SECURITY.md` | Confirmed (R-03) and corrected |
| Architecture documents marked as drafts despite implemented functionality | Confirmed (R-04, R-06) and corrected |
| Historical branch references | Confirmed (R-06) |
| Differences between documented and available MCP tools | Not confirmed for the engine server (R-08). The standalone `veritas-knowledge` tool list was not compared |
| Codex installation support versus verified runtime compatibility | Confirmed as incorrect (R-05). There is no Codex helper |
| Evidence provenance and verification requirements | Partly: R-11. The rest is in `docs/security-boundaries.md` (SC and EV rows) |
| Classifier thresholds versus measured accuracy | Consistent (R-09) |
| Previously reported surviving mutants | Still 21 in `veritas-infer` (`baseline.md`); not re-run |
| Capability discovery guarantees versus enforcement | Not yet examined beyond `docs/security-boundaries.md` rows CD-1 to CD-4 |
| Research obligations and their enforcement boundaries | Not yet examined |
| Epistemic state transitions and contradiction resolution | Not yet examined against `constitution/EPISTEMIC.md` |
| Security-boundary, sandboxing and fail-closed claims in documentation | Partly: `docs/security-boundaries.md` records each as COVERED or PARTIAL; none is STRONG |

## 5. Open items and decisions for the operator

- **Skipped tests that pass.** `tests/jail.rs` and the sandboxed capability tests still return success when
  `ai-jail` or `bwrap` is unavailable. The options oracle was fixed (`VERITAS_REQUIRE_TOOLS`); these two
  were not. Linux CI does not install `ai-jail`, so `jail.rs` never proves anything there.
- **`cargo-deny` is not installed locally.** The check ran only in CI.
- **Pinned toolchain.** The shell's default `cargo` is not 1.95. `AGENTS.md` already says so; this pass
  confirms it: a bare `cargo` here is not the CI toolchain.
- **Codex.** Measured once (0.175.0): the guard works and the hook can never learn that a command
  succeeded, so the agent stays owed `tests_passed` there. Whether that is acceptable for a supported
  client, or Codex should get another way to attest a run, is the operator's decision.
- **No constitutional change is proposed or made by this pass.**

## 6. Not yet examined

Not read in full: `constitution/` (11 files), `docs/design/{evaluation,observatory,shared-evidence,
capability-discovery}.md`, `docs/maturity/{ai-memory-compatibility,capability-comparison,
semantic-audit}.md`, `docs/proposals/settled-standing.md`, `eval/trial`, and the CHANGELOG entries
before 0.1.2 against the code. The traceability matrix above is therefore a sample of checked items,
not a complete trace.

## 7. Reproduce

```bash
export CARGO_TARGET_DIR=/some/scratch/dir
mise x rust@1.95.0 -- cargo fmt --all -- --check
mise x rust@1.95.0 -- cargo clippy --workspace --all-targets -- -D warnings
VERITAS_REQUIRE_TOOLS=1 mise x rust@1.95.0 -- cargo test --workspace --no-fail-fast
veritas-engine --constitution constitution --manifest <manifest> --check
veritas-engine --constitution constitution --manifest <manifest> --eval eval/classifier-examples.jsonl   # exits 1
```
