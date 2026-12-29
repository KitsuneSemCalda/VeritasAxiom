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

`outcomes.jsonl` beside it keeps, for a call the harness named, an opaque correlation id, the tool and
whether the harness said the call succeeded, failed or said nothing usable; never the output, the
arguments, the session id or the call id (see `learn.md`, "Operational feedback").

Limit: the hook records the decision it made, not the answer the person gave. Whether a question was
approved is not known to the system, and the record does not pretend otherwise.

## Slice 2: the server

`veritas-engine --observatory [--port <n>]` prints one address, `http://127.0.0.1:<port>/t/<token>/`,
and serves until it is stopped. The token is 128 random bits, new on every run, printed to the
operator's terminal and nowhere else. It needs `--state` (decisions, registry, promotion counts) and,
for the ledger views, `--epistemic`. It reads the ledger without taking its lock, so it works while a
server holds it; it replays the whole file through the checks a server runs at start, so a chain that
does not hold, or a step today's constitution would not allow, is shown as an error and not hidden.
It writes nothing and creates nothing (a test compares both directories before and after).

Views: overview, entities (filter by label), the justification graph, the ledger with its origins,
the decisions (filter by outcome and session), program profiles and promotion candidates. An entity's
page shows what supports it and who made each link, with agent-declared support marked as such.

### What it defends, and where it is tested

| Threat | Answer | Test |
|---|---|---|
| a web page on another origin reading it (DNS rebinding) | only `127.0.0.1:<port>` and `localhost:<port>` as `Host`; the path needs the token | `a_wrong_token_a_wrong_host_...` |
| a cross-origin `fetch` | any `Origin`, or a `Sec-Fetch-Site` that is not `same-origin`/`none`, is refused; no CORS header is ever sent | same, and `nothing_for_a_foreign_origin` |
| a local process that does not know the token | the same refusal body for a wrong token, a wrong host and a bad request | same |
| changing anything | `GET` and `HEAD` only; nothing in a request reaches a write | `it_only_reads_...` |
| text an agent stored running in the page | every string is inserted with `textContent`; the policy allows scripts and styles from this origin only, none inline; a test fails if the page source gains `innerHTML`, `eval` or an inline handler | `every_answer_carries_the_policy_...`, `the_page_has_no_way_to_run_...` |
| a slow or idle client holding it up | 8 KiB head, five seconds in total (not per read), sixteen connections, the next one gets 503 | `a_connection_that_never_finishes_...`, `it_refuses_new_connections_...` |
| a huge ledger | lists are capped (2000 entities, 300 graph nodes, 1000 ledger rows, 2000 decisions) | |
| anything else | the router never panics and never answers without token and host (3000 generated cases each) | `observatory_props.rs` |

Each defense above was removed in turn and its test failed.

### Limits

- Loopback is not a boundary against the operator's own other processes if they learn the token (it
  is in the terminal output and in the browser history); stop the server when done.
- It is plain HTTP on loopback. There is no TLS, and none is needed on this path, but a browser
  extension that reads page content would see everything shown.
- The page shows what agents declared, including statements and justifications, as text. It does
  not judge them.
- The decisions show what the hook decided, not what the person answered.
- The view is of the files at the moment of each request; a ledger being written is read up to its
  last complete line.

## Slice 4: from an event to a decision and its reasons

**The activity log** (`veritas-knowledge`, `activity.rs`) has one file per workspace crate,
`<crate>.jsonl`. The servers and the hook write all of them, timing library calls at their own
boundary, so the pure crates have neither a file nor a clock. A line is: time, level, crate,
operation, duration, number of calls, outcome, code and an opaque id shared by every line of a
request. All but the numbers and the id are enums: there is no field that could hold a prompt, an
argument, a path, a session or a fact, and a line with anything else in it is not read back.

- The id is the decision's correlation id when the harness names the call, and otherwise a random one
  kept on the decision as `rid`. An outcome is never matched by `rid`.
- `veritas-docs` is only reached through other libraries: its lines carry the time of the call that
  contained it.
- Lines are written after the answer. A directory that is missing, a link, writable by everyone,
  locked for more than 100 ms or full costs the lines and one message on stderr that names no path.
- A file is rotated at 1 MiB and three old ones are kept: at most about 40 MiB for the ten crates.

**The explanation** (`explanations.jsonl` in the state directory) is written with each decision: the
constitution's version, the hints from the words, each action's risk, the rules in the proof, the
proof as a graph of predicates, the absences it assumes and the checks missing. No argument of a
fact and no source label is kept. A decision without one says so; it is never rebuilt from today's
rules. A proof that assumes an absence is shown as conditional: the checker accepted it, and only the
model that produced it confirmed the absence.

**Views.** *Timeline* (log lines and decisions together, by page, filtered by crate, operation, risk,
outcome and time), *Inventory* (crates, rules, skills, library entries, capabilities, learned reports,
with what cannot be seen named), *Health* (calls, endings and durations per crate and operation),
*Interventions* (required approvals, checks the agent can meet and questions asked only because the
lists do not cover a call, kept apart), *Replays* (cases of the test partition are counted and not
shown) and a page per decision. Pages after the first carry the time the first was read, so lines
written meanwhile do not shift them, and filters stay when a decision is opened and closed.

**In a real browser.** `scripts/observatory-browser.mjs` drives headless Chromium over every tab, the
way to a decision and back, and markup stored by an agent. It ends by putting the same markup in as
HTML on purpose and checking that the page's policy stops it. It is run by hand, not in CI.

Not here: what the person answered (the harness does not say), disagreements between reviewers (no
record has two), and the held-out answers, on purpose.

## Slice 3: what a decision consulted

Each entry of `decisions.jsonl` now has `consulted`: the names of ledger entities the decision was
handed or the question showed. Two kinds, both derived from what the system itself saw:

- `obs:<check>:<tree>`, the name the server's `observe` operation gives what the hooks saw (a passing
  test run on this working tree). It is named only when that evidence stood when the decision was
  made; once the tree changes the next decision no longer names it.
- `cap:<program>` and `prof:<program>:<digest>`, the profile of an unlisted program the hook's
  question mentioned. The decision was made before and does not read it, so this says what the
  person was shown, not what the rules used.

Nothing the agent sends adds a name (`decide`'s `facts` do not; a session the hooks never saw names
nothing), only entity-shaped names are kept, and at most 24. A name is only a name: the entity may
never have been recorded in the ledger (evidence from a session is a file until `observe` is run),
or may have gone. The page resolves each name against the ledger when it is read: a name that exists
is a button that opens the entity (with its history), a name that does not is shown as "not in the
ledger". An entity's page lists the decisions that consulted it. Older lines without the field read
as consulting nothing.

Not covered: the research a `decide` question relied on (`src:` entities) and facts from `infer`
(`knowledge:<entity>` premises) are not named here yet; and the ledger still has no times, so there
is no merged timeline, only this link.
