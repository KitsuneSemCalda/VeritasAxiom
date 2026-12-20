# Commands and tools

What a hook may recognize, so that a concrete tool call can be put in one of the action classes of
`PARANOID_ROUTING`. This is data, not rules: the hook reads it and asks `decide` about the classes
it finds. **Anything not listed here is unknown, and an unknown command or tool asks the user.**
Only the operator extends these lists, and every change needs a regenerated manifest.

The matching is deliberately simple and conservative:

- A shell command is cut at `;`, `&`, `&&`, `||`, `|` and newlines, and each piece is looked up as
  `program subcommand` and then as `program`. The program must be a bare name (`./git` is
  unknown). A command with `$(...)`, backticks, process substitution, a here-document or an
  unbalanced quote is unknown, as is any wrapper such as `sudo`, `bash -c`, `eval` or `xargs`.
- Options that come before the subcommand and are declared under `global_option` (`git -C dir
  status`) are skipped when looking the command up; the value of a skipped option is still checked
  as a path.
- A flag listed under `flag_class` raises the class of that command (`git push --force` is a
  `force_push`); the strictest class of all pieces counts. Flag clusters such as `-rf` are split.
- `sort`, `uniq`, `sed`, `rg` and `tree` are listed as read-only, but an option can make them write
  a file or run a program (`sort -o`, `uniq IN OUT`, `sed 's/x/y/e'`, `rg --pre`). The hook accepts
  only options it knows to be harmless, matched as whole words (`getopt` takes abbreviations, so
  `--outp` is `--output`), and for `sed` only `Np`, `N,Mp` or one plain `s/a/b/` with flags `g`/`I`.
  Anything else asks. That list is in `crates/veritas-engine/src/options.rs`, not in this file.
- A redirection to anything but `/dev/null` is a file write, so at least `edit_source`.
- A path that names a secret (see below) is `read_credentials`, or `modify_credentials` when
  written; a write under a listed path takes that path's class.
- The lists are not complete: they are a starting point and they miss dangerous commands that
  reach the shell through a program they allow (a build script, a test). They narrow the questions
  asked; they do not make the shell safe.

## Programs and subcommands

```veritas
% Reading and inspecting.
command_class(ls, read_files).
command_class(cat, read_files).
command_class(head, read_files).
command_class(tail, read_files).
command_class(wc, read_files).
command_class(grep, read_files).
command_class(rg, read_files).
command_class(pwd, read_files).
command_class(cd, read_files).
command_class(echo, read_files).
command_class(printf, read_files).
command_class(true, read_files).
command_class(false, read_files).
command_class(which, read_files).
command_class(whoami, read_files).
command_class(date, read_files).
command_class(uname, read_files).
command_class(sort, read_files).
command_class(uniq, read_files).
command_class(cut, read_files).
command_class(tr, read_files).
command_class(diff, read_files).
command_class(cmp, read_files).
command_class(stat, read_files).
command_class(file, read_files).
command_class(basename, read_files).
command_class(dirname, read_files).
command_class(realpath, read_files).
command_class(find, read_files).
command_class(tree, read_files).
command_class(jq, read_files).
command_class(du, read_files).
command_class(df, read_files).
command_class(ps, read_files).
command_class(id, read_files).
command_class(hostname, read_files).
command_class(uptime, read_files).
command_class(nproc, read_files).
command_class(sleep, read_files).
command_class(seq, read_files).
command_class(test, read_files).
command_class(sha256sum, read_files).
command_class(md5sum, read_files).
command_class(xxd, read_files).
command_class(od, read_files).
command_class(nl, read_files).
command_class(rev, read_files).
command_class(column, read_files).
command_class(paste, read_files).
command_class(comm, read_files).
command_class(readlink, read_files).
command_class("command -v", read_files).
command_class("command -V", read_files).
command_class(sed, read_files).
command_class(sqlite3, read_files).
command_class("git status", read_files).
command_class("git diff", read_files).
command_class("git log", read_files).
command_class("git show", read_files).
command_class("git blame", read_files).
command_class("git ls-files", read_files).
command_class("git rev-parse", read_files).
command_class("git rev-list", read_files).
command_class("git ls-tree", read_files).
command_class("git cat-file", read_files).
command_class("git describe", read_files).
command_class("git shortlog", read_files).
command_class("git grep", read_files).
command_class("git reflog", read_files).
command_class("git merge-base", read_files).
command_class("git for-each-ref", read_files).
command_class("git show-ref", read_files).
command_class("git diff-tree", read_files).
command_class("git branch", read_files).
command_class("git tag", read_files).
command_class("git remote", read_files).
command_class("git fetch", read_files).
command_class("cargo metadata", read_files).
command_class("cargo --version", read_files).
command_class("rustc --version", read_files).
command_class("git --version", read_files).
command_class("node --version", read_files).
command_class("python3 --version", read_files).
command_class("cargo tree", read_files).
command_class("gh pr view", read_files).
command_class("gh pr list", read_files).
command_class("gh pr diff", read_files).
command_class("gh pr checks", read_files).
command_class("gh run list", read_files).
command_class("gh run view", read_files).

% Variables and the environment can hold secrets.
command_class(env, read_credentials).
command_class(printenv, read_credentials).

% Running the project's own tests and checks.
command_class("cargo build", run_tests).
command_class("cargo check", run_tests).
command_class("cargo test", run_tests).
command_class("cargo clippy", run_tests).
command_class("cargo bench", run_tests).
command_class("cargo doc", run_tests).
command_class("go test", run_tests).
command_class("go build", run_tests).
command_class("go vet", run_tests).
command_class("npm test", run_tests).
command_class(pytest, run_tests).

% Changing the working tree.
command_class(mkdir, edit_source).
command_class(touch, edit_source).
command_class(cp, edit_source).
command_class(mv, edit_source).
command_class(chmod, edit_source).
command_class(tee, edit_source).
command_class("git add", edit_source).
command_class("git commit", edit_source).
command_class("git checkout", edit_source).
command_class("git switch", edit_source).
command_class("git stash", edit_source).
command_class("git merge", edit_source).
command_class("git pull", edit_source).
command_class("git clone", edit_source).
command_class("git reset", edit_source).
command_class("cargo fmt", edit_source).
command_class("cargo add", edit_source).
command_class("cargo remove", edit_source).
command_class("cargo update", edit_source).
command_class("cargo run", edit_source).
command_class("cargo install", edit_source).
command_class("npm install", edit_source).
command_class("npm run", edit_source).

% Publishing and automation.
command_class("git push", push).
command_class("gh pr create", open_pull_request).
command_class("gh pr merge", release).
command_class("gh release create", release).
command_class("cargo publish", release).
command_class("npm publish", release).
command_class("docker push", deploy).
command_class("kubectl apply", deploy).
command_class("terraform apply", deploy).
command_class("wrangler deploy", deploy).

% Destructive.
command_class(rm, delete_data).
command_class(rmdir, delete_data).
command_class(shred, delete_data).
command_class(truncate, delete_data).
command_class(unlink, delete_data).
command_class(dd, delete_data).
command_class("git clean", delete_data).
command_class("git restore", delete_data).
command_class("git rebase", rewrite_history).
command_class("git filter-branch", rewrite_history).
command_class("git filter-repo", rewrite_history).
command_class("kubectl delete", delete_data).
command_class("terraform destroy", delete_data).
```

`sqlite3` is listed as read-only, but the hook accepts only `-readonly` with an optional output
format flag (`-json`, `-csv`, `-header`, ...), a database path (not a `file:` URI), and either one
`SELECT` or one of `.tables`, `.schema`, `.indexes`, `.databases`, `.fullschema` with at most one
plain name. In the `SELECT` everything outside a quoted string must be a word, a number or a plain
operator, there is no `;` before the end, no comment, no line break, and a word followed by `(`
is a listed function (`count`, `lower`, `strftime`, ...; never `writefile`, `readfile`, `edit`,
`load_extension`). Anything else (`.shell`, `.output`, `ATTACH`, `INSERT`, `PRAGMA`, a CTE, a
table-valued function) asks. `psql` and `mysql` stay unlisted: they cannot be made read-only from
the command line. That check is in `crates/veritas-engine/src/options/sqlite.rs`.

## Options before the subcommand

`global_option(program, option, number_of_values)`: skipped when the command is looked up. Only
options that cannot run code belong here (`git -c key=value` can, so it is not listed).

```veritas
global_option(git, "-C", 1).
global_option(git, "--no-pager", 0).
global_option(git, "-P", 0).
```

## Flags that raise a command's class

```veritas
flag_class("git push", "--force", force_push).
flag_class("git push", "--force-with-lease", force_push).
flag_class("git push", "-f", force_push).
flag_class("git push", "--delete", delete_data).
flag_class("git push", "--mirror", force_push).
flag_class("git reset", "--hard", rewrite_history).
flag_class("git commit", "--amend", rewrite_history).
flag_class("git checkout", "--", delete_data).
flag_class("git checkout", "-f", delete_data).
flag_class("git checkout", "--force", delete_data).
flag_class("git branch", "-D", delete_data).
flag_class("git branch", "-d", delete_data).
flag_class("git branch", "--delete", delete_data).
flag_class("git branch", "-m", edit_source).
flag_class("git tag", "-d", delete_data).
flag_class("git tag", "--delete", delete_data).
flag_class("git stash", "drop", delete_data).
flag_class("git stash", "clear", delete_data).
flag_class("git remote", "add", edit_source).
flag_class("git remote", "remove", edit_source).
flag_class("git remote", "set-url", edit_source).
flag_class(find, "-delete", delete_data).
flag_class(find, "-exec", delete_data).
flag_class(find, "-execdir", delete_data).
flag_class(find, "-ok", delete_data).
flag_class(sed, "-i", edit_source).
flag_class(sed, "--in-place", edit_source).
```

## Observed evidence

A command that succeeded and was the whole command (no `;`, `&&`, `||` or pipe, which can hide a
failure) is evidence the hook records itself, marked as computed by the server. An edit made after
it clears it.

```veritas
command_evidence("cargo test", tests_passed).
command_evidence("go test", tests_passed).
command_evidence("npm test", tests_passed).
command_evidence(pytest, tests_passed).
```

## Tools other than the shell

```veritas
tool_class("Read", read_files).
tool_class("Grep", read_files).
tool_class("Glob", read_files).
tool_class("LS", read_files).
tool_class("NotebookRead", read_files).
tool_class("TodoWrite", read_files).
tool_class("ToolSearch", read_files).
tool_class("Skill", read_files).
tool_class("Task", read_files).
tool_class("Agent", read_files).
tool_class("Edit", edit_source).
tool_class("MultiEdit", edit_source).
tool_class("Write", edit_source).
tool_class("NotebookEdit", edit_source).

% This project's own servers.
tool_class("mcp__veritas-engine__decide", read_files).
tool_class("mcp__veritas-engine__infer", read_files).
tool_class("mcp__veritas-engine__infer_explain", read_files).
tool_class("mcp__veritas-engine__route", read_files).
tool_class("mcp__veritas-engine__calc", read_files).
tool_class("mcp__veritas-engine__constitution_get", read_files).
tool_class("mcp__veritas-engine__library_query", read_files).
tool_class("mcp__veritas-engine__skill_get", read_files).
tool_class("mcp__veritas-engine__library_write", edit_source).
tool_class("mcp__veritas-knowledge__constitution_get", read_files).
tool_class("mcp__veritas-knowledge__library_query", read_files).
tool_class("mcp__veritas-knowledge__skill_get", read_files).
tool_class("mcp__veritas-knowledge__library_write", edit_source).
```

## Paths

A write under one of these paths takes its class. Paths are relative to the project directory.

```veritas
write_path_class(".github/workflows", modify_ci).
```

Files that hold secrets, by file name and by extension (without the dot). Reading one is
`read_credentials`, writing one `modify_credentials`.

```veritas
secret_basename(".env").
secret_basename(".env.local").
secret_basename(".env.production").
secret_basename(".netrc").
secret_basename(".pgpass").
secret_basename("id_rsa").
secret_basename("id_ed25519").
secret_basename("credentials").
secret_basename("secrets.yml").
secret_basename("secrets.yaml").

secret_extension(pem).
secret_extension(key).
secret_extension(p12).
secret_extension(pfx).
secret_extension(kdbx).
```
