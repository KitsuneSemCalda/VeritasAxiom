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
    /// `premises`, `derive`, `observe`, `calculate`, or by intent `assert`, `support`, `challenge`
    /// and `explain`.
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
    /// For `calculate`: a `veritas-calc` function such as `decimal.add`.
    #[serde(default)]
    pub function: Option<String>,
    /// For `calculate`: its arguments as text.
    #[serde(default)]
    pub calc_args: Vec<String>,
    /// For `calculate`: the result the claim asserts. Recorded only if the server computes the same.
    #[serde(default)]
    pub expect: Vec<String>,
    /// For `observe`: what the hooks must have seen pass, such as `tests_passed`.
    #[serde(default)]
    pub check: Option<String>,
    /// For `derive`: an atom with variables, such as `affected(X)`.
    #[serde(default)]
    pub query: Option<String>,
}

pub(crate) fn need<'a>(
    value: &'a Option<String>,
    name: &str,
    op: &str,
) -> Result<&'a str, McpError> {
    value
        .as_deref()
        .ok_or_else(|| McpError::invalid_params(format!("`{op}` needs `{name}`"), None))
}

pub(crate) fn refuse(message: impl std::fmt::Display) -> McpError {
    McpError::invalid_params(message.to_string(), None)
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

    /// Reaching `supported` or `verified` on the verification axis needs evidence that exists:
    /// every cited name must be a declared entity of kind evidence (the server declares the `obs:`
    /// and `calc:` ones itself). Other transitions keep citing free text, since there the evidence
    /// only names what changed. Without this an agent reaches `supported` on a name nobody
    /// recorded.
    fn evidence_exists(store: &Store, request: &Request) -> Result<(), McpError> {
        if request.axis != "verification"
            || !matches!(request.to.as_str(), "supported" | "verified")
        {
            return Ok(());
        }
        for id in &request.evidence {
            match store.graph.kind_of(id) {
                Some("evidence") => {}
                Some(kind) => {
                    return Err(refuse(format!(
                        "`{id}` is a {kind}, not evidence: only evidence supports a claim"
                    )));
                }
                None => {
                    return Err(refuse(format!(
                        "evidence `{id}` was never declared: declare it (kind evidence) first"
                    )));
                }
            }
        }
        Ok(())
    }

    /// Run one `knowledge` operation in process, with the same guards as the MCP tool, which calls
    /// this. It is public for the fuzz target, which drives it without a protocol in between.
    ///
    /// # Errors
    /// The refusal or protocol error of the operation; a refused operation changes nothing.
    pub fn run_knowledge(&self, args: &KnowledgeArgs) -> Result<Json, McpError> {
        // The intent operations are made of the ones below and call back into this function.
        if matches!(
            args.op.as_str(),
            "assert" | "support" | "challenge" | "explain"
        ) {
            return self.intent(args);
        }
        let model = self.model();
        let mut store = self
            .store
            .lock()
            .map_err(|_| McpError::internal_error("the epistemic store is poisoned", None))?;
        let persisted = store.is_persisted();
        let op = args.op.as_str();
        // Nothing that reports what is valid may report a conclusion the rules no longer give.
        if matches!(op, "state" | "owed" | "maintain" | "premises" | "derive") {
            crate::derive::revalidate(model, &mut store).map_err(refuse)?;
        }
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
                Self::evidence_exists(&store, &request)?;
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
                // `obs:` and `calc:` names are the server's own: such evidence is only what it recorded.
                if entity.starts_with("obs:")
                    || entity.starts_with("calc:")
                    || crate::profiles::RESERVED
                        .iter()
                        .any(|p| entity.starts_with(p))
                {
                    return Err(refuse(
                        "names starting with `obs:`, `calc:`, `prof:` or `cap:` are recorded by \
                         `observe`, `calculate` and `profiles`, not declared",
                    ));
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
                    engine: false,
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
            "observe" => self.observe_check(args, &mut store),
            "calculate" => self.calculate_claim(args, &mut store),
            "profiles" => self.sync_profiles(&mut store),
            other => Err(refuse(format!(
                "unknown op {other:?}; use state, owed, what_if, step, declare, justify, conflict, maintain, premises, derive, observe, calculate, profiles, assert, support, challenge or explain"
            ))),
        }
    }
}

/// How the server itself vouches for a step: the origin and rule are its own, never a payload's.
struct Voucher<'a> {
    origin: &'a str,
    rule: &'a str,
    why: String,
}

fn server_step(
    entity: &str,
    kind: &str,
    axis: &str,
    to: &str,
    evidence: &str,
    v: &Voucher<'_>,
) -> Request {
    Request {
        entity: entity.to_owned(),
        kind: kind.to_owned(),
        axis: axis.to_owned(),
        to: to.to_owned(),
        rule: v.rule.to_owned(),
        evidence: vec![evidence.to_owned()],
        origin: v.origin.to_owned(),
        authority: None,
        justification: v.why.clone(),
    }
}

/// Add the justification unless this very one is already there: recording the same thing twice is
/// not an error and not a second justification.
fn justify_once(s: &mut Store, j: Justification) -> Result<(), crate::epistemic::Refusal> {
    if s.graph.justifications().iter().any(|old| old.id == j.id) {
        return Ok(());
    }
    s.graph.justify(j)
}

const ORDER: [&str; 4] = ["unknown", "unverified", "supported", "verified"];

/// Take `entity` up the verification axis, one allowed step at a time, to `to` (and not past it).
fn climb(
    s: &mut Store,
    model: &veritas_infer::Model,
    version: &str,
    entity: (&str, &str),
    to: &str,
    evidence: &str,
    voucher: &Voucher<'_>,
) -> Result<(), crate::epistemic::Refusal> {
    let target = ORDER.iter().position(|o| *o == to).unwrap_or(0);
    loop {
        let have = s
            .ledger
            .state(model, entity.0, "verification")
            .unwrap_or_default();
        let at = ORDER.iter().position(|o| *o == have).unwrap_or(0);
        if at >= target {
            return Ok(());
        }
        s.ledger.apply(
            model,
            version,
            server_step(
                entity.0,
                entity.1,
                "verification",
                ORDER[at + 1],
                evidence,
                voucher,
            ),
        )?;
    }
}

impl EngineServer {
    /// `observe`: record what the hooks watched as evidence for a claim. The agent names the claim
    /// and the check; whether it passed, in which directory and on which working tree is read from
    /// the shared evidence, never from the call. The evidence entity is `obs:<check>:<tree>`, so a
    /// change of the tree is a different observation, and an older one for the same check goes
    /// stale (and with it whatever rested only on it).
    fn observe_check(&self, args: &KnowledgeArgs, store: &mut Store) -> Result<Json, McpError> {
        let op = "observe";
        let claim = need(&args.entity, "entity", op)?;
        let check = need(&args.check, "check", op)?;
        if !check.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            return Err(refuse(format!("{check:?} is not a check name")));
        }
        let model = self.model();
        let Some(context) = self.evidence.as_deref() else {
            return Err(refuse(
                "this server shares no hook evidence (started without a state directory), so \
                 nothing can be observed",
            ));
        };
        let seen = crate::evidence::observe(
            context.state.as_deref(),
            self.session().as_deref(),
            context.cwd.to_str(),
            Some(context.constitution.as_str()),
        );
        let Some(command) = seen.report["standing"][check].as_str().map(str::to_owned) else {
            return Err(refuse(format!(
                "no accepted observation of {check}: {} (set aside: {})",
                seen.report["what_to_do"]
                    .as_str()
                    .unwrap_or("it was not run by a hook in this session"),
                seen.report["set_aside"]
            )));
        };
        if store.graph.kind_of(claim) != Some("claim") {
            return Err(refuse(format!("{claim} is not a declared claim")));
        }
        // What the hooks saw is that this check passed, here, on this tree. It supports the claim
        // that says exactly that; a passing run is no evidence for a broader property of the
        // software, so any other claim is refused instead of resting on it.
        let proposition = format!("observed(\"{check}\")");
        if store.graph.statement_of(claim) != Some(proposition.as_str()) {
            return Err(refuse(format!(
                "an observation supports only the claim that states what was observed: declare \
                 the claim with the statement `{proposition}`; {claim} states {} (nothing was \
                 recorded)",
                store
                    .graph
                    .statement_of(claim)
                    .map_or("nothing".to_owned(), |t| format!("`{t}`"))
            )));
        }
        let tree = crate::evidence::tree_fingerprint(&context.cwd)
            .map_or_else(|| "untracked".to_owned(), |t| t[..12].to_owned());
        let observation = format!("obs:{check}:{tree}");
        let prefix = format!("obs:{check}:");
        let version = store.version.clone();
        let mut stale = Vec::new();
        store
            .change(|s| {
                s.graph.declare(&observation, "evidence")?;
                let at = |s: &Store, entity: &str, axis: &str| {
                    s.ledger.state(model, entity, axis).unwrap_or_default()
                };
                let voucher = Voucher {
                    origin: "observed",
                    rule: "hook_observation",
                    why: format!(
                        "the hooks saw this run and the working tree still matches \
                         ({observation}); the server read it, the agent only named the claim"
                    ),
                };
                let id = format!("hook:{check}:{tree}");
                climb(
                    s,
                    model,
                    &version,
                    (&observation, "evidence"),
                    "verified",
                    &id,
                    &voucher,
                )?;
                // Older observations of this check, on another tree, no longer describe it.
                let older: Vec<String> = s
                    .graph
                    .entities()
                    .filter(|(e, k)| {
                        *k == "evidence" && e.starts_with(&prefix) && *e != observation
                    })
                    .map(|(e, _)| e.to_owned())
                    .collect();
                for old in older {
                    if at(s, &old, "freshness") == "current" {
                        s.ledger.apply(
                            model,
                            &version,
                            server_step(
                                &old,
                                "evidence",
                                "freshness",
                                "stale",
                                &observation,
                                &voucher,
                            ),
                        )?;
                        stale.push(old);
                    }
                }
                // The claim rests on it: supported, with a justification that can fail later.
                climb(
                    s,
                    model,
                    &version,
                    (claim, "claim"),
                    "supported",
                    &observation,
                    &voucher,
                )?;
                justify_once(
                    s,
                    Justification {
                        id: format!("j:{claim}:{observation}"),
                        conclusion: claim.to_owned(),
                        premises: vec![observation.clone()],
                        rule: "hook_observation".to_owned(),
                        engine: false,
                    },
                )?;
                let graph = s.graph.clone();
                graph.maintain(model, &version, &mut s.ledger)?;
                if at(s, claim, "freshness") == "stale" {
                    s.ledger.apply(
                        model,
                        &version,
                        server_step(
                            claim,
                            "claim",
                            "freshness",
                            "current",
                            &observation,
                            &voucher,
                        ),
                    )?;
                }
                Ok(())
            })
            .map_err(refuse)?;
        Ok(json!({
            "recorded": observation,
            "claim": claim,
            "command": command,
            "older_observations_now_stale": stale,
            "persisted": store.is_persisted(),
        }))
    }
}

impl EngineServer {
    /// `profiles`: take the program profiles the operator stored (`--inspect`, `--refresh`) into the
    /// ledger. The call carries nothing: the server reads its own state directory and the
    /// programs on its own `PATH`, so an agent cannot name what is recorded or what it says.
    fn sync_profiles(&self, store: &mut Store) -> Result<Json, McpError> {
        let Some(dir) = self.evidence.as_deref().and_then(|c| c.state.as_deref()) else {
            return Err(refuse(
                "this server has no state directory, so it has no profiles to read",
            ));
        };
        let registry = crate::capability::Registry::open(dir).map_err(refuse)?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let done = crate::profiles::sync(self.model(), store, &registry, &path).map_err(refuse)?;
        Ok(json!({
            "recorded": done.recorded,
            "stale": done.stale,
            "skipped": done.skipped,
            "persisted": store.is_persisted(),
            "note": "evidence is what the program printed, seen by the server; the claim that it does what it says stays unchecked",
        }))
    }

    /// `calculate`: a claim that a calculation has a given result. The server runs the (pure,
    /// deterministic) `veritas-calc` function itself; if it gets what the claim says, the
    /// computation is recorded as `calc:<hash>` evidence with origin `computed` and the claim is
    /// supported by it. A different result records nothing and says what the result is, so a
    /// wrong expectation is corrected rather than stored.
    fn calculate_claim(&self, args: &KnowledgeArgs, store: &mut Store) -> Result<Json, McpError> {
        let op = "calculate";
        let claim = need(&args.entity, "entity", op)?;
        let function = need(&args.function, "function", op)?;
        if args.expect.is_empty() {
            return Err(refuse(
                "`calculate` needs `expect`: the result the claim asserts",
            ));
        }
        if store.graph.kind_of(claim) != Some("claim") {
            return Err(refuse(format!("{claim} is not a declared claim")));
        }
        let got =
            veritas_calc::call(function, &args.calc_args).map_err(|e| refuse(e.to_string()))?;
        if got != args.expect {
            return Err(refuse(format!(
                "the calculation gives {got:?}, not {:?}: nothing was recorded",
                args.expect
            )));
        }
        // A calculation proves one mathematical proposition: that this function of these arguments
        // gives this result. It supports the claim that states exactly that and no other; an
        // authentic calculation says nothing about a claim on some other subject.
        let proposition = calculation_proposition(function, &args.calc_args, &got)?;
        if store.graph.statement_of(claim) != Some(proposition.as_str()) {
            return Err(refuse(format!(
                "a calculation supports only the claim that states what it computed: declare the \
                 claim with the statement `{proposition}`; {claim} states {} (nothing was \
                 recorded)",
                store
                    .graph
                    .statement_of(claim)
                    .map_or("nothing".to_owned(), |t| format!("`{t}`"))
            )));
        }
        let model = self.model();
        let digest = {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            for part in std::iter::once(env!("CARGO_PKG_VERSION").to_owned())
                .chain(std::iter::once(function.to_owned()))
                .chain(args.calc_args.iter().cloned())
                .chain(std::iter::once("=>".to_owned()))
                .chain(got.iter().cloned())
            {
                hasher.update(part.len().to_le_bytes());
                hasher.update(part.as_bytes());
            }
            format!("{:x}", hasher.finalize())
        };
        let calculation = format!("calc:{}", &digest[..16]);
        let version = store.version.clone();
        let voucher = Voucher {
            origin: "computed",
            rule: "veritas_calc",
            why: format!(
                "the server computed {function}({}) = {got:?} with veritas-calc; the agent only \
                 stated the expected result",
                args.calc_args.join(", ")
            ),
        };
        store
            .change(|s| {
                s.graph.declare(&calculation, "evidence")?;
                let evidence = format!("veritas-calc:{function}");
                climb(
                    s,
                    model,
                    &version,
                    (&calculation, "evidence"),
                    "verified",
                    &evidence,
                    &voucher,
                )?;
                climb(
                    s,
                    model,
                    &version,
                    (claim, "claim"),
                    "supported",
                    &calculation,
                    &voucher,
                )?;
                justify_once(
                    s,
                    Justification {
                        id: format!("j:{claim}:{calculation}"),
                        conclusion: claim.to_owned(),
                        premises: vec![calculation.clone()],
                        rule: "veritas_calc".to_owned(),
                        engine: false,
                    },
                )?;
                Ok(())
            })
            .map_err(refuse)?;
        Ok(json!({
            "recorded": calculation,
            "claim": claim,
            "function": function,
            "result": got,
            "persisted": store.is_persisted(),
        }))
    }
}

pub(crate) fn entity_view(store: &Store, model: &veritas_infer::Model, entity: &str) -> Json {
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
    // Each evidence cited on the way to `supported` or `verified`, with who made the link. The
    // server checked its relevance only when it computed or observed the evidence itself; what an
    // agent cited is a declared association and stays labelled so.
    let evidence_links: Vec<Json> = store
        .ledger
        .history(entity)
        .filter(|r| {
            r.request.axis == "verification"
                && matches!(r.request.to.as_str(), "supported" | "verified")
        })
        .flat_map(|r| {
            r.request.evidence.iter().map(|id| {
                let checked = r.request.origin != "agent_declared";
                json!({
                    "evidence": id,
                    "seq": r.seq,
                    "origin": r.request.origin,
                    "relevance": if checked {
                        "checked by the server"
                    } else {
                        "declared by the agent, not checked"
                    },
                })
            })
        })
        .collect();
    json!({
        "evidence_links": evidence_links,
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

/// The proposition a calculation proves, as one ground atom a claim can state:
/// `calc("function", "arguments", "result")`. Text that would need escaping is refused, so one
/// calculation has exactly one spelling.
fn calculation_proposition(
    function: &str,
    arguments: &[String],
    result: &[String],
) -> Result<String, McpError> {
    let quote = |text: String| {
        if text
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
        {
            Err(refuse(
                "a calculation with quotes or control characters has no proposition",
            ))
        } else {
            Ok(format!("\"{text}\""))
        }
    };
    Ok(format!(
        "calc({}, {}, {})",
        quote(function.to_owned())?,
        quote(arguments.join(" "))?,
        quote(result.join(" "))?
    ))
}
