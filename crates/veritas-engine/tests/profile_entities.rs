//! Program profiles in the epistemic ledger: what the server saw is verified, what the program
//! says about itself is not, and a changed file makes both stale. Nothing here decides anything.

#![cfg(unix)]

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::Server;
use serde_json::{Value, json};
use veritas_engine::capability::{Registry, file_digest, parse_help};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");
const HELP: &str = "usage: demo <command>\n\nCommands:\n  build  compile\n  remove  delete\n\nOptions:\n  --force  anyway\n";

struct Site {
    _manifest: tempfile::TempDir,
    root: tempfile::TempDir,
    args: Vec<OsString>,
    bin: PathBuf,
    state: PathBuf,
    ledger: PathBuf,
}

fn site() -> Site {
    let constitution = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&constitution).unwrap(),
    )
    .unwrap();
    let root = tempfile::tempdir().unwrap();
    let (bin, state, ledger) = (
        root.path().join("bin"),
        root.path().join("state"),
        root.path().join("ledger"),
    );
    for d in [&bin, &state, &ledger] {
        std::fs::create_dir_all(d).unwrap();
    }
    let args = vec![
        "--constitution".into(),
        constitution.into(),
        "--manifest".into(),
        manifest.into(),
        "--state".into(),
        state.clone().into(),
        "--epistemic".into(),
        ledger.clone().into(),
    ];
    Site {
        _manifest: manifest_dir,
        root,
        args,
        bin,
        state,
        ledger,
    }
}

impl Site {
    fn program(&self, name: &str, body: &str) -> PathBuf {
        let path = self.bin.join(name);
        std::fs::write(&path, format!("#!/bin/bash\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Store a profile of `program` as `--inspect` would have, from `help`.
    fn profile(&self, program: &Path, help: &str) -> String {
        let name = program.file_name().unwrap().to_str().unwrap();
        let digest = file_digest(program).unwrap();
        let profile = parse_help(name, program, &digest, "--help", help).unwrap();
        Registry::open(&self.state).unwrap().put(profile).unwrap();
        format!("prof:{name}:{}", &digest[..12])
    }

    fn server(&self) -> Server {
        let path = self.bin.to_str().unwrap().to_owned();
        Server::start_in(EXE, &self.args, Some(self.root.path()), &[("PATH", &path)])
    }
}

fn call(server: &mut Server, arguments: Value) -> Value {
    let out = server.tool("knowledge", arguments);
    assert!(out.is_ok(), "{}", out.text());
    out.json()
}

fn axes(server: &mut Server, entity: &str) -> (String, String, String) {
    let s = call(server, json!({"op": "state", "entity": entity}));
    let get = |k: &str| s[k].as_str().unwrap_or("?").to_owned();
    (get("verification"), get("freshness"), get("label"))
}

#[test]
fn what_was_read_is_verified_and_what_it_claims_is_not() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    let evidence = site.profile(&demo, HELP);
    let mut server = site.server();
    let done = call(&mut server, json!({"op": "profiles"}));
    assert_eq!(done["recorded"], json!([evidence]), "{done}");
    assert_eq!(done["persisted"], true);

    let (v, f, _) = axes(&mut server, &evidence);
    assert_eq!((v.as_str(), f.as_str()), ("verified", "current"));
    let seen = call(&mut server, json!({"op": "state", "entity": evidence}));
    assert_eq!(seen["history"][0]["origin"], "observed", "{seen}");

    let (v, f, _) = axes(&mut server, "cap:demo");
    assert_eq!(
        (v.as_str(), f.as_str()),
        ("supported", "current"),
        "the behavior was never checked"
    );
    // Doing it again records nothing new and moves nothing.
    let again = call(&mut server, json!({"op": "profiles"}));
    assert_eq!(again["recorded"], json!([]), "{again}");
    assert_eq!(axes(&mut server, "cap:demo").0, "supported");
}

#[test]
fn nobody_can_take_the_claim_to_verified_by_saying_so() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    let evidence = site.profile(&demo, HELP);
    let mut server = site.server();
    call(&mut server, json!({"op": "profiles"}));
    let out = server.tool(
        "knowledge",
        json!({"op": "step", "entity": "cap:demo", "kind": "claim", "axis": "verification",
            "to": "verified", "rule": "sandboxed_help", "evidence": [evidence],
            "justification": "the help says so"}),
    );
    assert!(!out.is_ok(), "an agent verified the claim: {}", out.text());
    assert_eq!(axes(&mut server, "cap:demo").0, "supported");
}

#[test]
fn an_agent_cannot_declare_the_servers_names() {
    let site = site();
    let mut server = site.server();
    for (entity, kind) in [
        ("prof:demo:000000000000", "evidence"),
        ("cap:demo", "claim"),
    ] {
        let out = server.tool(
            "knowledge",
            json!({"op": "declare", "entity": entity, "kind": kind}),
        );
        assert!(!out.is_ok(), "{entity} was declared by an agent");
        assert!(format!("{out:?}").contains("`prof:`"), "{out:?}");
    }
}

#[test]
fn a_changed_file_makes_the_evidence_and_the_claim_stale_and_a_new_profile_renews_them() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    let old = site.profile(&demo, HELP);
    let mut server = site.server();
    call(&mut server, json!({"op": "profiles"}));

    // The program is replaced; nobody has profiled it again.
    let demo = site.program("demo", "echo something else");
    let moved = call(&mut server, json!({"op": "profiles"}));
    let stale: Vec<&str> = moved["stale"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        stale.contains(&old.as_str()) && stale.contains(&"cap:demo"),
        "{moved}"
    );
    assert_eq!(axes(&mut server, &old).1, "stale");
    assert_eq!(axes(&mut server, "cap:demo").2, "stale");

    // Profiled again: new evidence is verified, the old stays stale, the claim is current.
    let new = site.profile(&demo, &format!("{HELP}  purge  remove everything\n"));
    assert_ne!(new, old);
    let renewed = call(&mut server, json!({"op": "profiles"}));
    assert_eq!(renewed["recorded"], json!([new]), "{renewed}");
    assert_eq!(axes(&mut server, &new).0, "verified");
    assert_eq!(axes(&mut server, &old).1, "stale");
    let (v, f, label) = axes(&mut server, "cap:demo");
    assert_eq!(
        (v.as_str(), f.as_str()),
        ("supported", "current"),
        "{label}"
    );
}

#[test]
fn a_program_that_left_the_path_makes_its_profile_stale() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    let evidence = site.profile(&demo, HELP);
    let mut server = site.server();
    call(&mut server, json!({"op": "profiles"}));
    std::fs::remove_file(&demo).unwrap();
    let moved = call(&mut server, json!({"op": "profiles"}));
    assert!(moved["stale"].to_string().contains(&evidence), "{moved}");
    assert_eq!(axes(&mut server, "cap:demo").1, "stale");
}

#[test]
fn it_survives_a_restart_and_a_profile_with_a_name_too_long_is_skipped_and_said() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    let evidence = site.profile(&demo, HELP);
    let long = site.program(&"x".repeat(40), "echo hi");
    site.profile(&long, HELP);
    let mut server = site.server();
    let done = call(&mut server, json!({"op": "profiles"}));
    assert_eq!(done["skipped"].as_array().unwrap().len(), 1, "{done}");
    assert!(done["skipped"].to_string().contains("too long"));
    drop(server);

    let mut again = site.server();
    assert_eq!(axes(&mut again, &evidence).0, "verified");
    assert_eq!(axes(&mut again, "cap:demo").0, "supported");
}

#[test]
fn a_damaged_registry_records_nothing_and_changes_nothing() {
    let site = site();
    let demo = site.program("demo", "echo hi");
    site.profile(&demo, HELP);
    let mut server = site.server();
    call(&mut server, json!({"op": "profiles"}));
    let file = site.state.join("capabilities.json");
    let good = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        good.replace("\"authority\": \"none\"", "\"authority\": \"allow\""),
    )
    .unwrap();
    let out = server.tool("knowledge", json!({"op": "profiles"}));
    assert!(!out.is_ok(), "a forged registry was read");
    assert_eq!(axes(&mut server, "cap:demo").0, "supported");
}

#[test]
fn the_cli_records_when_it_can_and_says_so_when_a_server_holds_the_ledger() {
    let site = site();
    site.program("demo", &format!("cat <<'EOF'\n{HELP}EOF"));
    let run = |extra: &[&str]| {
        Command::new(EXE)
            .args(&site.args)
            .args(extra)
            .env("PATH", &site.bin)
            .output()
            .unwrap()
    };
    let out = run(&["--inspect", "demo"]);
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        assert!(why.contains("was not run"), "{why}");
        eprintln!("PROFILE-ENTITIES: skipped, {why}");
        return;
    }
    let first: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        first["ledger"]["recorded"].as_array().unwrap().len(),
        1,
        "{first}"
    );

    // A server holds the ledger now: the CLI still stores the profile and says what it did not do.
    let mut server = site.server();
    site.program("demo", &format!("cat <<'EOF'\n{HELP}  purge  all\nEOF"));
    let out = run(&["--refresh"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let second: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(second["refreshed"], json!(["demo"]), "{second}");
    assert!(
        second["ledger"].as_str().unwrap().contains("not updated"),
        "{second}"
    );
    // The server takes it from the registry.
    let done = call(&mut server, json!({"op": "profiles"}));
    assert_eq!(done["recorded"].as_array().unwrap().len(), 1, "{done}");
    assert_eq!(axes(&mut server, "cap:demo").1, "current");
    let _ = (&site.ledger,);
}
