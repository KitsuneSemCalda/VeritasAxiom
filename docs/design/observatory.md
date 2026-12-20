# Epistemic Observatory

A read-only view of what the system knows and decided, for the operator. It is built in slices; this
page says what each one is and where its limits are.

## Decisions (the operator's)

1. **Delivery.** A local, read-only server, not a static file. Its defenses are listed below.
2. **Content.** What is on disk already, plus a record of the decisions the hook and `decide` make.

## Slice 1: the record of decisions

`decisions.jsonl` in the state directory keeps one line per decision: when, the first eight hex
digits of a hash of the session id, the tool, the shape of each command, the action classes, the
outcome of each class, and the checks that were owed. It is written by the hook for every tool call
(including the ones that pass in silence) and by the `decide` tool.

What it never keeps: the arguments or values of a command, a path, the text of a request, the
working directory, the session id. A command is recorded as its list entry (`git push`) or, for a
program the lists do not cover, as the shape the promotion report uses (`tool --flag`). A test puts
a secret in every position and checks that it is not in the file; the session id, the cwd and a URL
are checked the same way.

- It is for the operator. Nothing reads it to decide, and a damaged, oversize or unwritable record
  changes no answer (a test makes the state directory a file and compares the hook's decision).
- `--explain` records nothing.
- Bounded: at 2 MiB the oldest lines are dropped, down to 1 MiB, cutting at a line. Only the size is
  looked at on each write.
- Read: the newest lines, lines that do not parse are skipped, and a file over 8 MiB reads as empty.
- The state directory is protected against writes by agents (the hook's protected paths), so the
  record is the hook's and the server's, not the agent's.

Limit: the hook records the decision it made, not the answer the person gave. Whether a question was
approved is not known to the system, and the record does not pretend otherwise.
