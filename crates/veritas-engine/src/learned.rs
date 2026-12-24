//! Rules learned from a dataset, kept as reports for the operator to read.
//!
//! `--learn` runs the learner of `veritas-learn` and writes one report to
//! `<state>/learned/<id>.json`. Nothing here is read by a decision: a learned rule is a candidate,
//! and the constitution changes only when the operator edits it. The learner never sees the
//! constitution; this module only tells it which predicate names the constitution already uses, so
//! a learned target cannot collide with one.
//!
//! The file name is the report's id (SHA-256 of its canonical text), and the file carries that
//! text, so a reader checks the two agree. That is integrity, not authenticity: whoever can write
//! the state directory can write a consistent forgery.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use veritas_infer::{Limits, Model};
use veritas_learn::{Bias, Dataset, MAX_JSON_BYTES, Metrics, Report, SearchLimits, learn};

/// The folder of reports inside the state directory.
const DIR: &str = "learned";
/// Longest bias file read.
const BIAS_BYTES: u64 = 64 * 1024;
/// Largest report file read back.
const REPORT_BYTES: u64 = 256 * 1024;
/// Most reports listed.
pub const LIST_LIMIT: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Predicate {
    pred: String,
    arity: usize,
}

/// The bias file. There is no `reserved` field: the engine fills it from the constitution, and a
/// file that tries to set it is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BiasFile {
    target: Predicate,
    body: Vec<Predicate>,
    max_body: Option<usize>,
    max_vars: Option<usize>,
    negation: Option<bool>,
    recursion: Option<bool>,
    linked: Option<bool>,
    max_false_positives: Option<usize>,
    min_support: Option<usize>,
    holdout_one_in: Option<usize>,
    max_candidates: Option<usize>,
    max_evaluations: Option<usize>,
    max_steps: Option<u64>,
}

/// The predicate names the bias mentions that the constitution already uses: heads, body literals
/// and declared inputs (`Model::knows` covers all three). The target must not be one of them.
fn reserved(model: &Model, bias: &BiasFile) -> BTreeSet<String> {
    std::iter::once(&bias.target)
        .chain(&bias.body)
        .filter(|p| model.knows(&p.pred))
        .map(|p| p.pred.clone())
        .collect()
}

fn parse_bias(text: &str, model: &Model) -> Result<(Bias, SearchLimits), String> {
    let file: BiasFile = serde_json::from_str(text).map_err(|e| format!("the bias file: {e}"))?;
    let body: Vec<(&str, usize)> = file
        .body
        .iter()
        .map(|p| (p.pred.as_str(), p.arity))
        .collect();
    let mut bias = Bias::new((&file.target.pred, file.target.arity), &body);
    if let Some(v) = file.max_body {
        bias.max_body = v;
    }
    if let Some(v) = file.max_vars {
        bias.max_vars = v;
    }
    if let Some(v) = file.negation {
        bias.negation = v;
    }
    if let Some(v) = file.recursion {
        bias.recursion = v;
    }
    if let Some(v) = file.linked {
        bias.linked = v;
    }
    if let Some(v) = file.max_false_positives {
        bias.max_false_positives = v;
    }
    if let Some(v) = file.min_support {
        bias.min_support = v;
    }
    if let Some(v) = file.holdout_one_in {
        bias.holdout_one_in = v;
    }
    bias.reserved = reserved(model, &file);
    let mut limits = SearchLimits::default();
    if let Some(v) = file.max_candidates {
        limits.max_candidates = v;
    }
    if let Some(v) = file.max_evaluations {
        limits.max_evaluations = v;
    }
    if let Some(v) = file.max_steps {
        limits.solve = Limits { max_steps: v };
    }
    Ok((bias, limits))
}

fn read_capped(path: &Path, cap: u64, what: &str) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{what} {}: {e}", path.display()))?;
    let mut text = String::new();
    file.take(cap + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("{what} {}: {e}", path.display()))?;
    if text.len() as u64 > cap {
        return Err(format!(
            "{what} {} is larger than {cap} bytes",
            path.display()
        ));
    }
    Ok(text)
}

fn metrics(m: &Metrics) -> Json {
    json!({
        "true_positives": m.true_positives, "false_positives": m.false_positives,
        "false_negatives": m.false_negatives, "true_negatives": m.true_negatives,
    })
}

/// The stored form of a report: its id, the canonical text the id hashes, and the same facts
/// readable. A reader trusts `canonical`, never `summary`.
fn stored(report: &Report) -> Json {
    json!({
        "version": 1,
        "id": report.id(),
        "canonical": report.canonical(),
        "summary": {
            "dataset": report.dataset.as_str(),
            "bias": report.bias_digest,
            "learner": report.learner,
            "train_examples": [report.train_examples.0, report.train_examples.1],
            "holdout_examples": [report.holdout_examples.0, report.holdout_examples.1],
            "hypothesis": report.hypothesis.iter().map(|l| json!({
                "clause": l.clause.as_str(), "recursive": l.recursive,
                "positives": l.positives, "negatives": l.negatives,
            })).collect::<Vec<_>>(),
            "train": metrics(&report.train),
            "holdout": metrics(&report.holdout),
            "generated": report.search.generated, "evaluated": report.search.evaluated,
            "skipped": report.search.skipped, "exhausted": report.search.exhausted,
        },
    })
}

/// Run the learner over two files and write the report under `state`. Returns the report id.
///
/// # Errors
/// A file that cannot be read or is too large, a dataset or bias the learner refuses, a search
/// that fails, or a report file that cannot be written. A search that ran out of budget is not an
/// error: the report says so (`exhausted`).
pub fn run(model: &Model, dataset: &Path, bias: &Path, state: &Path) -> Result<Report, String> {
    let data = read_capped(dataset, MAX_JSON_BYTES as u64, "dataset")?;
    let dataset = Dataset::from_json(&data).map_err(|e| e.to_string())?;
    let (bias, limits) = parse_bias(&read_capped(bias, BIAS_BYTES, "bias")?, model)?;
    let report = learn(&dataset, &bias, &limits).map_err(|e| e.to_string())?;
    write(state, &report)?;
    Ok(report)
}

fn write(state: &Path, report: &Report) -> Result<(), String> {
    let dir = state.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let id = report.id();
    let target = dir.join(format!("{id}.json"));
    let text = serde_json::to_string_pretty(&stored(report)).map_err(|e| e.to_string())?;
    // The name is the content: a report that is already there is the same report.
    let temporary = dir.join(format!("{id}.json.tmp"));
    std::fs::write(&temporary, text).map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, &target).map_err(|e| format!("{}: {e}", target.display()))
}

/// The reports in `state`, newest names first by id, each checked: the id must be the SHA-256 of
/// the canonical text and the file name. A file that fails is listed as invalid, never trusted.
#[must_use]
pub fn list(state: &Path) -> Vec<Json> {
    let dir: PathBuf = state.join(DIR);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    names.truncate(LIST_LIMIT);
    names.iter().map(|name| read_one(&dir, name)).collect()
}

fn read_one(dir: &Path, name: &str) -> Json {
    let invalid = |why: &str| json!({"file": name, "valid": false, "why": why});
    let path = dir.join(name);
    if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return invalid("not a regular file");
    }
    let Ok(text) = read_capped(&path, REPORT_BYTES, "report") else {
        return invalid("unreadable or too large");
    };
    let Ok(mut value) = serde_json::from_str::<Json>(&text) else {
        return invalid("not JSON");
    };
    let (Some(id), Some(canonical)) = (
        value.get("id").and_then(Json::as_str).map(str::to_owned),
        value
            .get("canonical")
            .and_then(Json::as_str)
            .map(str::to_owned),
    ) else {
        return invalid("no id or canonical text");
    };
    let digest = Sha256::digest(canonical.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if hex != id || format!("{id}.json") != name {
        return invalid("the id is not the hash of the text, or not the file name");
    }
    value["valid"] = Json::Bool(true);
    value
}

#[cfg(test)]
mod tests;
