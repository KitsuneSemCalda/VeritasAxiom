//! One policy through every way in: the hook, Codex's adapter, `--explain` and `decide` over MCP give the same
//! answer for the same facts and keep the same reasons, and a change of constitution is seen whole
//! or not at all.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::Server;
use serde_json::{Value, json};
use veritas_engine::decisions::{self, Entry};
use veritas_engine::explanation::{self, Explanation};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");
const SESSION: &str = "s1";

struct Rig {
    root: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        std::fs::create_dir(root.path().join("constitution")).unwrap();
        for file in std::fs::read_dir(from).unwrap().flatten() {
            std::fs::copy(
                file.path(),
                root.path().join("constitution").join(file.file_name()),
            )
            .unwrap();
        }
        let project = root.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["add", "-A"],
            vec![
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "x",
            ],
        ] {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&project)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let rig = Self { root };
        rig.sign();
        rig
    }

    fn sign(&self) {
        let text = veritas_constitution::generate_manifest(&self.root.path().join("constitution"))
            .unwrap();
        std::fs::write(self.root.path().join("manifest"), text).unwrap();
    }

    fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }

    fn project(&self) -> PathBuf {
        self.root.path().join("project").canonicalize().unwrap()
    }

    fn args(&self) -> Vec<OsString> {
        vec![
            "--constitution".into(),
            self.root.path().join("constitution").into(),
            "--manifest".into(),
            self.root.path().join("manifest").into(),
            "--state".into(),
            self.state().into(),
            "--no-log".into(),
        ]
    }

    fn run(&self, extra: &[&str], stdin: &str) -> String {
        let mut child = Command::new(EXE)
            .args(self.args())
            .args(extra)
            .current_dir(self.project())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
    }

    fn hook(&self, event: &str, command: &str) {
        let payload = json!({"session_id": SESSION, "cwd": self.project(), "tool_name": "Bash",
            "tool_input": {"command": command}, "tool_response": {"stdout": "ok"}});
        self.run(&["--hook", event], &payload.to_string());
    }

    fn server(&self) -> Server {
        Server::start_in(
            EXE,
            &self.args(),
            Some(&self.project()),
            &[("CLAUDE_CODE_SESSION_ID", SESSION)],
        )
    }

    /// The newest decision and its reasons.
    fn last(&self) -> (Entry, Explanation) {
        let entry = decisions::read(&self.state(), 1).remove(0);
        let why = explanation::read(&self.state(), 1).remove(0);
        assert_eq!(why.decision, entry.id());
        (entry, why)
    }
}

fn decide(server: &mut Server, actions: &[&str]) -> Value {
    server.tool("decide", json!({"actions": actions})).json()
}

/// One call through Codex's adapter, refusing whatever it asks the person.
fn codex_call(server: &mut Server, rig: &Rig, command: &str) {
    let payload = json!({"tool_name": "Bash", "tool_input": {"command": command},
        "cwd": rig.project(), "session_id": SESSION});
    server.send_raw(
        &json!({"jsonrpc": "2.0", "id": "call", "method": "tools/call",
            "params": {"name": "codex_pre_tool_use", "arguments": {"payload": payload}}})
        .to_string(),
    );
    loop {
        let message = server.read_json(common::TIMEOUT).expect("an answer");
        if message["method"] == "elicitation/create" {
            server.send_raw(
                &json!({"jsonrpc": "2.0", "id": message["id"], "result": {"action": "decline"}})
                    .to_string(),
            );
        } else if message["id"] == "call" {
            return;
        }
    }
}

#[test]
fn the_hook_explain_and_decide_agree_on_the_outcome_what_is_owed_and_why() {
    let rig = Rig::new();
    let mut server = rig.server();
    let mut codex_args = rig.args();
    codex_args.push("--codex-hook-server".into());
    let mut codex = Server::start_in(
        EXE,
        &codex_args,
        Some(&rig.project()),
        &[("CODEX_HOME", "")],
    );
    let commands = [
        "ls",
        "touch x",
        "git push",
        "git push --force",
        "rm x",
        "mystery",
        "ls && mystery && git push",
        "cat .env",
        "gh pr create",
    ];
    for tested in [false, true] {
        if tested {
            rig.hook("post-tool-use", "cargo test --workspace");
        }
        for command in commands {
            rig.hook("pre-tool-use", command);
            let (hook, hook_why) = rig.last();
            // Codex's adapter: the same call, judged and recorded the same.
            codex_call(&mut codex, &rig, command);
            let (adapter, adapter_why) = rig.last();
            assert_ne!(
                adapter.rid, hook.rid,
                "{command}: the adapter recorded nothing"
            );
            assert_eq!(
                (
                    &adapter.decision,
                    &adapter.per_action,
                    &adapter.owed,
                    &adapter.commands
                ),
                (&hook.decision, &hook.per_action, &hook.owed, &hook.commands),
                "{command}, tested: {tested}"
            );
            assert_eq!(
                Explanation {
                    decision: hook_why.decision.clone(),
                    ..adapter_why
                },
                hook_why,
                "{command}, tested: {tested}"
            );
            let actions: Vec<&str> = hook.per_action.iter().map(|(a, _)| a.as_str()).collect();
            let answer = decide(&mut server, &actions);
            let (tool, tool_why) = rig.last();
            assert_eq!(tool.source, "decide", "{command}");
            assert_eq!(
                answer["decision"], hook.decision,
                "{command}, tested: {tested}"
            );
            assert_eq!(
                (&tool.decision, &tool.per_action, &tool.owed),
                (&hook.decision, &hook.per_action, &hook.owed),
                "{command}, tested: {tested}"
            );
            let same = Explanation {
                decision: hook_why.decision.clone(),
                ..tool_why
            };
            assert_eq!(same, hook_why, "{command}, tested: {tested}");
            // `--explain` reads no session, so it can only be compared before there is evidence.
            if !tested {
                let shown: Value =
                    serde_json::from_str(&rig.run(&["--explain", command], "")).unwrap();
                assert_eq!(shown["decision"], hook.decision, "{command}");
                assert_eq!(shown["per_action"], answer["per_action"], "{command}");
            }
        }
    }
    // The evidence made the difference it should, so the second round was not the first again.
    assert_eq!(
        decide(&mut server, &["push"])["decision"],
        "allow_with_checks"
    );
}

#[test]
fn a_version_change_never_mixes_two_constitutions_and_going_back_is_going_back() {
    let rig = Rig::new();
    let file = rig.root.path().join("constitution/PARANOID_ROUTING.md");
    let original = std::fs::read_to_string(&file).unwrap();
    let mut old = rig.server();
    decide(&mut old, &["push"]);
    let first = rig.last().1.constitution;

    // The operator changes the rules while the server runs.
    std::fs::write(
        &file,
        original.replace("action_risk(push, high).", "action_risk(push, critical)."),
    )
    .unwrap();
    rig.sign();
    rig.hook("post-tool-use", "cargo test --workspace");
    rig.hook("pre-tool-use", "git push");
    let (hook, why) = rig.last();
    assert_eq!(hook.decision, "ask_human");
    let second = why.constitution;
    assert_ne!(first, second);

    // The running server still is the old one, whole: its rules, its name, and none of the evidence
    // the hook recorded under the new one.
    let answer = decide(&mut old, &["push"]);
    assert_eq!(answer["decision"], "blocked_pending", "{answer}");
    assert_eq!(rig.last().1.constitution, first);
    // A new one is the new one, evidence included.
    let answer = decide(&mut rig.server(), &["push"]);
    assert_eq!(answer["decision"], "ask_human");
    assert!(
        answer["required_checks"]["missing"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{answer}"
    );
    assert_eq!(rig.last().1.constitution, second);

    // A rule edited without a manifest is no version at all: nothing starts, and the hook asks.
    std::fs::write(&file, &original).unwrap();
    let asked = rig.run(
        &["--hook", "pre-tool-use"],
        &json!({"session_id": SESSION, "cwd": rig.project(),
        "tool_name": "Bash", "tool_input": {"command": "ls"}})
        .to_string(),
    );
    assert!(asked.contains("\"ask\""), "{asked}");

    // Going back gives the first version again, and what was recorded under the second is set aside.
    rig.sign();
    let answer = decide(&mut rig.server(), &["push"]);
    assert_eq!(answer["decision"], "blocked_pending", "{answer}");
    assert_eq!(rig.last().1.constitution, first);
}

#[test]
fn an_agent_cannot_state_a_projects_maturity_to_decide() {
    let rig = Rig::new();
    let out = rig.server().tool(
        "decide",
        json!({"actions": ["push"],
        "facts": [{"fact": "project_signal(exposure, internal, current)", "source": "agent"}]}),
    );
    assert!(!out.is_ok(), "{out:?}");
}
