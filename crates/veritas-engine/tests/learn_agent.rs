//! The agent's `learn` operation over the real binary: it answers from inline examples, spends a
//! fixed budget, and writes nothing, neither to the state directory nor to the epistemic store.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use common::Server;
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

struct Site {
    _manifest: tempfile::TempDir,
    state: tempfile::TempDir,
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
    let (state, store) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let args = vec![
        "--constitution".into(),
        root.into(),
        "--manifest".into(),
        manifest.into(),
        "--state".into(),
        state.path().into(),
        "--epistemic".into(),
        store.path().into(),
    ];
    Site {
        _manifest: manifest_dir,
        state,
        store,
        args,
    }
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == "epistemic.lock") {
                // The running server holds a lock on it, and Windows refuses to read a locked
                // range (os error 33). It carries no data: record that it exists, not its bytes.
                out.push((path, Vec::new()));
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn dataset() -> Value {
    let pairs = [
        ("a", "b"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("f", "g"),
        ("g", "h"),
        ("h", "i"),
    ];
    let atom = |x: &str, y: &str| format!("grandparent({x}, {y})");
    let item = |id: String, atom: String| json!({"id": id, "atom": atom, "source": "agent"});
    let list = |pairs: &[(&str, &str)], prefix: &str| -> Vec<Value> {
        pairs
            .iter()
            .enumerate()
            .map(|(i, (x, y))| item(format!("{prefix}{i}"), atom(x, y)))
            .collect()
    };
    json!({
        "background": pairs.iter().map(|(x, y)| format!("parent({x}, {y})")).collect::<Vec<_>>(),
        "positives": list(&[("a", "c"), ("b", "d"), ("c", "e"), ("f", "h"), ("g", "i")], "p"),
        "negatives": list(&[("a", "b"), ("e", "a"), ("a", "e"), ("c", "b"), ("f", "g")], "n"),
    })
}

fn bias(extra: Value) -> Value {
    let mut b = json!({"target": {"pred": "grandparent", "arity": 2},
                       "body": [{"pred": "parent", "arity": 2}], "holdout_one_in": 0});
    for (k, v) in extra.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

fn learn(server: &mut Server, dataset: &Value, bias: &Value) -> common::Outcome {
    server.tool(
        "knowledge",
        json!({"op": "learn", "dataset": dataset.to_string(), "bias": bias.to_string()}),
    )
}

#[test]
fn an_agent_gets_a_candidate_and_nothing_is_written() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    assert!(server.tool("knowledge", json!({"op": "owed"})).is_ok());
    let before = (snapshot(site.state.path()), snapshot(site.store.path()));
    let out = learn(&mut server, &dataset(), &bias(json!({})));
    assert!(out.is_ok(), "{}", out.text());
    let answer = out.json();
    assert_eq!(answer["persisted"], false);
    // Aggregates only: no example id, no example atom, nothing the held-out part is made of.
    for leaked in ["\"p0\"", "\"n0\"", "grandparent(a, c)", "grandparent(f, g)"] {
        assert!(!out.text().contains(leaked), "{leaked} in the answer");
    }
    assert!(
        answer["summary"]["hypothesis"][0]["clause"]
            .as_str()
            .unwrap()
            .starts_with("grandparent(")
    );
    // Refused calls too.
    for (data, b) in [
        (dataset(), bias(json!({"max_steps": 99_999_999}))),
        (dataset(), bias(json!({"max_candidates": 100_000}))),
        (dataset(), bias(json!({"reserved": []}))),
        (
            dataset(),
            json!({"target": {"pred": "keyword", "arity": 3}, "body": [{"pred": "parent", "arity": 2}]}),
        ),
    ] {
        assert!(!learn(&mut server, &data, &b).is_ok());
    }
    let after = (snapshot(site.state.path()), snapshot(site.store.path()));
    assert_eq!(
        before, after,
        "`learn` wrote to the state directory or the store"
    );
}

#[test]
fn an_agent_cannot_raise_its_budget_or_send_a_large_input() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    for limit in ["max_steps", "max_evaluations", "max_candidates"] {
        let out = learn(&mut server, &dataset(), &bias(json!({ limit: 1 })));
        assert!(!out.is_ok(), "{limit}");
        assert!(format!("{out:?}").contains("fixed"), "{out:?}");
    }
    let background = vec!["parent(a, b)"; 8000];
    let big = json!({"background": background, "positives": [], "negatives": []});
    let out = learn(&mut server, &big, &bias(json!({})));
    assert!(!out.is_ok());
    assert!(format!("{out:?}").contains("at most"), "{out:?}");
}

#[test]
fn a_hard_search_returns_within_its_fixed_budget() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    // A long chain, recursion and negation on, the widest body: the budget, not the caller, bounds it.
    let edges: Vec<String> = (0..60).map(|i| format!("edge(n{i}, n{})", i + 1)).collect();
    let pos: Vec<Value> = (0..40)
        .map(|i| json!({"id": format!("p{i}"), "atom": format!("reach(n{i}, n{})", i + 2), "source": "t"}))
        .collect();
    let neg: Vec<Value> = (0..20)
        .map(|i| json!({"id": format!("n{i}"), "atom": format!("reach(n{}, n{i})", i + 5), "source": "t"}))
        .collect();
    let data = json!({"background": edges, "positives": pos, "negatives": neg});
    let b = json!({"target": {"pred": "reach", "arity": 2}, "body": [{"pred": "edge", "arity": 2}],
                   "max_body": 4, "max_vars": 6, "negation": true, "recursion": true});
    let started = std::time::Instant::now();
    let out = learn(&mut server, &data, &b);
    assert!(out.is_ok(), "{}", out.text());
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
    assert!(out.json()["summary"]["exhausted"].is_boolean());
}

#[test]
fn a_learn_call_reads_no_file_and_borrows_no_privilege() {
    let site = site();
    let mut server = Server::start(EXE, &site.args);
    // A private dataset the server could read: the call takes inline text only.
    let private = site.state.path().join("private.json");
    let mut secret = dataset();
    secret["background"]
        .as_array_mut()
        .unwrap()
        .push(json!("secretfact(zz)"));
    std::fs::write(&private, secret.to_string()).unwrap();
    let before = (snapshot(site.state.path()), snapshot(site.store.path()));

    for path in [
        private.to_str().unwrap().to_owned(),
        format!("file://{}", private.display()),
    ] {
        let out = server.tool(
            "knowledge",
            json!({"op": "learn", "dataset": path, "bias": bias(json!({})).to_string()}),
        );
        assert!(!out.is_ok(), "a path was taken for a dataset");
        assert!(
            !format!("{out:?}").contains("secretfact"),
            "the file was read: {out:?}"
        );
    }

    // Fields that name a privilege, a file or a write: refused, or ignored with nothing written.
    for extra in [
        json!({"persist": true}),
        json!({"promote": true}),
        json!({"operator": true}),
        json!({"state": site.state.path()}),
        json!({"dataset_path": private}),
    ] {
        let mut call = json!({
            "op": "learn",
            "dataset": dataset().to_string(),
            "bias": bias(json!({})).to_string(),
        });
        for (k, v) in extra.as_object().unwrap() {
            call[k] = v.clone();
        }
        let out = server.tool("knowledge", call);
        if out.is_ok() {
            assert_eq!(out.json()["persisted"], false, "{extra}");
            assert!(!format!("{out:?}").contains("secretfact"), "{extra}");
        }
    }
    let after = (snapshot(site.state.path()), snapshot(site.store.path()));
    assert_eq!(
        before, after,
        "a learn call wrote or read outside its input"
    );
}
