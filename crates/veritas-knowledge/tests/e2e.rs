//! End-to-end tests: the real `veritas-knowledge` binary, spoken to over stdio the way an MCP
//! client does. Includes hostile-argument and malformed-protocol fuzzing and a model check of
//! random call sequences.

mod common;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use common::{Fixture, Outcome, Server, names_in, run_to_exit};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};

const EXE: &str = env!("CARGO_BIN_EXE_veritas-knowledge");
const PRINCIPLES: &str = "# Principles\n\nBe careful.\n";

fn fixture() -> Fixture {
    Fixture::new(&[("PRINCIPLES.md", PRINCIPLES)])
}

fn runner(cases: u32) -> TestRunner {
    TestRunner::new(Config {
        cases,
        failure_persistence: None,
        // A shrinking run restarts the same server many times over; keep it bounded.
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
            "constitution_get",
            "library_query",
            "library_write",
            "skill_get"
        ]
    );
}

#[test]
fn the_constitution_is_listed_and_read_and_never_changes() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args_with_library());
    assert_eq!(
        server.tool("constitution_get", json!({})).text(),
        "PRINCIPLES.md"
    );
    assert_eq!(
        server
            .tool("constitution_get", json!({"path": "PRINCIPLES.md"}))
            .text(),
        PRINCIPLES
    );
    // Editing the file on disk after startup changes nothing the server says.
    std::fs::write(fx.constitution.join("PRINCIPLES.md"), "# Tampered\n").unwrap();
    assert_eq!(
        server
            .tool("constitution_get", json!({"path": "PRINCIPLES.md"}))
            .text(),
        PRINCIPLES
    );
    for path in [
        "../MANIFEST.sha256",
        "/etc/passwd",
        "MISSING.md",
        "",
        "PRINCIPLES.md/../PRINCIPLES.md",
    ] {
        assert!(
            !server
                .tool("constitution_get", json!({"path": path}))
                .is_ok(),
            "{path:?}"
        );
    }
}

#[test]
fn a_proposal_goes_through_review_before_anyone_can_read_it() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args_with_library());
    let proposal = json!({"name": "checklist", "title": "Checklist", "kind": "skill",
                          "body": "Run the tests first.", "declared_by": "bot"});
    let written = server.tool("library_write", proposal.clone()).json();
    assert_eq!(written["status"], "pending review");
    assert_eq!(
        server
            .tool("library_query", json!({"query": "tests"}))
            .json()["count"],
        0
    );
    assert!(
        !server
            .tool("skill_get", json!({"name": "checklist"}))
            .is_ok()
    );
    assert!(
        !server.tool("library_write", proposal).is_ok(),
        "a second write must not overwrite"
    );

    // The operator's review: move the file into entries/.
    std::fs::create_dir_all(fx.library.join("entries")).unwrap();
    std::fs::rename(
        fx.library.join("pending/checklist.md"),
        fx.library.join("entries/checklist.md"),
    )
    .unwrap();
    let found = server
        .tool("library_query", json!({"query": "tests"}))
        .json();
    assert_eq!(found["hits"][0]["name"], "checklist");
    let entry = server
        .tool("skill_get", json!({"name": "checklist"}))
        .json();
    assert_eq!(
        (entry["origin"].as_str(), entry["author"].as_str()),
        (Some("agent"), Some("e2e"))
    );
    assert_eq!(entry["declared_by_verified"], false);

    // An operator edit is picked up without a restart; deleting the file removes the entry.
    std::fs::write(
        fx.library.join("entries/checklist.md"),
        "---\ntitle: \"Checklist\"\nkind: skill\n---\nRead the logs.\n",
    )
    .unwrap();
    assert_eq!(
        server
            .tool("library_query", json!({"query": "tests"}))
            .json()["count"],
        0
    );
    assert_eq!(
        server
            .tool("skill_get", json!({"name": "checklist"}))
            .json()["origin"],
        "operator"
    );
    std::fs::remove_file(fx.library.join("entries/checklist.md")).unwrap();
    assert!(
        !server
            .tool("skill_get", json!({"name": "checklist"}))
            .is_ok()
    );
}

#[test]
fn without_a_library_only_the_constitution_works() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args());
    for (tool, args) in [
        ("library_query", json!({"query": "x"})),
        ("skill_get", json!({"name": "x"})),
        (
            "library_write",
            json!({"name": "x", "title": "t", "kind": "note", "body": "b"}),
        ),
    ] {
        assert!(!server.tool(tool, args).is_ok(), "{tool}");
    }
    assert!(server.tool("constitution_get", json!({})).is_ok());
}

#[test]
fn it_refuses_to_start_on_anything_unverified() {
    type Break = Box<dyn Fn(&Fixture)>;
    let cases: Vec<(&str, Break, Option<i32>)> = vec![
        (
            "a changed file",
            Box::new(|f| std::fs::write(f.constitution.join("PRINCIPLES.md"), "# x\n").unwrap()),
            Some(1),
        ),
        (
            "an unlisted file",
            Box::new(|f| std::fs::write(f.constitution.join("EXTRA.md"), "# x\n").unwrap()),
            Some(1),
        ),
        (
            "a missing listed file",
            Box::new(|f| std::fs::remove_file(f.constitution.join("PRINCIPLES.md")).unwrap()),
            Some(1),
        ),
        (
            "no manifest",
            Box::new(|f| std::fs::remove_file(&f.manifest).unwrap()),
            Some(1),
        ),
        (
            "a garbage manifest",
            Box::new(|f| std::fs::write(&f.manifest, "zz  PRINCIPLES.md\n").unwrap()),
            Some(1),
        ),
        (
            "an empty manifest",
            Box::new(|f| std::fs::write(&f.manifest, "").unwrap()),
            Some(1),
        ),
        (
            "an unterminated rule block",
            Box::new(|f| {
                std::fs::write(f.constitution.join("PRINCIPLES.md"), "```veritas\nx.\n").unwrap();
                f.reseal();
            }),
            Some(1),
        ),
        (
            "a library that is a file",
            Box::new(|f| {
                std::fs::remove_dir(&f.library).unwrap();
                std::fs::write(&f.library, "x").unwrap();
            }),
            Some(1),
        ),
        (
            "a library that does not exist",
            Box::new(|f| std::fs::remove_dir(&f.library).unwrap()),
            Some(1),
        ),
    ];
    for (label, spoil, code) in cases {
        let fx = fixture();
        spoil(&fx);
        let (exit, stdout, stderr) = run_to_exit(EXE, &fx.args_with_library());
        assert_eq!(exit, code, "{label}: stderr {stderr}");
        assert!(stderr.contains("refusing to start"), "{label}: {stderr}");
        assert_eq!(stdout, "", "{label}: nothing may be served");
    }
}

#[cfg(unix)]
#[test]
fn it_refuses_symbolic_links_in_either_tree() {
    use std::os::unix::fs::symlink;
    let fx = fixture();
    symlink("/etc", fx.library.join("pending")).unwrap();
    let (exit, stdout, stderr) = run_to_exit(EXE, &fx.args_with_library());
    assert_eq!((exit, stdout.as_str()), (Some(1), ""), "{stderr}");

    let fx = fixture();
    symlink("/etc/hostname", fx.constitution.join("LINK.md")).unwrap();
    let (exit, _, stderr) = run_to_exit(EXE, &fx.args());
    assert_eq!(exit, Some(1), "{stderr}");
}

#[test]
fn bad_command_lines_exit_with_a_usage_error() {
    let fx = fixture();
    for args in [
        vec![],
        vec!["--bogus".into()],
        vec!["--constitution".into()],
        {
            let mut a = fx.args();
            a.extend(["--author".into(), "x".into()]);
            a
        },
    ] {
        let (exit, stdout, stderr) = run_to_exit(EXE, &args);
        assert_eq!((exit, stdout.as_str()), (Some(2), ""), "{args:?}: {stderr}");
    }
}

// ---- fuzzing --------------------------------------------------------------------------------

fn hostile_text() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => "\\PC{0,40}",
        3 => proptest::sample::select(vec![
            "../../etc/passwd", "..", ".", "/etc/passwd", "a\0b", "C:\\Windows\\x", "a/../../b", "\u{2028}",
            "title:x OR y", "NEAR(a b)", "\"", "'; DROP TABLE docs; --", "%00", "con", "aux.md", "-", "--",
            "a--b", "UPPER", "tab\tname", "new\nline", "---", "\u{202e}rtl", "\u{feff}bom",
        ]).prop_map(str::to_owned),
        2 => "[a-z0-9-]{1,70}",
        1 => (60_000usize..80_000).prop_map(|n| "A".repeat(n)),
    ]
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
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

/// One tool call: usually the right shape with hostile values, sometimes a wrong shape entirely.
fn call() -> impl Strategy<Value = (&'static str, Value)> {
    let tools = [
        "constitution_get",
        "library_query",
        "skill_get",
        "library_write",
        "nonexistent_tool",
    ];
    (
        proptest::sample::select(tools.to_vec()),
        hostile_text(),
        hostile_text(),
        hostile_text(),
        json_value(),
        0u8..4,
    )
        .prop_map(|(tool, a, b, c, any, shape)| {
            let args = match (shape, tool) {
                (0, _) => any,
                (_, "constitution_get") => json!({"path": a}),
                (_, "library_query") => json!({"query": a, "kind": b, "limit": any}),
                (_, "skill_get") => json!({"name": a}),
                (_, "library_write") => {
                    json!({"name": a, "title": b, "kind": "note", "body": c, "declared_by": any})
                }
                _ => json!({}),
            };
            (tool, args)
        })
}

/// What must hold after any amount of abuse.
fn assert_intact(fx: &Fixture) {
    assert_eq!(
        fx.top_level(),
        ["MANIFEST.sha256", "constitution", "library"],
        "something escaped"
    );
    let allowed: BTreeSet<&str> = [".index", "pending"].into();
    for name in names_in(&fx.library) {
        assert!(
            allowed.contains(name.as_str()),
            "unexpected {name} in the library"
        );
    }
    // The agent cannot approve its own text: nothing reaches entries/.
    assert!(!fx.library.join("entries").exists());
    if let Ok(dir) = std::fs::read_dir(fx.library.join("pending")) {
        for item in dir {
            let item = item.unwrap();
            let file = item.file_name().to_string_lossy().into_owned();
            let stem = file
                .strip_suffix(".md")
                .unwrap_or_else(|| panic!("odd pending file {file}"));
            veritas_library::validate_name(stem).unwrap_or_else(|e| panic!("{file}: {e}"));
            let text = std::fs::read_to_string(item.path()).unwrap();
            veritas_library::Entry::parse(stem, &text).unwrap_or_else(|e| panic!("{file}: {e}"));
        }
    }
    assert_eq!(
        std::fs::read_to_string(&fx.manifest).unwrap(),
        veritas_constitution::generate_manifest(&fx.constitution).unwrap(),
        "the constitution changed"
    );
}

#[test]
fn hostile_tool_arguments_never_break_the_server() {
    let fx = fixture();
    let server = RefCell::new(Server::start(EXE, &fx.args_with_library()));
    runner(250)
        .run(&call(), |(tool, args)| {
            let mut server = server.borrow_mut();
            let outcome = server.tool(tool, args);
            if let Outcome::Ok(text) = &outcome {
                // A successful answer never echoes a path from outside the trees.
                prop_assert!(!text.contains("root:x:0:0"), "leaked a system file");
            }
            prop_assert!(server.alive(), "the server died\n{}", server.stderr());
            // And it still answers a sane call.
            let sane = server.tool("constitution_get", json!({"path": "PRINCIPLES.md"}));
            prop_assert_eq!(sane.text(), PRINCIPLES);
            Ok(())
        })
        .unwrap();
    let mut server = server.into_inner();
    assert!(!server.stderr().contains("panicked"), "{}", server.stderr());
    assert!(server.alive());
    assert_intact(&fx);
}

fn raw_line() -> impl Strategy<Value = String> {
    prop_oneof![
        "\\PC{0,120}",
        Just("{".to_owned()),
        Just("[]".to_owned()),
        Just("null".to_owned()),
        Just(String::new()),
        json_value().prop_map(|v| v.to_string()),
        (json_value(), json_value(), "[a-z/_]{0,20}").prop_map(|(id, params, method)| {
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
        }),
        (json_value(), "[a-z/_]{0,20}").prop_map(|(params, method)| {
            json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
        }),
        (any::<i64>(), json_value()).prop_map(|(id, params)| {
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": params})
                .to_string()
        }),
    ]
}

#[test]
fn malformed_protocol_traffic_never_kills_or_wedges_the_server() {
    let fx = fixture();
    let server = RefCell::new(Server::start(EXE, &fx.args_with_library()));
    runner(200)
        .run(&proptest::collection::vec(raw_line(), 1..6), |lines| {
            let mut server = server.borrow_mut();
            for line in &lines {
                server.send_raw(line);
            }
            prop_assert!(
                server.alive(),
                "the server died on {lines:?}\n{}",
                server.stderr()
            );
            // The connection is still usable afterwards. (Replies to the garbage, if any, are
            // skipped by `request`, which matches on its own id.)
            let reply = server.request("tools/list", json!({}));
            prop_assert!(reply["result"]["tools"].is_array(), "{reply}");
            Ok(())
        })
        .unwrap();
    let server = server.into_inner();
    assert!(!server.stderr().contains("panicked"), "{}", server.stderr());
}

#[test]
fn a_giant_line_is_survived() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args_with_library());
    server.send_raw(&format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":5,\"method\":\"x\",\"params\":{{\"a\":\"{}\"}}}}",
        "A".repeat(8_000_000)
    ));
    assert!(server.tool("constitution_get", json!({})).is_ok());
}

#[test]
fn closing_stdin_ends_the_server_cleanly() {
    let fx = fixture();
    let mut server = Server::start(EXE, &fx.args_with_library());
    assert!(server.tool("constitution_get", json!({})).is_ok());
    let status = server
        .exit(std::time::Duration::from_secs(10))
        .expect("it must exit when stdin closes");
    assert!(status.success(), "{status:?}\n{}", server.stderr());
}

// ---- stateful model check over the real protocol -----------------------------------------

#[derive(Clone, Debug)]
enum Op {
    Write(usize, Vec<usize>),
    Promote(usize),
    Search(Vec<usize>),
    Get(usize),
    Operator(usize, Vec<usize>),
    Remove(usize),
}

fn op() -> impl Strategy<Value = Op> {
    let words = || proptest::collection::vec(0usize..4, 1..3);
    prop_oneof![
        3 => (0usize..4, words()).prop_map(|(n, w)| Op::Write(n, w)),
        2 => (0usize..4).prop_map(Op::Promote),
        3 => words().prop_map(Op::Search),
        2 => (0usize..4).prop_map(Op::Get),
        1 => (0usize..4, words()).prop_map(|(n, w)| Op::Operator(n, w)),
        1 => (0usize..4).prop_map(Op::Remove),
    ]
}

fn text(words: &[usize]) -> String {
    words
        .iter()
        .map(|w| format!("w{w}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn random_call_sequences_match_the_model() {
    runner(25)
        .run(&proptest::collection::vec(op(), 1..25), |ops| {
            let fx = fixture();
            let mut server = Server::start(EXE, &fx.args_with_library());
            let name = |n: usize| format!("item-{n}");
            let mut pending: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            let mut approved: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for op in ops {
                match op {
                    Op::Write(n, words) => {
                        let outcome = server.tool(
                            "library_write",
                            json!({"name": name(n), "title": "T", "kind": "note", "body": text(&words)}),
                        );
                        let taken = pending.contains_key(&n) || approved.contains_key(&n);
                        prop_assert_eq!(outcome.is_ok(), !taken, "{:?}", outcome);
                        if !taken {
                            pending.insert(n, words);
                        }
                    }
                    Op::Promote(n) => {
                        if let Some(words) = pending.remove(&n) {
                            std::fs::create_dir_all(fx.library.join("entries")).unwrap();
                            std::fs::rename(
                                fx.library.join(format!("pending/{}.md", name(n))),
                                fx.library.join(format!("entries/{}.md", name(n))),
                            )
                            .unwrap();
                            approved.insert(n, words);
                        }
                    }
                    Op::Operator(n, words) => {
                        // The operator writes straight into entries/, replacing any approved copy.
                        if !pending.contains_key(&n) {
                            std::fs::create_dir_all(fx.library.join("entries")).unwrap();
                            std::fs::write(
                                fx.library.join(format!("entries/{}.md", name(n))),
                                format!("---\ntitle: \"T\"\nkind: note\n---\n{}", text(&words)),
                            )
                            .unwrap();
                            approved.insert(n, words);
                        }
                    }
                    Op::Remove(n) => {
                        if approved.remove(&n).is_some() {
                            std::fs::remove_file(fx.library.join(format!("entries/{}.md", name(n)))).unwrap();
                        }
                    }
                    Op::Search(words) => {
                        let reply = server.tool("library_query", json!({"query": text(&words)})).json();
                        let got: BTreeSet<String> = reply["hits"].as_array().unwrap().iter()
                            .map(|h| h["name"].as_str().unwrap().to_owned()).collect();
                        let want: BTreeSet<String> = approved.iter()
                            .filter(|(_, body)| words.iter().all(|w| body.contains(w)))
                            .map(|(n, _)| name(*n)).collect();
                        prop_assert_eq!(got, want);
                    }
                    Op::Get(n) => {
                        let outcome = server.tool("skill_get", json!({"name": name(n)}));
                        match approved.get(&n) {
                            Some(words) => {
                                let entry = outcome.json();
                                let expected = text(words);
                                prop_assert_eq!(entry["body"].as_str(), Some(expected.as_str()));
                            }
                            None => prop_assert!(!outcome.is_ok(), "{:?}", outcome),
                        }
                    }
                }
            }
            prop_assert!(server.alive());
            Ok(())
        })
        .unwrap();
}
