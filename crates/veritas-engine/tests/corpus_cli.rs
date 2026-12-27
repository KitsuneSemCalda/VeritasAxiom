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
        Command::new(EXE)
            .args(["--constitution", constitution().to_str().unwrap()])
            .args(["--manifest", self.manifest.to_str().unwrap()])
            .args(["--corpus", corpus.to_str().unwrap()])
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
fn the_proposed_set_is_model_written_unreviewed_leak_free_and_split_by_family() {
    let rig = Rig::new();
    let out = rig.run(&root().join("eval/corpus/proposed.jsonl"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r = report(&out);
    assert_eq!(r["corpus"]["records"], 160);
    assert_eq!(r["corpus"]["by_origin"], json!({"agent_proposed": 160}));
    assert_eq!(r["corpus"]["by_review"], json!({"unreviewed": 160}));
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
