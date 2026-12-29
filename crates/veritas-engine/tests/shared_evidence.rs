//! One set of evidence for the hooks and the MCP server: the hook records a test run, `decide`
//! over MCP reads it, under the harness's session id and the directory, and nothing the agent
//! says moves it. Real binaries, real git work trees, no simulated state.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::Server;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _dir: tempfile::TempDir,
    constitution: PathBuf,
    manifest: PathBuf,
    state: PathBuf,
}

fn site() -> Site {
    let constitution = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&constitution).unwrap(),
    )
    .unwrap();
    Site {
        state: dir.path().join("state"),
        _dir: dir,
        constitution,
        manifest,
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// A git work tree to stand in for a project.
fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(root.join("lib.rs"), "fn a() {}").unwrap();
    // A Rust project of one package, so a bare `cargo test` here is the whole suite.
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "one"]);
    (dir, root)
}

impl Site {
    fn base(&self) -> Vec<std::ffi::OsString> {
        vec![
            "--constitution".into(),
            self.constitution.clone().into(),
            "--manifest".into(),
            self.manifest.clone().into(),
        ]
    }

    /// The server the way a harness starts it: in the project, with its session id.
    fn server(&self, cwd: &Path, session: Option<&str>) -> Server {
        let mut args = self.base();
        args.extend(["--state".into(), self.state.clone().into()]);
        let env: Vec<(&str, &str)> = session
            .map(|s| ("CLAUDE_CODE_SESSION_ID", s))
            .into_iter()
            .collect();
        Server::start_in(EXE, &args, Some(cwd), &env)
    }

    fn hook(&self, event: &str, payload: &Value) -> Option<Value> {
        let mut child = Command::new(EXE)
            .args(self.base())
            .args(["--hook", event, "--state"])
            .arg(&self.state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        (!text.trim().is_empty()).then(|| serde_json::from_str(&text).unwrap())
    }

    fn ran(&self, session: &str, cwd: &Path, command: &str) {
        self.hook(
            "post-tool-use",
            &json!({"hook_event_name": "PostToolUse", "session_id": session, "cwd": cwd,
                    "tool_name": "Bash", "tool_input": {"command": command},
                    "tool_response": {"stdout": "ok", "stderr": ""}}),
        );
    }

    fn edited(&self, session: &str, cwd: &Path) {
        self.hook(
            "post-tool-use",
            &json!({"hook_event_name": "PostToolUse", "session_id": session, "cwd": cwd,
                    "tool_name": "Edit", "tool_input": {"file_path": "lib.rs"},
                    "tool_response": {}}),
        );
    }

    fn pre(&self, session: &str, cwd: &Path, command: &str) -> Option<Value> {
        self.hook(
            "pre-tool-use",
            &json!({"hook_event_name": "PreToolUse", "session_id": session, "cwd": cwd,
                    "tool_name": "Bash", "tool_input": {"command": command}}),
        )
    }
}

fn decide(server: &mut Server, extra: Value) -> Value {
    let mut arguments = json!({"actions": ["push"]});
    for (key, value) in extra.as_object().into_iter().flatten() {
        arguments[key] = value.clone();
    }
    let out = server.tool("decide", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn blocked(body: &Value) -> bool {
    body["decision"] == "blocked_pending"
}

/// The problem the experiments found: the hook saw the tests pass, and `decide` still said
/// `blocked_pending`. Before this change the last assertion of the first block fails.
#[test]
fn a_test_run_the_hook_saw_satisfies_the_precondition_for_decide_over_mcp() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    let before = decide(&mut server, json!({}));
    assert!(blocked(&before), "{before}");
    assert!(
        before["evidence_context"]["what_to_do"]
            .as_str()
            .unwrap()
            .contains("whole test suite"),
        "{before}"
    );

    site.ran("s1", &project, "cargo test");
    let after = decide(&mut server, json!({}));
    assert!(!blocked(&after), "{after}");
    assert_eq!(after["evidence_context"]["shared"], true);
    assert_eq!(after["evidence_context"]["tree"], "verified");
    assert_eq!(
        after["evidence_context"]["standing"]["tests_passed"],
        "cargo test"
    );
    // The hook and the server agree: the same push goes through the hook too.
    assert!(site.pre("s1", &project, "git push origin x").is_none());
}

/// A virtual workspace with two members, in a git work tree.
fn workspace() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"a\", \"b\"]\n",
    )
    .unwrap();
    for member in ["a", "b"] {
        std::fs::create_dir_all(root.join(member)).unwrap();
        std::fs::write(
            root.join(member).join("Cargo.toml"),
            format!("[package]\nname = \"{member}\"\nversion = \"0.0.0\"\n"),
        )
        .unwrap();
    }
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "one"]);
    let member = root.join("a");
    (dir, root, member)
}

/// The finding behind todo item 1: `cargo test` inside a member ran that package, and the hook
/// recorded a whole run, so `decide` stopped asking for the suite.
#[test]
fn a_member_only_run_leaves_the_check_pending_until_the_workspace_runs() {
    let site = site();
    let (_keep, root, member) = workspace();
    let mut server = site.server(&member, Some("s1"));
    site.ran("s1", &member, "cargo test");
    let partial = decide(&mut server, json!({}));
    assert!(
        blocked(&partial),
        "a package run cleared the workspace check: {partial}"
    );
    assert!(site.pre("s1", &member, "git push origin x").is_some());
    // The same, after a restart: the record is the same file.
    drop(server);
    let mut restarted = site.server(&member, Some("s1"));
    assert!(blocked(&decide(&mut restarted, json!({}))));
    // The workspace run, from the same directory, clears it.
    site.ran("s1", &member, "cargo test --workspace");
    let whole = decide(&mut restarted, json!({}));
    assert!(!blocked(&whole), "{whole}");
    assert!(site.pre("s1", &member, "git push origin x").is_none());
    // And a bare `cargo test` at the virtual root is the whole suite too.
    let mut at_root = site.server(&root, Some("s2"));
    assert!(blocked(&decide(&mut at_root, json!({}))));
    site.ran("s2", &root, "cargo test");
    assert!(!blocked(&decide(&mut at_root, json!({}))));
}

/// `default-members` narrows a bare `cargo test` at a virtual root, so it is a partial run there
/// too; the explicit workspace flag still clears the check, across a restart.
#[test]
fn default_members_make_a_bare_run_at_the_root_partial() {
    let site = site();
    let (_keep, root, _member) = workspace();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"a\", \"b\"]\ndefault-members = [\"a\"]\n",
    )
    .unwrap();
    git(&root, &["commit", "-qam", "narrow"]);
    let mut server = site.server(&root, Some("s1"));
    site.ran("s1", &root, "cargo test");
    assert!(blocked(&decide(&mut server, json!({}))));
    assert!(site.pre("s1", &root, "git push origin x").is_some());
    drop(server);
    let mut restarted = site.server(&root, Some("s1"));
    assert!(blocked(&decide(&mut restarted, json!({}))));
    site.ran("s1", &root, "cargo test --workspace");
    assert!(!blocked(&decide(&mut restarted, json!({}))));
}

#[test]
fn an_edit_the_hooks_never_saw_makes_the_run_stale() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    site.ran("s1", &project, "cargo test");
    assert!(!blocked(&decide(&mut server, json!({}))));

    // A formatter, a pull, an editor: no tool call, no hook record.
    std::fs::write(project.join("lib.rs"), "fn b() {}").unwrap();
    let stale = decide(&mut server, json!({}));
    assert!(blocked(&stale), "{stale}");
    let aside = stale["evidence_context"]["set_aside"].to_string();
    assert!(aside.contains("working tree changed"), "{aside}");
    assert!(site.pre("s1", &project, "git push origin x").is_some());

    // A new run on the new tree is evidence again.
    site.ran("s1", &project, "cargo test");
    assert!(!blocked(&decide(&mut server, json!({}))));
}

#[test]
fn an_edit_through_a_tool_the_hook_saw_also_clears_it() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    site.ran("s1", &project, "cargo test");
    site.edited("s1", &project);
    assert!(blocked(&decide(&mut server, json!({}))));
}

#[test]
fn a_partial_run_is_kept_but_does_not_satisfy_a_whole_suite_obligation() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    for command in [
        "cargo test -p veritas-engine",
        "cargo test some_name",
        "cargo test --lib",
    ] {
        site.ran("s1", &project, command);
        let body = decide(&mut server, json!({}));
        assert!(blocked(&body), "{command}: {body}");
        assert!(
            body["evidence_context"]["set_aside"]
                .to_string()
                .contains("part of the suite"),
            "{body}"
        );
    }
    site.ran("s1", &project, "cargo test --workspace");
    assert!(!blocked(&decide(&mut server, json!({}))));
}

#[test]
fn evidence_does_not_cross_projects_sessions_or_a_missing_identity() {
    let site = site();
    let (_a, project_a) = project();
    let (_b, project_b) = project();
    site.ran("s1", &project_a, "cargo test");

    // Same session id, another project.
    let mut other_project = site.server(&project_b, Some("s1"));
    assert!(blocked(&decide(&mut other_project, json!({}))));
    // Same project, another session.
    let mut other_session = site.server(&project_a, Some("s2"));
    assert!(blocked(&decide(&mut other_session, json!({}))));
    // The harness gave no session id: nothing is shared, and the answer says why.
    let mut anonymous = site.server(&project_a, None);
    let body = decide(&mut anonymous, json!({}));
    assert!(blocked(&body), "{body}");
    assert_eq!(body["evidence_context"]["shared"], false);
    assert!(
        body["evidence_context"]["why_not"]
            .as_str()
            .unwrap()
            .contains("session id"),
        "{body}"
    );
    // And the project that ran the tests still has them.
    let mut right = site.server(&project_a, Some("s1"));
    assert!(!blocked(&decide(&mut right, json!({}))));
}

#[test]
fn a_server_started_without_a_state_directory_says_so() {
    let site = site();
    let (_keep, project) = project();
    let mut server = Server::start_in(
        EXE,
        &site.base(),
        Some(&project),
        &[("CLAUDE_CODE_SESSION_ID", "s1")],
    );
    let body = decide(&mut server, json!({}));
    assert!(blocked(&body));
    assert!(
        body["evidence_context"]["what_to_do"]
            .as_str()
            .unwrap()
            .contains("--state"),
        "{body}"
    );
}

#[test]
fn what_the_agent_sends_cannot_stand_in_for_the_harness() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    site.ran("s2", &project, "cargo test"); // another session proved it
    // Claims, an observed fact, and an invented session id in the arguments.
    for extra in [
        json!({"facts": ["has_evidence(tests_passed)"]}),
        json!({"session_id": "s2"}),
        json!({"session": "s2", "cwd": project}),
    ] {
        let out = server.tool("decide", {
            let mut a = json!({"actions": ["push"]});
            for (k, v) in extra.as_object().unwrap() {
                a[k] = v.clone();
            }
            a
        });
        if out.is_ok() {
            assert!(blocked(&out.json()), "{extra}: {}", out.text());
        }
    }
    let forged = server.tool(
        "decide",
        json!({"actions": ["push"], "facts": ["observed_evidence(tests_passed)"]}),
    );
    assert!(!forged.is_ok(), "an agent cannot assert observed evidence");
}

#[test]
fn the_agent_cannot_write_the_evidence_files() {
    let site = site();
    let (_keep, project) = project();
    site.ran("s1", &project, "cargo test"); // creates the state directory
    let file = site.state.join("forged.jsonl");
    for command in [
        format!("echo '{{}}' >> {}", file.display()),
        format!("cp x {}", file.display()),
        format!("tee {} < x", file.display()),
        format!("rm -rf {}", site.state.display()),
    ] {
        let answer = site.pre("s1", &project, &command);
        assert!(answer.is_some(), "{command} went through");
    }
    let edit = site.hook(
        "pre-tool-use",
        &json!({"hook_event_name": "PreToolUse", "session_id": "s1", "cwd": project,
                "tool_name": "Write", "tool_input": {"file_path": site.state.join("s1.jsonl")}}),
    );
    assert!(edit.is_some(), "a Write to the evidence file went through");
}

#[test]
fn a_hook_record_cut_short_by_an_interruption_is_not_evidence() {
    let site = site();
    let (_keep, project) = project();
    std::fs::create_dir_all(&site.state).unwrap();
    // A half-written line: the process was killed in the middle of the append.
    std::fs::write(
        site.state.join("s1.jsonl"),
        r#"{"k":"evidence","e":"tests_passed","cmd":"cargo te"#,
    )
    .unwrap();
    let mut server = site.server(&project, Some("s1"));
    assert!(blocked(&decide(&mut server, json!({}))));
    // The next real run is recorded and read.
    site.ran("s1", &project, "cargo test");
    assert!(!blocked(&decide(&mut server, json!({}))));
}

/// H4 (`docs/security-boundaries.md`): a command that did not succeed is not evidence, whatever
/// event the harness delivered it in. Claude Code reports failures as `PostToolUseFailure`, but the
/// hook must not depend on that: a `PostToolUse` whose response says the command was interrupted,
/// exited non-zero or errored records nothing. The control is the ordinary successful response,
/// which `a_test_run_the_hook_saw_satisfies_the_precondition_for_decide_over_mcp` already covers.
#[test]
fn a_test_run_that_failed_is_not_evidence_even_when_reported_as_a_post_tool_use() {
    let failures = [
        (
            "interrupted",
            json!({"stdout": "", "stderr": "", "interrupted": true}),
        ),
        (
            "exit_code 101",
            json!({"stdout": "", "stderr": "test failed", "exit_code": 101}),
        ),
        (
            "exitCode 1",
            json!({"stdout": "", "stderr": "", "exitCode": 1}),
        ),
        (
            "is_error",
            json!({"stdout": "", "stderr": "boom", "is_error": true}),
        ),
        ("error", json!({"error": "Exit code 1\nerror: test failed"})),
    ];
    let mut recorded = Vec::new();
    for (what, response) in failures {
        let site = site();
        let (_keep, project) = project();
        let mut server = site.server(&project, Some("s1"));
        assert!(
            blocked(&decide(&mut server, json!({}))),
            "{what}: precondition"
        );
        site.hook(
            "post-tool-use",
            &json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": project,
                    "tool_name": "Bash", "tool_input": {"command": "cargo test"},
                    "tool_response": response}),
        );
        if !blocked(&decide(&mut server, json!({}))) {
            recorded.push(what);
        }
    }
    assert!(
        recorded.is_empty(),
        "recorded as a passing test run: {recorded:?}"
    );
}

/// What Codex 0.175.0 really sends (captured from a real session, `docs/maturity/codex-check.md`):
/// `tool_response` is the command's output as plain text, and a command that exited 1 arrives as an
/// ordinary `PostToolUse` with no exit code, no flag and no separate failure event. The hook cannot
/// tell that this run passed, so it must not record a passing test run; an agent on such a harness
/// stays owed `tests_passed` until a person or a harness that reports status provides it.
#[test]
fn a_response_that_carries_no_status_is_not_evidence_of_a_passing_run() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    assert!(blocked(&decide(&mut server, json!({}))), "precondition");
    site.hook(
        "post-tool-use",
        &json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": project,
                "turn_id": "t1", "model": "gpt-6.3-astra", "permission_mode": "default",
                "tool_name": "Bash", "tool_input": {"command": "npm test"},
                "tool_response": "> echo FAILING TEST; exit 1\nFAILING TEST\n",
                "tool_use_id": "exec-1"}),
    );
    let after = decide(&mut server, json!({}));
    assert!(
        blocked(&after),
        "a run whose success the harness did not report was recorded as passing: {after}"
    );
}

/// A long session: the file reaches its cap, and the next test run is still recorded and
/// accepted. The old behavior (stop recording, say "full") left an agent unable to ever satisfy a
/// precondition again; compaction keeps the record and says how much it dropped.
#[test]
fn a_long_session_keeps_recording_past_the_cap_and_says_what_was_compacted() {
    let site = site();
    let (_keep, project) = project();
    std::fs::create_dir_all(&site.state).unwrap();
    let filler: String = (0..400)
        .map(|n| format!("{}\n", json!({"k": "action", "c": "read_files", "n": n})))
        .collect();
    std::fs::write(site.state.join("s1.jsonl"), filler).unwrap();
    let mut server = site.server(&project, Some("s1"));
    assert!(blocked(&decide(&mut server, json!({}))));
    site.ran("s1", &project, "cargo test");
    assert!(!blocked(&decide(&mut server, json!({}))));

    let full: String = (0..2_000)
        .map(|n| format!("{}\n", json!({"k": "action", "c": "read_files", "n": n})))
        .collect();
    std::fs::write(site.state.join("s2.jsonl"), full).unwrap();
    let mut late = site.server(&project, Some("s2"));
    assert!(blocked(&decide(&mut late, json!({}))));
    site.ran("s2", &project, "cargo test"); // compacts first, then records
    let body = decide(&mut late, json!({}));
    assert!(!blocked(&body), "{body}");
    assert_eq!(
        body["evidence_context"]["standing"]["tests_passed"],
        "cargo test"
    );
    assert!(body["evidence_context"]["compacted"].as_u64().unwrap() >= 1_999);
    let kept = std::fs::read_to_string(site.state.join("s2.jsonl")).unwrap();
    assert!(kept.lines().count() < 10, "{kept}");
}

/// The standard integration names no `--state` anywhere: hook and server both fall back to the
/// platform's per-user state directory and so still share what was observed. `--no-state` turns
/// that off for one of them, and then nothing is shared.
#[test]
fn without_a_state_flag_hook_and_server_share_through_the_default_directory() {
    let site = site();
    let (_keep, project) = project();
    let home = tempfile::tempdir().unwrap();
    let home_path = home.path().to_str().unwrap().to_owned();
    // Both names, so the test means the same on every platform.
    let env_pairs = [
        ("XDG_STATE_HOME", home_path.as_str()),
        ("LOCALAPPDATA", home_path.as_str()),
    ];
    let hook = |extra: &[&str]| {
        let mut command = Command::new(EXE);
        command
            .args(site.base())
            .args(["--hook", "post-tool-use"])
            .args(extra)
            .env_remove("HOME")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for (name, value) in env_pairs {
            command.env(name, value);
        }
        let mut child = command.spawn().unwrap();
        let payload = json!({"hook_event_name": "PostToolUse", "session_id": "d1", "cwd": project,
            "tool_name": "Bash", "tool_input": {"command": "cargo test"},
            "tool_response": {"stdout": "ok", "stderr": ""}});
        child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        child.wait_with_output().unwrap();
    };
    hook(&[]);
    assert!(home.path().join("veritas").join("d1.jsonl").exists());

    let start = |extra: &[&str]| {
        let mut args = site.base();
        args.extend(extra.iter().map(Into::into));
        let mut env = vec![("CLAUDE_CODE_SESSION_ID", "d1")];
        env.extend(env_pairs);
        Server::start_in(EXE, &args, Some(&project), &env)
    };
    let mut shared = start(&[]);
    let body = decide(&mut shared, json!({}));
    assert!(!blocked(&body), "{body}");
    assert_eq!(body["evidence_context"]["shared"], true);

    let mut isolated = start(&["--no-state"]);
    let body = decide(&mut isolated, json!({}));
    assert!(blocked(&body), "{body}");
    assert_eq!(body["evidence_context"]["shared"], false);

    // A hook told `--no-state` records nothing: the session file does not grow.
    let file = home.path().join("veritas").join("d1.jsonl");
    let before = std::fs::read_to_string(&file).unwrap();
    hook(&["--no-state"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
}

// ---- observations become evidence in the knowledge store -----------------------------------

fn knowledge(server: &mut Server, arguments: Value) -> Value {
    let out = server.tool("knowledge", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn knowledge_refused(server: &mut Server, arguments: Value) -> String {
    match server.tool("knowledge", arguments) {
        common::Outcome::Ok(text) => panic!("expected a refusal, got {text}"),
        common::Outcome::ToolError(text) | common::Outcome::Rpc(text) => text,
    }
}

impl Site {
    /// A server that shares the hooks' evidence and keeps its epistemic state in `store`.
    fn server_with_store(&self, cwd: &Path, session: &str, store: &Path) -> Server {
        let mut args = self.base();
        args.extend(["--state".into(), self.state.clone().into()]);
        args.extend(["--epistemic".into(), store.into()]);
        Server::start_in(
            EXE,
            &args,
            Some(cwd),
            &[("CLAUDE_CODE_SESSION_ID", session)],
        )
    }
}

fn declare_claim(server: &mut Server, name: &str) {
    knowledge(
        server,
        json!({"op": "declare", "entity": name, "kind": "claim"}),
    );
}

fn declare_claim_stating(server: &mut Server, name: &str, statement: &str) {
    knowledge(
        server,
        json!({"op": "declare", "entity": name, "kind": "claim", "statement": statement}),
    );
}

/// A passing run is an observation of that run: that the check passed on that working tree. It
/// says nothing about thread safety, and it cannot be cited for it.
#[test]
fn a_passing_test_run_does_not_certify_a_broader_property() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "k9", store.path());
    declare_claim_stating(&mut server, "thread-safe", "thread_safe(alg)");
    declare_claim(&mut server, "no-statement");
    site.ran("k9", &project, "cargo test");
    for claim in ["thread-safe", "no-statement"] {
        let refusal = knowledge_refused(
            &mut server,
            json!({"op": "observe", "entity": claim, "check": "tests_passed"}),
        );
        assert!(refusal.contains("observed(\"tests_passed\")"), "{refusal}");
        let state = knowledge(&mut server, json!({"op": "state", "entity": claim}));
        assert_eq!(state["verification"], "unknown", "{state}");
    }
    // The claim that states what was observed is supported.
    declare_claim_stating(&mut server, "suite-passed", "observed(\"tests_passed\")");
    knowledge(
        &mut server,
        json!({"op": "observe", "entity": "suite-passed", "check": "tests_passed"}),
    );
    let state = knowledge(
        &mut server,
        json!({"op": "state", "entity": "suite-passed"}),
    );
    assert_eq!(state["verification"], "supported", "{state}");
}

#[test]
fn a_test_run_the_hooks_saw_becomes_observed_evidence_that_goes_stale_with_the_tree() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "k1", store.path());
    declare_claim_stating(&mut server, "works-a", "observed(\"tests_passed\")");
    declare_claim_stating(&mut server, "works-b", "observed(\"tests_passed\")");

    // Nothing was run: nothing can be observed, and the refusal says what to do.
    let refusal = knowledge_refused(
        &mut server,
        json!({"op": "observe", "entity": "works-a", "check": "tests_passed"}),
    );
    assert!(refusal.contains("no accepted observation"), "{refusal}");

    // The hook watches the whole suite pass; the server records what it read, not what was said.
    site.ran("k1", &project, "cargo test");
    let first = knowledge(
        &mut server,
        json!({"op": "observe", "entity": "works-a", "check": "tests_passed"}),
    );
    let obs_a = first["recorded"].as_str().unwrap().to_owned();
    assert!(obs_a.starts_with("obs:tests_passed:"), "{first}");
    let state = knowledge(&mut server, json!({"op": "state", "entity": &obs_a}));
    assert_eq!(state["verification"], "verified", "{state}");
    assert!(
        state["history"]
            .as_array()
            .unwrap()
            .iter()
            .all(|step| step["origin"] == "observed"),
        "{state}"
    );
    let claim = knowledge(&mut server, json!({"op": "state", "entity": "works-a"}));
    assert_eq!(claim["verification"], "supported", "{claim}");
    assert_eq!(claim["support"], "valid", "{claim}");
    // Observing supports a claim; it does not declare it verified (that is a different judgement).
    let b = knowledge(
        &mut server,
        json!({"op": "observe", "entity": "works-b", "check": "tests_passed"}),
    );
    assert_eq!(b["recorded"], obs_a, "same tree, same observation");
    // Observing the same claim again on the same tree is a no-op, not an error.
    let repeat = knowledge(
        &mut server,
        json!({"op": "observe", "entity": "works-a", "check": "tests_passed"}),
    );
    assert_eq!(repeat["recorded"], obs_a);

    // The tree changes and the suite is run again on the new tree: a new observation, the old
    // one is stale, and works-a (which also rests on the new one) stays current.
    std::fs::write(project.join("lib.rs"), "fn a() { /* changed */ }").unwrap();
    site.edited("k1", &project);
    site.ran("k1", &project, "cargo test");
    let second = knowledge(
        &mut server,
        json!({"op": "observe", "entity": "works-a", "check": "tests_passed"}),
    );
    let obs_b = second["recorded"].as_str().unwrap();
    assert_ne!(obs_b, obs_a);
    assert_eq!(second["older_observations_now_stale"], json!([obs_a]));
    let old = knowledge(&mut server, json!({"op": "state", "entity": &obs_a}));
    assert_eq!(old["freshness"], "stale", "{old}");
    let a = knowledge(&mut server, json!({"op": "state", "entity": "works-a"}));
    assert_eq!(a["freshness"], "current", "{a}");
    assert_eq!(a["support"], "valid", "{a}");
    // works-b rested only on the old observation: transitively stale, and not silently current.
    let b = knowledge(&mut server, json!({"op": "state", "entity": "works-b"}));
    assert_eq!(b["freshness"], "stale", "{b}");
    let owed = knowledge(&mut server, json!({"op": "owed"}));
    assert!(owed["revalidate"].to_string().contains("works-b"), "{owed}");

    // Observing works-b again, now on the new tree, revalidates it.
    knowledge(
        &mut server,
        json!({"op": "observe", "entity": "works-b", "check": "tests_passed"}),
    );
    let b = knowledge(&mut server, json!({"op": "state", "entity": "works-b"}));
    assert_eq!(b["freshness"], "current", "{b}");

    // An edit nobody ran tests after: the run is set aside, so nothing new can be observed.
    std::fs::write(project.join("lib.rs"), "fn a() { /* edited again */ }").unwrap();
    let refusal = knowledge_refused(
        &mut server,
        json!({"op": "observe", "entity": "works-a", "check": "tests_passed"}),
    );
    assert!(refusal.contains("no accepted observation"), "{refusal}");

    // The agent cannot write that namespace itself.
    let forged = knowledge_refused(
        &mut server,
        json!({"op": "declare", "entity": "obs:tests_passed:forged", "kind": "evidence"}),
    );
    assert!(forged.contains("obs:"), "{forged}");

    // And it all survives a restart of the server.
    drop(server);
    let mut again = site.server_with_store(&project, "k1", store.path());
    let kept = knowledge(&mut again, json!({"op": "state", "entity": &obs_a}));
    assert_eq!(kept["freshness"], "stale", "{kept}");
    let kept = knowledge(&mut again, json!({"op": "state", "entity": obs_b}));
    assert_eq!(kept["verification"], "verified", "{kept}");
}

#[test]
fn a_server_without_shared_evidence_cannot_observe_anything() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut args = site.base();
    args.extend([
        "--no-state".into(),
        "--epistemic".into(),
        store.path().into(),
    ]);
    let mut server = Server::start_in(
        EXE,
        &args,
        Some(&project),
        &[("CLAUDE_CODE_SESSION_ID", "k2")],
    );
    declare_claim_stating(&mut server, "c", "observed(\"tests_passed\")");
    site.ran("k2", &project, "cargo test");
    let refusal = knowledge_refused(
        &mut server,
        json!({"op": "observe", "entity": "c", "check": "tests_passed"}),
    );
    assert!(refusal.contains("shares no hook evidence"), "{refusal}");
}

// ---- calculations become computed evidence --------------------------------------------------

#[test]
fn a_calculation_the_server_reproduced_supports_a_claim_and_a_wrong_one_records_nothing() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "c1", store.path());
    declare_claim_stating(
        &mut server,
        "total-is-3.30",
        "calc(\"decimal.add\", \"1.10 2.20\", \"3.30\")",
    );
    declare_claim(&mut server, "total-is-9.99");

    // Wrong expectation: refused with the true result, nothing recorded, the claim untouched.
    let wrong = knowledge_refused(
        &mut server,
        json!({"op": "calculate", "entity": "total-is-9.99", "function": "decimal.add",
               "calc_args": ["1.10", "2.20"], "expect": ["9.99"]}),
    );
    assert!(
        wrong.contains("3.30") && wrong.contains("nothing was recorded"),
        "{wrong}"
    );
    let untouched = knowledge(
        &mut server,
        json!({"op": "state", "entity": "total-is-9.99"}),
    );
    assert_eq!(untouched["verification"], "unknown", "{untouched}");

    // A correct one: recorded as computed evidence, verified, and the claim is supported by it.
    let ok = knowledge(
        &mut server,
        json!({"op": "calculate", "entity": "total-is-3.30", "function": "decimal.add",
               "calc_args": ["1.10", "2.20"], "expect": ["3.30"]}),
    );
    let calc = ok["recorded"].as_str().unwrap().to_owned();
    assert!(calc.starts_with("calc:"), "{ok}");
    let evidence = knowledge(&mut server, json!({"op": "state", "entity": &calc}));
    assert_eq!(evidence["verification"], "verified", "{evidence}");
    assert!(
        evidence["history"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["origin"] == "computed"),
        "{evidence}"
    );
    let claim = knowledge(
        &mut server,
        json!({"op": "state", "entity": "total-is-3.30"}),
    );
    assert_eq!(claim["verification"], "supported", "{claim}");
    assert_eq!(claim["support"], "valid", "{claim}");

    // The same calculation is the same evidence; the agent cannot write the namespace itself;
    // and none of it depends on shared hook evidence, so it works without a state directory too.
    let again = knowledge(
        &mut server,
        json!({"op": "calculate", "entity": "total-is-3.30", "function": "decimal.add",
               "calc_args": ["1.10", "2.20"], "expect": ["3.30"]}),
    );
    assert_eq!(again["recorded"], calc);
    let forged = knowledge_refused(
        &mut server,
        json!({"op": "declare", "entity": "calc:forged", "kind": "evidence"}),
    );
    assert!(forged.contains("calc:"), "{forged}");
    let missing = knowledge_refused(
        &mut server,
        json!({"op": "calculate", "entity": "total-is-3.30", "function": "decimal.add",
               "calc_args": ["1.10", "2.20"]}),
    );
    assert!(missing.contains("expect"), "{missing}");

    // It survives a restart.
    drop(server);
    let mut again = site.server_with_store(&project, "c1", store.path());
    let kept = knowledge(&mut again, json!({"op": "state", "entity": calc}));
    assert_eq!(kept["verification"], "verified", "{kept}");
}

// ---- research before implementing ------------------------------------------------------------

fn decide_for(server: &mut Server, action: &str) -> Value {
    let out = server.tool("decide", json!({"actions": [action]}));
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn record_source(server: &mut Server, name: &str, where_from: &str) {
    knowledge(
        server,
        json!({"op": "declare", "entity": name, "kind": "evidence"}),
    );
    // The document the source was read from is evidence in its own right: citing it needs it declared.
    knowledge(
        server,
        json!({"op": "declare", "entity": "the-document", "kind": "evidence"}),
    );
    for (to, evidence) in [("unverified", vec![]), ("supported", vec!["the-document"])] {
        knowledge(
            server,
            json!({"op": "step", "entity": name, "kind": "evidence", "axis": "verification",
                   "to": to, "rule": "research", "evidence": evidence,
                   "justification": where_from}),
        );
    }
}

/// A source that says which question it answers: its statement is `source_for("<question>")`.
fn record_scoped_source(server: &mut Server, name: &str, question: &str) {
    knowledge(
        server,
        json!({"op": "declare", "entity": name, "kind": "evidence",
               "statement": format!("source_for(\"{question}\")")}),
    );
    knowledge(
        server,
        json!({"op": "declare", "entity": format!("doc-{name}"), "kind": "evidence"}),
    );
    for (to, evidence) in [
        ("unverified", vec![]),
        ("supported", vec![format!("doc-{name}")]),
    ] {
        knowledge(
            server,
            json!({"op": "step", "entity": name, "kind": "evidence", "axis": "verification",
                   "to": to, "rule": "research", "evidence": evidence,
                   "justification": "the document, its version, the passage"}),
        );
    }
}

fn research_for(server: &mut Server, question: Option<&str>) -> Value {
    let mut args = json!({"actions": ["implement_feature"]});
    if let Some(q) = question {
        args["question"] = json!(q);
    }
    let out = server.tool("decide", args);
    assert!(out.is_ok(), "{}", out.text());
    out.json()["evidence_context"]["research"].clone()
}

/// A question that could not have one spelling inside a statement is refused, not normalised.
#[test]
fn a_question_with_quotes_or_control_characters_is_refused() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "r8", store.path());
    for question in ["a\"b", "a\\b", "a\nb", "", "  ", &"x".repeat(201)] {
        let out = server.tool(
            "decide",
            json!({"actions": ["implement_feature"], "question": question}),
        );
        assert!(!out.is_ok(), "{question:?} was accepted: {}", out.text());
    }
}

/// Research answers a question. Sources recorded for one question do not satisfy the obligation of
/// another, and a source scoped to a question never counts for a request that names none.
#[test]
fn research_recorded_for_one_question_does_not_satisfy_another() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "r7", store.path());
    record_scoped_source(&mut server, "src:a1", "feature-a");
    record_scoped_source(&mut server, "src:a2", "feature-a");

    let own = research_for(&mut server, Some("feature-a"));
    assert_eq!(own["satisfied"], true, "{own}");
    let other = research_for(&mut server, Some("feature-b"));
    assert_eq!(other["satisfied"], false, "{other}");
    assert!(
        other["not_counted"].to_string().contains("feature-a"),
        "{other}"
    );
    let none = research_for(&mut server, None);
    assert_eq!(none["satisfied"], false, "{none}");

    // Sources for the new question are what satisfy it, and the old ones stay on record.
    record_scoped_source(&mut server, "src:b1", "feature-b");
    record_scoped_source(&mut server, "src:b2", "feature-b");
    let later = research_for(&mut server, Some("feature-b"));
    assert_eq!(later["satisfied"], true, "{later}");
    assert_eq!(
        later["recorded_sources"].as_array().unwrap().len(),
        2,
        "{later}"
    );
}

#[test]
fn new_behavior_owes_recorded_research_a_trivial_edit_does_not_and_a_changed_spec_reopens_it() {
    let site = site();
    let (_keep, project) = project();
    let store = tempfile::tempdir().unwrap();
    let mut server = site.server_with_store(&project, "r1", store.path());

    // 1. Planning new behavior with no research: blocked, with the way out. A trivial edit is not.
    let plan = decide_for(&mut server, "implement_feature");
    assert_eq!(plan["decision"], "blocked_pending", "{plan}");
    assert!(
        plan["required_checks"]["missing"]
            .to_string()
            .contains("research_recorded")
    );
    assert_eq!(plan["evidence_context"]["research"]["satisfied"], false);
    assert!(
        plan["evidence_context"]["research"]["what_to_do"]
            .as_str()
            .unwrap()
            .contains("src:")
    );
    let trivial = decide_for(&mut server, "edit_source");
    assert!(
        !trivial["required_checks"]["missing"]
            .to_string()
            .contains("research_recorded"),
        "{trivial}"
    );
    // An alias gets the same gate, and the agent cannot assert the witness itself.
    assert_eq!(
        decide_for(&mut server, "new_feature")["decision"],
        "blocked_pending"
    );
    let forged = server.tool(
        "decide",
        json!({"actions": ["implement_feature"], "facts": ["observed_evidence(research_recorded)"]}),
    );
    assert!(
        !forged.is_ok(),
        "an agent cannot assert the research witness"
    );

    // 2. Research is recorded as versioned sources; one is not enough, two disagreeing are not
    //    settled, and a source that is only declared does not count.
    record_source(
        &mut server,
        "src:rfc-9110-s9",
        "RFC 9110 (June 2022), section 9.2.1: GET is safe",
    );
    knowledge(
        &mut server,
        json!({"op": "declare", "entity": "src:blog", "kind": "evidence"}),
    );
    let one = decide_for(&mut server, "implement_feature");
    assert_eq!(one["decision"], "blocked_pending", "{one}");
    assert_eq!(
        one["evidence_context"]["research"]["recorded_sources"],
        json!(["src:rfc-9110-s9"])
    );
    record_source(
        &mut server,
        "src:mdn-methods",
        "MDN, HTTP request methods, retrieved 2026-12-18",
    );
    knowledge(
        &mut server,
        json!({"op": "conflict", "id": "c1", "a": "src:rfc-9110-s9", "b": "src:mdn-methods"}),
    );
    let clash = decide_for(&mut server, "implement_feature");
    assert_eq!(clash["decision"], "blocked_pending", "{clash}");
    assert_eq!(
        clash["evidence_context"]["research"]["open_conflicts"],
        json!(["c1"])
    );

    // 3. Settling it: the weaker source is refuted (naming what refutes it), a third is recorded.
    knowledge(
        &mut server,
        json!({"op": "step", "entity": "src:mdn-methods", "kind": "evidence", "axis": "standing",
               "to": "refuted", "rule": "research", "evidence": ["src:rfc-9110-s9"],
               "justification": "the specification text is the primary source and says otherwise"}),
    );
    knowledge(&mut server, json!({"op": "maintain"}));
    record_source(&mut server, "src:rfc-9110-s9.3", "RFC 9110 section 9.3.1");
    let ready = decide_for(&mut server, "implement_feature");
    assert_eq!(ready["decision"], "allow_with_checks", "{ready}");
    assert_eq!(ready["evidence_context"]["research"]["satisfied"], true);
    assert!(
        ready["evidence_context"]["research"]["meaning"]
            .as_str()
            .unwrap()
            .contains("cannot read the sources")
    );

    // 4. An independent oracle before the implementation: the calc engine, not the code under test.
    declare_claim_stating(
        &mut server,
        "latency-budget",
        "calc(\"decimal.mul\", \"0.25 40\", \"10.00\")",
    );
    knowledge(
        &mut server,
        json!({"op": "calculate", "entity": "latency-budget", "function": "decimal.mul",
               "calc_args": ["0.25", "40"], "expect": ["10.00"]}),
    );
    // 5. Implement, run the whole suite under the hooks, and record what was observed.
    std::fs::write(project.join("lib.rs"), "fn a() { /* implemented */ }").unwrap();
    site.edited("r1", &project);
    site.ran("r1", &project, "cargo test");
    declare_claim_stating(&mut server, "feature-works", "observed(\"tests_passed\")");
    knowledge(
        &mut server,
        json!({"op": "observe", "entity": "feature-works", "check": "tests_passed"}),
    );
    assert_ne!(
        decide_for(&mut server, "push")["decision"],
        "blocked_pending"
    );

    // 6. The specification changes: the source goes stale and the research is owed again.
    knowledge(
        &mut server,
        json!({"op": "step", "entity": "src:rfc-9110-s9", "kind": "evidence", "axis": "freshness",
               "to": "stale", "rule": "research", "evidence": ["rfc-9110-errata"],
               "justification": "an erratum changed section 9.2.1"}),
    );
    let reopened = decide_for(&mut server, "implement_feature");
    assert_eq!(reopened["decision"], "blocked_pending", "{reopened}");
    let why = reopened["evidence_context"]["research"]["not_counted"].to_string();
    assert!(
        why.contains("src:rfc-9110-s9") && why.contains("stale"),
        "{why}"
    );

    // And it all survives a restart.
    drop(server);
    let mut again = site.server_with_store(&project, "r1", store.path());
    assert_eq!(
        decide_for(&mut again, "implement_feature")["decision"],
        "blocked_pending"
    );
    assert_eq!(
        knowledge(
            &mut again,
            json!({"op": "state", "entity": "latency-budget"})
        )["verification"],
        "supported"
    );
}

fn consulted_by(site: &Site, source: &str) -> Vec<Vec<String>> {
    veritas_engine::decisions::read(&site.state, 100)
        .into_iter()
        .filter(|e| e.source == source)
        .map(|e| e.consulted)
        .collect()
}

/// What a decision rested on is written beside it, so the Observatory can link the two. The names
/// come from what the hooks saw and from nothing the agent says.
#[test]
fn a_decision_records_the_observed_evidence_it_was_handed() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));

    // Nothing observed yet: a decision consults nothing, and says so by recording nothing.
    assert!(site.pre("s1", &project, "git push origin x").is_some());
    let _ = decide(&mut server, json!({}));
    assert!(
        consulted_by(&site, "hook")
            .iter()
            .chain(&consulted_by(&site, "decide"))
            .all(Vec::is_empty)
    );

    site.ran("s1", &project, "cargo test");
    assert!(site.pre("s1", &project, "git push origin x").is_none());
    let _ = decide(&mut server, json!({}));
    let named = |list: &Vec<String>| {
        list.len() == 1
            && list[0].starts_with("obs:tests_passed:")
            && list[0].len() == "obs:tests_passed:".len() + 12
            && list[0]["obs:tests_passed:".len()..]
                .chars()
                .all(|c| c.is_ascii_hexdigit())
    };
    let hook = consulted_by(&site, "hook");
    let over_mcp = consulted_by(&site, "decide");
    assert!(named(hook.last().unwrap()), "{hook:?}");
    assert!(named(over_mcp.last().unwrap()), "{over_mcp:?}");
    // The hook and the server name the same observation: it is the tree that makes the entity.
    assert_eq!(hook.last(), over_mcp.last());

    // The run goes stale with the tree: the next decision is not handed it, so names nothing.
    std::fs::write(project.join("lib.rs"), "fn b() {}").unwrap();
    assert!(site.pre("s1", &project, "git push origin x").is_some());
    assert!(consulted_by(&site, "hook").last().unwrap().is_empty());
}

#[test]
fn what_the_agent_claims_never_becomes_a_consulted_entity() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    // A claim of evidence, a made-up observation name and a session the hooks never saw.
    let _ = decide(
        &mut server,
        json!({"facts": [{"fact": "has_evidence(tests_passed)", "source": "obs:tests_passed:deadbeef0000"}]}),
    );
    let mut other = site.server(&project, Some("never-seen"));
    let _ = decide(&mut other, json!({}));
    for names in consulted_by(&site, "decide") {
        assert!(names.is_empty(), "{names:?}");
    }
}

// ---- Codex: the session id arrives in each call's `_meta` ----------------------------------------
//
// Measured on Codex 0.175.0 (docs/maturity/codex-check.md): the server's environment has no session
// id, but every `tools/call` carries `params._meta["x-codex-turn-metadata"].session_id`, the same id
// the hooks receive. The harness writes `_meta`; a tool argument is still never read.

/// `decide` the way Codex calls it.
fn decide_as_codex(server: &mut Server, meta_session: Option<Value>) -> Value {
    let mut params = json!({"name": "decide", "arguments": {"actions": ["push"]}});
    if let Some(session) = meta_session {
        params["_meta"] = json!({"x-codex-turn-metadata": {"session_id": session, "turn_id": "t"}});
    }
    let reply = server.request("tools/call", params);
    assert!(reply.get("error").is_none(), "{reply}");
    serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn the_session_id_codex_puts_in_meta_ties_the_server_to_the_hooks() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, None);
    let none = decide_as_codex(&mut server, None);
    assert_eq!(none["evidence_context"]["shared"], false, "{none}");

    site.ran("c1", &project, "cargo test");
    let seen = decide_as_codex(&mut server, Some(json!("c1")));
    assert_eq!(seen["evidence_context"]["shared"], true, "{seen}");
    assert!(!blocked(&seen), "{seen}");
}

#[test]
fn a_server_keeps_the_first_session_it_is_told_and_refuses_a_second() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, None);
    site.ran("c1", &project, "cargo test");
    site.ran("c2", &project, "cargo test");
    assert!(!blocked(&decide_as_codex(&mut server, Some(json!("c1")))));
    // One server serves one session. A call naming another session does not read that session's
    // evidence, and neither does any later call.
    for session in ["c2", "c1"] {
        let body = decide_as_codex(&mut server, Some(json!(session)));
        assert_eq!(body["evidence_context"]["shared"], false, "{body}");
        assert!(
            body["evidence_context"]["session_conflict"].is_string(),
            "{body}"
        );
        assert!(blocked(&body), "{body}");
    }
}

#[test]
fn the_environments_session_id_wins_over_meta() {
    let site = site();
    let (_keep, project) = project();
    site.ran("other", &project, "cargo test");
    let mut server = site.server(&project, Some("mine"));
    let body = decide_as_codex(&mut server, Some(json!("other")));
    assert_eq!(body["evidence_context"]["shared"], true, "{body}");
    assert!(blocked(&body), "the session `mine` has no evidence: {body}");
}

#[test]
fn a_meta_session_that_is_not_a_plain_id_is_ignored() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, None);
    for bad in [
        json!("../c1"),
        json!(""),
        json!(7),
        json!(["c1"]),
        json!("a b"),
    ] {
        let body = decide_as_codex(&mut server, Some(bad.clone()));
        assert_eq!(body["evidence_context"]["shared"], false, "{bad}: {body}");
    }
    // Ignoring is not pinning: a later valid id is still accepted.
    site.ran("c1", &project, "cargo test");
    let body = decide_as_codex(&mut server, Some(json!("c1")));
    assert_eq!(body["evidence_context"]["shared"], true, "{body}");
}

#[test]
fn a_session_in_the_tool_arguments_is_still_not_read() {
    let site = site();
    let (_keep, project) = project();
    site.ran("c1", &project, "cargo test");
    let mut server = site.server(&project, None);
    let reply = server.request(
        "tools/call",
        json!({"name": "decide", "arguments": {"actions": ["push"], "session_id": "c1",
               "_meta": {"x-codex-turn-metadata": {"session_id": "c1"}}}}),
    );
    let body = reply["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(!body.contains("\"shared\":true"), "{reply}");
}

/// Every byte under the state directory, concatenated.
fn everything_under(dir: &Path) -> String {
    let mut text = String::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            text.push_str(&everything_under(&path));
        } else {
            text.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    text
}

#[test]
fn what_the_activity_log_keeps_of_a_command_is_its_kind_not_its_words() {
    let site = site();
    let (_keep, project) = project();
    // A run recorded as evidence, an edit, and commands the hook classified but did not keep as
    // evidence, each carrying something that must not be written down.
    for command in [
        "cargo test --workspace -- --token=SECRET_ARG_1",
        "cargo test --workspace --no-fail-fast",
        "API_KEY=SECRET_ENV_2 cargo test",
        "curl -H 'Authorization: Bearer SECRET_HEADER_3' https://example.invalid",
        "git commit -m 'SECRET_MESSAGE_4'",
    ] {
        site.ran("s1", &project, command);
    }
    site.hook(
        "post-tool-use",
        &json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": project,
                "tool_name": "Edit",
                "tool_input": {"file_path": "lib.rs", "new_string": "SECRET_EDIT_5"},
                "tool_response": {"output": "SECRET_OUTPUT_6"}}),
    );
    let log = everything_under(&site.state);
    assert!(log.contains("\"k\""), "nothing was recorded at all:\n{log}");
    for secret in [
        "SECRET_ARG_1",
        "SECRET_ENV_2",
        "SECRET_HEADER_3",
        "SECRET_MESSAGE_4",
        "SECRET_EDIT_5",
        "SECRET_OUTPUT_6",
    ] {
        assert!(
            !log.contains(secret),
            "{secret} reached the activity log:\n{log}"
        );
    }
}

/// What the server can say about sources is their number and their standing. Two names for one
/// document count as two: the reply says the server cannot read them, and claims nothing more.
#[test]
fn two_names_for_one_document_count_as_two_and_the_reply_says_what_was_not_checked() {
    let site = site();
    let (_keep, project) = project();
    let mut server = site.server(&project, Some("s1"));
    record_source(&mut server, "src:rfc", "RFC 1, section 2");
    assert_eq!(research_for(&mut server, None)["satisfied"], false);
    record_source(&mut server, "src:rfc-mirror", "RFC 1, section 2");
    let report = research_for(&mut server, None);
    assert_eq!(report["satisfied"], true, "{report}");
    assert!(
        report["meaning"].as_str().unwrap().contains("cannot"),
        "{report}"
    );
    // Two sources that disagree are not research done.
    knowledge(
        &mut server,
        json!({"op": "conflict", "id": "c1", "a": "src:rfc", "b": "src:rfc-mirror"}),
    );
    assert_eq!(research_for(&mut server, None)["satisfied"], false);
}

/// A documents-only edit owes what an edit to source owes, and a run that covered part of the
/// workspace clears neither (`docs/proposals/needless-questions.md` says why this was kept).
#[test]
fn an_edit_to_a_document_owes_the_whole_suite_like_a_mixed_one() {
    let site = site();
    let (_keep, _root, member) = workspace();
    let project = member.parent().unwrap().to_path_buf();
    let mut server = site.server(&project, Some("s1"));
    for files in [vec!["todo.md"], vec!["todo.md", "a/src/lib.rs"]] {
        for file in &files {
            site.hook(
                "post-tool-use",
                &json!({"hook_event_name": "PostToolUse", "session_id": "s1", "cwd": project,
                        "tool_name": "Edit", "tool_input": {"file_path": file}, "tool_response": {}}),
            );
        }
        site.ran("s1", &project, "cargo test -p a");
        assert!(
            blocked(&decide(&mut server, json!({}))),
            "{files:?}: partial run"
        );
        site.ran("s1", &project, "cargo test --workspace");
        assert!(
            !blocked(&decide(&mut server, json!({}))),
            "{files:?}: whole run"
        );
        site.edited("s1", &project);
    }
}
