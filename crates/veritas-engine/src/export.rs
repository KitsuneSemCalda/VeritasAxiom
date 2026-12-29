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
    write_dataset(state, &body)
}

/// Check `body` as a dataset and keep it as `<state>/datasets/<version>.json`.
fn write_dataset(state: &Path, body: &str) -> Result<(std::path::PathBuf, String), String> {
    let dataset = Dataset::from_json(body).map_err(|e| e.to_string())?;
    let version = dataset.version().as_str().to_owned();
    let dir = state.join("datasets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{version}.json"));
    let temporary = dir.join(format!("{version}.json.tmp"));
    std::fs::write(&temporary, body).map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, version))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewFile {
    /// The predicate to learn: it holds for a decision that was an error.
    target: String,
    /// Who reviewed; the annotator of every example.
    reviewer: String,
    /// `training`, `validation` or `test`: which part of the reviewed cases this file is.
    partition: String,
    reviews: Vec<crate::feedback::Review>,
}

/// The dataset's name for a part of the reviewed cases; `learned replay` reads it back.
#[must_use]
pub fn partition_name(partition: &str) -> String {
    format!("operational-{partition}")
}

/// Build a dataset from decisions the operator reviewed against what happened afterwards, and
/// write it to `<state>/datasets/<version>.json`. The target holds for a decision that was an
/// error: positives are decisions judged wrong, negatives decisions judged right, and a decision
/// the evidence does not settle (no outcome, an ambiguous match, a result nobody judged, a run
/// nobody monitored) is an explicit *unknown*, never a label. Each example carries its provenance:
/// observed, reviewed, annotated by the reviewer. A decision's facts are the closed vocabularies
/// of [`export`] plus what the harness said about the call (`ran_succeeded`, `ran_failed`,
/// `ran_unknown`), so nothing recorded as text reaches the dataset.
///
/// # Errors
/// A reviews file that is too large or malformed, a target the constitution uses, a partition that
/// is not one of the three, a review with a word it may not use, a decision named twice or not in
/// the record, or a dataset the learner refuses.
pub fn export_reviewed(
    model: &Model,
    state: &Path,
    reviews: &Path,
) -> Result<(std::path::PathBuf, String, serde_json::Value), String> {
    use crate::feedback::{self, Link, Verdict};
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(reviews)
        .map_err(|e| format!("reviews {}: {e}", reviews.display()))?
        .take(LABELS_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("reviews {}: {e}", reviews.display()))?;
    if text.len() as u64 > LABELS_BYTES {
        return Err(format!(
            "the reviews file is larger than {LABELS_BYTES} bytes"
        ));
    }
    let file: ReviewFile =
        serde_json::from_str(&text).map_err(|e| format!("the reviews file: {e}"))?;
    if file.reviews.len() > LABELS_LIMIT {
        return Err(format!("at most {LABELS_LIMIT} reviewed decisions"));
    }
    if !matches!(file.partition.as_str(), "training" | "validation" | "test") {
        return Err("`partition` is training, validation or test".to_owned());
    }
    let target =
        word(&file.target).ok_or("the target is a lowercase name of letters, digits and _")?;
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
    let links = feedback::link(&record, &feedback::read(state));
    let mut seen = BTreeSet::new();
    let mut background = BTreeSet::new();
    let (mut positives, mut negatives, mut unknowns) = (Vec::new(), Vec::new(), Vec::new());
    let mut reasons: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for review in &file.reviews {
        review.check()?;
        let id = &review.decision;
        if !seen.insert(id.clone()) {
            return Err(format!("decision {id} is reviewed twice"));
        }
        let entry = by_id.get(id).ok_or_else(|| {
            format!("decision {id} is not in the record: compacted away or never recorded")
        })?;
        let link = &links[id];
        background.extend(facts(entry, id, &vocab));
        if let Link::Matched(outcome) = link {
            let ran = match outcome.ran.as_str() {
                feedback::RAN_SUCCEEDED => "succeeded",
                feedback::RAN_FAILED => "failed",
                _ => "unknown",
            };
            background.insert(format!("ran_{ran}({id})"));
        }
        let example = |extra: Option<&str>| {
            let mut e = json!({
                "id": id, "atom": format!("{target}({id})"), "source": file.reviewer,
                "origin": "observed", "review": "reviewed", "annotator": file.reviewer,
            });
            if let Some(why) = extra {
                e["uncertainty"] = json!(why);
            }
            e
        };
        match review.verdict(entry, link) {
            Verdict::Wrong => positives.push(example(None)),
            Verdict::Right => negatives.push(example(None)),
            Verdict::Unlabeled(why) => {
                *reasons.entry(why).or_default() += 1;
                unknowns.push(example(Some(why)));
            }
        }
    }
    let body = json!({
        "background": background,
        "positives": positives,
        "negatives": negatives,
        "unknowns": unknowns,
        "meta": {"name": partition_name(&file.partition), "domain": "operational", "task": target},
    })
    .to_string();
    let (path, version) = write_dataset(state, &body)?;
    let summary = json!({
        "partition": file.partition,
        "target": target,
        "meaning": "the target holds for a decision that was an error",
        "wrong": positives.len(), "right": negatives.len(), "unlabeled": unknowns.len(),
        "unlabeled_because": reasons,
    });
    Ok((path, version, summary))
}

fn link_name(link: &crate::feedback::Link) -> &'static str {
    use crate::feedback::Link;
    match link {
        Link::Matched(_) => "matched",
        Link::NoCorrelation => "no_correlation",
        Link::NoOutcome => "no_outcome",
        Link::Ambiguous => "ambiguous",
    }
}

/// How a stored dataset labels a decision, and what part of the reviewed cases it is.
fn labels_in(data: &veritas_learn::Dataset, id: &str) -> Option<&'static str> {
    let has = |list: &[veritas_learn::Example]| list.iter().any(|e| e.id().as_str() == id);
    if has(data.positives()) {
        Some("error")
    } else if has(data.negatives()) {
        Some("held_up")
    } else if has(data.unknowns()) {
        Some("unlabeled")
    } else {
        None
    }
}

/// Trace a reviewed case in either direction. A decision id (`d` and twelve hex digits) gives the
/// decision, how it links to an outcome and every stored dataset that holds it, with its label; a
/// dataset version gives its cases, each with whether the decision is still in the record and how
/// it links. Read-only.
///
/// # Errors
/// Neither a decision id nor a dataset version in the state directory.
pub fn trace(state: &Path, key: &str) -> Result<serde_json::Value, String> {
    let record = decisions::read(state, RECORD_LIMIT);
    let links = crate::feedback::link(&record, &crate::feedback::read(state));
    let dir = state.join("datasets");
    let stored = |version: &str| -> Option<veritas_learn::Dataset> {
        let text = std::fs::read_to_string(dir.join(format!("{version}.json"))).ok()?;
        Dataset::from_json(&text).ok()
    };
    let partition =
        |d: &veritas_learn::Dataset| d.meta().name.as_ref().map(|n| n.as_str().to_owned());
    if key.len() == 13 && key.starts_with('d') {
        let entry = record.iter().find(|e| e.id() == key);
        let mut held_by = Vec::new();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some(version) = name.strip_suffix(".json") else {
                continue;
            };
            if let Some(data) = stored(version)
                && let Some(label) = labels_in(&data, key)
            {
                held_by.push(json!({"dataset": version, "part": partition(&data), "label": label}));
            }
        }
        held_by.sort_by_key(|v| v["dataset"].to_string());
        if entry.is_none() && held_by.is_empty() {
            return Err(format!(
                "{key} is neither in the record nor in a stored dataset"
            ));
        }
        return Ok(json!({
            "decision": key,
            "in_record": entry.map(|e| json!({"at": e.at, "tool": e.tool, "actions": e.actions, "decision": e.decision})),
            "outcome": links.get(key).map(link_name),
            "datasets": held_by,
        }));
    }
    let data = stored(key)
        .ok_or_else(|| format!("{key} is not a decision id or a stored dataset version"))?;
    let cases: Vec<serde_json::Value> = data
        .positives()
        .iter()
        .map(|e| (e, "error"))
        .chain(data.negatives().iter().map(|e| (e, "held_up")))
        .chain(data.unknowns().iter().map(|e| (e, "unlabeled")))
        .take(500)
        .map(|(e, label)| {
            let id = e.id().as_str();
            json!({"decision": id, "label": label, "in_record": links.contains_key(id),
                   "outcome": links.get(id).map(link_name)})
        })
        .collect();
    Ok(json!({"dataset": key, "part": partition(&data), "cases": cases}))
}
