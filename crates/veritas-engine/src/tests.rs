use std::path::PathBuf;

use super::*;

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
