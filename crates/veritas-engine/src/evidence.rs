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

/// Most records kept per session; later ones are dropped, never the earlier ones.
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

// ---- the session file ------------------------------------------------------------------------

pub(crate) fn session_file(dir: &Path, session: &str) -> Option<PathBuf> {
    let ok = !session.is_empty()
        && session.len() <= 128
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| dir.join(format!("{session}.jsonl")))
}

pub(crate) fn append(dir: &Path, session: &str, record: &Json) {
    let Some(file) = session_file(dir, session) else {
        return;
    };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    // Only a full file refuses new records: the cap guards the disk, not the logic.
    if read_records(dir, session).len() >= MAX_RECORDS {
        return;
    }
    // One short line per `write`: appends this small are not interleaved between processes.
    if let Ok(mut handle) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(handle, "{record}");
    }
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

/// Whether the session's file is full: records after this point are dropped, so evidence cannot
/// be added and the agent must be told rather than left waiting.
pub(crate) fn is_full(dir: &Path, session: &str) -> bool {
    read_records(dir, session).len() >= MAX_RECORDS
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

// ---- the working tree --------------------------------------------------------------------------

/// A hash of what is in the working tree: every tracked or untracked-and-not-ignored file, by
/// path and content. A commit that changes nothing in the files does not change it; an edit by
/// any means does. `None` when `dir` is not a git work tree, git is missing, or the tree is too
/// large to read: the caller then says the tree is unverified instead of guessing.
pub(crate) fn tree_fingerprint(dir: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["-c", "core.fsmonitor=false", "-C"])
        .arg(dir)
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
    let root = git_root(dir)?;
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
    /// Whether the working tree could be compared with the tree the evidence was recorded on.
    pub tree_checked: bool,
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
                    && dir_key(was) != dir_key(now)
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
    for (kind, (command, tree)) in standing {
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
    };
    let Some(state) = state else {
        return unbound(
            "this server was started without --state, so it cannot see what the hooks observed",
            "start veritas-engine with the same --state directory the hooks use",
        );
    };
    let Some(session) = session else {
        return unbound(
            "the harness gave this server no session id (CLAUDE_CODE_SESSION_ID), so evidence \
             the hooks observed cannot be tied to this session",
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
    let facts = view
        .evidence
        .keys()
        .filter_map(|kind| {
            TaskFact::computed(&format!("observed_evidence({kind})"), "hook:observed").ok()
        })
        .collect();
    let mut report = json!({
        "shared": true,
        "standing": view.evidence,
        "set_aside": view.rejected,
        "tree": if view.tree_checked { "verified" } else { "not compared" },
    });
    if is_full(state, session) {
        report["warning"] = json!(
            "this session's evidence file is full: new test runs are no longer recorded, so \
             nothing more can be proved here; start a new session or ask the operator"
        );
    }
    if view.evidence.is_empty() {
        report["what_to_do"] = json!(
            "no accepted evidence yet: run the whole test suite as its own plain command (no \
             pipe, no `&&`, no package or filter) after your last edit"
        );
    }
    Observation { facts, report }
}

#[cfg(test)]
mod tests;
