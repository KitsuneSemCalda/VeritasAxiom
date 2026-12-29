//! Hard constraints C: clauses with a `violation(...)` head. A hypothesis is refused when B, H and C
//! derive any `violation` atom, whatever it scores.

use crate::{
    Bias, Clause, Dataset, Example, Fact, LearnError, MAX_CONSTRAINTS, SearchLimits, evaluate,
    learn,
};
use veritas_infer::Limits;

fn fact(text: &str) -> Fact {
    Fact::parse(text).unwrap()
}

fn example(id: &str, atom: &str) -> Example {
    Example::new(id, atom, "test").unwrap()
}

fn clause(text: &str) -> Clause {
    Clause::parse(text).unwrap()
}

fn no_holdout(mut bias: Bias) -> Bias {
    bias.holdout_one_in = 0;
    bias
}

/// A chain a to f; grandparent is learnable from parent. `blocked(d)` is a fact the constraints
/// below look at.
fn family() -> Dataset {
    Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(c, d)"),
            fact("parent(d, e)"),
            fact("blocked(d)"),
        ],
        vec![
            example("p1", "grandparent(a, c)"),
            example("p2", "grandparent(b, d)"),
            example("p3", "grandparent(c, e)"),
        ],
        vec![
            example("n1", "grandparent(a, b)"),
            example("n2", "grandparent(e, a)"),
        ],
    )
    .unwrap()
}

fn bias() -> Bias {
    no_holdout(Bias::new(("grandparent", 2), &[("parent", 2)]))
}

fn run(dataset: &Dataset, bias: &Bias) -> crate::Report {
    learn(dataset, bias, &SearchLimits::default()).unwrap()
}

#[test]
fn a_rule_that_fits_every_example_is_refused_when_it_violates_a_constraint() {
    let plain = run(&family(), &bias());
    assert_eq!(plain.hypothesis.len(), 1, "the control must find the rule");
    assert_eq!(plain.train.false_positives, 0);

    // Whoever is a grandparent of something blocked is a violation: the rule derives
    // grandparent(b, d), and d is blocked.
    let with = family()
        .with_constraints(vec![clause(
            "violation(X) :- grandparent(X, Y), blocked(Y).",
        )])
        .unwrap();
    let report = run(&with, &bias());
    assert!(report.hypothesis.is_empty(), "{:?}", report.hypothesis);
    assert!(report.search.rejected_constraints >= 1);
    assert_eq!(report.constraints, 1);
    assert_eq!(report.train.true_positives, 0, "nothing was adopted");
    // The score did not matter: without the constraint that same rule had every positive.
    assert_eq!(plain.train.true_positives, 3);
}

#[test]
fn a_constraint_the_rule_respects_changes_nothing_but_the_record() {
    let with = family()
        .with_constraints(vec![clause(
            "violation(X) :- grandparent(X, Y), blocked(Y), parent(Y, Y).",
        )])
        .unwrap();
    let a = run(&family(), &bias());
    let b = run(&with, &bias());
    assert_eq!(a.hypothesis, b.hypothesis);
    assert_eq!(b.search.rejected_constraints, 0);
    assert_eq!(b.constraints, 1);
    assert_ne!(
        a.id(),
        b.id(),
        "the constraints are in the dataset version and the text"
    );
    assert!(b.canonical().contains("constraints\t1\t0\n"));
    assert!(a.canonical().contains("constraints\t0\t0\n"));
}

#[test]
fn clauses_each_safe_alone_are_not_adopted_together_when_the_sum_violates() {
    // `p` explains one pair of positives, `q` the other; a violation needs a chain through both.
    let data = Dataset::new(
        vec![
            fact("p(a, b)"),
            fact("p(d, e)"),
            fact("q(b, c)"),
            fact("q(f, g)"),
        ],
        vec![
            example("p1", "t(a, b)"),
            example("p2", "t(d, e)"),
            example("p3", "t(b, c)"),
            example("p4", "t(f, g)"),
        ],
        vec![example("n1", "t(a, c)")],
    )
    .unwrap();
    let b = no_holdout(Bias::new(("t", 2), &[("p", 2), ("q", 2)]));
    let free = run(&data, &b);
    assert_eq!(free.hypothesis.len(), 2, "{:?}", free.hypothesis);
    let guarded = data
        .with_constraints(vec![clause("violation(X) :- t(X, Y), t(Y, Z).")])
        .unwrap();
    let report = run(&guarded, &b);
    assert_eq!(report.hypothesis.len(), 1, "{:?}", report.hypothesis);
    assert!(report.search.rejected_constraints >= 1);
    // Each of the two is safe on its own: it is the sum that violates, and the search saw that.
    for single in free.hypothesis.iter().map(|l| l.clause.clone()) {
        let got = evaluate(&guarded, &[single], Limits::default()).unwrap();
        assert_eq!(got.violations(), 0);
    }
    let both: Vec<Clause> = free.hypothesis.iter().map(|l| l.clause.clone()).collect();
    assert_eq!(
        evaluate(&guarded, &both, Limits::default())
            .unwrap()
            .violations(),
        1
    );
    let rules: Vec<Clause> = report.hypothesis.iter().map(|l| l.clause.clone()).collect();
    assert_eq!(
        evaluate(&guarded, &rules, Limits::default())
            .unwrap()
            .violations(),
        0
    );
}

#[test]
fn a_recursive_clause_that_would_violate_is_not_added() {
    let chain: Vec<Fact> = (0..5)
        .map(|i| fact(&format!("parent(n{i}, n{})", i + 1)))
        .chain([fact("blocked(n5)")])
        .collect();
    let (mut positives, mut negatives) = (Vec::new(), Vec::new());
    for from in 0..=5 {
        for to in 0..=5 {
            let e = example(
                &format!("e{from}x{to}"),
                &format!("ancestor(n{from}, n{to})"),
            );
            if from < to {
                positives.push(e);
            } else {
                negatives.push(e);
            }
        }
    }
    let data = Dataset::new(chain, positives, negatives).unwrap();
    let mut b = no_holdout(Bias::new(("ancestor", 2), &[("parent", 2)]));
    b.max_body = 2;
    b.recursion = true;
    let free = run(&data, &b);
    assert!(free.hypothesis.iter().any(|l| l.recursive), "control");
    // A blocked node reached over more than one step is a violation; one step is allowed.
    let guarded = data
        .with_constraints(vec![clause(
            "violation(X) :- ancestor(X, Y), blocked(Y), not parent(X, Y).",
        )])
        .unwrap();
    let report = run(&guarded, &b);
    assert!(
        report.hypothesis.iter().all(|l| !l.recursive),
        "{:?}",
        report.hypothesis
    );
    assert!(report.search.rejected_constraints >= 1);
    assert_eq!(report.train.false_positives, 0);
}

#[test]
fn a_constraint_is_refused_by_name_when_it_is_not_one() {
    let refused = |text: &str| {
        matches!(
            family().with_constraints(vec![clause(text)]),
            Err(LearnError::Constraint(_))
        )
    };
    assert!(refused("bad(X) :- parent(X, Y)."), "head must be violation");
    assert!(refused(
        "violation(A, B, C, D, E) :- parent(A, B), parent(C, D), parent(D, E)."
    ));
    let many: Vec<Clause> = (0..=MAX_CONSTRAINTS)
        .map(|i| clause(&format!("violation(X) :- parent(X, n{i}).")))
        .collect();
    assert!(matches!(
        family().with_constraints(many),
        Err(LearnError::TooLarge { .. })
    ));
    // A predicate with another arity than the data could never match: refused, not "no violation".
    assert!(matches!(
        family().with_constraints(vec![clause("violation(X) :- parent(X, Y, Z).")]),
        Err(LearnError::Arity { .. })
    ));
    // The constraints' predicate cannot be learned or used, and the data cannot state it.
    let b = no_holdout(Bias::new(("violation", 1), &[("parent", 2)]));
    assert!(matches!(
        learn(&family(), &b, &SearchLimits::default()),
        Err(LearnError::Constraint(_))
    ));
    let stated = Dataset::new(
        vec![fact("parent(a, b)"), fact("violation(a)")],
        vec![example("p1", "grandparent(a, c)")],
        vec![],
    )
    .unwrap();
    assert!(matches!(
        learn(&stated, &bias(), &SearchLimits::default()),
        Err(LearnError::Constraint(_))
    ));
}

#[test]
fn constraints_are_part_of_the_version_in_any_order_and_absent_ones_change_nothing() {
    let (a, b) = (
        clause("violation(X) :- grandparent(X, X)."),
        clause("violation(X) :- blocked(X), parent(X, X)."),
    );
    let one = family()
        .with_constraints(vec![a.clone(), b.clone()])
        .unwrap();
    let two = family().with_constraints(vec![b, a.clone(), a]).unwrap();
    assert_eq!(one.version(), two.version());
    assert_eq!(one.constraints().len(), 2);
    assert_ne!(one.version(), family().version());
    assert!(!family().canonical().contains("C\t"));
}

#[test]
fn the_json_form_reads_constraints_and_still_refuses_a_misspelling() {
    let json = |extra: &str| {
        format!(r#"{{"background": ["parent(a, b)"], "positives": [], "negatives": []{extra}}}"#)
    };
    let data = Dataset::from_json(&json(
        r#", "constraints": ["violation(X) :- parent(X, X)."]"#,
    ))
    .unwrap();
    assert_eq!(data.constraints().len(), 1);
    assert!(matches!(
        Dataset::from_json(&json(
            r#", "constraint": ["violation(X) :- parent(X, X)."]"#
        )),
        Err(LearnError::Json(_))
    ));
    assert!(matches!(
        Dataset::from_json(&json(r#", "constraints": ["violation(X)."]"#)),
        Err(LearnError::BadClause { .. })
    ));
}

#[test]
fn evaluate_counts_the_violations_of_any_clause_set() {
    let data = family()
        .with_constraints(vec![clause(
            "violation(X) :- grandparent(X, Y), blocked(Y).",
        )])
        .unwrap();
    let rule = clause("grandparent(X, Z) :- parent(X, Y), parent(Y, Z).");
    let got = evaluate(&data, &[rule], Limits::default()).unwrap();
    assert_eq!(got.violations(), 1, "grandparent(b, d) only");
    assert_eq!(
        evaluate(&data, &[], Limits::default())
            .unwrap()
            .violations(),
        0
    );
}

#[test]
fn a_violating_candidate_is_dropped_before_the_choice_so_a_safe_one_can_take_its_place() {
    // `p` explains all four positives and `q` two of them. `p` derives t(g, h) and h is blocked.
    // Dropped only after being chosen, `p` would leave nothing; dropped first, `q` is chosen.
    let data = Dataset::new(
        vec![
            fact("p(a, b)"),
            fact("p(c, d)"),
            fact("p(e, f)"),
            fact("p(g, h)"),
            fact("q(a, b)"),
            fact("q(c, d)"),
            fact("blocked(h)"),
        ],
        vec![
            example("p1", "t(a, b)"),
            example("p2", "t(c, d)"),
            example("p3", "t(e, f)"),
            example("p4", "t(g, h)"),
        ],
        vec![example("n1", "t(a, h)")],
    )
    .unwrap()
    .with_constraints(vec![clause("violation(X) :- t(X, Y), blocked(Y).")])
    .unwrap();
    let report = run(
        &data,
        &no_holdout(Bias::new(("t", 2), &[("p", 2), ("q", 2)])),
    );
    let rules: Vec<&str> = report
        .hypothesis
        .iter()
        .map(|l| l.clause.as_str())
        .collect();
    assert_eq!(rules, ["t(V0, V1) :- q(V0, V1)."]);
    assert_eq!(report.train.true_positives, 2);
}
