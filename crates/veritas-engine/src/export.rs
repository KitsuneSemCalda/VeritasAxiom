//! A dataset for `veritas-learn` from the record of decisions, labeled by the operator.
//!
//! `decisions.jsonl` keeps no label of whether a decision was right, so the labels come from a
//! file the operator writes: decision ids and which side they are on. Only the decisions named
//! there become examples. Their background facts are unary predicates drawn from closed
//! vocabularies, never from the recorded text: action classes, checks and outcomes the
//! constitution declares (`domain/2`), a fixed list of tool names, and the source. A value outside
//! its vocabulary becomes `*_other`, so a secret in any recorded field cannot reach the output as a
//! predicate or a constant. Times, session tags, command shapes and consulted entities are left
//! out on purpose.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;
use serde_json::json;
use veritas_infer::Model;
use veritas_learn::Dataset;

use crate::decide::column;
use crate::decisions::{self, Entry};

/// Tool names a harness uses. Anything else is `tool_other`; `mcp__*` is `tool_mcp`.
const TOOLS: &[&str] = &[
    "Bash",
    "Edit",
    "MultiEdit",
    "Write",
    "NotebookEdit",
    "Read",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Task",
    "apply_patch",
    "decide",
];
/// Most labels one file may carry.
const LABELS_LIMIT: usize = 2000;
/// Largest labels file read.
const LABELS_BYTES: u64 = 256 * 1024;
/// How far back the record is read.
const RECORD_LIMIT: usize = 100_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Labels {
    /// The predicate to learn, one argument: the decision.
    target: String,
    /// Who reviewed, kept as the source of each example. Free text up to the dataset's label rule.
    reviewer: String,
    /// Decisions for which the target holds.
    positives: Vec<String>,
    /// Decisions for which it does not.
    negatives: Vec<String>,
}

fn word(text: &str) -> Option<String> {
    let ok = !text.is_empty()
        && text.len() <= 40
        && text.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    ok.then(|| text.to_owned())
}

/// The names the constitution declares in one domain.
fn vocabulary(model: &Model, domain: &str) -> BTreeSet<String> {
    column(model, &format!("domain({domain}, X)"), "X")
        .into_iter()
        .filter_map(|v| word(&v))
        .collect()
}

struct Vocabulary {
    actions: BTreeSet<String>,
    checks: BTreeSet<String>,
    outcomes: BTreeSet<String>,
}

fn facts(entry: &Entry, id: &str, vocab: &Vocabulary) -> Vec<String> {
    let pick = |value: &str, set: &BTreeSet<String>| {
        if set.contains(value) {
            value.to_owned()
        } else {
            "other".to_owned()
        }
    };
    let tool = if TOOLS.contains(&entry.tool.as_str()) {
        entry.tool.to_lowercase()
    } else if entry.tool.starts_with("mcp__") {
        "mcp".to_owned()
    } else {
        "other".to_owned()
    };
    let source = if matches!(entry.source.as_str(), "hook" | "decide") {
        entry.source.clone()
    } else {
        "other".to_owned()
    };
    let mut out = vec![
        format!("tool_{tool}({id})"),
        format!("source_{source}({id})"),
        format!("outcome_{}({id})", pick(&entry.decision, &vocab.outcomes)),
    ];
    out.extend(
        entry
            .actions
            .iter()
            .map(|a| format!("acts_{}({id})", pick(a, &vocab.actions))),
    );
    out.extend(
        entry
            .owed
            .iter()
            .map(|(check, _)| format!("owes_{}({id})", pick(check, &vocab.checks))),
    );
    out
}

/// The record's decisions, newest last, each with its id.
#[must_use]
pub fn list(state: &Path, limit: usize) -> Vec<serde_json::Value> {
    decisions::read(state, limit)
        .iter()
        .map(|e| json!({"id": e.id(), "at": e.at, "decision": e.decision, "actions": e.actions}))
        .collect()
}

/// Build the dataset from `labels` (JSON text) and the record under `state`, and write it to
/// `<state>/datasets/<version>.json`. Returns the path and the dataset's version.
///
/// # Errors
/// A labels file that is too large, malformed, names a target the constitution uses, lists an id
/// the record no longer has (it was compacted away, or never existed), or makes a dataset the
/// learner refuses; or a file that cannot be written.
pub fn export(
    model: &Model,
    state: &Path,
    labels: &Path,
) -> Result<(std::path::PathBuf, String), String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(labels)
        .map_err(|e| format!("labels {}: {e}", labels.display()))?
        .take(LABELS_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("labels {}: {e}", labels.display()))?;
    if text.len() as u64 > LABELS_BYTES {
        return Err(format!(
            "the labels file is larger than {LABELS_BYTES} bytes"
        ));
    }
    let labels: Labels =
        serde_json::from_str(&text).map_err(|e| format!("the labels file: {e}"))?;
    if labels.positives.len() + labels.negatives.len() > LABELS_LIMIT {
        return Err(format!("at most {LABELS_LIMIT} labeled decisions"));
    }
    let target =
        word(&labels.target).ok_or("the target is a lowercase name of letters, digits and _")?;
    if model.knows(&target) {
        return Err(format!(
            "the constitution already uses `{target}`; pick another target"
        ));
    }
    let vocab = Vocabulary {
        actions: vocabulary(model, "action"),
        checks: vocabulary(model, "check"),
        outcomes: vocabulary(model, "outcome"),
    };
    let record = decisions::read(state, RECORD_LIMIT);
    let by_id: std::collections::BTreeMap<String, &Entry> =
        record.iter().map(|e| (e.id(), e)).collect();
    let wanted: Vec<&String> = labels.positives.iter().chain(&labels.negatives).collect();
    let missing = wanted.iter().filter(|id| !by_id.contains_key(**id)).count();
    if missing > 0 {
        return Err(format!(
            "{missing} labeled decision(s) are not in the record: compacted away or never recorded"
        ));
    }
    let mut background = BTreeSet::new();
    for id in &wanted {
        background.extend(facts(by_id[*id], id, &vocab));
    }
    let example = |id: &String| json!({"id": id, "atom": format!("{target}({id})"), "source": labels.reviewer});
    let body = json!({
        "background": background,
        "positives": labels.positives.iter().map(example).collect::<Vec<_>>(),
        "negatives": labels.negatives.iter().map(example).collect::<Vec<_>>(),
    })
    .to_string();
    let dataset = Dataset::from_json(&body).map_err(|e| e.to_string())?;
    let version = dataset.version().as_str().to_owned();
    let dir = state.join("datasets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{version}.json"));
    let temporary = dir.join(format!("{version}.json.tmp"));
    std::fs::write(&temporary, &body).map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, version))
}
