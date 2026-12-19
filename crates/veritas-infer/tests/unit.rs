//! Unit tests: parsing, validation and the small value types, one behavior per test.

use veritas_infer::{InferError, Limits, Program, TaskFact, Value, parse_query_atom};

fn parse_err(source: &str) -> InferError {
    Program::parse(source).unwrap_err()
}

#[test]
fn values_print_the_way_proofs_render_them() {
    assert_eq!(Value::Sym("alice".into()).to_string(), "alice");
    assert_eq!(Value::Int(-7).to_string(), "-7");
    assert_eq!(Value::Str("a \"b\"".into()).to_string(), "\"a \\\"b\\\"\"");
}

#[test]
fn an_empty_program_is_valid_and_has_no_rules() {
    let program = Program::parse("").unwrap();
    assert!(program.rules().is_empty());
    let program = Program::parse("% only a comment\n").unwrap();
    assert!(program.rules().is_empty());
}

#[test]
fn rules_come_back_in_source_order() {
    let program = Program::parse("a(1). b(X) :- a(X). c(2).").unwrap();
    assert_eq!(program.rules().len(), 3);
    assert_eq!(program.rules()[0].head.pred, "a");
    assert_eq!(program.rules()[1].body.len(), 1);
    assert_eq!(program.rules()[2].head.pred, "c");
}

#[test]
fn syntax_errors_carry_a_line_number() {
    match parse_err("a(1).\nb(2)\n") {
        InferError::Syntax { line, .. } => assert!((1..=3).contains(&line)),
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(parse_err("a(."), InferError::Syntax { .. }));
    assert!(matches!(parse_err("A(1)."), InferError::Syntax { .. }));
}

#[test]
fn an_unsafe_rule_names_the_unbound_variable() {
    match parse_err("p(X) :- q(Y).") {
        InferError::Unsafe { variable, .. } => assert_eq!(variable, "X"),
        other => panic!("unexpected {other:?}"),
    }
    // A variable that appears only under `not` is not bound either.
    assert!(matches!(
        parse_err("p(X) :- not q(X)."),
        InferError::Unsafe { .. }
    ));
}

#[test]
fn one_predicate_cannot_have_two_arities() {
    match parse_err("p(1). p(1, 2).") {
        InferError::Arity {
            pred,
            first,
            second,
        } => {
            assert_eq!((pred.as_str(), first, second), ("p", 1, 2));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn negation_through_recursion_is_not_stratifiable() {
    assert!(matches!(
        parse_err("p :- not q. q :- not p."),
        InferError::NotStratifiable { .. }
    ));
    assert!(matches!(
        parse_err("p(X) :- r(X), not p(X)."),
        InferError::NotStratifiable { .. }
    ));
}

#[test]
fn input_declarations_are_checked() {
    assert!(Program::parse("input(changed, 1).").is_ok());
    // An input may not also be defined by the rules.
    for source in [
        "input(changed, 1). changed(a).",
        "input(changed, 1). other(a). changed(X) :- other(X).",
        // Not a symbol and an integer.
        "input(changed, one).",
        "input(changed, -1).",
        // Declared twice with different arities.
        "input(changed, 1). input(changed, 2).",
        // A rule, not a fact.
        "p(a). input(changed, 1) :- p(a).",
    ] {
        assert!(
            matches!(parse_err(source), InferError::Input { .. }),
            "{source}: {:?}",
            parse_err(source)
        );
    }
}

#[test]
fn an_input_declaration_with_a_variable_is_an_unsafe_rule() {
    assert!(matches!(
        parse_err("input(X, 1)."),
        InferError::Unsafe { .. }
    ));
}

#[test]
fn a_query_atom_parses_variables_and_constants() {
    let atom = parse_query_atom("ancestor(alice, X)").unwrap();
    assert_eq!(atom.pred, "ancestor");
    assert_eq!(atom.args.len(), 2);
    assert!(parse_query_atom("ancestor(alice, X) extra").is_err());
    assert!(parse_query_atom("").is_err());
    assert!(parse_query_atom("a(1). b(2).").is_err());
}

#[test]
fn a_task_fact_must_be_ground() {
    assert!(TaskFact::parse("changed(\"src/lib.rs\")", "git_diff").is_ok());
    assert!(matches!(
        TaskFact::parse("changed(X)", "git_diff"),
        Err(InferError::Input { .. })
    ));
}

#[test]
fn a_task_fact_source_is_a_short_label_without_control_characters() {
    assert!(TaskFact::parse("a(1)", "").is_err());
    assert!(TaskFact::parse("a(1)", "   ").is_err());
    assert!(TaskFact::parse("a(1)", "line\nbreak").is_err());
    assert!(TaskFact::parse("a(1)", &"x".repeat(65)).is_err());
    assert!(TaskFact::parse("a(1)", &"x".repeat(64)).is_ok());
}

#[test]
fn a_task_fact_reports_its_predicate() {
    let fact = TaskFact::computed("risk(high)", "classifier").unwrap();
    assert_eq!(fact.pred(), "risk");
}

#[test]
fn the_default_budget_is_one_million_steps() {
    assert_eq!(Limits::default().max_steps, 1_000_000);
}

#[test]
fn rule_text_renders_a_rule_or_nothing_for_a_bad_index() {
    let model = Program::parse("p(a). q(X) :- p(X), not r(X). r(b).")
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    let text = model.rule_text(1).unwrap();
    assert!(text.contains("q(X)") && text.contains("not r(X)"), "{text}");
    assert!(model.rule_text(99).is_none());
}
