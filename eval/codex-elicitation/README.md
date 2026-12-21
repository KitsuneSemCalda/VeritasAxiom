# Codex MCP elicitation experiment

This is an isolated prototype, **not an installable guard**. Do not use it to
protect real operations. Codex may proceed when an MCP hook fails, is unavailable,
times out, or is not trusted. It does not intercept every tool path. The server
handles one request at a time and has not been validated against concurrent
requests. Do not replace the existing hooks with it.

The prototype invokes the real engine's pre-tool hook as a subprocess. An `ask`
becomes an MCP form elicitation; only `action: accept` with `approve: true` lets
the pending call continue. A `deny` is retained. Invalid engine output and failed
or rejected elicitations produce a denial when the server can return a response.
The form displays the tool input, which may contain secrets: use synthetic inputs.

Run the protocol tests with:

```sh
python3 -m unittest discover -s eval/codex-elicitation -p 'test_*.py' -v
```

For an isolated Codex test, register this server in a temporary `CODEX_HOME`
and start it as `python3 /absolute/path/server.py -- /absolute/path/veritas-engine
--constitution /temporary/copy --manifest /temporary/MANIFEST.sha256 --no-state
--hook pre-tool-use`. Register an MCP `PreToolUse` hook for its `check` tool,
passing `payload` with the event's `tool_name`, `tool_input`, `cwd`, and
`session_id` via the documented template substitutions. The configuration must
be trusted in that temporary home; do not copy credentials into the repository.

The prototype was exercised with Codex 0.175.0 and an app-server test client which supplied
approval and decline responses. The subsequent Rust integration and its limits are documented in
`docs/maturity/codex-check.md`.

Acceptance requires observed results on the intended Codex version and UI:
approve, decline, cancel, missing UI/server, timeout, mismatched or concurrent
calls, and an existing `deny`, across Bash, apply_patch and MCP. Confirm no call
executes before approval and that approval covers only the pending input. The
client and server may need a different design before any production use.
