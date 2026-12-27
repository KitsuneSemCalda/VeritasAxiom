//! The record of decisions: what the hook and `decide` keep for the operator to read, and what
//! they must never keep.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use common::Server;
use serde_json::{Value, json};
use veritas_constitution::generate_manifest;
use veritas_engine::decisions::{self, Entry};

const SECRET: &str = "hunter2-S3CRET-token";
const SESSION: &str = "session-0123456789-abcdef";

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Rig {
    _dir: tempfile::TempDir,
    manifest: PathBuf,
    state: PathBuf,
    cwd: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        let cwd = dir.path().join("project");
        std::fs::create_dir_all(&cwd).unwrap();
        Self {
            cwd: cwd.canonicalize().unwrap(),
            state: dir.path().join("state"),
            manifest,
            _dir: dir,
        }
    }

    fn engine(&self, extra: &[&str], stdin: &str) -> (i32, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_veritas-engine"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.cwd)
            .arg("--constitution")
            .arg(constitution())
            .arg("--manifest")
            .arg(&self.manifest)
            .arg("--state")
            .arg(&self.state)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
        )
    }

    fn call(&self, tool: &str, input: &Value) -> String {
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": SESSION,
            "cwd": self.cwd, "tool_name": tool, "tool_input": input});
        let (code, out) = self.engine(&["--hook", "pre-tool-use"], &payload.to_string());
        assert_eq!(code, 0);
        out
    }

    fn bash(&self, command: &str) -> String {
        self.call("Bash", &json!({"command": command}))
    }

    fn log(&self) -> Vec<Entry> {
        decisions::read(&self.state, 10_000)
    }

    fn raw(&self) -> String {
        // What was decided and why, which are kept under the same promise.
        ["decisions.jsonl", "explanations.jsonl"]
            .iter()
            .map(|file| std::fs::read_to_string(self.state.join(file)).unwrap_or_default())
            .collect()
    }
}

#[test]
fn every_decision_is_kept_the_silent_ones_too_and_with_the_rule_that_decided() {
    let rig = Rig::new();
    assert!(rig.bash("ls").trim().is_empty(), "ls passes in silence");
    assert!(!rig.bash("git push --force origin main").trim().is_empty());
    rig.bash("mystery --x");
    rig.call("Read", &json!({"file_path": "/etc/hostname"}));
    let log = rig.log();
    assert_eq!(log.len(), 4, "{log:#?}");

    assert_eq!(
        (log[0].decision.as_str(), log[0].tool.as_str()),
        ("allow", "Bash")
    );
    assert_eq!(log[0].commands, ["ls"]);
    assert_eq!(log[0].source, "hook");

    let push = &log[1];
    assert_eq!(push.decision, "ask_human");
    assert!(push.commands.contains(&"git push".to_owned()), "{push:?}");
    assert!(push.actions.contains(&"force_push".to_owned()), "{push:?}");
    assert!(
        push.per_action
            .contains(&("force_push".to_owned(), "ask_human".to_owned())),
        "{push:?}"
    );
    assert!(
        push.owed
            .iter()
            .any(|(check, action)| check == "tests_passed" && action == "push"),
        "{push:?}"
    );

    assert_eq!(log[2].commands, ["mystery --x"]);
    assert_eq!(log[3].tool, "Read");
}

#[test]
fn no_argument_value_path_or_session_id_reaches_the_file() {
    let rig = Rig::new();
    rig.bash(&format!("mystery --token={SECRET} deploy {SECRET}"));
    rig.bash(&format!(
        "curl -H 'Authorization: {SECRET}' http://example.com/{SECRET}"
    ));
    rig.bash(&format!("echo {SECRET} > /home/someone/{SECRET}.txt"));
    rig.call("Edit", &json!({"file_path": format!("/home/someone/{SECRET}"), "old_string": SECRET, "new_string": SECRET}));
    let raw = rig.raw();
    assert!(!raw.is_empty());
    for needle in [
        SECRET,
        "someone",
        "example.com",
        "Authorization",
        SESSION,
        rig.cwd.to_str().unwrap(),
    ] {
        assert!(
            !raw.contains(needle),
            "{needle} reached decisions.jsonl:\n{raw}"
        );
    }
    // Two calls of one session carry the same tag, which is not the id.
    let log = rig.log();
    assert!(
        log.iter()
            .all(|e| e.session == decisions::session_tag(Some(SESSION)))
    );
    assert_eq!(log[0].session.len(), 8);
}

#[test]
fn explain_records_nothing_and_a_failed_write_does_not_change_the_answer() {
    let rig = Rig::new();
    let (code, _) = rig.engine(&["--explain", "git push origin main"], "");
    assert_eq!(code, 0);
    assert!(rig.log().is_empty(), "--explain wrote to the record");

    let with = rig.bash("git push origin main");
    // The state directory is now a file: nothing can be written there, and the hook still asks.
    std::fs::remove_dir_all(&rig.state).unwrap();
    std::fs::write(&rig.state, "not a directory").unwrap();
    let without = rig.bash("git push origin main");
    let decision = |text: &str| -> String {
        let v: Value = serde_json::from_str(text).unwrap();
        v["hookSpecificOutput"]["permissionDecision"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(decision(&with), decision(&without));
}

#[test]
fn what_decide_is_asked_is_kept_without_the_text() {
    let rig = Rig::new();
    let args: Vec<OsString> = vec![
        "--constitution".into(),
        constitution().into(),
        "--manifest".into(),
        rig.manifest.clone().into(),
        "--state".into(),
        rig.state.clone().into(),
    ];
    let mut server = Server::start(env!("CARGO_BIN_EXE_veritas-engine"), &args);
    let out = server.tool(
        "decide",
        json!({"text": format!("please deploy with {SECRET}"), "actions": ["deploy"]}),
    );
    assert!(out.is_ok(), "{out:?}");
    drop(server);
    let log = rig.log();
    assert_eq!(log.len(), 1, "{log:#?}");
    assert_eq!(
        (log[0].source.as_str(), log[0].tool.as_str()),
        ("decide", "decide")
    );
    assert_eq!(log[0].actions, ["deploy"]);
    assert!(
        !rig.raw().contains(SECRET),
        "the text of the request was kept"
    );
}

#[test]
fn the_record_is_bounded_and_keeps_the_newest() {
    let dir = tempfile::tempdir().unwrap();
    let entry = |n: usize| Entry {
        at: n as u64,
        source: "hook".into(),
        session: "-".into(),
        tool: "Bash".into(),
        commands: vec![format!("c{n}")],
        actions: vec![],
        decision: "allow".into(),
        per_action: vec![],
        owed: vec![],
        consulted: vec![],
        cid: None,
        rid: None,
        unlisted: vec![],
    };
    for n in 0..16_000 {
        decisions::record(dir.path(), &entry(n)).unwrap();
    }
    let file = dir.path().join("decisions.jsonl");
    let size = std::fs::metadata(&file).unwrap().len();
    assert!((512 * 1024..=2 * 1024 * 1024).contains(&size), "{size}");
    let all = decisions::read(dir.path(), 100_000);
    assert_eq!(all.last().unwrap().commands, ["c15999"]);
    // Compaction cut at a line, never in the middle of one.
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), all.len());
    assert_eq!(decisions::read(dir.path(), 3).len(), 3);
}

#[test]
fn a_damaged_file_reads_as_far_as_it_can_and_an_oversize_one_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let good = serde_json::to_string(&Entry {
        at: 1,
        source: "hook".into(),
        session: "-".into(),
        tool: "Bash".into(),
        commands: vec![],
        actions: vec![],
        decision: "allow".into(),
        per_action: vec![],
        owed: vec![],
        consulted: vec![],
        cid: None,
        rid: None,
        unlisted: vec![],
    })
    .unwrap();
    let file = dir.path().join("decisions.jsonl");
    std::fs::write(&file, format!("{{ broken\n{good}\n\u{0}\u{0}\n{good}\n")).unwrap();
    assert_eq!(decisions::read(dir.path(), 100).len(), 2);
    std::fs::write(&file, "x".repeat(9 * 1024 * 1024)).unwrap();
    assert!(decisions::read(dir.path(), 100).is_empty());
}

#[test]
fn a_hostile_value_in_a_decision_cannot_make_a_long_or_multiline_entry() {
    let long = "a".repeat(10_000);
    let body = json!({"decision": format!("x\n{long}"), "per_action": [{"action": "a\nb", "outcome": ["o\r\n"]}]});
    let entry = Entry::from_decision(
        "hook",
        None,
        &format!("T\n{long}"),
        std::slice::from_ref(&long),
        std::slice::from_ref(&long),
        &[
            long.clone(),
            "obs:tests_passed:abc\nx".to_owned(),
            "obs:ok:1".to_owned(),
        ],
        &body,
    );
    assert_eq!(
        entry.consulted,
        ["obs:ok:1"],
        "only entity-shaped names are kept"
    );
    let many: Vec<String> = (0..500).map(|n| format!("obs:c{n}:aaaaaaaaaaaa")).collect();
    let capped = Entry::from_decision("hook", None, "T", &[], &[], &many, &body);
    assert!(capped.consulted.len() <= 24, "{}", capped.consulted.len());
    let line = serde_json::to_string(&entry).unwrap();
    assert!(!line.contains('\n') && line.len() < 2000, "{}", line.len());
    assert!(entry.decision.len() <= 160 && !entry.decision.contains('\n'));
}
