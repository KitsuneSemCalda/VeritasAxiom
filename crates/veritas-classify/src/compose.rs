//! Compose several skills for one request, deterministically and with the reasons.
//!
//! The lexical [`Classifier`](crate::Classifier) stays one signal among several: what the request
//! says, what the project looks like (marker file names), how risky it is, what the caller asks
//! for or refuses, and what the constitution requires. The constitution decides how skills relate:
//!
//! ```text
//! skill_requires(refactoring, testing).        % testing is a prerequisite and comes first
//! skill_conflicts(speed_hacks, clean_code).    % never both; the stronger signal stays
//! skill_required_at_risk(verification, high).  % at high risk or above, always, whatever is excluded
//! skill_marker("Cargo.toml", rust_craft).      % a project file suggests a skill
//! skill_budget(24000).                         % bytes of skill text the answer may carry
//! ```
//!
//! Skills are methodology and these rules are constraints; neither is a fact about the world. No
//! IO: the sizes of the skills come in as data. The same input always gives the same plan.

use std::collections::{BTreeMap, BTreeSet};

use veritas_infer::Model;

use crate::{Classification, ClassifyError, Risk};

/// The composition rules of a constitution.
#[derive(Debug, Clone, Default)]
pub struct Rules {
    requires: BTreeMap<String, BTreeSet<String>>,
    conflicts: BTreeSet<(String, String)>,
    required_at: BTreeMap<String, Risk>,
    markers: BTreeMap<String, BTreeSet<String>>,
    budget: Option<usize>,
}

/// What to compose for.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    /// The lexical classification of the request.
    pub classification: &'a Classification,
    /// Skills the caller asks for by name.
    pub include: &'a [String],
    /// Skills the caller refuses. Refused unless the constitution requires them at this risk.
    pub exclude: &'a [String],
    /// File names that describe the project (`Cargo.toml`, `package.json`).
    pub markers: &'a [String],
    /// Size in bytes of each skill that exists; a skill missing here is reported, not selected.
    pub sizes: &'a BTreeMap<String, usize>,
}

/// One chosen skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    /// Its name.
    pub skill: String,
    /// Why it is in, each reason one short sentence.
    pub why: Vec<String>,
}

/// The result: what to load, in order, and what was left out and why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Prerequisites first, then by strength of signal, then by name.
    pub selected: Vec<Selected>,
    /// Skills that were candidates and are not selected, with the reason.
    pub left_out: Vec<(String, String)>,
    /// Prerequisites that could not be satisfied (excluded or missing), naming what needed them.
    pub unmet: Vec<String>,
    /// Bytes the selected skills take.
    pub bytes: usize,
}

fn pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

fn text(value: Option<&veritas_infer::Value>) -> Result<String, ClassifyError> {
    match value {
        Some(veritas_infer::Value::Sym(s) | veritas_infer::Value::Str(s)) => Ok(s.clone()),
        _ => Err(ClassifyError::BadRule(
            "a skill rule needs symbols or strings".to_owned(),
        )),
    }
}

impl Rules {
    /// Read the `skill_*` facts of `model`.
    ///
    /// # Errors
    /// [`ClassifyError::BadRule`] for a malformed fact, a skill that requires itself or a cycle of
    /// prerequisites, or a pair that conflicts with itself.
    pub fn from_model(model: &Model) -> Result<Self, ClassifyError> {
        let mut rules = Self::default();
        for b in model.query("skill_requires(S, P)")? {
            let (s, p) = (text(b.get("S"))?, text(b.get("P"))?);
            if s == p {
                return Err(ClassifyError::BadRule(format!("{s} requires itself")));
            }
            rules.requires.entry(s).or_default().insert(p);
        }
        for b in model.query("skill_conflicts(A, B)")? {
            let (a, c) = (text(b.get("A"))?, text(b.get("B"))?);
            if a == c {
                return Err(ClassifyError::BadRule(format!("{a} conflicts with itself")));
            }
            rules.conflicts.insert(pair(&a, &c));
        }
        for b in model.query("skill_required_at_risk(S, R)")? {
            let (s, r) = (text(b.get("S"))?, Risk::parse(&text(b.get("R"))?)?);
            let level = rules.required_at.entry(s).or_insert(r);
            *level = (*level).min(r);
        }
        for b in model.query("skill_marker(F, S)")? {
            rules
                .markers
                .entry(text(b.get("F"))?)
                .or_default()
                .insert(text(b.get("S"))?);
        }
        if let Some(b) = model.query("skill_budget(N)")?.first() {
            match b.get("N") {
                Some(veritas_infer::Value::Int(n)) if *n > 0 => {
                    rules.budget = usize::try_from(*n).ok();
                }
                _ => {
                    return Err(ClassifyError::BadRule(
                        "skill_budget needs a positive integer".to_owned(),
                    ));
                }
            }
        }
        rules.check_acyclic()?;
        Ok(rules)
    }

    fn check_acyclic(&self) -> Result<(), ClassifyError> {
        fn visit<'a>(
            skill: &'a str,
            rules: &'a Rules,
            path: &mut Vec<&'a str>,
            done: &mut BTreeSet<&'a str>,
        ) -> Result<(), ClassifyError> {
            if done.contains(skill) {
                return Ok(());
            }
            if path.contains(&skill) {
                return Err(ClassifyError::BadRule(format!(
                    "skill prerequisites form a cycle through {skill}"
                )));
            }
            path.push(skill);
            for next in rules.requires.get(skill).into_iter().flatten() {
                visit(next, rules, path, done)?;
            }
            path.pop();
            done.insert(skill);
            Ok(())
        }
        let mut done = BTreeSet::new();
        for skill in self.requires.keys() {
            visit(skill, self, &mut Vec::new(), &mut done)?;
        }
        Ok(())
    }

    /// Whether there are no composition rules at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.requires.is_empty()
            && self.conflicts.is_empty()
            && self.required_at.is_empty()
            && self.markers.is_empty()
            && self.budget.is_none()
    }

    /// The byte budget for skill text, when the constitution sets one.
    #[must_use]
    pub fn budget(&self) -> Option<usize> {
        self.budget
    }
}

#[derive(Default)]
struct Candidate {
    score: u32,
    explicit: bool,
    required: bool,
    why: Vec<String>,
}

/// Compose a plan. Deterministic: the order of `include`, `exclude` and `markers` does not matter.
#[must_use]
pub fn compose(rules: &Rules, request: &Request<'_>) -> Plan {
    let risk = request.classification.risk;
    let exclude: BTreeSet<&str> = request.exclude.iter().map(String::as_str).collect();
    let mut plan = Plan::default();
    let mut chosen: BTreeMap<String, Candidate> = BTreeMap::new();
    let note = |chosen: &mut BTreeMap<String, Candidate>, skill: &str, why: String| {
        chosen.entry(skill.to_owned()).or_default().why.push(why);
    };

    for (skill, count) in &request.classification.candidates {
        let c = chosen.entry(skill.clone()).or_default();
        c.score += count;
        c.why.push(format!("{count} keyword(s) in the request"));
    }
    let markers: BTreeSet<&str> = request.markers.iter().map(String::as_str).collect();
    for marker in &markers {
        for skill in rules.markers.get(*marker).into_iter().flatten() {
            let c = chosen.entry(skill.clone()).or_default();
            c.score += 1;
            c.why.push(format!("the project has {marker}"));
        }
    }
    for skill in request.include {
        let c = chosen.entry(skill.clone()).or_default();
        c.explicit = true;
        if !c.why.iter().any(|w| w == "asked for by name") {
            c.why.push("asked for by name".to_owned());
        }
    }
    for (skill, level) in &rules.required_at {
        if risk >= *level {
            let c = chosen.entry(skill.clone()).or_default();
            c.required = true;
            c.why.push(format!(
                "the constitution requires it at risk {}",
                level.name()
            ));
        }
    }

    // Refusals: a request may refuse a skill, the constitution's requirement stands.
    for skill in exclude.iter().copied() {
        match chosen.get(skill) {
            Some(c) if c.required => {
                note(
                    &mut chosen,
                    skill,
                    "an exclusion was refused: the constitution requires it here".to_owned(),
                );
            }
            Some(_) => {
                chosen.remove(skill);
                plan.left_out
                    .push((skill.to_owned(), "excluded by the request".to_owned()));
            }
            None => {}
        }
    }

    // Prerequisites and conflicts interact (a conflict may remove what a prerequisite wanted), so
    // settle them together until nothing changes. Each round only removes or adds a skill once.
    // Skills dropped while settling: they stay dropped, or a dependent would pull them back in.
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    for _ in 0..=rules.requires.len() + rules.conflicts.len() + chosen.len() + 1 {
        let mut changed = false;
        let wanted: Vec<(String, String)> = chosen
            .keys()
            .flat_map(|s| {
                rules
                    .requires
                    .get(s)
                    .into_iter()
                    .flatten()
                    .map(move |p| (s.clone(), p.clone()))
            })
            .collect();
        for (dependent, prerequisite) in wanted {
            if chosen.contains_key(&prerequisite) {
                continue;
            }
            let barred = exclude.contains(prerequisite.as_str())
                || !request.sizes.contains_key(&prerequisite)
                || dropped.contains(&prerequisite);
            if barred {
                let reason = if exclude.contains(prerequisite.as_str()) {
                    "excluded"
                } else if !request.sizes.contains_key(&prerequisite) {
                    "not in the skill library"
                } else {
                    "itself unavailable"
                };
                plan.unmet
                    .push(format!("{dependent} needs {prerequisite} ({reason})"));
                if !chosen.get(&dependent).is_some_and(|c| c.required) {
                    chosen.remove(&dependent);
                    dropped.insert(dependent.clone());
                    plan.left_out.push((
                        dependent,
                        format!("its prerequisite {prerequisite} is {reason}"),
                    ));
                }
            } else {
                let c = chosen.entry(prerequisite.clone()).or_default();
                c.why.push(format!("required by {dependent}"));
            }
            changed = true;
        }
        let clashes: Vec<(String, String)> = rules
            .conflicts
            .iter()
            .filter(|(a, b)| chosen.contains_key(a) && chosen.contains_key(b))
            .cloned()
            .collect();
        for (a, b) in clashes {
            let (Some(ca), Some(cb)) = (chosen.get(&a), chosen.get(&b)) else {
                continue;
            };
            // The stronger signal stays: constitution, then explicit, then score, then name.
            let strength = |c: &Candidate, n: &str| {
                (
                    c.required,
                    c.explicit,
                    c.score,
                    std::cmp::Reverse(n.to_owned()),
                )
            };
            let (keep, lose) = if strength(ca, &a) >= strength(cb, &b) {
                (a, b)
            } else {
                (b, a)
            };
            if chosen.get(&lose).is_some_and(|c| c.required) {
                continue;
            }
            chosen.remove(&lose);
            dropped.insert(lose.clone());
            plan.left_out.push((
                lose.clone(),
                format!("conflicts with {keep}, which has the stronger signal"),
            ));
            changed = true;
        }
        chosen.retain(|skill, _| {
            request.sizes.contains_key(skill) || {
                plan.left_out
                    .push((skill.clone(), "not in the skill library".to_owned()));
                false
            }
        });
        if !changed {
            break;
        }
    }

    // Budget: drop the weakest that nothing needs, never a required or explicit skill.
    if let Some(budget) = rules.budget {
        let total = |chosen: &BTreeMap<String, Candidate>| -> usize {
            chosen
                .keys()
                .map(|s| request.sizes.get(s).copied().unwrap_or(0))
                .sum()
        };
        loop {
            if total(&chosen) <= budget {
                break;
            }
            let needed: BTreeSet<&String> = chosen
                .keys()
                .flat_map(|s| rules.requires.get(s).into_iter().flatten())
                .collect();
            let weakest = chosen
                .iter()
                .filter(|(s, c)| !c.required && !c.explicit && !needed.contains(s))
                .min_by(|(sa, a), (sb, b)| a.score.cmp(&b.score).then_with(|| sb.cmp(sa)))
                .map(|(s, _)| s.clone());
            let Some(weakest) = weakest else { break };
            chosen.remove(&weakest);
            plan.left_out
                .push((weakest, format!("over the {budget}-byte skill budget")));
        }
    }

    // Order: prerequisites before what needs them, otherwise the stronger signal first.
    let mut order: Vec<String> = Vec::new();
    let mut by_strength: Vec<&String> = chosen.keys().collect();
    by_strength.sort_by(|a, b| {
        let (ca, cb) = (&chosen[*a], &chosen[*b]);
        (cb.required, cb.explicit, cb.score)
            .cmp(&(ca.required, ca.explicit, ca.score))
            .then_with(|| a.cmp(b))
    });
    fn place(
        skill: &str,
        rules: &Rules,
        chosen: &BTreeMap<String, Candidate>,
        order: &mut Vec<String>,
    ) {
        if order.iter().any(|s| s == skill) || !chosen.contains_key(skill) {
            return;
        }
        for p in rules.requires.get(skill).into_iter().flatten() {
            place(p, rules, chosen, order);
        }
        order.push(skill.to_owned());
    }
    for skill in by_strength {
        place(skill, rules, &chosen, &mut order);
    }
    plan.bytes = order
        .iter()
        .map(|s| request.sizes.get(s).copied().unwrap_or(0))
        .sum();
    plan.selected = order
        .into_iter()
        .map(|skill| {
            let mut why = chosen.remove(&skill).map(|c| c.why).unwrap_or_default();
            why.sort();
            why.dedup();
            Selected { skill, why }
        })
        .collect();
    plan.left_out.sort();
    plan.left_out.dedup();
    plan.unmet.sort();
    plan.unmet.dedup();
    plan
}

#[cfg(test)]
mod tests;
