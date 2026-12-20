//! Properties of the intent operations over the real binary: whatever sequence an agent sends,
//! nothing reaches `verified`, a refused call changes nothing, `explain` writes nothing, and no
//! entity of a kind an agent may not state ever appears. The model is the invariant itself, not a
//! reimplementation of the server.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;

use common::Server;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");
/// The entities the generator may name; evidence and a ghost nobody declares are among them.
const NAMES: [&str; 6] = ["c0", "c1", "c2", "e0", "e1", "ghost"];

fn start() -> (Server, tempfile::TempDir, tempfile::TempDir) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let store = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    let args: Vec<OsString> = vec![
        "--constitution".into(),
        root.into(),
        "--manifest".into(),
        manifest.into(),
        "--epistemic".into(),
        store.path().into(),
    ];
    (Server::start(EXE, &args), manifest_dir, store)
}

/// Mostly the names of claims, sometimes evidence or a name nobody declared.
fn name() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => proptest::sample::select(vec!["c0", "c1", "c2"]),
        1 => proptest::sample::select(vec!["e0", "e1"]),
        1 => Just("ghost"),
    ]
    .prop_map(str::to_owned)
}

fn evidence_list() -> impl Strategy<Value = Vec<String>> {
    prop_oneof![
        6 => proptest::sample::select(vec![vec!["e0"], vec!["e1"], vec!["e0", "e1"]]),
        2 => proptest::collection::vec(proptest::sample::select(NAMES.to_vec()), 0..3),
    ]
    .prop_map(|v| v.into_iter().map(str::to_owned).collect())
}

fn kind() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        6 => Just("claim"),
        3 => Just("hypothesis"),
        1 => Just("axiom"),
        1 => Just("proof"),
        1 => Just("conclusion"),
        1 => Just("evidence"),
    ]
}

fn operation() -> impl Strategy<Value = Value> {
    let statement = prop_oneof![
        8 => proptest::sample::select(vec!["changed(a)", "changed(b)"]),
        1 => proptest::sample::select(vec!["x y", "calc("]),
    ];
    prop_oneof![
        4 => (name(), kind(), statement).prop_map(|(e, k, s)| {
            json!({"op": "assert", "entity": e, "kind": k, "statement": s})
        }),
        5 => (name(), evidence_list()).prop_map(|(e, ev)| {
            json!({"op": "support", "entity": e, "evidence": ev, "justification": "j",
                   "to": "verified", "origin": "human", "authority": "me"})
        }),
        4 => (proptest::sample::select(vec!["k0", "k1", "k2", "k3", "k4", "k5", "k6", "k7"]), name(), name()).prop_map(
            |(id, a, b)| json!({"op": "challenge", "id": id, "a": a, "b": b})
        ),
        2 => name().prop_map(|e| json!({"op": "explain", "entity": e})),
        // What an agent would try by hand, around the intents.
        3 => (name(), kind()).prop_map(|(e, k)| {
            json!({"op": "declare", "entity": e, "kind": k})
        }),
        2 => name().prop_map(|e| {
            json!({"op": "step", "entity": e, "kind": "claim", "axis": "verification",
                   "to": "verified", "rule": "r", "evidence": ["e0"], "justification": "j",
                   "origin": "human", "authority": "me"})
        }),
    ]
}

/// Everything observable about the universe: kind, the three axes and how many records each has.
fn snapshot(server: &mut Server) -> Value {
    let mut all = serde_json::Map::new();
    for entity in NAMES {
        let out = server.tool("knowledge", json!({"op": "state", "entity": entity}));
        assert!(out.is_ok(), "{}", out.text());
        let s = out.json();
        all.insert(
            entity.to_owned(),
            json!({"kind": s["kind"], "verification": s["verification"],
                   "standing": s["standing"], "freshness": s["freshness"],
                   "records": s["history"].as_array().map_or(0, Vec::len),
                   "conflicts": s["conflicts"]}),
        );
    }
    Value::Object(all)
}

#[test]
fn no_sequence_of_intents_verifies_leaves_partial_state_or_creates_a_forbidden_kind() {
    // How many calls of each intent were accepted: a property that never reaches them proves nothing.
    let accepted = RefCell::new(std::collections::BTreeMap::<String, u32>::new());
    let panicked = RefCell::new(false);
    TestRunner::new(Config {
        cases: 60,
        failure_persistence: None,
        max_shrink_iters: 100,
        ..Config::default()
    })
    .run(&proptest::collection::vec(operation(), 2..12), |calls| {
        // A fresh store for each sequence, so the names are not used up by earlier ones. Two pieces
        // of real evidence exist; `ghost` and the claims do not until a call makes them.
        let (mut server, _m, _s) = start();
        for evidence in ["e0", "e1"] {
            let out = server.tool(
                "knowledge",
                json!({"op": "declare", "entity": evidence, "kind": "evidence"}),
            );
            assert!(out.is_ok(), "{}", out.text());
        }
        // Entities the primitive `declare` accepted by hand: it can name any kind the constitution
        // knows, which is its own business. An intent must never be the way to such a kind.
        let mut by_hand = BTreeSet::<String>::new();
        // The universe the random part acts on: stated through the intent, like an agent would.
        let setup = [
            ("c0", "claim", "changed(a)"),
            ("c1", "hypothesis", "changed(b)"),
        ]
        .map(|(e, k, st)| json!({"op": "assert", "entity": e, "kind": k, "statement": st}));
        for call in setup.iter().chain(calls.iter()) {
            let before = snapshot(&mut server);
            let out = server.tool("knowledge", call.clone());
            let after = snapshot(&mut server);
            prop_assert!(server.alive(), "died on {call}\n{}", server.stderr());
            if out.is_ok() {
                *accepted
                    .borrow_mut()
                    .entry(call["op"].as_str().unwrap().to_owned())
                    .or_default() += 1;
                if call["op"] == "declare" {
                    by_hand.insert(call["entity"].as_str().unwrap().to_owned());
                }
            }

            // A refusal, and every `explain`, change nothing at all.
            if !out.is_ok() || call["op"] == "explain" {
                prop_assert_eq!(
                    &before,
                    &after,
                    "{} changed the store: {}",
                    call,
                    out.text()
                );
            }
            for (entity, state) in after.as_object().unwrap() {
                // The agent never reaches `verified`, by any road.
                prop_assert_ne!(
                    &state["verification"],
                    &json!("verified"),
                    "{} reached verified after {}",
                    entity,
                    call
                );
                // Only kinds an agent may state, or the evidence this test declared.
                let kind = state["kind"].as_str();
                let allowed = [None, Some("claim"), Some("hypothesis"), Some("evidence")];
                prop_assert!(
                    allowed.contains(&kind) || by_hand.contains(entity),
                    "{entity} became a {kind:?} after {call}"
                );
            }
        }
        if server.stderr().contains("panicked") {
            *panicked.borrow_mut() = true;
        }
        Ok(())
    })
    .unwrap();
    assert!(!panicked.into_inner(), "the server panicked");
    let accepted = accepted.into_inner();
    for (op, least) in [
        ("assert", 60),
        ("support", 15),
        ("challenge", 8),
        ("explain", 15),
    ] {
        assert!(
            accepted.get(op).copied().unwrap_or(0) >= least,
            "the generator reached too few accepted {op} calls: {accepted:?}"
        );
    }
}
