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
    Bias, Clause, Dataset, MAX_JSON_BYTES, Metrics, Report, SearchLimits, evaluate,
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
    // A ratio is its two integers, never a float, and `null` where 0/0 has no value.
    let ratio =
        |r: Option<veritas_learn::Ratio>| r.map(|r| json!({"num": r.num(), "den": r.den()}));
    json!({
        "true_positives": m.true_positives, "false_positives": m.false_positives,
        "false_negatives": m.false_negatives, "true_negatives": m.true_negatives,
        "precision": ratio(m.precision()), "recall": ratio(m.recall()),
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
            "background": report.background,
            "bias": report.bias_digest,
            "complexity": {"clauses": report.complexity().0, "body_literals": report.complexity().1},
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
            "stages": {
                "base": report.search.stages.base, "recursive": report.search.stages.recursive,
                "pruning": report.search.stages.pruning, "rescoring": report.search.stages.rescoring,
                "whole": report.search.stages.whole,
            },
            "generated": report.search.generated, "evaluated": report.search.evaluated,
            "skipped": report.search.skipped, "exhausted": report.search.exhausted,
            // Since report v2 (`stages`, v3). A v1 report on disk has none of these, and says so by lacking them.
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
                "violating_a_hard_constraint": report.search.rejected_constraints,
            },
            "constraints": report.constraints,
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
    let started = std::time::Instant::now();
    let report = crate::boundary::learn(&dataset, &bias, &limits).map_err(|e| e.to_string())?;
    write(state, &report, started.elapsed())?;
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
    let report = crate::boundary::learn(&dataset, &bias, &limits).map_err(|e| e.to_string())?;
    let mut answer = stored(&report);
    answer["persisted"] = Json::Bool(false);
    answer["meaning"] = Json::String(
        "a candidate from your examples, kept nowhere and read by no decision; the operator promotes rules, not you"
            .to_owned(),
    );
    Ok(answer)
}

fn write(state: &Path, report: &Report, took: std::time::Duration) -> Result<(), String> {
    let dir = state.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let id = report.id();
    let target = dir.join(format!("{id}.json"));
    let mut shown = stored(report);
    // Not part of the canonical text and so not of the id: it is how long this run took on this
    // machine, and the engine that wrote it. The same report from another run differs only here.
    shown["runtime"] = json!({
        "millis": u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
        "engine": env!("CARGO_PKG_VERSION"),
    });
    let text = serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?;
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
pub(crate) fn stored_clauses(
    model: &Model,
    state: &Path,
    id: &str,
) -> Result<(String, Vec<String>), String> {
    let (canonical, clauses) = checked_clauses(state, id)?;
    for text in &clauses {
        let clause = Clause::parse(text).map_err(|e| format!("a stored clause: {e}"))?;
        if model.knows(&clause.rule().head.pred) {
            return Err(format!(
                "the constitution now uses `{}`; a learned rule for it is refused",
                clause.rule().head.pred
            ));
        }
    }
    Ok((canonical, clauses))
}

/// As [`stored_clauses`] without the collision check: the id check and the canonical form only.
/// For a rule the operator already adopted, whose head the constitution of course uses.
pub(crate) fn checked_clauses(state: &Path, id: &str) -> Result<(String, Vec<String>), String> {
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

/// What `--validate-dataset` says about a dataset file: nothing is written.
///
/// # Errors
/// A file that cannot be read, is over the cap, or that the learner refuses (rule syntax in an atom,
/// a control character, a duplicate id, a contradiction, an arity clash).
pub fn validate_dataset(path: &Path) -> Result<Json, String> {
    let dataset = read_dataset(path)?;
    let sources: std::collections::BTreeMap<&str, (usize, usize)> = dataset
        .positives()
        .iter()
        .map(|e| (e.source().as_str(), (1, 0)))
        .chain(
            dataset
                .negatives()
                .iter()
                .map(|e| (e.source().as_str(), (0, 1))),
        )
        .fold(
            std::collections::BTreeMap::new(),
            |mut acc, (source, (p, n))| {
                let entry = acc.entry(source).or_insert((0, 0));
                entry.0 += p;
                entry.1 += n;
                acc
            },
        );
    Ok(json!({
        "valid": true,
        "version": dataset.version().as_str(),
        "background": dataset.background().len(),
        "positives": dataset.positives().len(),
        "negatives": dataset.negatives().len(),
        "unknowns": dataset.unknowns().len(),
        "constraints": dataset.constraints().len(),
        "meta": meta_json(dataset.meta()),
        "provenance": provenance_json(&dataset),
        "sources": sources.iter().map(|(s, (p, n))| json!({"source": s, "positives": p, "negatives": n})).collect::<Vec<_>>(),
        "next": "nothing was written; --import-dataset keeps it in the state directory, --learn trains on it",
    }))
}

fn meta_json(meta: &veritas_learn::Meta) -> Json {
    let mut out = serde_json::Map::new();
    for (key, value) in [
        ("name", &meta.name),
        ("version", &meta.version),
        ("domain", &meta.domain),
        ("task", &meta.task),
        ("license", &meta.license),
        ("background_version", &meta.background_version),
    ] {
        if let Some(v) = value {
            out.insert(key.to_owned(), json!(v.as_str()));
        }
    }
    Json::Object(out)
}

/// Examples by origin and review, and how many a person other than the author stands behind. All
/// of it is the dataset's own claim.
fn provenance_json(dataset: &Dataset) -> Json {
    let mut by_origin: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let (mut independent, mut stated, mut disputed) = (0usize, 0usize, 0usize);
    let all = dataset
        .positives()
        .iter()
        .chain(dataset.negatives())
        .chain(dataset.unknowns());
    let mut total = 0usize;
    for e in all {
        total += 1;
        if let Some(p) = e.provenance() {
            stated += 1;
            *by_origin.entry(p.origin.name()).or_default() += 1;
            independent += usize::from(p.independent());
            disputed += usize::from(p.review == veritas_learn::Review::Disputed);
        }
    }
    json!({
        "examples": total,
        "with_provenance": stated,
        "without_provenance": total - stated,
        "by_origin": by_origin,
        "independent": independent,
        "disputed": disputed,
        "claim": "provenance is what the author of the dataset wrote; the learner records it and nothing decides on it",
    })
}

pub(crate) fn read_dataset(path: &Path) -> Result<Dataset, String> {
    let text = read_capped(path, MAX_JSON_BYTES as u64, "dataset")?;
    Dataset::from_json(&text).map_err(|e| e.to_string())
}

/// Keep a validated dataset as `<state>/datasets/<version>.json`, the place `--export-dataset`
/// writes to. The name is the content's version, so importing the same dataset twice is the same
/// file. Only the bytes of the operator's own file are copied after the learner accepted them.
///
/// # Errors
/// As [`validate_dataset`], or a file that cannot be written.
pub fn import_dataset(state: &Path, path: &Path) -> Result<Json, String> {
    let text = read_capped(path, MAX_JSON_BYTES as u64, "dataset")?;
    let dataset = Dataset::from_json(&text).map_err(|e| e.to_string())?;
    let version = dataset.version().as_str().to_owned();
    let dir = state.join("datasets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let target = dir.join(format!("{version}.json"));
    let existed = target.is_file();
    if !existed {
        write_atomic(&target, &text)?;
    }
    Ok(json!({
        "version": version,
        "path": target.display().to_string(),
        "already_there": existed,
        "positives": dataset.positives().len(),
        "negatives": dataset.negatives().len(),
    }))
}

/// A stored report as an operator reads it, and as an agent may be shown it: the id check, the
/// clauses, aggregate metrics and what has been done with it (a proposal written). It carries no
/// example, id or atom: a report keeps counts, so the held-out answers are not in it.
///
/// # Errors
/// An id that is not 64 hex digits, or a report that is missing or fails its id check.
pub fn status(state: &Path, id: &str) -> Result<Json, String> {
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("a report id is 64 lowercase hex digits".to_owned());
    }
    let report = read_one(&state.join(DIR), &format!("{id}.json"));
    if report["valid"] != true {
        return Err(format!(
            "report {id} is not a valid stored report: {}",
            report["why"].as_str().unwrap_or("not found")
        ));
    }
    let summary = &report["summary"];
    let proposals = state.join(PROPOSALS);
    Ok(json!({
        "report": id,
        "valid": true,
        "dataset": summary["dataset"],
        "clauses": summary["hypothesis"],
        "train": summary["train"],
        "holdout": summary["holdout"],
        "holdout_warning": summary["holdout_warning"],
        "exhausted": summary["exhausted"],
        "rejected": summary["rejected"],
        "proposal_written": proposals.join(format!("{id}.md")).is_file(),
        "next": "a reading of a stored report; nothing was written, promoted or added to the constitution",
    }))
}

/// Most derivations of each kind checked by `audit`; the rest are counted, not checked.
const AUDIT_PROOFS: usize = 500;
/// Most example ids listed in an audit, per list.
const AUDIT_IDS: usize = 20;

/// Greatest common divisor, to put a ratio in lowest terms the way `veritas-calc` does.
fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// A ratio from the metrics against the same ratio computed by `veritas-calc`. They are two
/// implementations of one number, so a disagreement is a defect in one of them.
fn exact(num: usize, den: usize) -> Json {
    if den == 0 {
        return Json::Null;
    }
    let by_calc = veritas_calc::call("rational.div", &[num.to_string(), den.to_string()])
        .ok()
        .and_then(|got| got.first().cloned());
    let (n, d) = (num as u64, den as u64);
    let g = gcd(n, d).max(1);
    // `veritas-calc` writes a whole number without its denominator.
    let by_hand = if d / g == 1 {
        (n / g).to_string()
    } else {
        format!("{}/{}", n / g, d / g)
    };
    json!({"calc": by_calc, "counts": by_hand, "agree": by_calc.as_deref() == Some(by_hand.as_str())})
}

/// Look at a stored report's hypothesis on a dataset, example by example, and check what it
/// derives. Nothing is written.
///
/// - Every positive example the hypothesis derives, and every negative it also derives, has its
///   derivation taken from `veritas-infer` and checked by `veritas-proof`, which shares no code
///   with the engine (up to `AUDIT_PROOFS` of each kind; the rest are counted as not checked).
/// - Positives it does not derive are the incomplete coverage; negatives it does derive are the
///   conflicts between the rule and a label, each listed by id (up to `AUDIT_IDS`). The count of
///   conflicts is set beside the allowance the search ran under: within it they are permitted
///   training errors, past it the outcome is one the search did not accept (`prohibited`).
/// - Precision and recall are computed twice, from the counts and by `veritas-calc`, and the two
///   must agree.
///
/// This is an operator's command: ids of examples appear in the answer, which a report itself
/// never keeps.
///
/// # Errors
/// As [`evaluate_stored`], without the collision check on heads (a rule already adopted is
/// audited too), and a dataset the program built from it cannot be solved within the default
/// budget.
pub fn audit_stored(state: &Path, id: &str, dataset: &Path) -> Result<Json, String> {
    let (canonical, texts) = checked_clauses(state, id)?;
    if texts.is_empty() {
        return Err("the report learned no clause; there is nothing to audit".to_owned());
    }
    let data = read_dataset(dataset)?;
    let clauses = texts
        .iter()
        .map(|t| Clause::parse(t).map_err(|e| format!("a stored clause: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let limits = SearchLimits::default().solve;
    // Arity and budget problems are refused here, by name, before anything is read as coverage.
    let coverage = evaluate(&data, &clauses, limits).map_err(|e| e.to_string())?;
    let mut source = String::new();
    for fact in data.background() {
        source.push_str(fact.as_str());
        source.push_str(".\n");
    }
    for text in &texts {
        source.push_str(text);
        source.push('\n');
    }
    let model = veritas_infer::Program::parse(&source)
        .and_then(|program| program.solve(limits))
        .map_err(|e| e.to_string())?;

    let derived = |examples: &[veritas_learn::Example], held: &[bool]| {
        let (mut checked, mut skipped) = (0usize, 0usize);
        let mut failures: Vec<Json> = Vec::new();
        for (example, _) in examples.iter().zip(held).filter(|(_, held)| **held) {
            if checked >= AUDIT_PROOFS {
                skipped += 1;
                continue;
            }
            checked += 1;
            let verdict = match model.explain(example.atom().as_str()) {
                Ok(Some(graph)) => crate::check_proof(&model, &graph).map(|_| ()),
                Ok(None) => Err(
                    "the model has no derivation of what the coverage says it derives".to_owned(),
                ),
                Err(e) => Err(e.to_string()),
            };
            if let Err(why) = verdict {
                failures.push(json!({"example": example.id().as_str(), "why": why}));
            }
        }
        (checked, skipped, failures)
    };
    let (pos_checked, pos_skipped, pos_failed) = derived(data.positives(), coverage.positives());
    let (neg_checked, neg_skipped, neg_failed) = derived(data.negatives(), coverage.negatives());
    let ids = |examples: &[veritas_learn::Example], held: &[bool], want: bool| -> Vec<String> {
        examples
            .iter()
            .zip(held)
            .filter(|(_, h)| **h == want)
            .map(|(e, _)| e.id().as_str().to_owned())
            .take(AUDIT_IDS)
            .collect()
    };
    let derived_unknowns: Vec<String> = data
        .unknowns()
        .iter()
        .filter(|u| model.holds(u.atom().as_str()).unwrap_or(false))
        .map(|u| u.id().as_str().to_owned())
        .collect();
    let metrics_now = coverage.metrics();
    let (allowed, _) = crate::candidate::acceptance(&canonical);
    let allowed = usize::try_from(allowed).unwrap_or(usize::MAX);
    let conflicts = metrics_now.false_positives;
    let violations = coverage.violations();
    let proof_failures = pos_failed.len() + neg_failed.len();
    Ok(json!({
        "report": id,
        "dataset": data.version().as_str(),
        "metrics": metrics(&metrics_now),
        "exact": {
            "precision": exact(metrics_now.true_positives, metrics_now.true_positives + metrics_now.false_positives),
            "recall": exact(metrics_now.true_positives, metrics_now.true_positives + metrics_now.false_negatives),
        },
        "incomplete_coverage": {
            "positives_not_derived": metrics_now.false_negatives,
            "examples": ids(data.positives(), coverage.positives(), false),
        },
        "unknowns": {
            "declared": data.unknowns().len(),
            "derived": derived_unknowns.len(),
            "examples": derived_unknowns.iter().take(AUDIT_IDS).collect::<Vec<_>>(),
            "meaning": "atoms the dataset calls unknown, not negative: a rule deriving one is an open question for the author, and no count above includes it",
        },
        "hard_constraints": {
            "held": data.constraints().len(),
            "violations": violations,
            "status": if violations == 0 { "respected" } else { "prohibited" },
        },
        "conflicts_with_labels": {
            "negatives_derived": conflicts,
            "allowed_by_the_search": allowed,
            "status": if conflicts <= allowed { "permitted_training_errors" } else { "prohibited" },
            "examples": ids(data.negatives(), coverage.negatives(), true),
        },
        "derivations": {
            "positives_checked": pos_checked, "positives_not_checked": pos_skipped,
            "negatives_derived_checked": neg_checked, "negatives_derived_not_checked": neg_skipped,
            "rejected_by_veritas_proof": pos_failed.into_iter().chain(neg_failed).collect::<Vec<_>>(),
            "all_checked_ok": proof_failures == 0,
            "independence": "each derivation was checked by veritas-proof, which shares no code with the engine; negated premises were confirmed only against the model that produced them",
        },
        "next": "a reading for you; nothing was written, promoted or added to the constitution",
    }))
}

/// What `doctor` says about learning: reports and datasets in the state directory, proposals, and
/// learned files in the constitution. Each line is `(level, text)` with level `ok`, `note` or
/// `WARN`. Learning is optional, so none of this fails `doctor` or a server: a damaged report or
/// dataset is named, never trusted, and the required checks go on without it.
#[must_use]
pub fn health(state: Option<&Path>, constitution: &Path) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let Some(state) = state else {
        out.push((
            "note",
            "no state directory: no reports, datasets or proposals".to_owned(),
        ));
        return out;
    };
    let reports = list(state);
    let invalid: Vec<&str> = reports
        .iter()
        .filter(|r| r["valid"] != true)
        .filter_map(|r| r["file"].as_str())
        .collect();
    out.push((
        if invalid.is_empty() { "ok" } else { "WARN" },
        format!(
            "reports: {} valid, {} invalid{}",
            reports.len() - invalid.len(),
            invalid.len(),
            if invalid.is_empty() {
                String::new()
            } else {
                format!(" ({}); they are never read as reports", invalid.join(", "))
            }
        ),
    ));
    let datasets = state.join("datasets");
    let mut names: Vec<String> = std::fs::read_dir(&datasets)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    names.truncate(LIST_LIMIT);
    let bad: Vec<&String> = names
        .iter()
        .filter(|name| {
            let path = datasets.join(name);
            let version_ok = read_dataset(&path)
                .map(|d| format!("{}.json", d.version().as_str()) == **name)
                .unwrap_or(false);
            !version_ok
        })
        .collect();
    out.push((
        if bad.is_empty() { "ok" } else { "WARN" },
        format!(
            "datasets: {} stored, {} not valid or not under their version{}",
            names.len(),
            bad.len(),
            if bad.is_empty() {
                String::new()
            } else {
                format!(
                    " ({})",
                    bad.iter()
                        .map(|n| n.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        ),
    ));
    let proposals = std::fs::read_dir(state.join(PROPOSALS))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".md"))
        .count();
    out.push(("note", format!("proposals written: {proposals}")));
    let adopted = std::fs::read_dir(constitution)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("LEARNED_") && name.ends_with(".md")
        })
        .count();
    out.push((
        "note",
        format!(
            "learned files in the constitution: {adopted} (only the operator adds or removes them)"
        ),
    ));
    let budget = agent_limits();
    out.push((
        "note",
        format!(
            "the agent's `learn` budget is fixed: {} candidates, {} solves, {} steps each; it reads no file and writes nothing",
            budget.max_candidates, budget.max_evaluations, budget.solve.max_steps
        ),
    ));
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
    measure(id, &canonical, &texts, dataset)
}

/// The measurement itself, for clauses already checked by the caller.
pub(crate) fn measure(
    id: &str,
    canonical: &str,
    texts: &[String],
    dataset: &Path,
) -> Result<Json, String> {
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
        "constraints": {"held": dataset.constraints().len(), "violations": coverage.violations()},
        "next": "a measurement for you to read; nothing was written, promoted or added to the constitution",
    }))
}
