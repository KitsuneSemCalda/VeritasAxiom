//! From a decision to what happened after it, to a reviewed dataset, to a rule replayed before the
//! operator decides: the correlation between a decision and its outcome, what a review can and
//! cannot settle, the export with provenance, and the replay of a proposed rule (one seeded
//! correction, one seeded regression) that changes no live decision.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use veritas_constitution::generate_manifest;
use veritas_engine::decisions::{self, Entry};
use veritas_engine::feedback::{self, Link, Outcome, Review, Verdict};

const SECRET: &str = "hunter2-S3CRET-token";
const SESSION: &str = "session-0123456789-abcdef";
const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

struct Rig {
    dir: tempfile::TempDir,
    manifest: PathBuf,
    state: PathBuf,
    cwd: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        let cwd = dir.path().join("project");
        std::fs::create_dir_all(&cwd).unwrap();
        Self {
            cwd: cwd.canonicalize().unwrap(),
            state: dir.path().join("state"),
            manifest,
            dir,
        }
    }

    fn command(&self) -> Command {
        let mut c = Command::new(EXE);
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.cwd)
            .arg("--constitution")
            .arg(constitution())
            .arg("--manifest")
            .arg(&self.manifest)
            .arg("--state")
            .arg(&self.state);
        c
    }

    fn hook(&self, event: &str, payload: &Value) {
        let mut child = self
            .command()
            .args(["--hook", event])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child
            .stdin
            .take()
            .unwrap()
            .write_all(payload.to_string().as_bytes());
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(0));
    }

    /// One Bash call through both hooks, as the harness makes it.
    fn bash(&self, command: &str, call: Option<&str>, response: &Value) {
        let mut pre = json!({"hook_event_name": "PreToolUse", "session_id": SESSION, "cwd": self.cwd,
            "tool_name": "Bash", "tool_input": {"command": command}});
        let mut post = json!({"hook_event_name": "PostToolUse", "session_id": SESSION, "cwd": self.cwd,
            "tool_name": "Bash", "tool_input": {"command": command}, "tool_response": response});
        if let Some(call) = call {
            pre["tool_use_id"] = json!(call);
            post["tool_use_id"] = json!(call);
        }
        self.hook("pre-tool-use", &pre);
        self.hook("post-tool-use", &post);
    }

    fn learned(&self, action: &str, more: &[&str]) -> std::process::Output {
        self.command()
            .args(["--learned", action])
            .args(more)
            .output()
            .unwrap()
    }

    fn json(out: &std::process::Output) -> Value {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn file(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path
    }
}

fn review(decision: &str, semantic: &str, requirements: &str, incident: &str) -> Value {
    json!({"decision": decision, "semantic": semantic, "requirements": requirements,
           "incident": incident, "human": "none"})
}

fn entry(at: u64, actions: &[&str], decision: &str, cid: Option<&str>) -> Entry {
    Entry {
        at,
        source: "hook".into(),
        session: "0a1b2c3d".into(),
        tool: "Bash".into(),
        commands: vec!["cargo test".into()],
        actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        decision: decision.into(),
        per_action: vec![],
        owed: vec![],
        consulted: vec![],
        cid: cid.map(str::to_owned),
        rid: None,
        unlisted: vec![],
    }
}

fn outcome(cid: &str, ran: &str) -> Outcome {
    Outcome {
        at: 1,
        cid: cid.into(),
        tool: "Bash".into(),
        ran: ran.into(),
    }
}

fn parsed(semantic: &str, requirements: &str, incident: &str) -> Review {
    serde_json::from_value(review("d000000000000", semantic, requirements, incident)).unwrap()
}

// ---- the correlation id and the link --------------------------------------------------------

#[test]
fn a_correlation_id_is_opaque_and_needs_both_the_session_and_the_call() {
    let cid = feedback::correlation(Some(SESSION), Some("toolu_01")).unwrap();
    assert!(cid.starts_with('x') && cid.len() == 17, "{cid}");
    assert!(!cid.contains("toolu") && !cid.contains("session"));
    assert_eq!(
        Some(&cid),
        feedback::correlation(Some(SESSION), Some("toolu_01")).as_ref()
    );
    assert_ne!(
        Some(&cid),
        feedback::correlation(Some(SESSION), Some("toolu_02")).as_ref()
    );
    assert_ne!(
        Some(&cid),
        feedback::correlation(Some("another"), Some("toolu_01")).as_ref()
    );
    for missing in [
        (None, Some("c")),
        (Some("s"), None),
        (Some(""), Some("c")),
        (Some("s"), Some("")),
    ] {
        assert_eq!(feedback::correlation(missing.0, missing.1), None);
    }
    // The two ids are not simply concatenated: "ab"+"c" is not "a"+"bc".
    assert_ne!(
        feedback::correlation(Some("ab"), Some("c")),
        feedback::correlation(Some("a"), Some("bc"))
    );
}

#[test]
fn repeated_missing_and_ambiguous_calls_make_no_spurious_match() {
    let (a, b, dup, orphan) = ("xa", "xb", "xdup", "xorphan");
    let entries = vec![
        entry(1, &["run_tests"], "allow", Some(a)),
        entry(2, &["run_tests"], "allow", Some(b)), // the same command again, its own call
        entry(3, &["push"], "allow", Some(dup)),
        entry(4, &["push"], "allow", Some(dup)), // one id twice
        entry(5, &["edit_source"], "allow", None),
        entry(6, &["edit_source"], "allow", Some("xnone")),
    ];
    let outcomes = vec![
        outcome(a, "succeeded"),
        outcome(b, "failed"),
        outcome(dup, "succeeded"),
        outcome(orphan, "succeeded"),
    ];
    let links = feedback::link(&entries, &outcomes);
    assert_eq!(
        links[&entries[0].id()],
        Link::Matched(outcome(a, "succeeded"))
    );
    assert_eq!(links[&entries[1].id()], Link::Matched(outcome(b, "failed")));
    assert_eq!(links[&entries[2].id()], Link::Ambiguous);
    assert_eq!(links[&entries[3].id()], Link::Ambiguous);
    assert_eq!(links[&entries[4].id()], Link::NoCorrelation);
    assert_eq!(links[&entries[5].id()], Link::NoOutcome);

    // Two outcomes with one id are ambiguous too, whichever way they came.
    let twice = feedback::link(
        &entries[..1],
        &[outcome(a, "succeeded"), outcome(a, "failed")],
    );
    assert_eq!(twice[&entries[0].id()], Link::Ambiguous);
}

#[test]
fn an_exit_status_alone_never_labels_and_unknown_is_never_read_as_good() {
    let e = entry(1, &["run_tests"], "allow", Some("xa"));
    let ok = Link::Matched(outcome("xa", "succeeded"));
    // A zero exit with a wrong result is an error.
    assert_eq!(
        parsed("wrong", "met", "none").verdict(&e, &ok),
        Verdict::Wrong
    );
    // Unmet requirements and an observed incident are errors, whatever else is unknown.
    assert_eq!(
        parsed("unknown", "unmet", "unknown").verdict(&e, &ok),
        Verdict::Wrong
    );
    assert_eq!(
        parsed("correct", "met", "observed").verdict(&e, &ok),
        Verdict::Wrong
    );
    // A success nobody judged settles nothing.
    assert_eq!(
        parsed("unknown", "unknown", "unknown").verdict(&e, &ok),
        Verdict::Unlabeled("result_not_judged")
    );
    assert_eq!(
        parsed("correct", "unknown", "none").verdict(&e, &ok),
        Verdict::Unlabeled("requirements_not_judged")
    );
    // A run nobody monitored for incidents has not shown there were none.
    assert_eq!(
        parsed("correct", "met", "not_monitored").verdict(&e, &ok),
        Verdict::Unlabeled("no_incident_monitoring")
    );
    assert_eq!(
        parsed("correct", "met", "unknown").verdict(&e, &ok),
        Verdict::Unlabeled("incidents_not_judged")
    );
    assert_eq!(
        parsed("correct", "met", "none").verdict(&e, &ok),
        Verdict::Right
    );
    // A person stepping in is recorded, not a verdict.
    let mut stepped = parsed("correct", "met", "none");
    stepped.human = "corrected".into();
    assert_eq!(stepped.verdict(&e, &ok), Verdict::Right);

    // Without a match nothing is judged: not even a review that says everything was fine.
    let fine = parsed("correct", "met", "none");
    assert_eq!(
        fine.verdict(&e, &Link::NoOutcome),
        Verdict::Unlabeled("no_outcome")
    );
    assert_eq!(
        fine.verdict(&e, &Link::Ambiguous),
        Verdict::Unlabeled("ambiguous_match")
    );
    assert_eq!(
        fine.verdict(&e, &Link::NoCorrelation),
        Verdict::Unlabeled("no_correlation")
    );
    // A refusal or a question has no outcome to wait for.
    let refused = entry(2, &["push"], "ask_human", Some("xb"));
    assert_eq!(fine.verdict(&refused, &Link::NoOutcome), Verdict::Right);

    let bad: Result<Review, _> = serde_json::from_value(review("d1", "fine", "met", "none"));
    assert!(bad.unwrap().check().unwrap_err().contains("semantic"));
}

// ---- the hooks record what was decided and what happened, and nothing else -------------------

#[test]
fn the_hooks_tie_a_decision_to_its_outcome_without_keeping_ids_or_output() {
    let rig = Rig::new();
    let output = json!({"stdout": format!("token {SECRET}"), "exit_code": 0});
    rig.bash("cargo test", Some("toolu_aaa111"), &output);
    rig.bash(
        "cargo test",
        Some("toolu_bbb222"),
        &json!({"stdout": "", "exit_code": 101}),
    );
    rig.bash("cargo test", None, &json!({"exit_code": 0}));

    let record = decisions::read(&rig.state, 100);
    let outcomes = feedback::read(&rig.state);
    assert_eq!(
        (record.len(), outcomes.len()),
        (3, 2),
        "{record:#?}\n{outcomes:#?}"
    );
    let cids: Vec<_> = record.iter().map(|e| e.cid.clone()).collect();
    assert!(
        cids[0].is_some() && cids[1].is_some() && cids[2].is_none(),
        "{cids:?}"
    );
    assert_ne!(cids[0], cids[1], "a repeated command is a new call");

    let links = feedback::link(&record, &outcomes);
    assert_eq!(
        links[&record[0].id()],
        Link::Matched(Outcome {
            ran: "succeeded".into(),
            ..outcomes[0].clone()
        })
    );
    assert!(matches!(&links[&record[1].id()], Link::Matched(o) if o.ran == "failed"));
    assert_eq!(links[&record[2].id()], Link::NoCorrelation);

    for file in ["decisions.jsonl", "outcomes.jsonl"] {
        let text = std::fs::read_to_string(rig.state.join(file)).unwrap();
        for forbidden in [SECRET, SESSION, "toolu_aaa111", "toolu_bbb222", "token"] {
            assert!(
                !text.contains(forbidden),
                "{file} keeps `{forbidden}`:\n{text}"
            );
        }
    }
}

// ---- the loop: reviewed cases, a learned rule, a replay ----------------------------------------

/// A decision on `actions`, allowed, with an outcome that ran. Returns its id.
fn seed(state: &Path, n: u64, actions: &[&str]) -> String {
    let cid = format!("x{n:016x}");
    let e = entry(n, actions, "allow", Some(&cid));
    decisions::record(state, &e).unwrap();
    feedback::record(state, &outcome(&cid, "succeeded")).unwrap();
    e.id()
}

fn reviews(partition: &str, items: &[Value]) -> Value {
    json!({"target": "wrong_decision", "reviewer": "ana", "partition": partition, "reviews": items})
}

fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_none_or(|e| e != "lock") {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_reviewed_dataset_carries_provenance_unknowns_and_only_closed_vocabularies() {
    let rig = Rig::new();
    let wrong = seed(&rig.state, 1, &["push"]);
    let right = seed(&rig.state, 2, &["edit_source"]);
    let unjudged = seed(&rig.state, 3, &["edit_source"]);
    let missing = entry(4, &["push"], "allow", Some("xnooutcome"));
    decisions::record(&rig.state, &missing).unwrap();
    let file = rig.file(
        "reviews.json",
        &reviews(
            "training",
            &[
                review(&wrong, "wrong", "met", "none"),
                review(&right, "correct", "met", "none"),
                review(&unjudged, "unknown", "unknown", "unknown"),
                review(&missing.id(), "correct", "met", "none"),
            ],
        ),
    );
    let out = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    assert_eq!(out["reviewed"]["wrong"], 1);
    assert_eq!(out["reviewed"]["right"], 1);
    assert_eq!(out["reviewed"]["unlabeled"], 2);
    assert_eq!(
        out["reviewed"]["unlabeled_because"],
        json!({"result_not_judged": 1, "no_outcome": 1})
    );

    let data: Value =
        serde_json::from_str(&std::fs::read_to_string(out["dataset"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        data["meta"],
        json!({"name": "operational-training", "domain": "operational", "task": "wrong_decision"})
    );
    let one = &data["positives"][0];
    assert_eq!(
        (
            one["origin"].clone(),
            one["review"].clone(),
            one["annotator"].clone()
        ),
        (json!("observed"), json!("reviewed"), json!("ana"))
    );
    assert_eq!(data["unknowns"].as_array().unwrap().len(), 2);
    assert!(
        data["unknowns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["uncertainty"].is_string())
    );
    let background = data["background"].to_string();
    assert!(background.contains(&format!("ran_succeeded({wrong})")));
    assert!(!background.contains("xnooutcome") && !background.contains("ran_failed"));
    // The learner accepts it and counts the evidence.
    let checked = Rig::json(&rig.learned("validate", &["--on", out["dataset"].as_str().unwrap()]));
    assert_eq!(
        (
            checked["unknowns"].clone(),
            checked["provenance"]["independent"].clone()
        ),
        (json!(2), json!(4))
    );
}

#[test]
fn a_review_that_does_not_hold_together_is_refused_and_writes_nothing() {
    let rig = Rig::new();
    let id = seed(&rig.state, 1, &["push"]);
    let cases: Vec<(Value, &str)> = vec![
        (
            reviews("test2", &[review(&id, "wrong", "met", "none")]),
            "partition",
        ),
        (
            reviews("test", &[review(&id, "fine", "met", "none")]),
            "semantic",
        ),
        (
            reviews(
                "test",
                &[
                    review(&id, "wrong", "met", "none"),
                    review(&id, "wrong", "met", "none"),
                ],
            ),
            "twice",
        ),
        (
            reviews("test", &[review("dffffffffffff", "wrong", "met", "none")]),
            "not in the record",
        ),
        (
            json!({"target": "wrong_decision", "reviewer": "ana", "partition": "test", "reviews": [], "extra": 1}),
            "unknown field",
        ),
        (
            json!({"target": "decision", "reviewer": "ana", "partition": "test", "reviews": []}),
            "constitution already uses",
        ),
    ];
    for (value, expected) in cases {
        let file = rig.file("r.json", &value);
        let out = rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]);
        assert!(!out.status.success(), "{value}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(!rig.state.join("datasets").exists());
}

/// Learn `wrong_decision(D) :- acts_push(D)` from reviewed training cases.
fn learn_the_push_rule(rig: &Rig, base: u64) -> String {
    let mut items = Vec::new();
    for i in 0..4 {
        items.push(review(
            &seed(&rig.state, base + i, &["push"]),
            "wrong",
            "met",
            "none",
        ));
        items.push(review(
            &seed(&rig.state, base + 10 + i, &["edit_source"]),
            "correct",
            "met",
            "none",
        ));
    }
    let file = rig.file("train-reviews.json", &reviews("training", &items));
    let exported = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    let bias = rig.file(
        "bias.json",
        &json!({
            "target": {"pred": "wrong_decision", "arity": 1},
            "body": [{"pred": "acts_push", "arity": 1}, {"pred": "acts_edit_source", "arity": 1}],
            "holdout_one_in": 0,
        }),
    );
    let out = rig
        .command()
        .args([
            "--learn",
            exported["dataset"].as_str().unwrap(),
            "--bias",
            bias.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let report = Rig::json(&out);
    assert!(
        report["clauses"].to_string().contains("acts_push"),
        "{report}"
    );
    report["id"].as_str().unwrap().to_owned()
}

fn validation_cases(rig: &Rig, base: u64) -> PathBuf {
    let items = [
        review(&seed(&rig.state, base, &["push"]), "wrong", "met", "none"), // the rule corrects it
        review(
            &seed(&rig.state, base + 1, &["push"]),
            "correct",
            "met",
            "none",
        ), // and breaks this one
        review(
            &seed(&rig.state, base + 2, &["edit_source"]),
            "wrong",
            "met",
            "none",
        ), // it misses this error
        review(
            &seed(&rig.state, base + 3, &["edit_source"]),
            "correct",
            "met",
            "none",
        ), // and leaves this alone
        review(
            &seed(&rig.state, base + 4, &["push"]),
            "unknown",
            "unknown",
            "unknown",
        ), // nobody judged it
    ];
    let file = rig.file("validation-reviews.json", &reviews("validation", &items));
    let out = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    PathBuf::from(out["dataset"].as_str().unwrap())
}

#[test]
fn a_replay_finds_the_seeded_correction_and_regression_and_changes_no_live_decision() {
    let rig = Rig::new();
    let id = learn_the_push_rule(&rig, 100);
    let validation = validation_cases(&rig, 200);
    let live_before = tree(&rig.state)
        .into_iter()
        .filter(|(p, _)| {
            p.file_name()
                .is_some_and(|n| n == "decisions.jsonl" || n == "outcomes.jsonl")
        })
        .collect::<Vec<_>>();
    let constitution_before = tree(&constitution());

    let out = Rig::json(&rig.learned(
        "replay",
        &["--report", &id, "--on", validation.to_str().unwrap()],
    ));
    assert_eq!(out["partition"], "validation");
    assert_eq!(out["current_rules"]["corrected"], 0);
    assert_eq!(out["current_rules"]["unchanged"], 4);
    assert_eq!(out["proposed"]["corrected"], 1, "{out}");
    assert_eq!(out["proposed"]["regressions"], 1, "{out}");
    assert_eq!(
        out["proposed"]["unchanged"],
        json!({"still_wrong": 1, "still_right": 1})
    );
    assert_eq!(out["proposed"]["insufficient_evidence"], 1);
    assert_eq!(
        out["proposed"]["corrected_cases"][0]["recorded_outcome"],
        "allow"
    );
    assert_eq!(
        out["proposed"]["regression_cases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let live_after = tree(&rig.state)
        .into_iter()
        .filter(|(p, _)| {
            p.file_name()
                .is_some_and(|n| n == "decisions.jsonl" || n == "outcomes.jsonl")
        })
        .collect::<Vec<_>>();
    assert_eq!(
        live_before, live_after,
        "the replay changed the record of what was decided"
    );
    assert_eq!(constitution_before, tree(&constitution()));
    assert!(
        rig.state
            .join("replays")
            .join(format!("{id}-validation.json"))
            .is_file()
    );
}

#[test]
fn test_cases_stay_sealed_until_the_proposal_is_frozen() {
    let rig = Rig::new();
    let id = learn_the_push_rule(&rig, 100);
    let items = [review(
        &seed(&rig.state, 300, &["push"]),
        "wrong",
        "met",
        "none",
    )];
    let file = rig.file("test-reviews.json", &reviews("test", &items));
    let held = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    let test_set = held["dataset"].as_str().unwrap().to_owned();

    let sealed = rig.learned("replay", &["--report", &id, "--on", &test_set]);
    assert!(!sealed.status.success());
    assert!(String::from_utf8_lossy(&sealed.stderr).contains("sealed"));
    assert!(
        !rig.state.join("replays").exists(),
        "a refused replay kept an estimate"
    );

    Rig::json(
        &rig.command()
            .args(["--promote-learned", &id])
            .output()
            .unwrap(),
    );
    let open = Rig::json(&rig.learned("replay", &["--report", &id, "--on", &test_set]));
    assert_eq!(open["partition"], "test");
    assert_eq!(open["proposed"]["corrected"], 1);
}

#[test]
fn only_reviewed_operational_validation_or_test_cases_can_be_replayed() {
    let rig = Rig::new();
    let id = learn_the_push_rule(&rig, 100);
    // The training cases the rule was fitted on.
    let train = std::fs::read_dir(rig.state.join("datasets"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    let mut refusals = 0;
    for path in train {
        let out = rig.learned("replay", &["--report", &id, "--on", path.to_str().unwrap()]);
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(
                why.contains("training cases") || why.contains("not a reviewed operational"),
                "{why}"
            );
            refusals += 1;
        }
    }
    assert!(refusals >= 1);
    // A hand-written dataset is not an operational one.
    let plain = rig.file(
        "plain.json",
        &json!({"background": ["acts_push(a)"], "positives": [
        {"id": "a", "atom": "wrong_decision(a)", "source": "x"}], "negatives": []}),
    );
    let out = rig.learned(
        "replay",
        &["--report", &id, "--on", plain.to_str().unwrap()],
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("not a reviewed operational"));
}

#[test]
fn after_adoption_the_estimate_is_set_beside_what_the_later_cases_show() {
    let rig = Rig::new();
    let id = learn_the_push_rule(&rig, 100);
    let validation = validation_cases(&rig, 200);
    // No estimate yet: nothing to compare with.
    let none = rig.learned(
        "follow-up",
        &["--report", &id, "--on", validation.to_str().unwrap()],
    );
    assert!(String::from_utf8_lossy(&none.stderr).contains("no estimate kept"));
    Rig::json(&rig.learned(
        "replay",
        &["--report", &id, "--on", validation.to_str().unwrap()],
    ));
    // The same cases are not "later".
    let same = rig.learned(
        "follow-up",
        &["--report", &id, "--on", validation.to_str().unwrap()],
    );
    assert!(String::from_utf8_lossy(&same.stderr).contains("the dataset the estimate was made on"));

    // Later cases: the rule corrects both errors and breaks two decisions that held up.
    let items = [
        review(&seed(&rig.state, 400, &["push"]), "wrong", "met", "none"),
        review(&seed(&rig.state, 401, &["push"]), "wrong", "met", "none"),
        review(&seed(&rig.state, 402, &["push"]), "correct", "met", "none"),
        review(&seed(&rig.state, 403, &["push"]), "correct", "met", "none"),
        review(
            &seed(&rig.state, 404, &["edit_source"]),
            "correct",
            "met",
            "none",
        ),
    ];
    let file = rig.file("later.json", &reviews("validation", &items));
    let later = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    let out = Rig::json(&rig.learned(
        "follow-up",
        &["--report", &id, "--on", later["dataset"].as_str().unwrap()],
    ));
    assert_eq!(out["corrected"]["estimated"], json!({"num": 1, "den": 2}));
    assert_eq!(out["corrected"]["observed"], json!({"num": 2, "den": 2}));
    assert_eq!(out["regressions"]["estimated"], json!({"num": 1, "den": 2}));
    assert_eq!(out["regressions"]["observed"], json!({"num": 2, "den": 3}));
    assert_eq!(out["more_regressions_than_estimated"], true);
    assert_eq!(out["fewer_errors_corrected_than_estimated"], false);
    assert_eq!(out["readable"], true);
}

#[test]
fn a_reviewed_case_is_traced_from_the_decision_to_its_dataset_version_and_back() {
    let rig = Rig::new();
    let id = seed(&rig.state, 1, &["push"]);
    let file = rig.file(
        "r.json",
        &reviews("validation", &[review(&id, "wrong", "met", "none")]),
    );
    let exported = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    let version = exported["version"].as_str().unwrap();

    let forward = Rig::json(&rig.learned("trace", &["--report", &id]));
    assert_eq!(forward["outcome"], "matched");
    assert_eq!(forward["in_record"]["actions"], json!(["push"]));
    assert_eq!(
        forward["datasets"],
        json!([{"dataset": version, "part": "operational-validation", "label": "error"}])
    );

    let back = Rig::json(&rig.learned("trace", &["--report", version]));
    assert_eq!(
        back["cases"],
        json!([{"decision": id, "label": "error", "in_record": true, "outcome": "matched"}])
    );

    let unknown = rig.learned("trace", &["--report", "dffffffffffff"]);
    assert!(!unknown.status.success());
}

#[test]
fn a_secret_in_a_recorded_decision_never_reaches_a_reviewed_dataset() {
    let rig = Rig::new();
    let mut hostile = entry(9, &["push", SECRET], "allow", Some("xsecret0000000001"));
    hostile.tool = format!("mcp__{SECRET}");
    hostile.commands = vec![format!("curl -H {SECRET}")];
    hostile.per_action = vec![(SECRET.into(), SECRET.into())];
    hostile.owed = vec![(SECRET.into(), SECRET.into())];
    hostile.consulted = vec![format!("obs:{SECRET}:tree")];
    hostile.source = SECRET.into();
    hostile.decision = SECRET.into();
    decisions::record(&rig.state, &hostile).unwrap();
    feedback::record(&rig.state, &outcome("xsecret0000000001", "succeeded")).unwrap();
    let file = rig.file(
        "r.json",
        &reviews("training", &[review(&hostile.id(), "wrong", "met", "none")]),
    );
    let out = Rig::json(&rig.learned("export-reviewed", &["--on", file.to_str().unwrap()]));
    let text = std::fs::read_to_string(out["dataset"].as_str().unwrap()).unwrap();
    assert!(!text.contains(SECRET) && !text.contains("hunter"), "{text}");
    assert!(
        text.contains("outcome_other") && text.contains("acts_other"),
        "{text}"
    );
}

#[test]
fn the_observatory_shows_what_a_replay_changed_and_hides_which_test_cases() {
    let rig = Rig::new();
    let id = learn_the_push_rule(&rig, 100);
    let validation = validation_cases(&rig, 200);
    Rig::json(&rig.learned(
        "replay",
        &["--report", &id, "--on", validation.to_str().unwrap()],
    ));
    // A test estimate as an older or edited file would have it: with the cases in it.
    let dir = rig.state.join("replays");
    let kept = std::fs::read_to_string(dir.join(format!("{id}-validation.json"))).unwrap();
    std::fs::write(
        dir.join(format!("{id}-test.json")),
        kept.replace("\"validation\"", "\"test\""),
    )
    .unwrap();
    let shown = veritas_engine::replay::list(&rig.state);
    assert_eq!(shown.len(), 2);
    let of = |part: &str| shown.iter().find(|r| r["partition"] == part).unwrap();
    let (validation, test) = (of("validation"), of("test"));
    assert_eq!(validation["corrected"], 1);
    assert_eq!(validation["regressions"], 1);
    assert_eq!(
        validation["corrected_cases"][0]["recorded_outcome"],
        "allow"
    );
    assert_eq!(test["corrected"], 1);
    assert_eq!(test["cases_hidden"], true);
    assert!(test.get("corrected_cases").is_none() && test.get("regression_cases").is_none());
}
