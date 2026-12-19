//! End-to-end scenarios: an auditor receives rules and a proof from an untrusted agent and decides
//! whether to believe the conclusion. Each attack is something a dishonest or confused agent could
//! plausibly send; each must be refused, and the honest proof must pass.

mod common;

use common::*;
use veritas_proof::{Basis, Fault, Graph, Rule, verify};

/// A payment policy:
///
/// ```text
/// input(amount_over_limit, 1).   input(vendor_known, 1).
/// needs_approval(P) :- amount_over_limit(P).
/// auto_pay(P)       :- vendor_known(P), not needs_approval(P).
/// ```
fn payments() -> Vec<Rule> {
    vec![
        fact(atom("input", vec![c("amount_over_limit"), c("1")])), // 0
        fact(atom("input", vec![c("vendor_known"), c("1")])),      // 1
        rule(
            atom("needs_approval", vec![v("P")]),
            vec![pos(atom("amount_over_limit", vec![v("P")]))],
        ), // 2
        rule(
            atom("auto_pay", vec![v("P")]),
            vec![
                pos(atom("vendor_known", vec![v("P")])),
                neg(atom("needs_approval", vec![v("P")])),
            ],
        ), // 3
    ]
}

fn honest_auto_pay() -> Graph {
    Graph {
        nodes: vec![
            node("vendor_known", &["inv1"], evidence("vendor_known(inv1)")),
            node(
                "auto_pay",
                &["inv1"],
                derived(3, &[0], &["needs_approval(inv1)"]),
            ),
        ],
        root: 1,
    }
}

#[test]
fn the_honest_proof_is_accepted_and_names_the_negation_to_confirm() {
    let report = verify(&payments(), &honest_auto_pay()).unwrap();
    assert_eq!(report.nodes, 2);
    // The checker cannot see the whole model, so it hands this claim back to the caller.
    assert_eq!(report.negations_assumed, ["needs_approval(inv1)"]);
}

#[test]
fn an_agent_inventing_a_fact_the_policy_never_asserted_is_caught() {
    let mut g = honest_auto_pay();
    // Pretend `vendor_known(inv1)` is part of the policy instead of a supplied input.
    g.nodes[0].basis = Basis::Asserted;
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::NotAsserted
    );
}

#[test]
fn an_agent_hashing_a_different_fact_than_it_claims_is_caught() {
    let mut g = honest_auto_pay();
    g.nodes[0].basis = evidence("vendor_known(inv2)");
    assert_eq!(verify(&payments(), &g).unwrap_err().fault, Fault::BadHash);
}

#[test]
fn an_agent_smuggling_in_an_undeclared_input_is_caught() {
    let mut g = honest_auto_pay();
    g.nodes[0].pred = "vendor_whitelisted".into();
    g.nodes[0].basis = evidence("vendor_whitelisted(inv1)");
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::UndeclaredInput
    );
}

#[test]
fn an_agent_reusing_one_proof_for_another_invoice_is_caught() {
    let mut g = honest_auto_pay();
    g.nodes[1].args = vec!["inv2".into()];
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::HeadMismatch
    );
}

#[test]
fn an_agent_dropping_the_negated_check_is_caught() {
    let mut g = honest_auto_pay();
    if let Basis::Rule { absent, .. } = &mut g.nodes[1].basis {
        absent.clear();
    }
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::WrongShape
    );
}

#[test]
fn an_agent_proving_auto_pay_while_also_proving_approval_is_needed_is_caught() {
    let g = Graph {
        nodes: vec![
            node("vendor_known", &["inv1"], evidence("vendor_known(inv1)")),
            node(
                "amount_over_limit",
                &["inv1"],
                evidence("amount_over_limit(inv1)"),
            ),
            node("needs_approval", &["inv1"], derived(2, &[1], &[])),
            node(
                "auto_pay",
                &["inv1"],
                derived(3, &[0], &["needs_approval(inv1)"]),
            ),
        ],
        root: 3,
    };
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::AbsentContradicted
    );
}

#[test]
fn an_agent_padding_the_proof_with_noise_is_caught() {
    let mut g = honest_auto_pay();
    g.nodes.insert(
        0,
        node("vendor_known", &["inv9"], evidence("vendor_known(inv9)")),
    );
    g.nodes[2].basis = derived(3, &[1], &["needs_approval(inv1)"]);
    g.root = 2;
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::Unreachable
    );
}

#[test]
fn an_agent_building_a_cycle_is_caught_by_the_ordering_rule() {
    let g = Graph {
        nodes: vec![
            node("needs_approval", &["x"], derived(2, &[1], &[])),
            node("amount_over_limit", &["x"], derived(2, &[0], &[])),
        ],
        root: 0,
    };
    assert_eq!(
        verify(&payments(), &g).unwrap_err().fault,
        Fault::PremiseOrder
    );
}

#[test]
fn hostile_sizes_are_refused_without_a_panic() {
    let wide = Graph {
        nodes: vec![node(
            "p",
            &["a"],
            derived(3, &[usize::MAX, usize::MAX], &[]),
        )],
        root: 0,
    };
    assert!(verify(&payments(), &wide).is_err());
    let long_args: Vec<String> = (0..10_000).map(|n| n.to_string()).collect();
    let mut g = honest_auto_pay();
    g.nodes[0].args = long_args;
    assert!(verify(&payments(), &g).is_err());
    assert!(verify(&[], &honest_auto_pay()).is_err());
}
