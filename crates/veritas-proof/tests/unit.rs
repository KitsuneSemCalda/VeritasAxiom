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
