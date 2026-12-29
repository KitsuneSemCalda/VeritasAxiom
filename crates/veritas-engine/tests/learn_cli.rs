//! `--learn` with the real binary and the reference constitution: it writes a report and nothing
//! else, and the constitution and its manifest stay byte-identical.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

/// Every file under `dir` with its bytes, to compare before and after.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

struct Rig {
    dir: tempfile::TempDir,
    manifest: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        Self { dir, manifest }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn file(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path
    }

    fn run(&self, extra: &[&str]) -> Output {
        Command::new(EXE)
            .args(["--constitution", constitution().to_str().unwrap()])
            .args(["--manifest", self.manifest.to_str().unwrap()])
            .args(["--state", self.state().to_str().unwrap()])
            .args(extra)
            .output()
            .unwrap()
    }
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
    let example = |id: String, x: &str, y: &str| json!({"id": id, "atom": format!("grandparent({x}, {y})"), "source": "test"});
    let positives = [("a", "c"), ("b", "d"), ("c", "e"), ("f", "h"), ("g", "i")];
    let negatives = [("a", "b"), ("e", "a"), ("a", "e"), ("c", "b"), ("f", "g")];
    json!({
        "background": pairs.iter().map(|(x, y)| format!("parent({x}, {y})")).collect::<Vec<_>>(),
        "positives": positives.iter().enumerate().map(|(i, (x, y))| example(format!("p{i}"), x, y)).collect::<Vec<_>>(),
        "negatives": negatives.iter().enumerate().map(|(i, (x, y))| example(format!("n{i}"), x, y)).collect::<Vec<_>>(),
    })
}

fn bias(target: &str, arity: usize) -> Value {
    json!({"target": {"pred": target, "arity": arity},
           "body": [{"pred": "parent", "arity": 2}], "holdout_one_in": 0})
}

#[test]
fn a_learn_run_writes_a_report_and_leaves_the_constitution_alone() {
    let rig = Rig::new();
    let (data, b) = (
        rig.file("data.json", &dataset()),
        rig.file("bias.json", &bias("grandparent", 2)),
    );
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    let id = printed["id"].as_str().unwrap();
    assert!(
        rig.state()
            .join("learned")
            .join(format!("{id}.json"))
            .is_file(),
        "{printed}"
    );
    assert!(
        printed["clauses"][0]
            .as_str()
            .unwrap()
            .starts_with("grandparent(")
    );
    // A dataset this small cannot give a holdout worth reading, and the output says so, both
    // when printed and in the stored summary.
    let warning = printed["holdout_warning"].as_str().expect("a warning");
    assert!(warning.contains("held-out"), "{warning}");
    let stored: Value = serde_json::from_slice(
        &std::fs::read(rig.state().join("learned").join(format!("{id}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored["summary"]["holdout_warning"],
        printed["holdout_warning"]
    );
    let after = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    assert_eq!(
        before, after,
        "a learn run changed the constitution or its manifest"
    );
    // Only the report folder was created in the state directory.
    let created: Vec<String> = std::fs::read_dir(rig.state())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(created, ["learned"]);
}

#[test]
fn a_target_the_constitution_defines_is_refused_with_nothing_written() {
    let rig = Rig::new();
    // `command_class/2` is a fact of the reference constitution. The examples are about it, so
    // only the reserved list stands between this run and a learned `command_class` rule.
    let mut data = dataset();
    for key in ["positives", "negatives"] {
        for item in data[key].as_array_mut().unwrap() {
            let atom = item["atom"]
                .as_str()
                .unwrap()
                .replace("grandparent", "command_class");
            item["atom"] = Value::String(atom);
        }
    }
    let data = rig.file("data.json", &data);
    let b = rig.file("bias.json", &bias("command_class", 2));
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("command_class"));
    assert!(!rig.state().join("learned").exists());
}

#[test]
fn learn_and_bias_go_together_and_alone() {
    let rig = Rig::new();
    let data = rig.file("data.json", &dataset());
    let b = rig.file("bias.json", &bias("grandparent", 2));
    let (d, b) = (data.to_str().unwrap(), b.to_str().unwrap());
    for extra in [
        vec!["--learn", d],
        vec!["--bias", b],
        vec!["--learn", d, "--bias", b, "--check"],
    ] {
        let out = rig.run(&extra);
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        assert!(!rig.state().join("learned").exists(), "{extra:?}");
    }
}

#[test]
fn promoting_writes_a_proposal_and_leaves_the_constitution_alone() {
    let rig = Rig::new();
    let (data, b) = (
        rig.file("data.json", &dataset()),
        rig.file("bias.json", &bias("grandparent", 2)),
    );
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    let id = serde_json::from_slice::<Value>(&out.stdout).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    let out = rig.run(&["--promote-learned", &id]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let proposals = rig.state().join("proposals");
    assert!(
        std::fs::read_to_string(proposals.join(format!("{id}.md")))
            .unwrap()
            .contains("```veritas")
    );
    assert!(proposals.join(format!("{id}.patch")).is_file());
    let after = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    assert_eq!(
        before, after,
        "promoting changed the constitution or its manifest"
    );
    // A made-up id and a malformed one are refused and write nothing more.
    for bad in ["0".repeat(64), "../../etc/passwd".to_owned()] {
        let out = rig.run(&["--promote-learned", &bad]);
        assert_eq!(out.status.code(), Some(1), "{bad}");
    }
    assert_eq!(std::fs::read_dir(&proposals).unwrap().count(), 2);
}

#[test]
fn an_altered_report_is_refused_and_nothing_is_proposed() {
    let rig = Rig::new();
    let (data, b) = (
        rig.file("data.json", &dataset()),
        rig.file("bias.json", &bias("grandparent", 2)),
    );
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    let id = serde_json::from_slice::<Value>(&out.stdout).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = rig.state().join("learned").join(format!("{id}.json"));
    let mut report: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    // The clauses stay valid and the proposal would still be well formed: only the id check, which
    // covers every line of the report, can see that the search line was edited.
    let forged = report["canonical"]
        .as_str()
        .unwrap()
        .replace("\nsearch\t", "\nsearch\t9");
    assert_ne!(forged, report["canonical"].as_str().unwrap());
    report["canonical"] = Value::String(forged);
    std::fs::write(&path, report.to_string()).unwrap();
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    let out = rig.run(&["--promote-learned", &id]);
    assert_eq!(out.status.code(), Some(1), "an altered report was promoted");
    assert!(!rig.state().join("proposals").exists());
    let after = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    assert_eq!(before, after);
}

#[test]
fn decisions_are_listed_labeled_exported_and_learned_from_with_the_real_binary() {
    use veritas_engine::decisions::{Entry, record};
    let rig = Rig::new();
    let entry = |at: u64, tool: &str, actions: &[&str]| Entry {
        at,
        source: "hook".into(),
        session: "0a1b2c3d".into(),
        tool: tool.into(),
        commands: vec!["x".into()],
        actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        decision: "ask_human".into(),
        per_action: vec![],
        owed: vec![],
        consulted: vec![],
        cid: None,
        rid: None,
        unlisted: vec![],
    };
    let (mut yes, mut no) = (vec![], vec![]);
    for i in 0..4 {
        let (p, n) = (
            entry(10 + i, "Bash", &["copy_personal_data"]),
            entry(20 + i, "Bash", &["read_only"]),
        );
        record(&rig.state(), &p).unwrap();
        record(&rig.state(), &n).unwrap();
        yes.push(p.id());
        no.push(n.id());
    }
    let listed = rig.run(&["--list-decisions"]);
    assert!(listed.status.success());
    let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
    for id in yes.iter().chain(&no) {
        assert!(
            listed["decisions"].to_string().contains(id.as_str()),
            "{id}"
        );
    }
    let labels = rig.file(
        "labels.json",
        &json!({"target": "needs_review", "reviewer": "operator", "positives": yes, "negatives": no}),
    );
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    let out = rig.run(&["--export-dataset", labels.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let dataset = PathBuf::from(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["dataset"]
            .as_str()
            .unwrap(),
    );
    let b = rig.file(
        "bias.json",
        &json!({"target": {"pred": "needs_review", "arity": 1},
                "body": [{"pred": "acts_copy_personal_data", "arity": 1}], "holdout_one_in": 0}),
    );
    let out = rig.run(&[
        "--learn",
        dataset.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        printed["clauses"][0],
        "needs_review(V0) :- acts_copy_personal_data(V0)."
    );
    let after = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    assert_eq!(before, after);
}

/// Learn with the grandparent data and a cap on evaluations, promote the report, and return the
/// proposal text and whether the report said the search was exhausted.
fn proposal_after_learning_with(max_evaluations: u64) -> (String, bool) {
    let rig = Rig::new();
    let mut b = bias("grandparent", 2);
    b["max_evaluations"] = json!(max_evaluations);
    let (data, b) = (rig.file("data.json", &dataset()), rig.file("bias.json", &b));
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["clauses"].as_array().unwrap().len(), 1, "{report}");
    let id = report["id"].as_str().unwrap().to_owned();
    let out = rig.run(&["--promote-learned", &id]);
    assert!(out.status.success());
    let text =
        std::fs::read_to_string(rig.state().join("proposals").join(format!("{id}.md"))).unwrap();
    (text, report["exhausted"] == true)
}

#[test]
fn a_proposal_from_a_search_that_ran_out_of_budget_says_so() {
    let (text, exhausted) = proposal_after_learning_with(18);
    assert!(exhausted, "the cap was meant to stop the search");
    assert!(
        text.contains("ran out of budget"),
        "the reader of the proposal is not told some candidates were never judged:\n{text}"
    );
}

#[test]
fn a_proposal_from_a_complete_search_does_not_claim_it_ran_out() {
    let (text, exhausted) = proposal_after_learning_with(2_000);
    assert!(!exhausted);
    assert!(!text.contains("ran out of budget"), "{text}");
}

#[test]
fn evaluating_a_stored_report_measures_it_and_writes_and_changes_nothing() {
    let rig = Rig::new();
    let (data, b) = (
        rig.file("data.json", &dataset()),
        rig.file("bias.json", &bias("grandparent", 2)),
    );
    let out = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        b.to_str().unwrap(),
    ]);
    let id = serde_json::from_slice::<Value>(&out.stdout).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let other = rig.file(
        "other.json",
        &json!({
            "background": ["parent(x, y)", "parent(y, z)", "parent(z, w)", "parent(q, r)"],
            "positives": [
                {"id": "o1", "atom": "grandparent(x, z)", "source": "other"},
                {"id": "o2", "atom": "grandparent(y, w)", "source": "other"}],
            "negatives": [
                {"id": "o3", "atom": "grandparent(x, y)", "source": "other"},
                {"id": "o4", "atom": "grandparent(q, r)", "source": "other"}],
        }),
    );
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
        snapshot(&rig.state()),
    );
    let out = rig.run(&["--evaluate-learned", &id, "--on", other.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["same_dataset"], false);
    assert_eq!(got["metrics"]["true_positives"], 2);
    assert_eq!(got["metrics"]["false_positives"], 0);
    let after = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
        snapshot(&rig.state()),
    );
    assert_eq!(before, after, "an evaluation wrote or changed something");
    // The training dataset says so.
    let out = rig.run(&["--evaluate-learned", &id, "--on", data.to_str().unwrap()]);
    let got: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["same_dataset"], true);
    // A made-up id is refused; the two flags go together and alone.
    let out = rig.run(&[
        "--evaluate-learned",
        &"0".repeat(64),
        "--on",
        other.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    for extra in [
        vec!["--evaluate-learned", id.as_str()],
        vec!["--on", other.to_str().unwrap()],
        vec![
            "--evaluate-learned",
            id.as_str(),
            "--on",
            other.to_str().unwrap(),
            "--check",
        ],
        vec![
            "--evaluate-learned",
            id.as_str(),
            "--on",
            other.to_str().unwrap(),
            "--learn",
            data.to_str().unwrap(),
        ],
    ] {
        let out = rig.run(&extra);
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
    }
}
