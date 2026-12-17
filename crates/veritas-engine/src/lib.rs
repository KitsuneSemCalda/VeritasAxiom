//! The `veritas-engine` MCP server: inference over the rules in the verified constitution, and
//! exact calculations.
//!
//! The rules come from the constitution's ```` ```veritas ```` blocks. The program is checked and
//! solved once at startup, and the server refuses to start if any block is invalid or the step
//! budget runs out, so every answer comes from one complete, fixed model. Tools are read-only.
//!
//! For now the engine loads the constitution itself with the same manifest verification as
//! `veritas-knowledge`, rather than asking that server over MCP.

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock as Content, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::{ErrorData as McpError, ServerHandler, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value as Json, json};
use thiserror::Error;
use veritas_classify::{Classifier, ClassifyError, Report, Thresholds, Verdict};
use veritas_constitution::Constitution;
use veritas_infer::{Basis, InferError, Limits, Model, Program, ProofGraph, TaskFact};

/// Answers returned by one `infer` call before the result is cut.
pub const MAX_ANSWERS: usize = 200;

/// Why the engine could not be built.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum EngineError {
    /// A block failed to parse or failed a safety check; names the block.
    #[error("{section} ({file}): {source}")]
    Block {
        /// Section id of the block.
        section: String,
        /// File that holds it.
        file: String,
        /// The underlying error.
        source: InferError,
    },
    /// A `keyword/3` rule is malformed.
    #[error("classifier rules: {0}")]
    Classify(#[from] ClassifyError),
    /// Blocks are each valid but wrong together (arity, stratification) or evaluation failed.
    #[error("constitution rules: {0}")]
    Program(#[from] InferError),
}

/// Join the constitution's `veritas` blocks into one solved model.
///
/// # Errors
/// [`EngineError::Block`] for a block that is invalid on its own,
/// [`EngineError::Program`] for a problem that only shows across blocks or while solving.
pub fn build_model(constitution: &Constitution, limits: Limits) -> Result<Model, EngineError> {
    let mut source = String::new();
    for block in constitution.blocks() {
        Program::parse(&block.source).map_err(|error| EngineError::Block {
            section: block.section.clone(),
            file: block.file.clone(),
            source: error,
        })?;
        source.push_str(&block.source);
        source.push('\n');
    }
    Ok(Program::parse(&source)?.solve(limits)?)
}

/// A fact asserted for one call, with where it came from.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct FactArg {
    /// A ground atom for a predicate the constitution declares as an input, for example
    /// `changed_file("src/lib.rs")`.
    pub fact: String,
    /// Where the fact comes from, for example `git_diff` or `user_message`. A label the server
    /// cannot verify; the proof shows it next to the hash of the fact.
    pub source: String,
}

/// Arguments of `infer`.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct InferArgs {
    /// An atom with optional variables, for example `risk(X)` or `blocked(deploy)`.
    pub query: String,
    /// Facts about this task, used for this call only. Only predicates the constitution declares
    /// with `input(name, arity).` are accepted.
    #[serde(default)]
    pub facts: Vec<FactArg>,
}

/// Arguments of `infer_explain`.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct ExplainArgs {
    /// A ground atom, for example `risk(critical)`.
    pub fact: String,
    /// Facts about this task, used for this call only (see `infer`).
    #[serde(default)]
    pub facts: Vec<FactArg>,
}

/// Task facts accepted in one call, and the longest text of one.
pub const MAX_TASK_FACTS: usize = 200;
/// Longest accepted task fact, in bytes.
pub const MAX_FACT_BYTES: usize = 512;

/// Parse the facts a caller sent, within the size limits.
fn parse_facts(facts: &[FactArg]) -> Result<Vec<TaskFact>, McpError> {
    if facts.len() > MAX_TASK_FACTS {
        return Err(McpError::invalid_params(
            format!(
                "at most {MAX_TASK_FACTS} task facts per call, got {}",
                facts.len()
            ),
            None,
        ));
    }
    facts
        .iter()
        .map(|item| {
            if item.fact.len() > MAX_FACT_BYTES {
                return Err(McpError::invalid_params(
                    format!("a task fact is at most {MAX_FACT_BYTES} bytes"),
                    None,
                ));
            }
            TaskFact::parse(&item.fact, &item.source).map_err(|e| bad_input(&e))
        })
        .collect()
}

/// The model for one call: the constitution's, or a re-solve with the task facts.
fn model_for(base: &Arc<Model>, facts: &[FactArg]) -> Result<Arc<Model>, McpError> {
    if facts.is_empty() {
        return Ok(Arc::clone(base));
    }
    let task = parse_facts(facts)?;
    base.with_task_facts(&task)
        .map(Arc::new)
        .map_err(|e| bad_input(&e))
}

/// Arguments of `decide`.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct DecideArgs {
    /// The request text, routed by keywords into a skill and a risk level. Optional when `actions`
    /// is given.
    #[serde(default)]
    pub text: Option<String>,
    /// The action classes the agent plans to take, for example `edit_source` or `deploy`. The
    /// constitution's action table gives each a risk; an unknown class needs a human.
    #[serde(default)]
    pub actions: Vec<String>,
    /// Evidence the agent claims, as `has_evidence(Kind)` facts with a source label.
    #[serde(default)]
    pub facts: Vec<FactArg>,
    /// Calculations to run exactly and hand to the rules as `measured(name, result)`.
    #[serde(default)]
    pub measurements: Vec<MeasureArg>,
}

/// A `calc` call whose single result becomes the fact `measured(name, result)`.
#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct MeasureArg {
    /// A lowercase name, for example `business_day`.
    pub name: String,
    /// A `calc` function such as `date.is_business_day`.
    pub function: String,
    /// Its arguments, as text.
    #[serde(default)]
    pub args: Vec<String>,
}

/// Action classes and measurements accepted in one `decide` call.
pub const MAX_ACTIONS: usize = 50;
/// Measurements accepted in one `decide` call.
pub const MAX_MEASUREMENTS: usize = 20;

/// A bare lowercase symbol: the only shape accepted for action and measurement names.
fn symbol(name: &str, what: &str) -> Result<(), McpError> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && name.len() <= 64;
    if ok {
        Ok(())
    } else {
        Err(McpError::invalid_params(
            format!("{what} must be a lowercase name of letters, digits and `_` (at most 64)"),
            None,
        ))
    }
}

/// A `calc` result as a Datalog constant: an integer, a bare symbol or a quoted string.
fn constant(result: &str) -> Result<String, McpError> {
    let integer = result.parse::<i64>().is_ok() && !result.starts_with('+');
    let bare = symbol(result, "").is_ok();
    if integer || bare {
        return Ok(result.to_owned());
    }
    if result.chars().any(|c| c.is_control() && c != '\n') {
        return Err(McpError::invalid_params(
            "a measurement result contains a control character",
            None,
        ));
    }
    let escaped = result
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    Ok(format!("\"{escaped}\""))
}

/// All values of `var` over the answers to `query`, sorted and without repeats.
fn column(model: &Model, query: &str, var: &str) -> Vec<String> {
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

/// Arguments of `calc`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CalcArgs {
    /// Function name such as `decimal.add`; the server instructions list them all.
    pub function: String,
    /// Arguments as text, for example `["1.10", "2.20"]`.
    #[serde(default)]
    pub args: Vec<String>,
}

/// Arguments of `route`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RouteArgs {
    /// The request to classify.
    pub text: String,
}

/// MCP server over a solved [`Model`].
#[derive(Clone)]
pub struct EngineServer {
    model: Arc<Model>,
    classifier: Arc<Classifier>,
    // Read by the `#[tool_handler]` expansion.
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

fn instructions() -> String {
    let mut text = String::from(
        "Read-only inference over the VeritasAxiom constitution rules. `infer` answers queries, \
         `infer_explain` shows why a fact holds as a proof graph checked by an independent verifier. \
         Both accept `facts` about the current task ({fact, source}) for predicates the constitution \
         declares as inputs; they last for that call only. `decide` combines routing, the action table and the checks owed into one decision with a checked proof. `route` classifies a request into a skill and a risk \
         level. `calc` runs exact calculations; functions \
         (arguments are text; rounding modes are half_up, half_even, down):\n",
    );
    for (name, shape) in veritas_calc::FUNCTIONS {
        text.push_str(&format!("- {name} {shape}\n"));
    }
    text
}

/// Check a proof with `veritas-proof`, which shares no code with the engine, and then confirm the
/// negated premises it cannot: that each one really has no answer in the model.
fn check_proof(model: &Model, graph: &ProofGraph) -> Result<Json, String> {
    let (rules, graph) = checker_inputs(model, graph);
    let report = veritas_proof::verify(&rules, &graph).map_err(|rejected| rejected.to_string())?;
    for claim in &report.negations_assumed {
        match model.query(claim) {
            Ok(found) if found.is_empty() => {}
            _ => {
                return Err(format!(
                    "{claim} is claimed absent but the model derives it"
                ));
            }
        }
    }
    Ok(json!({
        "nodes": report.nodes,
        "negations_confirmed_against_model": report.negations_assumed,
    }))
}

/// The rules and the proof in the checker's own types.
fn checker_inputs(
    model: &Model,
    graph: &ProofGraph,
) -> (Vec<veritas_proof::Rule>, veritas_proof::Graph) {
    use veritas_proof as vp;
    let term = |term: &veritas_infer::Term| match term {
        veritas_infer::Term::Var(name) => vp::Term::Var(name.clone()),
        veritas_infer::Term::Const(value) => vp::Term::Const(value.to_string()),
    };
    let atom = |atom: &veritas_infer::Atom| vp::Atom {
        pred: atom.pred.clone(),
        args: atom.args.iter().map(term).collect(),
    };
    let rules: Vec<vp::Rule> = model
        .rules()
        .iter()
        .map(|rule| vp::Rule {
            head: atom(&rule.head),
            body: rule
                .body
                .iter()
                .map(|literal| vp::Literal {
                    atom: atom(&literal.atom),
                    negated: literal.negated,
                })
                .collect(),
        })
        .collect();
    let nodes = graph
        .nodes
        .iter()
        .map(|node| vp::Node {
            pred: node.pred.clone(),
            args: node.args.clone(),
            basis: match &node.basis {
                Basis::Asserted => vp::Basis::Asserted,
                Basis::Evidence { source, sha256, .. } => vp::Basis::Evidence {
                    source: source.clone(),
                    sha256: sha256.clone(),
                },
                Basis::Rule {
                    rule,
                    premises,
                    absent,
                } => vp::Basis::Rule {
                    rule: *rule,
                    premises: premises.clone(),
                    absent: absent.clone(),
                },
            },
        })
        .collect();
    (
        rules,
        vp::Graph {
            nodes,
            root: graph.root,
        },
    )
}

fn proof_json(model: &Model, graph: &ProofGraph) -> Json {
    let nodes: Vec<Json> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(id, node)| match &node.basis {
            Basis::Asserted => json!({"id": id, "fact": node.fact, "basis": "asserted"}),
            Basis::Evidence {
                source,
                sha256,
                computed,
            } => json!({
                "id": id, "fact": node.fact, "basis": "evidence",
                "source": source, "sha256": sha256, "source_verified": false,
                "computed_by_server": computed,
            }),
            Basis::Rule {
                rule,
                premises,
                absent,
            } => json!({
                "id": id, "fact": node.fact, "basis": "rule",
                "rule": model.rule_text(*rule), "premises": premises, "absent": absent,
            }),
        })
        .collect();
    json!({"root": graph.root, "nodes": nodes})
}

fn bad_input(error: &InferError) -> McpError {
    McpError::invalid_params(error.to_string(), None)
}

fn json_result(value: &Json) -> Result<CallToolResult, McpError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| McpError::internal_error(error.to_string(), None))?;
    Ok(CallToolResult::success(vec![Content::text(text)]))
}

#[tool_router]
impl EngineServer {
    /// Wrap a solved model and build the classifier from its `keyword/3` facts.
    ///
    /// # Errors
    /// [`EngineError::Classify`] when a keyword rule is malformed.
    pub fn new(model: Model) -> Result<Self, EngineError> {
        Ok(Self {
            classifier: Arc::new(Classifier::from_model(&model)?),
            model: Arc::new(model),
            tool_router: Self::tool_router(),
        })
    }

    /// The classifier, for the evaluation command.
    #[must_use]
    pub fn classifier(&self) -> &Classifier {
        &self.classifier
    }

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Query the rules of the verified constitution. `query` is one atom such as \
        `risk(X)`; returns every binding of its variables as {variable: value}, with symbols \
        bare and strings quoted. At most 200 answers; `truncated` says whether more existed. \
        Deterministic: the same query always returns the same answers."
    )]
    async fn infer(
        &self,
        Parameters(args): Parameters<InferArgs>,
    ) -> Result<CallToolResult, McpError> {
        // Anonymous variables are not part of an answer, and tuples that differ only in them
        // would otherwise repeat the same answer and inflate `count`.
        let model = model_for(&self.model, &args.facts)?;
        let all: Vec<std::collections::BTreeMap<String, veritas_infer::Value>> = model
            .query(&args.query)
            .map_err(|e| bad_input(&e))?
            .into_iter()
            .map(|binding| {
                binding
                    .into_iter()
                    .filter(|(name, _)| !name.starts_with("_#"))
                    .collect()
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let truncated = all.len() > MAX_ANSWERS;
        let answers: Vec<Json> = all
            .iter()
            .take(MAX_ANSWERS)
            .map(|binding| {
                Json::Object(
                    binding
                        .iter()
                        .map(|(name, value)| (name.clone(), Json::String(value.to_string())))
                        .collect(),
                )
            })
            .collect();
        json_result(&json!({
            "holds": !all.is_empty(),
            "count": all.len(),
            "answers": answers,
            "truncated": truncated,
        }))
    }

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Explain why a ground fact such as `risk(critical)` holds: the rule that \
        derived it and the proofs of its premises. Returns `holds: false` when it does not follow \
        from the constitution."
    )]
    async fn infer_explain(
        &self,
        Parameters(args): Parameters<ExplainArgs>,
    ) -> Result<CallToolResult, McpError> {
        let model = model_for(&self.model, &args.facts)?;
        match model.explain(&args.fact).map_err(|e| bad_input(&e))? {
            Some(graph) => {
                // A proof the independent checker refuses is never returned.
                let report = check_proof(&model, &graph)
                    .map_err(|e| McpError::internal_error(format!("proof rejected: {e}"), None))?;
                json_result(&json!({
                    "holds": true,
                    "proof": proof_json(&model, &graph),
                    "verified": report,
                }))
            }
            None => json_result(&json!({"holds": false})),
        }
    }

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Classify a request: which skill it needs and how careful to be. Keyword \
        based and deterministic, using the `keyword(Word, skill|risk, Value)` rules of the \
        constitution. Returns skill (null when nothing or several tie), candidates, risk \
        (low, medium, high, critical; `medium` with risk_defaulted when no risk word matched) and \
        the matched keywords. A routing hint only: it never authorizes a critical action, and \
        wording that avoids every keyword is not caught."
    )]
    async fn route(
        &self,
        Parameters(args): Parameters<RouteArgs>,
    ) -> Result<CallToolResult, McpError> {
        let got = self
            .classifier
            .classify(&args.text)
            .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
        json_result(&json!({
            "skill": got.skill,
            "candidates": got.candidates.iter()
                .map(|(skill, count)| json!({"skill": skill, "keywords": count}))
                .collect::<Vec<_>>(),
            "risk": got.risk.name(),
            "risk_defaulted": got.risk_defaulted,
            "matched": got.matched,
        }))
    }

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Decide whether planned work may go ahead, from the constitution. Give the \
        request `text`, the `actions` you plan (classes such as `edit_source`, `deploy`, \
        `delete_data`), evidence you claim in `facts` (`has_evidence(Kind)` with a `source`), and \
        `measurements` for `calc` calls whose result the rules need (e.g. `business_day`). \
        Returns `decision` (ask_human, ask_owner, allow_with_checks or allow: the strictest of \
        the actions), `per_action`, `reasons`, `required_checks` (what is still owed and what \
        waits for a person), `routing` of the text, and a `justification` proof checked by an \
        independent verifier. Nothing you claim can satisfy ask_human or ask_owner, the wording \
        of the text can only make the decision stricter, and an unknown action needs a human."
    )]
    async fn decide(
        &self,
        Parameters(args): Parameters<DecideArgs>,
    ) -> Result<CallToolResult, McpError> {
        let invalid = |message: String| McpError::invalid_params(message, None);
        if args.text.is_none() && args.actions.is_empty() {
            return Err(invalid("give `text`, `actions` or both".to_owned()));
        }
        if args.actions.len() > MAX_ACTIONS || args.measurements.len() > MAX_MEASUREMENTS {
            return Err(invalid(format!(
                "at most {MAX_ACTIONS} actions and {MAX_MEASUREMENTS} measurements per call"
            )));
        }
        let mut task: Vec<TaskFact> = Vec::new();

        // The classifier's verdict is computed here; the agent cannot supply it.
        let routing = match &args.text {
            Some(text) => {
                let got = self
                    .classifier
                    .classify(text)
                    .map_err(|e| invalid(e.to_string()))?;
                task.push(
                    TaskFact::computed(&format!("text_risk({})", got.risk.name()), "classifier")
                        .map_err(|e| bad_input(&e))?,
                );
                Some(got)
            }
            None => None,
        };

        let mut actions: Vec<&str> = args.actions.iter().map(String::as_str).collect();
        actions.sort_unstable();
        actions.dedup();
        for action in &actions {
            symbol(action, "an action")?;
            task.push(
                TaskFact::parse(&format!("planned_action({action})"), "agent")
                    .map_err(|e| bad_input(&e))?,
            );
        }

        // Evidence is the one kind of fact an agent may add here; actions, the text risk and
        // measurements are built from the other arguments so they cannot be forged through it.
        for fact in parse_facts(&args.facts)? {
            if fact.pred() != "has_evidence" {
                return Err(invalid(format!(
                    "`facts` takes only has_evidence(...) here, not {}; use `actions` and `measurements`",
                    fact.pred()
                )));
            }
            task.push(fact);
        }

        let mut measured = Vec::new();
        for measurement in &args.measurements {
            symbol(&measurement.name, "a measurement name")?;
            let result = veritas_calc::call(&measurement.function, &measurement.args)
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
                    &format!("measured({}, {})", measurement.name, constant(value)?),
                    &format!("calc:{}", measurement.function),
                )
                .map_err(|e| bad_input(&e))?,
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

        let model = self
            .model
            .with_task_facts(&task)
            .map_err(|e| bad_input(&e))?;
        let internal = |message: String| McpError::internal_error(message, None);
        let overall = column(&model, "overall(O)", "O");
        let [decision] = overall.as_slice() else {
            return Err(internal(format!(
                "expected one overall outcome, got {overall:?}"
            )));
        };
        let graph = model
            .explain(&format!("overall({decision})"))
            .map_err(|e| bad_input(&e))?
            .ok_or_else(|| internal(format!("no proof for overall({decision})")))?;
        let verified =
            check_proof(&model, &graph).map_err(|e| internal(format!("proof rejected: {e}")))?;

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
            .map_err(|e| bad_input(&e))?
            .into_iter()
            .map(|binding| {
                let get = |name: &str| binding.get(name).map(ToString::to_string);
                json!({"action": get("A"), "check": get("C")})
            })
            .collect();
        json_result(&json!({
            "decision": decision,
            "per_action": per_action,
            "reasons": column(&model, "reason(R)", "R"),
            "required_checks": {
                "missing": missing,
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

    #[tool(
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        ),
        description = "Exact, deterministic calculation: decimals, lists, money and dates, with \
        no floating point. Pass a function name from the server instructions and its arguments \
        as text, e.g. function `decimal.add` with args [`0.1`, `0.2`]. Returns {result: [...]}; \
        an invalid call is an error, never a rounded guess. Use this instead of doing arithmetic \
        or date math yourself."
    )]
    async fn calc(
        &self,
        Parameters(args): Parameters<CalcArgs>,
    ) -> Result<CallToolResult, McpError> {
        let result = veritas_calc::call(&args.function, &args.args)
            .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
        json_result(&json!({ "result": result }))
    }
}

#[tool_handler]
impl ServerHandler for EngineServer {
    fn get_info(&self) -> ServerConfig {
        let mut implementation = Implementation::from_build_env();
        implementation.name = "veritas-engine".into();
        implementation.version = env!("CARGO_PKG_VERSION").into();
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(implementation)
            .with_instructions(instructions())
    }
}

/// Render an evaluation [`Report`] for the terminal; returns the text and whether it passed.
#[must_use]
pub fn render_report(report: &Report, thresholds: Thresholds) -> (String, bool) {
    use std::fmt::Write as _;
    let percent = |part: usize| {
        if report.total == 0 {
            0.0
        } else {
            100.0 * part as f64 / report.total as f64
        }
    };
    let verdict = report.verdict(thresholds);
    let mut out = format!(
        "examples: {}\nskill accuracy: {:.1}% (need {}%)\nrisk accuracy: {:.1}% (need {}%)\n\
         risk underestimated: {} (at most {}% allowed)\n",
        report.total,
        percent(report.skill_correct),
        thresholds.skill_percent,
        percent(report.risk_correct),
        thresholds.risk_percent,
        report.risk_underestimated,
        thresholds.risk_underestimated_max_percent,
    );
    for m in &report.mismatches {
        let _ = writeln!(
            out,
            "line {}: skill {:?} -> {:?}, risk {} -> {}  | {}",
            m.line, m.skill.0, m.skill.1, m.risk.0, m.risk.1, m.excerpt
        );
    }
    let _ = writeln!(
        out,
        "{}",
        match verdict {
            Verdict::Pass => "PASS".to_owned(),
            Verdict::Fail => "FAIL: below a threshold, evaluate a model backend".to_owned(),
            Verdict::TooFewExamples => format!(
                "INCONCLUSIVE: need at least {} examples",
                thresholds.min_examples
            ),
        }
    );
    (out, verdict == Verdict::Pass)
}

#[cfg(test)]
mod tests;
