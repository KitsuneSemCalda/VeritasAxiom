//! The life of a learned rule as a candidate, kept in the epistemic ledger and nowhere else.
//!
//! A report from `--learn` is a measurement. This module is the operator's way of recording what
//! was done with it, with the entities and steps the constitution already defines:
//!
//! - `learnrun:<id>` is **evidence**: this search produced this report, read back and checked
//!   against its id. Origin `computed`, so it reaches `verified`; it says nothing about the rule.
//! - `learned:<id>` is a **hypothesis** resting on that evidence through a justification. It is
//!   recorded with the origin `agent_declared`, which is never trusted, so it stops at `supported`
//!   on its own. Only the operator's `approve`, an origin `human` with a named authority, takes it
//!   to `verified`; `reject` refutes it with the same authority.
//! - `learneval:<id>:<dataset>` is evidence from `revalidate`: the rule measured on a dataset the
//!   search never saw. A measurement that fails the search's own acceptance numbers makes the
//!   evidence behind the candidate stale, and truth maintenance carries that to the candidate.
//!
//! None of this is read by a decision. A learned rule affects inference only when the operator
//! adds the proposal to the constitution and regenerates the manifest; `in_force` says whether the
//! loaded constitution holds it. A candidate cannot change what the constitution says is trusted,
//! mandatory or needing approval: its head may not be a predicate the constitution uses (checked
//! when it is learned, proposed, recorded and approved), and nothing here writes the constitution.
//! These entities have names only this module records: an agent cannot declare them.

use std::path::Path;

use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use veritas_constitution::Constitution;
use veritas_infer::{Limits, Model};

use crate::decide::column;
use crate::epistemic::{Refusal, Voucher, hex};
use crate::learned;
use crate::names::{ConstitutionVersion, EntityId, JustificationId};
use crate::store::Store;
use crate::truth::{Justification, Support};

const RULE_RUN: &str = "learner_search";
const RULE_EVAL: &str = "independent_evaluation";
const RULE_OPERATOR: &str = "operator_decision";
/// Entity name prefixes only this module records.
pub const RESERVED: [&str; 3] = ["learned:", "learnrun:", "learneval:"];

/// What the operator's command runs against.
pub struct Context<'a> {
    /// The constitution the steps are recorded under.
    pub version: ConstitutionVersion,
    /// The loaded constitution, to say whether a rule is in force and whether it would load.
    pub constitution: &'a Constitution,
    /// The state directory (`learned/`, `proposals/`).
    pub state: &'a Path,
    /// The directory of the epistemic ledger.
    pub epistemic: &'a Path,
}

/// What the operator said, as flags.
pub struct Words<'a> {
    /// `--authority`: who answers for an approval or rejection.
    pub authority: Option<&'a str>,
    /// `--reason`.
    pub reason: Option<&'a str>,
    /// `--on`: the dataset a revalidation measures.
    pub dataset: Option<&'a Path>,
}

fn learned_name(id: &str) -> String {
    format!("learned:{id}")
}

fn run_name(id: &str) -> String {
    format!("learnrun:{id}")
}

fn clean(text: Option<&str>, what: &str) -> Result<String, String> {
    let text = text.map(str::trim).unwrap_or_default();
    if text.is_empty() || text.len() > 200 || text.chars().any(char::is_control) {
        return Err(format!(
            "{what} is needed: one line of at most 200 characters"
        ));
    }
    Ok(text.to_owned())
}

fn operator(
    entity: (&str, &str),
    axis: &str,
    to: &str,
    evidence: &str,
    authority: &str,
    why: String,
) -> Result<crate::epistemic::Request, String> {
    let mut request = Voucher {
        origin: "human",
        rule: RULE_OPERATOR,
        why,
    }
    .request(entity.0, entity.1, axis, to, &[evidence])
    .map_err(|e| e.to_string())?;
    request.authority = Some(authority.to_owned());
    Ok(request)
}

/// The text of the proposal file for `id` and its SHA-256, when `--promote-learned` wrote one.
pub(crate) fn proposal_digest(state: &Path, id: &str) -> Option<String> {
    let bytes = std::fs::read(state.join("proposals").join(format!("{id}.md"))).ok()?;
    Some(hex(&Sha256::digest(&bytes)))
}

/// Whether the loaded constitution holds every clause of the report, in the file the proposal
/// names. A rule that was edited, moved or withdrawn is not in force.
fn in_force(constitution: &Constitution, id: &str, clauses: &[String]) -> bool {
    let Some(text) = constitution.file(&format!("LEARNED_{}.md", &id[..12])) else {
        return false;
    };
    !clauses.is_empty()
        && clauses
            .iter()
            .all(|clause| text.lines().any(|line| line == clause))
}

/// A dry run of adopting the clauses: would the constitution plus them still load?
fn would_load(ctx: &Context<'_>, clauses: &[String]) -> Result<(), String> {
    crate::build_model_with(ctx.constitution, &clauses.join("\n"), Limits::default())
        .map(|_| ())
        .map_err(|e| format!("with these rules the constitution would not load: {e}"))
}

fn state_of(store: &Store, model: &Model, entity: &str, axis: &str) -> String {
    store.ledger.state(model, entity, axis).unwrap_or_default()
}

/// What the ledger says about a candidate, and whether the constitution holds it.
///
/// # Errors
/// A report that is not valid, or a ledger that cannot be read.
pub fn standing(model: &Model, ctx: &Context<'_>, id: &str) -> Result<Json, String> {
    let (_, clauses) = learned::checked_clauses(ctx.state, id)?;
    let store = Store::open_read_only(model, ctx.version.clone(), ctx.epistemic)
        .map_err(|e| e.to_string())?;
    let entity = learned_name(id);
    let recorded = store.graph.kind_of(&entity).is_some();
    let adopted = in_force(ctx.constitution, id, &clauses);
    let mut out = json!({"recorded": recorded, "in_force": adopted});
    if recorded {
        let (v, s, f) = (
            state_of(&store, model, &entity, "verification"),
            state_of(&store, model, &entity, "standing"),
            state_of(&store, model, &entity, "freshness"),
        );
        let label = column(model, &format!("epistemic_state({v}, {s}, {f}, L)"), "L");
        let support = match store.graph.support(model, &store.ledger, &entity) {
            Support::Valid => "valid",
            Support::Invalid => "invalid",
            Support::Unknown => "unknown",
        };
        out["verification"] = json!(v);
        out["standing"] = json!(s);
        out["freshness"] = json!(f);
        out["label"] = json!(label.first());
        out["support"] = json!(support);
        out["history"] = json!(
            store
                .ledger
                .history(&entity)
                .chain(store.ledger.history(&run_name(id)))
                .map(|r| json!({
                    "seq": r.seq, "entity": r.request.entity, "axis": r.request.axis,
                    "from": r.from, "to": r.request.to, "origin": r.request.origin,
                    "authority": r.request.authority, "rule": r.request.rule,
                    "justification": r.request.justification,
                }))
                .collect::<Vec<_>>()
        );
        // The adopted rule is not the approved one when the operator has not approved it, or the
        // candidate is not current: said, not enforced here (the constitution is the operator's).
        let approved = v == "verified";
        let usable = approved && s == "open" && f == "current";
        if adopted && !usable {
            out["warning"] = json!(
                "this rule is in the constitution but its candidate is not approved and current; revalidate it, approve it, or withdraw the file"
            );
        }
    } else if adopted {
        out["warning"] = json!(
            "this rule is in the constitution but no candidate was recorded for it in the ledger"
        );
    }
    Ok(out)
}

/// Run one lifecycle action: `record`, `approve`, `reject` or `revalidate`.
///
/// # Errors
/// The reason the action was refused; nothing is recorded then.
pub fn act(
    model: &Model,
    ctx: &Context<'_>,
    action: &str,
    id: &str,
    words: &Words<'_>,
) -> Result<Json, String> {
    // The report must be one this process can trust, and its clauses must not collide with the
    // constitution unless the operator already adopted them.
    let (canonical, clauses) = learned::checked_clauses(ctx.state, id)?;
    if clauses.is_empty() {
        return Err("the report learned no clause; there is no candidate".to_owned());
    }
    let adopted = in_force(ctx.constitution, id, &clauses);
    if !adopted {
        learned::stored_clauses(model, ctx.state, id)?;
        // Before the ledger is opened, so a refusal leaves nothing behind, not even its lock file.
        if matches!(action, "record" | "approve") {
            would_load(ctx, &clauses)?;
        }
    }
    let mut store =
        Store::open(model, ctx.version.clone(), ctx.epistemic).map_err(|e| e.to_string())?;
    let (candidate, run) = (learned_name(id), run_name(id));
    match action {
        "record" => {
            let reason = words.reason.map(str::trim).filter(|r| !r.is_empty());
            record(model, &mut store, id, &canonical, reason)?;
        }
        "approve" => {
            let authority = clean(words.authority, "`--authority`")?;
            let reason = clean(words.reason, "`--reason`")?;
            let digest = proposal_digest(ctx.state, id)
                .ok_or("there is no proposal for this report; run `--promote-learned` first")?;
            require_valid(model, &store, &candidate)?;
            let version = store.version.clone();
            store
                .change(|s| {
                    let why = format!("approved proposal {digest}: {reason}");
                    let request = operator(
                        (&candidate, "hypothesis"),
                        "verification",
                        "verified",
                        &run,
                        &authority,
                        why,
                    )
                    .map_err(Refusal::Missing)?;
                    s.ledger.apply(model, &version, request)?;
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
        }
        "reject" => {
            let authority = clean(words.authority, "`--authority`")?;
            let reason = clean(words.reason, "`--reason`")?;
            if store.graph.kind_of(&candidate).is_none() {
                return Err("no candidate was recorded for this report; run `record` first".into());
            }
            let version = store.version.clone();
            store
                .change(|s| {
                    let request = operator(
                        (&candidate, "hypothesis"),
                        "standing",
                        "refuted",
                        &run,
                        &authority,
                        format!("rejected: {reason}"),
                    )
                    .map_err(Refusal::Missing)?;
                    s.ledger.apply(model, &version, request)?;
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
        }
        "revalidate" => {
            let dataset = words
                .dataset
                .ok_or("`--learned revalidate` needs `--on <dataset.json>`")?;
            if store.graph.kind_of(&candidate).is_none() {
                return Err("no candidate was recorded for this report; run `record` first".into());
            }
            let outcome = revalidate(ctx, model, &mut store, id, &canonical, &clauses, dataset)?;
            return finish(model, ctx, id, action, Some(outcome));
        }
        other => return Err(format!("unknown action `{other}`")),
    }
    finish(model, ctx, id, action, None)
}

fn finish(
    model: &Model,
    ctx: &Context<'_>,
    id: &str,
    action: &str,
    outcome: Option<Json>,
) -> Result<Json, String> {
    // The lock is held until the store is dropped; read the result through a second, read-only view.
    let mut answer = standing(model, ctx, id)?;
    answer["action"] = json!(action);
    if let Some(outcome) = outcome {
        answer["measurement"] = outcome;
    }
    answer["next"] = json!(
        "recorded in the ledger only; the constitution and its manifest are the operator's to edit"
    );
    Ok(answer)
}

fn require_valid(model: &Model, store: &Store, candidate: &str) -> Result<(), String> {
    if store.graph.kind_of(candidate).is_none() {
        return Err("no candidate was recorded for this report; run `record` first".to_owned());
    }
    match store.graph.support(model, &store.ledger, candidate) {
        Support::Valid => {}
        _ => {
            return Err(
                "the candidate is not valid: it is stale, contradicted or refuted; revalidate it first"
                    .to_owned(),
            );
        }
    }
    let v = state_of(store, model, candidate, "verification");
    if v != "supported" {
        return Err(format!(
            "the candidate is {v}, not supported; only a supported candidate is approved"
        ));
    }
    Ok(())
}

fn record(
    model: &Model,
    store: &mut Store,
    id: &str,
    canonical: &str,
    reason: Option<&str>,
) -> Result<(), String> {
    let (candidate, run) = (learned_name(id), run_name(id));
    let version = store.version.clone();
    let dataset = canonical
        .lines()
        .find_map(|l| l.strip_prefix("dataset\t"))
        .unwrap_or_default()
        .to_owned();
    let holdout = canonical
        .lines()
        .find_map(|l| l.strip_prefix("holdout\t"))
        .unwrap_or_default()
        .replace('\t', " ");
    store
        .change(|s| {
            let fresh = s.graph.kind_of(&candidate).is_none();
            s.graph.declare(&run, "evidence")?;
            s.graph.declare(&candidate, "hypothesis")?;
            if !fresh {
                return Ok(());
            }
            s.ledger.climb(
                model,
                &version,
                (&run, "evidence"),
                "verified",
                &run,
                &Voucher {
                    origin: "computed",
                    rule: RULE_RUN,
                    why: format!(
                        "the learner produced report {id} from dataset {dataset}; read back and checked against its id"
                    ),
                },
            )?;
            let note = reason.map_or(String::new(), |r| format!("; {r}"));
            s.ledger.climb(
                model,
                &version,
                (&candidate, "hypothesis"),
                "supported",
                &run,
                &Voucher {
                    origin: "agent_declared",
                    rule: RULE_RUN,
                    why: format!(
                        "a candidate from a search, not a checked fact; held out (tp fp fn tn): {holdout}{note}"
                    ),
                },
            )?;
            s.graph.justify_once(Justification {
                id: JustificationId::try_from(format!("jl:{id}"))?,
                conclusion: EntityId::try_from(candidate.as_str())?,
                premises: vec![EntityId::try_from(run.as_str())?],
                rule: RULE_RUN.to_owned(),
                engine: false,
            })?;
            Ok(())
        })
        .map_err(|e| e.to_string())
}

/// Numbers from the stored acceptance limits: the most false positives and the least support.
pub(crate) fn acceptance(canonical: &str) -> (u64, u64) {
    let limits: Vec<u64> = canonical
        .lines()
        .find_map(|l| l.strip_prefix("restriction\tlimits\t"))
        .map(|rest| {
            rest.split('\t')
                .map(|f| f.parse::<u64>().unwrap_or(u64::MAX))
                .collect()
        })
        .unwrap_or_default();
    // max_body, max_vars, negation, recursion, linked, max_false_positives, min_support, holdout.
    (
        limits.get(5).copied().unwrap_or(0),
        limits.get(6).copied().unwrap_or(1),
    )
}

fn revalidate(
    ctx: &Context<'_>,
    model: &Model,
    store: &mut Store,
    id: &str,
    canonical: &str,
    clauses: &[String],
    dataset: &Path,
) -> Result<Json, String> {
    let measured = learned::measure(id, canonical, clauses, dataset)?;
    if measured["same_dataset"] == true {
        return Err(
            "this is the dataset the report was learned from; its numbers are the training numbers again, not a revalidation"
                .to_owned(),
        );
    }
    let on = measured["dataset"].as_str().unwrap_or_default().to_owned();
    let count = |key: &str| measured["metrics"][key].as_u64().unwrap_or(0);
    let (false_positives, true_positives) = (count("false_positives"), count("true_positives"));
    let (max_false_positives, min_support) = acceptance(canonical);
    let mut failures = Vec::new();
    if false_positives > max_false_positives {
        failures.push(format!(
            "{false_positives} false positives, the search accepted at most {max_false_positives}"
        ));
    }
    if true_positives < min_support {
        failures.push(format!(
            "{true_positives} true positives, the search required at least {min_support}"
        ));
    }
    // A rule the operator has not adopted must still load; one that is in force already does.
    if !in_force(ctx.constitution, id, clauses)
        && let Err(why) = would_load(ctx, clauses)
    {
        failures.push(why);
    }
    let (candidate, run) = (learned_name(id), run_name(id));
    let evaluation = format!("learneval:{}:{}", &id[..12], &on[..12]);
    let version = store.version.clone();
    let passed = failures.is_empty();
    let summary = format!(
        "measured on dataset {on}: tp {true_positives}, fp {false_positives}, fn {}, tn {}{}",
        count("false_negatives"),
        count("true_negatives"),
        if passed {
            String::new()
        } else {
            format!("; failed: {}", failures.join("; "))
        }
    );
    store
        .change(|s| {
            s.graph.declare(&evaluation, "evidence")?;
            if s.ledger
                .state(model, &evaluation, "verification")
                .as_deref()
                == Some("unknown")
            {
                s.ledger.climb(
                    model,
                    &version,
                    (&evaluation, "evidence"),
                    "verified",
                    &evaluation,
                    &Voucher {
                        origin: "computed",
                        rule: RULE_EVAL,
                        why: summary.clone(),
                    },
                )?;
            }
            let voucher = Voucher {
                origin: "computed",
                rule: RULE_EVAL,
                why: summary.clone(),
            };
            let stale_run = state_of(s, model, &run, "freshness") == "stale";
            if passed && stale_run {
                s.ledger.apply(
                    model,
                    &version,
                    voucher.request(&run, "evidence", "freshness", "current", &[&evaluation])?,
                )?;
            } else if !passed && !stale_run {
                s.ledger.apply(
                    model,
                    &version,
                    voucher.request(&run, "evidence", "freshness", "stale", &[&evaluation])?,
                )?;
            }
            // What rests on the evidence follows it: stale when it is, current again when the
            // evidence is and nothing else is against the candidate.
            let graph = s.graph.clone();
            graph.maintain(model, &version, &mut s.ledger)?;
            let stale = state_of(s, model, &candidate, "freshness") == "stale";
            if passed && stale {
                s.ledger.apply(
                    model,
                    &version,
                    voucher.request(
                        &candidate,
                        "hypothesis",
                        "freshness",
                        "current",
                        &[&evaluation],
                    )?,
                )?;
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let mut out = measured;
    out["passed"] = json!(passed);
    out["failures"] = json!(failures);
    out["evidence"] = json!(evaluation);
    Ok(out)
}
