//! Integration tests: parsing, solving, task facts, queries and proofs working together.

use veritas_infer::{Basis, InferError, Limits, Program, TaskFact, Value};

const POLICY: &str = "
input(changed, 1).
input(tests_passed, 1).
sensitive(\"src/auth.rs\"). sensitive(\"src/pay.rs\").
touches_sensitive(F) :- changed(F), sensitive(F).
needs_review(F) :- touches_sensitive(F), not tests_passed(F).
";

fn facts(items: &[(&str, &str)]) -> Vec<TaskFact> {
    items
        .iter()
        .map(|(atom, source)| TaskFact::parse(atom, source).unwrap())
        .collect()
}

#[test]
fn task_facts_flow_through_rules_and_negation() {
    let program = Program::parse(POLICY).unwrap();
    let task = facts(&[
        ("changed(\"src/auth.rs\")", "git_diff"),
        ("changed(\"README.md\")", "git_diff"),
        ("changed(\"src/pay.rs\")", "git_diff"),
        ("tests_passed(\"src/pay.rs\")", "ci"),
    ]);
    let model = program.solve_with(Limits::default(), &task).unwrap();
    let need: Vec<Value> = model
        .query("needs_review(F)")
        .unwrap()
        .into_iter()
        .map(|mut b| b.remove("F").unwrap())
        .collect();
    assert_eq!(need, [Value::Str("src/auth.rs".into())]);
}

#[test]
fn the_same_program_gives_different_answers_for_different_tasks() {
    let program = Program::parse(POLICY).unwrap();
    let clean = program.solve_with(Limits::default(), &[]).unwrap();
    assert!(clean.query("needs_review(F)").unwrap().is_empty());
    let dirty = program
        .solve_with(
            Limits::default(),
            &facts(&[("changed(\"src/auth.rs\")", "git_diff")]),
        )
        .unwrap();
    assert_eq!(dirty.query("needs_review(F)").unwrap().len(), 1);
    // Solving one task leaves the program untouched for the next.
    let again = program.solve_with(Limits::default(), &[]).unwrap();
    assert!(again.query("needs_review(F)").unwrap().is_empty());
}

#[test]
fn a_caller_cannot_assert_facts_the_rules_define() {
    let program = Program::parse(POLICY).unwrap();
    for atom in ["sensitive(\"x\")", "needs_review(\"x\")", "unknown(1)"] {
        let err = program
            .solve_with(Limits::default(), &facts(&[(atom, "attacker")]))
            .unwrap_err();
        assert!(matches!(err, InferError::Input { .. }), "{atom}: {err:?}");
    }
    // And a declared input has a fixed arity.
    let err = program
        .solve_with(Limits::default(), &facts(&[("changed(1, 2)", "git_diff")]))
        .unwrap_err();
    assert!(matches!(err, InferError::Input { .. }));
}

#[test]
fn semi_naive_and_naive_evaluation_agree() {
    let source = "
        edge(1,2). edge(2,3). edge(3,4). edge(4,2). edge(5,6).
        reach(X,Y) :- edge(X,Y).
        reach(X,Z) :- reach(X,Y), edge(Y,Z).
        isolated(X) :- edge(X,_), not reach(_, X).
    ";
    let program = Program::parse(source).unwrap();
    let fast = program.solve_with(Limits::default(), &[]).unwrap();
    let slow = program.solve_naive(Limits::default(), &[]).unwrap();
    for query in ["reach(X, Y)", "isolated(X)", "edge(X, Y)"] {
        assert_eq!(
            fast.query(query).unwrap(),
            slow.query(query).unwrap(),
            "{query}"
        );
    }
}

/// The semi-naive evaluator looks tuples up by their first argument when it is known; the naive one
/// scans. Every way a first argument can be known, over each kind of constant, must give the same
/// answers: a constant, a variable bound by an earlier literal, the literal held to the delta of a
/// recursive rule, and a negated literal.
#[test]
fn looking_up_by_first_argument_gives_the_answers_a_full_scan_gives() {
    let source = r#"
        link(a, b). link(b, c). link(c, d). link(d, b). link(e, f).
        num(1, 2). num(2, 3). num(3, 1). num(4, 4).
        text("x", "y"). text("y", "z"). text("z", "x").
        tag(a). tag(b). tag(e).
        bad(c).
        up(X, Y) :- link(X, Y).
        up(X, Z) :- up(X, Y), link(Y, Z).
        up(X, Z) :- link(X, Y), up(Y, Z).
        from_a(Y) :- link(a, Y).
        from_a(Z) :- from_a(Y), link(Y, Z).
        loop(X) :- num(X, Y), num(Y, Z), num(Z, X).
        cycle(X) :- text(X, Y), text(Y, Z), text(Z, X).
        clean(X, Y) :- up(X, Y), tag(X), not bad(Y).
        free(X) :- link(X, _), not up(_, X).
        mixed(X) :- num(X, X), link(a, _).
    "#;
    let program = Program::parse(source).unwrap();
    let fast = program.solve(Limits::default()).unwrap();
    let slow = program.solve_naive(Limits::default(), &[]).unwrap();
    let mut answered = 0;
    for query in [
        "up(X, Y)",
        "from_a(Y)",
        "loop(X)",
        "cycle(X)",
        "clean(X, Y)",
        "free(X)",
        "mixed(X)",
        "link(X, Y)",
        "num(X, Y)",
        "text(X, Y)",
        "up(a, Y)",
        "up(X, d)",
    ] {
        let (a, b) = (fast.query(query).unwrap(), slow.query(query).unwrap());
        assert_eq!(a, b, "{query}");
        answered += a.len();
    }
    // The comparison is not between two empty answers.
    assert!(answered > 40, "{answered}");
}

#[test]
fn the_step_budget_stops_a_runaway_program() {
    let mut source = String::new();
    for n in 0..30 {
        source.push_str(&format!("n({n}). "));
    }
    source.push_str("pair(X, Y) :- n(X), n(Y). triple(X, Y, Z) :- pair(X, Y), n(Z).");
    let program = Program::parse(&source).unwrap();
    let err = program.solve(Limits { max_steps: 1_000 }).unwrap_err();
    assert!(matches!(err, InferError::BudgetExceeded { .. }));
    // With a big enough budget the same program finishes.
    let model = program.solve(Limits::default()).unwrap();
    assert_eq!(model.query("triple(1, 2, Z)").unwrap().len(), 30);
}

#[test]
fn an_explanation_is_a_dag_with_premises_before_conclusions() {
    let program = Program::parse(
        "parent(a,b). parent(b,c). parent(c,d).
         anc(X,Y) :- parent(X,Y).
         anc(X,Z) :- parent(X,Y), anc(Y,Z).",
    )
    .unwrap();
    let model = program.solve(Limits::default()).unwrap();
    let proof = model.explain("anc(a, d)").unwrap().unwrap();
    assert_eq!(proof.nodes[proof.root].fact, "anc(a, d)");
    for (id, node) in proof.nodes.iter().enumerate() {
        if let Basis::Rule { premises, .. } = &node.basis {
            assert!(
                premises.iter().all(|p| *p < id),
                "node {id} uses a later premise"
            );
        }
    }
    // Every node is used: either it is the root or a premise of another node.
    let mut used = vec![false; proof.nodes.len()];
    used[proof.root] = true;
    for node in &proof.nodes {
        if let Basis::Rule { premises, .. } = &node.basis {
            for p in premises {
                used[*p] = true;
            }
        }
    }
    assert!(used.iter().all(|u| *u), "{used:?}");
}

#[test]
fn a_fact_that_does_not_hold_has_no_proof() {
    let model = Program::parse("p(a).")
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    assert!(model.explain("p(b)").unwrap().is_none());
    assert!(model.explain("p(X)").is_err());
}

#[test]
fn evidence_nodes_carry_source_hash_and_whether_the_server_computed_them() {
    let program = Program::parse(POLICY).unwrap();
    let task = vec![
        TaskFact::parse("changed(\"src/auth.rs\")", "git_diff").unwrap(),
        TaskFact::computed("tests_passed(\"other\")", "calc").unwrap(),
    ];
    let model = program.solve_with(Limits::default(), &task).unwrap();
    let proof = model.explain("changed(\"src/auth.rs\")").unwrap().unwrap();
    match &proof.nodes[proof.root].basis {
        Basis::Evidence {
            source,
            sha256,
            computed,
        } => {
            assert_eq!(source, "git_diff");
            assert_eq!(sha256.len(), 64);
            assert!(!computed);
        }
        other => panic!("unexpected {other:?}"),
    }
    let proof = model.explain("tests_passed(\"other\")").unwrap().unwrap();
    assert!(matches!(
        proof.nodes[proof.root].basis,
        Basis::Evidence { computed: true, .. }
    ));
}

#[test]
fn with_task_facts_extends_a_model_without_changing_the_original() {
    let program = Program::parse(POLICY).unwrap();
    let base = program.solve(Limits::default()).unwrap();
    let extended = base
        .with_task_facts(&facts(&[("changed(\"src/auth.rs\")", "git_diff")]))
        .unwrap();
    assert_eq!(extended.query("needs_review(F)").unwrap().len(), 1);
    assert!(base.query("needs_review(F)").unwrap().is_empty());
}

#[test]
fn a_rendered_string_with_control_characters_parses_back() {
    for text in [
        "a\tb",
        "cr\rlf",
        "nul\0",
        "\u{1}",
        "\u{7f}",
        "\u{200b}",
        "é\"\\\n",
        "\u{10ffff}",
    ] {
        let program =
            Program::parse(&format!("p({text:?}).")).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        let model = program.solve(Limits::default()).unwrap();
        let again = Program::parse(&model.rule_text(0).unwrap()).unwrap();
        assert_eq!(again.rules(), program.rules(), "{text:?}");
    }
    assert!(Program::parse("p(\"\\u{}\").").is_err());
    assert!(Program::parse("p(\"\\u{110000}\").").is_err());
    assert!(Program::parse("p(\"\\u{1234567}\").").is_err());
    assert!(Program::parse("p(\"\\u41\").").is_err());
}
