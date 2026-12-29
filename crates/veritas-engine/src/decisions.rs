//! A record of what was decided, for a person to read afterwards.
//!
//! Every decision the hook makes about a tool call and every `decide` an agent asks for is kept as
//! one line: when, who asked, the shape of the command (never its arguments), the action classes,
//! the outcome of each, and the checks that were owed. The text of a request, the words of a
//! command, paths and values are not recorded: a command line carries secrets, and this file is
//! meant to be shown. Nothing reads it to decide; it is for the operator. A failure to write is
//! never allowed to change what the hook answers.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

const FILE: &str = "decisions.jsonl";
/// Size at which the oldest lines are dropped, and how much is kept when that happens. Only the
/// size is looked at on every write, so recording stays cheap however long the file is.
const CAP_BYTES: u64 = 2 * 1024 * 1024;
const KEEP_BYTES: usize = 1024 * 1024;
const LIST_LIMIT: usize = 24;
const TEXT_LIMIT: usize = 160;
const READ_LIMIT: u64 = 8 * 1024 * 1024;

/// One decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since the epoch.
    pub at: u64,
    /// `hook` or `decide`.
    pub source: String,
    /// The first eight hex digits of a hash of the session id: enough to group, not to identify.
    pub session: String,
    /// The tool the call was for (`Bash`, `Edit`, ...) or `decide`.
    pub tool: String,
    /// Shapes of the commands, without arguments or values.
    pub commands: Vec<String>,
    /// Action classes found.
    pub actions: Vec<String>,
    /// The strictest outcome: `allow`, `ask_human`, `deny`, ...
    pub decision: String,
    /// The outcome per action class.
    pub per_action: Vec<(String, String)>,
    /// Checks owed before running, as (check, action).
    pub owed: Vec<(String, String)>,
    /// Names of ledger entities the decision was handed or that the question showed: observed
    /// evidence (`obs:<check>:<tree>`) and the profiles of the programs asked about (`cap:` and
    /// `prof:`). Names only; the entity may not (or no longer) exist, and the page says which.
    #[serde(default)]
    pub consulted: Vec<String>,
    /// The opaque correlation id of the tool call, when the harness named it: what ties this
    /// decision to the outcome the hook saw afterwards (see `feedback`). Absent otherwise, and
    /// then no outcome can be matched to the decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<String>,
    /// The request's opaque id in the activity log, when it is not the correlation id. It only
    /// links log lines to this entry: nothing is matched to an outcome by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rid: Option<String>,
    /// Why the lists did not cover the call, as words of `interventions::KINDS`. Empty when they
    /// did, and on entries older than the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unlisted: Vec<String>,
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(TEXT_LIMIT)
        .collect()
}

fn clean_all<'a>(items: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    items.into_iter().take(LIST_LIMIT).map(clean).collect()
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Who a session is, in eight hex digits.
#[must_use]
pub fn session_tag(session: Option<&str>) -> String {
    let Some(session) = session else {
        return "-".to_owned();
    };
    Sha256::digest(session.as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Entry {
    /// A name for this decision that outlives compaction: `d` and twelve hex digits of the SHA-256
    /// of its line. The same line is the same decision, and a changed line is another one.
    #[must_use]
    pub fn id(&self) -> String {
        let line = serde_json::to_string(self).unwrap_or_default();
        let hex: String = Sha256::digest(line.as_bytes())
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("d{hex}")
    }

    /// An entry from the answer of `decide`.
    #[must_use]
    pub fn from_decision(
        source: &str,
        session: Option<&str>,
        tool: &str,
        commands: &[String],
        actions: &[String],
        consulted: &[String],
        body: &Json,
    ) -> Self {
        let pairs = |list: &Json, a: &str, b: &str| -> Vec<(String, String)> {
            list.as_array()
                .map(|items| {
                    items
                        .iter()
                        .take(LIST_LIMIT)
                        .filter_map(|i| Some((clean(i[a].as_str()?), clean(i[b].as_str()?))))
                        .collect()
                })
                .unwrap_or_default()
        };
        Self {
            at: now(),
            source: clean(source),
            session: session_tag(session),
            tool: clean(tool),
            commands: clean_all(commands.iter().map(String::as_str)),
            actions: clean_all(actions.iter().map(String::as_str)),
            decision: clean(body["decision"].as_str().unwrap_or("unknown")),
            per_action: body["per_action"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .take(LIST_LIMIT)
                        .filter_map(|i| {
                            Some((
                                clean(i["action"].as_str()?),
                                clean(i["outcome"][0].as_str()?),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            owed: pairs(
                &body["required_checks"]["before_execution"],
                "check",
                "action",
            ),
            consulted: consulted
                .iter()
                .filter(|name| entity_name(name))
                .take(LIST_LIMIT)
                .map(|name| clean(name))
                .collect(),
            cid: None,
            rid: veritas_knowledge::activity::current_id(),
            unlisted: Vec::new(),
        }
    }

    /// The same entry with the reasons the lists did not cover the call, each as its kind.
    #[must_use]
    pub fn with_unlisted(mut self, reasons: &[String]) -> Self {
        let kinds: std::collections::BTreeSet<&str> = reasons
            .iter()
            .map(|r| crate::interventions::kind_of(r))
            .collect();
        self.unlisted = kinds.into_iter().map(str::to_owned).collect();
        self
    }

    /// The same entry with the correlation id of its tool call.
    #[must_use]
    pub fn with_cid(mut self, cid: Option<String>) -> Self {
        if cid.is_some() {
            self.rid = None;
        }
        self.cid = cid;
        self
    }

    /// The id the activity log has this decision's request under.
    #[must_use]
    pub fn request_id(&self) -> Option<&str> {
        self.cid.as_deref().or(self.rid.as_deref())
    }
}

/// Only what looks like an entity name is kept: a decision record is shown, so free text does not
/// belong in this field.
fn entity_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= TEXT_LIMIT
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-' | '.' | '+'))
}

/// Append one entry. The file is bounded: at 2 MiB the oldest lines are dropped, down to 1 MiB.
///
/// # Errors
/// When the state directory or the file cannot be used.
pub fn record(dir: &Path, entry: &Entry) -> Result<(), String> {
    let line = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    append_bounded(dir, FILE, &line)
}

/// Append one line to `<dir>/<file>` under a lock named after the file, dropping the oldest lines
/// when the file reaches 2 MiB. Shared by the record of decisions and the record of outcomes.
pub(crate) fn append_bounded(dir: &Path, name: &str, line: &str) -> Result<(), String> {
    let io = |what: &str, e: std::io::Error| format!("{what}: {e}");
    std::fs::create_dir_all(dir).map_err(|e| io("state directory", e))?;
    let stem = name.strip_suffix(".jsonl").unwrap_or(name);
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join(format!("{stem}.lock")))
        .map_err(|e| io("lock file", e))?;
    lock.lock().map_err(|e| io("lock", e))?;
    let file = dir.join(name);
    if std::fs::metadata(&file).is_ok_and(|m| m.len() >= CAP_BYTES) {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        // From the first whole line that starts within the last KEEP_BYTES.
        let from = text.len().saturating_sub(KEEP_BYTES);
        let start = text[from..].find('\n').map_or(text.len(), |n| from + n + 1);
        let temp = dir.join(format!("{stem}.tmp"));
        std::fs::write(&temp, &text.as_bytes()[start..]).map_err(|e| io("compaction", e))?;
        std::fs::rename(&temp, &file).map_err(|e| io("compaction", e))?;
    }
    let mut handle = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .map_err(|e| io(name, e))?;
    handle
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|e| io("write", e))
}

/// The lines of `<dir>/<file>` that parse, newest `limit` last; a missing, unreadable or over
/// 8 MiB file reads as empty.
pub(crate) fn read_lines<T: serde::de::DeserializeOwned>(
    dir: &Path,
    name: &str,
    limit: usize,
) -> Vec<T> {
    let file = dir.join(name);
    if std::fs::metadata(&file).map_or(true, |m| m.len() > READ_LIMIT) {
        return Vec::new();
    }
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let mut entries: Vec<T> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let drop = entries.len().saturating_sub(limit);
    entries.drain(..drop);
    entries
}

/// The newest `limit` entries, oldest first. Lines that do not parse are skipped, and a file over
/// 8 MiB reads as empty: this is a view, and a damaged one shows nothing rather than guesses.
#[must_use]
pub fn read(dir: &Path, limit: usize) -> Vec<Entry> {
    read_lines(dir, FILE, limit)
}
