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
use veritas_constitution::Constitution;
use veritas_infer::{InferError, Limits, Model, Program, Proof};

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

/// Arguments of `infer`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct InferArgs {
    /// An atom with optional variables, for example `risk(X)` or `blocked(deploy)`.
    pub query: String,
}

/// Arguments of `infer_explain`.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ExplainArgs {
    /// A ground atom, for example `risk(critical)`.
    pub fact: String,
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

/// MCP server over a solved [`Model`].
#[derive(Clone)]
pub struct EngineServer {
    model: Arc<Model>,
    // Read by the `#[tool_handler]` expansion.
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

fn instructions() -> String {
    let mut text = String::from(
        "Read-only inference over the VeritasAxiom constitution rules. `infer` answers queries, \
         `infer_explain` shows why a fact holds. `calc` runs exact calculations; functions \
         (arguments are text; rounding modes are half_up, half_even, down):\n",
    );
    for (name, shape) in veritas_calc::FUNCTIONS {
        text.push_str(&format!("- {name} {shape}\n"));
    }
    text
}

fn proof_json(proof: &Proof) -> Json {
    json!({
        "fact": proof.fact,
        "rule": proof.rule,
        "premises": proof.premises.iter().map(proof_json).collect::<Vec<_>>(),
        "absent": proof.absent,
    })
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
    /// Wrap a solved model.
    #[must_use]
    pub fn new(model: Model) -> Self {
        Self {
            model: Arc::new(model),
            tool_router: Self::tool_router(),
        }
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
        let all = self.model.query(&args.query).map_err(|e| bad_input(&e))?;
        let truncated = all.len() > MAX_ANSWERS;
        let answers: Vec<Json> = all
            .iter()
            .take(MAX_ANSWERS)
            .map(|binding| {
                Json::Object(
                    binding
                        .iter()
                        .filter(|(name, _)| !name.starts_with("_#"))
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
        match self.model.explain(&args.fact).map_err(|e| bad_input(&e))? {
            Some(proof) => json_result(&json!({"holds": true, "proof": proof_json(&proof)})),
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

#[cfg(test)]
mod tests;
