//! The keyword baseline beside interpretable rules learned from the training partition.
//!
//! Each skill, and each risk level above the default, is a task for `veritas-learn`: positives are
//! the training records with that label, negatives the other training records, and the body
//! predicates are the (at most 16) words that best separate them. A learned rule is a conjunction
//! of one or two words, so it reads like a keyword rule and can be put in the constitution as one.
//! Which words, and how many false positives a rule may have, are chosen on the validation
//! partition. The function takes the [`Tuning`] view and the records to score separately: the
//! labels of the held-out records are not an argument of anything that fits or selects.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value as Json, json};
use veritas_classify::{Classifier, Partition, Record, Risk, Tuning, score, score_with, words};
use veritas_learn::{Bias, Dataset, Example, Fact, SearchLimits, learn};

use crate::corpus_report::scores_json;

/// Most words one task may draw on: the learner's own limit.
const VOCABULARY: usize = 16;
/// The false positives a rule may have, tried in this order; the first best on validation wins.
const ALLOWANCES: [usize; 3] = [0, 1, 2];
const RISKS: [Risk; 3] = [Risk::Critical, Risk::High, Risk::Low];

/// Rules found for one task: each is the words that must all be in a request.
type Rules = Vec<Vec<String>>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Learned {
    skills: BTreeMap<String, Rules>,
    risks: BTreeMap<String, Rules>,
    vocabulary: BTreeSet<String>,
}

fn word_ok(word: &str) -> bool {
    word.len() >= 2
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

fn word_set(text: &str) -> BTreeSet<String> {
    words(text).into_iter().filter(|w| word_ok(w)).collect()
}

/// Rules for one class against the rest of the training records.
fn fit_task(
    train: &[&Record],
    task: &str,
    is_positive: &dyn Fn(&Record) -> bool,
    allowance: usize,
    vocabulary: &mut BTreeSet<String>,
) -> Result<Rules, String> {
    let positives = train.iter().filter(|r| is_positive(r)).count();
    if positives < 2 {
        return Ok(Vec::new());
    }
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for r in train {
        for w in word_set(&r.text) {
            let entry = counts.entry(w).or_default();
            if is_positive(r) {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
    }
    let mut ranked: Vec<(&String, &(usize, usize))> =
        counts.iter().filter(|(_, (p, _))| *p >= 2).collect();
    ranked.sort_by(|(wa, (pa, na)), (wb, (pb, nb))| {
        let score = |p: &usize, n: &usize| *p as i64 - 2 * (*n as i64);
        score(pb, nb)
            .cmp(&score(pa, na))
            .then(pb.cmp(pa))
            .then(wa.cmp(wb))
    });
    let chosen: Vec<String> = ranked
        .iter()
        .take(VOCABULARY)
        .map(|(w, _)| (*w).clone())
        .collect();
    if chosen.is_empty() {
        return Ok(Vec::new());
    }
    vocabulary.extend(chosen.iter().cloned());
    let mut background = Vec::new();
    let (mut pos, mut neg) = (Vec::new(), Vec::new());
    for (k, r) in train.iter().enumerate() {
        let id = format!("e{k}");
        for w in word_set(&r.text).into_iter().filter(|w| chosen.contains(w)) {
            background.push(Fact::parse(&format!("w_{w}({id})")).map_err(|e| e.to_string())?);
        }
        let example = Example::new(&format!("x{k}"), &format!("{task}({id})"), "training")
            .map_err(|e| e.to_string())?;
        if is_positive(r) {
            pos.push(example);
        } else {
            neg.push(example);
        }
    }
    let dataset = Dataset::new(background, pos, neg).map_err(|e| e.to_string())?;
    let body: Vec<(String, usize)> = chosen.iter().map(|w| (format!("w_{w}"), 1)).collect();
    let body_refs: Vec<(&str, usize)> = body.iter().map(|(p, a)| (p.as_str(), *a)).collect();
    let mut bias = Bias::new((task, 1), &body_refs);
    (bias.max_body, bias.max_vars, bias.holdout_one_in) = (2, 1, 0);
    bias.max_false_positives = allowance;
    let report = learn(&dataset, &bias, &SearchLimits::default()).map_err(|e| e.to_string())?;
    Ok(report
        .hypothesis
        .iter()
        .map(|l| {
            l.clause
                .rule()
                .body
                .iter()
                .map(|lit| lit.atom.pred.trim_start_matches("w_").to_owned())
                .collect()
        })
        .collect())
}

fn fit(train: &[&Record], allowance: usize) -> Result<Learned, String> {
    let mut learned = Learned::default();
    let mut skills: BTreeSet<&str> = train.iter().filter_map(|r| r.skill.as_deref()).collect();
    skills.remove("none");
    for skill in skills {
        let rules = fit_task(
            train,
            &format!("skill_{skill}"),
            &|r| r.skill.as_deref() == Some(skill),
            allowance,
            &mut learned.vocabulary,
        )?;
        if !rules.is_empty() {
            learned.skills.insert(skill.to_owned(), rules);
        }
    }
    for risk in RISKS {
        let rules = fit_task(
            train,
            &format!("risk_{}", risk.name()),
            &|r| r.risk == risk,
            allowance,
            &mut learned.vocabulary,
        )?;
        if !rules.is_empty() {
            learned.risks.insert(risk.name().to_owned(), rules);
        }
    }
    Ok(learned)
}

impl Learned {
    fn fires(rules: &Rules, present: &BTreeSet<String>) -> usize {
        rules
            .iter()
            .filter(|r| r.iter().all(|w| present.contains(w)))
            .count()
    }

    /// The same shape of answer as the keyword classifier: the skill with the most rules fired,
    /// none on a tie or no match; the highest risk matched, `medium` when none is.
    fn predict(&self, text: &str) -> (Option<String>, Risk) {
        let present = word_set(text);
        let fired: Vec<(&String, usize)> = self
            .skills
            .iter()
            .map(|(s, rules)| (s, Self::fires(rules, &present)))
            .filter(|(_, n)| *n > 0)
            .collect();
        let best = fired.iter().map(|(_, n)| *n).max();
        let top: Vec<&&String> = fired
            .iter()
            .filter(|(_, n)| Some(*n) == best)
            .map(|(s, _)| s)
            .collect();
        let skill = match top.as_slice() {
            [one] => Some((**one).clone()),
            _ => None,
        };
        let risk = RISKS
            .iter()
            .find(|r| {
                self.risks
                    .get(r.name())
                    .is_some_and(|rules| Self::fires(rules, &present) > 0)
            })
            .copied()
            .unwrap_or(Risk::Medium);
        (skill, risk)
    }

    fn json(&self) -> Json {
        let show = |m: &BTreeMap<String, Rules>| -> Json {
            m.iter()
                .map(|(k, rules)| {
                    (
                        k.clone(),
                        json!(rules.iter().map(|r| r.join(" + ")).collect::<Vec<_>>()),
                    )
                })
                .collect::<serde_json::Map<_, _>>()
                .into()
        };
        json!({"skills": show(&self.skills), "risks": show(&self.risks)})
    }
}

fn objective(learned: &Learned, validation: &[&Record]) -> Result<usize, String> {
    let s = score_with(validation, |t| Ok(learned.predict(t))).map_err(|e| e.to_string())?;
    Ok(s.skill_correct + s.risk_correct)
}

fn peak_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
}

/// Fit on `tuning`, choose on its validation records, then score both classifiers on `evaluated`.
///
/// # Errors
/// A learner refusal, or a text over the classifier's limit.
pub fn compare(
    classifier: &Classifier,
    tuning: &Tuning<'_>,
    evaluated: &[(&str, Vec<&Record>)],
) -> Result<Json, String> {
    if tuning.training.len() < 2 {
        return Ok(json!({"status": "not_run", "why": "fewer than two training records"}));
    }
    let started = Instant::now();
    let mut grid = Vec::new();
    let mut best: Option<(usize, usize, Learned)> = None;
    for allowance in ALLOWANCES {
        let learned = fit(&tuning.training, allowance)?;
        // With no validation records the first allowance is kept and the report says so.
        let value = if tuning.validation.is_empty() {
            0
        } else {
            objective(&learned, &tuning.validation)?
        };
        grid.push(json!({"max_false_positives": allowance, "validation_correct": value}));
        if best.as_ref().is_none_or(|(v, _, _)| value > *v) {
            best = Some((value, allowance, learned));
        }
    }
    let Some((_, allowance, learned)) = best else {
        return Ok(json!({"status": "not_run"}));
    };
    let fit_millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);

    let mut results = serde_json::Map::new();
    for (name, records) in evaluated {
        if records.is_empty() {
            continue;
        }
        let t = Instant::now();
        let baseline = score(classifier, records).map_err(|e| e.to_string())?;
        let baseline_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
        let t = Instant::now();
        let ours =
            score_with(records, |text| Ok(learned.predict(text))).map_err(|e| e.to_string())?;
        let ours_ms = u64::try_from(t.elapsed().as_millis()).unwrap_or(u64::MAX);
        // A request none of whose words the rules could have looked at is a formulation they have
        // not seen, whatever it says.
        let unseen = records
            .iter()
            .filter(|r| word_set(&r.text).is_disjoint(&learned.vocabulary))
            .count();
        let by_lang = |lang: &str| -> Result<Json, String> {
            let subset: Vec<&Record> = records.iter().copied().filter(|r| r.lang == lang).collect();
            if subset.is_empty() {
                return Ok(Json::Null);
            }
            let a = score(classifier, &subset).map_err(|e| e.to_string())?;
            let b = score_with(&subset, |t| Ok(learned.predict(t))).map_err(|e| e.to_string())?;
            Ok(json!({"keywords": scores_json(&a), "learned": scores_json(&b)}))
        };
        results.insert(
            (*name).to_owned(),
            json!({
                "records": records.len(),
                "keywords": {"scores": scores_json(&baseline), "millis": baseline_ms},
                "learned": {"scores": scores_json(&ours), "millis": ours_ms},
                "unseen_formulations": unseen,
                "en": by_lang("en")?,
                "pt": by_lang("pt")?,
            }),
        );
    }
    Ok(json!({
        "status": "run",
        "fit_on": {"training": tuning.training.len(), "validation": tuning.validation.len()},
        "chosen_on_validation": {"max_false_positives": allowance, "tried": grid,
            "validation_was_empty": tuning.validation.is_empty()},
        "rules": learned.json(),
        "vocabulary_words": learned.vocabulary.len(),
        "fit_millis": fit_millis,
        "results": results,
        "peak_memory_kib": peak_kib(),
        "authority": "a learned rule is a candidate for the operator's review like any other: it routes a request and grants nothing, and no result here changes a decision",
    }))
}

/// The parts of a corpus the comparison scores, in the order it prints them.
#[must_use]
pub fn evaluation_sets(corpus: &veritas_classify::Corpus) -> Vec<(&'static str, Vec<&Record>)> {
    let not_independent_test: Vec<&Record> = corpus
        .in_partition(Partition::Test)
        .into_iter()
        .filter(|r| !r.independent())
        .collect();
    vec![
        ("validation", corpus.in_partition(Partition::Validation)),
        ("test_independent", corpus.independent()),
        ("test_not_independent", not_independent_test),
        ("adversarial", corpus.in_partition(Partition::Adversarial)),
        ("regression", corpus.in_partition(Partition::Regression)),
    ]
}
