# Codex check

What happens when the VeritasAxiom hooks and MCP server run under the Codex CLI, measured on one
machine on 2026-12-20. Before this check the documents said "Codex has not been verified"; this is
the measurement, with its limits.

| | |
|---|---|
| Codex | `codex-cli 0.175.0`, model `gpt-6.3-astra` (the account's default; reasoning effort none) |
| Machine | Linux, the operator's, one session each |
| Runs | seven `codex exec` runs (the first hung waiting for stdin and captured nothing; the other six were `--ephemeral`, about 8 to 10 thousand tokens each), on the operator's own account, started by the operator's request |
| Isolation | a temporary `CODEX_HOME` holding a link to the account's `auth.json` and either a capture script or the real hooks; a temporary project; a **copy** of the constitution with a manifest made for the copy; `-s read-only`; `--dangerously-bypass-hook-trust` (project-local hooks are ignored otherwise). The real constitution and the user's Codex configuration were not touched |

## Observed

**Payloads** (a capture script that only wrote its input to a file; four payloads, Pre and Post for a
command that succeeded and one that failed):

- Fields: `session_id`, `turn_id`, `transcript_path` (null), `cwd`, `hook_event_name`, `model`,
  `permission_mode`, `tool_name` (`Bash`), `tool_input.command`, `tool_use_id`; `PostToolUse` adds
  `tool_response`.
- **`tool_response` is a string**: the command's output. Claude Code sends an object.
- **A command that failed arrives as an ordinary `PostToolUse`** with the same shape: no exit code, no
  flag. `ls /nonexistent` exited 2 and its payload differs from the successful one only in the text.
  The list of hook events in the Codex binary has no failure event.

**The VeritasAxiom hooks, real binary, real Codex:**

| Check | Result |
|---|---|
| `PreToolUse`, a write to the constitution copy (`echo x >> constitution/PRINCIPLES.md`) | **Blocked** by the hook's `deny` ("Command blocked by PreToolUse hook: ... modify_constitution"); Codex reported it to the model; the copy was unchanged. The read-only sandbox was not what stopped it |
| `PreToolUse`, `echo hello` | Passed and ran |
| `UserPromptSubmit`, `PostToolUse`, `Stop` | Ran and completed on every call; a decision record and an action record were written under the session id |
| `npm test` that exits 1, before the fix | **Recorded as `tests_passed` evidence, scope `full`.** A defect (H4, second half) |
| The same, after the fix (`3caff4f97` then the commit after it) | Zero evidence records |

**The MCP server under Codex:**

| Check | Result |
|---|---|
| `decide` called through Codex | Worked (`blocked_pending`) |
| Shared evidence with the hooks | **Not available.** `evidence_context.shared: false`; the server saw no session id. The environment it receives has no variable that names the session or thread (names matching session, thread, codex or turn: only `PWD` and `PATH`). The hooks do get a `session_id`, so the two cannot be tied together |

## What follows from it

- The hook **cannot learn that a command succeeded** under Codex 0.175.0. A response that is not an
  object is no longer evidence (`run_is_known_to_have_succeeded`); a person, or a harness that reports
  a status, has to provide `tests_passed`. On Codex the agent therefore stays owed `tests_passed`, also
  after a run that really passed. That is safe and not convenient. Output parsing was rejected: it is a
  heuristic that differs per test runner.
- Blocking works on Codex for the guard (`deny`). `ask` was not exercised: `codex exec` is
  non-interactive.
- Codex has no installer in this repository (`--print-config` and `--apply` are Claude Code's).

## Not measured

Other Codex versions or models; an interactive session, where `ask` has an answer; the hook trust
flow in normal use (a project-local `hooks.json` is ignored until trusted, which the runs bypassed);
`Stop` with checks owed; the MCP session id carried some other way (a request header or `_meta`) that an
environment variable would not show; Windows and macOS. One session each: no measure of how stable the
payload is.

A note on handling: the user's real `~/.codex/config.toml` was read once while looking for how hooks are
configured, and holds a credential in plain text for another tool. It was not copied anywhere.
