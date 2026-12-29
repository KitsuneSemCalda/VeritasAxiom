//! The actual MCP server and an MCP client that answers elicitation requests.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use common::{Server, TIMEOUT};
use serde_json::{Value, json};
use std::path::PathBuf;

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

fn server() -> (tempfile::TempDir, Server) {
    server_with_home(false)
}

fn server_with_home(guard_codex_home: bool) -> (tempfile::TempDir, Server) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&constitution()).unwrap(),
    )
    .unwrap();
    let mut args = vec![
        "--constitution".into(),
        constitution().into(),
        "--manifest".into(),
        manifest.into(),
        "--no-state".into(),
        "--codex-hook-server".into(),
    ];
    if guard_codex_home {
        args.extend([
            "--guard-codex-home".into(),
            dir.path().join("custom-home").into(),
        ]);
    }
    let mut server = Server::spawn_in(
        env!("CARGO_BIN_EXE_veritas-engine"),
        &args,
        None,
        &[("CODEX_HOME", "")],
    );
    let init = server.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {"elicitation": {"form": {}}}, "clientInfo": {"name": "test", "version": "1"}}));
    assert!(init.get("result").is_some(), "{init}");
    server.notify("notifications/initialized");
    assert_eq!(server.tool_names(), ["codex_pre_tool_use", "codex_stop"]);
    (dir, server)
}

#[test]
fn installed_codex_home_is_guarded_even_when_the_harness_strips_the_environment() {
    let (dir, mut server) = server_with_home(true);
    let target = dir.path().join("custom-home/hooks.json");
    let patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n+test\n*** End Patch",
        target.display()
    );
    call(
        &mut server,
        401,
        json!({"tool_name": "apply_patch", "tool_input": {"command": patch}, "cwd": dir.path(), "session_id": "test"}),
    );
    let question = read_for(&mut server, "method", &json!("elicitation/create"));
    assert!(
        question["params"]["message"]
            .as_str()
            .unwrap()
            .contains("modify_guard"),
        "{question}"
    );
    server.send_raw(
        &json!({"jsonrpc": "2.0", "id": question["id"], "result": {"action": "decline"}})
            .to_string(),
    );
    let reply = decision(read_for(&mut server, "id", &json!(401)));
    assert_eq!(reply["hookSpecificOutput"]["permissionDecision"], "deny");
}

fn payload(command: &str) -> Value {
    json!({"tool_name": "Bash", "tool_input": {"command": command}, "cwd": std::env::temp_dir(), "session_id": "test"})
}

fn call(server: &mut Server, id: u64, payload: Value) {
    server.send_raw(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "codex_pre_tool_use", "arguments": {"payload": payload}}}).to_string());
}

fn read_for(server: &mut Server, key: &str, expected: &Value) -> Value {
    loop {
        let msg = server
            .read_json(TIMEOUT)
            .expect("timed out waiting for MCP response");
        if msg.get(key) == Some(expected) {
            return msg;
        }
    }
}

fn decision(response: Value) -> Value {
    serde_json::from_str(response["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn approval_is_bound_to_the_pending_call_and_decline_denies() {
    let (_dir, mut server) = server();
    call(&mut server, 101, payload("sh ./first-probe"));
    let first = read_for(&mut server, "method", &json!("elicitation/create"));
    assert!(
        first["params"]["message"]
            .as_str()
            .unwrap()
            .contains("first-probe")
    );
    assert_eq!(
        first["params"]["requestedSchema"],
        json!({
            "type": "object", "properties": {"approve": {"type": "boolean", "title": "Approve this call"}},
            "required": ["approve"]
        })
    );
    call(&mut server, 102, payload("sh ./second-probe"));
    let second = read_for(&mut server, "method", &json!("elicitation/create"));
    assert_ne!(first["id"], second["id"]);
    server.send_raw(
        &json!({"jsonrpc": "2.0", "id": second["id"], "result": {"action": "decline"}}).to_string(),
    );
    server.send_raw(&json!({"jsonrpc": "2.0", "id": first["id"], "result": {"action": "accept", "content": {"approve": true}}}).to_string());
    let mut results = std::collections::BTreeMap::new();
    while results.len() < 2 {
        let msg = server.read_json(TIMEOUT).unwrap();
        if let Some(id) = msg.get("id").and_then(Value::as_u64)
            && (id == 101 || id == 102)
        {
            results.insert(id, decision(msg));
        }
    }
    assert_eq!(results[&101], json!({}));
    assert_eq!(
        results[&102]["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
}

#[test]
fn broken_manifest_and_oversized_input_deny_without_elicitation() {
    let (dir, mut server) = server();
    call(&mut server, 103, payload(&"x".repeat(20_000)));
    let oversized = read_for(&mut server, "id", &json!(103));
    assert_eq!(
        decision(oversized)["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
    std::fs::write(dir.path().join("MANIFEST.sha256"), "damaged").unwrap();
    call(&mut server, 104, payload("echo hello"));
    let damaged = read_for(&mut server, "id", &json!(104));
    assert_eq!(
        decision(damaged)["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
}

#[test]
fn large_ordinary_patch_passes_without_showing_a_truncated_approval() {
    let (dir, mut server) = server();
    let patch = format!(
        "*** Begin Patch\n*** Add File: src/demo.rs\n+{}\n*** End Patch",
        "x".repeat(20_000)
    );
    call(
        &mut server,
        105,
        json!({"tool_name": "apply_patch", "tool_input": {"command": patch}, "cwd": dir.path(), "session_id": "test"}),
    );
    let reply = decision(read_for(&mut server, "id", &json!(105)));
    assert_eq!(reply, json!({}));
}

#[test]
fn no_or_malformed_approval_never_allows_the_call() {
    let (_dir, mut server) = server();
    for (id, result, said) in [
        (201, json!({"action": "cancel"}), "without an answer"),
        (206, json!({"action": "decline"}), "declined"),
        (
            202,
            json!({"action": "accept", "content": {"approve": false}}),
            "declined",
        ),
        (
            203,
            json!({"action": "accept", "content": {"approve": "true"}}),
            "declined",
        ),
        (204, json!({"action": "accept"}), "declined"),
    ] {
        call(&mut server, id, payload("sh ./synthetic"));
        let request = read_for(&mut server, "method", &json!("elicitation/create"));
        server.send_raw(
            &json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string(),
        );
        let reply = read_for(&mut server, "id", &json!(id));
        let decision = decision(reply);
        assert_eq!(decision["hookSpecificOutput"]["permissionDecision"], "deny");
        assert!(
            decision["hookSpecificOutput"]["permissionDecisionReason"]
                .as_str()
                .unwrap()
                .contains(said)
        );
    }
}

#[test]
fn unavailable_approval_ui_denies_with_an_actionable_reason() {
    let (_dir, mut server) = server();
    call(&mut server, 205, payload("sh ./synthetic"));
    let request = read_for(&mut server, "method", &json!("elicitation/create"));
    server.send_raw(
        &json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32601, "message": "unsupported"}}).to_string(),
    );
    let reply = decision(read_for(&mut server, "id", &json!(205)));
    assert_eq!(reply["hookSpecificOutput"]["permissionDecision"], "deny");
    let reason = reply["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap();
    assert!(reason.contains("unavailable in this client"), "{reason}");
    assert!(reason.contains("interactive approvals"), "{reason}");
}

#[test]
fn approval_is_discarded_if_the_manifest_changes_while_the_user_decides() {
    let (dir, mut server) = server();
    call(&mut server, 301, payload("sh ./synthetic"));
    let question = read_for(&mut server, "method", &json!("elicitation/create"));
    std::fs::write(dir.path().join("MANIFEST.sha256"), "damaged").unwrap();
    server.send_raw(&json!({"jsonrpc": "2.0", "id": question["id"], "result": {"action": "accept", "content": {"approve": true}}}).to_string());
    let reply = decision(read_for(&mut server, "id", &json!(301)));
    assert_eq!(reply["hookSpecificOutput"]["permissionDecision"], "deny");
}

/// A hook server with an evidence directory, and a session that edited a file without testing.
fn server_owing_tests() -> (tempfile::TempDir, Server) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&constitution()).unwrap(),
    )
    .unwrap();
    let state = dir.path().join("state");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let edit = json!({"hook_event_name": "PostToolUse", "session_id": "owed", "cwd": project,
        "tool_name": "Edit", "tool_input": {"file_path": "src/lib.rs"}, "tool_response": {}});
    let mut recorder = std::process::Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
        .arg("--constitution")
        .arg(constitution())
        .arg("--manifest")
        .arg(&manifest)
        .args(["--hook", "post-tool-use", "--state"])
        .arg(&state)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut recorder.stdin.take().unwrap(),
        edit.to_string().as_bytes(),
    )
    .unwrap();
    assert!(recorder.wait().unwrap().success());
    let mut server = Server::spawn_in(
        env!("CARGO_BIN_EXE_veritas-engine"),
        &[
            "--constitution".into(),
            constitution().into(),
            "--manifest".into(),
            manifest.into(),
            "--state".into(),
            state.into(),
            "--codex-hook-server".into(),
        ],
        None,
        &[("CODEX_HOME", "")],
    );
    let init = server.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {"elicitation": {"form": {}}}, "clientInfo": {"name": "test", "version": "1"}}));
    assert!(init.get("result").is_some(), "{init}");
    server.notify("notifications/initialized");
    (dir, server)
}

fn call_stop(server: &mut Server, id: u64, payload: Value) {
    server.send_raw(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": "codex_stop", "arguments": {"payload": payload}}}).to_string());
}

fn stop_payload(active: Value) -> Value {
    let mut payload = json!({"session_id": "owed", "cwd": std::env::temp_dir()});
    if !active.is_null() {
        payload["stop_hook_active"] = active;
    }
    payload
}

/// What a `Stop` call answers, after replying to a form with `reply` when one is asked.
fn stop_answer(id: u64, active: Value, reply: Option<Value>) -> (Value, bool) {
    let (_dir, mut server) = server_owing_tests();
    call_stop(&mut server, id, stop_payload(active));
    let mut asked = false;
    loop {
        let msg = server.read_json(TIMEOUT).expect("timed out");
        if msg.get("method") == Some(&json!("elicitation/create")) {
            asked = true;
            let result = reply.clone().expect("no form was expected");
            server.send_raw(
                &json!({"jsonrpc": "2.0", "id": msg["id"], "result": result}).to_string(),
            );
        } else if msg.get("id") == Some(&json!(id)) {
            return (decision(msg), asked);
        }
    }
}

#[test]
fn stop_with_checks_owed_lets_a_person_decide() {
    let approve = json!({"action": "accept", "content": {"approve": true}});
    let (answer, asked) = stop_answer(501, json!(false), Some(approve));
    assert!(asked);
    assert_eq!(
        answer,
        json!({}),
        "an approving person lets the agent finish"
    );
    for refusal in [
        json!({"action": "decline"}),
        json!({"action": "cancel"}),
        json!({"action": "accept", "content": {"approve": false}}),
        json!({"action": "accept", "content": {"approve": "true"}}),
    ] {
        let (answer, asked) = stop_answer(502, json!(false), Some(refusal.clone()));
        assert!(asked);
        assert_eq!(answer["decision"], "block", "{refusal}");
        assert!(answer["reason"].as_str().unwrap().contains("tests_passed"));
    }
}

#[test]
fn stop_without_a_client_that_can_ask_still_sends_the_agent_back() {
    // `Err` from the client: no form can be shown, the agent is blocked as the command hook did.
    let (_dir, mut server) = server_owing_tests();
    call_stop(&mut server, 503, stop_payload(json!(false)));
    let request = read_for(&mut server, "method", &json!("elicitation/create"));
    server.send_raw(
        &json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32601, "message": "unsupported"}}).to_string(),
    );
    let answer = decision(read_for(&mut server, "id", &json!(503)));
    assert_eq!(answer["decision"], "block");
}

#[test]
fn stop_lets_go_unless_the_flag_proves_it_is_the_first_call() {
    // Codex calls the hook again after every block. Only a boolean `false` may block: an active
    // flag, a missing one, or one in any other shape must finish at once and never ask.
    for (id, active) in [
        (510, json!(true)),
        (511, Value::Null),
        (512, json!("false")),
        (513, json!(0)),
    ] {
        let (answer, asked) = stop_answer(id, active.clone(), None);
        assert_eq!(answer, json!({}), "{active}");
        assert!(!asked, "{active}");
    }
}
