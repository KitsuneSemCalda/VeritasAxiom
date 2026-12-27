//! The activity log with the real binaries: every crate is in it, nothing private is, and it can
//! break in any way without changing an answer. Then the way back, in the Observatory: from an event
//! to the decision it belongs to and what that decision rested on.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::Server;
use serde_json::{Value, json};
use veritas_engine::explanation;
use veritas_engine::observatory::Observatory;
use veritas_infer::Limits;
use veritas_knowledge::activity::{self, Component};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");
const SECRET: &str = "hunter2-S3CRET-token";
const SESSION: &str = "session-0123456789-abcdef";

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Rig {
    root: tempfile::TempDir,
    log: PathBuf,
    state: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["log", "state", "library", "project", "skills/reviewer"] {
            std::fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        std::fs::write(
            root.path().join("skills/reviewer/SKILL.md"),
            "---\nname: reviewer\ndescription: reads a change\n---\nbody\n",
        )
        .unwrap();
        std::fs::write(
            root.path().join("manifest"),
            veritas_constitution::generate_manifest(&constitution()).unwrap(),
        )
        .unwrap();
        Self {
            log: root.path().join("log"),
            state: root.path().join("state"),
            root,
        }
    }

    fn base(&self, log: &Path) -> Vec<OsString> {
        vec![
            "--constitution".into(),
            constitution().into(),
            "--manifest".into(),
            self.root.path().join("manifest").into(),
            "--state".into(),
            self.state.clone().into(),
            "--log".into(),
            log.into(),
        ]
    }

    fn hook_to(&self, log: &Path, event: &str, payload: &str) -> (Option<i32>, String, String) {
        let mut child = Command::new(EXE)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .args(self.base(log))
            .args(["--hook", event])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(payload.as_bytes());
        let out = child.wait_with_output().unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    fn payload(&self, command: &str, call: Option<&str>) -> String {
        let mut p = json!({"session_id": SESSION, "cwd": self.root.path().join("project"),
            "tool_name": "Bash", "tool_input": {"command": command},
            "tool_response": {"stdout": SECRET}, "prompt": format!("delete {SECRET}")});
        if let Some(call) = call {
            p["tool_use_id"] = json!(call);
        }
        p.to_string()
    }

    fn hook(&self, event: &str, command: &str, call: Option<&str>) {
        let (code, _, stderr) = self.hook_to(&self.log, event, &self.payload(command, call));
        assert_eq!(code, Some(0));
        assert_eq!(stderr, "");
    }

    fn observe<T>(&self, log: bool, look: impl FnOnce(&dyn Fn(&str) -> Value) -> T) -> T {
        let loaded = veritas_constitution::Constitution::load(
            &constitution(),
            &self.root.path().join("manifest"),
        )
        .unwrap();
        let model = veritas_engine::build_model(&loaded, Limits::default()).unwrap();
        let page = Observatory {
            model: &model,
            version: veritas_engine::constitution_version(&loaded),
            state: Some(self.state.clone()),
            epistemic: None,
            log: log.then(|| self.log.clone()),
            skills: Some(self.root.path().join("skills")),
            library: Some(self.root.path().join("library")),
        };
        look(&|path| {
            let head = format!("GET /t/k/api/{path} HTTP/1.1\r\nHost: localhost:1\r\n\r\n");
            let reply = page.answer(&head, "k", 1);
            assert_eq!(reply.status, 200, "{path}");
            serde_json::from_slice(&reply.body).unwrap()
        })
    }
}

fn learn_args() -> Value {
    let item = |id: &str, atom: &str| json!({"id": id, "atom": atom, "source": SECRET});
    let dataset = json!({
        "background": ["parent(a, b)", "parent(b, c)", "parent(c, d)"],
        "positives": [item("p1", "grandparent(a, c)"), item("p2", "grandparent(b, d)")],
        "negatives": [item("n1", "grandparent(a, b)")],
    });
    json!({"op": "learn", "dataset": dataset.to_string(), "bias": json!({"target": {"pred": "grandparent", "arity": 2},
        "body": [{"pred": "parent", "arity": 2}], "holdout_one_in": 0}).to_string()})
}

/// Every string an agent, a person or the machine could put in, in every position there is.
fn busy(rig: &Rig) {
    let mut args = rig.base(&rig.log);
    args.extend(["--library".into(), rig.root.path().join("library").into()]);
    let mut server = Server::start(EXE, &args);
    let calls = [
        (
            "decide",
            json!({"text": format!("drop {SECRET}"), "actions": ["push"],
            "facts": [{"fact": "has_evidence(tests_passed)", "source": SECRET}],
            "measurements": [{"name": "business_day", "function": "date.is_business_day", "args": ["2026-12-23"]}]}),
        ),
        ("decide", json!({"actions": [SECRET]})),
        ("infer", json!({"query": format!("nothing(\"{SECRET}\")")})),
        ("infer_explain", json!({"fact": "action_risk(push, high)"})),
        ("route", json!({"text": format!("review {SECRET}")})),
        (
            "calc",
            json!({"function": "decimal.add", "args": ["1", "2"]}),
        ),
        ("calc", json!({"function": SECRET, "args": [SECRET]})),
        ("constitution_get", json!({"path": SECRET})),
        (
            "library_write",
            json!({"name": "a-note", "title": SECRET, "kind": "note", "body": SECRET}),
        ),
        ("library_query", json!({"query": SECRET})),
        ("skill_get", json!({"name": SECRET.to_lowercase()})),
        (
            "knowledge",
            json!({"op": "declare", "entity": SECRET, "kind": "claim"}),
        ),
        ("knowledge", learn_args()),
    ];
    for (tool, arguments) in calls {
        let _ = server.tool(tool, arguments);
    }
    drop(server);
    for event in [
        "pre-tool-use",
        "post-tool-use",
        "user-prompt-submit",
        "stop",
    ] {
        rig.hook(
            event,
            &format!("TOKEN={SECRET} git push https://u:{SECRET}@h/r"),
            Some("toolu_1"),
        );
        let broken = rig.hook_to(&rig.log, event, SECRET);
        assert_eq!(broken.0, Some(0), "{broken:?}");
    }
}

#[test]
fn every_crate_is_logged_and_nothing_anybody_said_is() {
    let rig = Rig::new();
    busy(&rig);
    let read = activity::read(&rig.log).unwrap();
    assert_eq!(read.skipped, 0);
    let seen: BTreeSet<_> = read.events.iter().map(|e| e.component).collect();
    assert_eq!(
        seen,
        Component::ALL.into_iter().collect(),
        "missing {:?}",
        read.missing
    );
    // The refusals and failures are there too: a log of successes would hide them.
    assert!(
        read.events
            .iter()
            .any(|e| e.outcome == activity::Outcome::Refused)
    );

    let root = rig.root.path().to_string_lossy().into_owned();
    for dir in [&rig.log, &rig.state] {
        for file in std::fs::read_dir(dir).unwrap().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            // The session's evidence file is checked where it is written (SC-14).
            if dir == &rig.state && name != "explanations.jsonl" {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
            for private in [
                SECRET,
                SESSION,
                "toolu_1",
                root.as_str(),
                "2026-12-23",
                "a-note",
            ] {
                assert!(!text.contains(private), "{private} is in {name}: {text}");
            }
        }
    }
    assert!(!explanation::read(&rig.state, 100).is_empty());
}

#[test]
fn the_standalone_knowledge_server_writes_the_same_log() {
    let rig = Rig::new();
    // `veritas-knowledge` has its own binary, which this package cannot name; its library is the
    // same code the engine serves.
    let loaded = veritas_constitution::Constitution::load(
        &constitution(),
        &rig.root.path().join("manifest"),
    )
    .unwrap();
    let server = veritas_knowledge::KnowledgeServer::new(loaded)
        .with_log(Some(activity::Log::new(rig.log.clone())));
    assert!(
        server
            .constitution_get_now(serde_json::from_value(json!({})).unwrap())
            .is_ok()
    );
    assert!(
        server
            .skill_get_now(serde_json::from_value(json!({"name": "x"})).unwrap())
            .is_err()
    );
    let events = activity::read(&rig.log).unwrap().events;
    assert_eq!(events.len(), 2);
    assert!(
        events
            .iter()
            .all(|e| e.component == Component::VeritasKnowledge)
    );
    assert_ne!(events[0].id, events[1].id);
}

#[test]
fn a_log_that_cannot_be_written_changes_no_answer_and_no_exit_code() {
    let rig = Rig::new();
    let file = rig.root.path().join("a-file");
    std::fs::write(&file, "x").unwrap();
    let busy = rig.root.path().join("busy");
    std::fs::create_dir(&busy).unwrap();
    let lock = std::fs::File::create(busy.join("activity.lock")).unwrap();
    lock.lock().unwrap();
    #[allow(unused_mut)]
    let mut broken = vec![rig.root.path().join("missing"), file, busy];
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let open = rig.root.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        let link = rig.root.path().join("link");
        std::os::unix::fs::symlink(&rig.log, &link).unwrap();
        broken.extend([open, link]);
    }
    for command in ["ls", "git push --force origin main", "mystery --x"] {
        let payload = rig.payload(command, None);
        let good = rig.hook_to(&rig.log, "pre-tool-use", &payload);
        assert_eq!(good.2, "", "{command}");
        for log in &broken {
            let got = rig.hook_to(log, "pre-tool-use", &payload);
            assert_eq!(
                (got.0, &got.1),
                (good.0, &good.1),
                "{command} with {}",
                log.display()
            );
            assert!(
                got.2.contains("activity not logged"),
                "{}: {}",
                log.display(),
                got.2
            );
            // The message is for the operator's terminal, and it names nothing.
            assert!(
                !got.2.contains(&*rig.root.path().to_string_lossy()),
                "{}",
                got.2
            );
        }
    }
    assert!(!rig.root.path().join("missing").exists());

    // The same over MCP, where stdout is the protocol.
    let ask = |log: &Path| {
        let mut server = Server::start(EXE, &rig.base(log));
        server
            .tool("decide", json!({"actions": ["push"]}))
            .text()
            .to_owned()
    };
    assert_eq!(ask(&rig.log), ask(&broken[0]));
}

#[test]
fn from_an_event_to_the_decision_its_reasons_and_what_ran() {
    let rig = Rig::new();
    rig.hook("pre-tool-use", "git status", Some("toolu_1"));
    rig.hook("post-tool-use", "git status", Some("toolu_1"));
    rig.hook(
        "pre-tool-use",
        "git push --force origin main",
        Some("toolu_2"),
    );

    rig.observe(true, |get| {
        let all = get("timeline");
        assert_eq!(all["log_error"], Value::Null);
        let rows = all["rows"].as_array().unwrap();
        let event = rows
            .iter()
            .find(|r| r["source"] == "log" && r["operation"] == "verify" && r["risk"] == "critical")
            .unwrap_or_else(|| panic!("{all}"));
        let id = event["decision"].as_str().unwrap();

        let d = get(&format!("decision?id={id}"));
        assert_eq!(d["entry"]["decision"], "ask_human");
        assert_eq!(d["risk"], "critical");
        assert_eq!(d["same_constitution_as_today"], true);
        assert_eq!(d["after"]["found"], false);
        assert!(d["human_answer"].as_str().unwrap().starts_with("unknown"));
        let why = &d["explanation"];
        assert_eq!(why["outcome"], "ask_human");
        assert!(!why["rules"].as_array().unwrap().is_empty(), "{why}");
        // The proof is a graph whose root is the decision and whose premises are in it.
        let nodes = why["proof"].as_array().unwrap();
        let root = usize::try_from(why["root"].as_u64().unwrap()).unwrap();
        assert_eq!(nodes[root]["pred"], "overall");
        assert!(
            nodes
                .iter()
                .flat_map(|n| n["premises"].as_array().unwrap())
                .all(|p| (p.as_u64().unwrap() as usize) < nodes.len())
        );
        // An absence the checker could not confirm makes the proof conditional, and it says so.
        let conditional = !why["assumed_absent"].as_array().unwrap().is_empty();
        assert_eq!(
            d["proof"].as_str().unwrap().starts_with("conditional"),
            conditional
        );
        assert!(d["events"].as_array().unwrap().len() >= 4, "{d}");

        // The one that ran, both ways.
        let ran = rows
            .iter()
            .find(|r| r["operation"] == "hook_post_tool_use")
            .unwrap();
        let d = get(&format!(
            "decision?id={}",
            ran["decision"].as_str().unwrap()
        ));
        assert_eq!(d["after"]["found"], true, "{d}");
        assert_eq!(d["entry"]["commands"], json!(["git status"]));
    });

    // Without the log, the decision and its reasons are still there and the gap has a name.
    rig.observe(false, |get| {
        let all = get("timeline");
        assert!(all["log_error"].as_str().unwrap().contains("--log"));
        assert_eq!(all["total"], 2);
        assert!(get("health")["error"].is_string());
    });
}

#[test]
fn a_decision_older_than_explanations_says_so_and_nothing_is_rebuilt() {
    let rig = Rig::new();
    rig.hook("pre-tool-use", "git push", None);
    std::fs::remove_file(rig.state.join("explanations.jsonl")).unwrap();
    rig.observe(true, |get| {
        let rows = get("timeline?operation=decision_hook");
        assert_eq!(rows["rows"][0]["risk"], "unrecorded");
        let d = get(&format!(
            "decision?id={}",
            rows["rows"][0]["decision"].as_str().unwrap()
        ));
        assert_eq!(d["explanation"], Value::Null);
        assert!(
            d["explanation_missing"]
                .as_str()
                .unwrap()
                .contains("not rebuilt")
        );
    });
}

#[test]
fn pages_do_not_shift_or_repeat_while_lines_are_added_and_filters_hold() {
    let rig = Rig::new();
    for _ in 0..4 {
        rig.hook("pre-tool-use", "ls", None);
    }
    rig.observe(true, |get| {
        let first = get("timeline?limit=7");
        let until = &first["until"];
        let total = first["total"].as_u64().unwrap();
        // Something happens after the first page was read.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        rig.hook("pre-tool-use", "git push", None);
        assert!(get("timeline")["total"].as_u64().unwrap() > total);
        let mut rows = first["rows"].as_array().unwrap().clone();
        let mut next = first["next"].as_u64();
        while let Some(offset) = next {
            let page = get(&format!("timeline?limit=7&until={until}&offset={offset}"));
            assert_eq!(page["total"].as_u64().unwrap(), total);
            rows.extend(page["rows"].as_array().unwrap().clone());
            next = page["next"].as_u64();
        }
        assert_eq!(rows.len() as u64, total);
        let distinct: BTreeSet<String> = rows.iter().map(ToString::to_string).collect();
        assert_eq!(distinct.len(), rows.len());

        for (name, value) in [
            ("crate", "veritas-proof"),
            ("outcome", "allow"),
            ("risk", "high"),
        ] {
            let got = get(&format!("timeline?{name}={value}"));
            let rows = got["rows"].as_array().unwrap();
            assert!(!rows.is_empty(), "{name}");
            assert!(rows.iter().all(|r| r[name] == value), "{got}");
        }
        assert_eq!(
            get("timeline?crate=veritas-proof&outcome=allow")["total"],
            0
        );
    });
}

#[test]
fn hostile_log_lines_and_links_are_counted_and_not_shown() {
    let rig = Rig::new();
    rig.hook("pre-tool-use", "ls", None);
    let path = rig.log.join("veritas-engine.jsonl");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("{\"at\":1,\"crate\":\"<img src=x onerror=alert(1)>\"}\n\u{0}\nnot json\n");
    std::fs::write(&path, text).unwrap();
    // A link where a crate's log should be is one more line skipped; only Unix makes one here.
    #[cfg(unix)]
    {
        let private = rig.root.path().join("private.jsonl");
        std::fs::write(&private, SECRET).unwrap();
        std::os::unix::fs::symlink(&private, rig.log.join("veritas-learn.jsonl")).unwrap();
    }
    let skipped = if cfg!(unix) { 4 } else { 3 };
    std::fs::write(rig.log.join("other.jsonl"), SECRET).unwrap();
    rig.observe(true, |get| {
        for path in ["timeline", "health", "inventory"] {
            let text = get(path).to_string();
            assert!(
                !text.contains("onerror") && !text.contains(SECRET),
                "{text}"
            );
        }
        assert_eq!(get("timeline")["log_lines_skipped"], skipped);
    });
}

#[test]
fn the_inventory_finds_what_there_is_and_names_what_it_cannot_see() {
    let rig = Rig::new();
    rig.hook("pre-tool-use", "git push", None);
    rig.observe(true, |get| {
        let kinds = |q: &str| -> Vec<String> {
            get(q)["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(kinds("inventory?kind=crate").len(), 10);
        assert_eq!(kinds("inventory?kind=skill&q=READS+change"), ["reviewer"]);
        // A rule in a recorded proof counts the decision that used it.
        let rules = get("inventory?kind=rule&limit=500");
        assert!(
            rules["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["decisions"] == 1),
            "{rules}"
        );
        let all = get("inventory");
        assert!(all["unavailable"]["ledger"].is_string(), "{all}");
        assert_eq!(all["unavailable"]["library"], Value::Null);
    });
    // Looking created nothing in the library.
    assert_eq!(
        std::fs::read_dir(rig.root.path().join("library"))
            .unwrap()
            .count(),
        0
    );
}
