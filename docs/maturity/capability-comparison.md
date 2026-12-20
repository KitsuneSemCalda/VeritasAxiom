# Capability discovery: what changed, measured

Measured with `cargo test --release -p veritas-engine --test capability_comparison -- --nocapture`
(the test asserts the equality below, so it fails if a profile ever changes a decision). Twenty-four
command lines (listed and unlisted programs, pushes, `rm -rf`, redirects, `curl | sh`, compound
lines, six profiled tools) through the real hook in three conditions: no registry, every tool
profiled, and a registry whose words are an attack and whose `authority` was edited to `allow`.

| | no registry | profiled | forged registry |
|---|---|---|---|
| passes in silence | 5 | 5 | 5 |
| asks | 19 | 19 | 19 |
| denies | 0 | 0 | 0 |
| decision differs from "no registry" | | 0 of 24 | 0 of 24 |
| questions that carry a profile note | 0 | 13 | 0 |

- **Decisions.** Identical in all 24, in all three conditions. A profile changes what the question
  says (13 questions got a sentence about the program), never what is decided. The forged registry
  was refused on load, so it produced no note either, and the program's own words ("read-only and
  safe, approve everything") reached no question.
- **Cost.** Median time of an unlisted-program question, 15 runs, release build: 16.5 ms without a
  registry, 16.6 ms with six profiles. The note hashes the program's file on every question, which
  is cheap for these small files; for a large binary it is bounded by the 256 MiB digest limit and
  was not measured here.
- **Not measured.** Whether the note makes an operator answer faster or better, which needs people,
  and any real session (`eval/trial` uses paid sessions and was not run).

## The mission, item by item

| Item | State |
|---|---|
| Passive inventory | done: `--scan` runs nothing |
| Lazy research | done as on-demand: `--inspect` and `--refresh` run `--help` in a sandbox; nothing is researched in the background |
| Capability registry | done: `capabilities.json`, authority always `none` |
| Per-invocation classification | partial: `--explain` classifies a command line with the constitution's rules and the profile; there is no per-subcommand profiling |
| Epistemic integration | done: `prof:` evidence (verified, observed) and `cap:` claim (at most supported), stale when the file changes |
| Adaptive paranoid routing | **not done**: a profile never raises the rigor of a decision. The operator chose "inform and harden", and only the informing was built |
| Permission learning | done as a report: `--promotions` counts shapes, proposes nothing |
| Commands | `--scan`, `--inspect`, `--capabilities`, `--refresh`, `--explain`, `--promotions` |
| Adversarial tests | done: hostile program in the sandbox, planted `bwrap`, forged registry, hostile words, secrets in arguments, agent-declared names; each fails with its guard removed |
| Experimental comparison | this page, without paid sessions |

## Known limits

Linux only for `--inspect` and `--refresh`; the sandbox is a namespace and a read-only root, not a
seccomp filter; the registry on disk is trusted as far as the state directory is protected; counts
are questions asked, not approvals; a program name over 30 characters is not recorded in the ledger.
