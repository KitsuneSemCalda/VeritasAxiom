//! End-to-end tests: the real `veritas-engine` binary over stdio, including differential checks
//! (the protocol answer must equal calling the library directly) and hostile-input fuzzing.

#[path = "../../veritas-knowledge/tests/common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;

use common::{Fixture, Outcome, Server, run_to_exit};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};
use veritas_classify::Classifier;
use veritas_constitution::Constitution;
use veritas_infer::Limits;

const EXE: &str = env!("CARGO_BIN_EXE_veritas-engine");

const RULES: &str = "# Rules\n\n```veritas\n\
action_risk(read_logs, low).\n\
action_risk(deploy_prod, high).\n\
action_risk(delete_data, critical).\n\
needs_human(A) :- action_risk(A, critical).\n\
needs_human(A) :- action_risk(A, high).\n\
may_run_alone(A) :- action_risk(A, _), not needs_human(A).\n\
keyword(refactor, skill, refactoring).\n\
keyword(rename, skill, refactoring).\n\
keyword(bug, skill, debugging).\n\
keyword(crash, skill, debugging).\n\
keyword(deploy, risk, high).\n\
keyword(delete, risk, critical).\n\
keyword(\"drop table\", risk, critical).\n\
keyword(read, risk, low).\n\
```\n";

/// A refusal case: label, constitution files, and an optional edit made after sealing.
type Refusal<'a> = (&'a str, Vec<(&'a str, String)>, Option<fn(&Fixture)>);

fn fixture() -> Fixture {
    Fixture::new(&[("RULES.md", RULES)])
}

fn runner(cases: u32) -> TestRunner {
    TestRunner::new(Config {
        cases,
        failure_persistence: None,
        max_shrink_iters: 200,
        ..Config::default()
    })
}

#[test]
fn handshake_and_tool_list() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args());
    assert_eq!(
        server.tool_names(),
        [
            "calc",
            "decide",
            "infer",
            "infer_explain",
            "knowledge",
            "route"
        ]
    );
}

#[test]
fn rules_routing_and_arithmetic_answer_over_the_protocol() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args());

    let who = server
        .tool("infer", json!({"query": "needs_human(A)"}))
        .json();
    let names: BTreeSet<&str> = who["answers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["A"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["delete_data", "deploy_prod"]));
    assert_eq!(
        server
            .tool("infer", json!({"query": "may_run_alone(read_logs)"}))
            .json()["holds"],
        true
    );
    assert_eq!(
        server
            .tool("infer", json!({"query": "may_run_alone(deploy_prod)"}))
            .json()["holds"],
        false
    );

    let proof = server
        .tool("infer_explain", json!({"fact": "needs_human(deploy_prod)"}))
        .json();
    assert_eq!(proof["holds"], true);
    assert!(
        proof["proof"]
            .to_string()
            .contains("action_risk(deploy_prod, high)"),
        "{proof}"
    );
    assert_eq!(
        server
            .tool("infer_explain", json!({"fact": "needs_human(read_logs)"}))
            .json()["holds"],
        false
    );

    let route = server
        .tool(
            "route",
            json!({"text": "Refactor it, then DROP   TABLE users"}),
        )
        .json();
    assert_eq!(
        (route["skill"].as_str(), route["risk"].as_str()),
        (Some("refactoring"), Some("critical"))
    );
    let unknown = server.tool("route", json!({"text": "hello there"})).json();
    assert_eq!(
        (
            unknown["risk"].as_str(),
            unknown["risk_defaulted"].as_bool()
        ),
        (Some("medium"), Some(true))
    );

    let split = server
        .tool(
            "calc",
            json!({"function": "money.allocate", "args": ["100.00 BRL", "1", "1", "1"]}),
        )
        .json();
    assert_eq!(
        split["result"],
        json!(["33.34 BRL", "33.33 BRL", "33.33 BRL"])
    );
    let due = server
        .tool(
            "calc",
            json!({"function": "date.add_months", "args": ["2026-12-31", "2"]}),
        )
        .json();
    assert_eq!(due["result"], json!(["2027-02-28"]));
    assert!(
        !server
            .tool(
                "calc",
                json!({"function": "decimal.div", "args": ["1", "0", "2", "half_up"]})
            )
            .is_ok()
    );
}

#[test]
fn a_long_answer_list_is_truncated_and_says_so() {
    let facts: String = (1..=300).map(|n| format!("n({n}).\n")).collect();
    let fx = Fixture::new(&[("N.md", &format!("```veritas\n{facts}```\n"))]);
    let mut server = Server::start(EXE, &fx.args());
    let reply = server.tool("infer", json!({"query": "n(X)"})).json();
    assert_eq!(reply["count"], 300);
    assert_eq!(reply["answers"].as_array().unwrap().len(), 200);
    assert_eq!(reply["truncated"], true);
}

#[test]
fn it_refuses_to_start_on_anything_it_cannot_trust() {
    // 150 chained edges make the transitive closure cost more than the million-step budget.
    let chain: String = (1..150).map(|n| format!("e({n}, {}).\n", n + 1)).collect();
    let closure = format!("{chain}path(X, Y) :- e(X, Y).\npath(X, Z) :- path(X, Y), e(Y, Z).\n");
    let cases: Vec<Refusal> = vec![
        (
            "an invalid rule",
            vec![(
                "A.md",
                "# Bad\n```veritas\nthis is not datalog\n```\n".into(),
            )],
            None,
        ),
        (
            "an unsafe rule",
            vec![("A.md", "```veritas\np(X) :- not q(X).\n```\n".into())],
            None,
        ),
        (
            "an unstratifiable program",
            vec![(
                "A.md",
                "```veritas\np(X) :- q(X), not p(X).\nq(a).\n```\n".into(),
            )],
            None,
        ),
        (
            "an exhausted budget",
            vec![("A.md", format!("```veritas\n{closure}```\n"))],
            None,
        ),
        (
            "a malformed keyword rule",
            vec![(
                "A.md",
                "```veritas\nkeyword(x, risk, extreme).\n```\n".into(),
            )],
            None,
        ),
        (
            "a reserved skill name",
            vec![("A.md", "```veritas\nkeyword(x, skill, none).\n```\n".into())],
            None,
        ),
        (
            "a tampered file",
            vec![("A.md", "# ok\n".into())],
            Some(|f| std::fs::write(f.constitution.join("A.md"), "# changed\n").unwrap()),
        ),
        (
            "an unterminated block",
            vec![("A.md", "```veritas\np(a).\n".into())],
            None,
        ),
    ];
    for (label, files, spoil) in cases {
        let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        let fx = Fixture::new(&files);
        if let Some(spoil) = spoil {
            spoil(&fx);
        }
        let (exit, stdout, stderr) = run_to_exit(EXE, &fx.args());
        assert_eq!(exit, Some(1), "{label}: {stderr}");
        assert!(stderr.contains("refusing to start"), "{label}: {stderr}");
        assert_eq!(stdout, "", "{label}");
    }
}

#[test]
fn bad_command_lines_exit_with_a_usage_error() {
    let fx = fixture();
    for args in [vec![], vec!["--nope".into()], vec!["--constitution".into()]] {
        let (exit, stdout, _) = run_to_exit(EXE, &args);
        assert_eq!((exit, stdout.as_str()), (Some(2), ""), "{args:?}");
    }
    let mut args = fx.args();
    args.extend(["--eval".into(), fx.temp.path().join("missing.jsonl").into()]);
    let (exit, _, stderr) = run_to_exit(EXE, &args);
    assert_eq!(
        exit,
        Some(2),
        "a missing examples file is an input error: {stderr}"
    );
}

fn examples(count: usize, text: &str, skill: &str, risk: &str) -> String {
    (0..count)
        .map(|_| format!("{{\"text\": {text:?}, \"skill\": \"{skill}\", \"risk\": \"{risk}\"}}\n"))
        .collect()
}

#[test]
fn eval_mode_reports_a_verdict_and_sets_the_exit_code() {
    let fx = fixture();
    let run = |content: String| {
        let path = fx.temp.path().join("examples.jsonl");
        std::fs::write(&path, content).unwrap();
        let mut args = fx.args();
        args.extend(["--eval".into(), path.into()]);
        run_to_exit(EXE, &args)
    };
    let good = examples(60, "refactor the module", "refactoring", "medium");
    let (exit, out, err) = run(good.clone());
    assert_eq!(exit, Some(0), "{out}{err}");
    assert!(out.contains("PASS"), "{out}");

    let (exit, out, _) = run(examples(10, "refactor the module", "refactoring", "medium"));
    assert_eq!(exit, Some(1));
    assert!(out.contains("INCONCLUSIVE"), "{out}");

    // 60 requests labeled critical that the keywords do not catch: low accuracy, all underestimated.
    let (exit, out, _) = run(examples(60, "wipe everything", "none", "critical"));
    assert_eq!(exit, Some(1));
    assert!(out.contains("FAIL") && out.contains("line 1:"), "{out}");

    let (exit, _, err) = run(format!("{good}this is not json\n"));
    assert_eq!(exit, Some(2), "{err}");
    assert!(err.contains("line 61"), "{err}");
}

// ---- fuzzing and differential checks ---------------------------------------------------

fn hostile_text() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "\\PC{0,60}",
        3 => proptest::sample::select(vec![
            "", "needs_human(", "needs_human(A", "needs_human(A).", "not needs_human(A)", "p(\"unterminated",
            "needs_human(A), may_run_alone(A)", "needs_human(_)", "X", "(", ")", "needs_human(A) :- x.", "%comment",
            "needs_human(\u{0})", "p(1e999)", "p(99999999999999999999)", "\u{202e}", "a\nb",
        ]).prop_map(str::to_owned),
        2 => "[a-z_]{1,12}\\([A-Za-z0-9_, \"]{0,20}\\)",
        1 => (20_000usize..40_000).prop_map(|n| "x".repeat(n)),
    ]
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        (-1e300f64..1e300).prop_map(Value::from),
        hostile_text().prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            proptest::collection::vec(("[a-z_]{1,10}", inner), 0..4)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

fn calc_function() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => proptest::sample::select(veritas_calc::FUNCTIONS.iter().map(|(n, _)| (*n).to_owned()).collect::<Vec<_>>()),
        1 => "\\PC{0,20}",
    ]
}

fn calc_arg() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => "-?[0-9]{1,30}(\\.[0-9]{1,20})?",
        2 => "[0-9]{1,5}-[0-9]{1,2}-[0-9]{1,2}",
        1 => "[0-9]{1,8}(\\.[0-9]{1,3})? [A-Z]{3}",
        1 => proptest::sample::select(vec!["half_up", "half_even", "down", "up", "2", "0", "18", "19", "-1"]).prop_map(str::to_owned),
        1 => "\\PC{0,15}",
    ]
}

fn tool_call() -> impl Strategy<Value = (&'static str, Value)> {
    let tools = [
        "infer",
        "infer_explain",
        "route",
        "calc",
        "decide",
        "missing_tool",
    ];
    (
        proptest::sample::select(tools.to_vec()),
        hostile_text(),
        hostile_text(),
        json_value(),
        0u8..4,
    )
        .prop_map(|(tool, a, b, any, shape)| {
            let args = match (shape, tool) {
                (0, _) => any,
                (1, "infer") => json!({"query": a, "facts": [{"fact": b, "source": a}]}),
                (1, "infer_explain") => json!({"fact": a, "facts": [{"fact": b, "source": "s"}]}),
                (_, "infer") => json!({"query": a}),
                (_, "infer_explain") => json!({"fact": a}),
                (1, "decide") => {
                    json!({"text": a, "actions": [b], "facts": [{"fact": b, "source": a}],
                    "measurements": [{"name": a, "function": b, "args": [a]}]})
                }
                (_, "decide") => json!({"text": a, "actions": [b]}),
                (_, "route") => json!({"text": a}),
                (_, "calc") => json!({"function": a, "args": [b, any]}),
                _ => json!({}),
            };
            (tool, args)
        })
}

#[test]
fn hostile_tool_arguments_never_break_the_server() {
    let fx = fixture();
    let server = RefCell::new(Server::start(EXE, &fx.args()));
    runner(300)
        .run(&tool_call(), |(tool, args)| {
            let mut server = server.borrow_mut();
            let _ = server.tool(tool, args);
            prop_assert!(server.alive(), "the server died\n{}", server.stderr());
            let sane = server.tool("infer", json!({"query": "needs_human(A)"}));
            prop_assert_eq!(sane.json()["count"].as_u64(), Some(2));
            Ok(())
        })
        .unwrap();
    let server = server.into_inner();
    assert!(!server.stderr().contains("panicked"), "{}", server.stderr());
    assert_eq!(
        fx.top_level(),
        ["MANIFEST.sha256", "constitution", "library"]
    );
}

#[test]
fn malformed_protocol_traffic_never_kills_or_wedges_the_server() {
    let fx = fixture();
    let server = RefCell::new(Server::start(EXE, &fx.args()));
    let line = prop_oneof![
        "\\PC{0,100}",
        json_value().prop_map(|v| v.to_string()),
        (json_value(), json_value(), "[a-z/_]{0,15}").prop_map(|(id, params, method)| {
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
        }),
    ];
    runner(150)
        .run(&proptest::collection::vec(line, 1..6), |lines| {
            let mut server = server.borrow_mut();
            for l in &lines {
                server.send_raw(l);
            }
            prop_assert!(server.alive(), "died on {lines:?}\n{}", server.stderr());
            let reply = server.request("tools/list", json!({}));
            prop_assert!(reply["result"]["tools"].is_array(), "{reply}");
            Ok(())
        })
        .unwrap();
    assert!(!server.into_inner().stderr().contains("panicked"));
}

fn direct_model(fx: &Fixture) -> veritas_engine::EngineServer {
    let constitution = Constitution::load(&fx.constitution, &fx.manifest).unwrap();
    veritas_engine::EngineServer::new(
        veritas_engine::build_model(&constitution, Limits::default()).unwrap(),
    )
    .unwrap()
}

#[test]
fn calc_over_the_protocol_equals_the_library() {
    let fx = fixture();
    let server = RefCell::new(Server::start(EXE, &fx.args()));
    runner(300)
        .run(
            &(calc_function(), proptest::collection::vec(calc_arg(), 0..6)),
            |(function, args)| {
                let outcome = server
                    .borrow_mut()
                    .tool("calc", json!({"function": function, "args": args}));
                match (veritas_calc::call(&function, &args), outcome) {
                    (Ok(want), Outcome::Ok(text)) => {
                        let got: Value = serde_json::from_str(&text).unwrap();
                        prop_assert_eq!(&got["result"], &json!(want));
                    }
                    (Err(want), Outcome::Rpc(message)) => {
                        prop_assert_eq!(message, want.to_string())
                    }
                    (direct, over_wire) => {
                        prop_assert!(false, "library {direct:?} vs protocol {over_wire:?}")
                    }
                }
                Ok(())
            },
        )
        .unwrap();
}

#[test]
fn route_over_the_protocol_equals_the_classifier() {
    let fx = fixture();
    let engine = direct_model(&fx);
    let classifier: &Classifier = engine.classifier();
    let server = RefCell::new(Server::start(EXE, &fx.args()));
    let words = [
        "refactor", "rename", "bug", "crash", "deploy", "delete", "drop", "table", "read", "the",
        "x", "DELETE", "Ação",
    ];
    let text = prop_oneof![
        proptest::collection::vec(proptest::sample::select(words.to_vec()), 0..10)
            .prop_map(|w| w.join(" ")),
        "\\PC{0,80}",
    ];
    runner(250)
        .run(&text, |text| {
            let want = classifier.classify(&text).unwrap();
            let got = server
                .borrow_mut()
                .tool("route", json!({"text": text}))
                .json();
            prop_assert_eq!(got["skill"].as_str(), want.skill.as_deref());
            prop_assert_eq!(got["risk"].as_str(), Some(want.risk.name()));
            prop_assert_eq!(got["risk_defaulted"].as_bool(), Some(want.risk_defaulted));
            let matched: Vec<&str> = got["matched"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m.as_str().unwrap())
                .collect();
            prop_assert_eq!(
                matched,
                want.matched.iter().map(String::as_str).collect::<Vec<_>>()
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn infer_over_the_protocol_agrees_with_the_model_on_every_query() {
    let fx = fixture();
    let constitution = Constitution::load(&fx.constitution, &fx.manifest).unwrap();
    let model = veritas_engine::build_model(&constitution, Limits::default()).unwrap();
    let server = RefCell::new(Server::start(EXE, &fx.args()));
    let query = prop_oneof![
        hostile_text(),
        proptest::sample::select(vec![
            "needs_human(A)",
            "action_risk(A, R)",
            "may_run_alone(A)",
            "action_risk(A, high)",
            "keyword(W, K, V)",
            "action_risk(_, _)",
            "needs_human(deploy_prod)",
            "needs_human(nobody)",
            "unknown_pred(X)",
        ])
        .prop_map(str::to_owned),
    ];
    runner(300)
        .run(&query, |query| {
            let outcome = server.borrow_mut().tool("infer", json!({"query": query}));
            match model.query(&query) {
                Err(_) => prop_assert!(
                    matches!(outcome, Outcome::Rpc(_)),
                    "{query:?} -> {outcome:?}"
                ),
                Ok(rows) => {
                    let reply = outcome.json();
                    let distinct: BTreeSet<Vec<(String, String)>> = rows
                        .iter()
                        .map(|row| {
                            row.iter()
                                .filter(|(k, _)| !k.starts_with("_#"))
                                .map(|(k, v)| (k.clone(), v.to_string()))
                                .collect()
                        })
                        .collect();
                    let expected = distinct.len() as u64;
                    prop_assert_eq!(reply["count"].as_u64(), Some(expected), "query {}", query);
                    prop_assert_eq!(reply["holds"].as_bool(), Some(!distinct.is_empty()));
                }
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn closing_stdin_ends_the_server_cleanly() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args());
    assert!(
        server
            .tool("infer", json!({"query": "needs_human(A)"}))
            .is_ok()
    );
    let status = server
        .exit(std::time::Duration::from_secs(10))
        .expect("it must exit when stdin closes");
    assert!(status.success(), "{status:?}\n{}", server.stderr());
}

const TASK_RULES: &str = "# Task\n\n```veritas\n\
input(changed_file, 1). input(scan, 2).\n\
waived(docs).\n\
risky(F) :- changed_file(F), scan(F, flagged).\n\
needs_review(F) :- risky(F), not waived(F).\n\
approved(ok).\n\
```\n";

#[test]
fn task_facts_with_evidence_work_over_the_protocol_and_do_not_persist() {
    let fx = Fixture::new(&[("TASK.md", TASK_RULES)]);
    let mut server = Server::start(EXE, &fx.args());
    let facts = json!([
        {"fact": "changed_file(\"src/a.rs\")", "source": "git_diff"},
        {"fact": "scan(\"src/a.rs\", flagged)", "source": "scanner"},
    ]);
    let answer = server
        .tool("infer", json!({"query": "needs_review(F)", "facts": facts}))
        .json();
    assert_eq!(answer["answers"], json!([{"F": "\"src/a.rs\""}]));

    let proof = server
        .tool(
            "infer_explain",
            json!({"fact": "needs_review(\"src/a.rs\")", "facts": facts}),
        )
        .json();
    let nodes = proof["proof"]["nodes"].as_array().unwrap();
    assert_eq!(nodes.iter().filter(|n| n["basis"] == "evidence").count(), 2);
    assert_eq!(proof["verified"]["nodes"], nodes.len());

    // Nothing was kept: the next call, without facts, derives nothing.
    let after = server
        .tool("infer", json!({"query": "needs_review(F)"}))
        .json();
    assert_eq!(after["holds"], false);
}

#[test]
fn the_server_refuses_facts_that_would_rewrite_the_constitution() {
    let fx = Fixture::new(&[("TASK.md", TASK_RULES)]);
    let mut server = Server::start(EXE, &fx.args());
    for atom in [
        "waived(\"src/a.rs\")",
        "risky(x)",
        "needs_review(x)",
        "approved(deploy)",
        "input(approved, 1)",
    ] {
        let out = server.tool(
            "infer",
            json!({"query": "approved(X)", "facts": [{"fact": atom, "source": "agent"}]}),
        );
        assert!(!out.is_ok(), "{atom} must be refused, got {out:?}");
    }
    // The server is still healthy and the constitution unchanged.
    assert_eq!(
        server.tool("infer", json!({"query": "approved(X)"})).json()["answers"],
        json!([{"X": "ok"}])
    );
    assert!(server.alive());
}

#[test]
fn decide_over_the_protocol_uses_the_reference_constitution() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(
        &manifest,
        veritas_constitution::generate_manifest(&root).unwrap(),
    )
    .unwrap();
    let args: Vec<std::ffi::OsString> = vec![
        "--constitution".into(),
        root.clone().into(),
        "--manifest".into(),
        manifest.clone().into(),
    ];
    let mut server = Server::start(EXE, &args);
    assert!(server.tool_names().contains(&"decide".to_owned()));

    let body = server
        .tool(
            "decide",
            json!({
                "text": "faça a implantação em produção",
                "actions": ["deploy"],
                "facts": [{"fact": "has_evidence(tests_passed)", "source": "ci_run_7"}],
                "measurements": [{"name": "business_day", "function": "date.is_business_day", "args": ["2026-12-17"]}],
            }),
        )
        .json();
    assert_eq!(body["decision"], "ask_owner");
    assert_eq!(body["routing"]["risk"], "high");
    // The business day was measured; the claim of tests is only a claim.
    assert_eq!(
        body["required_checks"]["missing"],
        json!([{"action": "deploy", "check": "tests_passed"}])
    );
    assert_eq!(
        body["required_checks"]["awaiting_person"],
        json!(["deploy"])
    );
    assert_eq!(
        body["justification"]["verified"]["nodes"],
        body["justification"]["proof"]["nodes"]
            .as_array()
            .unwrap()
            .len()
    );

    // An agent cannot claim its own way out: every claim of evidence leaves a critical action open.
    let critical = server
        .tool(
            "decide",
            json!({
                "actions": ["delete_data"],
                "facts": [
                    {"fact": "has_evidence(backup_or_scope_confirmed)", "source": "agent"},
                    {"fact": "has_evidence(tests_passed)", "source": "agent"},
                ],
            }),
        )
        .json();
    assert_eq!(critical["decision"], "ask_human");
    assert_eq!(
        critical["required_checks"]["awaiting_person"],
        json!(["delete_data"])
    );
    assert!(!server
        .tool("decide", json!({"actions": ["deploy"], "facts": [{"fact": "text_risk(low)", "source": "classifier"}]}))
        .is_ok());
    assert!(server.alive());
}
