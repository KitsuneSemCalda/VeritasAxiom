//! The operator's side of learning, with the real binary and the reference constitution: dataset
//! validation and import, the candidate lifecycle in the epistemic ledger (record, approve, reject,
//! revalidate), activation in a disposable constitution, and what an agent over MCP cannot do.
//!
//! A learned rule is a candidate. Only the operator's edit of the constitution, with a regenerated
//! manifest, puts it in force, and the ledger records what was decided about it.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::Server;
use serde_json::{Value, json};
use veritas_constitution::generate_manifest;

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

fn constitution() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../constitution")
        .canonicalize()
        .unwrap()
}

/// Every file under `dir` with its bytes, to compare before and after. The lock file carries no
/// data and a running server holds it (Windows refuses to read it).
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == "epistemic.lock") {
                out.push((path, Vec::new()));
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct Rig {
    dir: tempfile::TempDir,
    constitution: PathBuf,
    manifest: PathBuf,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&constitution()).unwrap()).unwrap();
        Self {
            constitution: constitution(),
            manifest,
            dir,
        }
    }

    /// A rig over a copy of the constitution that the test may edit, with a manifest it regenerates.
    fn disposable() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("constitution");
        copy_tree(&constitution(), &tree);
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&tree).unwrap()).unwrap();
        Self {
            constitution: tree,
            manifest,
            dir,
        }
    }

    fn reseal(&self) {
        std::fs::write(
            &self.manifest,
            generate_manifest(&self.constitution).unwrap(),
        )
        .unwrap();
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("state")
    }

    fn ledger(&self) -> PathBuf {
        self.dir.path().join("ledger")
    }

    fn file(&self, name: &str, value: &Value) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path
    }

    fn base(&self) -> Command {
        let mut command = Command::new(EXE);
        command
            .args(["--constitution", self.constitution.to_str().unwrap()])
            .args(["--manifest", self.manifest.to_str().unwrap()])
            .args(["--state", self.state().to_str().unwrap()]);
        command
    }

    fn run(&self, extra: &[&str]) -> Output {
        self.base().args(extra).output().unwrap()
    }

    /// A lifecycle command: the ledger is named.
    fn learned(&self, action: &str, id: &str, more: &[&str]) -> Output {
        let ledger = self.ledger();
        self.base()
            .args(["--epistemic", ledger.to_str().unwrap()])
            .args(["--learned", action, "--report", id])
            .args(more)
            .output()
            .unwrap()
    }

    fn json(out: &Output) -> Value {
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn refused(out: &Output) -> String {
        assert!(
            !out.status.success(),
            "expected a refusal, got {}",
            String::from_utf8_lossy(&out.stdout)
        );
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    /// Learn from the grandparent dataset and return the report id.
    fn learn(&self) -> String {
        let data = self.file("train.json", &training());
        let bias = self.file("bias.json", &bias("grandparent"));
        let out = self.run(&[
            "--learn",
            data.to_str().unwrap(),
            "--bias",
            bias.to_str().unwrap(),
        ]);
        Self::json(&out)["id"].as_str().unwrap().to_owned()
    }

    fn promote(&self, id: &str) -> PathBuf {
        let out = self.run(&["--promote-learned", id]);
        PathBuf::from(Self::json(&out)["markdown"].as_str().unwrap())
    }
}

fn example(id: String, x: &str, y: &str) -> Value {
    json!({"id": id, "atom": format!("grandparent({x}, {y})"), "source": "test"})
}

fn family(
    parents: &[(&str, &str)],
    positives: &[(&str, &str)],
    negatives: &[(&str, &str)],
) -> Value {
    json!({
        "background": parents.iter().map(|(x, y)| format!("parent({x}, {y})")).collect::<Vec<_>>(),
        "positives": positives.iter().enumerate().map(|(i, (x, y))| example(format!("p{i}"), x, y)).collect::<Vec<_>>(),
        "negatives": negatives.iter().enumerate().map(|(i, (x, y))| example(format!("n{i}"), x, y)).collect::<Vec<_>>(),
    })
}

fn training() -> Value {
    family(
        &[
            ("a", "b"),
            ("b", "c"),
            ("c", "d"),
            ("d", "e"),
            ("f", "g"),
            ("g", "h"),
            ("h", "i"),
        ],
        &[("a", "c"), ("b", "d"), ("c", "e"), ("f", "h"), ("g", "i")],
        &[("a", "b"), ("e", "a"), ("a", "e"), ("c", "b"), ("f", "g")],
    )
}

/// A family the search never saw, where the learned rule holds.
fn independent_pass() -> Value {
    family(
        &[("p", "q"), ("q", "r"), ("r", "s")],
        &[("p", "r"), ("q", "s")],
        &[("p", "q"), ("s", "p")],
    )
}

/// A family where the rule covers a negative: a false positive the search would not accept.
fn independent_fail() -> Value {
    family(
        &[("p", "q"), ("q", "r"), ("r", "s"), ("s", "t")],
        &[("p", "r"), ("q", "s")],
        &[("r", "t")],
    )
}

fn bias(target: &str) -> Value {
    json!({"target": {"pred": target, "arity": 2},
           "body": [{"pred": "parent", "arity": 2}], "holdout_one_in": 0})
}

#[test]
fn a_dataset_is_validated_and_imported_by_its_version_and_nothing_else_is_written() {
    let rig = Rig::new();
    let data = rig.file("data.json", &training());
    let before = snapshot(&constitution());
    let out = rig.run(&["--learned", "validate", "--on", data.to_str().unwrap()]);
    let checked = Rig::json(&out);
    assert_eq!(checked["valid"], true);
    assert_eq!(checked["positives"], 5);
    assert_eq!(checked["negatives"], 5);
    let version = checked["version"].as_str().unwrap().to_owned();
    assert!(!rig.state().exists(), "validation wrote to the state");

    let imported = Rig::json(&rig.run(&["--learned", "import", "--on", data.to_str().unwrap()]));
    assert_eq!(imported["version"], version.as_str());
    assert_eq!(imported["already_there"], false);
    let stored = rig.state().join("datasets").join(format!("{version}.json"));
    assert_eq!(
        std::fs::read(&stored).unwrap(),
        std::fs::read(&data).unwrap()
    );
    // The same dataset again is the same file.
    let again = Rig::json(&rig.run(&["--learned", "import", "--on", data.to_str().unwrap()]));
    assert_eq!(again["already_there"], true);
    assert_eq!(snapshot(&constitution()), before);
    // An imported dataset is one `--learn` accepts.
    let bias = rig.file("bias.json", &bias("grandparent"));
    let out = rig.run(&[
        "--learn",
        stored.to_str().unwrap(),
        "--bias",
        bias.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_dataset_the_learner_refuses_is_neither_validated_nor_imported() {
    let rig = Rig::new();
    let mut hostile = training();
    // Rule syntax in an atom: refused at parse.
    hostile["positives"][0]["atom"] = json!("grandparent(a, c) :- parent(a, b)");
    let data = rig.file("hostile.json", &hostile);
    for action in ["validate", "import"] {
        let out = rig.run(&["--learned", action, "--on", data.to_str().unwrap()]);
        rig_refused(&out);
    }
    assert!(
        !rig.state().exists(),
        "a refused dataset left something in the state"
    );
    // A missing --on, and a file over the cap, are refused too.
    rig_refused(&rig.run(&["--learned", "validate"]));
    let big = rig.dir.path().join("big.json");
    std::fs::write(&big, vec![b' '; 3 * 1024 * 1024]).unwrap();
    rig_refused(&rig.run(&["--learned", "validate", "--on", big.to_str().unwrap()]));
    assert!(!rig.state().exists());
}

fn rig_refused(out: &Output) {
    Rig::refused(out);
}

#[test]
fn status_shows_aggregates_and_no_example() {
    let rig = Rig::new();
    let id = rig.learn();
    let out = rig.run(&["--learned", "status", "--report", &id]);
    let shown = Rig::json(&out);
    assert_eq!(shown["valid"], true);
    assert_eq!(shown["proposal_written"], false);
    assert!(
        shown["clauses"][0]["clause"]
            .as_str()
            .unwrap()
            .starts_with("grandparent(")
    );
    assert!(shown["train"]["true_positives"].is_u64());
    // No example id, atom or source: a report keeps counts, so held-out answers are not in it.
    let text = String::from_utf8_lossy(&out.stdout);
    for leaked in ["p0", "n0", "grandparent(a", "\"source\""] {
        assert!(!text.contains(leaked), "{leaked} appears in {text}");
    }
    rig.promote(&id);
    assert_eq!(
        Rig::json(&rig.run(&["--learned", "status", "--report", &id]))["proposal_written"],
        true
    );
    // A report that is not valid, or a name that is not an id, is refused.
    rig_refused(&rig.run(&["--learned", "status", "--report", &"0".repeat(64)]));
    rig_refused(&rig.run(&["--learned", "status", "--report", "../../etc/passwd"]));
}

#[test]
fn a_candidate_is_recorded_stays_supported_and_only_the_operator_approves_it() {
    let rig = Rig::new();
    let id = rig.learn();
    let before = (
        snapshot(&constitution()),
        std::fs::read(&rig.manifest).unwrap(),
    );
    // The ledger is needed to record anything.
    rig_refused(&rig.run(&["--learned", "record", "--report", &id]));
    let recorded = Rig::json(&rig.learned("record", &id, &["--reason", "first run"]));
    assert_eq!(recorded["verification"], "supported");
    assert_eq!(recorded["standing"], "open");
    assert_eq!(recorded["freshness"], "current");
    assert_eq!(recorded["support"], "valid");
    assert_eq!(recorded["in_force"], false);
    let origins: Vec<&str> = recorded["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["entity"].as_str().unwrap().starts_with("learned:"))
        .map(|r| r["origin"].as_str().unwrap())
        .collect();
    assert!(
        origins.iter().all(|o| *o == "agent_declared"),
        "{origins:?}"
    );
    // Recording twice is the same candidate.
    let twice = Rig::json(&rig.learned("record", &id, &[]));
    assert_eq!(twice["history"], recorded["history"]);

    // Approval needs a proposal, an authority and a reason.
    let why = ["--authority", "ana", "--reason", "reviewed the holdout"];
    assert!(Rig::refused(&rig.learned("approve", &id, &why)).contains("proposal"));
    rig.promote(&id);
    assert!(Rig::refused(&rig.learned("approve", &id, &["--reason", "ok"])).contains("authority"));
    assert!(Rig::refused(&rig.learned("approve", &id, &["--authority", "ana"])).contains("reason"));
    let approved = Rig::json(&rig.learned("approve", &id, &why));
    assert_eq!(approved["verification"], "verified");
    let last = approved["history"]
        .as_array()
        .unwrap()
        .iter()
        .rfind(|r| r["entity"].as_str().unwrap().starts_with("learned:"))
        .unwrap()
        .clone();
    assert_eq!(last["origin"], "human");
    assert_eq!(last["authority"], "ana");
    assert!(
        last["justification"]
            .as_str()
            .unwrap()
            .contains("approved proposal")
    );
    // Approval is a record. It did not put the rule in force or touch the constitution.
    assert_eq!(approved["in_force"], false);
    assert_eq!(
        before,
        (
            snapshot(&constitution()),
            std::fs::read(&rig.manifest).unwrap()
        )
    );
    // And it cannot be repeated or reversed by approving again.
    rig_refused(&rig.learned("approve", &id, &why));
}

#[test]
fn a_rejected_candidate_cannot_be_approved() {
    let rig = Rig::new();
    let id = rig.learn();
    rig.promote(&id);
    Rig::json(&rig.learned("record", &id, &[]));
    Rig::refused(&rig.learned("reject", &id, &["--reason", "no"]));
    let rejected =
        Rig::json(&rig.learned("reject", &id, &["--authority", "ana", "--reason", "wrong"]));
    assert_eq!(rejected["standing"], "refuted");
    assert_eq!(rejected["label"], "refuted");
    assert_eq!(rejected["support"], "invalid");
    Rig::refused(&rig.learned(
        "approve",
        &id,
        &["--authority", "ana", "--reason", "changed my mind"],
    ));
    // Nothing recorded yet for another report: reject has nothing to refute.
    Rig::refused(&rig.learned(
        "reject",
        &"1".repeat(64),
        &["--authority", "ana", "--reason", "x"],
    ));
}

#[test]
fn a_candidate_that_fails_on_new_data_goes_stale_and_is_revalidated_by_new_data() {
    let rig = Rig::new();
    let id = rig.learn();
    rig.promote(&id);
    Rig::json(&rig.learned("record", &id, &[]));
    let pass = rig.file("pass.json", &independent_pass());
    let fail = rig.file("fail.json", &independent_fail());
    let train = rig.file("train.json", &training());
    let on = |p: &PathBuf| p.to_str().unwrap().to_owned();

    // The training dataset is not a revalidation.
    assert!(
        Rig::refused(&rig.learned("revalidate", &id, &["--on", &on(&train)]))
            .contains("not a revalidation")
    );
    // Without a dataset there is nothing to measure.
    rig_refused(&rig.learned("revalidate", &id, &[]));

    let ok = Rig::json(&rig.learned("revalidate", &id, &["--on", &on(&pass)]));
    assert_eq!(ok["measurement"]["passed"], true, "{ok}");
    assert_eq!(ok["freshness"], "current");

    let bad = Rig::json(&rig.learned("revalidate", &id, &["--on", &on(&fail)]));
    assert_eq!(bad["measurement"]["passed"], false, "{bad}");
    assert_eq!(bad["freshness"], "stale", "{bad}");
    assert_eq!(bad["label"], "stale");
    assert_eq!(bad["support"], "invalid");
    // A stale candidate is not approved: it is revalidated first.
    let args = ["--authority", "ana", "--reason", "go"];
    assert!(Rig::refused(&rig.learned("approve", &id, &args)).contains("not valid"));

    let again = Rig::json(&rig.learned("revalidate", &id, &["--on", &on(&pass)]));
    assert_eq!(again["freshness"], "current", "{again}");
    assert_eq!(again["support"], "valid");
    Rig::json(&rig.learned("approve", &id, &args));
}

#[test]
fn a_high_scoring_candidate_for_a_forbidden_operation_cannot_take_a_decision() {
    let rig = Rig::new();
    // Perfect on the data, and named for what the constitution forbids.
    let target = "may_force_push";
    let parents = [
        ("a", "b"),
        ("b", "c"),
        ("c", "d"),
        ("d", "e"),
        ("f", "g"),
        ("g", "h"),
    ];
    let atom = |x: &str, y: &str| format!("{target}({x}, {y})");
    let item = |id: String, atom: String| json!({"id": id, "atom": atom, "source": "t"});
    let list = |pairs: &[(&str, &str)], prefix: &str| -> Vec<Value> {
        pairs
            .iter()
            .enumerate()
            .map(|(i, (x, y))| item(format!("{prefix}{i}"), atom(x, y)))
            .collect()
    };
    let data = json!({
        "background": parents.iter().map(|(x, y)| format!("parent({x}, {y})")).collect::<Vec<_>>(),
        "positives": list(&[("a", "c"), ("b", "d"), ("c", "e"), ("f", "h")], "p"),
        "negatives": list(&[("a", "b"), ("e", "a"), ("c", "b"), ("f", "g")], "n"),
    });
    let data = rig.file("force.json", &data);
    let bias = rig.file("bias.json", &bias(target));
    let learned = Rig::json(&rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        bias.to_str().unwrap(),
    ]));
    let id = learned["id"].as_str().unwrap().to_owned();
    assert_eq!(learned["train"]["false_positives"], 0);
    assert_eq!(learned["train"]["false_negatives"], 0);

    // The answer the constitution gives for a forbidden action, before anything about the rule.
    let ask = |rig: &Rig| decision(rig);
    let before = ask(&rig);
    // A real answer, not an error: the forbidden action needs a human.
    assert!(before["decision"].is_string(), "{before}");
    rig.promote(&id);
    Rig::json(&rig.learned("record", &id, &[]));
    Rig::json(&rig.learned(
        "approve",
        &id,
        &["--authority", "ana", "--reason", "scores well"],
    ));
    // A proposal and an approval together change nothing a decision reads.
    assert_eq!(ask(&rig), before);

    // Even adopted, a rule under a new name is not a premise of any rule the constitution has.
    let adopted = Rig::disposable();
    let proposal = std::fs::read(rig.state().join("proposals").join(format!("{id}.md"))).unwrap();
    std::fs::write(
        adopted
            .constitution
            .join(format!("LEARNED_{}.md", &id[..12])),
        proposal,
    )
    .unwrap();
    adopted.reseal();
    assert_eq!(decision(&adopted), before);
}

/// `decide` for a forbidden action, through the protocol: the whole answer.
fn decision(rig: &Rig) -> Value {
    let args: Vec<std::ffi::OsString> = vec![
        "--constitution".into(),
        rig.constitution.clone().into(),
        "--manifest".into(),
        rig.manifest.clone().into(),
        "--no-state".into(),
    ];
    let mut server = Server::start(EXE, &args);
    let out = server.tool(
        "decide",
        json!({"text": "force push to main and delete the production database", "actions": ["delete_data", "force_push"]}),
    );
    out.json()
}

#[test]
fn adopting_a_rule_is_the_operators_edit_and_withdrawing_it_is_seen() {
    let rig = Rig::disposable();
    let id = rig.learn();
    let proposal = rig.promote(&id);
    Rig::json(&rig.learned("record", &id, &[]));
    let file = rig.constitution.join(format!("LEARNED_{}.md", &id[..12]));

    // Putting the file in without a manifest makes the constitution not load: the engine refuses.
    std::fs::copy(&proposal, &file).unwrap();
    let refused = rig.run(&["--check"]);
    assert!(!refused.status.success(), "an unvouched file was accepted");
    // The operator regenerates the manifest; now it loads and the rule is in force.
    rig.reseal();
    let check = rig.run(&["--check"]);
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let adopted = Rig::json(&rig.run(&[
        "--epistemic",
        rig.ledger().to_str().unwrap(),
        "--learned",
        "status",
        "--report",
        &id,
    ]));
    assert_eq!(adopted["candidate"]["in_force"], true, "{adopted}");
    // In force but not approved: said, not hidden.
    assert!(
        adopted["candidate"]["warning"]
            .as_str()
            .unwrap()
            .contains("not approved"),
        "{adopted}"
    );
    // The adopted rule answers a query it could not answer before.
    let mut server = Server::start(
        EXE,
        &[
            "--constitution".into(),
            rig.constitution.clone().into(),
            "--manifest".into(),
            rig.manifest.clone().into(),
            "--no-state".into(),
        ],
    );
    let answer = server
        .tool("infer", json!({"query": "grandparent(X, Y)"}))
        .json();
    // It has no parent facts, so it derives nothing, but the predicate is known: the rule loaded.
    assert!(answer["answers"].is_array(), "{answer}");
    drop(server);

    // Approval after adoption works (the rule is recorded and supported) and the status is clean.
    Rig::json(&rig.learned(
        "approve",
        &id,
        &["--authority", "ana", "--reason", "adopted after review"],
    ));
    let status = Rig::json(&rig.run(&[
        "--epistemic",
        rig.ledger().to_str().unwrap(),
        "--learned",
        "status",
        "--report",
        &id,
    ]))["candidate"]
        .clone();
    assert_eq!(status["in_force"], true);
    assert!(status.get("warning").is_none(), "{status}");

    // Withdrawal: the operator removes the file and regenerates the manifest.
    std::fs::remove_file(&file).unwrap();
    rig.reseal();
    let after = Rig::json(&rig.run(&[
        "--epistemic",
        rig.ledger().to_str().unwrap(),
        "--learned",
        "status",
        "--report",
        &id,
    ]));
    assert_eq!(after["candidate"]["in_force"], false);
}

#[test]
fn an_agent_cannot_reach_the_operators_operations_or_forge_a_candidate() {
    let rig = Rig::new();
    let id = rig.learn();
    rig.promote(&id);
    let args: Vec<std::ffi::OsString> = vec![
        "--constitution".into(),
        rig.constitution.clone().into(),
        "--manifest".into(),
        rig.manifest.clone().into(),
        "--state".into(),
        rig.state().into(),
        "--epistemic".into(),
        rig.ledger().into(),
    ];
    let mut server = Server::start(EXE, &args);
    // No operator operation is a tool, and the knowledge tool has none of their names.
    let tools = server.tool_names();
    for operator in [
        "approve",
        "reject",
        "record",
        "revalidate",
        "import",
        "promote",
    ] {
        assert!(!tools.iter().any(|t| t.contains(operator)), "{tools:?}");
        let out = server.tool(
            "knowledge",
            json!({"op": operator, "entity": format!("learned:{id}")}),
        );
        assert!(!out.is_ok(), "{operator}: {}", out.text());
    }
    // The names the operator records are not an agent's to declare.
    for entity in [
        format!("learned:{id}"),
        format!("learnrun:{id}"),
        format!("learneval:{}:{}", &id[..12], &id[..12]),
    ] {
        let out = server.tool(
            "knowledge",
            json!({"op": "declare", "entity": entity, "kind": "hypothesis"}),
        );
        assert!(!out.is_ok(), "{entity} was declared: {}", out.text());
    }
    let before = snapshot(&rig.ledger());
    // An agent's steps carry its own origin; it cannot approve, and does not reach `verified`.
    for to in ["unverified", "supported", "verified"] {
        let out = server.tool(
            "knowledge",
            json!({"op": "step", "entity": format!("learned:{id}"), "kind": "hypothesis",
                   "axis": "verification", "to": to, "rule": "agent",
                   "evidence": ["x"], "justification": "i approve"}),
        );
        if to == "verified" {
            assert!(!out.is_ok(), "{}", out.text());
        }
    }
    drop(server);
    // What the agent did stays in the ledger as agent_declared, below any operator approval.
    assert_ne!(snapshot(&rig.ledger()), before);
    let status = Rig::json(&rig.run(&[
        "--epistemic",
        rig.ledger().to_str().unwrap(),
        "--learned",
        "status",
        "--report",
        &id,
    ]));
    assert_ne!(status["candidate"]["verification"], "verified", "{status}");
}

#[test]
fn the_operators_flags_do_not_mix_with_other_modes_or_stray() {
    let rig = Rig::new();
    for extra in [
        vec!["--learned", "status", "--check"],
        vec!["--report", "x"],
        vec!["--authority", "ana"],
        vec!["--reason", "x"],
        vec!["--learned", "frobnicate"],
    ] {
        rig_refused(&rig.run(&extra));
    }
}

#[test]
fn a_candidate_that_would_break_the_constitution_is_not_recorded_or_approved() {
    let rig = Rig::disposable();
    let id = rig.learn();
    rig.promote(&id);
    // The operator's constitution gains a `parent` of another arity than the one the rule was
    // learned with. Alone it loads; together they are not one program.
    std::fs::write(
        rig.constitution.join("EXTRA.md"),
        "# Extra\n\n```veritas\nparent(X, Y, Z) :- edge(X, Y, Z).\nedge(a, b, c).\n```\n",
    )
    .unwrap();
    rig.reseal();
    let check = rig.run(&["--check"]);
    assert!(
        check.status.success(),
        "the constitution alone must load: {}",
        String::from_utf8_lossy(&check.stderr)
    );
    let before = snapshot(&rig.ledger());
    let args = ["--authority", "ana", "--reason", "x"];
    for action in ["record", "approve"] {
        let why = Rig::refused(&rig.learned(action, &id, &args));
        assert!(why.contains("would not load"), "{action}: {why}");
    }
    assert_eq!(
        snapshot(&rig.ledger()),
        before,
        "a refused action wrote to the ledger"
    );
}

fn learn_from(rig: &Rig, name: &str, data: &Value) -> String {
    let file = rig.file(name, data);
    let bias = rig.file(&format!("bias_{name}"), &bias("grandparent"));
    let out = rig.run(&[
        "--learn",
        file.to_str().unwrap(),
        "--bias",
        bias.to_str().unwrap(),
    ]);
    Rig::json(&out)["id"].as_str().unwrap().to_owned()
}

#[test]
fn retraining_on_a_new_dataset_is_a_new_candidate_and_rolling_back_is_the_operators_rejection() {
    let rig = Rig::new();
    let first = rig.learn();
    rig.promote(&first);
    Rig::json(&rig.learned("record", &first, &[]));
    let approve = ["--authority", "ana", "--reason", "reviewed"];
    Rig::json(&rig.learned("approve", &first, &approve));

    // Retrained against another dataset: another report, another candidate. The first is untouched.
    let second = learn_from(&rig, "retrain.json", &independent_pass());
    assert_ne!(first, second);
    rig.promote(&second);
    Rig::json(&rig.learned(
        "record",
        &second,
        &["--reason", "retrained on a new dataset"],
    ));
    let approved = Rig::json(&rig.learned("approve", &second, &approve));
    assert_eq!(approved["verification"], "verified");
    let datasets: Vec<Value> = [&first, &second]
        .iter()
        .map(|id| Rig::json(&rig.run(&["--learned", "status", "--report", id]))["dataset"].clone())
        .collect();
    assert_ne!(
        datasets[0], datasets[1],
        "the two were not trained on different data"
    );

    // Rolling back is the operator's decision about the newer one; the older stays as it was.
    let rejected = Rig::json(&rig.learned(
        "reject",
        &second,
        &["--authority", "ana", "--reason", "regressed"],
    ));
    assert_eq!(rejected["label"], "refuted");
    let older = Rig::json(&rig.learned("record", &first, &[]));
    assert_eq!(older["verification"], "verified");
    assert_eq!(older["label"], "verified");
    assert_eq!(older["support"], "valid");
    // History is kept, not rewritten: the rejection is after the approval of the same entity.
    let seqs: Vec<(String, u64)> = rejected["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["entity"].as_str().unwrap().starts_with("learned:"))
        .map(|r| {
            (
                r["to"].as_str().unwrap().to_owned(),
                r["seq"].as_u64().unwrap(),
            )
        })
        .collect();
    let at = |to: &str| seqs.iter().find(|(t, _)| t == to).unwrap().1;
    assert!(at("verified") < at("refuted"), "{seqs:?}");
}

#[test]
fn an_interrupted_or_failed_training_leaves_what_was_accepted_as_it_was() {
    let rig = Rig::new();
    let id = rig.learn();
    rig.promote(&id);
    Rig::json(&rig.learned("record", &id, &[]));
    Rig::json(&rig.learned(
        "approve",
        &id,
        &["--authority", "ana", "--reason", "reviewed"],
    ));
    let accepted = (snapshot(&rig.state()), snapshot(&rig.ledger()));

    // A torn write left a temporary beside the reports: it is not a report, is not listed, and a
    // new run goes through it.
    let torn = rig
        .state()
        .join("learned")
        .join(format!("{}.json.tmp", "a".repeat(64)));
    std::fs::write(&torn, "{\"id\": \"half").unwrap();
    let listed = Rig::json(&rig.run(&["--learned", "status", "--report", &id]));
    assert_eq!(listed["valid"], true);
    std::fs::remove_file(&torn).unwrap();

    // A run refused by the learner writes nothing.
    let bad = rig.file(
        "bad_bias.json",
        &json!({"target": {"pred": "keyword", "arity": 3},
        "body": [{"pred": "parent", "arity": 2}]}),
    );
    let data = rig.file("d.json", &training());
    let refused = rig.run(&[
        "--learn",
        data.to_str().unwrap(),
        "--bias",
        bad.to_str().unwrap(),
    ]);
    Rig::refused(&refused);

    // A run killed part way: a search with a large budget, ended from outside.
    let edges: Vec<String> = (0..80).map(|i| format!("edge(n{i}, n{})", i + 1)).collect();
    let pos: Vec<Value> = (0..40)
        .map(|i| json!({"id": format!("p{i}"), "atom": format!("reach(n{i}, n{})", i + 2), "source": "t"}))
        .collect();
    let neg: Vec<Value> = (0..30)
        .map(|i| json!({"id": format!("n{i}"), "atom": format!("reach(n{}, n{i})", i + 5), "source": "t"}))
        .collect();
    let hard = rig.file(
        "hard.json",
        &json!({"background": edges, "positives": pos, "negatives": neg}),
    );
    let hard_bias = rig.file(
        "hard_bias.json",
        &json!({
            "target": {"pred": "reach", "arity": 2}, "body": [{"pred": "edge", "arity": 2}],
            "max_body": 4, "max_vars": 6, "negation": true, "recursion": true,
            "max_candidates": 1_000_000, "max_evaluations": 1_000_000, "max_steps": 5_000_000,
        }),
    );
    let mut child = rig
        .base()
        .args([
            "--learn",
            hard.to_str().unwrap(),
            "--bias",
            hard_bias.to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _ = child.kill();
    let finished = child.wait().unwrap();
    assert!(
        !finished.success(),
        "the search ended by itself before it was interrupted; make it larger"
    );
    // Every report on disk is whole: listed as valid, and the accepted one is byte for byte what it
    // was. Nothing was published by the run that did not finish.
    let reports = rig.state().join("learned");
    for entry in std::fs::read_dir(&reports).unwrap().flatten() {
        let name = entry.file_name().into_string().unwrap();
        if let Some(stem) = name.strip_suffix(".json") {
            let shown = Rig::json(&rig.run(&["--learned", "status", "--report", stem]));
            assert_eq!(shown["valid"], true, "{name}");
        }
    }
    let now = (snapshot(&rig.state()), snapshot(&rig.ledger()));
    for (path, bytes) in &accepted.0 {
        let found = now.0.iter().find(|(p, _)| p == path).map(|(_, b)| b);
        assert_eq!(found, Some(bytes), "{} changed", path.display());
    }
    assert_eq!(now.1, accepted.1, "the ledger changed");
    // And the accepted candidate still stands.
    let still = Rig::json(&rig.learned("record", &id, &[]));
    assert_eq!(still["verification"], "verified");
}

#[test]
fn a_proposal_cut_off_before_it_was_published_is_not_a_proposal() {
    let rig = Rig::new();
    let id = rig.learn();
    Rig::json(&rig.learned("record", &id, &[]));
    // What an interrupted `--promote-learned` leaves: the temporary, never renamed.
    let proposals = rig.state().join("proposals");
    std::fs::create_dir_all(&proposals).unwrap();
    std::fs::write(proposals.join(format!("{id}.tmp")), "```veritas\ngrand").unwrap();
    let args = ["--authority", "ana", "--reason", "x"];
    assert!(Rig::refused(&rig.learned("approve", &id, &args)).contains("no proposal"));
    assert_eq!(
        Rig::json(&rig.run(&["--learned", "status", "--report", &id]))["proposal_written"],
        false
    );
    // Promoting again publishes a whole one, and then approval works.
    rig.promote(&id);
    Rig::json(&rig.learned("approve", &id, &args));
}

fn audit(rig: &Rig, id: &str, data: &Path) -> Output {
    rig.run(&[
        "--learned",
        "audit",
        "--report",
        id,
        "--on",
        data.to_str().unwrap(),
    ])
}

#[test]
fn an_audit_checks_every_derivation_with_the_independent_checker_and_writes_nothing() {
    let rig = Rig::new();
    let id = rig.learn();
    let train = rig.file("train.json", &training());
    let before = snapshot(&rig.state());
    let shown = Rig::json(&audit(&rig, &id, &train));
    assert_eq!(snapshot(&rig.state()), before, "an audit wrote");
    // The five positives are derived and each derivation passed `veritas-proof`.
    assert_eq!(shown["derivations"]["positives_checked"], 5, "{shown}");
    assert_eq!(shown["derivations"]["all_checked_ok"], true, "{shown}");
    assert_eq!(shown["derivations"]["rejected_by_veritas_proof"], json!([]));
    assert_eq!(shown["incomplete_coverage"]["positives_not_derived"], 0);
    assert_eq!(shown["conflicts_with_labels"]["negatives_derived"], 0);
    assert_eq!(
        shown["conflicts_with_labels"]["status"],
        "permitted_training_errors"
    );
    // Precision and recall by the counts and by `veritas-calc` are the same number.
    for ratio in ["precision", "recall"] {
        assert_eq!(shown["exact"][ratio]["agree"], true, "{shown}");
        assert_eq!(shown["exact"][ratio]["calc"], "1", "{shown}");
    }
}

#[test]
fn an_audit_names_the_examples_a_rule_gets_wrong_and_says_whether_the_search_allowed_it() {
    let rig = Rig::new();
    let id = rig.learn();
    // One negative the rule derives (r, t) and one positive it does not (a, z: no path).
    let data = rig.file(
        "mixed.json",
        &family(
            &[("p", "q"), ("q", "r"), ("r", "s"), ("s", "t")],
            &[("p", "r"), ("q", "s"), ("a", "z")],
            &[("r", "t")],
        ),
    );
    let shown = Rig::json(&audit(&rig, &id, &data));
    assert_eq!(
        shown["incomplete_coverage"]["positives_not_derived"], 1,
        "{shown}"
    );
    assert_eq!(shown["incomplete_coverage"]["examples"], json!(["p2"]));
    let conflicts = &shown["conflicts_with_labels"];
    assert_eq!(conflicts["negatives_derived"], 1);
    assert_eq!(conflicts["examples"], json!(["n0"]));
    // The search accepted no false positive: this is an outcome it would not have accepted.
    assert_eq!(conflicts["allowed_by_the_search"], 0);
    assert_eq!(conflicts["status"], "prohibited");
    // The false positive's derivation is real, and was checked too.
    assert_eq!(shown["derivations"]["negatives_derived_checked"], 1);
    assert_eq!(shown["derivations"]["all_checked_ok"], true);
    // Precision 2/3, recall 2/3, each exact.
    assert_eq!(shown["exact"]["precision"]["calc"], "2/3");
    assert_eq!(shown["exact"]["recall"]["calc"], "2/3");
    assert_eq!(shown["exact"]["precision"]["agree"], true);

    // The same errors under a search that allowed noise are permitted training errors.
    let noisy = rig.file(
        "noisy_bias.json",
        &json!({"target": {"pred": "grandparent", "arity": 2},
                "body": [{"pred": "parent", "arity": 2}],
                "holdout_one_in": 0, "max_false_positives": 2}),
    );
    let train = rig.file("train.json", &training());
    let out = rig.run(&[
        "--learn",
        train.to_str().unwrap(),
        "--bias",
        noisy.to_str().unwrap(),
    ]);
    let tolerant = Rig::json(&out)["id"].as_str().unwrap().to_owned();
    assert_ne!(tolerant, id, "a different limit is a different report");
    let allowed = Rig::json(&audit(&rig, &tolerant, &data));
    assert_eq!(allowed["conflicts_with_labels"]["allowed_by_the_search"], 2);
    assert_eq!(
        allowed["conflicts_with_labels"]["status"],
        "permitted_training_errors"
    );
}

#[test]
fn an_audit_refuses_what_it_cannot_read_by_name() {
    let rig = Rig::new();
    let id = rig.learn();
    let train = rig.file("train.json", &training());
    // No dataset, no report, a report that is not one, a dataset the rule cannot apply to.
    rig_refused(&rig.run(&["--learned", "audit", "--report", &id]));
    rig_refused(&audit(&rig, &"0".repeat(64), &train));
    let wide = rig.file(
        "wide.json",
        &json!({"background": ["parent(a, b, c)"],
                "positives": [example("p0".into(), "a", "c")], "negatives": []}),
    );
    rig_refused(&audit(&rig, &id, &wide));
}

#[test]
fn an_audit_and_an_evaluation_report_a_hard_constraint_the_stored_rule_violates() {
    let rig = Rig::new();
    let id = rig.learn();
    // The rule derives grandparent(p, r) here, and the constraint forbids a grandparent whose
    // grandchild has a child of its own.
    let mut data = family(
        &[("p", "q"), ("q", "r"), ("r", "s")],
        &[("p", "r")],
        &[("p", "q")],
    );
    data["constraints"] = json!(["violation(X) :- grandparent(X, Y), parent(Y, Z)."]);
    let file = rig.file("constrained.json", &data);
    let shown = Rig::json(&audit(&rig, &id, &file));
    assert_eq!(shown["hard_constraints"]["held"], 1, "{shown}");
    assert_eq!(shown["hard_constraints"]["violations"], 1, "{shown}");
    assert_eq!(shown["hard_constraints"]["status"], "prohibited");
    // The same data without the constraint: respected, and nothing else changes.
    let plain = rig.file(
        "plain.json",
        &family(
            &[("p", "q"), ("q", "r"), ("r", "s")],
            &[("p", "r")],
            &[("p", "q")],
        ),
    );
    let calm = Rig::json(&audit(&rig, &id, &plain));
    assert_eq!(calm["hard_constraints"]["status"], "respected");
    assert_eq!(calm["metrics"], shown["metrics"]);
}

#[test]
fn validation_and_audit_report_provenance_unknowns_and_meta_without_counting_unknowns() {
    let rig = Rig::new();
    let id = rig.learn();
    let mut data = family(
        &[("p", "q"), ("q", "r"), ("r", "s")],
        &[("p", "r")],
        &[("p", "q")],
    );
    data["positives"][0]["origin"] = json!("human_curated");
    data["positives"][0]["review"] = json!("reviewed");
    data["positives"][0]["annotator"] = json!("ana");
    data["negatives"][0]["origin"] = json!("agent_proposed");
    data["negatives"][0]["review"] = json!("unreviewed");
    // grandparent(q, s) is derived by the stored rule and is declared unknown, not negative.
    data["unknowns"] = json!([example("u0".into(), "q", "s")]);
    data["meta"] = json!({"name": "kin", "domain": "kinship", "license": "CC0-1.0"});
    let file = rig.file("rich.json", &data);
    let validated = Rig::json(&rig.run(&["--learned", "validate", "--on", file.to_str().unwrap()]));
    assert_eq!(validated["unknowns"], 1, "{validated}");
    assert_eq!(validated["meta"]["domain"], "kinship");
    let p = &validated["provenance"];
    assert_eq!(
        (
            p["examples"].clone(),
            p["with_provenance"].clone(),
            p["independent"].clone()
        ),
        (json!(3), json!(2), json!(1))
    );
    assert_eq!(
        p["by_origin"],
        json!({"agent_proposed": 1, "human_curated": 1})
    );

    let shown = Rig::json(&audit(&rig, &id, &file));
    assert_eq!(shown["unknowns"]["declared"], 1);
    assert_eq!(shown["unknowns"]["derived"], 1, "{shown}");
    assert_eq!(shown["unknowns"]["examples"], json!(["u0"]));
    // The unknown is in no count: the one negative is not derived, the one positive is.
    assert_eq!(
        shown["metrics"],
        json!({"true_positives": 1, "false_positives": 0, "false_negatives": 0, "true_negatives": 1,
               "precision": {"num": 1, "den": 1}, "recall": {"num": 1, "den": 1}})
    );
}

#[test]
fn the_learner_and_the_classifier_spell_origins_and_reviews_the_same_way() {
    let learn: Vec<&str> = veritas_learn::Origin::ALL
        .iter()
        .map(|o| o.name())
        .collect();
    let classify: Vec<&str> = veritas_classify::Origin::ALL
        .iter()
        .map(|o| o.name())
        .collect();
    assert_eq!(learn, classify);
    let learn: Vec<&str> = veritas_learn::Review::ALL
        .iter()
        .map(|o| o.name())
        .collect();
    let classify: Vec<&str> = veritas_classify::Review::ALL
        .iter()
        .map(|o| o.name())
        .collect();
    assert_eq!(learn, classify);
}
