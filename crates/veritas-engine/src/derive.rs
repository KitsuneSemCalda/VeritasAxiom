//! From stored knowledge to checked conclusions and back into the store.
//!
//! `knowledge` entities that carry a statement (one ground atom) and are admissible become task
//! facts, labelled `knowledge:<entity>`. The Datalog engine derives from them under the
//! constitution's rules; each answer's proof goes through the independent checker; the answer is
//! kept as a `conclusion` entity whose justifications name the premises its proof used, so a later
//! session finds it, can reuse it, and the truth maintenance follows it when a premise changes.
//! A conclusion is never what makes its premises more trusted.

use std::collections::BTreeSet;

use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use veritas_infer::{Basis, Model, ProofGraph, TaskFact, Term, parse_query_atom};

use crate::decide::column;
use crate::epistemic::{Request, Voucher};
use crate::names::{self, ConstitutionVersion, EntityId, JustificationId};
use crate::store::Store;
use crate::truth::Justification;

/// Most answers derived and kept by one call.
const MAX_ANSWERS: usize = 20;
/// Most alternative premise sets looked for per answer.
const MAX_ALTERNATIVES: usize = 5;
const SOURCE: &str = "knowledge:";

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

/// What may be used now, and what was left out and why.
pub(crate) struct Admissible {
    /// `(entity, statement)`.
    pub premises: Vec<(String, String)>,
    /// Conclusions kept from earlier derivations that still stand: re-derived from their
    /// premises each time, so not fed back as facts.
    pub retained: Vec<(String, String)>,
    pub excluded: Vec<Json>,
}

/// What may be used as a premise now, what stands from earlier derivations, and what was left
/// out and why.
pub(crate) fn admissible(model: &Model, store: &Store) -> Admissible {
    let assessment = store.graph.assess(model, &store.ledger);
    let allowed_verification = column(model, "premise_admissible(V)", "V");
    let inputs: BTreeSet<(String, usize)> = model
        .query("input(P, A)")
        .unwrap_or_default()
        .into_iter()
        .filter_map(|mut b| {
            let pred = b.remove("P")?.to_string();
            let arity = b.remove("A")?.to_string().parse().ok()?;
            Some((pred, arity))
        })
        .collect();
    let here = format!("datalog@{}", store.version.short());
    let mut out = Admissible {
        premises: Vec::new(),
        retained: Vec::new(),
        excluded: Vec::new(),
    };
    for (entity, statement) in store.graph.statements() {
        let mut leave_out = |why: &str| {
            out.excluded
                .push(json!({"entity": entity, "statement": statement, "why": why}));
        };
        if !assessment.valid.contains(entity) {
            leave_out("stale, contradicted, refuted, or without a standing justification");
            continue;
        }
        // What the engine derived itself is judged by the rules it was derived under. Everything
        // else, justified by an agent or not, is a leaf and has to be supported on its own: a
        // `justify` call cannot lend a claim a standing nobody gave it.
        let made_by_rules = store
            .graph
            .justifications()
            .iter()
            .any(|j| j.engine && j.conclusion == entity);
        if made_by_rules {
            let current = store
                .graph
                .justifications()
                .iter()
                .any(|j| j.engine && j.conclusion == entity && j.rule.starts_with(&here));
            // A derivation under other rules proves nothing under these.
            if !current {
                leave_out("derived under another version of the constitution: derive it again");
                continue;
            }
            out.retained.push((entity.to_owned(), statement.to_owned()));
            continue;
        }
        let verification = store
            .ledger
            .state(model, entity, "verification")
            .unwrap_or_default();
        // Declaring something an axiom is not having authority to establish one: an axiom is a
        // premise only once a trusted origin verified it, which an agent can never do.
        if store.graph.kind_of(entity) == Some("axiom") && verification != "verified" {
            leave_out(&format!(
                "an axiom is a premise only when its authority verified it; this one is \
                 {verification}"
            ));
            continue;
        }
        if !allowed_verification.contains(&verification) {
            leave_out(&format!(
                "{verification}: attach evidence and verify it first; not treated as false"
            ));
            continue;
        }
        let Ok(atom) = parse_query_atom(statement) else {
            leave_out("not an atom");
            continue;
        };
        if !inputs.contains(&(atom.pred.clone(), atom.args.len())) {
            leave_out("its predicate is not declared as an input in the constitution");
            continue;
        }
        out.premises.push((entity.to_owned(), statement.to_owned()));
    }
    out
}

fn facts(premises: &[(String, String)], without: Option<&str>) -> Vec<TaskFact> {
    premises
        .iter()
        .filter(|(entity, _)| Some(entity.as_str()) != without)
        .filter_map(|(entity, statement)| {
            TaskFact::parse(statement, &format!("{SOURCE}{entity}")).ok()
        })
        .collect()
}

/// Whether every negated condition a proof relied on also holds in `world`. A proof found with a
/// premise left out can rest on an absence that only exists because that premise is missing; it
/// is no way to the fact in the world that has the premise. A condition that cannot be checked
/// counts as not holding.
fn absences_hold_in(world: &Model, proof: &ProofGraph) -> bool {
    proof.nodes.iter().all(|node| match &node.basis {
        Basis::Rule { absent, .. } => absent
            .iter()
            .all(|literal| matches!(world.query(literal), Ok(found) if found.is_empty())),
        _ => true,
    })
}

/// The premises (entities) and rules a proof used.
fn used(model: &Model, proof: &ProofGraph) -> (Vec<String>, Vec<String>) {
    let mut premises = BTreeSet::new();
    let mut rules = BTreeSet::new();
    for node in &proof.nodes {
        match &node.basis {
            Basis::Evidence { source, .. } => {
                if let Some(entity) = source.strip_prefix(SOURCE) {
                    premises.insert(entity.to_owned());
                }
            }
            Basis::Rule { rule, .. } => {
                if let Some(text) = model.rule_text(*rule) {
                    rules.insert(digest(&text)[..8].to_owned());
                }
            }
            Basis::Asserted => {}
        }
    }
    (premises.into_iter().collect(), rules.into_iter().collect())
}

fn render(
    atom: &veritas_infer::Atom,
    binding: &std::collections::BTreeMap<String, veritas_infer::Value>,
) -> Option<String> {
    let args: Option<Vec<String>> = atom
        .args
        .iter()
        .map(|term| match term {
            Term::Const(value) => Some(value.to_string()),
            Term::Var(name) => binding.get(name).map(ToString::to_string),
        })
        .collect();
    Some(format!("{}({})", atom.pred, args?.join(", ")))
}

/// How a kept conclusion is vouched for: computed by the rules, the proof checked by the verifier.
fn derived(version: &ConstitutionVersion) -> Voucher<'static> {
    Voucher {
        origin: "computed",
        rule: "datalog_derivation",
        why: format!(
            "derived by the constitution's rules ({}) from stored premises; proof checked by the \
             independent verifier",
            version.short()
        ),
    }
}

/// A kept conclusion is only as good as the rules that gave it. Its recorded premises are the
/// positive facts its proof used; a negated condition (`not blocked(X)`) leaves no premise to
/// lose, so the graph alone would keep the conclusion valid after `blocked(a)` appears. This runs
/// the rules again over what is admissible now and makes stale every kept conclusion that no
/// longer follows, through the same recorded step truth maintenance uses, then lets maintenance
/// carry that to what rested on it. Returns the entities made stale.
///
/// # Errors
/// The rules cannot be run, the constitution declares no staleness effect, or the step cannot be
/// recorded (nothing is changed then).
pub(crate) fn revalidate(model: &Model, store: &mut Store) -> Result<Vec<String>, String> {
    let allowed = admissible(model, store);
    if allowed.retained.is_empty() {
        return Ok(Vec::new());
    }
    let base = crate::boundary::with_task_facts(model, &facts(&allowed.premises, None))
        .map_err(|e| e.to_string())?;
    let lost: Vec<&(String, String)> = allowed
        .retained
        .iter()
        .filter(|(_, statement)| !matches!(base.explain(statement), Ok(Some(_))))
        .collect();
    if lost.is_empty() {
        return Ok(Vec::new());
    }
    let stale = column(model, "invalidation_effect(freshness, V)", "V")
        .into_iter()
        .next()
        .ok_or("the constitution declares no invalidation_effect for freshness")?;
    let version = store.version.clone();
    let mut made_stale = Vec::new();
    store
        .change(|s| {
            for (entity, _) in &lost {
                // What changed: the admissible premises this conclusion's justifications never used.
                let used: BTreeSet<&str> = s
                    .graph
                    .justifications()
                    .iter()
                    .filter(|j| j.conclusion == *entity)
                    .flat_map(|j| j.premises.iter().map(EntityId::as_str))
                    .collect();
                let mut evidence: Vec<String> = allowed
                    .premises
                    .iter()
                    .map(|(e, _)| e.clone())
                    .filter(|e| !used.contains(e.as_str()))
                    .collect();
                if evidence.is_empty() {
                    evidence.push("rules-rechecked".to_owned());
                }
                let evidence = names::all(&evidence)?;
                s.ledger.apply(
                    model,
                    &version,
                    Request {
                        entity: EntityId::try_from(entity.as_str())?,
                        kind: s.graph.kind_of(entity).unwrap_or("conclusion").to_owned(),
                        axis: "freshness".to_owned(),
                        to: stale.clone(),
                        rule: "truth_maintenance".to_owned(),
                        evidence,
                        origin: "computed".to_owned(),
                        authority: None,
                        justification: "the rules no longer derive it from what is admissible now \
                                        (a condition it rested on, such as an absence, changed)"
                            .to_owned(),
                    },
                )?;
                made_stale.push(entity.clone());
            }
            let graph = s.graph.clone();
            graph.maintain(model, &version, &mut s.ledger)?;
            Ok(())
        })
        .map_err(|e| format!("could not record that a conclusion no longer follows: {e}"))?;
    Ok(made_stale)
}

/// Derive the answers to `query` from the admissible knowledge and keep them.
pub(crate) fn derive(
    model: &Model,
    store: &mut Store,
    query: &str,
    check: impl Fn(&Model, &ProofGraph) -> Result<Json, String>,
) -> Result<Json, String> {
    let atom = parse_query_atom(query).map_err(|e| e.to_string())?;
    let allowed = admissible(model, store);
    let base = crate::boundary::with_task_facts(model, &facts(&allowed.premises, None))
        .map_err(|e| e.to_string())?;
    let answers = base.query(query).map_err(|e| e.to_string())?;
    let version = store.version.clone();
    let mut kept = Vec::new();
    let mut refused = Vec::new();
    for binding in answers.iter().take(MAX_ANSWERS) {
        let Some(ground) = render(&atom, binding) else {
            continue;
        };
        let Some(proof) = base.explain(&ground).map_err(|e| e.to_string())? else {
            continue;
        };
        let report = match check(&base, &proof) {
            Ok(report) => report,
            Err(why) => {
                refused.push(
                    json!({"fact": ground, "why": format!("the checker refused the proof: {why}")}),
                );
                continue;
            }
        };
        // Absences the checker cannot see, confirmed only against the model that made the proof.
        let negations_assumed = report["negations_confirmed_against_model"].clone();
        let (premises, rules) = used(&base, &proof);
        if premises.is_empty() {
            kept.push(json!({"fact": ground, "premises": [], "kept": false,
                "note": "holds from the constitution alone; nothing to store"}));
            continue;
        }
        // Other ways to the same fact: leave each used premise out in turn.
        // Each way to the fact keeps the rules its own proof used.
        let mut sets = vec![(premises.clone(), rules.clone())];
        let mut search_cut = false;
        for leave in &premises {
            if sets.len() > MAX_ALTERNATIVES {
                search_cut = true;
                break;
            }
            // An error here (a budget, say) is not "no other way": the search is incomplete.
            let Ok(without) =
                crate::boundary::with_task_facts(model, &facts(&allowed.premises, Some(leave)))
            else {
                search_cut = true;
                continue;
            };
            let other = match without.explain(&ground) {
                Ok(Some(other)) => other,
                Ok(None) => continue,
                Err(_) => {
                    search_cut = true;
                    continue;
                }
            };
            if check(&without, &other).is_err() || !absences_hold_in(&base, &other) {
                continue;
            }
            let (alternative, alternative_rules) = used(&without, &other);
            if !alternative.is_empty() && !sets.iter().any(|(p, _)| *p == alternative) {
                sets.push((alternative, alternative_rules));
            }
        }
        let entity = format!("d:{}", &digest(&ground)[..24]);
        let mut fresh = false;
        let ledger_state = store.ledger.state(model, &entity, "verification");
        store
            .change(|s| {
                if s.graph.kind_of(&entity).is_none() {
                    fresh = true;
                }
                s.graph.declare(&entity, "conclusion")?;
                s.graph.set_statement(&entity, &ground)?;
                for (set, set_rules) in &sets {
                    let rule = format!("datalog@{}:{}", version.short(), set_rules.join(","));
                    // The identity covers what made the justification: the constitution version
                    // (in full), the rules this proof used, the premises and the conclusion. The
                    // same premises under other rules are another justification.
                    let id = format!(
                        "j:{}",
                        &digest(&format!(
                            "{entity}|{version}|{}|{}",
                            set_rules.join(","),
                            set.join(",")
                        ))[..16]
                    );
                    if s.graph.justifications().iter().any(|j| j.id == id.as_str()) {
                        continue;
                    }
                    s.graph.justify(Justification {
                        id: JustificationId::try_from(id)?,
                        conclusion: EntityId::try_from(entity.as_str())?,
                        premises: names::all(set)?,
                        rule,
                        engine: true,
                    })?;
                }
                let at = ledger_state.as_deref().unwrap_or("unknown");
                if at == "unknown" {
                    s.ledger.apply(
                        model,
                        &version,
                        derived(&version).request(
                            &entity,
                            "conclusion",
                            "verification",
                            "unverified",
                            &[] as &[&str],
                        )?,
                    )?;
                }
                if matches!(at, "unknown" | "unverified") {
                    s.ledger.apply(
                        model,
                        &version,
                        derived(&version).request(
                            &entity,
                            "conclusion",
                            "verification",
                            "supported",
                            &premises,
                        )?,
                    )?;
                }
                // Derived again, with a proof the independent checker accepted, from what is
                // admissible now: a conclusion made stale earlier is current again.
                if s.ledger.state(model, &entity, "freshness").as_deref() == Some("stale") {
                    let again = derived(&version).request(
                        &entity,
                        "conclusion",
                        "freshness",
                        "current",
                        &premises,
                    )?;
                    s.ledger.apply(model, &version, again)?;
                }
                Ok(())
            })
            .map_err(|e| format!("could not keep {ground}: {e}"))?;
        kept.push(json!({
            "fact": ground, "entity": entity, "kept": true, "new": fresh,
            "premises": premises, "alternatives": sets.iter().skip(1).map(|(p, _)| p).collect::<Vec<_>>(),
            // Alternatives come from leaving one premise out at a time, and the search stops at a
            // bound: this list is what was found, not every way to the fact.
            "alternatives_exhaustive": false, "alternatives_search_cut": search_cut,
            "rules": rules, "proof_checked": true,
            "negations_assumed": negations_assumed,
        }));
    }
    Ok(json!({
        "derived": kept,
        "refused": refused,
        "used_premises": allowed.premises.len(),
        "excluded": allowed.excluded,
        "truncated": answers.len() > MAX_ANSWERS,
        "persisted": store.is_persisted(),
        "constitution": version.short(),
    }))
}

#[cfg(test)]
mod tests {
    use veritas_infer::{Limits, Program};

    use super::*;

    fn model() -> Model {
        Program::parse("input(seen, 1). fact(a). fact(b). reached(X) :- fact(X).")
            .unwrap()
            .solve(Limits::default())
            .unwrap()
    }

    /// A conclusion whose proof the independent checker refuses is listed as refused and nothing
    /// is derived or kept from it, however the model derived it.
    #[test]
    fn a_proof_the_checker_refuses_authorizes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let model = model();
        let mut store = Store::open(&model, "v1".parse().unwrap(), dir.path()).unwrap();
        let refuse = |_: &Model, _: &ProofGraph| Err("test checker says no".to_owned());
        let out = derive(&model, &mut store, "reached(X)", refuse).unwrap();
        assert_eq!(out["derived"], json!([]), "{out}");
        assert_eq!(out["refused"].as_array().unwrap().len(), 2, "{out}");
        assert!(
            out["refused"][0]["why"]
                .as_str()
                .unwrap()
                .contains("test checker says no")
        );
        // With a checker that accepts, the same query is derived: the refusal came from the checker.
        let accept =
            |_: &Model, _: &ProofGraph| Ok(json!({"negations_confirmed_against_model": []}));
        let out = derive(&model, &mut store, "reached(X)", accept).unwrap();
        assert_eq!(out["derived"].as_array().unwrap().len(), 2, "{out}");
        assert_eq!(out["refused"], json!([]));
    }
}
