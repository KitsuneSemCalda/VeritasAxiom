//! The hook against arbitrary input. The first byte picks the shape: odd, the rest is a JSON
//! payload for every event; even, the rest is a Bash command.
//!
//! Checked: no panic; a pre-tool-use answer is only ever a question; the same input gives the same
//! answer; a command that asks still asks when another command is put in front of it.
#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use serde_json::{Value, json};
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{EngineServer, Event, Hook, build_model};
use veritas_infer::Limits;

struct Rig {
    hook: Hook<'static>,
    cwd: PathBuf,
    // The two boxes are leaked on purpose (the hook borrows from the server for 'static). The rig
    // keeps the references so they stay reachable: without them LeakSanitizer reports both as
    // direct leaks at exit and fails the run, a defect of this harness and not of the hook.
    _server: &'static EngineServer,
    _dir: &'static tempfile::TempDir,
}

fn rig() -> &'static Rig {
    static RIG: OnceLock<Rig> = OnceLock::new();
    RIG.get_or_init(|| {
        let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../constitution"))
            .canonicalize()
            .unwrap();
        let dir: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&root).unwrap()).unwrap();
        let loaded = Constitution::load(&root, &manifest).unwrap();
        let server: &'static EngineServer = Box::leak(Box::new(
            EngineServer::new(build_model(&loaded, Limits::default()).unwrap()).unwrap(),
        ));
        Rig {
            hook: Hook::new(server.model(), server.classifier(), None, vec![root, manifest]),
            cwd: dir.path().to_path_buf(),
            _server: server,
            _dir: dir,
        }
    })
}

fn pre(command: &str) -> Option<Value> {
    let rig = rig();
    rig.hook.handle(
        Event::PreToolUse,
        &json!({"hook_event_name": "PreToolUse", "session_id": "f", "cwd": rig.cwd,
                "tool_name": "Bash", "tool_input": {"command": command}}),
    )
}

fn reason(answer: &Value) -> &str {
    answer["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap_or_default()
}

fuzz_target!(|data: &[u8]| {
    let Some((first, rest)) = data.split_first() else { return };
    let rig = rig();
    if first & 1 == 1 {
        if let Ok(payload) = serde_json::from_slice::<Value>(rest) {
            for event in [Event::PreToolUse, Event::PostToolUse, Event::UserPromptSubmit, Event::Stop] {
                let _ = rig.hook.handle(event, &payload);
            }
        }
        return;
    }
    let command = String::from_utf8_lossy(rest);
    let answer = pre(&command);
    if let Some(answer) = &answer {
        assert!(matches!(
            answer["hookSpecificOutput"]["permissionDecision"].as_str(),
            Some("ask" | "deny")
        ));
        assert!(!reason(answer).is_empty());
    }
    assert_eq!(answer, pre(&command), "not deterministic");
    // A piece that asks keeps the whole line asking, except when it asks only because the line has
    // nothing to run, or when a trailing backslash would escape what follows.
    if let Some(answer) = &answer {
        let alone_only = reason(answer).contains("an empty command")
            || reason(answer).contains("could not check this call");
        if !alone_only && !command.ends_with('\\') {
            assert!(pre(&format!("ls ; {command}")).is_some(), "{command:?}");
            assert!(pre(&format!("ls | {command}")).is_some(), "{command:?}");
        }
    }
});
