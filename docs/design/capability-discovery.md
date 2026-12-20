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

## The promotion report

`--promotions` lists the command shapes the hook asked about at least three times, most asked first.
It is the third decision: the system suggests, the operator edits `constitution/COMMANDS.md`, and
nothing becomes a rule on its own. Nothing that decides reads it.

- **What is counted.** Each time the hook asks about a program the lists do not cover, the shape of
  that invocation: the program, a subcommand its profile lists, and flag names. A command line
  carries secrets (`--token=...`, `-pPASSWORD`, a path, a key), so arguments and flag values are
  never recorded, a short option with letters after it is dropped (it may be a value glued on), and
  a positional word is kept only if the profile lists it as a subcommand. `tests/promotions.rs`
  checks that a secret in every position never reaches the state directory.
- **What it means.** Questions asked, not approvals: the hook has no approval memory and cannot tell
  what was answered. A frequent shape is a candidate because it is frequent, not because it was
  judged safe.
- **Bounds.** 2000 shapes, eight flags a shape, 2 MiB. A damaged, oversize or forged book
  (`invocations.json`) reads as empty and never silences a question; a full book keeps counting the
  shapes it has.
- **Not suggested.** The report does not propose a class for a command. Choosing `read_files` or
  anything else is the judgment the operator keeps.

## `--explain <command line>`

Says why a shell command would be passed, asked about or denied, and does none of it: it runs
nothing, writes nothing to the state directory and counts nothing towards the promotion report. The
answer has the classes found, the rule's outcome for each, the checks owed, what is not in the
constitution's lists, what the registry knows about those programs and `the_hook_says`, which is
what the real hook says to the same command (it comes from the same code path, and a test compares
the two over twenty-one kinds of command, including the protected constitution paths).

It does not read a session's evidence, so a command that needs a test run reports what it owes,
not whether this session already did it. The command is judged from the directory `--explain` is
run in.

## `--refresh`

Reads again the profiles whose program changed since they were stored, so that the hook's note goes
back from "a profile from a different file" to a description. It reads a program again only if it
already has a profile: it never profiles a program nobody named (that stays `--inspect`), so a
program installed after the last scan is not run by it. Each one runs in the same sandbox, and
with none nothing is run and the command says so.

- A program no longer on the `PATH` is reported as `missing` and its profile is left alone.
- A changed program that cannot be read again (no help, a timeout) keeps its old profile, which
  stays marked as being of a different file; it is reported under `failed` with the reason.
- At most 25 programs per run; the rest are listed in `left_for_next_run`.
- A changed program is not a suspicious one: updates change files. The profile is replaced because
  it described a file that is no longer there, not because the change was judged.

## Profiles in the epistemic ledger

A profile enters the ledger as two entities, because only one of the two things was seen:

| Entity | Kind | What it says | Where it can get |
|---|---|---|---|
| `prof:<program>:<digest12>` | evidence | the file with this digest printed this text | `verified`, origin `observed`: the server read it itself |
| `cap:<program>` | claim | the program does what its help says | `supported` and no higher: nobody checked the behavior |

The help text is a fact about a file, not a statement about what the program does, so the claim
rests on the evidence and stops at `supported`; an agent's `step` to `verified` is refused like any
other, and only an operator's attestation could take it further. When the file on the `PATH` is no
longer the one that was profiled (changed, or gone) both become `stale`; a newer profile of the
program records new evidence, marks the older evidence stale and makes the claim current again.
Nothing that decides reads any of this.

Who writes: `--inspect` and `--refresh` take the registry into the ledger when `--epistemic <dir>` is
given and the ledger is free. A running server holds the ledger exclusively, so the CLI then stores
the profile in the registry, says `not updated` and why, and the server takes it from there with the
`profiles` operation of its `knowledge` tool. That operation carries no arguments: the server reads
its own state directory and its own `PATH`, so an agent cannot name what is recorded or what it
says. Names starting with `prof:` and `cap:` cannot be declared by an agent, as `obs:` and `calc:`
cannot. `--scan` still writes nothing. A name too long for an entity (over 30 characters) is
skipped, and the report says so.

## Limits

- Linux only, and only where `bwrap` works without privilege. Elsewhere `--inspect` refuses.
- The sandbox is a namespace and a read-only root, not a seccomp filter: a program can still use
  the CPU for five seconds and read what is readable outside the emptied directories (for example
  `/etc`), and what it reads there can end up in the profile's words.
- The help text is the program's own claim. The profile records it; it is not a classification.

## Not done yet

Per-subcommand profiling, and the comparison against the
current behavior that the mission asks for.
