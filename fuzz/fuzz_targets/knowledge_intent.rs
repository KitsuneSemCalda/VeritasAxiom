//! The `knowledge` operations, intents and primitives mixed, against arbitrary byte sequences. Each
//! four bytes pick an operation and its arguments from a small universe of names, so that calls
//! actually meet each other.
//!
//! Checked: no panic; an agent never reaches `verified`; a refused call, and every `explain`,
//! change nothing observable.
#![no_main]

use std::path::PathBuf;
use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::{EngineServer, KnowledgeArgs, build_model};
use veritas_infer::Limits;

const NAMES: [&str; 5] = ["c0", "c1", "e0", "e1", "ghost"];
const STATEMENTS: [&str; 3] = ["changed(a)", "changed(b)", "x y"];
const KINDS: [&str; 6] = ["claim", "hypothesis", "axiom", "proof", "evidence", "conclusion"];

// The boxes are leaked on purpose (the server lives for the whole run). The rig keeps the
// references so they stay reachable: without them LeakSanitizer reports both at exit and fails the
// run, a defect of this harness and not of the server.
struct Rig {
    server: &'static EngineServer,
    _dir: &'static tempfile::TempDir,
}

fn server() -> &'static EngineServer {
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
        Rig { server, _dir: dir }
    })
    .server
}

fn call(server: &EngineServer, args: KnowledgeArgs) -> Result<serde_json::Value, ()> {
    server.run_knowledge(&args).map_err(|_| ())
}

fn state(server: &EngineServer, entity: &str) -> serde_json::Value {
    let args = KnowledgeArgs {
        op: "state".into(),
        entity: Some(entity.into()),
        ..KnowledgeArgs::default()
    };
    let view = call(server, args).expect("state never refuses");
    serde_json::json!({
        "kind": view["kind"], "verification": view["verification"], "standing": view["standing"],
        "freshness": view["freshness"], "records": view["history"].as_array().map_or(0, Vec::len),
        "conflicts": view["conflicts"],
    })
}

fn snapshot(server: &EngineServer) -> Vec<serde_json::Value> {
    NAMES.iter().map(|n| state(server, n)).collect()
}

fuzz_target!(|data: &[u8]| {
    let server = server();
    for chunk in data.chunks(4).take(24) {
        let b = |i: usize| usize::from(chunk.get(i).copied().unwrap_or(0));
        let name = |i: usize| NAMES[b(i) % NAMES.len()].to_owned();
        let args = match b(0) % 8 {
            0 => KnowledgeArgs {
                op: "assert".into(),
                entity: Some(name(1)),
                kind: Some(KINDS[b(2) % KINDS.len()].into()),
                statement: Some(STATEMENTS[b(3) % STATEMENTS.len()].into()),
                ..KnowledgeArgs::default()
            },
            1 => KnowledgeArgs {
                op: "support".into(),
                entity: Some(name(1)),
                evidence: vec![name(2)],
                justification: Some("j".into()),
                ..KnowledgeArgs::default()
            },
            2 => KnowledgeArgs {
                op: "challenge".into(),
                id: Some(format!("k{}", b(3) % 6)),
                a: Some(name(1)),
                b: Some(name(2)),
                ..KnowledgeArgs::default()
            },
            3 => KnowledgeArgs {
                op: "explain".into(),
                entity: Some(name(1)),
                ..KnowledgeArgs::default()
            },
            4 => KnowledgeArgs {
                op: "declare".into(),
                entity: Some(name(1)),
                kind: Some(KINDS[b(2) % KINDS.len()].into()),
                ..KnowledgeArgs::default()
            },
            5 => KnowledgeArgs {
                op: "step".into(),
                entity: Some(name(1)),
                kind: Some(KINDS[b(2) % KINDS.len()].into()),
                axis: Some(["verification", "standing", "freshness"][b(3) % 3].into()),
                to: Some(
                    ["unverified", "supported", "verified", "contradicted", "refuted", "stale"]
                        [b(2) % 6]
                        .into(),
                ),
                rule: Some("r".into()),
                evidence: vec![name(3)],
                justification: Some("j".into()),
                ..KnowledgeArgs::default()
            },
            6 => KnowledgeArgs {
                op: "maintain".into(),
                ..KnowledgeArgs::default()
            },
            _ => KnowledgeArgs {
                op: "justify".into(),
                id: Some(format!("j{}", b(3) % 6)),
                conclusion: Some(name(1)),
                premises: vec![name(2)],
                rule: Some("r".into()),
                ..KnowledgeArgs::default()
            },
        };
        let explains = args.op == "explain";
        let before = snapshot(server);
        let refused = call(server, args).is_err();
        let after = snapshot(server);
        if refused || explains {
            assert_eq!(before, after, "a refused call or an explain changed the store");
        }
        for state in &after {
            assert_ne!(state["verification"], "verified", "an agent reached verified");
        }
    }
});
