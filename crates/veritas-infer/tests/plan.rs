//! The join order is a cost decision: it never changes a model or a proof.

use proptest::prelude::*;
use veritas_infer::{InferError, Limits, Program};

fn limits(max_steps: u64) -> Limits {
    Limits { max_steps }
}

/// A rule written with an unrelated pair of literals first and the one that joins them last.
fn product_first(n: usize) -> String {
    let mut source = String::new();
    for i in 0..n {
        source.push_str(&format!("a({i}). b({i}). c({i}, {i}).\n"));
    }
    source.push_str("r(X, Y) :- a(X), b(Y), c(X, Y).\n");
    source
}

#[test]
fn a_body_that_joins_unrelated_literals_first_does_not_build_their_product() {
    let program = Program::parse(&product_first(300)).unwrap();
    // 300 x 300 candidate pairs would take over 90 000 steps in the written order.
    let budget = limits(5_000);
    let planned = program
        .solve(budget)
        .expect("planned order fits the budget");
    assert_eq!(planned.query("r(X, Y)").unwrap().len(), 300);
    assert!(matches!(
        program.solve_unplanned(budget, &[]),
        Err(InferError::BudgetExceeded { .. })
    ));
    // The same answer in all three, on a size the naive loop can finish.
    let small = Program::parse(&product_first(40)).unwrap();
    let big = limits(10_000_000);
    let planned = small.solve(big).unwrap();
    let written = small.solve_unplanned(big, &[]).unwrap();
    let naive = small.solve_naive(big, &[]).unwrap();
    assert_eq!(planned.query("r(X, Y)").unwrap().len(), 40);
    assert_eq!(
        planned.query("r(X, Y)").unwrap(),
        written.query("r(X, Y)").unwrap()
    );
    assert_eq!(
        planned.query("r(X, Y)").unwrap(),
        naive.query("r(X, Y)").unwrap()
    );
}

/// `z` has no arguments and nothing derives it. A literal with no variables can be looked up, so the
/// planner joins it right after the first literal and the empty table ends every binding there. If
/// it were treated as unusable, the planner would join `c` and `b` first and build their bindings.
#[test]
fn a_literal_without_arguments_is_joined_as_soon_as_it_can_be_looked_up() {
    let mut source = String::from("z :- gone.\n");
    for i in 0..300 {
        source.push_str(&format!("a({i}). b({i}). c({i}, {i}).\n"));
    }
    source.push_str("r(X, Y) :- a(X), b(Y), z, c(X, Y).\n");
    let program = Program::parse(&source).unwrap();
    let planned = program
        .solve(limits(500))
        .expect("the empty literal ends each binding at once");
    assert!(planned.query("r(X, Y)").unwrap().is_empty());
    // Written order joins b(Y) with every a(X) before it reaches z.
    assert!(matches!(
        program.solve_unplanned(limits(500), &[]),
        Err(InferError::BudgetExceeded { .. })
    ));
}

#[test]
fn premises_are_reported_in_the_order_the_rule_is_written() {
    let program = Program::parse("a(1). b(2). c(1, 2). r(X, Y) :- a(X), b(Y), c(X, Y).").unwrap();
    let planned = program.solve(Limits::default()).unwrap();
    let written = program.solve_unplanned(Limits::default(), &[]).unwrap();
    let proof = planned.explain("r(1, 2)").unwrap().unwrap();
    assert_eq!(proof, written.explain("r(1, 2)").unwrap().unwrap());
    let text = format!("{proof:?}");
    let (a, b, c) = (
        text.find("a(1)").unwrap(),
        text.find("b(2)").unwrap(),
        text.find("c(1, 2)").unwrap(),
    );
    assert!(a < b && b < c, "premises out of written order: {text}");
}

#[test]
fn of_two_derivations_of_a_fact_the_one_the_written_order_finds_first_is_kept() {
    // Written order enumerates b first, so it finds b(1, 9) before b(2, 8). The planned order joins
    // c(X, W) before b(Y, W) and meets W = 8 first. The proof must still be the written order's.
    let program =
        Program::parse("a(0). b(1, 9). b(2, 8). c(0, 8). c(0, 9). r(X) :- a(X), b(Y, W), c(X, W).")
            .unwrap();
    let planned = program.solve(Limits::default()).unwrap();
    let written = program.solve_unplanned(Limits::default(), &[]).unwrap();
    let proof = planned.explain("r(0)").unwrap().unwrap();
    assert_eq!(proof, written.explain("r(0)").unwrap().unwrap());
    assert!(format!("{proof:?}").contains("b(1, 9)"), "{proof:?}");
}

const PREDICATES: [(&str, usize); 5] = [("p", 1), ("q", 1), ("r", 2), ("s", 2), ("t", 3)];
const TERMS: [&str; 6] = ["X", "Y", "Z", "W", "1", "2"];

fn literal() -> impl Strategy<Value = (usize, Vec<usize>)> {
    (0..PREDICATES.len()).prop_flat_map(|p| {
        (
            Just(p),
            proptest::collection::vec(0..TERMS.len(), PREDICATES[p].1),
        )
    })
}

fn render(p: usize, args: &[usize]) -> String {
    let terms: Vec<&str> = args.iter().map(|&a| TERMS[a]).collect();
    format!("{}({})", PREDICATES[p].0, terms.join(", "))
}

type Fact = (usize, Vec<i64>);

fn facts() -> impl Strategy<Value = Vec<Fact>> {
    proptest::collection::vec(
        (0..PREDICATES.len())
            .prop_flat_map(|p| (Just(p), proptest::collection::vec(0i64..4, PREDICATES[p].1))),
        0..30,
    )
}

fn program_text(
    body: &[(usize, Vec<usize>)],
    negated: Option<usize>,
    recursive: bool,
    base: &[Fact],
) -> Option<String> {
    let vars: Vec<&str> = body
        .iter()
        .flat_map(|(_, args)| args.iter().map(|&a| TERMS[a]))
        .filter(|t| t.chars().all(char::is_alphabetic))
        .collect();
    let first = *vars.first()?;
    let second = vars.get(1).copied().unwrap_or(first);
    let mut source = String::new();
    for (p, args) in base {
        let values: Vec<String> = args.iter().map(ToString::to_string).collect();
        source.push_str(&format!("{}({}).\n", PREDICATES[*p].0, values.join(", ")));
    }
    let mut parts: Vec<String> = body.iter().map(|(p, args)| render(*p, args)).collect();
    if let Some(v) = negated {
        parts.push(format!("not q({})", vars[v % vars.len()]));
    }
    source.push_str(&format!("h({first}, {second}) :- {}.\n", parts.join(", ")));
    if recursive {
        source.push_str("h(X, Y) :- h(X, Z), s(Z, Y).\n");
    }
    Some(source)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// For any body, with negation and recursion too, joining in the planned order gives the same
    /// facts and the same proof for every fact as the written order, and the same facts as the
    /// naive loop.
    #[test]
    fn the_planned_order_gives_the_same_model_and_the_same_proofs(
        body in proptest::collection::vec(literal(), 2..5),
        negated in proptest::option::of(0usize..4),
        recursive in any::<bool>(),
        base in facts(),
    ) {
        let Some(source) = program_text(&body, negated, recursive, &base) else { return Ok(()); };
        let Ok(program) = Program::parse(&source) else { return Ok(()); };
        let budget = limits(200_000);
        let planned = program.solve(budget);
        let written = program.solve_unplanned(budget, &[]);
        let (Ok(planned), Ok(written)) = (planned, written) else { return Ok(()); };
        let naive = program.solve_naive(limits(5_000_000), &[]);
        for (pred, arity) in PREDICATES.iter().copied().chain([("h", 2)]) {
            let vars: Vec<String> = (0..arity).map(|i| format!("V{i}")).collect();
            let query = format!("{pred}({})", vars.join(", "));
            let found = planned.query(&query).unwrap();
            prop_assert_eq!(&found, &written.query(&query).unwrap(), "{}", source);
            if let Ok(naive) = &naive {
                prop_assert_eq!(&found, &naive.query(&query).unwrap(), "{}", source);
            }
            for binding in found {
                let values: Vec<String> = vars.iter().map(|v| binding[v].to_string()).collect();
                let fact = format!("{pred}({})", values.join(", "));
                prop_assert_eq!(
                    planned.explain(&fact).unwrap(),
                    written.explain(&fact).unwrap(),
                    "proof of {} in\n{}", fact, source
                );
            }
        }
    }

    /// When the written order already joins each literal to what came before, planning changes
    /// nothing, not even how many steps it takes: the same budget succeeds or fails for both. The
    /// bodies are trees: each literal shares a variable with an earlier one, often with several
    /// candidates for what to join next.
    #[test]
    fn a_connected_body_costs_exactly_what_it_did(
        shape in proptest::collection::vec((0usize..2, any::<bool>(), 0usize..4), 1..5),
        base in proptest::collection::vec((0i64..5, 0i64..5), 0..25),
        steps in prop_oneof![Just(5u64), Just(40u64), Just(120u64), Just(300u64), Just(100_000u64)],
    ) {
        let mut source = String::new();
        for (i, (a, b)) in base.iter().enumerate() {
            source.push_str(&format!("{}({a}, {b}).\n", if i % 2 == 0 { "e" } else { "f" }));
        }
        let body: Vec<String> = shape
            .iter()
            .enumerate()
            .map(|(i, (which, flip, anchor))| {
                let name = ["e", "f"][*which];
                // The shared variable is one of V0..=Vi; the new one is V(i+1).
                let (old, new) = (format!("V{}", anchor % (i + 1)), format!("V{}", i + 1));
                if *flip { format!("{name}({new}, {old})") } else { format!("{name}({old}, {new})") }
            })
            .collect();
        source.push_str(&format!("h(V0, V{}) :- {}.\n", shape.len(), body.join(", ")));
        let program = Program::parse(&source).unwrap();
        let planned = program.solve(limits(steps));
        let written = program.solve_unplanned(limits(steps), &[]);
        prop_assert_eq!(planned.is_ok(), written.is_ok(), "{}", source);
        if let (Ok(planned), Ok(written)) = (planned, written) {
            prop_assert_eq!(planned.query("h(A, B)").unwrap(), written.query("h(A, B)").unwrap());
        }
    }
}
