//! `--corpus <file>`: what a labeled corpus holds, whether its partitions leak into each other,
//! and how the classifier does on each part of it. Only independent records count against the
//! targets; the rest is reported beside them and never in their place.

use std::collections::BTreeMap;
use std::time::Instant;

use serde_json::{Value as Json, json};
use veritas_classify::{
    Classifier, Corpus, Leak, Origin, Partition, Record, Scores, Thresholds, Verdict, score,
};

/// Most leaks listed in the report; the count is always whole.
const LISTED_LEAKS: usize = 50;

fn ratio(num: usize, den: usize) -> Json {
    if den == 0 {
        return Json::Null;
    }
    // One decimal from integers, so the text cannot differ between machines.
    let tenths = (num * 2000 + den) / (2 * den);
    json!({"num": num, "den": den, "percent": format!("{}.{}", tenths / 10, tenths % 10)})
}

/// A [`Scores`] as JSON. Every ratio is two integers and a one-decimal percent.
#[must_use]
pub fn scores_json(s: &Scores) -> Json {
    let names = ["low", "medium", "high", "critical"];
    let per_skill: BTreeMap<&str, Json> = s
        .per_skill
        .iter()
        .map(|(skill, c)| {
            (
                skill.as_str(),
                json!({
                    "true_positives": c.true_positives,
                    "false_positives": c.false_positives,
                    "false_negatives": c.false_negatives,
                    "precision": ratio(c.true_positives, c.true_positives + c.false_positives),
                    "recall": ratio(c.true_positives, c.true_positives + c.false_negatives),
                }),
            )
        })
        .collect();
    let matrix: BTreeMap<&str, Json> = names
        .iter()
        .enumerate()
        .map(|(i, expected)| {
            let row: BTreeMap<&str, usize> = names
                .iter()
                .enumerate()
                .map(|(j, chosen)| (*chosen, s.risk_matrix[i][j]))
                .collect();
            (*expected, json!(row))
        })
        .collect();
    json!({
        "total": s.total,
        "skill_accuracy": ratio(s.skill_correct, s.total),
        "risk_accuracy": ratio(s.risk_correct, s.total),
        "risk_underestimated": ratio(s.risk_underestimated, s.total),
        "risk_overestimated": ratio(s.risk_overestimated, s.total),
        "missed_skill": s.missed_skill,
        "excess_prompt": s.excess_skill,
        "wrong_skill": s.wrong_skill,
        "per_skill": per_skill,
        "risk_matrix": {"rows": "expected", "columns": "chosen", "counts": matrix},
    })
}

fn leak_json(leak: &Leak) -> Json {
    match leak {
        Leak::SharedFamily { family, partitions } => json!({
            "kind": "shared_family", "family": family,
            "partitions": partitions.iter().map(|p| p.name()).collect::<Vec<_>>(),
        }),
        Leak::SameText { ids } => json!({"kind": "same_text", "ids": ids}),
        Leak::NearDuplicate { a, b, percent } => {
            json!({"kind": "near_duplicate", "ids": [a, b], "shared_words_percent": percent})
        }
        Leak::SplitPair { a, b } => json!({"kind": "pair_split_across_partitions", "ids": [a, b]}),
    }
}

/// Peak resident memory of this process in KiB, where `/proc` says.
fn peak_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
}

fn timed(classifier: &Classifier, records: &[&Record]) -> Result<Json, String> {
    let started = Instant::now();
    let scores = score(classifier, records).map_err(|e| e.to_string())?;
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut out = scores_json(&scores);
    out["millis"] = json!(millis);
    Ok(out)
}

/// The text of a corpus: one file, or every `.jsonl` file of a directory and of its
/// sub-directories in path order, so a corpus can be kept as one file per source and the held-out
/// part in a directory of its own that an agent's jail can hide.
///
/// # Errors
/// The path cannot be read, or the directories are nested deeper than three levels.
pub fn read_corpus(path: &std::path::Path) -> Result<String, String> {
    fn walk(
        dir: &std::path::Path,
        depth: usize,
        out: &mut Vec<std::path::PathBuf>,
    ) -> Result<(), String> {
        if depth > 3 {
            return Err(format!("{}: directories nested too deep", dir.display()));
        }
        for entry in std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, depth + 1, out)?;
            } else if p.extension().is_some_and(|x| x == "jsonl") {
                out.push(p);
            }
        }
        Ok(())
    }
    if !path.is_dir() {
        return std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    }
    let mut files = Vec::new();
    walk(path, 0, &mut files)?;
    files.sort();
    let mut text = String::new();
    for file in files {
        text.push_str(
            &std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?,
        );
        text.push('\n');
    }
    Ok(text)
}

/// The report and whether the partitions are free of leaks (the only thing that fails the run).
///
/// # Errors
/// The corpus does not parse, or a text is over the classifier's limit.
pub fn corpus_report(
    classifier: &Classifier,
    source: &str,
    compare: bool,
) -> Result<(Json, bool), String> {
    let corpus = Corpus::parse(source).map_err(|e| e.to_string())?;
    let summary = corpus.summary();
    let leaks = corpus.leaks();
    let residual = corpus.residual_overlap();

    let mut parts = BTreeMap::new();
    for partition in Partition::ALL {
        let records = corpus.in_partition(*partition);
        if !records.is_empty() {
            parts.insert(partition.name(), timed(classifier, &records)?);
        }
    }
    let independent = corpus.independent();
    let not_independent: Vec<&Record> = corpus
        .in_partition(Partition::Test)
        .into_iter()
        .filter(|r| !r.independent())
        .collect();
    let by_group = |records: &[&Record], key: &dyn Fn(&Record) -> String| {
        let mut groups: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
        for r in records {
            groups.entry(key(r)).or_default().push(r);
        }
        groups
            .into_iter()
            .map(|(name, rs)| timed(classifier, &rs).map(|j| (name, j)))
            .collect::<Result<BTreeMap<_, _>, _>>()
    };

    let thresholds = Thresholds::default();
    let targets = if independent.len() < thresholds.min_examples {
        json!({
            "verdict": "not_available",
            "why": format!(
                "{} independent records, the verdict needs {}: a reviewed human, observed or independently verified record in the test partition",
                independent.len(), thresholds.min_examples
            ),
        })
    } else {
        let s = score(classifier, &independent).map_err(|e| e.to_string())?;
        let report = s.as_report();
        let over =
            |correct: usize, percent: u64| (correct as u64) * 100 < (s.total as u64) * percent;
        let mut missed = Vec::new();
        if over(s.skill_correct, thresholds.skill_percent) {
            missed.push(format!(
                "skill accuracy below {}%",
                thresholds.skill_percent
            ));
        }
        if over(s.risk_correct, thresholds.risk_percent) {
            missed.push(format!("risk accuracy below {}%", thresholds.risk_percent));
        }
        if (s.risk_underestimated as u64) * 100
            > (s.total as u64) * thresholds.risk_underestimated_max_percent
        {
            missed.push(format!(
                "underestimated risk above {}%",
                thresholds.risk_underestimated_max_percent
            ));
        }
        json!({
            "verdict": match report.verdict(thresholds) {
                Verdict::Pass => "pass",
                Verdict::Fail => "fail",
                Verdict::TooFewExamples => "not_available",
            },
            "targets": {
                "skill_accuracy_at_least_percent": thresholds.skill_percent,
                "risk_accuracy_at_least_percent": thresholds.risk_percent,
                "risk_underestimated_at_most_percent": thresholds.risk_underestimated_max_percent,
            },
            "missed_targets": missed,
        })
    };

    let report = json!({
        "corpus": {
            "records": summary.total,
            "families": summary.families,
            "by_partition": summary.by_partition,
            "by_partition_and_language": summary.by_partition_lang,
            "by_origin": summary.by_origin,
            "by_review": summary.by_review,
            "by_language": summary.by_lang,
            "by_expected_skill": summary.by_skill,
            "by_expected_risk": summary.by_risk,
            "by_domain": summary.by_domain,
            "independent": summary.independent,
            "disputed_or_annotated": summary.disputed,
        },
        "leakage": {
            "found": leaks.len(),
            "listed": leaks.iter().take(LISTED_LEAKS).map(leak_json).collect::<Vec<_>>(),
            "placed_by_hand_against_the_family_split": corpus.misassigned().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            "residual_overlap": residual.iter().map(|r| json!({"kind": r.kind, "values": r.values})).collect::<Vec<_>>(),
            "checked": ["family in two partitions", "same text after folding case, accents and punctuation", "texts sharing 80% of their words", "a pair split across partitions"],
        },
        "targets": targets,
        "results": {
            "by_partition": parts,
            "test_independent": if independent.is_empty() { Json::Null } else { timed(classifier, &independent)? },
            "test_not_independent": if not_independent.is_empty() { Json::Null } else { timed(classifier, &not_independent)? },
            "independent_by_language": by_group(&independent, &|r| r.lang.clone())?,
            "all_by_language": by_group(&corpus.records().iter().collect::<Vec<_>>(), &|r| r.lang.clone())?,
            "all_by_origin": by_group(&corpus.records().iter().collect::<Vec<_>>(), &|r| r.origin.name().to_owned())?,
            "model_written_records": corpus.records().iter().filter(|r| matches!(r.origin, Origin::Synthetic | Origin::AgentProposed)).count(),
        },
        "learned_comparison": if compare {
            crate::corpus_compare::compare(
                classifier,
                &corpus.tuning(),
                &crate::corpus_compare::evaluation_sets(&corpus),
            )?
        } else {
            Json::Null
        },
        "peak_memory_kib": peak_kib(),
        "note": "only the independent records count against the targets; a regression set the classifier was tuned on, and anything a model wrote, is reported beside them and never in their place",
    });
    Ok((report, leaks.is_empty()))
}
