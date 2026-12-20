# ai-jail

[ai-jail](https://github.com/akitaonrails/ai-jail) runs an agent in a bubblewrap sandbox (Landlock,
seccomp and resource limits on top). It is a second layer under the hook: the hook decides whether
a command may run; the sandbox decides what the process can touch if the hook is bypassed, absent
or wrong. VeritasAxiom does not depend on it. Nothing that decides reads it.

## Use

```bash
scripts/jail.sh claude      # or codex, bash, ...
```

The wrapper mounts `constitution/` read-only, masks `*.pem`, `.env` and `.env.*`, and passes
`--no-save-config` so a session leaves nothing in `~/.config/ai-jail`. The rest of the work tree
stays writable. Network, Docker, credentials and the host home stay at ai-jail's defaults (off).

The operator's manifest directory (`dirname "$VERITAS_MANIFEST"`, default `~/.config/veritas`) is
outside the work tree. The engine and the hook must read it, so the wrapper mounts it read-only:
the agent can read the trust root but not forge it. Denying it instead would make the engine
refuse to start inside the jail.

## Starting the MCP server inside the jail

`.mcp.json` starts `veritas-engine` as a child of the client. When the client itself runs under
`scripts/jail.sh`, the server inherits the jail: it reads `constitution/` and the manifest, writes
only the library and the state directory, and has no network. Export `VERITAS_CONSTITUTION` and
`VERITAS_MANIFEST` before launching, and keep the state directory inside a path the jail can write
(the work tree, or an extra `--rw-map` you pass to the script).

```bash
export VERITAS_CONSTITUTION="$PWD/constitution" VERITAS_MANIFEST="$HOME/.config/veritas/MANIFEST.sha256"
scripts/jail.sh claude
```

## Why not a committed `.ai-jail`

Measured with ai-jail 3.5.0. A repository `.ai-jail` is treated as untrusted: ai-jail imports it
into the user's own config, **deletes the file**, and keeps only restrictions (`mask`,
`deny_paths`, network off). A read-only `map` in it is dropped, and a write to
`constitution/PRINCIPLES.md` succeeded. Mounts are honoured only from command-line flags, so the
policy lives in `scripts/jail.sh`. The `.gitignore` entry for `.ai-jail` stays: it is that import
marker.

## Relation to the capability sandbox

`--inspect` runs unknown programs in its own `bwrap` call, found only in fixed system paths, and
fails closed (see [capability-discovery.md](capability-discovery.md)). ai-jail is not used for
that: it looks up its backend differently and is a convenience for the agent, not part of the
trusted base.

## Tests

`crates/veritas-engine/tests/jail.rs` runs `scripts/jail.sh` and checks that append, create and
delete under `constitution/` and a write to the manifest are refused, the manifest stays readable, and the work tree stays writable. It returns early
where `ai-jail` or unprivileged `bwrap` is missing. Do not run a variant of it with the `--map`
removed against the real tree: delete would succeed.

## Limits

- Linux with bubblewrap, or macOS. Not tested on macOS or Windows.
- It constrains the process, not the library: `library_write` still goes through the server.
- Not a defense against a host-level attacker; ai-jail's own threat model applies.
