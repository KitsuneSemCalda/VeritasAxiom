//! A proposed rule, tried offline on reviewed operational cases before the operator decides.
//!
//! The cases come from `learned export-reviewed`: decisions the operator reviewed against what
//! happened afterwards, with the target holding for a decision that was an error. A proposed rule
//! derives the target for the cases it would flag. Against the current rules, which flag nothing
//! (the constitution never derives a name only a learned rule may use), each case falls in one
//! group:
//!
//! - **corrected**: an error the rule flags;
//! - **regression**: a decision that held up and the rule flags anyway;
//! - **unchanged**: not flagged, split into errors it misses and decisions it leaves right;
//! - **insufficient evidence**: the review left it unlabeled, so no reading of it is claimed.
//!
//! Nothing is applied: a rule changes a decision only when the operator adds its proposal to the
//! constitution and regenerates the manifest, and this reads and writes neither the constitution
//! nor the record of decisions. Each replay is kept as an estimate under `replays/`, so that after
//! adoption the same rule can be measured on later cases and set beside what was predicted.
//!
//! Validation cases may be replayed as often as the operator likes while a proposal is changed.
//! Test cases stay sealed until the proposal is frozen, which here means `--promote-learned` has
//! written it. That is a guard against the operator tuning on the test cases without meaning to,
//! not a boundary against anyone else, who cannot run this command at all.

use std::path::Path;

use serde_json::{Value as Json, json};
use veritas_learn::{SearchLimits, evaluate};

use crate::learned;

const DIR: &str = "replays";
const LIST: usize = 20;
const KEPT_SHOWN: usize = 200;
const KEPT_BYTES: u64 = 64 * 1024;

fn partition(dataset: &veritas_learn::Dataset) -> Result<&'static str, String> {
    let meta = dataset.meta();
    let name = meta.name.as_ref().map(veritas_learn::Label::as_str);
    let operational = meta.domain.as_ref().map(veritas_learn::Label::as_str) == Some("operational");
    match (operational, name) {
        (true, Some("operational-validation")) => Ok("validation"),
        (true, Some("operational-test")) => Ok("test"),
        (true, Some("operational-training")) => Err(
            "these are training cases: a rule fitted on them says nothing about them".to_owned(),
        ),
        _ => Err(
            "not a reviewed operational dataset: export one with `--learned export-reviewed`"
                .to_owned(),
        ),
    }
}

fn exact(num: usize, den: usize) -> Json {
    json!({"num": num, "den": den})
}

struct Counts {
    corrected: Vec<String>,
    regressions: Vec<String>,
    still_wrong: usize,
    still_right: usize,
    insufficient: usize,
    errors: usize,
    right: usize,
}

fn count(
    data: &veritas_learn::Dataset,
    rule: &[veritas_learn::Clause],
) -> Result<(Counts, usize), String> {
    let coverage =
        evaluate(data, rule, SearchLimits::default().solve).map_err(|e| e.to_string())?;
    let ids = |examples: &[veritas_learn::Example], held: &[bool], want: bool| -> Vec<String> {
        examples
            .iter()
            .zip(held)
            .filter(|(_, h)| **h == want)
            .map(|(e, _)| e.id().as_str().to_owned())
            .collect()
    };
    let corrected = ids(data.positives(), coverage.positives(), true);
    let regressions = ids(data.negatives(), coverage.negatives(), true);
    Ok((
        Counts {
            still_wrong: data.positives().len() - corrected.len(),
            still_right: data.negatives().len() - regressions.len(),
            insufficient: data.unknowns().len(),
            errors: data.positives().len(),
            right: data.negatives().len(),
            corrected,
            regressions,
        },
        coverage.violations(),
    ))
}

/// The outcome the record holds for a decision, read back from the dataset's own facts.
fn recorded(data: &veritas_learn::Dataset, id: &str) -> Option<String> {
    let suffix = format!("({id})");
    data.background()
        .iter()
        .filter_map(|f| f.as_str().strip_suffix(&suffix)?.strip_prefix("outcome_"))
        .map(str::to_owned)
        .next()
}

fn changed(data: &veritas_learn::Dataset, ids: &[String]) -> Vec<Json> {
    ids.iter()
        .take(LIST)
        .map(|id| json!({"decision": id, "recorded_outcome": recorded(data, id)}))
        .collect()
}

/// Replay report `id` on the reviewed cases in `dataset` and keep the estimate.
///
/// # Errors
/// As [`learned::checked_clauses`] for the report; a dataset that is not a reviewed operational
/// one, one of training cases, or a test partition while the report has no proposal yet; a dataset
/// the learner refuses or cannot solve within the default budget; an estimate that cannot be kept.
pub fn run(state: &Path, id: &str, dataset: &Path) -> Result<Json, String> {
    let (_, texts) = learned::checked_clauses(state, id)?;
    if texts.is_empty() {
        return Err("the report learned no clause; there is nothing to replay".to_owned());
    }
    let data = learned::read_dataset(dataset)?;
    let part = partition(&data)?;
    if part == "test" && crate::candidate::proposal_digest(state, id).is_none() {
        return Err(format!(
            "the test cases are sealed until the proposal is frozen: run `--promote-learned {id}` first, then replay them once"
        ));
    }
    let clauses = texts
        .iter()
        .map(|t| veritas_learn::Clause::parse(t).map_err(|e| format!("a stored clause: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let (now, violations) = count(&data, &clauses)?;
    let estimate = json!({
        "report": id,
        "partition": part,
        "dataset": data.version().as_str(),
        "cases": {"errors": now.errors, "held_up": now.right, "insufficient_evidence": now.insufficient},
        "corrected": now.corrected.len(),
        "regressions": now.regressions.len(),
        "unchanged": {"still_wrong": now.still_wrong, "still_right": now.still_right},
        "corrected_cases": changed(&data, &now.corrected),
        "regression_cases": changed(&data, &now.regressions),
    });
    let dir = state.join(DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{id}-{part}.json"));
    let temporary = dir.join(format!("{id}-{part}.json.tmp"));
    std::fs::write(&temporary, estimate.to_string())
        .map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(json!({
        "report": id,
        "partition": part,
        "dataset": data.version().as_str(),
        "current_rules": {
            "corrected": 0, "regressions": 0,
            "unchanged": now.errors + now.right,
            "insufficient_evidence": now.insufficient,
            "meaning": "the constitution flags none of these cases as errors",
        },
        "proposed": {
            "corrected": now.corrected.len(),
            "regressions": now.regressions.len(),
            "unchanged": {"still_wrong": now.still_wrong, "still_right": now.still_right},
            "insufficient_evidence": now.insufficient,
            "corrected_cases": changed(&data, &now.corrected),
            "regression_cases": changed(&data, &now.regressions),
            "hard_constraint_violations": violations,
        },
        "effect": "a flagged case is one the rule says should not have passed as it did: once the operator adds the proposal to the constitution and regenerates the manifest, a decision like it would be asked or refused instead. Nothing here changed a decision or the constitution.",
        "evidence": "insufficient_evidence are decisions the review left unlabeled (no outcome, an ambiguous match, a result nobody judged, a run nobody monitored); no reading of them is claimed",
        "estimate_kept": path,
        "next": "after adoption, `--learned follow-up --report <id> --on <later reviewed dataset>` sets what happened beside this estimate",
    }))
}

/// The estimates kept, for the Observatory: counts, and the cases a rule changed. For the test
/// partition only the counts: which held-out cases a rule got right is an answer to them.
#[must_use]
pub fn list(state: &Path) -> Vec<Json> {
    let Ok(entries) = std::fs::read_dir(state.join(DIR)) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    files
        .iter()
        .take(KEPT_SHOWN)
        .filter_map(|path| {
            let meta = std::fs::symlink_metadata(path).ok()?;
            if !meta.is_file() || meta.len() > KEPT_BYTES {
                return None;
            }
            let kept: Json = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
            let sealed = kept["partition"] != "validation";
            let mut shown = serde_json::Map::new();
            for key in [
                "report",
                "partition",
                "dataset",
                "cases",
                "corrected",
                "regressions",
                "unchanged",
            ] {
                shown.insert(key.to_owned(), kept[key].clone());
            }
            if sealed {
                shown.insert("cases_hidden".to_owned(), Json::Bool(true));
            } else {
                for key in ["corrected_cases", "regression_cases"] {
                    shown.insert(key.to_owned(), kept[key].clone());
                }
            }
            Some(Json::Object(shown))
        })
        .collect()
}

/// Set a rule's estimate beside what it did on later reviewed cases of the same partition.
///
/// # Errors
/// As [`run`], and no estimate kept for this report and partition.
pub fn follow_up(state: &Path, id: &str, dataset: &Path) -> Result<Json, String> {
    let (_, texts) = learned::checked_clauses(state, id)?;
    let data = learned::read_dataset(dataset)?;
    let part = partition(&data)?;
    let kept = state.join(DIR).join(format!("{id}-{part}.json"));
    let estimate: Json = std::fs::read_to_string(&kept)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .ok_or_else(|| {
            format!("no estimate kept for {id} on {part} cases: replay it before it is adopted")
        })?;
    if estimate["dataset"] == data.version().as_str() {
        return Err(
            "this is the dataset the estimate was made on; give the cases decided afterwards"
                .to_owned(),
        );
    }
    let clauses = texts
        .iter()
        .map(|t| veritas_learn::Clause::parse(t).map_err(|e| format!("a stored clause: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let (now, _) = count(&data, &clauses)?;
    let was = |key: &str| estimate[key].as_u64().unwrap_or(0) as usize;
    let (e_corrected, e_regressions) = (was("corrected"), was("regressions"));
    let e_errors = estimate["cases"]["errors"].as_u64().unwrap_or(0) as usize;
    let e_right = estimate["cases"]["held_up"].as_u64().unwrap_or(0) as usize;
    // a/b > c/d without division.
    let more = |a: usize, b: usize, c: usize, d: usize| b > 0 && d > 0 && a * d > c * b;
    let enough = e_errors > 0 && e_right > 0 && now.errors > 0 && now.right > 0;
    Ok(json!({
        "report": id,
        "partition": part,
        "estimated_on": estimate["dataset"],
        "observed_on": data.version().as_str(),
        "corrected": {"estimated": exact(e_corrected, e_errors), "observed": exact(now.corrected.len(), now.errors)},
        "regressions": {"estimated": exact(e_regressions, e_right), "observed": exact(now.regressions.len(), now.right)},
        "insufficient_evidence": now.insufficient,
        "fewer_errors_corrected_than_estimated": more(e_corrected, e_errors, now.corrected.len(), now.errors),
        "more_regressions_than_estimated": more(now.regressions.len(), now.right, e_regressions, e_right),
        "readable": enough,
        "reading": if enough {
            "the two sets differ in size and in cases: a difference of a few cases is not evidence"
        } else {
            "one of the two sets has no errors or no decisions that held up, so a rate cannot be compared"
        },
        "next": "reviewed cases for the next dataset version come from `--learned export-reviewed`; nothing was changed",
    }))
}
