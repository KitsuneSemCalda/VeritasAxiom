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
            "constitution_get",
            "decide",
            "infer",
            "infer_explain",
            "knowledge",
            "library_query",
            "library_write",
            "route",
            "skill_get"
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
    // A cross product of 1500 nodes needs 2.25 million pairs, more than the million-step budget
    // whatever the join order or index: the second literal shares no variable with the first. (A
    // chain of 150 edges used to do this, until joins looked tuples up by their first argument.)
    let nodes: String = (1..=1500).map(|n| format!("n({n}).\n")).collect();
    let closure = format!("{nodes}pair(X, Y) :- n(X), n(Y).\n");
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
            // The server refuses what does not parse and what names no known predicate or arity.
            let known = model.check_atom(&query).and_then(|()| model.query(&query));
            match known {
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

// ---- connecting to Claude Code ---------------------------------------------------------

#[test]
fn print_config_and_apply_install_the_hooks_without_touching_other_entries() {
    let fx = fixture();
    let mut args = fx.args();
    args.push("--print-config".into());
    let (exit, out, err) = run_to_exit(EXE, &args);
    assert_eq!(exit, Some(0), "{out}{err}");
    for flag in [
        "pre-tool-use",
        "post-tool-use",
        "user-prompt-submit",
        "stop",
    ] {
        assert!(out.contains(&format!("--hook {flag}")), "{out}");
    }
    assert!(
        out.contains("mcpServers") && out.contains("veritas-engine"),
        "{out}"
    );

    let settings = fx.temp.path().join("settings.json");
    let other = r#"{"theme":"dark","hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.sh"}]}]}}"#;
    std::fs::write(&settings, other).unwrap();
    let mut args = fx.args();
    args.extend(["--apply".into(), settings.clone().into()]);
    let (exit, out, err) = run_to_exit(EXE, &args);
    assert_eq!(exit, Some(0), "{out}{err}");
    let merged: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(merged["theme"], "dark");
    assert_eq!(merged["hooks"]["Stop"].as_array().unwrap().len(), 2);
    assert_eq!(merged["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
    let backups: Vec<_> = std::fs::read_dir(fx.temp.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("settings.json.bak-")
        })
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), other);
    // A second run changes nothing and writes no second backup.
    let (exit, out, _) = run_to_exit(EXE, &args);
    assert_eq!(exit, Some(0));
    assert!(out.contains("nothing written"), "{out}");
    assert_eq!(std::fs::read_dir(fx.temp.path()).unwrap().count(), 5);
    let again: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(again, merged);
}

/// Run the real binary with a private HOME, so the operator's own agent files are never touched.
fn run_with_home(
    args: &[std::ffi::OsString],
    home: &std::path::Path,
    codex_home: Option<&std::path::Path>,
) -> (Option<i32>, String, String) {
    let mut command = std::process::Command::new(EXE);
    command
        .args(args)
        .env("HOME", home)
        .env_remove("USERPROFILE")
        .env_remove("CODEX_HOME")
        // Where `install` puts the constitution, whatever the platform calls it.
        .env("XDG_DATA_HOME", home.join("share"))
        .env("LOCALAPPDATA", home.join("share"))
        .stdin(std::process::Stdio::null());
    if let Some(codex_home) = codex_home {
        command.env("CODEX_HOME", codex_home);
    }
    let output = command.output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn install_and_uninstall_configure_each_agent_in_its_own_files() {
    let fx = fixture();
    let home = fx.temp.path().join("home");
    let codex = fx.temp.path().join("codex-home");
    std::fs::create_dir_all(&home).unwrap();

    // Claude Code: hooks only, in ~/.claude/settings.json.
    let mut args = fx.args();
    args.extend(["--install".into(), "claude-code".into()]);
    let (exit, out, err) = run_with_home(&args, &home, Some(&codex));
    assert_eq!(exit, Some(0), "{out}{err}");
    let settings = home.join(".claude/settings.json");
    assert!(
        std::fs::read_to_string(&settings)
            .unwrap()
            .contains("--hook pre-tool-use"),
    );
    assert!(!codex.exists(), "Claude Code's install touched CODEX_HOME");

    // Codex with CODEX_HOME: hooks.json and a managed block in config.toml, nothing in ~/.codex.
    std::fs::create_dir_all(&codex).unwrap();
    let operator = "model = \"x\"  # mine\n";
    std::fs::write(codex.join("config.toml"), operator).unwrap();
    let mut args = fx.args();
    args.extend(["--install".into(), "codex".into()]);
    let (exit, out, err) = run_with_home(&args, &home, Some(&codex));
    assert_eq!(exit, Some(0), "{out}{err}");
    // Under Codex the pre-tool and stop hooks are MCP calls, not commands; a failing Stop must not
    // trap the session.
    let hooks_json = std::fs::read_to_string(codex.join("hooks.json")).unwrap();
    assert!(hooks_json.contains("codex_stop"), "{hooks_json}");
    assert!(hooks_json.contains("codex_pre_tool_use"), "{hooks_json}");
    assert!(!hooks_json.contains("--hook stop"), "{hooks_json}");
    let hooks: Value = serde_json::from_str(&hooks_json).unwrap();
    assert_eq!(
        hooks["hooks"]["Stop"][0]["hooks"][0]["onFailure"],
        "continue"
    );
    let toml = std::fs::read_to_string(codex.join("config.toml")).unwrap();
    assert!(toml.starts_with(operator) && toml.contains("[mcp_servers.veritas-engine]"));
    assert!(!home.join(".codex").exists());
    let (_, out, _) = run_with_home(&args, &home, Some(&codex));
    assert_eq!(out.matches("unchanged").count(), 2, "{out}");

    // The hooks guard a copy under the data directory, not the checkout they were installed from.
    let copy = home.join("share/veritas-axiom/constitution");
    assert!(copy.join("RULES.md").is_file(), "no installed copy");
    // Compared after decoding the JSON: on Windows the file holds each backslash twice.
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(codex.join("hooks.json")).unwrap()).unwrap();
    let wanted = copy.canonicalize().unwrap().display().to_string();
    let commands: Vec<&str> = hooks["hooks"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|entries| entries.as_array().unwrap())
        .flat_map(|entry| entry["hooks"].as_array().unwrap())
        .filter_map(|hook| hook["command"].as_str())
        .collect();
    // Pre-tool and stop are MCP calls under Codex; two command hooks remain.
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(
        commands.iter().all(|c| c.contains(&wanted)),
        "the hooks still point at the checkout: {commands:?}"
    );
    // The doctor agrees with what install wrote.
    let mut doctor = vec![
        "--constitution".into(),
        copy.clone().into(),
        "--manifest".into(),
        fx.manifest.clone().into(),
    ];
    doctor.extend(["--doctor".into(), codex.join("hooks.json").into()]);
    assert_eq!(run_with_home(&doctor, &home, Some(&codex)).0, Some(0));

    // Uninstall needs neither a loadable constitution nor its paths.
    std::fs::write(fx.constitution.join("RULES.md"), "# tampered\n").unwrap();
    for agent in ["codex", "claude-code"] {
        let args = vec!["--uninstall".into(), agent.into()];
        let (exit, out, err) = run_with_home(&args, &home, Some(&codex));
        assert_eq!(exit, Some(0), "{out}{err}");
    }
    assert_eq!(
        std::fs::read_to_string(codex.join("config.toml")).unwrap(),
        operator
    );
    for file in [codex.join("hooks.json"), settings] {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("veritas-engine"),
            "{}: {text}",
            file.display()
        );
    }
}

/// A private HOME and a PATH that starts with fake agents, each recording how it was started.
struct Bench {
    fx: Fixture,
    home: std::path::PathBuf,
    bin: std::path::PathBuf,
}

impl Bench {
    fn new(fakes: &[&str]) -> Self {
        let fx = fixture();
        let home = fx.temp.path().join("home");
        let bin = fx.temp.path().join("bin");
        std::fs::create_dir_all(home.join(".config/veritas")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::copy(&fx.manifest, home.join(".config/veritas/MANIFEST.sha256")).unwrap();
        for name in fakes {
            let path = bin.join(name);
            std::fs::write(
                &path,
                format!(
                    "#!/bin/sh\n{{ echo \"{name} $*\"; echo \"C=$VERITAS_CONSTITUTION M=$VERITAS_MANIFEST\"; }} > \"{}/{name}.ran\"\n",
                    bin.display()
                ),
            )
            .unwrap();
            #[cfg(unix)]
            std::os::unix::fs::PermissionsExt::set_mode(
                &mut std::fs::metadata(&path).unwrap().permissions(),
                0o755,
            );
            #[cfg(unix)]
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
        }
        Self { fx, home, bin }
    }

    fn run(
        &self,
        args: &[&str],
        cwd: &std::path::Path,
        env: &[(&str, &std::path::Path)],
    ) -> (Option<i32>, String, String) {
        // Only the fakes and the system directories: the operator's own `ai-memory`, `claude` or
        // `codex` must never be reachable from a test.
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        let mut command = std::process::Command::new(EXE);
        command
            .args(args)
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("PATH", path)
            .env_remove("CODEX_HOME")
            // Where `install` puts the constitution, whatever the platform calls it.
            .env("XDG_DATA_HOME", self.home.join("share"))
            .env("LOCALAPPDATA", self.home.join("share"))
            .env_remove("VERITAS_CONSTITUTION")
            .env_remove("VERITAS_MANIFEST")
            .env_remove("XDG_STATE_HOME")
            .stdin(std::process::Stdio::null());
        for (k, v) in env {
            command.env(k, v);
        }
        let out = command.output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    #[cfg(unix)]
    fn ran(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.bin.join(format!("{name}.ran"))).ok()
    }
}

#[cfg(unix)]
#[test]
fn run_wires_the_agent_then_starts_it_through_ai_memory() {
    let b = Bench::new(&["ai-memory", "claude"]);
    let c = b.fx.constitution.clone();
    let (exit, _, err) = b.run(
        &["run", "--yolo", "claude", "--", "--model", "x"],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(0), "{err}");
    let ran = b.ran("ai-memory").expect("ai-memory was not started");
    assert!(
        ran.starts_with("ai-memory run --yolo claude --model x"),
        "{ran}"
    );
    // The agent is told about the installed copy, not the checkout it was wired from.
    let copy = b.home.join("share/veritas-axiom/constitution");
    assert!(
        ran.contains(&format!("C={}", copy.canonicalize().unwrap().display())),
        "{ran}"
    );
    assert!(b.ran("claude").is_none(), "went around ai-memory");
    let settings = std::fs::read_to_string(b.home.join(".claude/settings.json")).unwrap();
    assert!(settings.contains("--hook pre-tool-use"), "{settings}");
    assert!(err.contains("wired"), "{err}");
    // A second run finds everything in place and says nothing about wiring.
    let (_, _, err) = b.run(&["run", "claude"], &b.home, &[("VERITAS_CONSTITUTION", &c)]);
    assert!(!err.contains("wired"), "{err}");
}

/// A second session in a checkout whose workstream is taken needs `ai-memory run --new <name>`.
#[cfg(unix)]
#[test]
fn run_hands_ai_memorys_options_on_before_the_agent_and_the_native_arguments_after() {
    let b = Bench::new(&["ai-memory"]);
    let c = b.fx.constitution.clone();
    let (exit, _, err) = b.run(
        &[
            "run", "--new", "side", "--yolo", "codex", "--", "--model", "x",
        ],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(0), "{err}");
    let ran = b.ran("ai-memory").unwrap();
    assert!(
        ran.starts_with("ai-memory run --new side --yolo codex --model x"),
        "{ran}"
    );
}

#[cfg(unix)]
#[test]
fn run_without_ai_memory_starts_the_agent_itself_and_maps_yolo() {
    let b = Bench::new(&["ai-memory", "codex"]);
    let c = b.fx.constitution.clone();
    let (exit, _, err) = b.run(
        &["run", "--no-ai-memory", "--yolo", "codex"],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(0), "{err}");
    let ran = b.ran("codex").unwrap();
    assert!(
        ran.starts_with("codex --dangerously-bypass-approvals-and-sandbox"),
        "{ran}"
    );
    assert!(
        b.home.join(".codex/hooks.json").exists() && b.home.join(".codex/config.toml").exists()
    );
}

#[cfg(unix)]
#[test]
fn run_with_no_autowire_writes_nothing_and_a_bad_constitution_starts_nothing() {
    let b = Bench::new(&["ai-memory"]);
    let c = b.fx.constitution.clone();
    let (exit, _, err) = b.run(
        &["run", "--no-autowire", "codex"],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(0), "{err}");
    assert!(b.ran("ai-memory").is_some());
    assert!(
        !b.home.join(".codex").exists(),
        "--no-autowire wrote to the agent's files"
    );

    let _ = std::fs::remove_file(b.bin.join("ai-memory.ran"));
    std::fs::write(c.join("RULES.md"), "# tampered\n").unwrap();
    let (exit, _, err) = b.run(&["run", "codex"], &b.home, &[("VERITAS_CONSTITUTION", &c)]);
    assert_eq!(exit, Some(1), "{err}");
    assert!(err.contains("does not load"), "{err}");
    assert!(
        b.ran("ai-memory").is_none(),
        "the agent started under a constitution that does not load"
    );
    assert!(!b.home.join(".codex").exists());
}

#[test]
fn paths_default_to_the_operators_manifest_and_the_nearest_constitution() {
    let b = Bench::new(&[]);
    // The fixture's constitution moves under a project directory, found from a subdirectory.
    let project = b.fx.temp.path().join("project");
    let sub = project.join("src/deep");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::rename(&b.fx.constitution, project.join("constitution")).unwrap();
    // The manifest the fixture wrote hashes by relative path, so it still matches.
    let (exit, out, err) = b.run(&["doctor", "codex"], &sub, &[]);
    assert_eq!(exit, Some(1), "{out}{err}");
    assert!(
        out.contains("MISSING pre-tool-use") || out.contains("MISSING PreToolUse"),
        "{out}"
    );
    let (exit, _, err) = b.run(&["install", "codex"], &sub, &[]);
    assert_eq!(exit, Some(0), "{err}");
    let (exit, out, err) = b.run(&["doctor", "codex"], &sub, &[]);
    assert_eq!(exit, Some(0), "{out}{err}");
    assert!(out.contains("ok      mcp server"), "{out}");
    // Once installed, it no longer matters where it is run from: the copy is found.
    let (exit, out, err) = b.run(&["doctor", "codex"], &b.home, &[]);
    assert_eq!(exit, Some(0), "{out}{err}");
    // With nothing installed and no project, it says what to do instead of guessing.
    let empty = Bench::new(&[]);
    let nowhere = tempfile::tempdir().unwrap();
    let (exit, _, err) = empty.run(&["doctor"], nowhere.path(), &[]);
    assert_eq!(exit, Some(2), "{err}");
    assert!(
        err.contains("VERITAS_CONSTITUTION") && err.contains("install"),
        "{err}"
    );
    // Uninstall needs none of it.
    let (exit, _, err) = b.run(&["uninstall", "codex"], &b.home, &[]);
    assert_eq!(exit, Some(0), "{err}");
    assert_eq!(b.run(&["doctor", "codex"], &sub, &[]).0, Some(1));
}

#[test]
fn a_malformed_subcommand_prints_the_usage_and_exits_2() {
    let b = Bench::new(&[]);
    for args in [
        &["run"][..],
        &["run", "cursor"],
        &["install", "codex", "--yolo"],
    ] {
        let (exit, _, err) = b.run(args, &b.home, &[]);
        assert_eq!(exit, Some(2), "{args:?}: {err}");
        assert!(err.contains("subcommands"), "{err}");
    }
}

#[test]
fn install_refuses_an_unknown_agent_a_bad_constitution_and_a_combination() {
    let fx = fixture();
    let home = fx.temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let mut args = fx.args();
    args.extend(["--install".into(), "cursor".into()]);
    let (exit, _, err) = run_with_home(&args, &home, None);
    assert_eq!(exit, Some(2), "{err}");
    assert!(
        err.contains("claude-code") && err.contains("codex"),
        "{err}"
    );

    let mut args = fx.args();
    args.extend(["--install".into(), "codex".into(), "--check".into()]);
    assert_eq!(run_with_home(&args, &home, None).0, Some(2));

    // A constitution that does not load installs nothing: the hooks would only ask about everything.
    std::fs::write(fx.constitution.join("RULES.md"), "# tampered\n").unwrap();
    let mut args = fx.args();
    args.extend(["--install".into(), "codex".into()]);
    let (exit, _, err) = run_with_home(&args, &home, None);
    assert_eq!(exit, Some(1), "{err}");
    assert!(!home.join(".codex").exists());
}

#[test]
fn nothing_is_installed_for_a_constitution_that_does_not_load() {
    let fx = fixture();
    std::fs::write(fx.constitution.join("RULES.md"), "# tampered\n").unwrap();
    let settings = fx.temp.path().join("settings.json");
    let mut args = fx.args();
    args.extend(["--apply".into(), settings.clone().into()]);
    let (exit, _, err) = run_to_exit(EXE, &args);
    assert_eq!(exit, Some(1), "{err}");
    assert!(err.contains("does not match its manifest"), "{err}");
    assert!(!settings.exists());
    // The two modes cannot be combined.
    let mut args = fixture().args();
    args.extend(["--print-config".into(), "--check".into()]);
    assert_eq!(run_to_exit(EXE, &args).0, Some(2));
}

#[test]
fn doctor_reports_installed_missing_and_unreadable_settings() {
    let fx = fixture();
    let settings = fx.temp.path().join("settings.json");
    let doctor = |fx: &Fixture| {
        let mut args = fx.args();
        args.extend(["--doctor".into(), settings.clone().into()]);
        run_to_exit(EXE, &args)
    };
    let (exit, out, _) = doctor(&fx);
    assert_eq!(exit, Some(1), "{out}");
    assert!(
        out.contains("MISSING PreToolUse") && out.contains("--apply"),
        "{out}"
    );

    let mut args = fx.args();
    args.extend(["--apply".into(), settings.clone().into()]);
    assert_eq!(run_to_exit(EXE, &args).0, Some(0));
    let (exit, out, _) = doctor(&fx);
    assert_eq!(exit, Some(0), "{out}");
    assert_eq!(out.matches("  ok ").count(), 4, "{out}");

    // The manifest moved: the installed commands point at the old one.
    let moved = fx.temp.path().join("moved.sha256");
    std::fs::copy(&fx.manifest, &moved).unwrap();
    let mut args = fx.args();
    args[3] = moved.into();
    args.extend(["--doctor".into(), settings.clone().into()]);
    let (exit, out, _) = run_to_exit(EXE, &args);
    assert_eq!(exit, Some(1), "{out}");
    assert!(out.contains("STALE"), "{out}");

    std::fs::write(&settings, "{ nope").unwrap();
    assert_eq!(doctor(&fx).0, Some(2));
}

#[test]
fn one_server_serves_the_constitution_text_and_the_quarantined_library() {
    let fx = fixture();
    // Without --library the text is served and the library tools say how to enable them.
    let mut plain = Server::start(EXE, &fx.args());
    assert_eq!(plain.tool("constitution_get", json!({})).text(), "RULES.md");
    assert!(
        plain
            .tool("constitution_get", json!({"path": "RULES.md"}))
            .text()
            .contains("action_risk(read_logs, low)")
    );
    for (tool, args) in [
        ("library_query", json!({"query": "anything"})),
        ("skill_get", json!({"name": "x"})),
    ] {
        let out = plain.tool(tool, args);
        assert!(!out.is_ok(), "{tool}: {out:?}");
        assert!(format!("{out:?}").contains("--library"), "{tool}: {out:?}");
    }
    assert!(
        !plain
            .tool("constitution_get", json!({"path": "../x"}))
            .is_ok()
    );
    drop(plain);

    // With --library a proposal is queued, and neither searchable nor readable until approved.
    let mut server = Server::start(EXE, &fx.args_with_library());
    let written = server.tool(
        "library_write",
        json!({"name": "note-one", "title": "T", "kind": "note", "body": "alpha beta"}),
    );
    assert_eq!(written.json()["status"], "pending review");
    assert!(fx.library.join("pending").join("note-one.md").exists());
    assert_eq!(
        server
            .tool("library_query", json!({"query": "alpha"}))
            .json()["count"],
        0
    );
    assert!(
        !server
            .tool("skill_get", json!({"name": "note-one"}))
            .is_ok()
    );
    // The decision tools still work on the same process.
    assert!(
        server
            .tool("route", json!({"text": "refactor the module"}))
            .is_ok()
    );
    drop(server);

    // --author without --library is a usage error.
    let (exit, _, err) = run_to_exit(
        EXE,
        &[fx.args(), vec!["--author".into(), "x".into()]].concat(),
    );
    assert_eq!(exit, Some(2), "{err}");
}

#[test]
fn a_query_about_a_name_or_arity_the_rules_do_not_have_is_an_error_not_false() {
    let fx = Fixture::new(&[("P.md", "```veritas\np(a).\nq(X) :- p(X).\n```\n")]);
    let mut server = Server::start(EXE, &fx.args());
    // A known predicate with no matching fact is a real, empty answer.
    let empty = server.tool("infer", json!({"query": "p(zzz)"}));
    assert_eq!(empty.json()["holds"], false, "{empty:?}");
    for (tool, key, text) in [
        ("infer", "query", "no_such(X)"),
        ("infer", "query", "p(X, Y)"),
        ("infer_explain", "fact", "no_such(a)"),
        ("infer_explain", "fact", "q(a, b)"),
    ] {
        let out = server.tool(tool, json!({ key: text }));
        assert!(
            matches!(out, common::Outcome::Rpc(_)),
            "{tool} {text} was answered instead of refused: {out:?}"
        );
    }
    assert!(server.alive(), "{}", server.stderr());
}

/// Learning is optional. A damaged report or dataset in the state directory is named by `doctor`
/// and never read as one, but it does not fail the check, stop a server, or change a decision.
#[test]
fn damaged_learning_state_is_reported_and_governance_goes_on() {
    let b = Bench::new(&[]);
    let c = b.fx.constitution.clone();
    let state = b.fx.temp.path().join("state");
    let state_arg = state.to_str().unwrap();
    let (exit, _, err) = b.run(
        &["install", "codex", "--state", state_arg],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(0), "{err}");
    let (exit, clean, err) = b.run(&["doctor", "codex", "--state", state_arg], &b.home, &[]);
    assert_eq!(exit, Some(0), "{clean}{err}");
    assert!(clean.contains("learning:"), "{clean}");
    assert!(clean.contains("reports: 0 valid, 0 invalid"), "{clean}");

    // A report whose id is not its hash, a file that is not JSON, a dataset under the wrong name.
    for (dir, name, text) in [
        ("learned", "bad.json", "not json"),
        (
            "learned",
            format!("{}.json", "0".repeat(64)).leak(),
            r#"{"id":"x","canonical":"y"}"#,
        ),
        (
            "datasets",
            "wrong.json",
            r#"{"positives":[],"negatives":[]}"#,
        ),
    ] {
        std::fs::create_dir_all(state.join(dir)).unwrap();
        std::fs::write(state.join(dir).join(name), text).unwrap();
    }
    let (exit, damaged, err) = b.run(&["doctor", "codex", "--state", state_arg], &b.home, &[]);
    assert_eq!(
        exit,
        Some(0),
        "learning damage failed the check: {damaged}{err}"
    );
    assert!(damaged.contains("WARN"), "{damaged}");
    assert!(damaged.contains("0 valid, 2 invalid"), "{damaged}");
    assert!(damaged.contains("wrong.json"), "{damaged}");

    // The server starts and answers as it did without any of it.
    let mut args = b.fx.args();
    args.extend(["--state".into(), state.clone().into()]);
    let mut with_damage = Server::start(EXE, &args);
    let asked = with_damage
        .tool("infer", json!({"query": "needs_human(A)"}))
        .json();
    let mut clean_args = b.fx.args();
    clean_args.push("--no-state".into());
    let mut without = Server::start(EXE, &clean_args);
    let baseline = without
        .tool("infer", json!({"query": "needs_human(A)"}))
        .json();
    assert_eq!(asked, baseline);

    // What is required still fails closed: a constitution that does not load starts nothing.
    std::fs::write(c.join("RULES.md"), "# tampered\n").unwrap();
    let (exit, _, err) = b.run(
        &["doctor", "codex", "--state", state_arg],
        &b.home,
        &[("VERITAS_CONSTITUTION", &c)],
    );
    assert_eq!(exit, Some(1), "{err}");
    assert!(err.contains("does not load"), "{err}");
}
