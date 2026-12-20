//! Epistemic operations by intent: `assert`, `support`, `challenge` and `explain`.
//!
//! Each one is a composition of the primitive operations of `knowledge`, called through the same
//! entry point, so every guard of the primitives (evidence must exist, the agent never verifies,
//! the constitution allows the step) applies to them unchanged. Nothing here decides a state. Each
//! validates everything it needs before it acts, so a refusal leaves the store as it was, and
//! answers with one envelope: the result, why, the evidence used, what was affected, what it does
//! not establish, what is still owed and what can be done next.

use rmcp::ErrorData as McpError;
use serde_json::{Value as Json, json};

use crate::EngineServer;
use crate::knowledge::{KnowledgeArgs, need, refuse};

/// Kinds an agent states by intent. Axioms, proofs and conclusions are not stated: an axiom needs
/// an authority and the others are produced by the server.
const STATED: [&str; 2] = ["claim", "hypothesis"];

impl EngineServer {
    /// Run one of the intent operations. `args.op` is one of the four names.
    pub(crate) fn intent(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        match args.op.as_str() {
            "assert" => self.assert_intent(args),
            "support" => self.support_intent(args),
            "challenge" => self.challenge_intent(args),
            "explain" => {
                let entity = need(&args.entity, "entity", "explain")?;
                let view = self.view(entity)?;
                Ok(envelope(
                    "explained",
                    &view,
                    "what the server holds about this entity, read from the store; nothing was \
                     changed",
                    &[],
                    &[],
                ))
            }
            other => Err(refuse(format!("{other:?} is not an intent operation"))),
        }
    }

    fn primitive(&self, args: KnowledgeArgs) -> Result<Json, McpError> {
        self.run_knowledge(&args)
    }

    fn view(&self, entity: &str) -> Result<Json, McpError> {
        self.primitive(KnowledgeArgs {
            op: "state".into(),
            entity: Some(entity.to_owned()),
            ..KnowledgeArgs::default()
        })
    }

    /// State a claim or hypothesis: declared with its statement and recorded as stated, nothing
    /// attached. Whether it is true is not asked.
    fn assert_intent(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        let op = "assert";
        let entity = need(&args.entity, "entity", op)?;
        need(&args.statement, "statement", op)?;
        let kind = args.kind.as_deref().unwrap_or("claim");
        if !STATED.contains(&kind) {
            return Err(refuse(format!(
                "an agent states a claim or a hypothesis, not a {kind}: an axiom needs an \
                 authority, and conclusions and proofs are produced by the server"
            )));
        }
        // What the entity already has decides what is left to do, read before anything is written:
        // an entity a primitive `step` recorded without declaring it is `unverified` already, and
        // asking for that step again would refuse after the declaration was made.
        let known = self.view(entity)?;
        self.primitive(KnowledgeArgs {
            op: "declare".into(),
            entity: Some(entity.to_owned()),
            kind: Some(kind.to_owned()),
            statement: args.statement.clone(),
            ..KnowledgeArgs::default()
        })?;
        if known["verification"] == "unknown" {
            self.step_verification(entity, kind, "unverified", &[], "stated by the agent")?;
        }
        let view = self.view(entity)?;
        Ok(envelope(
            "asserted",
            &view,
            "stated by the agent; nothing supports it yet",
            &[],
            &[entity],
        ))
    }

    /// Attach evidence that already exists to a claim or hypothesis and move it to `supported`.
    fn support_intent(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        let op = "support";
        let entity = need(&args.entity, "entity", op)?;
        let why = need(&args.justification, "justification", op)?;
        if args.evidence.is_empty() {
            return Err(refuse(
                "`support` needs `evidence`: the declared evidence entities that back the claim",
            ));
        }
        let before = self.view(entity)?;
        let kind = before["kind"].as_str().unwrap_or_default().to_owned();
        if !STATED.contains(&kind.as_str()) {
            return Err(refuse(format!(
                "`{entity}` is not a declared claim or hypothesis (it is {:?}); assert it first",
                before["kind"]
            )));
        }
        // Every cited evidence is checked before anything is recorded.
        for id in &args.evidence {
            let found = self.view(id)?;
            if found["kind"] != "evidence" {
                return Err(refuse(format!(
                    "`{id}` is not declared evidence (it is {:?}): declare it first, or use \
                     `calculate` or `observe` when the server can establish it itself",
                    found["kind"]
                )));
            }
        }
        if before["verification"] == "unknown" {
            self.step_verification(entity, &kind, "unverified", &[], "stated by the agent")?;
        }
        self.step_verification(entity, &kind, "supported", &args.evidence, why)?;
        let view = self.view(entity)?;
        Ok(envelope(
            "supported",
            &view,
            why,
            &args.evidence.iter().map(String::as_str).collect::<Vec<_>>(),
            &[entity],
        ))
    }

    /// Record that two entities cannot both stand and let the constitution's rules put the right
    /// ones in question.
    fn challenge_intent(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        let op = "challenge";
        let (a, b) = (need(&args.a, "a", op)?, need(&args.b, "b", op)?);
        let id = need(&args.id, "id", op)?;
        self.primitive(KnowledgeArgs {
            op: "conflict".into(),
            id: Some(id.to_owned()),
            a: Some(a.to_owned()),
            b: Some(b.to_owned()),
            ..KnowledgeArgs::default()
        })?;
        let recorded = self.primitive(KnowledgeArgs {
            op: "maintain".into(),
            ..KnowledgeArgs::default()
        })?;
        let affected: Vec<String> = recorded["recorded"]
            .as_array()
            .map(|all| {
                all.iter()
                    .filter_map(|r| r["entity"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let view = self.view(a)?;
        let mut answer = envelope(
            "challenged",
            &view,
            "a conflict between the two was recorded and its consequences applied by the rules",
            &[],
            &affected.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        answer["conflict"] = json!({"id": id, "a": a, "b": b});
        answer["other_side"] = self.view(b)?;
        if let Some(limits) = answer["limits"].as_array_mut() {
            limits.push(json!(
                "a conflict is a recognised incompatibility, not a proof that either side is \
                 false; a side the server itself computed or observed is not put in question by \
                 an agent's conflict"
            ));
        }
        Ok(answer)
    }

    fn step_verification(
        &self,
        entity: &str,
        kind: &str,
        to: &str,
        evidence: &[String],
        why: &str,
    ) -> Result<Json, McpError> {
        self.primitive(KnowledgeArgs {
            op: "step".into(),
            entity: Some(entity.to_owned()),
            kind: Some(kind.to_owned()),
            axis: Some("verification".into()),
            to: Some(to.to_owned()),
            rule: Some("intent".into()),
            evidence: evidence.to_vec(),
            justification: Some(why.to_owned()),
            ..KnowledgeArgs::default()
        })
    }
}

/// The one shape every intent answers with. `limits`, `owed` and `next` are read from the state,
/// never supplied by the caller.
fn envelope(result: &str, view: &Json, why: &str, used: &[&str], affected: &[&str]) -> Json {
    let (limits, owed, next) = reading(view);
    json!({
        "result": result,
        "entity": view["entity"],
        "label": view["label"],
        "justification": why,
        "evidence_used": used,
        "affected": affected,
        "state": view,
        "limits": limits,
        "owed": owed,
        "next": next,
    })
}

/// What the state does not establish, what is still owed, and what can be done about it.
fn reading(view: &Json) -> (Vec<Json>, Vec<Json>, Vec<Json>) {
    let (mut limits, mut owed, mut next) = (Vec::new(), Vec::new(), Vec::new());
    let text = |key: &str| view[key].as_str().unwrap_or_default();
    if view["known"] == false {
        limits.push(json!(
            "not in the store: unknown, which is not the same as false"
        ));
        owed.push(json!("it was never stated"));
        next.push(json!("assert it with a statement"));
        return (limits, owed, next);
    }
    match text("verification") {
        "unknown" => {
            owed.push(json!("nobody has stated it"));
            next.push(json!("assert it"));
        }
        "unverified" => {
            limits.push(json!("stated, with nothing attached: not supported"));
            owed.push(json!("evidence"));
            next.push(json!(
                "support it with declared evidence, or use calculate / observe when the server \
                 can establish it"
            ));
        }
        "supported" => {
            let links = view["evidence_links"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            if links.iter().any(|l| l["origin"] == "agent_declared") {
                limits.push(json!(
                    "the link from the evidence to this claim was declared by the agent; the \
                     server did not check that the evidence is about it"
                ));
            }
            limits.push(json!(
                "supported is not verified: an agent can never verify"
            ));
            next.push(json!("the operator attests it to make it verified"));
        }
        "verified" => {
            limits.push(json!(
                "verified by a trusted origin; that is provenance and integrity, not truth of \
                 the statement in the world"
            ));
        }
        _ => {}
    }
    if text("standing") == "contradicted" {
        let ids: Vec<&str> = view["conflicts"]
            .as_array()
            .map(|all| all.iter().filter_map(|c| c["id"].as_str()).collect())
            .unwrap_or_default();
        owed.push(json!(format!("an investigation of the conflict {ids:?}")));
        next.push(json!("refute one side with evidence that settles it"));
        limits.push(json!(
            "contradicted is not refuted: it is kept out of derivations, not taken as false"
        ));
    }
    if text("standing") == "refuted" {
        limits.push(json!("refuted: it stays in the history and is not used"));
    }
    if text("freshness") == "stale" {
        owed.push(json!("revalidation: what it rests on changed"));
        next.push(json!("check it again and step it back to current"));
    }
    (limits, owed, next)
}
