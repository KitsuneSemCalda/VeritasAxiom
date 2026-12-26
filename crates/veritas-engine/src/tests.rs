use std::path::PathBuf;

use super::*;
use crate::decide::constant;

struct Sealed {
    dir: tempfile::TempDir,
    manifest_dir: tempfile::TempDir,
}

impl Sealed {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let manifest_dir = tempfile::tempdir().unwrap();
        let manifest = veritas_constitution::generate_manifest(dir.path()).unwrap();
        std::fs::write(manifest_dir.path().join("MANIFEST.sha256"), manifest).unwrap();
        Self { dir, manifest_dir }
    }

    fn constitution(&self) -> Constitution {
        let manifest: PathBuf = self.manifest_dir.path().join("MANIFEST.sha256");
        Constitution::load(self.dir.path(), &manifest).unwrap()
    }
}

const RULES: &str = "# Risk\n\n```veritas\nrequest(deploy). request(read).\ndestructive(deploy).\n```\n\n\
## Routing\n\n```veritas\nrisk(X, critical) :- request(X), destructive(X).\n\
safe(X) :- request(X), not destructive(X).\n```\n";

fn server() -> (EngineServer, Sealed) {
    let sealed = Sealed::new(&[("RISK.md", RULES)]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    (EngineServer::new(model).unwrap(), sealed)
}

fn text(result: &CallToolResult) -> Json {
    let value = serde_json::to_value(result).unwrap();
    serde_json::from_str(value["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn blocks_from_different_sections_form_one_program() {
    let (server, _keep) = server();
    let result = server
        .infer(Parameters(InferArgs {
            query: "risk(X, critical)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let body = text(&result);
    assert_eq!(body["holds"], true);
    assert_eq!(body["answers"], json!([{"X": "deploy"}]));
    let safe = server
        .infer(Parameters(InferArgs {
            query: "safe(X)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(text(&safe)["answers"], json!([{"X": "read"}]));
}

#[tokio::test]
async fn explain_returns_the_proof_and_false_for_unknown_facts() {
    let (server, _keep) = server();
    let proof = server
        .infer_explain(Parameters(ExplainArgs {
            fact: "risk(deploy, critical)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let body = text(&proof);
    assert_eq!(body["holds"], true);
    let nodes = body["proof"]["nodes"].as_array().unwrap();
    let root = &nodes[body["proof"]["root"].as_u64().unwrap() as usize];
    assert_eq!(root["fact"], "risk(deploy, critical)");
    assert_eq!(root["basis"], "rule");
    let first = root["premises"][0].as_u64().unwrap() as usize;
    assert_eq!(nodes[first]["fact"], "request(deploy)");
    let none = server
        .infer_explain(Parameters(ExplainArgs {
            fact: "risk(read, critical)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(text(&none), json!({"holds": false}));
}

#[tokio::test]
async fn malformed_queries_are_invalid_params_not_crashes() {
    let (server, _keep) = server();
    for query in ["", "risk(", "Risk(X)", "risk(X) extra", "a. b."] {
        assert!(
            server
                .infer(Parameters(InferArgs {
                    query: query.into(),
                    ..Default::default()
                }))
                .await
                .is_err(),
            "{query:?} must be refused"
        );
    }
    // explain needs a ground atom.
    assert!(
        server
            .infer_explain(Parameters(ExplainArgs {
                fact: "risk(X, critical)".into(),
                ..Default::default()
            }))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_large_answer_set_is_cut_and_flagged() {
    let facts: String = (0..MAX_ANSWERS + 5).map(|i| format!("n({i}).\n")).collect();
    let sealed = Sealed::new(&[("N.md", &format!("# N\n\n```veritas\n{facts}```\n"))]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    let result = EngineServer::new(model)
        .unwrap()
        .infer(Parameters(InferArgs {
            query: "n(X)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let body = text(&result);
    assert_eq!(body["answers"].as_array().unwrap().len(), MAX_ANSWERS);
    assert_eq!(body["count"], MAX_ANSWERS + 5);
    assert_eq!(body["truncated"], true);
}

#[test]
fn an_invalid_block_is_named_and_stops_the_build() {
    let sealed = Sealed::new(&[(
        "BAD.md",
        "# Ok\n\n```veritas\np(a).\n```\n\n## Broken\n\n```veritas\nq(X).\n```\n",
    )]);
    match build_model(&sealed.constitution(), Limits::default()) {
        Err(EngineError::Block { section, file, .. }) => {
            assert_eq!(section, "BAD#broken");
            assert_eq!(file, "BAD.md");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn problems_that_only_exist_across_blocks_are_refused() {
    let arity = Sealed::new(&[
        ("A.md", "# A\n```veritas\np(a).\n```\n"),
        ("B.md", "# B\n```veritas\np(a, b).\n```\n"),
    ]);
    assert!(matches!(
        build_model(&arity.constitution(), Limits::default()),
        Err(EngineError::Program(InferError::Arity { .. }))
    ));
    let cycle = Sealed::new(&[
        (
            "A.md",
            "# A\n```veritas\nq(a).\np(X) :- q(X), not r(X).\n```\n",
        ),
        ("B.md", "# B\n```veritas\nr(X) :- q(X), not p(X).\n```\n"),
    ]);
    assert!(matches!(
        build_model(&cycle.constitution(), Limits::default()),
        Err(EngineError::Program(InferError::NotStratifiable { .. }))
    ));
}

#[test]
fn a_budget_overrun_stops_the_build() {
    let sealed = Sealed::new(&[(
        "P.md",
        "# P\n```veritas\ne(a, b). e(b, c). e(c, d).\npath(X, Y) :- e(X, Y).\npath(X, Z) :- path(X, Y), e(Y, Z).\n```\n",
    )]);
    assert!(matches!(
        build_model(&sealed.constitution(), Limits { max_steps: 5 }),
        Err(EngineError::Program(InferError::BudgetExceeded {
            steps: 5
        }))
    ));
}

#[test]
fn a_constitution_without_rules_builds_an_empty_model() {
    let sealed = Sealed::new(&[("A.md", "# Just prose\n")]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    assert!(model.query("anything(X)").unwrap().is_empty());
}

#[tokio::test]
async fn calc_returns_exact_results_and_refuses_bad_calls() {
    let (server, _keep) = server();
    let run = |function: &str, args: &[&str]| {
        server.calc(Parameters(CalcArgs {
            function: function.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        }))
    };
    assert_eq!(
        text(&run("decimal.add", &["0.1", "0.2"]).await.unwrap()),
        json!({"result": ["0.3"]})
    );
    assert_eq!(
        text(
            &run("money.allocate", &["100.00 BRL", "1", "1", "1"])
                .await
                .unwrap()
        ),
        json!({"result": ["33.34 BRL", "33.33 BRL", "33.33 BRL"]})
    );
    assert!(run("decimal.div", &["1", "0", "2", "down"]).await.is_err());
    assert!(run("nope", &[]).await.is_err());
    assert!(run("money.add", &["1.00 BRL", "1.00 USD"]).await.is_err());
}

#[test]
fn the_instructions_list_every_calc_function() {
    let text = instructions();
    for (name, _) in veritas_calc::FUNCTIONS {
        assert!(text.contains(name), "{name} missing from the instructions");
    }
}

const KEYWORDS: &str = "# K\n```veritas\nkeyword(refactor, skill, refactoring).\nkeyword(delete, risk, critical).\n```\n";

async fn routed(request: &str) -> Json {
    let sealed = Sealed::new(&[("K.md", KEYWORDS)]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    let server = EngineServer::new(model).unwrap();
    let result = server
        .route(Parameters(RouteArgs {
            text: request.into(),
            include: Vec::new(),
            exclude: Vec::new(),
        }))
        .await
        .unwrap();
    text(&result)
}

#[tokio::test]
async fn route_reports_skill_risk_and_matches() {
    let body = routed("Refactor it, then delete the old file").await;
    assert_eq!(body["skill"], "refactoring");
    assert_eq!(body["risk"], "critical");
    assert_eq!(body["risk_defaulted"], false);
    assert_eq!(body["matched"], json!(["delete", "refactor"]));
    let unknown = routed("hello").await;
    assert_eq!(unknown["skill"], Json::Null);
    assert_eq!(unknown["risk"], "medium");
    assert_eq!(unknown["risk_defaulted"], true);
}

#[test]
fn a_malformed_keyword_rule_stops_the_server_from_building() {
    let sealed = Sealed::new(&[("K.md", "# K\n```veritas\nkeyword(x, risk, extreme).\n```\n")]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    assert!(matches!(
        EngineServer::new(model),
        Err(EngineError::Classify(_))
    ));
}

#[test]
fn the_report_renders_a_verdict_and_the_mismatches() {
    let sealed = Sealed::new(&[("K.md", KEYWORDS)]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    let server = EngineServer::new(model).unwrap();
    let examples = veritas_classify::parse_examples(
        "{\"text\": \"delete it\", \"skill\": \"none\", \"risk\": \"high\"}\n",
    )
    .unwrap();
    let report = veritas_classify::evaluate(server.classifier(), &examples).unwrap();
    let (text, passed) = render_report(&report, Thresholds::default());
    assert!(!passed);
    assert!(
        text.contains("line 1: skill None -> None, risk high -> critical"),
        "{text}"
    );
    assert!(text.contains("INCONCLUSIVE"), "{text}");
}

#[tokio::test]
async fn anonymous_variables_do_not_duplicate_answers() {
    let sealed = Sealed::new(&[(
        "P.md",
        "# P\n```veritas\nparent(a, b). parent(a, c). parent(d, e).\n```\n",
    )]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    let result = EngineServer::new(model)
        .unwrap()
        .infer(Parameters(InferArgs {
            query: "parent(X, _)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    let body = text(&result);
    assert_eq!(body["count"], 2);
    assert_eq!(body["answers"], json!([{"X": "a"}, {"X": "d"}]));
}

const TASK_RULES: &str = "# Task\n\n```veritas\n\
input(changed_file, 1). input(scan, 2).\n\
waived(docs).\n\
risky(F) :- changed_file(F), scan(F, flagged).\n\
needs_review(F) :- risky(F), not waived(F).\n\
approved(ok).\n\
blocked(X) :- changed_file(X), not approved(X).\n\
```\n";

fn task_server() -> (EngineServer, Sealed) {
    let sealed = Sealed::new(&[("TASK.md", TASK_RULES)]);
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    (EngineServer::new(model).unwrap(), sealed)
}

fn facts(items: &[(&str, &str)]) -> Vec<FactArg> {
    items
        .iter()
        .map(|(fact, source)| FactArg {
            fact: (*fact).into(),
            source: (*source).into(),
        })
        .collect()
}

#[tokio::test]
async fn task_facts_drive_an_answer_for_one_call_only() {
    let (server, _keep) = task_server();
    let with = server
        .infer(Parameters(InferArgs {
            query: "needs_review(F)".into(),
            facts: facts(&[
                ("changed_file(\"src/a.rs\")", "git_diff"),
                ("scan(\"src/a.rs\", flagged)", "scanner"),
            ]),
        }))
        .await
        .unwrap();
    assert_eq!(text(&with)["answers"], json!([{"F": "\"src/a.rs\""}]));
    // The next call has no memory of them.
    let without = server
        .infer(Parameters(InferArgs {
            query: "needs_review(F)".into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(text(&without)["holds"], false);
}

#[tokio::test]
async fn the_proof_shows_the_evidence_and_is_marked_verified() {
    let (server, _keep) = task_server();
    let result = server
        .infer_explain(Parameters(ExplainArgs {
            fact: "needs_review(\"src/a.rs\")".into(),
            facts: facts(&[
                ("changed_file(\"src/a.rs\")", "git_diff"),
                ("scan(\"src/a.rs\", flagged)", "scanner"),
            ]),
        }))
        .await
        .unwrap();
    let body = text(&result);
    let nodes = body["proof"]["nodes"].as_array().unwrap();
    let evidence: Vec<&Json> = nodes.iter().filter(|n| n["basis"] == "evidence").collect();
    assert_eq!(evidence.len(), 2);
    assert!(evidence.iter().all(|n| n["source_verified"] == false));
    assert!(evidence.iter().any(|n| n["source"] == "git_diff"));
    assert_eq!(body["verified"]["nodes"], nodes.len());
    assert_eq!(
        body["verified"]["negations_confirmed_against_model"],
        json!(["waived(\"src/a.rs\")"])
    );
    // What the independent checker did not establish is said, not left to the key's name.
    let scope = body["verified"]["independence"].as_str().unwrap();
    assert!(
        scope.contains("only against the model that produced"),
        "{scope}"
    );
    assert!(scope.contains("label nobody verified"), "{scope}");
}

#[tokio::test]
async fn an_agent_cannot_assert_what_the_constitution_defines() {
    let (server, _keep) = task_server();
    // `approved` is a constitution fact, `risky` is derived, `waived` is a fact: none is an input.
    for atom in [
        "approved(deploy)",
        "waived(\"src/a.rs\")",
        "risky(\"src/a.rs\")",
        "needs_review(x)",
        "input(approved, 1)",
        "nothing_declared(1)",
    ] {
        let refused = server
            .infer(Parameters(InferArgs {
                query: "blocked(X)".into(),
                facts: facts(&[(atom, "agent")]),
            }))
            .await;
        assert!(refused.is_err(), "{atom} must be refused");
    }
}

#[tokio::test]
async fn task_facts_are_validated_before_they_are_used() {
    let (server, _keep) = task_server();
    let long = format!("changed_file(\"{}\")", "x".repeat(MAX_FACT_BYTES));
    let many: Vec<FactArg> = (0..=MAX_TASK_FACTS)
        .map(|i| FactArg {
            fact: format!("changed_file({i})"),
            source: "s".into(),
        })
        .collect();
    let cases: Vec<Vec<FactArg>> = vec![
        facts(&[("changed_file(X)", "s")]),              // not ground
        facts(&[("changed_file(a, b)", "s")]),           // wrong arity
        facts(&[("changed_file(a). scan(a, b).", "s")]), // two atoms
        facts(&[("changed_file(a)", "")]),               // no source
        facts(&[("changed_file(a)", "two\nlines")]),     // control character
        facts(&[(long.as_str(), "s")]),                  // too long
        many,                                            // too many
    ];
    for case in cases {
        let refused = server
            .infer(Parameters(InferArgs {
                query: "blocked(X)".into(),
                facts: case,
            }))
            .await;
        assert!(refused.is_err());
    }
}

/// Every way of damaging a real proof is refused by the checker: it is not only a rubber stamp.
#[tokio::test]
async fn damaging_a_real_proof_is_always_caught() {
    use veritas_proof::{Basis as B, Graph, verify};
    let (_server, sealed) = task_server();
    let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
    let task = [
        TaskFact::parse("changed_file(\"src/a.rs\")", "git_diff").unwrap(),
        TaskFact::parse("scan(\"src/a.rs\", flagged)", "scanner").unwrap(),
    ];
    let model = model.with_task_facts(&task).unwrap();
    let graph = model
        .explain("needs_review(\"src/a.rs\")")
        .unwrap()
        .unwrap();
    let (rules, good) = checker_inputs(&model, &graph);
    verify(&rules, &good).unwrap();

    let mut damaged: Vec<(String, Graph)> = Vec::new();
    for (id, node) in good.nodes.iter().enumerate() {
        let mut g = good.clone();
        g.nodes[id].args.push("extra".into());
        damaged.push((format!("node {id}: extra argument"), g));
        let mut g = good.clone();
        g.nodes[id].args[0] = format!("{}x", g.nodes[id].args[0]);
        damaged.push((format!("node {id}: changed argument"), g));
        let mut g = good.clone();
        g.nodes[id].pred.push('x');
        damaged.push((format!("node {id}: renamed predicate"), g));
        match &node.basis {
            B::Asserted => {
                let mut g = good.clone();
                g.nodes[id].basis = B::Evidence {
                    source: "forged".into(),
                    sha256: "0".repeat(64),
                };
                damaged.push((format!("node {id}: asserted turned into evidence"), g));
            }
            B::Evidence { .. } => {
                let mut g = good.clone();
                if let B::Evidence { sha256, .. } = &mut g.nodes[id].basis {
                    sha256.replace_range(0..1, if sha256.starts_with('0') { "1" } else { "0" });
                }
                damaged.push((format!("node {id}: edited hash"), g));
                let mut g = good.clone();
                g.nodes[id].basis = B::Asserted;
                damaged.push((format!("node {id}: evidence claimed as asserted"), g));
            }
            B::Rule {
                premises, absent, ..
            } => {
                let mut g = good.clone();
                if let B::Rule { rule, .. } = &mut g.nodes[id].basis {
                    *rule += 1;
                }
                damaged.push((format!("node {id}: other rule"), g));
                let mut g = good.clone();
                if let B::Rule { premises, .. } = &mut g.nodes[id].basis {
                    premises.pop();
                }
                damaged.push((format!("node {id}: dropped premise"), g));
                if absent.len() == 1 {
                    let mut g = good.clone();
                    if let B::Rule { absent, .. } = &mut g.nodes[id].basis {
                        absent[0] = "waived(other)".into();
                    }
                    damaged.push((format!("node {id}: other absence"), g));
                }
                if premises.len() == 2 {
                    let mut g = good.clone();
                    if let B::Rule { premises, .. } = &mut g.nodes[id].basis {
                        premises.swap(0, 1);
                    }
                    damaged.push((format!("node {id}: swapped premises"), g));
                }
            }
        }
    }
    assert!(
        damaged.len() >= 20,
        "the sweep must cover the proof: {}",
        damaged.len()
    );
    for (what, graph) in damaged {
        assert!(verify(&rules, &graph).is_err(), "{what} was accepted");
    }
}

/// The checker accepts the proof of every fact the model derives, not only a hand-picked one.
#[tokio::test]
async fn every_derived_fact_has_a_proof_the_checker_accepts() {
    let (_server, sealed) = task_server();
    let model = build_model(&sealed.constitution(), Limits::default())
        .unwrap()
        .with_task_facts(&[
            TaskFact::parse("changed_file(\"src/a.rs\")", "git_diff").unwrap(),
            TaskFact::parse("changed_file(docs)", "git_diff").unwrap(),
            TaskFact::parse("scan(\"src/a.rs\", flagged)", "scanner").unwrap(),
            TaskFact::parse("scan(docs, flagged)", "scanner").unwrap(),
        ])
        .unwrap();
    let mut checked = 0;
    for (pred, arity) in [
        ("changed_file", 1),
        ("scan", 2),
        ("waived", 1),
        ("approved", 1),
        ("risky", 1),
        ("needs_review", 1),
        ("blocked", 1),
    ] {
        let vars: Vec<String> = (0..arity).map(|i| format!("V{i}")).collect();
        for binding in model
            .query(&format!("{pred}({})", vars.join(", ")))
            .unwrap()
        {
            let args: Vec<String> = vars.iter().map(|v| binding[v].to_string()).collect();
            let fact = format!("{pred}({})", args.join(", "));
            let graph = model.explain(&fact).unwrap().unwrap();
            check_proof(&model, &graph).unwrap_or_else(|e| panic!("{fact}: {e}"));
            checked += 1;
        }
    }
    assert!(checked >= 10, "only {checked} facts were checked");
}

// ---- decide, against the reference constitution --------------------------------------------

fn reference() -> EngineServer {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    let constitution = Constitution::load(&root, &manifest).unwrap();
    EngineServer::new(build_model(&constitution, Limits::default()).unwrap()).unwrap()
}

fn decide_args(text: Option<&str>, actions: &[&str]) -> DecideArgs {
    DecideArgs {
        text: text.map(str::to_owned),
        actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        ..Default::default()
    }
}

async fn decided(server: &EngineServer, args: DecideArgs) -> Json {
    text(&server.run_decide(args).unwrap())
}

fn proof_nodes(body: &Json) -> &Vec<Json> {
    body["justification"]["proof"]["nodes"].as_array().unwrap()
}

#[tokio::test]
async fn decide_combines_text_actions_and_the_table() {
    let server = reference();
    let body = decided(
        &server,
        decide_args(Some("delete the staging database"), &["edit_source"]),
    )
    .await;
    assert_eq!(body["decision"], "ask_human");
    assert_eq!(body["reasons"], json!(["text_risk_exceeds_actions"]));
    assert_eq!(body["routing"]["risk"], "critical");
    assert_eq!(
        body["per_action"],
        json!([{"action": "edit_source", "outcome": ["allow_with_checks"]}])
    );
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "edit_source", "check": "tests_passed"}])
    );
    assert_eq!(body["required_checks"]["awaiting_person"], json!([]));
    // The proof was checked, and the server marks what it computed itself.
    assert_eq!(
        body["justification"]["verified"]["nodes"],
        proof_nodes(&body).len()
    );
    let risk = proof_nodes(&body)
        .iter()
        .find(|n| n["fact"] == "text_risk(critical)")
        .expect("the proof shows the text risk");
    assert_eq!(risk["computed_by_server"], true);
    assert_eq!(risk["source"], "classifier");
    let action = proof_nodes(&body)
        .iter()
        .find(|n| n["fact"] == "planned_action(edit_source)")
        .expect("the proof shows the claimed action");
    assert_eq!(action["computed_by_server"], false);
}

#[tokio::test]
async fn decide_with_only_low_risk_actions_allows_and_has_no_routing() {
    let server = reference();
    let body = decided(&server, decide_args(None, &["read_files", "run_tests"])).await;
    assert_eq!(body["decision"], "allow");
    assert_eq!(body["routing"], Json::Null);
    assert_eq!(body["required_checks"]["missing"], json!([]));
}

#[tokio::test]
async fn decide_with_only_text_still_owes_the_actions() {
    let server = reference();
    let body = decided(&server, decide_args(Some("explique este parser"), &[])).await;
    assert_eq!(body["decision"], "allow_with_checks");
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "task", "check": "declare_planned_actions"}])
    );
    let risky = decided(&server, decide_args(Some("apague o banco de dados"), &[])).await;
    assert_eq!(risky["decision"], "ask_human");
    assert_eq!(
        risky["reasons"],
        json!(["risky_text_without_planned_actions"])
    );
}

#[tokio::test]
async fn decide_runs_measurements_exactly_and_marks_them_computed() {
    let server = reference();
    let mut args = decide_args(None, &["deploy"]);
    args.measurements = vec![MeasureArg {
        name: "business_day".into(),
        function: "date.is_business_day".into(),
        args: vec!["2026-12-17".into()], // a Thursday
    }];
    args.facts = facts(&[("has_evidence(tests_passed)", "ci_run_91")]);
    let body = decided(&server, args).await;
    assert_eq!(body["decision"], "ask_owner");
    assert_eq!(
        body["measured"],
        json!([{"name": "business_day", "function": "date.is_business_day", "result": "true"}])
    );
    // The measurement cleared the business day; the claim did not clear the tests, which only
    // the hook's own observation can.
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "deploy", "check": "tests_passed"}]),
        "tests claimed, business day measured"
    );
    assert_eq!(
        body["required_checks"]["awaiting_person"],
        json!(["deploy"])
    );

    // On a Saturday the same call leaves the check owed.
    let mut args = decide_args(None, &["deploy"]);
    args.measurements = vec![MeasureArg {
        name: "business_day".into(),
        function: "date.is_business_day".into(),
        args: vec!["2026-12-19".into()],
    }];
    let body = decided(&server, args).await;
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "deploy", "check": "business_day"}, {"action": "deploy", "check": "tests_passed"}])
    );
}

#[tokio::test]
async fn decide_fails_closed_on_an_unknown_action() {
    let server = reference();
    let body = decided(&server, decide_args(None, &["format_the_disk"])).await;
    assert_eq!(body["decision"], "ask_human");
    assert_eq!(body["per_action"][0]["outcome"], json!(["ask_human"]));
}

#[tokio::test]
async fn decide_keeps_nothing_between_calls() {
    let server = reference();
    let mut args = decide_args(None, &["modify_ci"]);
    args.facts = facts(&[("has_evidence(workflow_reviewed)", "me")]);
    assert_eq!(
        decided(&server, args).await["required_checks"]["missing"],
        json!([])
    );
    let again = decided(&server, decide_args(None, &["modify_ci"])).await;
    assert_eq!(
        again["required_checks"]["missing"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn decide_refuses_facts_that_would_forge_what_it_builds_itself() {
    let server = reference();
    for atom in [
        "text_risk(low)",
        "planned_action(read_files)",
        "measured(business_day, true)",
        "decision(deploy, allow)",
        "overall(allow)",
    ] {
        let mut args = decide_args(Some("delete everything"), &["deploy"]);
        args.facts = facts(&[(atom, "classifier")]);
        assert!(server.run_decide(args).is_err(), "{atom} must be refused");
    }
    // A convincing source label does not make a claim computed.
    let mut args = decide_args(None, &["edit_source"]);
    args.facts = facts(&[("has_evidence(tests_passed)", "calc:decimal.cmp")]);
    let body = decided(&server, args).await;
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "edit_source", "check": "tests_passed"}]),
        "a claim does not satisfy a check that needs a witness, whatever its label"
    );
}

/// Naming a result `business_day` is not enough: the name is bound to the function that may
/// produce it, and a claim in the evidence list is not a measurement either.
#[tokio::test]
async fn a_measurement_is_bound_to_the_function_allowed_to_produce_it() {
    let server = reference();
    let mut args = decide_args(None, &["deploy"]);
    args.measurements = vec![MeasureArg {
        name: "business_day".into(),
        function: "decimal.cmp".into(),
        args: vec!["1".into(), "1".into()],
    }];
    assert!(server.run_decide(args).is_err());
    let mut args = decide_args(None, &["deploy"]);
    args.facts = facts(&[("has_evidence(business_day)", "agent")]);
    let body = decided(&server, args).await;
    let missing = body["required_checks"]["missing"].to_string();
    assert!(missing.contains("business_day"), "{missing}");
}

#[tokio::test]
async fn decide_validates_every_argument() {
    let server = reference();
    let long = "a".repeat(65);
    let bad_actions: Vec<Vec<&str>> = vec![
        vec!["Deploy"],
        vec!["deploy now"],
        vec!["x), planned_action(read_files"],
        vec!["x, y"],
        vec!["\"deploy\""],
        vec![""],
        vec![long.as_str()],
    ];
    for actions in bad_actions {
        assert!(
            server.run_decide(decide_args(None, &actions)).is_err(),
            "{actions:?} must be refused"
        );
    }
    assert!(
        server.run_decide(decide_args(None, &[])).is_err(),
        "nothing to decide"
    );
    let many: Vec<String> = (0..=MAX_ACTIONS).map(|i| format!("a{i}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(server.run_decide(decide_args(None, &many)).is_err());

    let measure = |name: &str, function: &str, args: &[&str]| {
        let mut a = decide_args(None, &["deploy"]);
        a.measurements = vec![MeasureArg {
            name: name.into(),
            function: function.into(),
            args: args.iter().map(|s| (*s).to_owned()).collect(),
        }];
        a
    };
    for args in [
        measure("Business", "date.is_business_day", &["2026-12-17"]),
        measure("ok", "date.is_business_day", &["not a date"]),
        measure("ok", "no.such_function", &[]),
        measure("ok", "money.allocate", &["10.00 USD", "1", "1"]), // two results
    ] {
        assert!(server.run_decide(args).is_err());
    }
}

#[test]
fn calc_results_become_safe_datalog_constants() {
    assert_eq!(constant("1").unwrap(), "1");
    assert_eq!(constant("-7").unwrap(), "-7");
    assert_eq!(constant("true").unwrap(), "true");
    assert_eq!(constant("2026-12-31").unwrap(), "\"2026-12-31\"");
    assert_eq!(constant("33.34 USD").unwrap(), "\"33.34 USD\"");
    assert_eq!(constant("+5").unwrap(), "\"+5\"");
    assert_eq!(
        constant("99999999999999999999").unwrap(),
        "\"99999999999999999999\""
    );
    // Quotes and backslashes cannot end the string early and add a second fact.
    assert_eq!(constant("a\"b\\c").unwrap(), "\"a\\\"b\\\\c\"");
    assert!(constant("tab\there").is_err());
    let quoted = constant("x\"); evil(\"y").unwrap();
    assert!(TaskFact::parse(&format!("measured(n, {quoted})"), "t").is_ok());
}

/// An agent cannot guess the action vocabulary, so an unknown name comes back with the known ones.
#[tokio::test]
async fn decide_names_the_known_actions_when_one_is_unknown() {
    let server = reference();
    let body = decided(&server, decide_args(None, &["publish_it", "push"])).await;
    assert_eq!(body["decision"], "ask_human");
    assert_eq!(body["unknown_actions"], json!(["publish_it"]));
    let known = body["known_actions"].as_array().unwrap();
    assert!(known.contains(&json!("push")) && known.contains(&json!("edit_source")));
    let fine = decided(&server, decide_args(None, &["edit_source"])).await;
    assert_eq!(fine["unknown_actions"], json!([]));
    assert!(fine["known_actions"].is_null());
}

/// `commit` means `edit_source` and gets its answer; a guess that is not listed still asks.
#[tokio::test]
async fn decide_understands_the_names_an_agent_uses() {
    let server = reference();
    let body = decided(&server, decide_args(None, &["commit", "git_push"])).await;
    assert_eq!(
        body["aliased"],
        json!([{"requested": "commit", "as": "edit_source"}, {"requested": "git_push", "as": "push"}])
    );
    assert_eq!(body["unknown_actions"], json!([]));
    // The alias carries the checks of the action it names: a push is blocked until the tests ran.
    assert_eq!(body["decision"], "blocked_pending");
    let same = decided(&server, decide_args(None, &["edit_source", "push"])).await;
    assert_eq!(same["decision"], body["decision"]);
    assert_eq!(same["required_checks"], body["required_checks"]);
    let guess = decided(&server, decide_args(None, &["publish"])).await;
    assert_eq!(guess["decision"], "ask_human");
    // A name that could mean several things says which, and still asks: a hint decides nothing.
    assert_eq!(
        guess["did_you_mean"],
        json!({"publish": ["push", "release"]})
    );
    let unhinted = decided(&server, decide_args(None, &["frobnicate"])).await;
    assert_eq!(unhinted["did_you_mean"], json!({}));
    // Names that would parse as a variable or break the hint query never get that far: the
    // request itself is refused (the review suspected otherwise; this pins that it cannot happen).
    for odd in ["Publish", "_x", "a-b", "push)"] {
        let refused = server.run_decide(decide_args(None, &[odd]));
        assert!(refused.is_err(), "{odd}");
    }
}

/// A claim cannot clear a check that needs a witness, and the answer says so: which origins count.
#[tokio::test]
async fn decide_says_which_origins_can_satisfy_an_owed_check() {
    let server = reference();
    let body = decided(&server, decide_args(None, &["push", "deploy"])).await;
    assert_eq!(
        body["required_checks"]["accepted_origins"],
        json!({"business_day": ["computed"], "tests_passed": ["observed"]})
    );
    let none = decided(&server, decide_args(None, &["read_files"])).await;
    assert_eq!(none["required_checks"]["accepted_origins"], json!({}));
}

/// The cap on what `infer` returns is a display cap: exactly `MAX_ANSWERS` answers are all of them,
/// one more is cut and says so, and `count` is the real number either way.
#[tokio::test]
async fn the_answer_cap_is_exact_at_its_edge() {
    for (total, truncated) in [
        (MAX_ANSWERS - 1, false),
        (MAX_ANSWERS, false),
        (MAX_ANSWERS + 1, true),
    ] {
        let facts: String = (0..total).map(|i| format!("n({i}).\n")).collect();
        let sealed = Sealed::new(&[("N.md", &format!("# N\n\n```veritas\n{facts}```\n"))]);
        let model = build_model(&sealed.constitution(), Limits::default()).unwrap();
        let result = EngineServer::new(model)
            .unwrap()
            .infer(Parameters(InferArgs {
                query: "n(X)".into(),
                ..Default::default()
            }))
            .await
            .unwrap();
        let body = text(&result);
        assert_eq!(body["count"], total, "{total} facts");
        assert_eq!(
            body["answers"].as_array().unwrap().len(),
            total.min(MAX_ANSWERS),
            "{total} facts"
        );
        assert_eq!(body["truncated"], truncated, "{total} facts");
    }
}

// ---- the solver budget at the edge of a decision ----------------------------------------------

fn reference_constitution() -> Constitution {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    Constitution::load(&root, &manifest).unwrap()
}

/// What a decision does when the budget runs out after the rules were loaded. The rules fit in a
/// smaller budget than a call needs (its facts add work), so there is a budget on which the server
/// starts and the decision cannot be reached. It is then an error, never a decision made from a
/// partial model; one step more gives exactly the decision the default budget gives.
#[test]
fn a_decision_at_the_edge_of_its_budget_fails_closed_or_is_the_same_decision() {
    let constitution = reference_constitution();
    let decide_at = |steps: u64| -> Result<Json, String> {
        let model = build_model(&constitution, Limits { max_steps: steps })
            .map_err(|e| format!("startup: {e}"))?;
        let classifier = veritas_classify::Classifier::from_model(&model).unwrap();
        crate::decide::decide(
            &model,
            &classifier,
            crate::decide::DecideInput {
                actions: ["push".to_owned(), "deploy".to_owned()].into(),
                ..Default::default()
            },
        )
        .map_err(|e| format!("decide: {e:?}"))
    };
    // The smallest budget that starts, and the smallest on which the decision succeeds.
    let smallest = |works: &dyn Fn(u64) -> bool| {
        let (mut low, mut high) = (0u64, Limits::default().max_steps);
        assert!(works(high), "the default budget must work");
        while low + 1 < high {
            let middle = (low + high) / 2;
            if works(middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        high
    };
    let starts = smallest(&|steps| build_model(&constitution, Limits { max_steps: steps }).is_ok());
    let decides = smallest(&|steps| decide_at(steps).is_ok());
    assert!(
        starts < decides,
        "a call adds work to the rules ({starts} to start, {decides} to decide)"
    );

    let default = decide_at(Limits::default().max_steps).unwrap();
    assert_eq!(decide_at(decides).unwrap(), default);
    for steps in [starts, decides - 1] {
        let error = decide_at(steps).unwrap_err();
        assert!(
            error.starts_with("decide:") && error.contains("budget"),
            "{steps} steps: {error}"
        );
    }
}

// ---- the tree state offered as an observation -----------------------------------------------

fn decide_with_tree(model: &veritas_infer::Model) -> Result<Json, crate::decide::DecideError> {
    let classifier = veritas_classify::Classifier::from_model(model).unwrap();
    crate::decide::decide(
        model,
        &classifier,
        crate::decide::DecideInput {
            actions: ["edit_source".to_owned()].into(),
            observed: vec![
                TaskFact::computed("observed_evidence(tests_passed)", "hook:observed").unwrap(),
                TaskFact::computed("observed_tree(not_compared)", "hook:observed").unwrap(),
            ],
            ..Default::default()
        },
    )
}

/// The tree state is offered to every decision, but a constitution that never declared it as an
/// input is not changed by it: the fact is dropped, not an error and not a new way to decide.
#[test]
fn the_tree_state_is_ignored_unless_the_constitution_declares_it() {
    let reference = reference();
    assert!(!reference.model().knows("observed_tree"));
    assert!(decide_with_tree(reference.model()).is_ok());
}

/// A constitution that declares `observed_tree/1` receives it, and the rules can use it.
#[test]
fn the_tree_state_reaches_a_constitution_that_declares_it() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let copy = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&root).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "md") {
            std::fs::copy(entry.path(), copy.path().join(entry.file_name())).unwrap();
        }
    }
    let extra = "# Tree\n\n```veritas\ninput(observed_tree, 1).\n```\n";
    let mut principles = std::fs::read_to_string(copy.path().join("PRINCIPLES.md")).unwrap();
    principles.push('\n');
    principles.push_str(extra);
    std::fs::write(copy.path().join("PRINCIPLES.md"), principles).unwrap();
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(copy.path()).unwrap(),
    )
    .unwrap();
    let constitution = Constitution::load(copy.path(), &manifest).unwrap();
    let model = build_model(&constitution, Limits::default()).unwrap();
    assert!(model.knows("observed_tree"));
    assert!(decide_with_tree(&model).is_ok());
}

/// A decision whose proof the independent checker refuses is an error with no outcome in it, not
/// the outcome the rules reached: the same call with an accepting checker gives that outcome.
#[test]
fn a_decision_whose_proof_the_checker_refuses_names_no_outcome() {
    let constitution = reference_constitution();
    let model = build_model(&constitution, Limits::default()).unwrap();
    let classifier = veritas_classify::Classifier::from_model(&model).unwrap();
    let input = || crate::decide::DecideInput {
        actions: ["deploy".to_owned()].into(),
        ..Default::default()
    };
    let refuse = |_: &Model, _: &veritas_infer::ProofGraph| Err("no".to_owned());
    let refused = crate::decide::decide_checked(&model, &classifier, input(), refuse);
    let Err(crate::decide::DecideError::Internal(why)) = refused else {
        panic!("a refused proof still gave {refused:?}");
    };
    assert!(why.contains("proof rejected: no"), "{why}");
    let plain = crate::decide::decide(&model, &classifier, input()).unwrap();
    assert_ne!(plain["decision"], Json::Null);
}
