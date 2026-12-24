use std::path::PathBuf;

use serde_json::{Value as Json, json};
use veritas_infer::{Limits, Model, Program};

use super::{DIR, list, run};

fn model() -> Model {
    Program::parse("risk(X) :- danger(X).\ndanger(fire).\n")
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

fn example(id: &str, atom: &str) -> Json {
    json!({"id": id, "atom": atom, "source": "test"})
}

fn grandparent_dataset() -> String {
    let parents = [
        ("a", "b"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("f", "g"),
        ("g", "h"),
        ("h", "i"),
    ];
    let background: Vec<String> = parents
        .iter()
        .map(|(x, y)| format!("parent({x}, {y})"))
        .collect();
    let positives = [("a", "c"), ("b", "d"), ("c", "e"), ("f", "h"), ("g", "i")];
    let negatives = [("a", "b"), ("e", "a"), ("a", "e"), ("c", "b"), ("f", "g")];
    json!({
        "background": background,
        "positives": positives.iter().enumerate()
            .map(|(i, (x, y))| example(&format!("p{i}"), &format!("grandparent({x}, {y})")))
            .collect::<Vec<_>>(),
        "negatives": negatives.iter().enumerate()
            .map(|(i, (x, y))| example(&format!("n{i}"), &format!("grandparent({x}, {y})")))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

struct Dir {
    root: tempfile::TempDir,
}

impl Dir {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }
    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
    fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }
}

const BIAS: &str = r#"{"target": {"pred": "grandparent", "arity": 2},
                       "body": [{"pred": "parent", "arity": 2}],
                       "holdout_one_in": 0}"#;

#[test]
fn a_run_writes_one_report_named_by_its_id_and_the_list_checks_it() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let report = run(&model(), &data, &bias, &d.state()).unwrap();
    assert_eq!(report.hypothesis.len(), 1, "{:?}", report.hypothesis);
    let listed = list(&d.state());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["valid"], true);
    assert_eq!(listed[0]["id"], report.id());
    assert!(
        d.state()
            .join(DIR)
            .join(format!("{}.json", report.id()))
            .is_file()
    );
}

#[test]
fn the_same_run_twice_is_one_report() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let first = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let second = run(&model(), &data, &bias, &d.state()).unwrap().id();
    assert_eq!(first, second);
    assert_eq!(list(&d.state()).len(), 1);
}

#[test]
fn a_bias_file_cannot_set_the_reserved_list() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file(
        "bias.json",
        r#"{"target": {"pred": "grandparent", "arity": 2},
            "body": [{"pred": "parent", "arity": 2}], "reserved": []}"#,
    );
    let error = run(&model(), &data, &bias, &d.state()).unwrap_err();
    assert!(error.contains("reserved"), "{error}");
    assert!(
        !d.state().exists(),
        "a refused run must leave the state alone"
    );
}

/// Examples about one unary predicate, over a background that explains them.
fn unary_dataset(name: &str) -> String {
    let positives = ["a", "b", "c", "d"];
    let negatives = ["e", "f", "g"];
    json!({
        "background": ["parent(a, x)", "parent(b, x)", "parent(c, x)", "parent(d, x)"],
        "positives": positives.iter().map(|p| example(&format!("p{p}"), &format!("{name}({p})"))).collect::<Vec<_>>(),
        "negatives": negatives.iter().map(|n| example(&format!("n{n}"), &format!("{name}({n})"))).collect::<Vec<_>>(),
    })
    .to_string()
}

fn unary_bias(name: &str) -> String {
    format!(
        r#"{{"target": {{"pred": "{name}", "arity": 1}},
            "body": [{{"pred": "parent", "arity": 2}}], "holdout_one_in": 0}}"#
    )
}

#[test]
fn a_target_the_constitution_already_uses_is_refused() {
    let d = Dir::new();
    // The control: the same data under a name the constitution does not use is learned.
    let (data, bias) = (
        d.file("free.json", &unary_dataset("hazard")),
        d.file("free-bias.json", &unary_bias("hazard")),
    );
    run(&model(), &data, &bias, &d.state()).unwrap();
    let stored = list(&d.state()).len();
    // `risk` is a head and `danger` a fact of the constitution.
    for name in ["risk", "danger"] {
        let data = d.file("data.json", &unary_dataset(name));
        let bias = d.file("bias.json", &unary_bias(name));
        let error = run(&model(), &data, &bias, &d.state()).unwrap_err();
        assert!(error.contains(name), "{name}: {error}");
    }
    assert_eq!(
        list(&d.state()).len(),
        stored,
        "a refused run wrote a report"
    );
}

#[test]
fn a_report_edited_after_it_was_written_is_listed_as_invalid() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let path = d.state().join(DIR).join(format!("{id}.json"));
    let mut value: Json = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let canonical = value["canonical"]
        .as_str()
        .unwrap()
        .replace("clause", "clauze");
    value["canonical"] = Json::String(canonical);
    std::fs::write(&path, value.to_string()).unwrap();
    let listed = list(&d.state());
    assert_eq!(listed[0]["valid"], false, "{listed:?}");
}

#[test]
fn a_report_under_another_name_is_listed_as_invalid() {
    let d = Dir::new();
    let data = d.file("data.json", &grandparent_dataset());
    let bias = d.file("bias.json", BIAS);
    let id = run(&model(), &data, &bias, &d.state()).unwrap().id();
    let dir = d.state().join(DIR);
    std::fs::rename(dir.join(format!("{id}.json")), dir.join("renamed.json")).unwrap();
    assert_eq!(list(&d.state())[0]["valid"], false);
}

#[test]
fn a_file_too_large_or_with_unknown_fields_is_refused() {
    let d = Dir::new();
    let bias = d.file("bias.json", BIAS);
    let big = d.file("big.json", &" ".repeat(5 * 1024 * 1024));
    let error = run(&model(), &big, &bias, &d.state()).unwrap_err();
    assert!(error.contains("larger"), "{error}");
    let data = d.file("data.json", &grandparent_dataset());
    let odd = d.file(
        "odd.json",
        r#"{"target": {"pred": "g", "arity": 2}, "body": [{"pred": "parent", "arity": 2}], "surprise": 1}"#,
    );
    assert!(run(&model(), &data, &odd, &d.state()).is_err());
    assert!(!d.state().exists());
}

#[test]
fn listing_a_state_without_reports_is_empty() {
    let d = Dir::new();
    assert!(list(&d.state()).is_empty());
}
