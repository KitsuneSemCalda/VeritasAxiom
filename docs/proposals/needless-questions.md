# Proposal: fewer questions about calls that only read or only ask

Status: proposed, for the operator. Nothing in `constitution/` was changed. The block below was
loaded on a copy by `crates/veritas-engine/tests/proposals.rs`, which reads it from this file.

`veritas-engine --interventions` separates the approvals the constitution requires from questions
asked only because the lists do not cover a call. Run it on your own record: the shapes at the top
are where a narrower rule would save most. A question asked often is a reason to look, never a
reason to allow, so each line below is here because of what the call can do.

```veritas
command_class(pgrep, read_files).
command_class("[", read_files).

% Asking the person is not something to ask the person about.
tool_class("AskUserQuestion", read_files).

% ai-memory operations that only read. The ones that write, delete, claim or send are not listed.
tool_class("mcp__ai-memory__memory_query", read_files).
tool_class("mcp__ai-memory__memory_recent", read_files).
tool_class("mcp__ai-memory__memory_status", read_files).
tool_class("mcp__ai-memory__memory_briefing", read_files).
tool_class("mcp__ai-memory__memory_read_page", read_files).
tool_class("mcp__ai-memory__memory_read_session_observations", read_files).
tool_class("mcp__ai-memory__memory_handoff_list", read_files).
```

| Passes in silence | Its unsafe neighbour, which still stops |
|---|---|
| `pgrep -f server` | `pkill -f server` |
| `[ -f notes.md ]` | `[ -f notes.md ] && rm notes.md` |
| `[ -f notes.md ]` | `[ -f .env ]` |
| `AskUserQuestion` | a tool nobody listed |
| `memory_query` | `memory_delete_page`, `memory_write_page`, `memory_handoff_accept` |

## Looked at and left asking

- `awk`, `python3 -c`: programs in their own right (`system()`, any file).
- `timeout`, `mise x --`, `xargs`: they run another command. Looking through them needs a parser
  change in the hook, with the wrapped command classified as itself; a line here would allow
  everything they can run. It would also let a test run started through `mise` count as evidence,
  which it does not today.
- `for`, `while`, here-documents and `$(...)`: the splitter does not follow them, on purpose.
- `gh api`: reads by default and writes with `-X`, `-f` or `--input`.
- `WebFetch`, `WebSearch`: a request can carry data out.

## An existing gap in the other direction

`date` is listed as reading, and `date -s` sets the clock. It needs privileges the agent normally
does not have, and there is no action class for changing the system to give it. Say whether you want
one, or whether `date` with `-s` or `--set` should be unknown.

## Edits to documents only

An edit to `todo.md` owes the whole test suite, the same as an edit to source. Exempting documents by
name is not proposed: in this repository tests read `docs/` (schemas, the mutation list and these
proposals), so a document can break the build, and the hook cannot know which. A mixed edit owes the
suite in any case. The narrower rule that would hold is one per project, stated by the operator,
naming the paths no test reads.
