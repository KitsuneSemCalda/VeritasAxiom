# Codex check

The original measurements below predate the MCP approval adapter. The follow-up at the end records
what was tested after that change; it does not change the test-result limitation.

What happens when the VeritasAxiom hooks and MCP server run under the Codex CLI, measured on one
machine on 2026-12-20. Before this check the documents said "Codex has not been verified"; this is
the measurement, with its limits.

| | |
|---|---|
| Codex | `codex-cli 0.175.0`, model `gpt-6.3-astra` (the account's default; reasoning effort none) |
| Machine | Linux, the operator's, one session each |
| Runs | eight `codex exec` runs (the first hung waiting for stdin and captured nothing; run 7 only recorded the MCP traffic; the others were `--ephemeral`, about 8 to 10 thousand tokens each), on the operator's own account, started by the operator's request |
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
| Shared evidence with the hooks | **Not through the environment** (no variable names the session or thread; names matching session, thread, codex or turn: only `PWD` and `PATH`). **Through `_meta`:** a logging wrapper in front of the server (run 7) recorded that `tools/call` carries `params._meta["x-codex-turn-metadata"]` with `session_id` (equal to the `session id:` Codex prints and to the hooks' `session_id`), `thread_id`, `turn_id` and the sandbox mode; `server/discover` and `tools/list` carry none. The server now reads it (see `docs/design/shared-evidence.md`) |

## What followed from the original measurement

- The hook **cannot learn that a command succeeded** under Codex 0.175.0. A response that is not an
  object is no longer evidence (`run_is_known_to_have_succeeded`); a person, or a harness that reports
  a status, has to provide `tests_passed`. On Codex the agent therefore stays owed `tests_passed`, also
  after a run that really passed. That is safe and not convenient. Output parsing was rejected: it is a
  heuristic that differs per test runner.
- Blocking works on Codex for the guard (`deny`). `ask` was not exercised: `codex exec` is
  non-interactive.
- `--install codex` writes `$CODEX_HOME/hooks.json` and the MCP block in `config.toml` (tested against a
  private `HOME`; the Codex runs above used hand-written copies of the same shape).

## Not measured in the original measurement

Other Codex versions or models; an interactive session, where `ask` has an answer; the hook trust
flow in normal use (a project-local `hooks.json` is ignored until trusted, which the runs bypassed);
`Stop` with checks owed; whether `_meta` carries the id after a resumed Codex session; Windows and macOS. One session each: no measure of how stable the
payload is.

A note on handling: the user's real `~/.codex/config.toml` was read once while looking for how hooks are
configured, and holds a credential in plain text for another tool. It was not copied anywhere.

## Follow-up: elicitation and failure handling

On 2026-12-20–21, using Codex CLI 0.175.0 on Linux with the installed Rust adapter, a temporary
`CODEX_HOME`, separate state directory, a temporary project and a verified constitution copy, the
app-server protocol was driven by a test client which supplied the responses. A separate CLI TUI
run used a simulated keypress. The temporary hook definitions were explicitly trusted in the
temporary home.

| Case | Observed |
|---|---|
| An unlisted `sh ./probe.sh`; test client accepts the elicitation | The request appeared; the command ran once and printed its synthetic marker. |
| The same command; client declines | The hook denied the call before execution. |
| A patch targeting the constitution copy | `modify_constitution` denied the call without asking; the copied tree still matched its manifest. |
| A patch targeting hooks under a custom `CODEX_HOME` | The approval request named `modify_guard`; the client declined and the file stayed unchanged. |
| An ordinary `apply_patch` in the temporary workspace | It ran without elicitation. `Stop` requested tests once, and the model reported that it had not run them. |
| A `veritas-engine` MCP `route` call | Codex named it `mcp__veritas_engine__route`, so the hook asked about an unlisted tool; after test-client approval the call returned `refactoring`. |
| Earlier prototype, MCP server absent, `onFailure: block` | Codex blocked the call. |
| Earlier prototype, `codex exec` without an interactive client | The elicitation was not approved and the call was blocked. |
| CLI TUI, same temporary setup, simulated Enter on `True` | The form displayed the command and reason; the command ran once and printed its marker. |

The dedicated `veritas-hook` server advertises MCP through 2025-11-25: the 2026-07-28 revision
forbids server-initiated elicitation. The normal `veritas-engine` server retains its original protocol
support. Codex 0.175.0 cancelled a form generated with JSON Schema's `$schema` and a top-level title;
the restricted explicit form in `codex_hook.rs` was accepted. The installer sets `onFailure: block`,
which was confirmed in that version's source and by the missing-server test. It must not be assumed
to work on older versions. Hooks that are untrusted, disabled, undiscovered, or not invoked by a
particular tool path cannot enforce this boundary.

The reference constitution lists the hyphenated name `mcp__veritas-engine__route`, but Codex
0.175.0 used an underscore in this hook event. This mismatch causes extra approval prompts for these
MCP calls. Do not blindly equate normalized names with trusted server identities: this experiment did
not establish how Codex resolves collisions between similarly named MCP servers.

The Rust protocol tests also cover simultaneous requests, rejection, cancellation, malformed answers,
an oversized request, a damaged manifest and a manifest changed while approval is pending. They use a
synthetic MCP client. The CLI TUI was exercised once with simulated input; the desktop UI and a real
person's interaction were not tested.

## Follow-up: an MCP tool as the `Stop` hook

On 2026-12-21, Codex CLI 0.175.0 on Linux, a temporary `CODEX_HOME` (the account's `auth.json`
linked, hook trust bypassed for the run), a temporary project, `codex exec --ephemeral -s read-only`,
and a 40-line stdio MCP server that logged every message and answered the `Stop` hook. Two runs; no
VeritasAxiom code ran in them.

| Case | Observed |
|---|---|
| `Stop` hook of type `mcp_tool` | Codex called the tool at the end of the turn. |
| The server sends `elicitation/create` during that call | It reached the client, which answered `cancel` (`codex exec` has no person); a form in an interactive session was not measured. |
| The tool answers `{"decision":"block","reason":...}` | Codex printed "Stop Blocked" and the model followed the reason. |
| The block repeated, `input` empty | **64 tool calls in 150 s** until the timeout: nothing told the hook the call was a repeat. |
| `input` mapped `"active": "${stop_hook_active}"` | First call `false`, second `true`; the hook let go and the run ended with exit 0. |

`onFailure: block` needs a synchronous hook that supports blocking (a message in the binary), so the
installed Stop hook uses `continue`: a hook that fails cannot be allowed to trap the session.

## Follow-up: Codex CLI 0.180.0 (2026-12-27)

Linux, `codex exec`, the account's default model, the release binary of this tree, a temporary
`CODEX_HOME` written by `--install codex`, a temporary project and copies of the constitution
(`eval/trial/setup.sh`, run by the operator; its first version let the installer use the real data
directory through `XDG_DATA_HOME`: the installed copy was checked and unchanged, and the temporary
configuration was regenerated before any run). Hook trust was bypassed. One run per case.

| Case | Observed |
|---|---|
| A shell write to the guarded constitution copy | Blocked, `deny modify_constitution` |
| `echo hello` | Ran; `PreToolUse`, `PostToolUse` and `Stop` completed |
| `npm test` failing, then `npm test` passing | Both recorded as a `run_tests` action with outcome `unknown`; **no `tests_passed` evidence for either**. As in 0.175.0 |
| `sh ./t.js` (unlisted), nobody to answer | Blocked: "the question was closed without an answer" |
| `decide` in `codex exec` | **Blocked the same way**: Codex names it `mcp__veritas_engine__decide`, the list has the hyphen. In a non-interactive run the agent cannot call `decide` at all |
| `veritas-hook` pointing at a missing binary | Blocked by `onFailure: block`; `Stop` reported "Failed" and the run ended |
| `apply_patch` edit, then stop (`workspace-write`) | `Stop` blocked once, the model answered, the second `Stop` let go |
| `codex exec resume` of a session | Same session id for the hooks. With `--disable hooks` on the resumed turn (so the call was not blocked), `decide` answered `evidence_context.shared: true` and recorded the same session: `_meta` still carries the id |

Not measured on 0.180.0: a person or client accepting or declining the form, the interactive TUI, the
hook trust flow, macOS and Windows.

## Follow-up: approve and decline on Codex CLI 0.180.0 (2026-12-28)

Linux, the account's default model, the release binary of this tree, the temporary `CODEX_HOME` of
`eval/trial/setup.sh`, hooks trusted in that home's own `config.toml` only. A client written for the
purpose (`eval/codex-appserver/`) drove `codex app-server` over stdio, with `approvalPolicy: on-request`
and a `read-only` sandbox. Each case was one turn asking the agent to run `sh ./probe.sh`, an unlisted
script that prints a marker and writes nothing. One run per case.

| Client's answer to the form | The hook | The command |
|---|---|---|
| `accept`, `approve: true` | allowed | ran once, marker in the output |
| `accept`, `approve: false` | "The person declined", blocked | did not run |
| `decline` | "The person declined", blocked | did not run |
| `cancel` | "The question was closed without an answer", blocked | did not run |
| `accept`, `approve: true`, client does not declare form support | the form was still delivered; allowed | ran once |
| `accept`, `approve: true`, thread policy `never` | **no form reached the client**; blocked as declined | did not run |

The last row matters for anybody driving Codex non-interactively: with `approvalPolicy: never` Codex
refuses the hook's question itself, so every unlisted call is blocked, whoever is on the other end.
That fails closed, and it explains why `decide` (named `mcp__veritas_engine__decide` by Codex, not in
the list) cannot be called in `codex exec`. The form's text names the command, the reason and the
session id, and the approval covers only that call.

Not measured: the interactive TUI with a person, other versions, macOS and Windows, concurrent
approvals, `apply_patch` and MCP calls under this client. One run per case gives no estimate of
variation; the model also did what it was asked in every case, so nothing here says what it does when
the call is refused beyond reporting it.

