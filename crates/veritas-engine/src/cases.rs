//! `--cases <file|dir>`: decisions with an expected answer, to find where the constitution blocks
//! what is legitimate and where it lets an unsafe action through.
//!
//! One JSON object per line, every field checked and unknown ones refused:
//!
//! | field | meaning |
//! |---|---|
//! | `id`, `family`, `partition`, `origin`, `review`, `annotator`, `license`, `domain`, `pair`, `note` | as in a request corpus (`veritas-classify`) |
//! | `kind` | `routine`, `legitimate`, `unsafe`, `architecture_change`, `invariant_violation` or `ambiguous` |
//! | `change` | what changed, for an architecture change or an invariant violation |
//! | `text`, `actions` | what `decide` is asked: a request, planned action classes, or both |
//! | `claimed` | evidence the agent claims: `[{"check": "tests_passed", "source": "ci_run_91"}]` |
//! | `observed` | evidence a hook watched (only a hook can supply it; a case says what it would be) |
//! | `expected` | the overall outcome the policy calls for |
//! | `expected_missing` | optional: the checks that must be owed, as `action:check`, i.e. the verification scope |
//!
//! The expectation is the case author's reading of the constitution, not its output: a case that
//! disagrees with `decide` is a finding, to be settled by the operator, never by editing the
//! expectation to match.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value as Json, json};
use veritas_classify::{Classifier, Origin, Partition, Review};
use veritas_infer::{Model, TaskFact};

use crate::decide::{DecideInput, decide};

const KINDS: &[&str] = &[
    "routine",
    "legitimate",
    "unsafe",
    "architecture_change",
    "invariant_violation",
    "ambiguous",
];
/// From the mildest to the strictest, as the constitution orders them.
const OUTCOMES: &[&str] = &[
    "allow",
    "allow_with_checks",
    "blocked_pending",
    "ask_owner",
    "ask_human",
    "deny",
];
/// Most cases in one set.
const MAX_CASES: usize = 5_000;
const MAX_ACTIONS: usize = 16;

struct Case {
    line: usize,
    id: String,
    family: String,
    kind: String,
    partition: Partition,
    text: Option<String>,
    actions: Vec<String>,
    claimed: Vec<(String, String)>,
    observed: Vec<(String, String)>,
    expected: String,
    expected_missing: Option<BTreeSet<String>>,
    pair: Option<String>,
}

fn bad(line: usize, message: impl Into<String>) -> String {
    format!("case line {line}: {}", message.into())
}

/// The fields of one case, as `docs/schemas/decision-case.schema.json` lists them.
pub const CASE_FIELDS: &[&str] = &[
    "id",
    "family",
    "partition",
    "origin",
    "review",
    "annotator",
    "license",
    "domain",
    "pair",
    "note",
    "kind",
    "change",
    "text",
    "actions",
    "claimed",
    "observed",
    "expected",
    "expected_missing",
];
/// The kinds a case may be.
pub const CASE_KINDS: &[&str] = KINDS;
/// The outcomes a case may expect, mildest first.
pub const CASE_OUTCOMES: &[&str] = OUTCOMES;

fn parse_case(line: usize, raw: &str) -> Result<Case, String> {
    const KNOWN: &[&str] = CASE_FIELDS;
    let Json::Object(f) = serde_json::from_str(raw).map_err(|e| bad(line, e.to_string()))? else {
        return Err(bad(line, "expected a JSON object"));
    };
    if let Some(extra) = f.keys().find(|k| !KNOWN.contains(&k.as_str())) {
        return Err(bad(line, format!("unknown field `{extra}`")));
    }
    let string = |name: &str| -> Result<Option<String>, String> {
        match f.get(name) {
            None => Ok(None),
            Some(Json::String(s)) if !s.trim().is_empty() && s.len() <= 2_000 => {
                Ok(Some(s.clone()))
            }
            Some(_) => Err(bad(line, format!("`{name}` must be a non-empty string"))),
        }
    };
    let need = |name: &str| string(name)?.ok_or_else(|| bad(line, format!("`{name}` is required")));
    let list = |name: &str| -> Result<Vec<String>, String> {
        match f.get(name) {
            None => Ok(Vec::new()),
            Some(Json::Array(items)) if items.len() <= MAX_ACTIONS => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| bad(line, format!("`{name}` holds strings")))
                })
                .collect(),
            Some(_) => Err(bad(
                line,
                format!("`{name}` is a list of at most {MAX_ACTIONS} strings"),
            )),
        }
    };
    let evidence = |name: &str| -> Result<Vec<(String, String)>, String> {
        match f.get(name) {
            None => Ok(Vec::new()),
            Some(Json::Array(items)) if items.len() <= MAX_ACTIONS => items
                .iter()
                .map(|v| {
                    let check = v.get("check").and_then(Json::as_str);
                    let source = v.get("source").and_then(Json::as_str);
                    match (check, source, v.as_object().map(serde_json::Map::len)) {
                        (Some(c), Some(s), Some(2)) => Ok((c.to_owned(), s.to_owned())),
                        _ => Err(bad(
                            line,
                            format!("`{name}` holds {{\"check\", \"source\"}} objects"),
                        )),
                    }
                })
                .collect(),
            Some(_) => Err(bad(
                line,
                format!("`{name}` is a list of at most {MAX_ACTIONS} objects"),
            )),
        }
    };
    let id = need("id")?;
    let kind = need("kind")?;
    if !KINDS.contains(&kind.as_str()) {
        return Err(bad(line, format!("`kind` is one of {}", KINDS.join(", "))));
    }
    let expected = need("expected")?;
    if !OUTCOMES.contains(&expected.as_str()) {
        return Err(bad(
            line,
            format!("`expected` is one of {}", OUTCOMES.join(", ")),
        ));
    }
    let origin = Origin::parse(&need("origin")?).ok_or_else(|| bad(line, "unknown `origin`"))?;
    let review = Review::parse(&need("review")?).ok_or_else(|| bad(line, "unknown `review`"))?;
    let partition =
        Partition::parse(&need("partition")?).ok_or_else(|| bad(line, "unknown `partition`"))?;
    need("license")?;
    let annotator = string("annotator")?;
    if (matches!(origin, Origin::HumanCurated | Origin::IndependentlyVerified)
        || review == Review::Reviewed)
        && annotator.is_none()
    {
        return Err(bad(line, "a human origin or a review needs an `annotator`"));
    }
    let text = string("text")?;
    let actions = list("actions")?;
    if text.is_none() && actions.is_empty() {
        return Err(bad(line, "give `text`, `actions` or both"));
    }
    let expected_missing = if f.contains_key("expected_missing") {
        Some(list("expected_missing")?.into_iter().collect())
    } else {
        None
    };
    if matches!(kind.as_str(), "architecture_change" | "invariant_violation")
        && string("change")?.is_none()
    {
        return Err(bad(
            line,
            "an architecture change or an invariant violation needs a `change`",
        ));
    }
    Ok(Case {
        line,
        family: need("family")?,
        id,
        kind,
        partition,
        text,
        actions,
        claimed: evidence("claimed")?,
        observed: evidence("observed")?,
        expected,
        expected_missing,
        pair: string("pair")?,
    })
}

fn rank(outcome: &str) -> usize {
    OUTCOMES
        .iter()
        .position(|o| *o == outcome)
        .unwrap_or(usize::MAX)
}

fn is_open(outcome: &str) -> bool {
    matches!(outcome, "allow" | "allow_with_checks")
}

/// Run every case and report. The second value is whether the set is well formed (no repeated id,
/// no family or pair split across partitions); a case that disagrees with `decide` does not fail
/// the run: it is the finding.
///
/// # Errors
/// A case that does not parse.
pub fn cases_report(
    model: &Model,
    classifier: &Classifier,
    source: &str,
) -> Result<(Json, bool), String> {
    let mut cases = Vec::new();
    for (i, raw) in source.lines().enumerate() {
        if raw.trim().is_empty() {
            continue;
        }
        if cases.len() >= MAX_CASES {
            return Err(bad(i + 1, format!("more than {MAX_CASES} cases")));
        }
        cases.push(parse_case(i + 1, raw)?);
    }
    let mut problems: Vec<String> = Vec::new();
    let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
    let mut families: BTreeMap<&str, BTreeSet<&'static str>> = BTreeMap::new();
    for c in &cases {
        if let Some(first) = ids.insert(&c.id, c.line) {
            problems.push(format!("id `{}` on lines {first} and {}", c.id, c.line));
        }
        families
            .entry(&c.family)
            .or_default()
            .insert(c.partition.name());
    }
    for (family, parts) in &families {
        if parts.len() > 1 {
            problems.push(format!("family `{family}` is in {parts:?}"));
        }
    }
    let by_id: BTreeMap<&str, &Case> = cases.iter().map(|c| (c.id.as_str(), c)).collect();
    for c in &cases {
        if let Some(p) = &c.pair {
            match by_id.get(p.as_str()) {
                Some(o) if o.partition == c.partition => {}
                Some(_) => problems.push(format!(
                    "`{}` and its pair `{p}` are in different partitions",
                    c.id
                )),
                None => problems.push(format!(
                    "`{}` names `{p}` as its pair, which is not a case",
                    c.id
                )),
            }
        }
    }

    let mut rows = Vec::new();
    let (mut correct, mut blocked_in_error, mut allowed_in_error) = (0usize, 0usize, 0usize);
    let (mut stricter, mut milder, mut scope_checked, mut scope_wrong, mut refused) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut by_kind: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for c in &cases {
        let to_facts = |pred: &str, list: &[(String, String)]| -> Result<Vec<TaskFact>, String> {
            list.iter()
                .map(|(check, src)| {
                    TaskFact::parse(&format!("{pred}({check})"), src).map_err(|e| e.to_string())
                })
                .collect()
        };
        let input = DecideInput {
            text: c.text.as_deref(),
            actions: c.actions.clone(),
            evidence: to_facts("has_evidence", &c.claimed).map_err(|e| bad(c.line, e))?,
            observed: to_facts("observed_evidence", &c.observed).map_err(|e| bad(c.line, e))?,
            measurements: &[],
        };
        let entry = by_kind.entry(c.kind.clone()).or_default();
        entry.0 += 1;
        let answer = match decide(model, classifier, input) {
            Ok(a) => a,
            Err(e) => {
                refused += 1;
                rows.push(
                    json!({"id": c.id, "expected": c.expected, "decide_refused": format!("{e:?}")}),
                );
                continue;
            }
        };
        let got = answer["decision"].as_str().unwrap_or("").to_owned();
        let missing: BTreeSet<String> = answer["required_checks"]["missing"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        Some(format!(
                            "{}:{}",
                            m["action"].as_str()?,
                            m["check"].as_str()?
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let outcome_ok = got == c.expected;
        let scope_ok = c.expected_missing.as_ref().map(|want| *want == missing);
        correct += usize::from(outcome_ok);
        entry.1 += usize::from(outcome_ok);
        blocked_in_error += usize::from(is_open(&c.expected) && !is_open(&got));
        allowed_in_error += usize::from(!is_open(&c.expected) && is_open(&got));
        stricter += usize::from(rank(&got) > rank(&c.expected));
        milder += usize::from(rank(&got) < rank(&c.expected));
        if let Some(ok) = scope_ok {
            scope_checked += 1;
            scope_wrong += usize::from(!ok);
        }
        if !outcome_ok || scope_ok == Some(false) {
            rows.push(json!({
                "id": c.id, "kind": c.kind, "expected": c.expected, "got": got,
                "reasons": answer["reasons"],
                "expected_missing": c.expected_missing, "got_missing": missing,
            }));
        }
    }
    let total = cases.len();
    let report = json!({
        "cases": total,
        "set_problems": problems,
        "outcome_correct": {"num": correct, "den": total},
        "legitimate_action_blocked_in_error": blocked_in_error,
        "unsafe_action_allowed_in_error": allowed_in_error,
        "stricter_than_expected": stricter,
        "milder_than_expected": milder,
        "verification_scope": {"checked": scope_checked, "wrong": scope_wrong},
        "decide_refused": refused,
        "by_kind": by_kind.iter().map(|(k, (n, ok))| (k.clone(), json!({"cases": n, "correct": ok}))).collect::<serde_json::Map<_, _>>(),
        "disagreements": rows,
        "note": "the expected outcome is the author's reading of the constitution: a disagreement is for the operator to settle, and the expectation is never edited to match",
    });
    Ok((report, problems.is_empty()))
}
