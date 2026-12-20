# Compatibility with ai-memory

Measured on 2026-12-19 with ai-memory 2.3.0 and the engine installed at that time (12:31, which
predates the capability work). The ai-memory hook scripts were run from `~/.local/share/ai-memory/hooks/claude-code`
with `HOME` and its data directory in a temporary directory and `AI_MEMORY_HOOK_URL` pointing at a
receiver of mine, so the real daemon and its data were not touched. The Veritas hooks ran with the
real constitution and manifest (read only) and a temporary state directory. It was not run inside a
new Claude Code session: how Claude Code merges the two answers is inferred from their output.

In this project the Veritas hooks are in `.claude/settings.local.json` and the ai-memory hooks in
`~/.claude/settings.json`, so both run on every event.

## What holds

| Question | Result |
|---|---|
| Can ai-memory override or cancel a Veritas decision? | No. All its hooks print `{}`; only SessionStart may add context. No `permissionDecision`, no `decision`, no `continue`. |
| Do both read the same payload? | Yes, each gets its own copy on stdin; 12 parallel runs of both gave one distinct output. |
| Does ai-memory see what Veritas asked about? | Yes: its `pre-tool-use` fires before the decision, so the attempted `git push --force` is recorded. |
| Cost | ai-memory 42 ms median with its daemon up, 74 ms with it down, 272 ms with it slow (`curl --max-time 0.2`); Veritas 16 ms. They run side by side. |
| Veritas `Stop` block | The first `Stop` is blocked and the one with `stop_hook_active` passes: no loop. ai-memory records each attempt, so a blocked stop appears twice. |
| Prompt routing | Veritas adds `additionalContext` on `UserPromptSubmit`; ai-memory adds nothing there. |

## What did not fit, and what was done

1. **Every ai-memory MCP tool asked,** even the reading ones (`memory_query`, `memory_recent`,
   `memory_status`), because the constitution lists no `mcp__ai-memory__*` tool. So did
   `mcp__veritas-engine__knowledge`. **Not changed: the constitution is the operator's.** The lines to
   add under "Tools other than the shell" in `constitution/COMMANDS.md` (then regenerate the manifest):

   ```
   tool_class("mcp__ai-memory__memory_query", read_files).
   tool_class("mcp__ai-memory__memory_recent", read_files).
   tool_class("mcp__ai-memory__memory_status", read_files).
   tool_class("mcp__ai-memory__memory_briefing", read_files).
   tool_class("mcp__ai-memory__memory_explore", read_files).
   tool_class("mcp__ai-memory__memory_read_page", read_files).
   tool_class("mcp__ai-memory__memory_handoff_list", read_files).
   tool_class("mcp__ai-memory__memory_message_list", read_files).
   tool_class("mcp__veritas-engine__knowledge", edit_source).
   ```

   The ai-memory tools that write (`memory_write_page`, `memory_handoff_begin`, `memory_message_send`,
   `memory_delete_page`, `memory_install_self_routing`) keep asking, which is the point of leaving them out.

2. **The guard could be rewritten without a question.** Writing the settings that name the hooks,
   another tool's hook scripts, the installed engine or the manifest's directory passed in silence;
   an agent could have turned the guard off, or replaced it. **Fixed in code (the operator chose
   "ask"):** a write to any of these now asks, with the class `modify_guard`, which the constitution
   does not declare (an unknown action goes to a person; an operator may declare it to decide
   otherwise, for example `deny`). Covered: `.claude/settings.json`, `.claude/settings.local.json`,
   `.codex/hooks.json` and `.codex/config.toml` in any directory; `~/.claude/hooks`; the
   ai-memory `hooks` directory (by its own data-directory rules); the running engine and
   `~/.local/bin` and `~/.cargo/bin` copies of it; the directory the manifest is in. Every spelling
   of the path (relative, `..`, a symlink, `cd dir && write`), every writer (`>`, `>>`, `tee`, `cp`,
   `mv`, `sed -i`, `rm`) and the `Edit`, `Write` and `MultiEdit` tools are covered, and reading and
   writing next to them is not. `tests/hook_guard.rs`; each part was removed in turn and failed.
   The constitution itself is still `deny`, not `ask`.

3. **The installed engine was older than the work.** `~/.local/bin/veritas-engine` did not know
   `--explain`. Reinstalling is the operator's step (see the report).

## Observed, not a conflict

With its daemon down, the ai-memory hook writes the raw payload to `hook-spool/*.json` (mode 0600).
A secret in a command line is then on disk in plain text until the daemon returns and drains it. That
is ai-memory's design, and its server-side sanitizing was not tested here.
