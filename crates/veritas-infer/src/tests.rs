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
fn explain_returns_the_derivation_graph() {
    let m = model(FAMILY);
    let graph = m.explain("ancestor(alice, carol)").unwrap().unwrap();
    let root = &graph.nodes[graph.root];
    assert_eq!(root.fact, "ancestor(alice, carol)");
    let Basis::Rule { rule, premises, .. } = &root.basis else {
        panic!("the root is derived: {root:?}");
    };
    assert_eq!(
        render_rule(&Program::parse(FAMILY).unwrap().rules()[*rule]),
        "ancestor(X, Z) :- parent(X, Y), ancestor(Y, Z)."
    );
    assert_eq!(graph.nodes[premises[0]].fact, "parent(alice, bob)");
    assert_eq!(graph.nodes[premises[0]].basis, Basis::Asserted);
    assert_eq!(graph.nodes[premises[1]].fact, "ancestor(bob, carol)");
    assert!(m.explain("ancestor(dave, alice)").unwrap().is_none());
    assert!(m.explain("ancestor(alice, X)").is_err());
}

#[test]
fn a_shared_premise_appears_once_in_the_graph() {
    // `top` uses `base` twice, through `left` and `right`: a tree would list it twice.
    let m = model("base(a). left(X) :- base(X). right(X) :- base(X). top(X) :- left(X), right(X).");
    let graph = m.explain("top(a)").unwrap().unwrap();
    let count = |fact: &str| graph.nodes.iter().filter(|n| n.fact == fact).count();
    assert_eq!(count("base(a)"), 1);
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(
        graph.root, 3,
        "premises come before the node that uses them"
    );
}

#[test]
fn explain_records_negated_premises() {
    let m = model("request(b). blocked(X) :- request(X), not approved(X).");
    let graph = m.explain("blocked(b)").unwrap().unwrap();
    let Basis::Rule { absent, .. } = &graph.nodes[graph.root].basis else {
        panic!("derived");
    };
    assert_eq!(absent, &["approved(b)"]);
}

const INPUTS: &str = "input(changed_file, 1). input(evidence, 2).
    risky(F) :- changed_file(F), evidence(F, flagged).
    needs_review(F) :- risky(F), not waived(F).
    waived(none).";

fn fact(atom: &str, source: &str) -> TaskFact {
    TaskFact::parse(atom, source).unwrap()
}

#[test]
fn task_facts_drive_rules_and_carry_their_evidence() {
    let program = Program::parse(INPUTS).unwrap();
    let task = [
        fact("changed_file(\"src/a.rs\")", "git_diff"),
        fact("evidence(\"src/a.rs\", flagged)", "scanner"),
    ];
    let m = program.solve_with(Limits::default(), &task).unwrap();
    assert_eq!(m.query("needs_review(F)").unwrap().len(), 1);
    let graph = m.explain("needs_review(\"src/a.rs\")").unwrap().unwrap();
    let evidence: Vec<_> = graph
        .nodes
        .iter()
        .filter_map(|n| match &n.basis {
            Basis::Evidence { source, sha256, .. } => {
                Some((n.fact.as_str(), source.as_str(), sha256.len()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        evidence,
        [
            ("changed_file(\"src/a.rs\")", "git_diff", 64),
            ("evidence(\"src/a.rs\", flagged)", "scanner", 64)
        ]
    );
    // Nothing persists: the same program without the facts derives nothing.
    let bare = program.solve(Limits::default()).unwrap();
    assert!(bare.query("needs_review(F)").unwrap().is_empty());
}

#[test]
fn the_evidence_hash_is_the_sha256_of_the_fact_text() {
    let m = Program::parse("input(p, 1).")
        .unwrap()
        .solve_with(Limits::default(), &[fact("p(a)", "user")])
        .unwrap();
    let graph = m.explain("p(a)").unwrap().unwrap();
    let Basis::Evidence { sha256, .. } = &graph.nodes[0].basis else {
        panic!("evidence");
    };
    // printf 'p(a)' | sha256sum
    assert_eq!(
        sha256,
        "63f31d5d32c67c8a62bdae6a35258871c31d9d1039abe6adda8ae9f59ec0fc43"
    );
}

#[test]
fn only_declared_input_predicates_accept_task_facts() {
    let program = Program::parse(INPUTS).unwrap();
    // A predicate the rules define, a fact the constitution states, and an unknown name.
    for atom in [
        "risky(\"x\")",
        "waived(x)",
        "needs_review(x)",
        "input(other, 1)",
        "unknown(1)",
    ] {
        let result = program.solve_with(Limits::default(), &[fact(atom, "agent")]);
        assert!(
            matches!(result, Err(InferError::Input { .. })),
            "{atom} must be refused, got {result:?}"
        );
    }
    let wrong_arity = program.solve_with(Limits::default(), &[fact("changed_file(a, b)", "agent")]);
    assert!(matches!(wrong_arity, Err(InferError::Input { .. })));
}

#[test]
fn a_task_fact_cannot_forge_a_derived_conclusion() {
    // The guard this protects: an agent must not be able to assert `approved(deploy)` and thereby
    // switch off a `not approved(...)` check.
    let program = Program::parse(
        "input(note, 1). approved(X) :- reviewed(X). reviewed(ok). blocked(X) :- request(X), not approved(X). request(deploy).",
    )
    .unwrap();
    let result = program.solve_with(Limits::default(), &[fact("approved(deploy)", "agent")]);
    assert!(matches!(result, Err(InferError::Input { .. })));
}

#[test]
fn input_declarations_are_checked() {
    for source in [
        "input(p, 1). p(a).",               // declared and also defined by a fact
        "input(p, 1). p(X) :- q(X). q(a).", // declared and also defined by a rule
        "input(p, 1). input(p, 2).",        // two arities
        "input(p, -1).",                    // negative arity
        "input(P, 1).",                     // not a ground declaration
        "input(p).",                        // wrong shape
        "input(p, 1) :- q(a). q(a).",       // a rule, not a fact
        "input(p, 2). r(X) :- p(X).",       // arity clash with a use
    ] {
        assert!(
            Program::parse(source).is_err(),
            "{source:?} must be refused"
        );
    }
}

#[test]
fn task_fact_sources_and_syntax_are_validated() {
    assert!(
        TaskFact::parse("p(X)", "s").is_err(),
        "a variable is not a fact"
    );
    assert!(TaskFact::parse("p(a)", "").is_err());
    assert!(TaskFact::parse("p(a)", "  ").is_err());
    assert!(TaskFact::parse("p(a)", "line\nbreak").is_err());
    assert!(TaskFact::parse("p(a)", &"x".repeat(MAX_SOURCE_CHARS + 1)).is_err());
    assert!(TaskFact::parse("p(a)", &"x".repeat(MAX_SOURCE_CHARS)).is_ok());
    assert!(TaskFact::parse("p(a). q(b).", "s").is_err());
}

#[test]
fn a_repeated_task_fact_keeps_its_first_source() {
    let m = Program::parse("input(p, 1).")
        .unwrap()
        .solve_with(
            Limits::default(),
            &[fact("p(a)", "first"), fact("p(a)", "second")],
        )
        .unwrap();
    let graph = m.explain("p(a)").unwrap().unwrap();
    assert!(matches!(&graph.nodes[0].basis, Basis::Evidence { source, .. } if source == "first"));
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

/// A lone colon is not `:-`. Reading it as one would also swallow the character after it.
#[test]
fn a_colon_without_a_dash_is_a_syntax_error() {
    for source in [
        "a(1). b(X) : a(X).",
        "a(1). b(X) :a(X).",
        "a(1). b(X) : - a(X).",
    ] {
        match Program::parse(source) {
            Err(InferError::Syntax { line: 1, .. }) => {}
            other => panic!("{source:?}: {other:?}"),
        }
    }
}

/// A string may contain a newline, and the lines after it are numbered from there on.
#[test]
fn a_newline_inside_a_string_counts_as_a_line() {
    for (source, line) in [
        ("p(\"a\nb\").\nq(b", 3),
        ("p(\"a\n\n\nb\").\nq(b", 5),
        ("p(\"ab\").\nq(b", 2),
    ] {
        match Program::parse(source) {
            Err(InferError::Syntax { line: got, .. }) => assert_eq!(got, line, "{source:?}"),
            other => panic!("{source:?}: {other:?}"),
        }
    }
}

/// Each `_` is a variable of its own: `q(_, _)` does not ask for two equal arguments.
#[test]
fn every_anonymous_variable_is_distinct() {
    let model =
        model("q(1, 2). r(3). s(1, 2, 3). a :- q(_, _). b :- q(_, _), r(_). c :- s(_, _, _).");
    for fact in ["a", "b", "c"] {
        assert!(model.holds(fact).unwrap(), "{fact}");
    }
    // `q(X, X)` still means equal arguments, so the two cases differ.
    let equal = self::model("q(1, 2). a :- q(X, X).");
    assert!(!equal.holds("a").unwrap());
}

/// A variable written `_` has an internal name; the text of a rule shows the `_` that was written.
#[test]
fn a_rule_with_an_anonymous_variable_renders_it_as_an_underscore() {
    let model = model("q(1, 2). p(X) :- q(X, _).");
    let text = model.rule_text(1).unwrap();
    assert_eq!(text, "p(X) :- q(X, _).");
    assert!(!text.contains("_#"), "{text}");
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

#[test]
fn only_the_server_can_mark_a_fact_as_computed() {
    let program = Program::parse("input(p, 1). input(q, 1).").unwrap();
    let task = [
        fact("p(a)", "calc:decimal.cmp"), // a caller choosing a convincing label
        TaskFact::computed("q(a)", "classifier").unwrap(),
    ];
    let m = program.solve_with(Limits::default(), &task).unwrap();
    let computed = |atom: &str| match m.explain(atom).unwrap().unwrap().nodes[0].basis {
        Basis::Evidence { computed, .. } => computed,
        _ => panic!("evidence"),
    };
    assert!(!computed("p(a)"), "a label does not make a claim computed");
    assert!(computed("q(a)"));
    assert_eq!(task[0].pred(), "p");
}

fn chain(n: usize, right_recursive: bool) -> String {
    let mut source: String = (0..n).map(|i| format!("edge({i}, {}). ", i + 1)).collect();
    source.push_str("path(X, Y) :- edge(X, Y). ");
    source.push_str(if right_recursive {
        "path(X, Z) :- edge(X, Y), path(Y, Z)."
    } else {
        "path(X, Z) :- path(X, Y), edge(Y, Z)."
    });
    source
}

/// The cost of a recursive closure, in steps: the naive loop needs about 900,000 for a chain of 40
/// (measured), semi-naive about 34,000, whichever literal holds the recursion. A regression to
/// re-deriving from every fact blows this budget.
#[test]
fn a_recursive_closure_stays_within_a_semi_naive_budget() {
    let limits = Limits { max_steps: 50_000 };
    for right in [false, true] {
        let program = Program::parse(&chain(40, right)).unwrap();
        let model = program
            .solve(limits)
            .unwrap_or_else(|e| panic!("right={right}: {e}"));
        assert_eq!(model.query("path(X, Y)").unwrap().len(), 40 * 41 / 2);
        // The same program under the same budget is out of reach for the textbook loop.
        assert!(
            program.solve_naive(limits, &[]).is_err(),
            "the comparison lost its point"
        );
    }
}

/// A chain of 150 edges cost more than the default million steps while joins scanned whole tables;
/// with the lookup by first argument it fits, and the naive loop still does not. Losing the lookup
/// makes this fail, which the looser budget above would not notice.
#[test]
fn the_first_argument_lookup_keeps_a_long_closure_inside_the_default_budget() {
    let limits = Limits::default();
    for right in [false, true] {
        let program = Program::parse(&chain(150, right)).unwrap();
        let model = program
            .solve(limits)
            .unwrap_or_else(|e| panic!("right={right}: {e}"));
        assert_eq!(model.query("path(X, Y)").unwrap().len(), 150 * 151 / 2);
        assert!(program.solve_naive(limits, &[]).is_err());
    }
}

fn facts_of(count: usize) -> String {
    let mut source: String = (0..count).map(|i| format!("n({i}). ")).collect();
    source.push_str("p(X) :- n(X).");
    source
}

/// The step budget is exact: `p(X) :- n(X)` examines each of 1000 tuples once, so 1000 steps are
/// enough and 999 are not. A budget that is used up exactly still finishes.
#[test]
fn the_step_budget_is_exact_at_its_edge() {
    let program = Program::parse(&facts_of(1000)).unwrap();
    assert!(program.solve(Limits { max_steps: 1000 }).is_ok());
    assert!(matches!(
        program.solve(Limits { max_steps: 999 }),
        Err(InferError::BudgetExceeded { .. })
    ));
}

/// A join holds at most `max_steps / 8` partial bindings, and never fewer than 1024: with a budget
/// of 8192 the bound is 1024, so a literal that yields 1024 bindings is fine and 1025 is not, though
/// the steps are far below the budget in both.
#[test]
fn the_partial_binding_bound_is_exact_at_its_edge() {
    let limits = Limits { max_steps: 8192 };
    assert!(
        Program::parse(&facts_of(1024))
            .unwrap()
            .solve(limits)
            .is_ok()
    );
    assert!(matches!(
        Program::parse(&facts_of(1025)).unwrap().solve(limits),
        Err(InferError::BudgetExceeded { .. })
    ));
}

/// A solved model reports the rules it came from, in source order; facts count as rules without a
/// body, and the index is the one a proof refers to.
#[test]
fn a_model_reports_its_rules_in_source_order() {
    let program = Program::parse("a(1). b(X) :- a(X).").unwrap();
    let model = program.solve(Limits::default()).unwrap();
    let rules = model.rules();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].head.pred, "a");
    assert!(rules[0].body.is_empty());
    assert_eq!(rules[1].head.pred, "b");
    assert_eq!(rules[1].body.len(), 1);
    assert_eq!(model.rule_text(1).as_deref(), Some("b(X) :- a(X)."));
}

/// The proof of a fact found by a delta pass lists its premises in the rule's order, also when
/// the recursive literal is the second one.
#[test]
fn premises_stay_in_rule_order_when_the_second_literal_is_the_recursive_one() {
    let m = model(&chain(5, true));
    let graph = m.explain("path(0, 5)").unwrap().unwrap();
    let root = &graph.nodes[graph.root];
    let Basis::Rule { premises, .. } = &root.basis else {
        panic!("derived");
    };
    assert_eq!(graph.nodes[premises[0]].fact, "edge(0, 1)");
    assert_eq!(graph.nodes[premises[1]].fact, "path(1, 5)");
}

#[test]
fn a_join_cannot_hold_more_partial_bindings_than_an_eighth_of_the_budget() {
    // 40 x 40 x 40 = 64 000 partial bindings, each carrying its premises (about a kilobyte), while
    // the scan itself costs well under the step budget below: before the cap this finished and
    // held tens of megabytes; a wider join held over a gigabyte at the default budget.
    let mut source = String::new();
    for i in 0..40 {
        source.push_str(&format!("a({i}). b({i}). c({i}).\n"));
    }
    source.push_str("r(X, Y, Z) :- a(X), b(Y), c(Z).\n");
    let program = Program::parse(&source).unwrap();
    assert_eq!(
        program.solve(Limits { max_steps: 100_000 }).unwrap_err(),
        InferError::BudgetExceeded { steps: 100_000 }
    );
    // Control: a budget whose eighth covers the join finishes with every answer.
    let model = program.solve(Limits { max_steps: 600_000 }).unwrap();
    assert_eq!(model.query("r(X, Y, Z)").unwrap().len(), 64_000);
}

#[test]
fn a_small_budget_still_lets_a_small_join_finish() {
    // The floor of 1 024 bindings: 20 x 20 = 400 results under a budget of 2 000 steps.
    let mut source = String::new();
    for i in 0..20 {
        source.push_str(&format!("a({i}). b({i}).\n"));
    }
    source.push_str("r(X, Y) :- a(X), b(Y).\n");
    let program = Program::parse(&source).unwrap();
    let model = program.solve(Limits { max_steps: 2_000 }).unwrap();
    assert_eq!(model.query("r(X, Y)").unwrap().len(), 400);
}

#[test]
fn check_atom_tells_an_unknown_name_and_a_wrong_arity_from_an_empty_answer() {
    let m = model("p(a). q(X) :- p(X).");
    assert!(m.query("p(zzz)").unwrap().is_empty());
    assert_eq!(m.check_atom("p(zzz)"), Ok(()));
    assert_eq!(m.check_atom("q(X)"), Ok(()));
    for (atom, word) in [("nope(X)", "unknown"), ("p(X, Y)", "takes 1")] {
        let result = m.check_atom(atom);
        let Err(InferError::Input { message }) = result else {
            panic!("{atom}: {result:?}");
        };
        assert!(message.contains(word), "{atom}: {message}");
    }
    assert!(matches!(
        m.check_atom("p(a) q"),
        Err(InferError::Syntax { .. })
    ));
    assert!(matches!(
        m.check_atom("q()"),
        Err(InferError::Syntax { .. })
    ));
}
