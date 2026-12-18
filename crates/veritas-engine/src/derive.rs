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
use crate::epistemic::Request;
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

/// The first twelve characters of the constitution version a derivation was made under.
fn short(version: &str) -> &str {
    &version[..version.len().min(12)]
}

pub(crate) fn admissible(model: &Model, store: &Store) -> Admissible {
    let assessment = store.graph.assess(model, &store.ledger);
    let derived: BTreeSet<&str> = store
        .graph
        .justifications()
        .iter()
        .map(|j| j.conclusion.as_str())
        .collect();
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
    let here = format!("datalog@{}", short(&store.version));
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
        if derived.contains(entity) {
            let current = store
                .graph
                .justifications()
                .iter()
                .any(|j| j.conclusion == entity && j.rule.starts_with(&here));
            // A derivation under other rules proves nothing under these; an agent's own
            // justification is whatever it is and the graph already judges it.
            let made_by_rules = store
                .graph
                .justifications()
                .iter()
                .any(|j| j.conclusion == entity && j.rule.starts_with("datalog@"));
            if made_by_rules && !current {
                leave_out("derived under another version of the constitution: derive it again");
                continue;
            }
            if made_by_rules {
                out.retained.push((entity.to_owned(), statement.to_owned()));
                continue;
            }
        } else {
            let verification = store
                .ledger
                .state(model, entity, "verification")
                .unwrap_or_default();
            if !allowed_verification.contains(&verification) {
                leave_out(&format!(
                    "{verification}: attach evidence and verify it first; not treated as false"
                ));
                continue;
            }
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

fn step(entity: &str, to: &str, evidence: &[String], version: &str) -> Request {
    Request {
        entity: entity.to_owned(),
        kind: "conclusion".to_owned(),
        axis: "verification".to_owned(),
        to: to.to_owned(),
        rule: "datalog_derivation".to_owned(),
        evidence: evidence.to_vec(),
        origin: "computed".to_owned(),
        authority: None,
        justification: format!(
            "derived by the constitution's rules ({}) from stored premises; proof checked by the \
             independent verifier",
            short(version)
        ),
    }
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
    let base = model
        .with_task_facts(&facts(&allowed.premises, None))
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
        if let Err(why) = check(&base, &proof) {
            refused.push(
                json!({"fact": ground, "why": format!("the checker refused the proof: {why}")}),
            );
            continue;
        }
        let (premises, rules) = used(&base, &proof);
        if premises.is_empty() {
            kept.push(json!({"fact": ground, "premises": [], "kept": false,
                "note": "holds from the constitution alone; nothing to store"}));
            continue;
        }
        // Other ways to the same fact: leave each used premise out in turn.
        let mut sets = vec![premises.clone()];
        for leave in &premises {
            if sets.len() > MAX_ALTERNATIVES {
                break;
            }
            let Ok(without) = model.with_task_facts(&facts(&allowed.premises, Some(leave))) else {
                continue;
            };
            let Ok(Some(other)) = without.explain(&ground) else {
                continue;
            };
            if check(&without, &other).is_err() {
                continue;
            }
            let (alternative, _) = used(&without, &other);
            if !alternative.is_empty() && !sets.contains(&alternative) {
                sets.push(alternative);
            }
        }
        let entity = format!("d:{}", &digest(&ground)[..24]);
        let rule = format!("datalog@{}:{}", short(&version), rules.join(","));
        let mut fresh = false;
        let ledger_state = store.ledger.state(model, &entity, "verification");
        store
            .change(|s| {
                if s.graph.kind_of(&entity).is_none() {
                    fresh = true;
                }
                s.graph.declare(&entity, "conclusion")?;
                s.graph.set_statement(&entity, &ground)?;
                for set in &sets {
                    let id = format!(
                        "j:{}",
                        &digest(&format!("{entity}|{}", set.join(",")))[..16]
                    );
                    if s.graph.justifications().iter().any(|j| j.id == id) {
                        continue;
                    }
                    s.graph.justify(Justification {
                        id,
                        conclusion: entity.clone(),
                        premises: set.clone(),
                        rule: rule.clone(),
                    })?;
                }
                let at = ledger_state.as_deref().unwrap_or("unknown");
                if at == "unknown" {
                    s.ledger
                        .apply(model, &version, step(&entity, "unverified", &[], &version))?;
                }
                if matches!(at, "unknown" | "unverified") {
                    s.ledger.apply(
                        model,
                        &version,
                        step(&entity, "supported", &premises, &version),
                    )?;
                }
                Ok(())
            })
            .map_err(|e| format!("could not keep {ground}: {e}"))?;
        kept.push(json!({
            "fact": ground, "entity": entity, "kept": true, "new": fresh,
            "premises": premises, "alternatives": sets.iter().skip(1).collect::<Vec<_>>(),
            "rules": rules, "proof_checked": true,
        }));
    }
    Ok(json!({
        "derived": kept,
        "refused": refused,
        "used_premises": allowed.premises.len(),
        "excluded": allowed.excluded,
        "truncated": answers.len() > MAX_ANSWERS,
        "persisted": store.is_persisted(),
        "constitution": short(&version),
    }))
}
