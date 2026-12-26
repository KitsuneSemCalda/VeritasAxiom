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
use veritas_learn::{
    Bias, Clause, Dataset, MAX_JSON_BYTES, Metrics, Report, SearchLimits, evaluate, learn,
};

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

/// What an agent's call may spend: far below the library's ceilings, and not its to change.
fn agent_limits() -> SearchLimits {
    SearchLimits {
        max_candidates: 2_000,
        max_evaluations: 300,
        solve: Limits { max_steps: 20_000 },
    }
}

fn parse_bias(text: &str, model: &Model, own_limits: bool) -> Result<(Bias, SearchLimits), String> {
    let file: BiasFile = serde_json::from_str(text).map_err(|e| format!("the bias file: {e}"))?;
    if !own_limits
        && (file.max_candidates.is_some()
            || file.max_evaluations.is_some()
            || file.max_steps.is_some())
    {
        return Err("the search limits are fixed for this call; leave them out".to_owned());
    }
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
    let mut limits = if own_limits {
        SearchLimits::default()
    } else {
        agent_limits()
    };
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
            // Derived from the counts when written; a reader trusts `canonical`, not this.
            "holdout_warning": report.holdout_reading().warning(),
            "generated": report.search.generated, "evaluated": report.search.evaluated,
            "skipped": report.search.skipped, "exhausted": report.search.exhausted,
            // Since report v2. A v1 report on disk has none of these, and says so by lacking them.
            "restrictions": report.restrictions,
            "budget": {
                "max_candidates": report.budget.max_candidates,
                "max_evaluations": report.budget.max_evaluations,
                "max_steps": report.budget.max_steps,
            },
            "rejected": {
                "below_min_support": report.search.rejected_support,
                "over_max_false_positives": report.search.rejected_false_positives,
                "not_judged_out_of_steps": report.search.skipped_budget,
                "refused_by_the_evaluator": report.search.skipped_refused,
            },
            "sources": report.sources.iter().map(|(label, positives, negatives)| json!({
                "source": label, "positives": positives, "negatives": negatives,
            })).collect::<Vec<_>>(),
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
    let (bias, limits) = parse_bias(&read_capped(bias, BIAS_BYTES, "bias")?, model, true)?;
    let report = learn(&dataset, &bias, &limits).map_err(|e| e.to_string())?;
    write(state, &report)?;
    Ok(report)
}

/// Largest dataset and bias an agent may send inline.
pub const AGENT_DATASET_BYTES: usize = 64 * 1024;
/// Largest bias an agent may send inline.
pub const AGENT_BIAS_BYTES: usize = 8 * 1024;

/// The agent's `learn`: the same search over inline text, with fixed budgets. It reads no file and
/// writes nothing, and the answer is a candidate, not evidence: no entity is created and no
/// decision reads it.
///
/// # Errors
/// An input over its cap, or anything [`run`] refuses (a limit field in the bias included).
pub fn run_inline(model: &Model, dataset: &str, bias: &str) -> Result<Json, String> {
    if dataset.len() > AGENT_DATASET_BYTES || bias.len() > AGENT_BIAS_BYTES {
        return Err(format!(
            "the dataset is at most {AGENT_DATASET_BYTES} bytes and the bias {AGENT_BIAS_BYTES}"
        ));
    }
    let dataset = Dataset::from_json(dataset).map_err(|e| e.to_string())?;
    let (bias, limits) = parse_bias(bias, model, false)?;
    let report = learn(&dataset, &bias, &limits).map_err(|e| e.to_string())?;
    let mut answer = stored(&report);
    answer["persisted"] = Json::Bool(false);
    answer["meaning"] = Json::String(
        "a candidate from your examples, kept nowhere and read by no decision; the operator promotes rules, not you"
            .to_owned(),
    );
    Ok(answer)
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

/// The canonical text of a stored report that passes its id check, and its clauses, each checked to
/// be in canonical single-line form and not to define a predicate the constitution uses.
fn stored_clauses(model: &Model, state: &Path, id: &str) -> Result<(String, Vec<String>), String> {
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("a report id is 64 lowercase hex digits".to_owned());
    }
    let dir = state.join(DIR);
    let report = read_one(&dir, &format!("{id}.json"));
    if report["valid"] != true {
        return Err(format!(
            "report {id} is not a valid stored report: {}",
            report["why"].as_str().unwrap_or("not found")
        ));
    }
    let canonical = report["canonical"].as_str().unwrap_or_default();
    let mut clauses = Vec::new();
    for line in canonical.lines().filter(|l| l.starts_with("clause\t")) {
        let text = line.splitn(5, '\t').nth(4).unwrap_or_default();
        let clause = Clause::parse(text).map_err(|e| format!("a stored clause: {e}"))?;
        if clause.as_str() != text || text.contains(['\n', '\r']) {
            return Err("a stored clause is not in canonical single-line form".to_owned());
        }
        if model.knows(&clause.rule().head.pred) {
            return Err(format!(
                "the constitution now uses `{}`; a learned rule for it is refused",
                clause.rule().head.pred
            ));
        }
        clauses.push(text.to_owned());
    }
    Ok((canonical.to_owned(), clauses))
}

/// What `--promote-learned` wrote.
#[derive(Debug)]
pub struct Proposal {
    /// The markdown file to add to the constitution, with a `veritas` block.
    pub markdown: PathBuf,
    /// The same file as a `git apply` patch. The engine never applies it.
    pub patch: PathBuf,
}

const PROPOSALS: &str = "proposals";

/// Turn a stored report into a proposal for the operator: a markdown file with the learned clauses
/// in a `veritas` block, and a patch that would add it to `constitution/`. Nothing is applied and
/// the constitution is not read or written; the operator reviews, applies the patch, and
/// regenerates the manifest.
///
/// # Errors
/// An id that is not 64 hex digits, a report that is missing or fails its id check, a report with
/// no clause, a clause that no longer parses or whose head the constitution now defines, or a file
/// that cannot be written.
pub fn promote(model: &Model, state: &Path, id: &str) -> Result<Proposal, String> {
    let (canonical, clauses) = stored_clauses(model, state, id)?;
    if clauses.is_empty() {
        return Err("the report learned no clause; there is nothing to propose".to_owned());
    }
    // The last field of the `search` line: true when a limit stopped the search. An unreadable
    // line counts as exhausted, so the proposal never claims a completeness the report lacks.
    let exhausted = canonical
        .lines()
        .find(|l| l.starts_with("search\t"))
        .and_then(|l| l.split('\t').nth(4))
        .is_none_or(|v| v != "false");
    let file = format!("LEARNED_{}.md", &id[..12]);
    let markdown = render(id, &clauses, exhausted);
    let out = state.join(PROPOSALS);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let written = Proposal {
        markdown: out.join(format!("{id}.md")),
        patch: out.join(format!("{id}.patch")),
    };
    write_atomic(&written.markdown, &markdown)?;
    write_atomic(&written.patch, &patch(&file, &markdown))?;
    Ok(written)
}

fn write_atomic(target: &Path, text: &str) -> Result<(), String> {
    let temporary = target.with_extension("tmp");
    std::fs::write(&temporary, text).map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, target).map_err(|e| format!("{}: {e}", target.display()))
}

/// The markdown. The fence is longer than any run of backticks in a clause, so a string constant
/// cannot close the block early and put text outside it.
fn render(id: &str, clauses: &[String], exhausted: bool) -> String {
    let longest = clauses
        .iter()
        .map(|c| c.split(|ch| ch != '`').map(str::len).max().unwrap_or(0))
        .max()
        .unwrap_or(0);
    let fence = "`".repeat((longest + 1).max(3));
    let mut out = format!(
        "# Learned rules {}\n\nProposed by `veritas-engine --learn`, report `{id}`. Not in force: it only counts once you\nreview it, add it to `constitution/` and regenerate the manifest. A learned rule is a candidate,\nnot a fact; the report holds its examples and its held-out measurement.\n\n{fence}veritas\n",
        &id[..12]
    );
    for clause in clauses {
        out.push_str(clause);
        out.push('\n');
    }
    out.push_str(&fence);
    out.push('\n');
    if exhausted {
        out.push_str(
            "\nThe search ran out of budget: some candidate rules were never judged, so a rule that\nmight be better, or that would make one of these redundant, may be missing.\n",
        );
    }
    out
}

/// A `git apply` patch that creates `constitution/<file>`.
fn patch(file: &str, text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = format!(
        "diff --git a/constitution/{file} b/constitution/{file}\nnew file mode 100644\n--- /dev/null\n+++ b/constitution/{file}\n@@ -0,0 +1,{} @@\n",
        lines.len()
    );
    for line in lines {
        out.push('+');
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;

/// Measure the clauses of a stored report on a dataset it was not given, without writing anything.
///
/// The report must pass its id check and its clauses the same checks `promote` makes. The dataset is
/// read whole: nothing is held out, because the point is to measure on examples the search did not
/// pick. `same_dataset` says whether it is the very dataset the report was learned from (compared by
/// version), in which case the numbers are the training numbers again and not independent. Overlap
/// of single examples with the training set cannot be told, because a report keeps counts of its
/// examples, not their ids.
///
/// # Errors
/// As [`promote`] for the report; a dataset that cannot be read or the learner refuses; a clause
/// that uses a predicate with another arity than the dataset; a solve that runs out of steps.
pub fn evaluate_stored(
    model: &Model,
    state: &Path,
    id: &str,
    dataset: &Path,
) -> Result<Json, String> {
    let (canonical, texts) = stored_clauses(model, state, id)?;
    if texts.is_empty() {
        return Err("the report learned no clause; there is nothing to evaluate".to_owned());
    }
    let data = read_capped(dataset, MAX_JSON_BYTES as u64, "dataset")?;
    let dataset = Dataset::from_json(&data).map_err(|e| e.to_string())?;
    let clauses = texts
        .iter()
        .map(|t| Clause::parse(t).map_err(|e| format!("a stored clause: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let coverage =
        evaluate(&dataset, &clauses, SearchLimits::default().solve).map_err(|e| e.to_string())?;
    let version = dataset.version();
    let trained_on = canonical
        .lines()
        .find_map(|l| l.strip_prefix("dataset\t"))
        .unwrap_or_default();
    Ok(json!({
        "report": id,
        "dataset": version.as_str(),
        "same_dataset": version.as_str() == trained_on,
        "clauses": texts,
        "examples": {"positives": dataset.positives().len(), "negatives": dataset.negatives().len()},
        "metrics": metrics(&coverage.metrics()),
        "next": "a measurement for you to read; nothing was written, promoted or added to the constitution",
    }))
}
