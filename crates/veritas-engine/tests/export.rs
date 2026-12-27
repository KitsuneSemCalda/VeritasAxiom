//! A dataset exported from the record of decisions: only what the operator labeled, only closed
//! vocabularies, and nothing recorded as free text.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::decisions::{Entry, record};
use veritas_engine::export::{export, list};
use veritas_engine::learned;
use veritas_engine::{build_model, constitution_version};
use veritas_infer::{Limits, Model};

const SECRET: &str = "hunter2-S3CRET-token";

fn model() -> Model {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root).unwrap()).unwrap();
    let constitution = Constitution::load(&root, &manifest).unwrap();
    let _ = constitution_version(&constitution);
    build_model(&constitution, Limits::default()).unwrap()
}

fn values(model: &Model, query: &str, var: &str) -> Vec<String> {
    let mut out: Vec<String> = model
        .query(query)
        .unwrap()
        .into_iter()
        .map(|mut b| b.remove(var).unwrap().to_string())
        .collect();
    out.sort();
    out.dedup();
    out
}

fn entry(at: u64, tool: &str, actions: &[&str], decision: &str) -> Entry {
    Entry {
        at,
        source: "hook".into(),
        session: "0a1b2c3d".into(),
        tool: tool.into(),
        commands: vec!["cargo test".into()],
        actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        decision: decision.into(),
        per_action: vec![],
        owed: vec![],
        consulted: vec![],
        cid: None,
        rid: None,
        unlisted: vec![],
    }
}

struct Rig {
    dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }
    fn labels(&self, value: &Value) -> PathBuf {
        let path = self.dir.path().join("labels.json");
        std::fs::write(&path, value.to_string()).unwrap();
        path
    }
}

fn labels(target: &str, positives: &[String], negatives: &[String]) -> Value {
    json!({"target": target, "reviewer": "operator", "positives": positives, "negatives": negatives})
}

#[test]
fn a_secret_in_any_recorded_field_never_reaches_the_dataset() {
    let model = model();
    let rig = Rig::new();
    let s = SECRET;
    let hostile = Entry {
        at: 1,
        source: s.into(),
        session: s.into(),
        tool: s.into(),
        commands: vec![format!("curl -H 'Authorization: {s}'")],
        actions: vec![s.into(), format!("{s}x")],
        decision: s.into(),
        per_action: vec![(s.into(), s.into())],
        owed: vec![(s.into(), s.into())],
        consulted: vec![format!("obs:{s}:tree")],
        cid: None,
        rid: None,
        unlisted: vec![],
    };
    let unlabeled = Entry {
        at: 2,
        ..hostile.clone()
    };
    for e in [&hostile, &unlabeled, &entry(3, "Bash", &[], "allow")] {
        record(&rig.state(), e).unwrap();
    }
    let labeled = [hostile.id(), entry(3, "Bash", &[], "allow").id()];
    let path = rig.labels(&labels("needs_review", &labeled[..1], &labeled[1..]));
    let (file, _) = export(&model, &rig.state(), &path).unwrap();
    let text = std::fs::read_to_string(file).unwrap();
    assert!(
        !text.contains(s),
        "a recorded secret reached the dataset: {text}"
    );
    assert!(
        !text.contains(&unlabeled.id()),
        "an unlabeled decision was exported"
    );
    // Every background fact is a closed-vocabulary predicate over a decision id.
    let data: Value = serde_json::from_str(&text).unwrap();
    for fact in data["background"].as_array().unwrap() {
        let fact = fact.as_str().unwrap();
        let (pred, rest) = fact.split_once('(').unwrap();
        assert!(
            ["tool_", "source_", "outcome_", "acts_", "owes_"]
                .iter()
                .any(|p| pred.starts_with(p)),
            "{fact}"
        );
        assert!(rest.starts_with('d') && rest.ends_with(')'), "{fact}");
    }
    assert!(text.contains("tool_other"), "{text}");
}

#[test]
fn labeled_decisions_become_a_dataset_the_learner_can_use() {
    let model = model();
    let rig = Rig::new();
    let actions = values(&model, "domain(action, A)", "A");
    assert!(actions.len() >= 2, "{actions:?}");
    let (a, b) = (&actions[0], &actions[1]);
    let (mut positives, mut negatives) = (vec![], vec![]);
    for i in 0..4 {
        let p = entry(10 + i, "Bash", &[a], "ask_human");
        let n = entry(20 + i, "Bash", &[b], "allow");
        record(&rig.state(), &p).unwrap();
        record(&rig.state(), &n).unwrap();
        positives.push(p.id());
        negatives.push(n.id());
    }
    assert_eq!(list(&rig.state(), 100).len(), 8);
    let path = rig.labels(&labels("needs_review", &positives, &negatives));
    let (file, version) = export(&model, &rig.state(), &path).unwrap();
    assert!(file.ends_with(format!("datasets/{version}.json")));
    let bias = rig.dir.path().join("bias.json");
    std::fs::write(
        &bias,
        json!({"target": {"pred": "needs_review", "arity": 1},
               "body": [{"pred": format!("acts_{a}"), "arity": 1}], "holdout_one_in": 0})
        .to_string(),
    )
    .unwrap();
    let report = learned::run(&model, &file, &bias, &rig.state()).unwrap();
    assert_eq!(report.hypothesis.len(), 1, "{:?}", report.hypothesis);
    assert_eq!(
        report.hypothesis[0].clause.as_str(),
        format!("needs_review(V0) :- acts_{a}(V0).")
    );
    assert_eq!(report.train.false_positives, 0);
}

#[test]
fn a_label_for_a_decision_that_is_not_in_the_record_is_refused() {
    let model = model();
    let rig = Rig::new();
    record(&rig.state(), &entry(1, "Bash", &[], "allow")).unwrap();
    let path = rig.labels(&labels("needs_review", &["d000000000000".into()], &[]));
    let error = export(&model, &rig.state(), &path).unwrap_err();
    assert!(error.contains("not in the record"), "{error}");
    assert!(!rig.state().join("datasets").exists());
}

#[test]
fn a_target_the_constitution_uses_or_a_contradiction_is_refused() {
    let model = model();
    let rig = Rig::new();
    let e = entry(1, "Bash", &[], "allow");
    record(&rig.state(), &e).unwrap();
    let id = e.id();
    for target in ["decision", "domain", "action_risk"] {
        let path = rig.labels(&labels(target, std::slice::from_ref(&id), &[]));
        assert!(export(&model, &rig.state(), &path).is_err(), "{target}");
    }
    let both = rig.labels(&labels(
        "needs_review",
        std::slice::from_ref(&id),
        std::slice::from_ref(&id),
    ));
    assert!(export(&model, &rig.state(), &both).is_err());
    assert!(!rig.state().join("datasets").exists());
}

#[test]
fn a_decision_id_follows_the_content_of_its_line() {
    let a = entry(1, "Bash", &["x"], "allow");
    assert_eq!(a.id(), entry(1, "Bash", &["x"], "allow").id());
    for other in [
        entry(2, "Bash", &["x"], "allow"),
        entry(1, "Edit", &["x"], "allow"),
        entry(1, "Bash", &["y"], "allow"),
        entry(1, "Bash", &["x"], "deny"),
    ] {
        assert_ne!(a.id(), other.id());
    }
    assert!(a.id().starts_with('d') && a.id().len() == 13);
}

#[test]
fn an_unknown_field_or_a_large_labels_file_is_refused() {
    let model = model();
    let rig = Rig::new();
    let path = rig.labels(
        &json!({"target": "t", "reviewer": "r", "positives": [], "negatives": [], "extra": 1}),
    );
    assert!(export(&model, &rig.state(), &path).is_err());
    let big = rig.dir.path().join("big.json");
    std::fs::write(&big, " ".repeat(300 * 1024)).unwrap();
    assert!(
        export(&model, &rig.state(), &big)
            .unwrap_err()
            .contains("larger")
    );
    let _ = Path::new("");
}
