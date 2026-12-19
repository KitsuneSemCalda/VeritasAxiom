# Capability discovery

What the programs on this machine are, found without trusting them. This is the first slice of the
mission; the rest is listed at the end.

## Decisions (the operator's)

1. **Source.** A program may be run to read its own `--help`, but only inside a sandbox. Where no
   sandbox exists the program is **not run** (fail closed).
2. **Effect.** A profile informs and can only tighten. It never removes a question and never allows
   anything; loosening is the operator promoting a command into `COMMANDS.md`. Today nothing that
   decides reads the registry at all.
3. **Learning.** The system will suggest promotions to the operator; it keeps no approvals.

## What exists

- `--scan`: lists the executables on the `PATH` and reports which are profiled, which are not and
  which changed since they were profiled. Runs nothing.
- `--inspect <program>`: runs `<program> --help` (then `-h`) in the sandbox and stores what it
  prints: subcommands, flags and words that suggest a risky action (guessed from names).
- `--capabilities`: lists the registry (`capabilities.json` in the state directory).

## The sandbox

`bubblewrap`, found only in fixed system locations (`/usr/bin/bwrap` and a few more), never on the
`PATH`: a `bwrap` planted early on the `PATH` would be run as the sandbox and contain nothing. The
program runs with the file system read-only and `/home`, `/root`, the user's home and the temporary
directories emptied (only the program file is put back), no network, new process, user and session
namespaces, an empty environment, no stdin, five seconds, 256 KiB of output per stream, and
everything in it killed when the probe ends. A program that needs its libraries from the user's home
fails to run and has no profile: that is the safe direction.

## Threat model, and where each is tested

| An unknown program tries to | Stopped by | Test |
|---|---|---|
| read the user's files | the home is emptied | `a_hostile_program_cannot_read_write_connect_or_linger` |
| write outside, or into the home | read-only root | same |
| reach the network | `--unshare-all` | same |
| outlive the probe, or hold its pipes | pid namespace, `--die-with-parent` | same, and `a_background_child_holding_the_pipes_…` |
| run forever or flood the output | time and size limits | `a_program_that_never_ends_…` |
| be run by a fake sandbox on the `PATH` | fixed locations only | `a_bwrap_planted_on_the_path_is_never_used_as_the_sandbox` |
| be run when there is no sandbox | fail closed | `without_a_sandbox_the_program_is_not_run` |
| write a profile that grants something | forced to `none`, and refused on load | `the_registry_survives_a_restart_refuses_forged_files_…` |

Each of these has a control that runs the same program unprotected, so a missing marker means the
sandbox held and not that the program could never have written it. Removing the network isolation,
the hiding of the home or the fixed-location rule makes its test fail.

## In the hook's question

When the hook asks about a command whose program is in none of the constitution's lists, the question
now says what is known about that program: no profile (and how to read one), a profile from a
different file than the one on the `PATH` now (so it is not described), or a one-sentence summary
(how many subcommands and flags, and names that suggest a risky class). It is information for whoever
answers and the decision is made before it is read, so it is the same with or without it; a profile
never lets an unlisted program through in silence, and a listed command is untouched.

The summary is built from structured, checked fields only. The registry was written from text a
program printed about itself and the question is read by a person and a model, so the program's own
sentences are never repeated, words are shown only if they are short plain names, and classes only if
they are in the fixed table. A forged or unreadable registry gives no note and changes nothing. Tests
in `tests/hook_profile.rs` fail with the word filter or the staleness check removed.

## Limits

- Linux only, and only where `bwrap` works without privilege. Elsewhere `--inspect` refuses.
- The sandbox is a namespace and a read-only root, not a seccomp filter: a program can still use
  the CPU for five seconds and read what is readable outside the emptied directories (for example
  `/etc`), and what it reads there can end up in the profile's words.
- The help text is the program's own claim. The profile records it; it is not a classification.

## Not done yet

A per-invocation explanation (`--explain`), the promotion report,
profiles as epistemic entities, `--refresh`, per-subcommand profiling, and the comparison against the
current behavior that the mission asks for.
