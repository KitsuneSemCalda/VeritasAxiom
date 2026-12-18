//! The `knowledge` tool: one entry point for the epistemic state, so an agent asks instead of
//! reconstructing the matrix. Every origin an agent supplies is `agent_declared`: the server sets
//! it, a payload cannot.

use rmcp::ErrorData as McpError;
use serde::Deserialize;
use serde_json::{Value as Json, json};

use crate::EngineServer;
use crate::decide::column;
use crate::epistemic::Request;
use crate::store::Store;
use crate::truth::{Conflict, Justification, Support};

/// Most history records returned for one entity.
const HISTORY_SHOWN: usize = 20;
/// Most entries in a list answer.
const LIST_SHOWN: usize = 100;

/// Arguments of `knowledge`.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct KnowledgeArgs {
    /// `state`, `owed`, `what_if`, `step`, `declare`, `justify`, `conflict`, `maintain`,
    /// `premises` or `derive`.
    pub op: String,
    /// The entity, for `state`, `what_if`, `step` and `declare`.
    #[serde(default)]
    pub entity: Option<String>,
    /// Its kind: hypothesis, claim, axiom, evidence, rule, conclusion, proof or contradiction.
    #[serde(default)]
    pub kind: Option<String>,
    /// For `step` and `what_if`: `verification`, `standing` or `freshness`.
    #[serde(default)]
    pub axis: Option<String>,
    /// For `step` and `what_if`: the value to reach.
    #[serde(default)]
    pub to: Option<String>,
    /// For `step`, `what_if` and `justify`: the rule or procedure behind it.
    #[serde(default)]
    pub rule: Option<String>,
    /// For `step` and `what_if`: ids of the evidence used.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// For `step` and `what_if`: why, in words a reviewer can check.
    #[serde(default)]
    pub justification: Option<String>,
    /// For `justify` and `conflict`: its name.
    #[serde(default)]
    pub id: Option<String>,
    /// For `justify`: what it supports.
    #[serde(default)]
    pub conclusion: Option<String>,
    /// For `justify`: what it rests on.
    #[serde(default)]
    pub premises: Vec<String>,
    /// For `conflict`: one side.
    #[serde(default)]
    pub a: Option<String>,
    /// For `conflict`: the other side.
    #[serde(default)]
    pub b: Option<String>,
    /// For `declare`: the formal content, one ground atom the constitution's rules can use (its
    /// predicate must be declared as an input there). Set once.
    #[serde(default)]
    pub statement: Option<String>,
    /// For `derive`: an atom with variables, such as `affected(X)`.
    #[serde(default)]
    pub query: Option<String>,
}

fn need<'a>(value: &'a Option<String>, name: &str, op: &str) -> Result<&'a str, McpError> {
    value
        .as_deref()
        .ok_or_else(|| McpError::invalid_params(format!("`{op}` needs `{name}`"), None))
}

fn refuse(message: impl Into<String>) -> McpError {
    McpError::invalid_params(message.into(), None)
}

impl EngineServer {
    fn step_request(args: &KnowledgeArgs, op: &str) -> Result<Request, McpError> {
        Ok(Request {
            entity: need(&args.entity, "entity", op)?.to_owned(),
            kind: need(&args.kind, "kind", op)?.to_owned(),
            axis: need(&args.axis, "axis", op)?.to_owned(),
            to: need(&args.to, "to", op)?.to_owned(),
            rule: need(&args.rule, "rule", op)?.to_owned(),
            evidence: args.evidence.clone(),
            // Never from the payload: whoever speaks here speaks for an agent.
            origin: "agent_declared".to_owned(),
            authority: None,
            justification: need(&args.justification, "justification", op)?.to_owned(),
        })
    }

    pub(crate) fn run_knowledge(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        let model = self.model();
        let mut store = self
            .store
            .lock()
            .map_err(|_| McpError::internal_error("the epistemic store is poisoned", None))?;
        let persisted = store.is_persisted();
        let op = args.op.as_str();
        match op {
            "state" => {
                let entity = need(&args.entity, "entity", op)?;
                Ok(entity_view(&store, model, entity))
            }
            "owed" => {
                let assessment = store.graph.assess(model, &store.ledger);
                let mut contradicted = Vec::new();
                let mut stale = Vec::new();
                for (entity, _) in store.graph.entities() {
                    let at = |axis| store.ledger.state(model, entity, axis).unwrap_or_default();
                    if at("standing") == "contradicted" {
                        contradicted.push(entity);
                    }
                    if at("freshness") == "stale" {
                        stale.push(entity);
                    }
                }
                fn cap(v: Vec<&str>) -> Vec<&str> {
                    v.into_iter().take(LIST_SHOWN).collect()
                }
                Ok(json!({
                    "investigate": cap(contradicted),
                    "revalidate": cap(stale),
                    "unsupported": assessment.unsupported.iter().take(LIST_SHOWN).collect::<Vec<_>>(),
                    "open_conflicts": assessment.open_conflicts.iter().take(LIST_SHOWN).collect::<Vec<_>>(),
                }))
            }
            "what_if" => {
                let request = Self::step_request(args, op)?;
                let effect = store
                    .graph
                    .what_if(model, &store.ledger, request)
                    .map_err(|e| refuse(e.to_string()))?;
                Ok(json!({"lost": effect.lost, "kept": effect.kept, "conflicts": effect.conflicts}))
            }
            "step" => {
                let request = Self::step_request(args, op)?;
                let version = store.version.clone();
                let mut recorded = None;
                store
                    .change(|s| {
                        recorded = Some(s.ledger.apply(model, &version, request)?.clone());
                        Ok(())
                    })
                    .map_err(refuse)?;
                Ok(json!({"recorded": recorded, "persisted": persisted}))
            }
            "declare" => {
                let (entity, kind) = (
                    need(&args.entity, "entity", op)?,
                    need(&args.kind, "kind", op)?,
                );
                let known = kind.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                    && model
                        .query(&format!("domain(kind, {kind})"))
                        .is_ok_and(|a| !a.is_empty());
                if !known {
                    return Err(refuse(format!("{kind} is not a kind")));
                }
                let statement = args.statement.as_deref();
                store
                    .change(|s| {
                        s.graph.declare(entity, kind)?;
                        match statement {
                            Some(text) => s.graph.set_statement(entity, text),
                            None => Ok(()),
                        }
                    })
                    .map_err(refuse)?;
                Ok(json!({"declared": entity, "statement": statement, "persisted": persisted}))
            }
            "justify" => {
                let j = Justification {
                    id: need(&args.id, "id", op)?.to_owned(),
                    conclusion: need(&args.conclusion, "conclusion", op)?.to_owned(),
                    premises: args.premises.clone(),
                    rule: need(&args.rule, "rule", op)?.to_owned(),
                };
                store.justify(j).map_err(refuse)?;
                Ok(json!({"justified": args.conclusion, "persisted": persisted}))
            }
            "conflict" => {
                let c = Conflict {
                    id: need(&args.id, "id", op)?.to_owned(),
                    a: need(&args.a, "a", op)?.to_owned(),
                    b: need(&args.b, "b", op)?.to_owned(),
                };
                store.conflict(c).map_err(refuse)?;
                Ok(json!({"conflict": args.id, "persisted": persisted}))
            }
            "maintain" => {
                let version = store.version.clone();
                let mut added = Vec::new();
                store
                    .change(|s| {
                        let graph = s.graph.clone();
                        added = graph.maintain(model, &version, &mut s.ledger)?;
                        Ok(())
                    })
                    .map_err(refuse)?;
                Ok(json!({"recorded": added, "persisted": persisted}))
            }
            "premises" => {
                let found = crate::derive::admissible(model, &store);
                Ok(json!({
                    "admissible": found.premises.iter().map(|(e, t)| json!({"entity": e, "statement": t})).collect::<Vec<_>>(),
                    "retained_conclusions": found.retained.iter().map(|(e, t)| json!({"entity": e, "statement": t})).collect::<Vec<_>>(),
                    "excluded": found.excluded,
                }))
            }
            "derive" => {
                let query = need(&args.query, "query", op)?;
                crate::derive::derive(model, &mut store, query, crate::check_proof).map_err(refuse)
            }
            other => Err(refuse(format!(
                "unknown op {other:?}; use state, owed, what_if, step, declare, justify, conflict, maintain, premises or derive"
            ))),
        }
    }
}

fn entity_view(store: &Store, model: &veritas_infer::Model, entity: &str) -> Json {
    let support = match store.graph.support(model, &store.ledger, entity) {
        Support::Unknown => "unknown",
        Support::Valid => "valid",
        Support::Invalid => "invalid",
    };
    let at = |axis| store.ledger.state(model, entity, axis).unwrap_or_default();
    let (v, s, f) = (at("verification"), at("standing"), at("freshness"));
    let label = column(model, &format!("epistemic_state({v}, {s}, {f}, L)"), "L").pop();
    let history: Vec<&crate::epistemic::Record> = store.ledger.history(entity).collect();
    let skip = history.len().saturating_sub(HISTORY_SHOWN);
    let justifications: Vec<&Justification> = store
        .graph
        .justifications()
        .iter()
        .filter(|j| j.conclusion == entity)
        .collect();
    let used_by: Vec<&str> = store
        .graph
        .justifications()
        .iter()
        .filter(|j| j.premises.iter().any(|p| p == entity))
        .map(|j| j.conclusion.as_str())
        .collect();
    let conflicts: Vec<&Conflict> = store
        .graph
        .conflicts()
        .iter()
        .filter(|c| c.a == entity || c.b == entity)
        .collect();
    json!({
        "entity": entity,
        "kind": store.graph.kind_of(entity),
        "statement": store.graph.statement_of(entity),
        "known": store.graph.kind_of(entity).is_some(),
        "label": label,
        "verification": v, "standing": s, "freshness": f,
        "support": support,
        "justifications": justifications.iter().map(|j| json!({"id": j.id, "premises": j.premises, "rule": j.rule})).collect::<Vec<_>>(),
        "used_by": used_by,
        "conflicts": conflicts.iter().map(|c| json!({"id": c.id, "a": c.a, "b": c.b})).collect::<Vec<_>>(),
        "history": history[skip..].iter().map(|r| json!({
            "seq": r.seq, "axis": r.request.axis, "from": r.from, "to": r.request.to,
            "rule": r.request.rule, "origin": r.request.origin, "evidence": r.request.evidence,
            "justification": r.request.justification, "constitution": r.constitution,
        })).collect::<Vec<_>>(),
        "history_omitted": skip,
    })
}
