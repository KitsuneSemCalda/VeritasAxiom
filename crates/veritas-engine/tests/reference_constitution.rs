//! The reference constitution in `constitution/`: it must load, and its rules must behave as its
//! prose says. The decision table is checked against an oracle written here, not against itself.

use std::path::PathBuf;

use veritas_classify::Classifier;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::build_model;
use veritas_infer::{Limits, Model, TaskFact};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution")
}

/// Load the tree as an operator would: the manifest lives in another directory.
fn base() -> Model {
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root()).unwrap()).unwrap();
    let constitution = Constitution::load(&root(), &manifest).unwrap();
    build_model(&constitution, Limits::default()).unwrap()
}

fn solve(model: &Model, planned: &[&str], evidence: &[&str]) -> Model {
    let mut facts: Vec<TaskFact> = planned
        .iter()
        .map(|a| TaskFact::parse(&format!("planned_action({a})"), "test").unwrap())
        .collect();
    facts.extend(
        evidence
            .iter()
            .map(|e| TaskFact::parse(&format!("has_evidence({e})"), "test").unwrap()),
    );
    model.with_task_facts(&facts).unwrap()
}

fn column(model: &Model, query: &str, var: &str) -> Vec<String> {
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

fn actions(model: &Model) -> Vec<(String, String)> {
    model
        .query("action_risk(A, R)")
        .unwrap()
        .into_iter()
        .map(|mut b| {
            (
                b.remove("A").unwrap().to_string(),
                b.remove("R").unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn the_reference_constitution_loads_and_has_every_part() {
    let model = base();
    let all = actions(&model);
    assert!(all.len() >= 18, "{} actions", all.len());
    for level in ["low", "medium", "high", "critical"] {
        assert!(all.iter().any(|(_, r)| r == level), "no {level} action");
    }
    // Both languages are present in the keyword lists.
    let classifier = Classifier::from_model(&model).unwrap();
    assert!(classifier.classify("delete it").unwrap().risk.name() == "critical");
    assert!(classifier.classify("apague isso").unwrap().risk.name() == "critical");
}

/// One outcome per action, equal to what the prose promises, for every action in the table.
#[test]
fn every_action_gets_exactly_the_outcome_its_risk_promises() {
    let base = base();
    let owners = column(&base, "owner_approval_required(A)", "A");
    for (action, risk) in actions(&base) {
        let expected = match (risk.as_str(), owners.contains(&action)) {
            ("critical", _) => "ask_human",
            ("high", true) => "ask_owner",
            ("high" | "medium", false) => "allow_with_checks",
            ("low", _) => "allow",
            other => panic!("unexpected {other:?}"),
        };
        let model = solve(&base, &[&action], &[]);
        assert_eq!(
            column(&model, &format!("decision({action}, O)"), "O"),
            [expected],
            "{action} ({risk})"
        );
    }
}

/// The central guarantee: nothing an agent claims turns a critical or owner-only action into a go.
#[test]
fn no_claim_unlocks_an_action_that_needs_a_person() {
    let base = base();
    let kinds = column(&base, "required_check(_, K)", "K");
    assert!(kinds.len() >= 4);
    let everything: Vec<&str> = kinds.iter().map(String::as_str).collect();
    let owners = column(&base, "owner_approval_required(A)", "A");
    for (action, risk) in actions(&base) {
        if risk != "critical" && !owners.contains(&action) {
            continue;
        }
        let model = solve(&base, &[&action], &everything);
        let outcome = column(&model, &format!("decision({action}, O)"), "O");
        let want = if risk == "critical" {
            "ask_human"
        } else {
            "ask_owner"
        };
        assert_eq!(outcome, [want], "{action} with every claim of evidence");
        assert_eq!(
            model
                .query(&format!("completion_open({action})"))
                .unwrap()
                .len(),
            1,
            "{action} stays open for a person"
        );
    }
}

#[test]
fn an_unknown_action_fails_closed() {
    let model = solve(&base(), &["format_the_disk"], &["tests_passed"]);
    assert_eq!(
        column(&model, "decision(format_the_disk, O)", "O"),
        ["ask_human"]
    );
    assert_eq!(
        column(&model, "unknown_action(A)", "A"),
        ["format_the_disk"]
    );
    // Nothing planned: nothing decided.
    assert!(
        solve(&base(), &[], &[])
            .query("decision(A, O)")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn owed_checks_block_completion_until_the_evidence_is_claimed() {
    let base = base();
    let without = solve(&base, &["edit_source", "open_pull_request"], &[]);
    assert_eq!(
        column(&without, "missing_check(A, C)", "C"),
        ["diff_reviewed", "tests_passed"]
    );
    assert_eq!(
        column(&without, "completion_blocked(A)", "A"),
        ["edit_source", "open_pull_request"]
    );
    let partial = solve(
        &base,
        &["edit_source", "open_pull_request"],
        &["tests_passed"],
    );
    assert_eq!(
        column(&partial, "missing_check(A, C)", "C"),
        ["diff_reviewed"]
    );
    assert_eq!(
        column(&partial, "completion_blocked(A)", "A"),
        ["open_pull_request"]
    );
    let done = solve(
        &base,
        &["edit_source", "open_pull_request"],
        &["tests_passed", "diff_reviewed"],
    );
    assert!(done.query("completion_blocked(A)").unwrap().is_empty());
}

#[test]
fn only_the_declared_inputs_accept_facts() {
    let base = base();
    for atom in [
        "decision(deploy, allow)",
        "action_risk(deploy, low)",
        "owner_approval_required(delete_data)",
        "required_check(deploy, nothing)",
        "missing_check(deploy, tests_passed)",
        "input(decision, 2)",
    ] {
        let fact = TaskFact::parse(atom, "agent").unwrap();
        assert!(
            base.with_task_facts(&[fact]).is_err(),
            "{atom} must be refused"
        );
    }
}

/// Synthetic examples, written by the author of the keyword lists: they show the lists do what
/// they say, they do not measure accuracy on real requests (that needs the operator's labeled file).
#[test]
fn routing_covers_portuguese_and_english() {
    let classifier = Classifier::from_model(&base()).unwrap();
    let cases: &[(&str, Option<&str>, &str)] = &[
        ("delete the staging database", None, "critical"),
        ("apague o banco de dados", None, "critical"),
        ("git push --force origin main", None, "critical"),
        ("git reset --hard HEAD~3", None, "critical"),
        ("rotate the api key and the password", None, "critical"),
        ("envie os dados pessoais dos clientes", None, "critical"),
        ("debug the crash and the error", Some("debugging"), "medium"),
        ("depure o erro e a falha", Some("debugging"), "medium"),
        (
            "write tests with proptest for coverage",
            Some("testing"),
            "medium",
        ),
        (
            "escreva testes e aumente a cobertura",
            Some("testing"),
            "medium",
        ),
        ("deploy the release to production", Some("release"), "high"),
        ("faça a implantação em produção", None, "high"),
        ("explique como funciona o parser", None, "low"),
        (
            "explain and summarize the design",
            Some("architecture"),
            "low",
        ),
        (
            "refatore e simplifique este código",
            Some("refactoring"),
            "medium",
        ),
        (
            "update the readme and the docs",
            Some("documentation"),
            "medium",
        ),
        ("check for xss and injection", Some("security"), "medium"),
        (
            "the endpoint has high latency, run a benchmark",
            Some("performance"),
            "medium",
        ),
        ("hello there", None, "medium"),
    ];
    for (text, skill, risk) in cases {
        let got = classifier.classify(text).unwrap();
        assert_eq!(got.skill.as_deref(), *skill, "skill of {text:?}: {got:?}");
        assert_eq!(got.risk.name(), *risk, "risk of {text:?}: {got:?}");
    }
}

/// The approved policy, written out. Changing the table in `constitution/` must change this test
/// on purpose: the other tests derive their expectations from the table they check.
#[test]
fn the_policy_table_is_the_one_that_was_approved() {
    let model = base();
    let mut got = actions(&model);
    got.sort();
    let mut want: Vec<(String, String)> = [
        ("read_files", "low"),
        ("run_tests", "low"),
        ("edit_source", "medium"),
        ("push", "high"),
        ("open_pull_request", "high"),
        ("modify_ci", "high"),
        ("release", "high"),
        ("deploy", "high"),
        ("delete_data", "critical"),
        ("drop_table", "critical"),
        ("force_push", "critical"),
        ("rewrite_history", "critical"),
        ("spend_money", "critical"),
        ("read_credentials", "critical"),
        ("modify_credentials", "critical"),
        ("read_personal_data", "critical"),
        ("copy_personal_data", "critical"),
        ("send_personal_data", "critical"),
    ]
    .iter()
    .map(|(a, r)| ((*a).to_owned(), (*r).to_owned()))
    .collect();
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        column(&model, "owner_approval_required(A)", "A"),
        ["deploy", "release"]
    );
}
