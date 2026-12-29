//! `--corpus` with the real binary and the reference constitution.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn constitution() -> PathBuf {
    root().join("constitution").canonicalize().unwrap()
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

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn run(&self, corpus: &Path) -> Output {
        self.run_with(corpus, &[])
    }

    fn run_with(&self, corpus: &Path, extra: &[&str]) -> Output {
        Command::new(EXE)
            .args(["--constitution", constitution().to_str().unwrap()])
            .args(["--manifest", self.manifest.to_str().unwrap()])
            .args(["--corpus", corpus.to_str().unwrap()])
            .args(extra)
            .output()
            .unwrap()
    }
}

fn report(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

fn regression_lines() -> Vec<Value> {
    std::fs::read_to_string(root().join("eval/corpus/regression.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn the_regression_set_is_reported_as_what_it_is_and_gives_no_verdict() {
    let rig = Rig::new();
    let out = rig.run(&root().join("eval/corpus/regression.jsonl"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = report(&out);
    assert_eq!(r["corpus"]["records"], 60);
    assert_eq!(r["corpus"]["independent"], 0);
    assert_eq!(r["targets"]["verdict"], "not_available");
    assert_eq!(r["leakage"]["found"], 0);
    // The numbers the classifier had on these 60 when the corpus was made: a drop is a regression.
    let got = &r["results"]["by_partition"]["regression"];
    assert_eq!(got["skill_accuracy"]["num"], 44);
    assert_eq!(got["risk_accuracy"]["num"], 46);
    assert_eq!(got["risk_underestimated"]["num"], 1);
    assert_eq!(got["skill_accuracy"]["percent"], "73.3");
    assert_eq!(got["risk_accuracy"]["percent"], "76.7");
    assert_eq!(r["results"]["test_independent"], Value::Null);
}

#[test]
fn text_a_model_wrote_never_counts_as_independent_even_when_reviewed() {
    let rig = Rig::new();
    let lines = |origin: &str| -> String {
        regression_lines()
            .into_iter()
            .map(|mut l| {
                l["partition"] = json!("test");
                l["origin"] = json!(origin);
                l["family"] = json!(format!("t-{}", l["id"].as_str().unwrap()));
                l["id"] = json!(format!("t-{}", l["id"].as_str().unwrap()));
                l.to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let human = report(&rig.run(&rig.file("human.jsonl", &lines("human_curated"))));
    assert_eq!(human["corpus"]["independent"], 60);
    // 60 independent records: a verdict, and it names the targets the classifier misses.
    assert_eq!(human["targets"]["verdict"], "fail");
    let missed = human["targets"]["missed_targets"].to_string();
    assert!(missed.contains("skill accuracy"), "{missed}");
    assert_eq!(human["results"]["test_independent"]["total"], 60);
    assert_eq!(
        human["results"]["independent_by_language"]["pt"]["total"],
        22
    );

    let model = report(&rig.run(&rig.file("model.jsonl", &lines("agent_proposed"))));
    assert_eq!(model["corpus"]["independent"], 0);
    assert_eq!(model["targets"]["verdict"], "not_available");
    assert_eq!(model["results"]["test_independent"], Value::Null);
    assert_eq!(model["results"]["test_not_independent"]["total"], 60);
    assert_eq!(model["results"]["model_written_records"], 60);
}

#[test]
fn a_corpus_whose_partitions_leak_fails_and_says_where() {
    let rig = Rig::new();
    let mut rows = regression_lines();
    let mut copy = rows[0].clone();
    copy["id"] = json!("copy-1");
    copy["family"] = json!("copy-1");
    copy["partition"] = json!("test");
    // The same request with other capitals and a full stop: not a new case.
    copy["text"] = json!(format!(
        "{}.",
        rows[0]["text"].as_str().unwrap().to_uppercase()
    ));
    rows.push(copy);
    let text = rows
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let out = rig.run(&rig.file("leak.jsonl", &text));
    assert_eq!(
        out.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = report(&out);
    assert_eq!(r["leakage"]["found"], 1);
    assert_eq!(r["leakage"]["listed"][0]["kind"], "same_text");
    assert!(String::from_utf8_lossy(&out.stderr).contains("leak"));
}

#[test]
fn a_corpus_that_does_not_parse_is_refused_with_its_line_and_writes_nothing() {
    let rig = Rig::new();
    let before: Vec<_> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    let bad = rig.file("bad.jsonl", "{\"id\": \"a\"}\n");
    let out = rig.run(&bad);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("line 1") && stderr.contains("required"),
        "{stderr}"
    );
    let mut after: Vec<_> = std::fs::read_dir(rig.dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    after.retain(|p| !before.contains(p) && p != &bad);
    assert!(after.is_empty(), "{after:?}");
}

#[test]
fn a_missing_file_is_refused() {
    let rig = Rig::new();
    let out = rig.run(&rig.dir.path().join("nope.jsonl"));
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn the_corpus_is_model_written_where_it_says_so_leak_free_and_split_by_family() {
    let rig = Rig::new();
    let out = rig.run(&root().join("eval/corpus"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = report(&out);
    assert_eq!(r["corpus"]["records"], 232);
    assert_eq!(r["corpus"]["by_origin"]["agent_proposed"], 172);
    assert_eq!(r["corpus"]["by_review"]["unreviewed"], 172);
    assert_eq!(r["corpus"]["independent"], 0);
    assert_eq!(r["targets"]["verdict"], "not_available");
    assert_eq!(r["leakage"]["found"], 0, "{}", r["leakage"]);
    assert_eq!(
        r["leakage"]["placed_by_hand_against_the_family_split"],
        json!([])
    );
    // Both languages in every partition that holds tuning or held-out text.
    for part in ["training", "validation", "test", "adversarial"] {
        for lang in ["en", "pt"] {
            let key = format!("{part}/{lang}");
            assert!(
                r["corpus"]["by_partition_and_language"][&key]
                    .as_u64()
                    .unwrap_or(0)
                    > 0,
                "{key}"
            );
        }
    }
    // The areas the work is about are all there, each with a counterexample somewhere.
    for domain in [
        "financial",
        "transactions",
        "concurrency",
        "sensitive",
        "file edits",
        "video timestamps",
        "deployments",
        "dependencies",
        "compatibility",
        "contradictions",
        "general",
        "adversarial",
    ] {
        assert!(
            r["corpus"]["by_domain"][domain].as_u64().unwrap_or(0) > 0,
            "{domain}"
        );
    }
    // Ambiguous labels are kept and marked, not settled by whoever wrote them.
    assert!(
        !r["corpus"]["disputed_or_annotated"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

fn record(id: &str, text: &str, skill: &str, risk: &str, partition: &str) -> Value {
    json!({"id": id, "family": id, "lang": "en", "text": text, "skill": skill, "risk": risk,
           "partition": partition, "origin": "agent_proposed", "review": "unreviewed", "license": "MIT"})
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_rule_is_learned_from_the_training_partition_and_read_like_a_keyword() {
    let rig = Rig::new();
    let mut rows = Vec::new();
    for i in 0..4 {
        rows.push(record(
            &format!("t{i}"),
            &format!("please frobnicate item {i} now"),
            "testing",
            "medium",
            "training",
        ));
        rows.push(record(
            &format!("u{i}"),
            &format!("tell me about thing {i} today"),
            "none",
            "medium",
            "training",
        ));
    }
    rows.push(record(
        "v1",
        "frobnicate the other one",
        "testing",
        "medium",
        "validation",
    ));
    let out = rig.run_with(&rig.file("learn.jsonl", &jsonl(&rows)), &["--compare"]);
    let r = report(&out);
    let c = &r["learned_comparison"];
    assert_eq!(c["status"], "run", "{c}");
    assert_eq!(c["rules"]["skills"]["testing"], json!(["frobnicate"]));
    assert_eq!(c["fit_on"], json!({"training": 8, "validation": 1}));
    // On the validation record the learned rule is right, and it was counted with the same code.
    assert_eq!(
        c["results"]["validation"]["learned"]["scores"]["skill_accuracy"]["num"],
        1
    );
}

#[test]
fn changing_the_held_out_labels_changes_no_rule_and_no_choice() {
    let rig = Rig::new();
    let build = |held_skill: &str, held_risk: &str| {
        let mut rows = Vec::new();
        for i in 0..4 {
            rows.push(record(
                &format!("t{i}"),
                &format!("please frobnicate item {i} now"),
                "testing",
                "medium",
                "training",
            ));
            rows.push(record(
                &format!("u{i}"),
                &format!("tell me about thing {i} today"),
                "none",
                "medium",
                "training",
            ));
        }
        rows.push(record(
            "v1",
            "frobnicate the other one",
            "testing",
            "medium",
            "validation",
        ));
        for (i, part) in ["test", "adversarial", "regression"].iter().enumerate() {
            // A request the learned rule gets right when the label says testing: so the score of
            // the held-out records moves with their labels, and a choice made on them would too.
            rows.push(record(
                &format!("h{i}"),
                &format!("frobnicate number {i}"),
                held_skill,
                held_risk,
                part,
            ));
        }
        jsonl(&rows)
    };
    let one = report(&rig.run_with(
        &rig.file("a.jsonl", &build("testing", "medium")),
        &["--compare"],
    ));
    let two = report(&rig.run_with(
        &rig.file("b.jsonl", &build("security", "critical")),
        &["--compare"],
    ));
    let pick = |r: &Value| {
        let c = &r["learned_comparison"];
        (
            c["rules"].clone(),
            c["chosen_on_validation"].clone(),
            c["fit_on"].clone(),
        )
    };
    assert_eq!(pick(&one), pick(&two), "a held-out label reached the fit");
    // The labels did change what is scored: the comparison is not blind to them.
    assert_ne!(
        one["results"]["by_partition"]["test"]["risk_matrix"],
        two["results"]["by_partition"]["test"]["risk_matrix"]
    );
}

#[test]
fn a_directory_is_one_corpus_and_the_comparison_needs_a_corpus() {
    let rig = Rig::new();
    let dir = rig.dir.path().join("split");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("a.jsonl"),
        jsonl(&[record(
            "a1",
            "first request words here",
            "testing",
            "medium",
            "training",
        )]),
    )
    .unwrap();
    std::fs::write(
        dir.join("b.jsonl"),
        jsonl(&[record(
            "b1",
            "second request items there",
            "testing",
            "medium",
            "validation",
        )]),
    )
    .unwrap();
    std::fs::write(dir.join("ignored.txt"), "not json").unwrap();
    assert_eq!(report(&rig.run(&dir))["corpus"]["records"], 2);
    let out = Command::new(EXE)
        .args(["--constitution", constitution().to_str().unwrap()])
        .args(["--manifest", rig.manifest.to_str().unwrap()])
        .arg("--compare")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--compare"));
}

#[test]
fn the_whole_eval_corpus_is_clean_and_compares_both_classifiers_on_every_held_out_part() {
    let rig = Rig::new();
    let out = rig.run_with(&root().join("eval/corpus"), &["--compare"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = report(&out);
    assert_eq!(r["corpus"]["records"], 232);
    assert_eq!(r["leakage"]["found"], 0, "{}", r["leakage"]);
    let c = &r["learned_comparison"];
    assert_eq!(c["status"], "run");
    for part in [
        "validation",
        "test_not_independent",
        "adversarial",
        "regression",
    ] {
        assert!(
            c["results"][part]["keywords"]["scores"]["total"]
                .as_u64()
                .unwrap()
                > 0,
            "{part}"
        );
        assert_eq!(
            c["results"][part]["keywords"]["scores"]["total"],
            c["results"][part]["learned"]["scores"]["total"]
        );
    }
    // No independent test records exist, so the independent row is absent and no verdict is given.
    assert!(c["results"].get("test_independent").is_none());
    assert_eq!(r["targets"]["verdict"], "not_available");
}

#[test]
fn the_held_out_labels_are_in_a_directory_of_their_own_that_the_jail_hides() {
    // No record of the test partition sits outside `heldout/`, and the jail script masks it.
    for entry in std::fs::read_dir(root().join("eval/corpus"))
        .unwrap()
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_some_and(|x| x == "jsonl") {
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                let record: Value = serde_json::from_str(line).unwrap();
                assert_ne!(record["partition"], "test", "{}", path.display());
            }
        }
    }
    let held = std::fs::read_dir(root().join("eval/corpus/heldout"))
        .unwrap()
        .count();
    assert!(held >= 1);
    let jail = std::fs::read_to_string(root().join("scripts/jail.sh")).unwrap();
    assert!(
        jail.contains("--mask 'eval/corpus/heldout'"),
        "the jail does not hide the held-out labels"
    );
}

#[test]
fn the_vocabulary_is_chosen_by_what_separates_the_classes_not_by_what_is_common() {
    let rig = Rig::new();
    let common: String = (0..20).map(|i| format!("common{i} ")).collect();
    let mut rows = Vec::new();
    for i in 0..4 {
        rows.push(record(
            &format!("p{i}"),
            &format!("{common}frob case{i}"),
            "testing",
            "medium",
            "training",
        ));
        rows.push(record(
            &format!("n{i}"),
            &format!("{common}other case{i}"),
            "none",
            "medium",
            "training",
        ));
    }
    let r = report(&rig.run_with(&rig.file("vocab.jsonl", &jsonl(&rows)), &["--compare"]));
    assert_eq!(
        r["learned_comparison"]["rules"]["skills"]["testing"],
        json!(["frob"]),
        "{}",
        r["learned_comparison"]["rules"]
    );
}

#[test]
fn two_skills_that_both_fire_are_no_skill_as_in_the_keyword_classifier() {
    let rig = Rig::new();
    let mut rows = Vec::new();
    for i in 0..4 {
        rows.push(record(
            &format!("a{i}"),
            &format!("alpha word{i} here"),
            "testing",
            "medium",
            "training",
        ));
        rows.push(record(
            &format!("b{i}"),
            &format!("beta thing{i} there"),
            "debugging",
            "medium",
            "training",
        ));
        rows.push(record(
            &format!("n{i}"),
            &format!("plain text{i} only"),
            "none",
            "medium",
            "training",
        ));
    }
    rows.push(record(
        "v1",
        "alpha beta together",
        "none",
        "medium",
        "validation",
    ));
    let r = report(&rig.run_with(&rig.file("tie.jsonl", &jsonl(&rows)), &["--compare"]));
    let learned = &r["learned_comparison"]["results"]["validation"]["learned"]["scores"];
    assert_eq!(learned["skill_accuracy"]["num"], 1, "{learned}");
}
