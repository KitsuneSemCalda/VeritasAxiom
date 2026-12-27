//! Why a decision came out as it did, kept when it was made.
//!
//! The record of decisions says what was decided. This says from what: the constitution's version,
//! the routing hints, the rules and premises in the checked proof, and what the proof left assumed.
//! It is written beside the record, under the decision's own id, because the rules may be different
//! by the time somebody asks: an explanation rebuilt from today's constitution would be a guess, so
//! a decision without one is shown as having none.
//!
//! What it never keeps: the arguments of a fact, the source label an agent wrote, a request's text.
//! A premise is its predicate and who stood behind it; a rule is the constitution's own text.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use veritas_infer::Model;

use crate::decide::column;
use crate::decisions;

const FILE: &str = "explanations.jsonl";
const LIST_LIMIT: usize = 32;
const NODE_LIMIT: usize = 64;
const RULE_CHARS: usize = 240;

/// One step of the proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Its number in the proof.
    pub id: usize,
    /// The predicate, without arguments.
    pub pred: String,
    /// `constitution` (a fact of the rules), `rule`, `server` (the server computed it) or `caller`
    /// (somebody outside said it: the agent's claim, or what the hooks watched).
    pub basis: String,
    /// The premises, as node numbers.
    pub premises: Vec<usize>,
}

/// What a decision was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explanation {
    /// The decision's id in the record of decisions.
    pub decision: String,
    /// The constitution's version.
    pub constitution: String,
    /// The risk the words of the request suggested, when there were words.
    pub text_risk: Option<String>,
    /// Whether that was only the default, with no risk word matched.
    pub risk_defaulted: bool,
    /// The skill the words suggested.
    pub skill: Option<String>,
    /// Each action class with the risk the constitution gives it; `unknown` when it gives none.
    pub action_risk: Vec<(String, String)>,
    /// The outcome that won.
    pub outcome: String,
    /// The reasons the rules derived.
    pub reasons: Vec<String>,
    /// The rules in the proof, once each.
    pub rules: Vec<String>,
    /// The proof, without arguments.
    pub proof: Vec<Node>,
    /// The node that is the conclusion.
    pub root: usize,
    /// Steps of the proof not kept here because there were too many.
    pub omitted: usize,
    /// Predicates the proof needs to be absent. The checker cannot confirm an absence on its own, so
    /// with any of these the proof holds on condition that the producer's model was complete.
    pub assumed_absent: Vec<String>,
    /// Checks that were owed, as (check, action).
    pub missing: Vec<(String, String)>,
}

pub(crate) fn short(text: &str) -> String {
    let mut out: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(RULE_CHARS)
        .collect();
    if text.chars().count() > RULE_CHARS {
        out.push('…');
    }
    out
}

/// The predicate of a rendered atom.
fn pred(atom: &str) -> String {
    let name = atom.trim_start_matches("not ").split('(').next();
    short(name.unwrap_or("?").trim())
}

fn texts(list: &Json) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .take(LIST_LIMIT)
        .map(short)
        .collect()
}

impl Explanation {
    /// The explanation of `body`, an answer of `decide`, for the decision `id`.
    #[must_use]
    pub fn of(model: &Model, constitution: &str, id: &str, body: &Json) -> Self {
        let proof = &body["justification"]["proof"];
        let nodes: &[Json] = proof["nodes"].as_array().map_or(&[], Vec::as_slice);
        let mut rules: Vec<String> = Vec::new();
        for rule in nodes.iter().filter_map(|n| n["rule"].as_str()) {
            let rule = short(rule);
            if rules.len() < LIST_LIMIT && !rules.contains(&rule) {
                rules.push(rule);
            }
        }
        let action_risk = body["per_action"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["action"].as_str())
            .take(LIST_LIMIT)
            .map(|action| {
                // An action name is a checked symbol, so it can be put in a query.
                let risk = column(model, &format!("action_risk({action}, R)"), "R").pop();
                (short(action), risk.unwrap_or_else(|| "unknown".to_owned()))
            })
            .collect();
        let mut assumed: Vec<String> =
            texts(&body["justification"]["verified"]["negations_confirmed_against_model"])
                .iter()
                .map(|a| pred(a))
                .collect();
        assumed.sort();
        assumed.dedup();
        Self {
            decision: id.to_owned(),
            constitution: short(constitution),
            text_risk: body["routing"]["risk"].as_str().map(short),
            risk_defaulted: body["routing"]["risk_defaulted"] == true,
            skill: body["routing"]["skill"].as_str().map(short),
            action_risk,
            outcome: short(body["decision"].as_str().unwrap_or("unknown")),
            reasons: texts(&body["reasons"]).iter().map(|r| pred(r)).collect(),
            rules,
            proof: nodes
                .iter()
                .take(NODE_LIMIT)
                .enumerate()
                .map(|(at, n)| Node {
                    id: at,
                    pred: pred(n["fact"].as_str().unwrap_or("?")),
                    basis: match n["basis"].as_str() {
                        Some("asserted") => "constitution",
                        Some("rule") => "rule",
                        _ if n["computed_by_server"] == true => "server",
                        _ => "caller",
                    }
                    .to_owned(),
                    premises: n["premises"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| usize::try_from(p.as_u64()?).ok())
                        .take(LIST_LIMIT)
                        .collect(),
                })
                .collect(),
            root: proof["root"]
                .as_u64()
                .and_then(|r| usize::try_from(r).ok())
                .unwrap_or(0),
            omitted: nodes.len().saturating_sub(NODE_LIMIT),
            assumed_absent: assumed,
            missing: body["required_checks"]["missing"]
                .as_array()
                .into_iter()
                .flatten()
                .take(LIST_LIMIT)
                .filter_map(|m| Some((short(m["check"].as_str()?), short(m["action"].as_str()?))))
                .collect(),
        }
    }

    /// The risk to file the decision under: the strictest of the words' and the actions', with an
    /// action the constitution does not know above them all.
    #[must_use]
    pub fn risk(&self) -> &str {
        const ORDER: [&str; 5] = ["low", "medium", "high", "critical", "unknown"];
        self.action_risk
            .iter()
            .map(|(_, risk)| risk.as_str())
            .chain(self.text_risk.as_deref())
            .filter_map(|risk| ORDER.iter().position(|o| *o == risk))
            .max()
            .map_or("none", |at| ORDER[at])
    }
}

/// Keep one. Best effort and bounded like the record of decisions; nothing reads it to decide.
///
/// # Errors
/// When the state directory or the file cannot be used.
pub fn record(dir: &Path, explanation: &Explanation) -> Result<(), String> {
    let line = serde_json::to_string(explanation).map_err(|e| e.to_string())?;
    decisions::append_bounded(dir, FILE, &line)
}

/// The newest `limit`, oldest first.
#[must_use]
pub fn read(dir: &Path, limit: usize) -> Vec<Explanation> {
    decisions::read_lines(dir, FILE, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Nothing the agent can send reaches these places today; the promise is about what is kept if
    /// something ever does.
    #[test]
    fn a_fact_is_kept_as_its_predicate_and_never_with_its_arguments_or_its_source() {
        let model = veritas_infer::Program::parse("a(b).")
            .unwrap()
            .solve(veritas_infer::Limits::default())
            .unwrap();
        let body = json!({
            "decision": "ask_human", "per_action": [], "reasons": ["why(\"S3CRET\")"],
            "justification": {
                "proof": {"root": 0, "nodes": [
                    {"id": 0, "fact": "said(\"S3CRET\", 1)", "basis": "evidence", "source": "S3CRET",
                     "computed_by_server": false}]},
                "verified": {"negations_confirmed_against_model": ["not_done(\"S3CRET\")"]}},
        });
        let kept = Explanation::of(&model, "v", "d0", &body);
        let text = serde_json::to_string(&kept).unwrap();
        assert!(!text.contains("S3CRET"), "{text}");
        assert_eq!(
            (kept.proof[0].pred.as_str(), kept.proof[0].basis.as_str()),
            ("said", "caller")
        );
        assert_eq!(kept.assumed_absent, ["not_done"]);
        assert_eq!(kept.reasons, ["why"]);
    }
}
