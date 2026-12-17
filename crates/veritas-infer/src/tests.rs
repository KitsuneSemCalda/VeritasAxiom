use super::*;

fn model(source: &str) -> Model {
    Program::parse(source)
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

fn sym(s: &str) -> Value {
    Value::Sym(s.to_owned())
}

fn answers(model: &Model, query: &str, var: &str) -> Vec<Value> {
    model
        .query(query)
        .unwrap()
        .into_iter()
        .map(|mut b| b.remove(var).unwrap())
        .collect()
}

const FAMILY: &str = "
parent(alice, bob). parent(bob, carol). parent(carol, dave).
ancestor(X, Y) :- parent(X, Y).
ancestor(X, Z) :- parent(X, Y), ancestor(Y, Z).
";

#[test]
fn recursive_rules_reach_a_fixpoint() {
    let m = model(FAMILY);
    assert_eq!(
        answers(&m, "ancestor(alice, X)", "X"),
        [sym("bob"), sym("carol"), sym("dave")]
    );
    assert_eq!(m.query("ancestor(dave, X)").unwrap().len(), 0);
}

#[test]
fn left_recursion_and_cycles_terminate() {
    let m = model(
        "edge(a, b). edge(b, c). edge(c, a).
         reach(X, Y) :- reach(X, Z), edge(Z, Y).
         reach(X, Y) :- edge(X, Y).",
    );
    assert_eq!(m.query("reach(a, X)").unwrap().len(), 3);
}

#[test]
fn stratified_negation_and_zero_arity_atoms() {
    let m = model(
        "request(a). request(b). approved(a). destructive.
         blocked(X) :- request(X), not approved(X).
         risk(critical) :- destructive.
         quiet :- not alarm.
         loud :- alarm.",
    );
    assert_eq!(answers(&m, "blocked(X)", "X"), [sym("b")]);
    assert_eq!(m.query("risk(critical)").unwrap().len(), 1);
    assert_eq!(m.query("quiet").unwrap().len(), 1);
    assert!(m.query("loud").unwrap().is_empty());
}

#[test]
fn anonymous_variables_in_negation_mean_no_such_tuple() {
    let m = model(
        "item(a). item(b). owner(a, x).
         orphan(I) :- item(I), not owner(I, _).",
    );
    assert_eq!(answers(&m, "orphan(I)", "I"), [sym("b")]);
}

#[test]
fn integers_and_strings_are_distinct_from_symbols() {
    let m = model("n(1). n(\"1\"). n(one). n(-7).");
    assert_eq!(m.query("n(X)").unwrap().len(), 4);
    assert_eq!(m.query("n(1)").unwrap().len(), 1);
    assert_eq!(m.query("n(\"1\")").unwrap().len(), 1);
}

#[test]
fn explain_returns_the_derivation_tree() {
    let m = model(FAMILY);
    let proof = m.explain("ancestor(alice, carol)").unwrap().unwrap();
    assert_eq!(proof.fact, "ancestor(alice, carol)");
    assert_eq!(
        proof.rule.as_deref(),
        Some("ancestor(X, Z) :- parent(X, Y), ancestor(Y, Z).")
    );
    assert_eq!(proof.premises[0].fact, "parent(alice, bob)");
    assert_eq!(proof.premises[0].rule, None);
    assert_eq!(proof.premises[1].fact, "ancestor(bob, carol)");
    assert!(m.explain("ancestor(dave, alice)").unwrap().is_none());
    assert!(m.explain("ancestor(alice, X)").is_err());
}

#[test]
fn explain_records_negated_premises() {
    let m = model("request(b). blocked(X) :- request(X), not approved(X).");
    let proof = m.explain("blocked(b)").unwrap().unwrap();
    assert_eq!(proof.absent, ["approved(b)"]);
}

#[test]
fn unsafe_rules_are_refused() {
    for source in [
        "p(X).",
        "p(X) :- not q(X).",
        "p(X) :- q(Y).",
        "p(_).",
        "p(X) :- q(X), not r(X, Y).",
    ] {
        assert!(
            matches!(Program::parse(source), Err(InferError::Unsafe { .. })),
            "{source:?} must be refused"
        );
    }
}

#[test]
fn arity_mismatch_is_refused() {
    assert!(matches!(
        Program::parse("p(a). p(a, b)."),
        Err(InferError::Arity {
            first: 1,
            second: 2,
            ..
        })
    ));
}

#[test]
fn negation_through_recursion_is_refused_and_negation_over_a_lower_stratum_is_not() {
    assert!(matches!(
        Program::parse("p(X) :- q(X), not r(X). r(X) :- q(X), not p(X). q(a)."),
        Err(InferError::NotStratifiable { .. })
    ));
    assert!(matches!(
        Program::parse("win(X) :- move(X, Y), not win(Y). move(a, b)."),
        Err(InferError::NotStratifiable { .. })
    ));
    assert!(Program::parse("q(a). r(X) :- q(X). p(X) :- q(X), not r(X).").is_ok());
}

#[test]
fn a_tiny_budget_stops_evaluation_instead_of_running_on() {
    let mut source = String::new();
    for i in 0..40 {
        source.push_str(&format!("edge(n{i}, n{}).\n", i + 1));
    }
    source.push_str("path(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).\n");
    let program = Program::parse(&source).unwrap();
    assert_eq!(
        program.solve(Limits { max_steps: 500 }).unwrap_err(),
        InferError::BudgetExceeded { steps: 500 }
    );
    // Control: the default budget completes the same program.
    let model = program.solve(Limits::default()).unwrap();
    assert_eq!(model.query("path(n0, X)").unwrap().len(), 40);
}

#[test]
fn syntax_errors_name_the_line() {
    for (source, line) in [
        ("p(a).\nq(b", 2),
        ("p(a)\nq(b).", 2),
        ("p(a).\n\nP(b).", 3),
        ("p(\"open).", 1),
        ("p(a) :- .", 1),
        ("p(a) & q.", 1),
        ("p(99999999999999999999).", 1),
    ] {
        match Program::parse(source) {
            Err(InferError::Syntax { line: got, .. }) => assert_eq!(got, line, "{source:?}"),
            other => panic!("{source:?}: {other:?}"),
        }
    }
}

#[test]
fn comments_and_blank_input_are_fine() {
    let m = model("% nothing here\n\np(a). % trailing\n");
    assert_eq!(m.query("p(X)").unwrap().len(), 1);
    assert!(Program::parse("").unwrap().rules().is_empty());
}
