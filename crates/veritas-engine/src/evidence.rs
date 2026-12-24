//! Evidence shared by the hooks and the MCP server.
//!
//! A hook watches a tool call succeed and appends a record to the session's file under `--state`.
//! The MCP server reads the same file when it answers `decide`, so both see one set of facts. What
//! ties the two together is not anything the agent says: the hook gets the session id and the
//! directory from the harness's event payload, the server from its own process environment
//! (`CLAUDE_CODE_SESSION_ID`, set by Claude Code for stdio servers) and its working directory.
//!
//! A record counts only while it still describes what it was recorded about:
//! - it covers the whole suite (a partial run is kept, but proves nothing owed);
//! - it was recorded in this directory, under this constitution, and has not expired;
//! - the working tree still hashes to what it was when the command finished (so an edit made by
//!   anything, not only by a tool the hook saw, invalidates it), and no edit was seen since.
//!
//! No IO beyond the state file and one `git` listing; the engine crates stay pure.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use veritas_infer::TaskFact;

/// A session file at this many records is compacted before the next one is appended.
pub(crate) const MAX_RECORDS: usize = 2_000;
/// How long a test run stays evidence, in seconds.
pub(crate) const EVIDENCE_TTL_SECS: u64 = 12 * 3600;
/// Most files and bytes read to fingerprint a working tree; past that the tree is "unverified".
const MAX_TREE_FILES: usize = 20_000;
const MAX_TREE_BYTES: u64 = 256 * 1024 * 1024;
/// Classes that change what was tested or reviewed.
pub(crate) const CHANGES_THE_TREE: [&str; 3] = ["edit_source", "modify_ci", "modify_constitution"];

/// Arguments that keep a test command a run of the whole suite. Anything else (`-p crate`, a test
/// name, `--lib`, `--test x`, a path) narrows it.
const WHOLE_SUITE: [&str; 15] = [
    "--workspace",
    "--all",
    "--release",
    "-r",
    "--no-fail-fast",
    "--all-targets",
    "--all-features",
    "--locked",
    "--frozen",
    "--offline",
    "--quiet",
    "-q",
    "--verbose",
    "-v",
    "./...",
];

/// Whether the words after a recognized test command still run the whole suite.
pub(crate) fn runs_whole_suite(after_command: &[&str]) -> bool {
    after_command.iter().all(|word| WHOLE_SUITE.contains(word))
}

/// Largest `Cargo.toml` read to decide what `cargo test` selects.
const MANIFEST_BYTES: u64 = 64 * 1024;

/// What a manifest says about itself, from its table headers. This is a scan of lines, not a TOML
/// parser, and it only ever errs toward "narrower": see [`cargo_runs_everything`].
#[derive(Default)]
struct Manifest {
    workspace: bool,
    package: bool,
    default_members: bool,
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(dir.join("Cargo.toml"))
        .ok()?
        .take(MANIFEST_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MANIFEST_BYTES {
        return None;
    }
    let mut manifest = Manifest::default();
    for line in text.lines().map(str::trim) {
        match line {
            "[workspace]" => manifest.workspace = true,
            "[package]" | "[project]" => manifest.package = true,
            _ if line.starts_with("default-members") => manifest.default_members = true,
            _ => {}
        }
    }
    // Every manifest cargo accepts has one of the two headers. Neither means this scan does not
    // understand the file, and a file it does not understand is not evidence of "no workspace".
    (manifest.workspace || manifest.package).then_some(manifest)
}

/// Whether a `cargo test` with no package or workspace flag, run in `cwd`, tests every crate.
///
/// Cargo uses the nearest `Cargo.toml` upward from `cwd`. At the root of a virtual workspace
/// (`[workspace]` and no `[package]`) with no `default-members` it tests every member. In a
/// package it tests that package only, so a member of a workspace, or a root package that also
/// declares members, is partial; only a package with no workspace above it is the whole project.
/// Anything this scan cannot be sure of (no manifest, an unreadable or oversized one, no `cwd`) is
/// partial: the check stays pending rather than being cleared by a run that may have been narrower.
pub(crate) fn cargo_runs_everything(cwd: Option<&Path>) -> bool {
    let Some(start) = cwd else { return false };
    let mut here = Some(start);
    while let Some(dir) = here {
        if dir.join("Cargo.toml").exists() {
            let Some(found) = read_manifest(dir) else {
                return false;
            };
            if found.workspace {
                return !found.package && !found.default_members;
            }
            // A package: it is the whole project only if no workspace sits above it.
            return found.package
                && !dir.ancestors().skip(1).any(|up| {
                    up.join("Cargo.toml").exists() && read_manifest(up).is_none_or(|m| m.workspace)
                });
        }
        here = dir.parent();
    }
    false
}

/// Whether a recognized test command, run in `cwd`, ran the whole suite. For `cargo test` the words
/// are not enough: without `--workspace` what it runs depends on where it ran.
pub(crate) fn runs_whole_suite_in(key: &str, after: &[&str], cwd: Option<&Path>) -> bool {
    if !runs_whole_suite(after) {
        return false;
    }
    if key != "cargo test" || after.iter().any(|w| matches!(*w, "--workspace" | "--all")) {
        return true;
    }
    cargo_runs_everything(cwd)
}

// ---- the session file ------------------------------------------------------------------------

/// Whether `session` can be a file name here: plain characters, bounded.
fn plain_session(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= 128
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub(crate) fn session_file(dir: &Path, session: &str) -> Option<PathBuf> {
    plain_session(session).then(|| dir.join(format!("{session}.jsonl")))
}

/// The session id a harness wrote in a request's `_meta`. Codex 0.175.0 sends it in every
/// `tools/call` as `_meta["x-codex-turn-metadata"].session_id`, the id its hooks get, and gives
/// stdio servers no environment variable for it. `_meta` is written by the harness, not the model;
/// a tool argument is never looked at. Anything that is not a plain id is ignored.
pub(crate) fn session_in_meta(meta: &serde_json::Map<String, Json>) -> Option<String> {
    let id = meta
        .get("x-codex-turn-metadata")?
        .get("session_id")?
        .as_str()?;
    plain_session(id).then(|| id.to_owned())
}

/// The session a server has been told about through `_meta`, kept for its life. A stdio server
/// belongs to one session, so the first id is kept and a different one later is a conflict that
/// reads nothing (a call must not be able to point the server at another session's evidence).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Learned {
    /// No call has named a session.
    #[default]
    Nothing,
    /// The one session every call so far named.
    Session(String),
    /// Calls named different sessions.
    Conflict,
}

impl Learned {
    /// Take in what one call said (`None`: it said nothing usable).
    pub(crate) fn see(&mut self, said: Option<String>) {
        let Some(said) = said else { return };
        *self = match std::mem::take(self) {
            Self::Nothing => Self::Session(said),
            Self::Session(kept) if kept == said => Self::Session(kept),
            Self::Session(_) | Self::Conflict => Self::Conflict,
        };
    }
}

/// Session files older than this are removed when a new session starts recording.
const SESSION_RETENTION_SECS: u64 = 30 * 24 * 3600;
/// Most directory entries looked at when pruning, so a hook never walks an unbounded directory.
const PRUNE_SCAN_LIMIT: usize = 4_096;

/// Why a record was not stored. A hook that cannot record says so instead of looking successful.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AppendError {
    /// The session id is not a usable file name.
    BadSession,
    /// The state directory or one of its files could not be used.
    Io(String),
}

/// Append one record to a session's file.
///
/// Exclusive per session (an OS lock that dies with the process), one `write` per record, and when
/// the file is at its cap it is first compacted without changing what `session_view` concludes, so
/// a long session keeps recording instead of silently stopping.
pub(crate) fn append(dir: &Path, session: &str, record: &Json) -> Result<(), AppendError> {
    let file = session_file(dir, session).ok_or(AppendError::BadSession)?;
    let io = |what: &str, e: std::io::Error| AppendError::Io(format!("{what}: {e}"));
    std::fs::create_dir_all(dir).map_err(|e| io("state directory", e))?;
    let is_new = !file.exists();
    // Write access, not append-only: on Windows a lock needs a handle that can read or write.
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(file.with_extension("lock"))
        .map_err(|e| io("lock file", e))?;
    lock.lock().map_err(|e| io("lock", e))?;
    if is_new {
        prune(dir, now(), SESSION_RETENTION_SECS);
    }
    if count_lines(&file) >= MAX_RECORDS {
        let compacted = compact(&read_records(dir, session));
        let text: String = compacted.iter().map(|r| format!("{r}\n")).collect();
        let temp = file.with_extension("tmp");
        std::fs::write(&temp, text).map_err(|e| io("compaction", e))?;
        std::fs::rename(&temp, &file).map_err(|e| io("compaction", e))?;
    }
    let mut handle = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .map_err(|e| io("session file", e))?;
    // The whole line in one write: nothing else can land inside it.
    handle
        .write_all(format!("{record}\n").as_bytes())
        .map_err(|e| io("write", e))
}

fn count_lines(file: &Path) -> usize {
    std::fs::read(file).map_or(0, |bytes| bytes.iter().filter(|b| **b == b'\n').count())
}

/// Remove session files not touched for `max_age` seconds, with their lock. A lock is never judged
/// on its own age (it is opened, not written, so it always looks old): removing the lock of a live
/// session would let two writers hold different files. At most [`PRUNE_SCAN_LIMIT`] entries.
pub(crate) fn prune(dir: &Path, now: u64, max_age: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(PRUNE_SCAN_LIMIT) {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| now.saturating_sub(d.as_secs()));
        if age > max_age {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(path.with_extension("lock"));
        }
    }
}

/// A smaller list of records that `session_view` reads exactly as it reads `records`: the same
/// action classes and the same evidence standing. What goes: evidence before the last edit (an
/// edit clears it), repeated action classes, and, when there are more than half the cap, the
/// oldest evidence after the last edit. A `compacted` record counts what was dropped, so the loss
/// is reported and never silent.
pub(crate) fn compact(records: &[Json]) -> Vec<Json> {
    let kind = |r: &Json| r.get("k").and_then(Json::as_str).map(str::to_owned);
    let class = |r: &Json| r.get("c").and_then(Json::as_str).map(str::to_owned);
    let is_edit = |r: &Json| {
        kind(r).as_deref() == Some("action")
            && class(r).is_some_and(|c| CHANGES_THE_TREE.contains(&c.as_str()))
    };
    let last_edit = records.iter().rposition(is_edit);
    let mut elided: u64 = records
        .iter()
        .filter(|r| kind(r).as_deref() == Some("compacted"))
        .filter_map(|r| r.get("n").and_then(Json::as_u64))
        .sum();
    let mut classes = BTreeSet::new();
    let mut tail: Vec<Json> = Vec::new();
    let mut kept_edit = None;
    for (i, record) in records.iter().enumerate() {
        match kind(record).as_deref() {
            Some("action") => {
                let Some(c) = class(record) else {
                    elided += 1;
                    continue;
                };
                // The first record of a class keeps the class in the set; the last edit also
                // keeps its place, because it is what clears the evidence before it.
                let first = classes.insert(c);
                if Some(i) == last_edit {
                    kept_edit = Some(record.clone());
                } else if !first {
                    elided += 1;
                }
            }
            Some("evidence") if last_edit.is_none_or(|edit| i > edit) => tail.push(record.clone()),
            Some("compacted") => {}
            _ => elided += 1,
        }
    }
    let room = MAX_RECORDS / 2;
    if tail.len() > room {
        // Whatever is trimmed, the last record of each kind stays: it may be the only one of its
        // kind, and `session_view` takes the newest per kind.
        let mut last_of_kind = BTreeMap::new();
        for (i, record) in tail.iter().enumerate() {
            let key = record.get("e").and_then(Json::as_str).unwrap_or_default();
            last_of_kind.insert(key.to_owned(), i);
        }
        let must: BTreeSet<usize> = last_of_kind.into_values().collect();
        let spare = room.saturating_sub(must.len());
        let newest_others: BTreeSet<usize> = (0..tail.len())
            .rev()
            .filter(|i| !must.contains(i))
            .take(spare)
            .collect();
        let kept: Vec<Json> = tail
            .iter()
            .enumerate()
            .filter(|(i, _)| must.contains(i) || newest_others.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
        elided += (tail.len() - kept.len()) as u64;
        tail = kept;
    }
    let mut out = vec![json!({"k": "compacted", "n": elided})];
    out.extend(
        classes
            .into_iter()
            .map(|c| json!({"k": "action", "c": c}))
            .filter(|r| kept_edit.as_ref() != Some(r)),
    );
    out.extend(kept_edit);
    out.extend(tail);
    out
}

pub(crate) fn read_records(dir: &Path, session: &str) -> Vec<Json> {
    let Some(file) = session_file(dir, session) else {
        return Vec::new();
    };
    std::fs::read_to_string(file)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .take(MAX_RECORDS)
        .collect()
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// A directory named the way every interface might spell it: a hook payload says `\\?\C:\p`, the
/// server's own `current_dir` says `C:\p`, macOS says `/var` for `/private/var`, a shell says `p/`.
/// Evidence belongs to the directory, not to a spelling of it.
pub(crate) fn dir_key(dir: &str) -> String {
    let path = Path::new(dir);
    let resolved = path
        .canonicalize()
        .unwrap_or_else(|_| path.components().collect());
    let text = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        let plain = text.strip_prefix(r"\\?\").unwrap_or(&text);
        plain.replace('/', "\\").to_lowercase()
    } else {
        text
    }
}

/// What a run belongs to: its git work tree when it is in one (a run from `crates/foo` describes the
/// tree the server at the repository root is asked about), else its directory. A linked worktree
/// is its own work tree and stays apart.
pub(crate) fn scope_key(dir: &str) -> String {
    git_root(Path::new(dir)).map_or_else(|| dir_key(dir), |root| dir_key(&root.to_string_lossy()))
}

// ---- the working tree --------------------------------------------------------------------------

/// A hash of what is in the working tree: every tracked or untracked-and-not-ignored file, by
/// path and content. A commit that changes nothing in the files does not change it; an edit by
/// any means does. `None` when `dir` is not a git work tree, git is missing, or the tree is too
/// large to read: the caller then says the tree is unverified instead of guessing.
pub(crate) fn tree_fingerprint(dir: &Path) -> Option<String> {
    // Listed from the root: `ls-files` names files relative to where it runs, and they are joined
    // to the root below. From a subdirectory the two disagreed and every file looked deleted, so
    // the hash was that of nothing and no edit could change it.
    let root = git_root(dir)?;
    let out = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(&root)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut names: Vec<&[u8]> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .collect();
    if names.len() > MAX_TREE_FILES {
        return None;
    }
    names.sort_unstable();
    names.dedup();
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    for name in names {
        #[cfg(unix)]
        let rel = {
            use std::os::unix::ffi::OsStrExt as _;
            Path::new(std::ffi::OsStr::from_bytes(name)).to_path_buf()
        };
        #[cfg(not(unix))]
        let rel = PathBuf::from(String::from_utf8_lossy(name).into_owned());
        let path = root.join(&rel);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue; // deleted: absent from the hash, which is the change
        };
        hasher.update(name);
        hasher.update([0]);
        if meta.file_type().is_symlink() {
            hasher.update(b"link:");
            if let Ok(target) = std::fs::read_link(&path) {
                hasher.update(target.to_string_lossy().as_bytes());
            }
        } else if meta.is_file() {
            bytes += meta.len();
            if bytes > MAX_TREE_BYTES {
                return None;
            }
            hasher.update(std::fs::read(&path).ok()?);
        }
        hasher.update([0]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

fn git_root(dir: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| {
        PathBuf::from(
            String::from_utf8_lossy(&out.stdout)
                .trim_end_matches('\n')
                .to_owned(),
        )
    })
}

// ---- what a session proved --------------------------------------------------------------------

/// Where and when a question about the evidence is asked.
#[derive(Default)]
pub(crate) struct Here<'a> {
    pub cwd: Option<&'a str>,
    pub constitution: Option<&'a str>,
    pub now: u64,
}

/// What happened in a session.
#[derive(Default)]
pub(crate) struct View {
    /// The action classes seen.
    pub actions: BTreeSet<String>,
    /// The evidence still standing: kind to the command that proved it.
    pub evidence: BTreeMap<String, String>,
    /// Why each piece of evidence that is not standing was set aside.
    pub rejected: Vec<String>,
    /// Records dropped by compaction over the session's life (never silent).
    pub compacted: u64,
    /// Whether the working tree could be compared with the tree the evidence was recorded on.
    pub tree_checked: bool,
    /// The tree as read for that comparison: `None` when it was not read, `Some(None)` when it was
    /// read and could not be fingerprinted. Kept so the decision's record names the tree that was
    /// checked instead of reading it a second time.
    pub tree: Option<Option<String>>,
}

/// Replay a session's records and keep the evidence that still describes this place and time.
pub(crate) fn session_view(records: &[Json], here: &Here<'_>) -> View {
    let mut view = View::default();
    // Candidates, each with the tree fingerprint recorded when the command finished.
    let mut standing: BTreeMap<String, (String, Option<String>)> = BTreeMap::new();
    for record in records {
        match record.get("k").and_then(Json::as_str) {
            Some("action") => {
                if let Some(class) = record.get("c").and_then(Json::as_str) {
                    if CHANGES_THE_TREE.contains(&class) {
                        if !standing.is_empty() {
                            view.rejected
                                .push(format!("an edit ({class}) came after the evidence"));
                        }
                        standing.clear();
                    }
                    view.actions.insert(class.to_owned());
                }
            }
            Some("evidence") => {
                let (Some(kind), Some(command)) = (
                    record.get("e").and_then(Json::as_str),
                    record.get("cmd").and_then(Json::as_str),
                ) else {
                    continue;
                };
                // A run in another directory (another worktree, another project) says nothing
                // about this one.
                if let (Some(was), Some(now)) = (record.get("cwd").and_then(Json::as_str), here.cwd)
                    && scope_key(was) != scope_key(now)
                {
                    view.rejected
                        .push(format!("`{command}` ran in another directory ({was})"));
                    continue;
                }
                if let (Some(was), Some(now)) = (
                    record.get("constitution").and_then(Json::as_str),
                    here.constitution,
                ) && was != now
                {
                    view.rejected.push(format!(
                        "`{command}` ran under another version of the constitution"
                    ));
                    continue;
                }
                if record.get("scope").and_then(Json::as_str) == Some("partial") {
                    view.rejected.push(format!(
                        "`{command}` ran only part of the suite (a package, a filter or a \
                         path): run the whole suite"
                    ));
                    continue;
                }
                if let Some(at) = record.get("at").and_then(Json::as_u64)
                    && here.now > at + EVIDENCE_TTL_SECS
                {
                    view.rejected
                        .push(format!("`{command}` ran more than 12 hours ago"));
                    continue;
                }
                standing.insert(
                    kind.to_owned(),
                    (
                        command.to_owned(),
                        record.get("tree").and_then(Json::as_str).map(str::to_owned),
                    ),
                );
            }
            Some("compacted") => {
                view.compacted += record.get("n").and_then(Json::as_u64).unwrap_or(0);
            }
            _ => {}
        }
    }
    // The tree is read once, and only when there is something to compare it with.
    let recorded = standing.values().any(|(_, tree)| tree.is_some());
    let current = match (recorded, here.cwd) {
        (true, Some(cwd)) => tree_fingerprint(Path::new(cwd)),
        _ => None,
    };
    view.tree_checked = recorded && current.is_some();
    if recorded && here.cwd.is_some() {
        view.tree = Some(current.clone());
    }
    for (kind, (command, tree)) in standing {
        // A record made on a hashed tree needs the same comparison now. Without it (git failed,
        // a file is unreadable, the tree outgrew its limits) the run cannot be shown to still
        // describe this tree, and accepting it would pass exactly the case the check is for.
        if tree.is_some() && current.is_none() {
            view.rejected.push(format!(
                "the working tree could not be compared with the one `{command}` ran on"
            ));
            continue;
        }
        if let (Some(then), Some(now)) = (&tree, &current)
            && then != now
        {
            view.rejected.push(format!(
                "the working tree changed after `{command}` (an edit the hook did not see, a \
                 pull, a checkout)"
            ));
            continue;
        }
        view.evidence.insert(kind, command);
    }
    view
}

// ---- the server's side ---------------------------------------------------------------------------

/// What the MCP server knows about where it runs, taken from its own process and not from the
/// agent: the state directory the operator gave it, the session id the harness put in its
/// environment, and its working directory.
#[derive(Debug, Clone)]
pub struct EvidenceContext {
    /// The directory the hooks write to (`--state`).
    pub state: Option<PathBuf>,
    /// The harness's session id, when it gave one.
    pub session: Option<String>,
    /// The server's working directory.
    pub cwd: PathBuf,
    /// The version of the constitution it serves.
    pub constitution: String,
}

/// What a hook or the server saw: the facts for `decide` and an explanation for the caller.
pub(crate) struct Observation {
    pub facts: Vec<TaskFact>,
    pub report: Json,
    /// The tree fingerprint `session_view` read, as in [`View::tree`].
    pub tree: Option<Option<String>>,
}

/// The observed evidence of one session in one directory, as `decide` input, with a report that
/// says what was found, what was set aside and why, and what to do when nothing is shared.
pub(crate) fn observe(
    state: Option<&Path>,
    session: Option<&str>,
    cwd: Option<&str>,
    constitution: Option<&str>,
) -> Observation {
    let unbound = |why: &str, fix: &str| Observation {
        facts: Vec::new(),
        report: json!({"shared": false, "why_not": why, "what_to_do": fix}),
        tree: None,
    };
    let Some(state) = state else {
        return unbound(
            "this server was started without --state, so it cannot see what the hooks observed",
            "start veritas-engine with the same --state directory the hooks use",
        );
    };
    let Some(session) = session else {
        return unbound(
            "the harness gave this server no session id (CLAUDE_CODE_SESSION_ID in its environment, or \
             the session in a call's _meta), so evidence the hooks observed cannot be tied to this \
             session",
            "run the check as a plain command so the hook records it, or have a person approve \
             the call; a session id the agent supplies is not trusted",
        );
    };
    if session_file(state, session).is_none() {
        return unbound(
            "the session id is not a valid file name, so no evidence can be read for it",
            "report this: the harness sent an unexpected session id",
        );
    }
    let records = read_records(state, session);
    let here = Here {
        cwd,
        constitution,
        now: now(),
    };
    let view = session_view(&records, &here);
    let mut facts: Vec<TaskFact> = view
        .evidence
        .keys()
        .filter_map(|kind| {
            TaskFact::computed(&format!("observed_evidence({kind})"), "hook:observed").ok()
        })
        .collect();
    // Whether the standing evidence was compared with this working tree. Offered as a fact so the
    // constitution may require it; `decide` hands it to the rules only when they declare it as an
    // input, so nothing changes until the operator asks for it.
    if !facts.is_empty() {
        let state = if view.tree_checked {
            "verified"
        } else {
            "not_compared"
        };
        facts.extend(TaskFact::computed(&format!("observed_tree({state})"), "hook:observed").ok());
    }
    let mut report = json!({
        "shared": true,
        "standing": view.evidence,
        "set_aside": view.rejected,
        "tree": if view.tree_checked { "verified" } else { "not compared" },
    });
    if view.compacted > 0 {
        report["compacted"] = json!(view.compacted);
    }
    if view.evidence.is_empty() {
        report["what_to_do"] = json!(
            "no accepted evidence yet: run the whole test suite as its own plain command (no \
             pipe, no `&&`, no package or filter) after your last edit"
        );
    }
    Observation {
        facts,
        report,
        tree: view.tree,
    }
}

/// The ledger entities a report of standing evidence stands for: `obs:<check>:<tree>`, the names
/// the server's `observe` operation gives what the hooks saw. Whether such an entity exists in the
/// ledger is for the reader to look up; this only names what a decision was handed.
///
/// `read` is the tree the decision's own check read ([`Observation::tree`]); the names carry that
/// tree, so they cannot disagree with what was compared. The tree is read here only when that check
/// did not read it and there is evidence to name, and never when nothing stands.
pub(crate) fn observed_entities(
    report: &Json,
    read: Option<&Option<String>>,
    cwd: Option<&str>,
) -> Vec<String> {
    let Some(standing) = report["standing"].as_object().filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let fingerprint = match read {
        Some(read) => read.clone(),
        None => cwd.and_then(|dir| tree_fingerprint(Path::new(dir))),
    };
    let tree = fingerprint.map_or_else(|| "untracked".to_owned(), |t| t.chars().take(12).collect());
    standing
        .keys()
        .filter(|check| check.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .map(|check| format!("obs:{check}:{tree}"))
        .collect()
}

#[cfg(test)]
mod tests;
