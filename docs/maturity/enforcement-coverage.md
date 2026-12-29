# Enforcement coverage by harness and version

What each supported harness actually intercepts, and what happens when the hook cannot decide.
Every row says where it comes from: **measured** (run against the real client, see
`codex-check.md`), **tested** (Rust tests with a synthetic client or payload) or **unmeasured**.
Hooks are not a complete security boundary: the second layer is `scripts/jail.sh` (see
`docs/design/ai-jail.md`).

| Harness, version | Event | Mechanism | Enforced | Source |
|---|---|---|---|---|
| Claude Code (current) | PreToolUse | command hook, `--hook pre-tool-use` | deny / ask; a hook failure asks, never exits 1 | tested (`hook_attack.rs`, `hook_props.rs`) |
| Claude Code | PostToolUse | command hook | records evidence only for a command known to have succeeded | tested (`shared_evidence.rs`) |
| Claude Code | Stop | command hook | blocks while checks are owed | tested |
| Codex 0.175.0, Linux | PreToolUse | MCP tool `codex_pre_tool_use`, `onFailure: block` | deny; ask through elicitation; decline, cancel and no form all deny | measured once + tested |
| Codex 0.175.0 | PostToolUse | command hook | records the call; **cannot** tell success from failure (no exit status), so `tests_passed` stays owed | measured |
| Codex 0.175.0 | Stop | MCP tool `codex_stop`, `onFailure: continue` | asks a person once; `stop_hook_active` lets it go | measured with a stand-in server; tested |
| Codex 0.180.0, Linux, `codex exec` | PreToolUse, PostToolUse, Stop, resume | as above | deny, block on a missing hook server and on an unanswered question, Stop blocks once, resumed session keeps its id; no exit status, so `tests_passed` stays owed; accept, decline, cancel and `approve: false` answered by an app-server client (`eval/codex-appserver`): only accept with `approve: true` ran the call; policy `never` refuses without asking; the interactive TUI was not run | measured once |
| Codex, other versions | all | | `onFailure: block` is not assumed to work | unmeasured |
| Windows, macOS | all | | | unmeasured for Codex; CI covers the Rust tests on Windows and nothing on macOS |

## Intentional exceptions (not gaps)

- **Stop fails open**: an unverifiable constitution, a missing config or a non-boolean
  `stop_hook_active` let the agent finish. A Stop that blocked on failure could trap the session;
  the guard is the pre-tool hook.
- **Reading is not interrupted**; writers to the constitution, the manifest and hook files always ask
  or deny, in every spelling the tests generate.

## Gaps and open limits

1. Tools other than Bash, `apply_patch` and MCP calls: whether Codex sends them to the hook is not
   measured. Treat as uncovered until measured.
2. Untrusted, disabled or undiscovered hooks enforce nothing (a project-local `hooks.json` is ignored
   until trusted). The operator must check trust.
3. MCP names differ: the constitution lists `mcp__veritas-engine__route`, Codex emits
   `mcp__veritas_engine__route`. Effect: extra prompts, not a bypass. Collisions between similarly named
   servers were not tested. On 0.180.0 in `codex exec` the prompt cannot be answered, so `decide` is
   blocked: the agent cannot ask the engine. Accepting the underscore name is a change to the
   constitution's command lists, which only the operator makes.
4. Resumed Codex sessions keep the session id (measured on 0.180.0, `codex exec resume`); the
   interactive resume was not run.
5. A real person answering the approval form was not tested (a simulated key press and a test client
   were).
6. Evidence authenticity: when the working tree cannot be fingerprinted, check EV-3 in
   `security-boundaries.md` before relying on freshness.
