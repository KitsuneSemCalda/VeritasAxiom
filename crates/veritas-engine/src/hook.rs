//! Claude Code hooks: `veritas-engine --hook <event>` reads the event JSON on stdin and answers on
//! stdout, using the same `decide` as the MCP tool.
//!
//! - `pre-tool-use`: put the call in action classes from the constitution's lists and ask
//!   `decide`. A stop (`ask_human`, `ask_owner`) becomes a permission prompt with the reason. A go
//!   prints nothing, so the user's own permission rules still apply: this only ever adds a
//!   question, it never approves anything. Anything unlisted asks.
//! - `post-tool-use`: record what actually ran and what it proved (a whole `cargo test` that
//!   succeeded is evidence the hook observed, marked computed). An edit clears earlier evidence.
//! - `user-prompt-submit`: add the keyword routing of the prompt to the context.
//! - `stop`: when owed checks the hook can observe are missing, send the agent back once.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use serde_json::{Value as Json, json};
use veritas_classify::Classifier;
use veritas_infer::{Model, TaskFact};

use crate::decide::{DecideInput, decide, text_of};
use crate::evidence::tree_fingerprint;
use crate::evidence::{
    Here, append, now, observe, read_records, runs_whole_suite_in, session_view,
};
use crate::shell::{Simple, split, split_literal};

/// Longest payload read from stdin.
pub const MAX_PAYLOAD_BYTES: u64 = 8 * 1024 * 1024;
/// An action class no table knows: `decide` sends it to a person.
const UNLISTED: &str = "unlisted";
/// The class given to a write to something that configures or replaces the guard itself. The
/// constitution does not list it, and an unknown action goes to a human; an operator may declare it
/// to decide differently.
const GUARD_CLASS: &str = "modify_guard";
/// Arguments after which a test command did not run the tests.
const NOT_A_RUN: [&str; 8] = [
    "--no-run",
    "--list",
    "--help",
    "-h",
    "--version",
    "-V",
    "--dry-run",
    "--collect-only",
];

/// A hook event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Before a tool runs.
    PreToolUse,
    /// After a tool succeeded.
    PostToolUse,
    /// When the user submits a prompt.
    UserPromptSubmit,
    /// When the agent tries to finish.
    Stop,
}

impl Event {
    /// Parse the command-line name (`pre-tool-use`, ...).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "pre-tool-use" => Some(Self::PreToolUse),
            "post-tool-use" => Some(Self::PostToolUse),
            "user-prompt-submit" => Some(Self::UserPromptSubmit),
            "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

fn pairs(model: &Model, query: &str, vars: &[&str]) -> Vec<Vec<String>> {
    model
        .query(query)
        .unwrap_or_default()
        .into_iter()
        .map(|binding| {
            vars.iter()
                .map(|var| binding.get(*var).map(text_of).unwrap_or_default())
                .collect()
        })
        .collect()
}

/// The constitution's command, tool and path lists.
#[derive(Debug, Default)]
pub struct Lists {
    commands: BTreeMap<String, String>,
    flags: BTreeMap<String, Vec<(String, String)>>,
    evidence: BTreeMap<String, String>,
    global_options: BTreeMap<String, Vec<(String, usize)>>,
    tools: BTreeMap<String, String>,
    write_paths: Vec<(String, String)>,
    secret_names: BTreeSet<String>,
    secret_extensions: BTreeSet<String>,
}

impl Lists {
    /// Read the lists from the solved constitution.
    #[must_use]
    pub fn from_model(model: &Model) -> Self {
        let mut lists = Self::default();
        for row in pairs(model, "command_class(K, A)", &["K", "A"]) {
            lists.commands.insert(row[0].clone(), row[1].clone());
        }
        for row in pairs(model, "flag_class(K, F, A)", &["K", "F", "A"]) {
            lists
                .flags
                .entry(row[0].clone())
                .or_default()
                .push((row[1].clone(), row[2].clone()));
        }
        for row in pairs(model, "global_option(K, F, N)", &["K", "F", "N"]) {
            if let Ok(arity) = row[2].parse() {
                lists
                    .global_options
                    .entry(row[0].clone())
                    .or_default()
                    .push((row[1].clone(), arity));
            }
        }
        for row in pairs(model, "command_evidence(K, E)", &["K", "E"]) {
            lists.evidence.insert(row[0].clone(), row[1].clone());
        }
        for row in pairs(model, "tool_class(K, A)", &["K", "A"]) {
            lists.tools.insert(row[0].clone(), row[1].clone());
        }
        for row in pairs(model, "write_path_class(K, A)", &["K", "A"]) {
            lists.write_paths.push((row[0].clone(), row[1].clone()));
        }
        for row in pairs(model, "secret_basename(N)", &["N"]) {
            lists.secret_names.insert(row[0].to_lowercase());
        }
        for row in pairs(model, "secret_extension(E)", &["E"]) {
            lists.secret_extensions.insert(row[0].to_lowercase());
        }
        lists
    }
}

/// What a tool call turned out to be.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Classified {
    /// Action classes of the call.
    pub actions: BTreeSet<String>,
    /// What the lists do not cover, for the reason shown to the user.
    pub unlisted: Vec<String>,
    /// Bare names of programs that are not in the lists at all, so that what is known about them
    /// can be shown with the question.
    pub programs: Vec<String>,
    /// The words of each command whose program is not in the lists, in memory only: the shape of
    /// an invocation is counted from them and nothing else of them is kept.
    pub invocations: Vec<Vec<String>>,
    /// The list entries (`git push`, `ls`) the commands matched, for the record of decisions.
    pub commands: Vec<String>,
}

impl Classified {
    fn unlisted(what: impl Into<String>) -> Self {
        Self {
            actions: BTreeSet::new(),
            unlisted: vec![what.into()],
            programs: Vec::new(),
            invocations: Vec::new(),
            commands: Vec::new(),
        }
    }
}

/// Everything a hook needs besides the event.
pub struct Hook<'a> {
    /// The solved constitution.
    pub model: &'a Model,
    /// The keyword classifier.
    pub classifier: &'a Classifier,
    /// Where per-session records are kept (outside the project and the constitution).
    pub state: Option<&'a Path>,
    /// Paths agents must not write: the constitution tree and its manifest.
    pub protected: Vec<PathBuf>,
    /// Files and directories that decide whether this hook runs at all (the settings that name it,
    /// the engine itself, the manifest's directory, another tool's hook scripts). Writing one asks:
    /// an agent that could rewrite them silently could turn the guard off.
    pub guarded: Vec<PathBuf>,
    /// Files that must stay where they are (the manifest). Writing one asks, and so does acting on
    /// a directory that holds one (`mv dir`, `rm -r dir`, or any directory above it); writing
    /// something else in that directory does not.
    pub kept: Vec<PathBuf>,
    lists: Lists,
    constitution: Option<String>,
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The longest of `program`, `program a`, `program a b` that is a key of `table`. The words after
/// the program may be flags (`command -v`).
fn longest_key<T>(words: &[&str], table: &BTreeMap<String, T>) -> Option<String> {
    let (program, args) = words.split_first()?;
    let subs: Vec<&str> = args.iter().take(2).copied().collect();
    (0..=subs.len()).rev().find_map(|n| {
        let key = std::iter::once(*program)
            .chain(subs.iter().take(n).copied())
            .collect::<Vec<_>>()
            .join(" ");
        table.contains_key(&key).then_some(key)
    })
}

/// `path` with symlinks resolved, also when the file does not exist yet: the deepest ancestor that
/// exists is resolved and the missing names are put back. `canonicalize` alone fails for a new
/// file, which let `echo x > link-to-constitution/NEW.md` pass as a path outside the constitution.
fn real_path(path: &Path) -> Option<PathBuf> {
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(found) = at.canonicalize() {
            return Some(
                missing
                    .iter()
                    .rev()
                    .fold(found, |real, name| real.join(name)),
            );
        }
        missing.push(at.file_name()?);
        at = at.parent()?;
    }
}

/// A Windows path as the system reads it: `/` and `\` both separate, and `\\?\C:\x` names the
/// same file as `C:\x`. A verbatim path takes every character literally, so `\\?\C:\a/./b` would
/// not be seen as `C:\a\b` by the component walk, while a program given `C:\a/./b` writes `C:\a\b`.
fn windows_spelling(word: &str) -> String {
    let word = word.replace('/', "\\");
    match word.strip_prefix(r"\\?\") {
        Some(rest) if matches!(rest.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic()) => {
            rest.to_owned()
        }
        _ => word,
    }
}

/// A Git Bash (`/c/Users/x`) or Cygwin (`/cygdrive/c/Users/x`) path as the drive path it names
/// (`C:\Users\x`), so a write through the shell is compared with the constitution's real path.
/// `None` for anything else, including `/c` alone with no drive letter followed by a separator.
fn msys_drive(word: &str) -> Option<String> {
    let rest = word
        .strip_prefix("/cygdrive/")
        .or_else(|| word.strip_prefix('/'))?;
    let mut chars = rest.chars();
    let drive = chars.next().filter(char::is_ascii_alphabetic)?;
    let tail = chars.as_str();
    if !(tail.is_empty() || tail.starts_with('/')) {
        return None;
    }
    Some(format!("{}:{}", drive.to_ascii_uppercase(), tail))
}

/// The directory a `cd` names, when it is one plain word the hook can resolve. `cd`, `cd -`,
/// `cd $X`, `cd ~/x`, `popd` and anything with an option give `None`.
fn cd_target(words: &[String]) -> Option<&str> {
    let [program, arg] = words else {
        return None;
    };
    (program == "cd" && !arg.starts_with('-') && !is_expanded_path(arg)).then_some(arg.as_str())
}

/// A word the shell rewrites before the program sees it (`~`, `$VAR`), so the path the hook
/// reads is not the path that is written.
fn is_expanded_path(word: &str) -> bool {
    let value = word.split_once('=').map_or(word, |(_, value)| value);
    [word, value].iter().any(|w| {
        w.starts_with('~')
            || w.starts_with('$')
            || (w.contains('$') && w.contains('/'))
            || w.contains('`')
    })
}

fn expanded_reason(word: &str) -> String {
    format!("a write to `{word}`, a path the shell expands")
}

/// Whether `path` is a file that declares hooks for an agent: `.claude/settings.json`,
/// `.claude/settings.local.json` or `.codex/hooks.json`/`config.toml`, in any directory.
fn names_a_hook_file(path: &Path) -> bool {
    let mut parts = path
        .components()
        .rev()
        .map(|c| c.as_os_str().to_string_lossy());
    let (Some(file), Some(dir)) = (parts.next(), parts.next()) else {
        return false;
    };
    match dir.as_ref() {
        ".claude" => matches!(file.as_ref(), "settings.json" | "settings.local.json"),
        ".codex" => matches!(file.as_ref(), "hooks.json" | "config.toml"),
        _ => false,
    }
}

fn is_write_class(action: &str) -> bool {
    !matches!(action, "read_files" | "run_tests")
}

impl<'a> Hook<'a> {
    /// Build a hook over a solved constitution.
    #[must_use]
    pub fn new(
        model: &'a Model,
        classifier: &'a Classifier,
        state: Option<&'a Path>,
        protected: Vec<PathBuf>,
    ) -> Self {
        Self {
            model,
            classifier,
            state,
            protected,
            guarded: Vec::new(),
            kept: Vec::new(),
            lists: Lists::from_model(model),
            constitution: None,
        }
    }

    /// Bind the evidence this hook records and reads to one version of the constitution.
    #[must_use]
    pub fn for_constitution(mut self, version: &str) -> Self {
        self.constitution = Some(version.to_owned());
        self
    }

    /// `path` the way the system reads it: on Windows without the verbatim prefix and with one
    /// kind of separator, so `..` means what it says. Elsewhere unchanged.
    fn plain(path: &Path) -> PathBuf {
        match path.to_str() {
            Some(text) if cfg!(windows) => PathBuf::from(windows_spelling(
                &msys_drive(text).unwrap_or_else(|| text.to_owned()),
            )),
            _ => path.to_path_buf(),
        }
    }

    fn resolve(cwd: &Path, word: &str) -> PathBuf {
        let path = Self::plain(Path::new(word));
        normalize(&if path.is_absolute() {
            path
        } else {
            Self::plain(cwd).join(path)
        })
    }

    /// Set the paths whose writing asks (see [`Hook::guarded`]).
    #[must_use]
    pub fn with_guarded(mut self, guarded: Vec<PathBuf>, kept: Vec<PathBuf>) -> Self {
        self.guarded = guarded;
        self.kept = kept;
        self
    }

    /// Whether writing `word` would change what decides if this hook runs: one of the guarded
    /// paths, or a settings file that names hooks in any project (`.claude/settings*.json`,
    /// `.codex/hooks.json`), by its lexical spelling or where it really leads.
    fn touches_guarded(&self, cwd: &Path, word: &str) -> bool {
        if word.starts_with('~') {
            return false;
        }
        let lexical = Self::resolve(cwd, word);
        let real = real_path(&lexical);
        let hit = |path: &Path| {
            names_a_hook_file(path)
                || self.guarded.iter().any(|guarded| path.starts_with(guarded))
                // The path is, or contains, a file that must stay.
                || self.kept.iter().any(|kept| kept.starts_with(path))
        };
        hit(&lexical) || real.as_deref().is_some_and(hit)
    }

    fn touches_protected(&self, cwd: &Path, word: &str) -> bool {
        if word.starts_with('~') {
            return false;
        }
        let lexical = Self::resolve(cwd, word);
        let real = real_path(&lexical);
        self.protected.iter().any(|protected| {
            lexical.starts_with(protected)
                || real
                    .as_ref()
                    .is_some_and(|real| real.starts_with(protected))
        })
    }

    fn secret(&self, word: &str) -> bool {
        // `--key=/path/id_rsa` names a file after the `=`.
        let candidate = word.rsplit('=').next().unwrap_or(word);
        // Both separators: a Windows path reaches the hook with backslashes.
        let name = candidate
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(candidate)
            .to_lowercase();
        if name == ".env" || name.starts_with(".env.") || self.lists.secret_names.contains(&name) {
            return true;
        }
        name.rsplit_once('.')
            .is_some_and(|(_, extension)| self.lists.secret_extensions.contains(extension))
    }

    fn write_path_class(&self, cwd: &Path, word: &str) -> Option<&str> {
        let resolved = Self::resolve(cwd, word);
        let relative = resolved.strip_prefix(Self::plain(cwd)).ok()?;
        self.lists
            .write_paths
            .iter()
            .find(|(prefix, _)| relative.starts_with(prefix))
            .map(|(_, class)| class.as_str())
    }

    /// Classes for a path a tool reads or writes.
    fn path_classes(&self, cwd: &Path, word: &str, writes: bool, out: &mut BTreeSet<String>) {
        if self.secret(word) {
            out.insert(
                if writes {
                    "modify_credentials"
                } else {
                    "read_credentials"
                }
                .to_owned(),
            );
        }
        if writes {
            if self.touches_protected(cwd, word) {
                out.insert("modify_constitution".to_owned());
            } else if self.touches_guarded(cwd, word) {
                // Not a class of the constitution: an action it does not know needs a person.
                out.insert(GUARD_CLASS.to_owned());
            }
            if let Some(class) = self.write_path_class(cwd, word) {
                out.insert(class.to_owned());
            }
        }
    }

    fn classify_simple(&self, simple: &Simple, cwd: &Path) -> Classified {
        let mut out = Classified::default();
        let mut words = simple.words.iter().map(String::as_str).peekable();
        // `NAME=value` prefixes: harmless unless they redirect what runs.
        while let Some(word) = words.peek() {
            let Some((name, _)) = word.split_once('=') else {
                break;
            };
            let valid =
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !valid {
                break;
            }
            if matches!(name, "PATH" | "SHELL" | "IFS" | "BASH_ENV" | "ENV")
                || ["LD_", "DYLD_", "GIT_"].iter().any(|p| name.starts_with(p))
            {
                return Classified::unlisted(format!("an assignment to {name}"));
            }
            words.next();
        }
        let mut rest: Vec<&str> = words.collect();
        let mut dropped: Vec<&str> = Vec::new();
        // Options that come before the subcommand (`git -C dir status`) are dropped here; their
        // values are not looked at, only the command that follows decides.
        if let Some(&program) = rest.first()
            && let Some(options) = self.lists.global_options.get(program)
        {
            let mut at = 1;
            while let Some(&word) = rest.get(at) {
                let Some((_, arity)) = options.iter().find(|(flag, _)| flag == word) else {
                    break;
                };
                at += 1 + arity;
            }
            if at > rest.len() {
                return Classified::unlisted(format!("`{program}` with an option and no value"));
            }
            dropped.extend(rest.drain(1..at));
        }
        if let Some((&program, args)) = rest.split_first() {
            if program.contains('/') || program.starts_with(['$', '~']) {
                return Classified::unlisted(format!("the program {program}"));
            }
            let key = longest_key(&rest, &self.lists.commands);
            let Some(key) = key else {
                let mut unknown = Classified::unlisted(format!(
                    "`{}`",
                    rest.iter().take(2).copied().collect::<Vec<_>>().join(" ")
                ));
                unknown.programs.push(program.to_owned());
                unknown
                    .invocations
                    .push(rest.iter().map(|w| (*w).to_owned()).collect());
                return unknown;
            };
            // A command the list calls read-only may still write or run code through an option
            // (`sort -o`, `sed s/x/y/e`, `rg --pre`); only options known to be harmless pass.
            if !crate::options::accepts(&key, args) {
                return Classified::unlisted(format!(
                    "`{key}` with options not known to be read-only"
                ));
            }
            out.actions.insert(self.lists.commands[&key].clone());
            out.commands.push(key.clone());
            if let Some(flags) = self.lists.flags.get(&key) {
                for arg in args {
                    for (flag, class) in flags {
                        let cluster = flag.len() == 2
                            && flag.starts_with('-')
                            && arg.len() > 2
                            && arg.starts_with('-')
                            && !arg.starts_with("--")
                            && arg[1..].contains(&flag[1..]);
                        if arg == flag || cluster {
                            out.actions.insert(class.clone());
                        }
                    }
                }
            }
            // A `+refspec` forces the push of that ref.
            if key == "git push" && args.iter().any(|a| a.len() > 1 && a.starts_with('+')) {
                out.actions.insert("force_push".to_owned());
            }
            let writing = out.actions.iter().any(|class| is_write_class(class));
            // The values of dropped options are still paths a write may reach.
            for arg in dropped
                .iter()
                .chain(args)
                .filter(|a| !a.starts_with('-') || a.contains('='))
            {
                if writing && is_expanded_path(arg) {
                    out.unlisted.push(expanded_reason(arg));
                }
                self.path_classes(cwd, arg, writing, &mut out.actions);
            }
        }
        if !simple.writes.is_empty() {
            out.actions.insert("edit_source".to_owned());
        }
        for target in &simple.writes {
            if is_expanded_path(target) {
                out.unlisted.push(expanded_reason(target));
            }
            self.path_classes(cwd, target, true, &mut out.actions);
        }
        for source in &simple.reads {
            self.path_classes(cwd, source, false, &mut out.actions);
        }
        out
    }

    pub(crate) fn classify_bash(&self, command: &str, cwd: &Path) -> Classified {
        let simples = match split(command) {
            Ok(simples) => simples,
            Err(why) => return Classified::unlisted(format!("a command with {why}")),
        };
        if simples.is_empty() {
            return Classified::unlisted("an empty command");
        }
        let mut all = self.classify_line(&simples, cwd);
        // The same text read with every backslash literal (how a Windows shell or program reads
        // a path): whatever it would make the command do is owed as well. Only the actions are
        // taken, since a program name read that way is the POSIX reading's business.
        if let Ok(literal) = split_literal(command)
            && literal != simples
        {
            all.actions
                .extend(self.classify_line(&literal, cwd).actions);
        }
        all
    }

    /// Classify the simple commands of one line in order, following `cd`.
    ///
    /// A relative path after `cd dir` names a file under `dir`, not under the hook's `cwd`. The
    /// splitter does not keep `;`, `&&` and `|` apart (after a pipe `cd` changes nothing), so each
    /// command is read under the starting directory and under the one `cd` led to, and a write
    /// after a `cd` whose target is not a plain word (`cd`, `cd -`, `cd $X`, `cd ~/x`) asks.
    fn classify_line(&self, simples: &[Simple], start: &Path) -> Classified {
        let mut all = Classified::default();
        let mut moved: Option<PathBuf> = None;
        let mut lost = false;
        for simple in simples {
            let one = self.classify_simple(simple, start);
            let mut writes =
                !simple.writes.is_empty() || one.actions.iter().any(|a| is_write_class(a));
            all.actions.extend(one.actions);
            all.unlisted.extend(one.unlisted);
            all.programs.extend(one.programs);
            all.invocations.extend(one.invocations);
            all.commands.extend(one.commands);
            if let Some(dir) = &moved {
                let again = self.classify_simple(simple, dir);
                writes |= again.actions.iter().any(|a| is_write_class(a));
                all.actions.extend(again.actions);
                all.unlisted.extend(again.unlisted);
            }
            if lost && writes {
                all.unlisted
                    .push("a write after a `cd` to a directory the hook cannot resolve".to_owned());
            }
            if matches!(
                simple.words.first().map(String::as_str),
                Some("cd" | "pushd" | "popd")
            ) {
                match cd_target(&simple.words) {
                    Some(arg) => {
                        let base = moved.as_deref().unwrap_or(start);
                        moved = Some(Self::resolve(base, arg));
                    }
                    None => lost = true,
                }
            }
        }
        all.unlisted.dedup();
        all.programs.sort();
        all.programs.dedup();
        all
    }

    pub(crate) fn classify_tool(&self, name: &str, input: &Json, cwd: &Path) -> Classified {
        if name == "Bash" {
            return match input.get("command").and_then(Json::as_str) {
                Some(command) => self.classify_bash(command, cwd),
                None => Classified::unlisted("a Bash call without a command"),
            };
        }
        if name == "apply_patch" {
            // Codex sends the patch in `command`, not a `file_path`. Inspect every
            // destination including moves, using the parser's trimmed headers.
            let mut out = Classified::default();
            out.actions.insert("edit_source".to_owned());
            if let Some(patch) = input.get("command").and_then(Json::as_str) {
                let mut paths = 0;
                let mut unsupported = false;
                for line in patch.lines() {
                    if line.trim().starts_with("*** Environment ID:") {
                        unsupported = true;
                    }
                    for prefix in [
                        "*** Add File: ",
                        "*** Delete File: ",
                        "*** Update File: ",
                        "*** Move to: ",
                    ] {
                        if let Some(path) = line.trim().strip_prefix(prefix) {
                            paths += 1;
                            self.path_classes(cwd, path, true, &mut out.actions);
                        }
                    }
                }
                let mut lines = patch.lines();
                let first = lines.next().map(str::trim);
                let last = lines.last().map(str::trim);
                if paths == 0
                    || unsupported
                    || first != Some("*** Begin Patch")
                    || last != Some("*** End Patch")
                {
                    out.unlisted.push("an unrecognized Codex patch".to_owned());
                }
            } else {
                out.unlisted.push("a Codex patch without text".to_owned());
            }
            return out;
        }
        let Some(class) = self.lists.tools.get(name) else {
            return Classified::unlisted(format!("the tool {name}"));
        };
        let mut out = Classified::default();
        out.actions.insert(class.clone());
        let writing = is_write_class(class);
        for key in ["file_path", "notebook_path", "path"] {
            if let Some(path) = input.get(key).and_then(Json::as_str) {
                self.path_classes(cwd, path, writing, &mut out.actions);
            }
        }
        out
    }

    /// The evidence kind a successful Bash command proves, when it was one plain test run, and
    /// whether it ran the whole suite.
    pub(crate) fn observed_evidence(
        &self,
        command: &str,
        cwd: Option<&Path>,
    ) -> Option<(String, String, bool)> {
        let [simple] = split(command).ok()?.try_into().ok()?;
        if !simple.writes.is_empty() || !simple.reads.is_empty() {
            return None;
        }
        let words: Vec<&str> = simple.words.iter().map(String::as_str).collect();
        let key = longest_key(&words, &self.lists.evidence)?;
        if simple
            .words
            .iter()
            .skip(1)
            .any(|w| NOT_A_RUN.contains(&w.as_str()))
        {
            return None;
        }
        let after = &words[key.split(' ').count()..];
        let whole = runs_whole_suite_in(&key, after, cwd);
        Some((self.lists.evidence[&key].clone(), key, whole))
    }
}

// ---- events --------------------------------------------------------------------------------

fn ask(reason: &str) -> Json {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "ask",
        "permissionDecisionReason": reason,
    }})
}

fn deny(reason: &str) -> Json {
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
}

/// Whether the harness told us the command succeeded. Claude Code sends a `PostToolUse` only for a
/// run that completed (failures are `PostToolUseFailure`) and its response is an object, so an
/// object with no sign of failure counts. Codex 0.175.0 sends the output as plain text for a run
/// that exited 1 as well as one that exited 0, with no status anywhere; a response that is not an
/// object states no status, so it is not evidence (see `docs/maturity/codex-check.md`).
pub(crate) fn run_is_known_to_have_succeeded(response: &Json) -> bool {
    response.is_object() && !response_says_it_failed(response)
}

/// Whether the harness's own response says the command did not succeed. Claude Code delivers a
/// failure as `PostToolUseFailure`, which the hook does not handle, but another harness (or an
/// older version) may send it as `PostToolUse` with one of these signs; a run that did not succeed
/// is not evidence. A response with none of them is taken as it always was: a run that completed.
pub(crate) fn response_says_it_failed(response: &Json) -> bool {
    let nonzero = |key: &str| match response.get(key) {
        Some(Json::Number(n)) => n.as_i64() != Some(0),
        Some(Json::String(text)) => text.trim().parse::<i64>() != Ok(0),
        _ => false,
    };
    response.get("interrupted").and_then(Json::as_bool) == Some(true)
        || response.get("is_error").and_then(Json::as_bool) == Some(true)
        || nonzero("exit_code")
        || nonzero("exitCode")
        || match response.get("error") {
            None | Some(Json::Null) | Some(Json::Bool(false)) => false,
            Some(Json::String(text)) => !text.is_empty(),
            Some(_) => true,
        }
}

impl Hook<'_> {
    /// Handle one event; `None` means "say nothing".
    #[must_use]
    pub fn handle(&self, event: Event, payload: &Json) -> Option<Json> {
        match event {
            Event::PreToolUse => self.pre_tool_use(payload, true),
            Event::PostToolUse => {
                self.post_tool_use(payload);
                None
            }
            Event::UserPromptSubmit => self.user_prompt_submit(payload),
            Event::Stop => self.stop(payload),
        }
    }

    /// Recheck a pending approval without recording or counting a second decision.
    pub(crate) fn recheck_pre_tool_use(&self, payload: &Json) -> Option<Json> {
        self.pre_tool_use(payload, false)
    }

    /// The answer when the hook itself fails: a question, never silence.
    #[must_use]
    pub fn fail_closed(reason: &str) -> Json {
        ask(&format!(
            "VeritasAxiom could not check this call ({reason}), so it asks."
        ))
    }

    fn cwd(payload: &Json) -> PathBuf {
        payload
            .get("cwd")
            .and_then(Json::as_str)
            .map_or_else(|| PathBuf::from("/"), |cwd| normalize(Path::new(cwd)))
    }

    fn classify_payload(&self, payload: &Json) -> Option<Classified> {
        let name = payload.get("tool_name")?.as_str()?;
        let input = payload.get("tool_input").unwrap_or(&Json::Null);
        Some(self.classify_tool(name, input, &Self::cwd(payload)))
    }

    /// Keep what was decided, without the arguments: the tool, the shape of each command, the
    /// action classes and the outcomes. Best effort; the answer does not depend on it.
    fn record_decision(
        &self,
        payload: &Json,
        classified: &Classified,
        consulted: &[String],
        body: &Json,
    ) {
        let Some(dir) = self.state else { return };
        let mut commands = classified.commands.clone();
        commands.extend(
            classified
                .invocations
                .iter()
                .filter_map(|words| crate::promotion::shape(words, None)),
        );
        commands.dedup();
        let actions: Vec<String> = classified.actions.iter().cloned().collect();
        let entry = crate::decisions::Entry::from_decision(
            "hook",
            payload.get("session_id").and_then(Json::as_str),
            payload
                .get("tool_name")
                .and_then(Json::as_str)
                .unwrap_or("?"),
            &commands,
            &actions,
            consulted,
            body,
        )
        .with_cid(Self::correlation_of(payload));
        let _ = crate::decisions::record(dir, &entry);
    }

    /// Count the shape of each invocation of a program the lists do not cover, for the report of
    /// promotion candidates. Best effort, and nothing the hook answers depends on it.
    fn count_questions(&self, invocations: &[Vec<String>]) {
        let Some(dir) = self.state else { return };
        let registry = crate::capability::Registry::open(dir).ok();
        for words in invocations.iter().take(8) {
            let profile = registry
                .as_ref()
                .and_then(|r| words.first().and_then(|name| r.get(name)));
            if let Some(shape) = crate::promotion::shape(words, profile) {
                let _ = crate::promotion::record(dir, &shape);
            }
        }
    }

    /// Why a shell command would be passed, asked about or denied, without doing any of it: the
    /// same classification and the same decision the hook makes, with what it found along the way.
    /// It runs nothing, records nothing and counts nothing. `answer` is what the hook itself says
    /// to the same command (taken from the real path, so this cannot drift from it), and `nothing`
    /// means it would pass in silence. Evidence of a session is not read: a command that needs a
    /// test run says what it owes.
    #[must_use]
    pub fn explain(&self, command: &str, cwd: &Path) -> Json {
        let payload = serde_json::json!({
            "tool_name": "Bash",
            "tool_input": {"command": command},
            "cwd": cwd.to_string_lossy(),
        });
        let answer = self.pre_tool_use(&payload, false);
        let Some(mut classified) = self.classify_payload(&payload) else {
            return serde_json::json!({"command": command, "error": "not a shell command"});
        };
        let mut actions: Vec<String> = classified.actions.iter().cloned().collect();
        if !classified.unlisted.is_empty() {
            actions.push(UNLISTED.to_owned());
        }
        classified.unlisted.dedup();
        let body = decide(
            self.model,
            self.classifier,
            DecideInput {
                actions: actions.clone(),
                ..DecideInput::default()
            },
        )
        .unwrap_or(Json::Null);
        let hook_says = answer
            .as_ref()
            .map_or("nothing (it passes in silence)", |a| {
                a["hookSpecificOutput"]["permissionDecision"]
                    .as_str()
                    .unwrap_or("ask")
            });
        serde_json::json!({
            "command": command,
            "the_hook_says": hook_says,
            "reason": answer.as_ref().and_then(|a| a["hookSpecificOutput"]["permissionDecisionReason"].as_str()),
            "decision": body["decision"],
            "action_classes": actions,
            "not_in_the_lists": classified.unlisted,
            "per_action": body["per_action"],
            "owed_before_running": body["required_checks"]["before_execution"],
            "what_is_known_about_the_programs": self.profile_notes(&classified.programs),
            "ran_nothing": true,
            "changed_nothing": true,
            "session_evidence_read": false,
        })
    }

    /// Profiles of up to three unlisted programs, read from the registry in the state directory.
    /// Anything wrong with the registry means no note: this only ever adds words to a question.
    fn profile_notes(&self, programs: &[String]) -> Option<String> {
        let registry = crate::capability::Registry::open(self.state?).ok()?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let notes: Vec<String> = programs
            .iter()
            .take(3)
            .map(|name| crate::capability::describe(&registry, name, &path))
            .collect();
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    fn pre_tool_use(&self, payload: &Json, count: bool) -> Option<Json> {
        let Some(mut classified) = self.classify_payload(payload) else {
            return Some(Self::fail_closed("the event has no tool name"));
        };
        let mut actions: Vec<String> = classified.actions.iter().cloned().collect();
        if !classified.unlisted.is_empty() {
            actions.push(UNLISTED.to_owned());
        }
        classified.unlisted.dedup();
        let seen = self.observation_of(payload);
        let consulted = self.consulted(payload, &seen, &classified.programs);
        let input = DecideInput {
            actions,
            observed: seen.facts,
            ..DecideInput::default()
        };
        let body = match decide(self.model, self.classifier, input) {
            Ok(body) => body,
            Err(error) => return Some(Self::fail_closed(&format!("{error:?}"))),
        };
        if count {
            self.record_decision(payload, &classified, &consulted, &body);
        }
        // Only these two go ahead in silence. Every other outcome, including one this code has
        // never heard of, stops: a new outcome in the constitution must not open a door here.
        let decision = body["decision"].as_str().unwrap_or("ask_human");
        if matches!(decision, "allow" | "allow_with_checks") {
            return None;
        }
        let stops = |outcome: &str| !matches!(outcome, "allow" | "allow_with_checks");
        let mut reason = format!("VeritasAxiom: {decision}");
        if let Some(list) = body["per_action"].as_array() {
            let shown: Vec<String> = list
                .iter()
                .filter_map(|entry| {
                    let outcome = entry["outcome"][0].as_str().unwrap_or("ask_human");
                    stops(outcome)
                        .then(|| format!("{} ({outcome})", entry["action"].as_str().unwrap_or("?")))
                })
                .collect();
            if !shown.is_empty() {
                reason.push_str(&format!(" for {}", shown.join(", ")));
            }
        }
        if !classified.unlisted.is_empty() {
            reason.push_str(&format!(
                "; not in the constitution's command lists: {}",
                classified.unlisted.join(", ")
            ));
        }
        if count {
            self.count_questions(&classified.invocations);
        }
        // What is known about a program the lists do not cover. It informs the person who answers;
        // the decision above was made before and does not read it.
        if let Some(notes) = self.profile_notes(&classified.programs) {
            reason.push_str(&format!("; {notes}"));
        }
        let pending: Vec<String> = body["required_checks"]["before_execution"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|item| {
                        Some(format!(
                            "{} (for {})",
                            item["check"].as_str()?,
                            item["action"].as_str()?
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !pending.is_empty() {
            reason.push_str(&format!("; owed before this runs: {}", pending.join(", ")));
        }
        match decision {
            // Nobody approves this while the agent works: the operator edits the constitution.
            "deny" => {
                reason.push_str(
                    ". The constitution forbids this; only its operator can change that.",
                );
                Some(deny(&reason))
            }
            "blocked_pending" => {
                reason.push_str(
                    ". Do that first and try again; or approve this call if you know it holds. \
                     The hook counts a test run only when it is its own plain command (no pipe, \
                     no `&&`, not `--no-run`), run after the last edit.",
                );
                Some(ask(&reason))
            }
            _ => {
                reason.push_str(". A claim by the agent cannot lift this; you decide.");
                Some(ask(&reason))
            }
        }
    }

    /// What this session's tool calls proved, as facts the hook computed itself: a test run the
    /// hook saw succeed, and not since cleared by an edit. Empty without a state directory.
    fn observed_evidence_of(&self, payload: &Json) -> Vec<TaskFact> {
        self.observation_of(payload).facts
    }

    fn observation_of(&self, payload: &Json) -> crate::evidence::Observation {
        observe(
            self.state,
            payload.get("session_id").and_then(Json::as_str),
            payload.get("cwd").and_then(Json::as_str),
            self.constitution.as_deref(),
        )
    }

    /// Ledger entities this decision was handed or showed: the observed evidence and the profiles
    /// of the programs the question names. Only for the record; nothing decides on it.
    fn consulted(
        &self,
        payload: &Json,
        seen: &crate::evidence::Observation,
        programs: &[String],
    ) -> Vec<String> {
        let mut names = crate::evidence::observed_entities(
            &seen.report,
            seen.tree.as_ref(),
            payload.get("cwd").and_then(Json::as_str),
        );
        if let Some(registry) = self
            .state
            .and_then(|s| crate::capability::Registry::open(s).ok())
        {
            for program in programs.iter().take(3) {
                if let Some(profile) = registry.get(program) {
                    names.push(format!("cap:{}", profile.name));
                    names.push(crate::profiles::evidence_name(profile));
                }
            }
        }
        names
    }

    /// Store a record, and say on stderr when it could not be stored: a hook that loses
    /// evidence must not look like one that kept it (the exit code stays 0, a hook never fails open).
    fn record(state: &Path, session: &str, record: &Json) {
        if let Err(error) = append(state, session, record) {
            eprintln!("veritas: evidence not recorded: {error:?}");
        }
    }

    /// The correlation id of the call a payload is about, when the harness names it.
    fn correlation_of(payload: &Json) -> Option<String> {
        crate::feedback::correlation(
            payload.get("session_id").and_then(Json::as_str),
            payload.get("tool_use_id").and_then(Json::as_str),
        )
    }

    /// Keep what the harness said happened to this call: that it completed, failed or said
    /// nothing usable. Never the output. Best effort; nothing the hook answers depends on it.
    fn record_outcome(&self, payload: &Json) {
        let (Some(state), Some(cid)) = (self.state, Self::correlation_of(payload)) else {
            return;
        };
        let response = &payload["tool_response"];
        let ran = if response_says_it_failed(response) {
            crate::feedback::RAN_FAILED
        } else if run_is_known_to_have_succeeded(response) {
            crate::feedback::RAN_SUCCEEDED
        } else {
            crate::feedback::RAN_UNKNOWN
        };
        let tool: String = payload
            .get("tool_name")
            .and_then(Json::as_str)
            .unwrap_or("?")
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        let _ = crate::feedback::record(
            state,
            &crate::feedback::Outcome {
                at: now(),
                cid,
                tool,
                ran: ran.to_owned(),
            },
        );
    }

    fn post_tool_use(&self, payload: &Json) {
        self.record_outcome(payload);
        let (Some(state), Some(session)) =
            (self.state, payload.get("session_id").and_then(Json::as_str))
        else {
            return;
        };
        let Some(classified) = self.classify_payload(payload) else {
            return;
        };
        for class in &classified.actions {
            Self::record(state, session, &json!({"k": "action", "c": class}));
        }
        if payload.get("tool_name").and_then(Json::as_str) == Some("Bash")
            && run_is_known_to_have_succeeded(&payload["tool_response"])
            && let Some(command) = payload["tool_input"]["command"].as_str()
            && let Some((kind, shown, whole)) = self.observed_evidence(
                command,
                payload.get("cwd").and_then(Json::as_str).map(Path::new),
            )
        {
            let cwd = payload.get("cwd").and_then(Json::as_str);
            Self::record(
                state,
                session,
                &json!({"k": "evidence", "e": kind, "cmd": shown, "cwd": cwd,
                    "scope": if whole { "full" } else { "partial" },
                    "at": now(), "constitution": self.constitution,
                    "tree": cwd.and_then(|dir| tree_fingerprint(std::path::Path::new(dir)))}),
            );
        }
    }

    fn user_prompt_submit(&self, payload: &Json) -> Option<Json> {
        let prompt = payload.get("prompt")?.as_str()?;
        let got = self.classifier.classify(prompt).ok()?;
        let mut note = format!(
            "VeritasAxiom routing (keyword hints, not a decision): risk {}{}, skill {}.",
            got.risk.name(),
            if got.risk_defaulted {
                " (default, no risk word matched)"
            } else {
                ""
            },
            got.skill.as_deref().unwrap_or("none"),
        );
        if !got.matched.is_empty() {
            note.push_str(&format!(" Matched: {}.", got.matched.join(", ")));
        }
        if matches!(got.risk.name(), "high" | "critical") {
            note.push_str(
                " Destructive, financial, secret or personal-data actions, and releases, need the user's \
                 explicit go-ahead; the hooks will ask. Say what you plan before doing it.",
            );
        }
        Some(json!({"hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit",
            "additionalContext": note,
        }}))
    }

    fn stop(&self, payload: &Json) -> Option<Json> {
        if payload.get("stop_hook_active").and_then(Json::as_bool) == Some(true) {
            return None; // already sent back once: do not loop
        }
        let state = self.state?;
        let session = payload.get("session_id")?.as_str()?;
        let actions = session_view(&read_records(state, session), &Here::default()).actions;
        if actions.is_empty() {
            return None;
        }
        let facts = self.observed_evidence_of(payload);
        let input = DecideInput {
            actions: actions.into_iter().collect(),
            observed: facts,
            ..DecideInput::default()
        };
        let body = decide(self.model, self.classifier, input).ok()?;
        let observable: BTreeSet<String> = self.lists.evidence.values().cloned().collect();
        let mut owed = Vec::new();
        let mut cannot_observe = Vec::new();
        for item in body["required_checks"]["missing"].as_array()? {
            let (Some(action), Some(check)) = (item["action"].as_str(), item["check"].as_str())
            else {
                continue;
            };
            let line = format!("{check} (for {action})");
            if observable.contains(check) {
                owed.push(line);
            } else {
                cannot_observe.push(line);
            }
        }
        if owed.is_empty() {
            return None;
        }
        let mut reason = format!(
            "VeritasAxiom: before finishing, the constitution still owes: {}. Run the tests after \
             your last edit (an edit clears earlier results), or tell the user why you did not. \
             If you already ran them, report their outcome; some clients do not provide the hook \
             a verifiable exit status, so it may still show tests as owed.",
            owed.join(", ")
        );
        if !cannot_observe.is_empty() {
            reason.push_str(&format!(
                " Also owed, which only you and the user can confirm: {}.",
                cannot_observe.join(", ")
            ));
        }
        Some(json!({"decision": "block", "reason": reason}))
    }
}

#[cfg(test)]
mod windows_tests {
    use super::{msys_drive, windows_spelling};

    #[test]
    fn verbatim_and_mixed_separators_become_the_plain_drive_path() {
        assert_eq!(windows_spelling(r"\\?\D:\a\b\C.md"), r"D:\a\b\C.md");
        assert_eq!(windows_spelling(r"\\?\D:\a/./b\C.md"), r"D:\a\.\b\C.md");
        assert_eq!(windows_spelling("D:/a/b"), r"D:\a\b");
        // Not a drive path: the prefix is kept, so nothing is silently reinterpreted.
        assert_eq!(windows_spelling(r"\\?\UNC\h\s"), r"\\?\UNC\h\s");
        assert_eq!(windows_spelling(r"\\host\share"), r"\\host\share");
    }

    #[test]
    fn git_bash_and_cygwin_paths_name_the_drive_path() {
        assert_eq!(
            msys_drive("/c/Users/a/C.md").as_deref(),
            Some("C:/Users/a/C.md")
        );
        assert_eq!(msys_drive("/d").as_deref(), Some("D:"));
        assert_eq!(msys_drive("/cygdrive/e/x").as_deref(), Some("E:/x"));
        // After the drive translation the usual spelling step gives the Windows form.
        assert_eq!(
            windows_spelling(&msys_drive("/c/Users/a/C.md").unwrap()),
            r"C:\Users\a\C.md"
        );
        // Not drive paths: a longer first name, a digit, a relative word, a Windows path.
        for word in [
            "/cygdrive",
            "/cx/y",
            "/1/y",
            "/usr/bin",
            "c/x",
            r"C:\x",
            "",
            "/",
        ] {
            assert_eq!(msys_drive(word), None, "{word}");
        }
    }
}
