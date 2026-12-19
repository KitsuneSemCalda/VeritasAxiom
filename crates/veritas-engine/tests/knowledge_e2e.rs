//! The `knowledge` tool over the real binary: the flow, persistence across restarts, refusal to
//! start on a damaged file, and hostile arguments.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use common::{Server, run_to_exit};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _manifest: tempfile::TempDir,
    store: tempfile::TempDir,
    args: Vec<OsString>,
}

fn site() -> Site {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    let store = tempfile::tempdir().unwrap();
    let args = vec![
        "--constitution".into(),
        root.into(),
        "--manifest".into(),
        manifest.into(),
        "--epistemic".into(),
        store.path().into(),
    ];
    Site {
        _manifest: manifest_dir,
        store,
        args,
    }
}

fn call(server: &mut Server, arguments: Value) -> Value {
    let out = server.tool("knowledge", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn fails(server: &mut Server, arguments: Value) -> bool {
    !server.tool("knowledge", arguments).is_ok()
}

fn build(server: &mut Server) {
    for (entity, kind) in [("e1", "evidence"), ("c1", "claim"), ("k", "conclusion")] {
        call(
            server,
            json!({"op": "declare", "entity": entity, "kind": kind}),
        );
    }
    call(
        server,
        json!({"op": "justify", "id": "j1", "conclusion": "c1", "premises": ["e1"], "rule": "reading"}),
    );
    call(
        server,
        json!({"op": "justify", "id": "j2", "conclusion": "k", "premises": ["c1"], "rule": "modus_ponens"}),
    );
}

#[test]
fn a_lost_premise_is_followed_through_and_remembered_across_a_restart() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    build(&mut server);
    assert_eq!(
        call(&mut server, json!({"op": "state", "entity": "k"}))["support"],
        "valid"
    );

    // Ask first: nothing changes.
    let step = json!({"op": "what_if", "entity": "e1", "kind": "evidence", "axis": "freshness",
        "to": "stale", "rule": "file_changed", "evidence": ["tree-1"], "justification": "the file was edited"});
    let effect = call(&mut server, step.clone());
    assert_eq!(effect["lost"], json!(["c1", "e1", "k"]));
    assert_eq!(
        call(&mut server, json!({"op": "state", "entity": "e1"}))["freshness"],
        "current"
    );

    let mut real = step;
    real["op"] = json!("step");
    let recorded = call(&mut server, real);
    assert_eq!(recorded["recorded"]["origin"], "agent_declared");
    assert_eq!(recorded["persisted"], true);
    let owed = call(&mut server, json!({"op": "owed"}));
    assert_eq!(owed["unsupported"], json!(["c1", "k"]));
    assert_eq!(owed["revalidate"], json!(["e1"]));
    let done = call(&mut server, json!({"op": "maintain"}));
    assert_eq!(done["recorded"].as_array().unwrap().len(), 2);

    let before = call(&mut server, json!({"op": "state", "entity": "k"}));
    assert_eq!(before["label"], "stale");
    assert_eq!(before["history"][0]["rule"], "truth_maintenance");
    assert_eq!(before["history"][0]["origin"], "computed");
    drop(server);

    let mut again = Server::start(EXE, &site.args);
    assert_eq!(
        call(&mut again, json!({"op": "state", "entity": "k"})),
        before
    );
    assert_eq!(
        call(&mut again, json!({"op": "owed"}))["revalidate"],
        json!(["c1", "e1", "k"])
    );
}

#[test]
fn the_agent_reaches_supported_and_never_verified() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    call(
        &mut server,
        json!({"op": "declare", "entity": "e", "kind": "evidence"}),
    );
    let step = |to: &str| {
        json!({"op": "step", "entity": "c1", "kind": "claim", "axis": "verification",
        "to": to, "rule": "r", "evidence": ["e"], "justification": "j",
        // Whatever the payload says, the server decides the origin.
        "origin": "human", "authority": "the owner"})
    };
    call(&mut server, step("unverified"));
    let supported = call(&mut server, step("supported"));
    assert_eq!(supported["recorded"]["origin"], "agent_declared");
    assert!(supported["recorded"]["authority"].is_null());
    assert!(fails(&mut server, step("verified")));
    assert_eq!(
        call(&mut server, json!({"op": "state", "entity": "c1"}))["verification"],
        "supported"
    );
    // Nothing for an unknown entity: unknown, not false.
    let unknown = call(&mut server, json!({"op": "state", "entity": "nobody"}));
    assert_eq!(unknown["support"], "unknown");
    assert_eq!(unknown["known"], false);
}

#[test]
fn a_damaged_or_forged_file_stops_the_server() {
    let site = site();
    {
        let mut server = Server::start(EXE, &site.args);
        build(&mut server);
        call(
            &mut server,
            json!({"op": "step", "entity": "c1", "kind": "claim", "axis": "verification",
            "to": "unverified", "rule": "r", "evidence": [], "justification": "first look"}),
        );
    }
    let file = site.store.path().join("epistemic.jsonl");
    let good = std::fs::read_to_string(&file).unwrap();
    for (label, bad) in [
        (
            "edited justification",
            good.replace("first look", "trust me"),
        ),
        ("garbage", format!("{good}not json\n")),
        (
            "a step skipped",
            good.replace("\"to\":\"unverified\"", "\"to\":\"verified\""),
        ),
    ] {
        std::fs::write(&file, &bad).unwrap();
        let (code, _out, err) = run_to_exit(EXE, &site.args);
        assert_eq!(code, Some(1), "{label}");
        assert!(err.contains("epistemic state"), "{label}: {err}");
    }
    std::fs::write(&file, &good).unwrap();
    assert!(Server::start(EXE, &site.args).alive());
}

#[test]
fn hostile_arguments_get_errors_and_leave_the_server_up() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    for bad in [
        json!({"op": "nope"}),
        json!({"op": ""}),
        json!({"op": "state"}),
        json!({"op": "step"}),
        json!({"op": "declare", "entity": "x", "kind": "fruit"}),
        json!({"op": "declare", "entity": "x\n", "kind": "claim"}),
        json!({"op": "declare", "entity": "", "kind": "claim"}),
        json!({"op": "declare", "entity": "x", "kind": "claim), a("}),
        json!({"op": "justify", "id": "j", "conclusion": "ghost", "premises": ["ghost2"], "rule": "r"}),
        json!({"op": "justify", "id": "j", "conclusion": "a", "premises": [], "rule": "r"}),
        json!({"op": "conflict", "id": "c", "a": "same", "b": "same"}),
        json!({"op": "step", "entity": "x", "kind": "claim", "axis": "verification), q(", "to": "supported",
               "rule": "r", "evidence": ["e"], "justification": "j"}),
    ] {
        assert!(fails(&mut server, bad.clone()), "{bad}");
    }
    assert!(server.alive());
    // Nothing from the failed calls reached the file.
    assert!(!site.store.path().join("epistemic.jsonl").exists());
    let _ = server.exit(Duration::from_millis(10));
}

#[test]
fn without_a_directory_the_state_lives_only_for_the_session() {
    let site = site();
    let mut args = site.args.clone();
    args.truncate(4);
    let mut server = Server::start(EXE, &args);
    let out = call(
        &mut server,
        json!({"op": "declare", "entity": "x", "kind": "claim"}),
    );
    assert_eq!(out["persisted"], false);
}

/// Two servers on one store would interleave appends and break the chain for both: the second one
/// refuses, and starts again once the first is gone.
#[test]
fn a_second_server_on_the_same_store_is_refused() {
    let site = site();
    let first = Server::start(EXE, &site.args);
    let (code, _out, err) = run_to_exit(EXE, &site.args);
    assert_eq!(code, Some(1));
    assert!(err.contains("in use by another veritas-engine"), "{err}");
    drop(first);
    assert!(Server::start(EXE, &site.args).alive());
}

fn attest(site: &Site, request: Value) -> (Option<i32>, String, String) {
    let mut args = site.args.clone();
    args.push("--attest".into());
    let mut child = std::process::Command::new(EXE)
        .env_remove("XDG_STATE_HOME")
        .env_remove("HOME")
        .env_remove("LOCALAPPDATA")
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        request.to_string().as_bytes(),
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The one way to a trusted origin: the operator, on the command line, naming who answers for it.
#[test]
fn the_operator_can_verify_what_the_agent_cannot() {
    let site = site();
    {
        let mut server = Server::start(EXE, &site.args);
        call(
            &mut server,
            json!({"op": "declare", "entity": "e", "kind": "evidence"}),
        );
        for to in ["unverified", "supported"] {
            call(
                &mut server,
                json!({"op": "step", "entity": "c1", "kind": "claim", "axis": "verification",
                "to": to, "rule": "r", "evidence": ["e"], "justification": "j"}),
            );
        }
        // While the server runs, the store is locked: the operator stops it first.
        let (code, _, err) = attest(&site, json!({}));
        assert_ne!(code, Some(0), "{err}");
    }
    let verify = |origin: &str, authority: Value| {
        json!({"entity": "c1", "kind": "claim", "axis": "verification",
        "to": "verified", "rule": "audit", "evidence": ["e"], "origin": origin, "authority": authority,
        "justification": "reproduced the run"})
    };
    for (label, request) in [
        ("no authority", verify("human", Value::Null)),
        ("blank authority", verify("human", json!("  "))),
        ("the agent's word", verify("agent_declared", json!("me"))),
        ("not a request", json!({"entity": 3})),
    ] {
        let (code, _, err) = attest(&site, request);
        assert_ne!(code, Some(0), "{label}: {err}");
    }
    let (code, out, err) = attest(&site, verify("human", json!("arthur")));
    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.contains("\"origin\":\"human\"") && out.contains("\"authority\":\"arthur\""),
        "{out}"
    );

    let mut server = Server::start(EXE, &site.args);
    let state = call(&mut server, json!({"op": "state", "entity": "c1"}));
    assert_eq!(state["label"], "verified");
    assert_eq!(state["history"][2]["origin"], "human");
}
