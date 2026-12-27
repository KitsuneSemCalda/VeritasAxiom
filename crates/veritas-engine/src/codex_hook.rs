//! Codex hook adapter. The input is supplied by the harness, never an approval claim.

use std::path::PathBuf;

use rmcp::model::{CallToolResult, ContentBlock, ElicitRequestParams, ElicitationAction};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, schemars};
use serde::Deserialize;
use serde_json::{Value, json};
use veritas_classify::Classifier;
use veritas_infer::Limits;
use veritas_knowledge::activity::{Code, Component, Log, Operation, Request};
use veritas_knowledge::load_constitution;

use crate::{Event, Hook, build_model, constitution_version};

/// The operator-controlled files and paths used for every hook decision.
#[derive(Clone)]
pub struct CodexHookConfig {
    /// The constitution to revalidate before each decision.
    pub constitution: PathBuf,
    /// The operator's manifest, outside the constitution.
    pub manifest: PathBuf,
    /// The shared evidence directory, when configured.
    pub state: Option<PathBuf>,
    /// Paths that cannot be modified by an agent.
    pub protected: Vec<PathBuf>,
    /// Paths whose modification requires approval.
    pub guarded: Vec<PathBuf>,
    /// Paths whose relocation requires approval.
    pub kept: Vec<PathBuf>,
    /// Where the activity log goes, if anywhere.
    pub log: Option<Log>,
}

/// The harness event, populated by the installed hook template.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CodexHookArgs {
    /// Event fields as supplied by Codex.
    pub payload: Value,
}

#[derive(Deserialize)]
struct Approval {
    /// Approve this one pending tool call.
    approve: bool,
}

fn denial(reason: &str) -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}})
}

fn evaluate_policy(config: &CodexHookConfig, payload: &Value, record: bool) -> Value {
    let check = || -> Result<Option<Value>, String> {
        let constitution =
            load_constitution(&config.constitution, &config.manifest).map_err(|e| e.to_string())?;
        let model = build_model(&constitution, Limits::default()).map_err(|e| e.to_string())?;
        let classifier = Classifier::from_model(&model).map_err(|e| e.to_string())?;
        let hook = Hook::new(
            &model,
            &classifier,
            config.state.as_deref(),
            config.protected.clone(),
        )
        .with_guarded(config.guarded.clone(), config.kept.clone())
        .for_constitution(constitution_version(&constitution).as_str());
        Ok(if record {
            hook.handle(Event::PreToolUse, payload)
        } else {
            hook.recheck_pre_tool_use(payload)
        })
    };
    let request = Request::begin(
        config.log.as_ref(),
        Component::VeritasEngine,
        Operation::HookPreToolUse,
    );
    let checked = check();
    request.finish(checked.as_ref().map(|_| ()).map_err(|_| Code::Integrity));
    match checked {
        Ok(Some(value)) => value,
        Ok(None) => json!({}),
        Err(_) => denial(
            "VeritasAxiom blocked this call because it could not load the constitution. Run `veritas-engine doctor codex` to see why.",
        ),
    }
}

/// How a person answered an approval form.
enum Answer {
    Approved,
    Declined,
    Cancelled,
    /// The client returned an error: it cannot show the form.
    Unavailable,
}

/// Ask the person to approve; anything but an explicit `approve: true` is not approval.
async fn ask(context: &RequestContext<RoleServer>, message: String) -> Result<Answer, ()> {
    // The hook timeout excludes human response time; failure or unavailable UI denies.
    let schema = serde_json::from_value::<rmcp::model::ElicitationSchema>(json!({
        "type": "object", "properties": {"approve": {"type": "boolean", "title": "Approve this call"}},
        "required": ["approve"]
    }))
    .map_err(|_| ())?;
    let reply = context
        .peer
        .create_elicitation(ElicitRequestParams::FormElicitationParams {
            meta: None,
            message,
            requested_schema: schema,
        })
        .await;
    Ok(match reply {
        Ok(reply)
            if reply.action == ElicitationAction::Accept
                && reply
                    .content
                    .clone()
                    .and_then(|value| serde_json::from_value::<Approval>(value).ok())
                    .is_some_and(|approval| approval.approve) =>
        {
            Answer::Approved
        }
        Ok(reply) if reply.action == ElicitationAction::Cancel => Answer::Cancelled,
        Ok(_) => Answer::Declined,
        Err(_) => Answer::Unavailable,
    })
}

/// What the `Stop` hook says for this session, or `None` when nothing is owed or the constitution
/// cannot be verified (finishing is advisory: the guard is the pre-tool hook).
fn evaluate_stop(config: &CodexHookConfig, payload: &Value) -> Option<Value> {
    let request = Request::begin(
        config.log.as_ref(),
        Component::VeritasEngine,
        Operation::HookStop,
    );
    let answer = stop_answer(config, payload);
    request.finish(Ok(()));
    answer
}

fn stop_answer(config: &CodexHookConfig, payload: &Value) -> Option<Value> {
    let constitution = load_constitution(&config.constitution, &config.manifest).ok()?;
    let model = build_model(&constitution, Limits::default()).ok()?;
    let classifier = Classifier::from_model(&model).ok()?;
    Hook::new(
        &model,
        &classifier,
        config.state.as_deref(),
        config.protected.clone(),
    )
    .for_constitution(constitution_version(&constitution).as_str())
    .handle(Event::Stop, payload)
}

/// Return a Codex `Stop` result. When checks are owed, a person decides whether the agent may
/// finish anyway; no answer, a refusal or a client without the form sends the agent back once.
///
/// `stop_hook_active` must arrive as a boolean (the installed template maps it): Codex calls this
/// hook again after every block, so without that flag the hook could never let go. Any other shape
/// lets the agent finish.
pub async fn check_stop(
    config: Option<&CodexHookConfig>,
    payload: Value,
    context: &RequestContext<RoleServer>,
) -> CallToolResult {
    let Some(config) = config.cloned() else {
        return response(json!({}));
    };
    if !matches!(payload.get("stop_hook_active"), Some(Value::Bool(_))) {
        return response(json!({}));
    }
    let checked = {
        let payload = payload.clone();
        tokio::task::spawn_blocking(move || evaluate_stop(&config, &payload)).await
    };
    let Ok(Some(block)) = checked else {
        return response(json!({}));
    };
    let reason = block["reason"].as_str().unwrap_or("checks are owed");
    let message = format!(
        "The agent wants to finish, but something is still missing.\n\n{reason}\n\n\
         Let it finish anyway?"
    );
    match ask(context, message).await {
        Ok(Answer::Approved) => response(json!({})),
        _ => response(block),
    }
}

/// Return a Codex hook result, eliciting approval for this pending call only.
pub async fn check(
    config: Option<&CodexHookConfig>,
    payload: Value,
    context: &RequestContext<RoleServer>,
) -> CallToolResult {
    let Some(config) = config.cloned() else {
        return response(denial(
            "VeritasAxiom blocked this call because its hook is not configured. Run `veritas-engine install codex`.",
        ));
    };
    // Bound input even when the policy allows it without asking.
    let input = match serde_json::to_string(&payload) {
        Ok(input)
            if input.len() <= crate::MAX_PAYLOAD_BYTES as usize
                && payload.get("tool_name").and_then(Value::as_str).is_some()
                && payload.get("tool_input").is_some()
                && payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .is_some_and(|cwd| std::path::Path::new(cwd).is_absolute()) =>
        {
            input
        }
        _ => {
            return response(denial(
                "VeritasAxiom blocked this call because Codex sent it incomplete or too large to check.",
            ));
        }
    };
    let initial_config = config.clone();
    let initial_payload = payload.clone();
    let checked = tokio::task::spawn_blocking(move || {
        evaluate_policy(&initial_config, &initial_payload, true)
    })
    .await;
    let Ok(answer) = checked else {
        return response(denial(
            "VeritasAxiom blocked this call because its own check failed. Try again.",
        ));
    };
    let decision = answer["hookSpecificOutput"]["permissionDecision"].as_str();
    match decision {
        None if answer == json!({}) => response(answer),
        Some("deny") => response(answer),
        Some("ask") => {
            // Never present a truncated action for approval.
            if input.len() > 16_384 {
                return response(denial(
                    "VeritasAxiom blocked this call because it is too long to show in full, and nobody should approve what they cannot see. Split it into smaller calls.",
                ));
            }
            let reason = answer["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap_or("Approval is required.");
            let message = format!("{reason}\n\nApprove this one call?\n{input}");
            match ask(context, message).await {
                Err(()) => response(denial(
                    "VeritasAxiom blocked this call because it could not ask a person about it.",
                )),
                Ok(Answer::Approved) => {
                    let rechecked = tokio::task::spawn_blocking(move || {
                        evaluate_policy(&config, &payload, false)
                    })
                    .await;
                    if matches!(rechecked, Ok(ref value) if *value == answer) {
                        response(json!({}))
                    } else {
                        response(denial(
                            "VeritasAxiom blocked this call because the rules or the files changed while the question was open. Try again.",
                        ))
                    }
                }
                Ok(Answer::Cancelled) => response(denial(
                    "The question was closed without an answer, so VeritasAxiom blocked this call.",
                )),
                Ok(Answer::Unavailable) => response(denial(
                    "VeritasAxiom blocked this call: it needs a person's approval, which is unavailable in this client. \
                     Try again in a Codex session that supports interactive approvals.",
                )),
                Ok(Answer::Declined) => response(denial(
                    "The person declined, so VeritasAxiom blocked this call.",
                )),
            }
        }
        _ => response(denial(
            "VeritasAxiom blocked this call because its own check gave no usable answer.",
        )),
    }
}

fn response(value: Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value.to_string())])
}
