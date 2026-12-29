# Codex app-server client

A small JSON-RPC client for `codex app-server`, used to answer the VeritasAxiom hook's approval form
by policy (accept, accept with `approve: false`, decline, cancel) and see what Codex does. It is a
measurement tool, not a guard.

Run `eval/trial/setup.sh` first (the operator's step: it makes the disposable home, the constitution
copy and its manifest, and links the account's `auth.json`). Then, with the model turns this costs on
that account in mind (one short turn per case):

```sh
python3 -I eval/codex-appserver/run.py <out.json> [case ...]
```

Cases: `accept`, `accept_false`, `decline`, `cancel`, `no_form`, `policy_never`. The script trusts the
hooks in the temporary home's `config.toml` only, and never reads or writes the real Codex
configuration. `<out.json>` holds the whole protocol log of the run: keep it out of the repository.
Results: `docs/maturity/codex-check.md`.
