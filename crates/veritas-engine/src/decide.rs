//! The decision procedure behind the `decide` tool and the hooks: one function, so both give the
//! same answer for the same facts.

use serde_json::{Value as Json, json};
use veritas_classify::Classifier;
use veritas_infer::{Model, TaskFact};

use crate::{MAX_TASK_FACTS, MeasureArg, check_proof, proof_json};

/// Action classes accepted in one `decide` call.
pub const MAX_ACTIONS: usize = 50;
/// Measurements accepted in one `decide` call.
pub const MAX_MEASUREMENTS: usize = 20;

/// Why a decision could not be made.
#[derive(Debug, PartialEq, Eq)]
pub enum DecideError {
    /// The input is wrong; the caller can fix it.
    Invalid(String),
    /// The server failed: no single outcome, or a proof the checker refused.
    Internal(String),
}

/// What to decide.
#[derive(Debug, Default)]
pub struct DecideInput<'a> {
    /// The request text, routed by keywords.
    pub text: Option<&'a str>,
    /// Action classes the agent plans.
    pub actions: Vec<String>,
    /// `has_evidence(...)` facts: what an agent claims. Not proof for a check that needs a witness.
    pub evidence: Vec<TaskFact>,
    /// `observed_evidence(...)` facts, built by the hook from what it watched. The MCP tool has no
    /// way to fill this: it is not a field of its arguments.
    pub observed: Vec<TaskFact>,
    /// `calc` calls whose single result becomes `measured(name, result)`.
    pub measurements: &'a [MeasureArg],
}

fn invalid(message: impl Into<String>) -> DecideError {
    DecideError::Invalid(message.into())
}

/// A bare lowercase symbol: the only shape accepted for action and measurement names.
pub(crate) fn symbol(name: &str, what: &str) -> Result<(), String> {
    if crate::names::is_symbol(name) {
        Ok(())
    } else {
        Err(format!(
            "{what} must be a lowercase name of letters, digits and `_` (at most 64)"
        ))
    }
}

/// A `calc` result as a Datalog constant: an integer, a bare symbol or a quoted string.
pub(crate) fn constant(result: &str) -> Result<String, String> {
    let integer = result.parse::<i64>().is_ok() && !result.starts_with('+');
    let bare = symbol(result, "").is_ok();
    if integer || bare {
        return Ok(result.to_owned());
    }
    if result.chars().any(|c| c.is_control() && c != '\n') {
        return Err("a measurement result contains a control character".to_owned());
    }
    let escaped = result
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    Ok(format!("\"{escaped}\""))
}

/// All values of `var` over the answers to `query`, sorted and without repeats.
pub(crate) fn column(model: &Model, query: &str, var: &str) -> Vec<String> {
    let mut out: Vec<String> = model
        .query(query)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|mut binding| binding.remove(var).map(|value| value.to_string()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// A value as plain text: a symbol or string unquoted, an integer in decimal.
pub(crate) fn text_of(value: &veritas_infer::Value) -> String {
    use veritas_infer::Value;
    match value {
        Value::Sym(s) | Value::Str(s) => s.clone(),
        Value::Int(i) => i.to_string(),
    }
}

/// Decide from the constitution's rules. The text risk, the planned actions and the measurements
/// are built here from the arguments, so a caller cannot forge them through `evidence`, which
/// must be `has_evidence(...)` facts.
///
/// # Errors
/// [`DecideError::Invalid`] for bad input, [`DecideError::Internal`] when the rules do not give
/// exactly one outcome or the independent checker refuses the proof.
pub fn decide(
    model: &Model,
    classifier: &Classifier,
    input: DecideInput<'_>,
) -> Result<Json, DecideError> {
    decide_checked(model, classifier, input, check_proof)
}

/// [`decide`] with the proof checker as a parameter, so a test can make it refuse. Nothing but
/// [`decide`] and tests calls it.
pub(crate) fn decide_checked(
    model: &Model,
    classifier: &Classifier,
    input: DecideInput<'_>,
    check: impl Fn(&Model, &veritas_infer::ProofGraph) -> Result<Json, String>,
) -> Result<Json, DecideError> {
    if input.text.is_none() && input.actions.is_empty() {
        return Err(invalid("give `text`, `actions` or both"));
    }
    if input.actions.len() > MAX_ACTIONS || input.measurements.len() > MAX_MEASUREMENTS {
        return Err(invalid(format!(
            "at most {MAX_ACTIONS} actions and {MAX_MEASUREMENTS} measurements per call"
        )));
    }
    let mut task: Vec<TaskFact> = Vec::new();

    // The classifier's verdict is computed here; the caller cannot supply it.
    let routing = match input.text {
        Some(text) => {
            let got =
                crate::boundary::classify(classifier, text).map_err(|e| invalid(e.to_string()))?;
            task.push(
                TaskFact::computed(&format!("text_risk({})", got.risk.name()), "classifier")
                    .map_err(|e| invalid(e.to_string()))?,
            );
            Some(got)
        }
        None => None,
    };

    // A name the constitution lists as an alias (`action_alias`) means the action it points to; an
    // agent cannot know the table's vocabulary, and a name that means nothing known asks a person.
    let mut actions: Vec<String> = Vec::new();
    let mut aliased = Vec::new();
    for requested in &input.actions {
        symbol(requested, "an action").map_err(invalid)?;
        let target = column(model, &format!("action_alias({requested}, T)"), "T");
        match target.into_iter().next() {
            Some(target) => {
                aliased.push(json!({"requested": requested, "as": target}));
                actions.push(target);
            }
            None => actions.push(requested.clone()),
        }
    }
    actions.sort_unstable();
    actions.dedup();
    for action in &actions {
        task.push(
            TaskFact::parse(&format!("planned_action({action})"), "agent")
                .map_err(|e| invalid(e.to_string()))?,
        );
    }

    // Evidence is the one kind of fact accepted from outside; the others are built here.
    for fact in input.evidence {
        if fact.pred() != "has_evidence" {
            return Err(invalid(format!(
                "`facts` takes only has_evidence(...) here, not {}; use `actions` and `measurements`",
                fact.pred()
            )));
        }
        task.push(fact);
    }

    for fact in input.observed {
        match fact.pred() {
            "observed_evidence" => task.push(fact),
            // Only when the rules declare it: a constitution that never asked for the tree state
            // behaves as before, and one that did gets it.
            "observed_tree" => {
                if model.knows("observed_tree") {
                    task.push(fact);
                }
            }
            other => return Err(invalid(format!("{other} is not observed evidence"))),
        }
    }

    let mut measured = Vec::new();
    for measurement in input.measurements {
        symbol(&measurement.name, "a measurement name").map_err(invalid)?;
        // A name the constitution binds to a function may only hold that function's result.
        let bound = column(
            model,
            &format!("measurement_function({}, F)", measurement.name),
            "F",
        );
        if let Some(allowed) = bound
            .iter()
            .find(|f| f.trim_matches('"') != measurement.function)
        {
            return Err(invalid(format!(
                "{} is bound to {allowed}; {} cannot produce it",
                measurement.name, measurement.function
            )));
        }
        let result = crate::boundary::calc(&measurement.function, &measurement.args)
            .map_err(|e| invalid(e.to_string()))?;
        let [value] = result.as_slice() else {
            return Err(invalid(format!(
                "{} returned {} values; a measurement needs exactly one",
                measurement.function,
                result.len()
            )));
        };
        task.push(
            TaskFact::computed(
                &format!(
                    "measured({}, {})",
                    measurement.name,
                    constant(value).map_err(invalid)?
                ),
                &format!("calc:{}", measurement.function),
            )
            .map_err(|e| invalid(e.to_string()))?,
        );
        measured.push(json!({
            "name": measurement.name,
            "function": measurement.function,
            "result": value,
        }));
    }
    if task.len() > MAX_TASK_FACTS {
        return Err(invalid(format!("at most {MAX_TASK_FACTS} facts per call")));
    }

    let model =
        crate::boundary::with_task_facts(model, &task).map_err(|e| invalid(e.to_string()))?;
    let internal = |message: String| DecideError::Internal(message);
    let overall = column(&model, "overall(O)", "O");
    let [decision] = overall.as_slice() else {
        return Err(internal(format!(
            "expected one overall outcome, got {overall:?}"
        )));
    };
    let graph = model
        .explain(&format!("overall({decision})"))
        .map_err(|e| internal(e.to_string()))?
        .ok_or_else(|| internal(format!("no proof for overall({decision})")))?;
    let verified = check(&model, &graph).map_err(|e| internal(format!("proof rejected: {e}")))?;

    let per_action: Vec<Json> = actions
        .iter()
        .map(|action| {
            json!({
                "action": action,
                "outcome": column(&model, &format!("decision({action}, O)"), "O"),
            })
        })
        .collect();
    let missing: Vec<Json> = model
        .query("missing_check(A, C)")
        .map_err(|e| internal(e.to_string()))?
        .into_iter()
        .map(|binding| {
            let get = |name: &str| binding.get(name).map(ToString::to_string);
            json!({"action": get("A"), "check": get("C")})
        })
        .collect();
    // The checks that must hold before the action runs (`check_stage`), a subset of `missing`.
    let before_execution: Vec<Json> = model
        .query("missing_precondition(A, C)")
        .map_err(|e| internal(e.to_string()))?
        .into_iter()
        .map(|binding| {
            let get = |name: &str| binding.get(name).map(ToString::to_string);
            json!({"action": get("A"), "check": get("C")})
        })
        .collect();
    // What can satisfy each owed check, so the agent does not try a claim where only a witness
    // counts. Empty when the constitution declares no `check_accepts`.
    let accepted_origins: serde_json::Map<String, Json> = missing
        .iter()
        .filter_map(|m| m["check"].as_str().map(str::to_owned))
        .map(|check| {
            let origins = column(&model, &format!("check_accepts({check}, O)"), "O");
            (check, json!(origins))
        })
        .collect();
    // An agent cannot guess the vocabulary: when an action is not in the table, say which are.
    let unknown = column(&model, "unknown_action(A)", "A");
    let known_actions = if unknown.is_empty() {
        Json::Null
    } else {
        json!(column(&model, "action_risk(A, _)", "A"))
    };
    // A name that could mean several actions asks a person, but says which it may have meant.
    let did_you_mean: serde_json::Map<String, Json> = unknown
        .iter()
        .filter_map(|name| {
            let options = column(&model, &format!("action_hint({name}, A)"), "A");
            (!options.is_empty()).then(|| (name.clone(), json!(options)))
        })
        .collect();
    Ok(json!({
        "decision": decision,
        "aliased": aliased,
        "unknown_actions": unknown,
        "known_actions": known_actions,
        "did_you_mean": did_you_mean,
        "per_action": per_action,
        "reasons": column(&model, "reason(R)", "R"),
        "required_checks": {
            "missing": missing,
            "before_execution": before_execution,
            "accepted_origins": accepted_origins,
            "awaiting_person": column(&model, "completion_open(A)", "A"),
        },
        "routing": routing.map(|got| json!({
            "skill": got.skill,
            "candidates": got.candidates.iter()
                .map(|(skill, count)| json!({"skill": skill, "keywords": count}))
                .collect::<Vec<_>>(),
            "risk": got.risk.name(),
            "risk_defaulted": got.risk_defaulted,
            "matched": got.matched,
        })),
        "measured": measured,
        "justification": {"proof": proof_json(&model, &graph), "verified": verified},
        "caveat": "Evidence, actions and measurement arguments are the agent's claims; the proof \
                   marks which facts the server computed itself.",
    }))
}
