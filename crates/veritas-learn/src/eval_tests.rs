use proptest::prelude::*;
use veritas_infer::Limits;

use crate::eval::{build, read};
use crate::{
    Clause, Coverage, Dataset, Example, Fact, LearnError, MAX_CLAUSES, Metrics, Ratio, evaluate,
};

fn fact(text: &str) -> Fact {
    Fact::parse(text).unwrap()
}

fn example(id: &str, atom: &str) -> Example {
    Example::new(id, atom, "test").unwrap()
}

fn clause(text: &str) -> Clause {
    Clause::parse(text).unwrap()
}

fn family() -> Dataset {
    Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(c, d)"),
        ],
        vec![
            example("p1", "grandparent(a, c)"),
            example("p2", "grandparent(b, d)"),
        ],
        vec![
            example("n1", "grandparent(a, b)"),
            example("n2", "grandparent(a, d)"),
        ],
    )
    .unwrap()
}

const GRANDPARENT: &str = "grandparent(X, Z) :- parent(X, Y), parent(Y, Z).";

#[test]
fn the_right_rule_covers_the_positives_and_none_of_the_negatives() {
    let coverage = evaluate(&family(), &[clause(GRANDPARENT)], Limits::default()).unwrap();
    assert_eq!(coverage.positives(), [true, true]);
    assert_eq!(coverage.negatives(), [false, false]);
    assert_eq!(
        coverage.metrics(),
        Metrics {
            true_positives: 2,
            false_positives: 0,
            false_negatives: 0,
            true_negatives: 2
        }
    );
}

#[test]
fn no_clauses_cover_nothing() {
    let m = evaluate(&family(), &[], Limits::default())
        .unwrap()
        .metrics();
    assert_eq!((m.true_positives, m.false_negatives), (0, 2));
    assert_eq!((m.false_positives, m.true_negatives), (0, 2));
}

#[test]
fn a_rule_that_is_too_general_covers_a_negative() {
    // Any two parent edges, connected or not: grandparent(a, d) follows from parent(a, b), parent(c, d).
    let loose = clause("grandparent(X, Z) :- parent(X, Y), parent(W, Z).");
    let m = evaluate(&family(), &[loose], Limits::default())
        .unwrap()
        .metrics();
    assert_eq!(m.true_positives, 2);
    assert!(m.false_positives > 0);
}

#[test]
fn negation_and_recursion_are_evaluated() {
    let data = Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("person(a)"),
            fact("person(b)"),
            fact("person(c)"),
            fact("married(b)"),
        ],
        vec![example("p1", "ancestor(a, c)"), example("p2", "single(c)")],
        vec![example("n1", "ancestor(c, a)"), example("n2", "single(b)")],
    )
    .unwrap();
    let clauses = [
        clause("ancestor(X, Y) :- parent(X, Y)."),
        clause("ancestor(X, Z) :- ancestor(X, Y), parent(Y, Z)."),
        clause("single(X) :- person(X), not married(X)."),
    ];
    let m = evaluate(&data, &clauses, Limits::default())
        .unwrap()
        .metrics();
    assert_eq!(
        (
            m.true_positives,
            m.false_positives,
            m.false_negatives,
            m.true_negatives
        ),
        (2, 0, 0, 2)
    );
}

#[test]
fn an_exhausted_budget_is_an_error_not_zero_coverage() {
    let result = evaluate(&family(), &[clause(GRANDPARENT)], Limits { max_steps: 1 });
    assert!(
        matches!(
            result,
            Err(LearnError::Infer(
                veritas_infer::InferError::BudgetExceeded { .. }
            ))
        ),
        "{result:?}"
    );
}

#[test]
fn a_clause_with_the_wrong_arity_is_refused_not_read_as_covering_nothing() {
    // The examples say grandparent/2; this clause defines grandparent/1.
    let result = evaluate(
        &family(),
        &[clause("grandparent(X) :- parent(X, Y).")],
        Limits::default(),
    );
    assert!(
        matches!(&result, Err(LearnError::Arity { pred, .. }) if pred == "grandparent"),
        "{result:?}"
    );
    // A body that disagrees with the background is the evaluator's refusal.
    let result = evaluate(
        &family(),
        &[clause("grandparent(X, Z) :- parent(X, Y, Z).")],
        Limits::default(),
    );
    assert!(matches!(result, Err(LearnError::Infer(_))), "{result:?}");
}

#[test]
fn a_hypothesis_over_its_size_is_refused() {
    let many = vec![clause(GRANDPARENT); MAX_CLAUSES + 1];
    assert!(matches!(
        evaluate(&family(), &many, Limits::default()),
        Err(LearnError::TooLarge { .. })
    ));
}

#[test]
fn an_example_cannot_be_stated_as_a_background_fact() {
    let leak = Dataset::new(
        vec![fact("grandparent(a, c)")],
        vec![example("p1", "grandparent(a, c).")],
        vec![],
    );
    assert_eq!(
        leak,
        Err(LearnError::ExampleInBackground("grandparent(a, c)".into()))
    );
}

#[test]
fn a_predicate_has_one_arity_across_the_dataset() {
    let clash = Dataset::new(
        vec![fact("parent(a, b)")],
        vec![example("p1", "parent(a)")],
        vec![],
    );
    assert!(matches!(clash, Err(LearnError::Arity { .. })), "{clash:?}");
    let among_examples = Dataset::new(
        vec![],
        vec![example("p1", "g(a, b)")],
        vec![example("n1", "g(a)")],
    );
    assert!(matches!(among_examples, Err(LearnError::Arity { .. })));
}

#[test]
fn only_one_rule_with_a_body_is_a_clause() {
    for bad in [
        "parent(a, b).",
        "a(X) :- b(X). c(Y) :- d(Y).",
        "a(X) :- b(Y).",
        "a(X) :- b(X), not a(X).",
        "a(X) :- b(X)",
        "",
        "a(X) :- .",
        "p(X) :- q(X). r(1).",
    ] {
        assert!(
            matches!(Clause::parse(bad), Err(LearnError::BadClause { .. })),
            "{bad:?}: {:?}",
            Clause::parse(bad)
        );
    }
    let long = format!("a(X) :- b(X), c(\"{}\").", "x".repeat(1100));
    assert!(matches!(
        Clause::parse(&long),
        Err(LearnError::TooLarge { .. })
    ));
}

#[test]
fn a_clause_has_one_canonical_spelling_that_parses_back() {
    let c =
        clause("anc( X ,Y ):-anc(X,Y),   not  blocked(Y, \"a \\\"b\\\"\"), edge(Y,_),edge(Y,3).");
    assert_eq!(
        c.as_str(),
        "anc(X, Y) :- anc(X, Y), not blocked(Y, \"a \\\"b\\\"\"), edge(Y, _), edge(Y, 3)."
    );
    assert_eq!(Clause::parse(c.as_str()).unwrap(), c);
}

#[test]
fn ratios_compare_by_cross_multiplication() {
    let r = |n, d| Ratio::new(n, d).unwrap();
    assert_eq!(r(1, 2), r(2, 4));
    assert!(r(1, 3) < r(1, 2));
    assert!(r(2, 3) > r(3, 5));
    assert!(r(0, 5) < r(1, 1_000_000));
    assert!(Ratio::new(1, 0).is_none());
    assert_eq!(r(3, 4).to_string(), "3/4");
    // Large counts neither overflow nor lose precision.
    assert!(r(usize::MAX - 1, usize::MAX) < r(usize::MAX, usize::MAX));
}

#[test]
fn precision_and_recall_are_undefined_when_nothing_backs_them() {
    let m = Metrics {
        true_positives: 0,
        false_positives: 0,
        false_negatives: 0,
        true_negatives: 3,
    };
    assert!(m.precision().is_none() && m.recall().is_none());
    let m = Metrics {
        true_positives: 2,
        false_positives: 1,
        false_negatives: 2,
        true_negatives: 0,
    };
    assert_eq!(m.precision(), Ratio::new(2, 3));
    assert_eq!(m.recall(), Ratio::new(1, 2));
}

const POOL: [&str; 6] = [
    "anc(X, Y) :- edge(X, Y).",
    "anc(X, Z) :- anc(X, Y), edge(Y, Z).",
    "reach(Y) :- edge(0, Y).",
    "reach(Y) :- reach(X), edge(X, Y).",
    "lonely(X) :- node(X), not reach(X).",
    "both(X, Y) :- edge(X, Y), edge(Y, X).",
];

fn scenario(edges: &[(u8, u8)], picks: &[(u8, u8, u8, bool)]) -> Dataset {
    let mut background: Vec<Fact> = (0..6).map(|n| fact(&format!("node({n})"))).collect();
    background.extend(edges.iter().map(|(a, b)| fact(&format!("edge({a}, {b})"))));
    let (mut positives, mut negatives) = (Vec::new(), Vec::new());
    let mut seen = std::collections::BTreeSet::new();
    for (i, &(kind, a, b, positive)) in picks.iter().enumerate() {
        let atom = match kind % 4 {
            0 => format!("anc({a}, {b})"),
            1 => format!("reach({a})"),
            2 => format!("lonely({a})"),
            _ => format!("both({a}, {b})"),
        };
        if !seen.insert(fact(&atom).as_str().to_owned()) {
            continue;
        }
        let e = example(&format!("e{i:03}"), &atom);
        if positive {
            positives.push(e)
        } else {
            negatives.push(e)
        }
    }
    Dataset::new(background, positives, negatives).unwrap()
}

fn naive(dataset: &Dataset, clauses: &[Clause], limits: Limits) -> Result<Coverage, LearnError> {
    let program = build(dataset, clauses)?;
    let model = program.solve_naive(limits, &[])?;
    read(dataset, &model)
}

proptest! {
    /// The semi-naive evaluator and the textbook one give the same coverage for any subset of a
    /// pool that has recursion and negation, and they agree on whether a small budget is enough.
    #[test]
    fn evaluation_agrees_with_the_naive_reference(
        edges in proptest::collection::vec((0u8..6, 0u8..6), 0..14),
        picks in proptest::collection::vec((0u8..4, 0u8..6, 0u8..6, any::<bool>()), 0..16),
        mask in 0u8..64,
        steps in prop_oneof![Just(40u64), Just(400u64), Just(1_000_000u64)],
    ) {
        let data = scenario(&edges, &picks);
        let clauses: Vec<Clause> = POOL.iter().enumerate()
            .filter(|(i, _)| mask >> i & 1 == 1)
            .map(|(_, text)| clause(text))
            .collect();
        let limits = Limits { max_steps: steps };
        let fast = evaluate(&data, &clauses, limits);
        let slow = naive(&data, &clauses, limits);
        // Under a tight budget the fast loop may finish where the naive one cannot, never the reverse.
        match (&fast, &slow) {
            (Ok(a), Ok(b)) => prop_assert_eq!(a, b),
            (Err(_), Err(_)) | (Ok(_), Err(_)) => {}
            (Err(e), Ok(_)) => prop_assert!(false, "fast failed where naive did not: {e}"),
        }
        if steps == 1_000_000 {
            prop_assert!(fast.is_ok(), "{fast:?}");
            let m = fast.unwrap().metrics();
            prop_assert_eq!(
                m.true_positives + m.false_negatives + m.false_positives + m.true_negatives,
                data.positives().len() + data.negatives().len()
            );
        }
    }
}
