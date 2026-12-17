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
        }))
        .await
        .unwrap();
    let body = text(&result);
    assert_eq!(body["holds"], true);
    assert_eq!(body["answers"], json!([{"X": "deploy"}]));
    let safe = server
        .infer(Parameters(InferArgs {
            query: "safe(X)".into(),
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
                    query: query.into()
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
                fact: "risk(X, critical)".into()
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
        }))
        .await
        .unwrap();
    let body = text(&result);
    assert_eq!(body["count"], 2);
    assert_eq!(body["answers"], json!([{"X": "a"}, {"X": "d"}]));
}
