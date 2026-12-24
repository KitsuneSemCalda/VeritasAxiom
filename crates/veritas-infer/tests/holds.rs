//! `Model::holds` answers a ground atom exactly as `Model::query` does, without scanning.

use proptest::prelude::*;
use veritas_infer::{InferError, Limits, Program};

fn model(source: &str) -> veritas_infer::Model {
    Program::parse(source)
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

#[test]
fn a_ground_atom_holds_when_the_model_has_it() {
    let m = model(r#"edge(a, b). edge(b, 3). note("x y"). path(X, Y) :- edge(X, Y)."#);
    assert!(m.holds("edge(a, b)").unwrap());
    assert!(m.holds("edge(a, b).").unwrap());
    assert!(m.holds("path(b, 3)").unwrap(), "a derived fact holds");
    assert!(m.holds(r#"note("x y")"#).unwrap());
    assert!(!m.holds("edge(b, a)").unwrap());
    assert!(!m.holds("edge(a, c)").unwrap());
    assert!(!m.holds("note(x)").unwrap(), "a symbol is not a string");
}

#[test]
fn an_unknown_predicate_or_a_wrong_arity_does_not_hold() {
    let m = model("edge(a, b).");
    assert!(!m.holds("nothing(a)").unwrap());
    assert!(!m.holds("edge(a)").unwrap());
    assert!(!m.holds("edge(a, b, c)").unwrap());
}

#[test]
fn a_query_on_an_unknown_predicate_or_arity_is_empty_and_knows_tells_them_apart() {
    let m = model("edge(a, b). reach(X) :- edge(X, _), edge(_, X).");
    assert!(m.query("nothing(X)").unwrap().is_empty());
    assert!(m.query("edge(X)").unwrap().is_empty());
    assert!(m.query("edge(X, Y, Z)").unwrap().is_empty());
    assert!(
        m.query("reach(X)").unwrap().is_empty(),
        "declared, no facts"
    );
    assert!(!m.knows("nothing"));
    assert!(
        m.knows("reach"),
        "a derived predicate with no facts is still known"
    );
    assert!(m.knows("edge"));
}

#[test]
fn only_a_single_ground_atom_is_a_question() {
    let m = model("edge(a, b).");
    for bad in [
        "edge(a, X)",
        "edge(a, _)",
        "edge(a, b). edge(b, c)",
        "",
        "edge(",
    ] {
        assert!(
            matches!(m.holds(bad), Err(InferError::Syntax { .. })),
            "{bad:?}"
        );
    }
}

proptest! {
    /// For any ground atom, `holds` and a non-empty `query` are the same answer.
    #[test]
    fn holds_agrees_with_query_on_ground_atoms(
        edges in proptest::collection::vec((0i64..6, 0i64..6), 0..12),
        probes in proptest::collection::vec((0usize..3, 0i64..7, 0i64..7), 1..20),
    ) {
        let mut source = String::new();
        for (a, b) in &edges {
            source.push_str(&format!("edge({a}, {b}).\n"));
        }
        source.push_str("path(X, Y) :- edge(X, Y).\npath(X, Z) :- path(X, Y), edge(Y, Z).\n");
        let m = model(&source);
        for (kind, a, b) in probes {
            let atom = match kind {
                0 => format!("edge({a}, {b})"),
                1 => format!("path({a}, {b})"),
                _ => format!("missing({a}, {b})"),
            };
            prop_assert_eq!(m.holds(&atom).unwrap(), !m.query(&atom).unwrap().is_empty(), "{}", atom);
        }
    }
}
