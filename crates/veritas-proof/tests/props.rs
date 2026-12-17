//! The checker receives untrusted graphs, so it must refuse garbage without panicking. That it
//! accepts every real proof is tested in `veritas-engine`, where proofs come from the engine.

use proptest::prelude::*;
use veritas_proof::{Atom, Basis, Graph, Literal, Node, Rule, Term, verify};

fn name() -> impl Strategy<Value = String> {
    proptest::sample::select(vec!["p", "q", "r", "input"]).prop_map(str::to_owned)
}

fn value() -> impl Strategy<Value = String> {
    proptest::sample::select(vec!["a", "b", "1", "\"s\"", "q", "2"]).prop_map(str::to_owned)
}

fn term() -> impl Strategy<Value = Term> {
    prop_oneof![
        value().prop_map(Term::Const),
        proptest::sample::select(vec!["X", "Y", "_#1", "_#2"])
            .prop_map(|n| Term::Var(n.to_owned())),
    ]
}

fn atom() -> impl Strategy<Value = Atom> {
    (name(), proptest::collection::vec(term(), 0..3)).prop_map(|(pred, args)| Atom { pred, args })
}

fn rule() -> impl Strategy<Value = Rule> {
    (
        atom(),
        proptest::collection::vec((atom(), any::<bool>()), 0..3),
    )
        .prop_map(|(head, body)| Rule {
            head,
            body: body
                .into_iter()
                .map(|(atom, negated)| Literal { atom, negated })
                .collect(),
        })
}

fn basis() -> impl Strategy<Value = Basis> {
    prop_oneof![
        Just(Basis::Asserted),
        "[0-9a-f]{0,64}".prop_map(|sha256| Basis::Evidence {
            source: "s".into(),
            sha256
        }),
        (
            0usize..5,
            proptest::collection::vec(0usize..8, 0..4),
            proptest::collection::vec("[a-z_(), 0-9]{0,12}", 0..3),
        )
            .prop_map(|(rule, premises, absent)| Basis::Rule {
                rule,
                premises,
                absent
            }),
    ]
}

fn node() -> impl Strategy<Value = Node> {
    (name(), proptest::collection::vec(value(), 0..3), basis())
        .prop_map(|(pred, args, basis)| Node { pred, args, basis })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    /// Out-of-range ids, self references, cycles and nonsense never panic.
    #[test]
    fn arbitrary_graphs_never_panic(
        rules in proptest::collection::vec(rule(), 0..5),
        nodes in proptest::collection::vec(node(), 0..6),
        root in 0usize..8,
    ) {
        let _ = verify(&rules, &Graph { nodes, root });
    }
}
