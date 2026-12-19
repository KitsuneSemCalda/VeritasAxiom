//! Unit tests: each way a single node can be refused, and the shape of what is returned.

mod common;

use common::*;
use veritas_proof::{Basis, Fault, Graph, verify};

fn fault(graph: &Graph) -> Fault {
    verify(&policy(), graph).unwrap_err().fault
}

#[test]
fn the_reference_proof_is_accepted() {
    let report = verify(&policy(), &review_proof()).unwrap();
    assert_eq!(report.nodes, 4);
    assert_eq!(report.negations_assumed, ["waived(a)"]);
}

#[test]
fn a_root_outside_the_graph_is_refused() {
    let mut g = review_proof();
    g.root = 4;
    assert_eq!(fault(&g), Fault::BadRoot);
    let empty = Graph {
        nodes: vec![],
        root: 0,
    };
    assert_eq!(fault(&empty), Fault::BadRoot);
}

#[test]
fn an_asserted_node_must_be_written_in_the_rules() {
    let mut g = review_proof();
    g.nodes[1].args = vec!["zzz".into()];
    assert_eq!(fault(&g), Fault::NotAsserted);
}

#[test]
fn evidence_for_an_undeclared_predicate_is_refused() {
    let mut g = review_proof();
    g.nodes[0].pred = "secret".into();
    g.nodes[0].basis = evidence("secret(a)");
    assert_eq!(fault(&g), Fault::UndeclaredInput);
}

#[test]
fn evidence_with_the_wrong_arity_is_refused() {
    let mut g = review_proof();
    g.nodes[0].args = vec!["a".into(), "b".into()];
    g.nodes[0].basis = evidence("changed(a, b)");
    assert_eq!(fault(&g), Fault::UndeclaredInput);
}

#[test]
fn evidence_whose_hash_is_not_its_own_is_refused() {
    let mut g = review_proof();
    g.nodes[0].basis = evidence("changed(b)");
    assert_eq!(fault(&g), Fault::BadHash);
}

#[test]
fn the_evidence_source_label_is_not_checked() {
    let mut g = review_proof();
    g.nodes[0].basis = Basis::Evidence {
        source: "anything at all".into(),
        sha256: sha("changed(a)"),
    };
    assert!(verify(&policy(), &g).is_ok());
}

#[test]
fn an_unknown_rule_index_is_refused() {
    let mut g = review_proof();
    g.nodes[2].basis = derived(99, &[0, 1], &[]);
    assert_eq!(fault(&g), Fault::UnknownRule);
}

#[test]
fn a_fact_cannot_be_used_as_a_derivation_rule() {
    let mut g = review_proof();
    g.nodes[2].basis = derived(1, &[0, 1], &[]);
    assert_eq!(fault(&g), Fault::RuleHasNoBody);
}

#[test]
fn the_number_of_premises_must_match_the_rule() {
    let mut g = review_proof();
    g.nodes[2].basis = derived(3, &[0], &[]);
    assert_eq!(fault(&g), Fault::WrongShape);
    g.nodes[2].basis = derived(3, &[0, 1, 1], &[]);
    assert_eq!(fault(&g), Fault::WrongShape);
}

#[test]
fn a_premise_must_come_before_the_node_that_uses_it() {
    let mut g = review_proof();
    g.nodes[2].basis = derived(3, &[0, 2], &[]);
    assert_eq!(fault(&g), Fault::PremiseOrder);
}

#[test]
fn premises_in_the_wrong_order_do_not_match_the_literals() {
    let mut g = review_proof();
    g.nodes[2].basis = derived(3, &[1, 0], &[]);
    assert_eq!(fault(&g), Fault::PremiseMismatch);
}

#[test]
fn a_head_that_is_not_what_the_rule_derives_is_refused() {
    let mut g = review_proof();
    g.nodes[2].args = vec!["b".into()];
    assert_eq!(fault(&g), Fault::HeadMismatch);
}

#[test]
fn the_absent_literal_must_be_the_instantiated_negation() {
    let mut g = review_proof();
    g.nodes[3].basis = derived(4, &[2], &["waived(b)"]);
    assert_eq!(fault(&g), Fault::AbsentMismatch);
}

#[test]
fn a_node_nobody_uses_is_refused() {
    let mut g = review_proof();
    g.nodes.insert(0, node("flagged", &["a"], Basis::Asserted));
    // Everything shifts by one, so renumber the references.
    g.nodes[3].basis = derived(3, &[1, 2], &[]);
    g.nodes[4].basis = derived(4, &[3], &["waived(a)"]);
    g.root = 4;
    assert_eq!(fault(&g), Fault::Unreachable);
}

#[test]
fn a_rejection_names_its_node_and_prints_it() {
    let mut g = review_proof();
    g.nodes[0].basis = evidence("nope");
    let rejected = verify(&policy(), &g).unwrap_err();
    assert_eq!(rejected.node, 0);
    assert_eq!(rejected.to_string(), "node 0: BadHash");
}

// ---- constants and wildcards in a rule body (found by mutation testing) ----------------------
//
// Replacing `==` by `!=` in the constant arm of the unifier, or the wildcard arm by `false`,
// survived every earlier test: no proof used a rule with a constant or a wildcard in its body.

/// `0 input(seen, 2).  1 hit(X) :- seen(X, k).`
fn constant_rules() -> Vec<veritas_proof::Rule> {
    vec![
        fact(atom("input", vec![c("seen"), c("2")])),
        rule(
            atom("hit", vec![v("X")]),
            vec![pos(atom("seen", vec![v("X"), c("k")]))],
        ),
    ]
}

fn hit_proof(second: &str) -> Graph {
    Graph {
        nodes: vec![
            node(
                "seen",
                &["a", second],
                evidence(&format!("seen(a, {second})")),
            ),
            node("hit", &["a"], derived(1, &[0], &[])),
        ],
        root: 1,
    }
}

#[test]
fn a_constant_in_a_rule_body_must_equal_the_premise_argument() {
    verify(&constant_rules(), &hit_proof("k")).expect("seen(a, k) matches seen(X, k)");
    let wrong = verify(&constant_rules(), &hit_proof("z")).unwrap_err();
    assert_eq!(wrong.fault, Fault::PremiseMismatch);
}

#[test]
fn a_wildcard_matches_anything_even_twice_in_one_literal() {
    // The checker takes rules as data, so it cannot rely on the parser giving each `_` its own
    // name: two wildcards that share a name must still match two different values.
    let rules = vec![
        fact(atom("input", vec![c("pair"), c("3")])),
        rule(
            atom("has", vec![v("X")]),
            vec![pos(atom("pair", vec![v("X"), v("_#0"), v("_#0")]))],
        ),
    ];
    let graph = Graph {
        nodes: vec![
            node("pair", &["a", "b", "c"], evidence("pair(a, b, c)")),
            node("has", &["a"], derived(1, &[0], &[])),
        ],
        root: 1,
    };
    verify(&rules, &graph).expect("wildcards bind nothing");
    // A named variable repeated is a join and does refuse the same premise.
    let mut joined = rules.clone();
    joined[1].body[0].atom.args[2] = v("Y");
    joined[1].body[0].atom.args[1] = v("Y");
    assert_eq!(
        verify(&joined, &graph).unwrap_err().fault,
        Fault::PremiseMismatch
    );
}
