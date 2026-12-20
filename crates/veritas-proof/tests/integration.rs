//! Integration tests: whole graphs over multi-rule programs, and systematic tampering.

mod common;

use common::*;
use veritas_proof::{Basis, Fault, Graph, Node, Rule, verify};

/// `ancestor` over a four-person chain, proved the way a recursive engine would.
fn ancestry() -> (Vec<Rule>, Graph) {
    let rules = vec![
        fact(atom("parent", vec![c("alice"), c("bob")])), // 0
        fact(atom("parent", vec![c("bob"), c("carol")])), // 1
        fact(atom("parent", vec![c("carol"), c("dave")])), // 2
        rule(
            atom("ancestor", vec![v("X"), v("Y")]),
            vec![pos(atom("parent", vec![v("X"), v("Y")]))],
        ), // 3
        rule(
            atom("ancestor", vec![v("X"), v("Z")]),
            vec![
                pos(atom("parent", vec![v("X"), v("Y")])),
                pos(atom("ancestor", vec![v("Y"), v("Z")])),
            ],
        ), // 4
    ];
    let graph = Graph {
        nodes: vec![
            node("parent", &["carol", "dave"], Basis::Asserted), // 0
            node("ancestor", &["carol", "dave"], derived(3, &[0], &[])), // 1
            node("parent", &["bob", "carol"], Basis::Asserted),  // 2
            node("ancestor", &["bob", "dave"], derived(4, &[2, 1], &[])), // 3
            node("parent", &["alice", "bob"], Basis::Asserted),  // 4
            node("ancestor", &["alice", "dave"], derived(4, &[4, 3], &[])), // 5
        ],
        root: 5,
    };
    (rules, graph)
}

#[test]
fn a_recursive_derivation_is_accepted() {
    let (rules, graph) = ancestry();
    let report = verify(&rules, &graph).unwrap();
    assert_eq!(report.nodes, 6);
    assert!(report.negations_assumed.is_empty());
}

#[test]
fn skipping_a_link_of_the_chain_is_refused() {
    let (rules, mut graph) = ancestry();
    // Claim alice is an ancestor of dave straight from parent(alice, bob) and ancestor(carol, dave).
    graph.nodes[5].basis = derived(4, &[4, 1], &[]);
    assert_eq!(
        verify(&rules, &graph).unwrap_err().fault,
        Fault::PremiseMismatch
    );
}

#[test]
fn a_shared_premise_appears_once_and_serves_two_users() {
    let rules = vec![
        fact(atom("p", vec![c("a")])),
        rule(atom("q", vec![v("X")]), vec![pos(atom("p", vec![v("X")]))]),
        rule(atom("r", vec![v("X")]), vec![pos(atom("p", vec![v("X")]))]),
        rule(
            atom("both", vec![v("X")]),
            vec![pos(atom("q", vec![v("X")])), pos(atom("r", vec![v("X")]))],
        ),
    ];
    let graph = Graph {
        nodes: vec![
            node("p", &["a"], Basis::Asserted),
            node("q", &["a"], derived(1, &[0], &[])),
            node("r", &["a"], derived(2, &[0], &[])),
            node("both", &["a"], derived(3, &[1, 2], &[])),
        ],
        root: 3,
    };
    assert_eq!(verify(&rules, &graph).unwrap().nodes, 4);
}

#[test]
fn anonymous_variables_match_anything_and_bind_nothing() {
    let rules = vec![
        fact(atom("edge", vec![c("a"), c("b")])),
        fact(atom("edge", vec![c("c"), c("d")])),
        rule(
            atom("has_edge", vec![]),
            vec![pos(atom("edge", vec![v("_#1"), v("_#2")]))],
        ),
    ];
    let graph = Graph {
        nodes: vec![
            node("edge", &["c", "d"], Basis::Asserted),
            node("has_edge", &[], derived(2, &[0], &[])),
        ],
        root: 1,
    };
    assert!(verify(&rules, &graph).is_ok());
}

#[test]
fn a_negated_claim_the_graph_itself_contradicts_is_refused() {
    // review(a) relies on `not waived(a)`, but the graph also contains waived(a).
    let mut rules = policy();
    rules.push(fact(atom("waived", vec![c("a")]))); // 5
    let mut graph = review_proof();
    graph
        .nodes
        .insert(0, node("waived", &["a"], Basis::Asserted));
    // Renumber: everything after the new node 0 shifts by one.
    graph.nodes[3].basis = derived(3, &[1, 2], &[]);
    graph.nodes[4].basis = derived(4, &[3], &["waived(a)"]);
    graph.root = 4;
    let rejected = verify(&rules, &graph).unwrap_err();
    assert_eq!(rejected.fault, Fault::AbsentContradicted);
    assert_eq!(rejected.node, 4);
}

#[test]
fn every_single_field_change_to_a_good_proof_is_refused() {
    let rules = policy();
    let good = review_proof();
    assert!(verify(&rules, &good).is_ok());

    let mut mutants: Vec<Graph> = Vec::new();
    for i in 0..good.nodes.len() {
        let mut g = good.clone();
        g.nodes[i].pred.push('x');
        mutants.push(g);

        let mut g = good.clone();
        g.nodes[i].args.push("extra".into());
        mutants.push(g);

        let mut g = good.clone();
        if let Some(first) = g.nodes[i].args.first_mut() {
            *first = "other".into();
            mutants.push(g);
        }

        let mut g = good.clone();
        g.nodes[i].basis = Basis::Asserted;
        if g.nodes[i].basis != good.nodes[i].basis {
            mutants.push(g);
        }

        if let Basis::Rule { rule: r, .. } = &good.nodes[i].basis {
            let next = (*r + 1) % rules.len();
            let mut g = good.clone();
            g.nodes[i].basis = Basis::Rule {
                rule: next,
                premises: vec![0],
                absent: vec![],
            };
            mutants.push(g);

            let mut g = good.clone();
            if let Basis::Rule { premises, .. } = &mut g.nodes[i].basis {
                premises.reverse();
                premises.push(0);
            }
            mutants.push(g);

            let mut g = good.clone();
            if let Basis::Rule { absent, .. } = &mut g.nodes[i].basis {
                absent.push("waived(zzz)".into());
            }
            mutants.push(g);

            let mut g = good.clone();
            if let Basis::Rule { premises, .. } = &mut g.nodes[i].basis {
                premises.pop();
            }
            mutants.push(g);
        }
    }
    let other_root = |root: usize| Graph {
        root,
        ..good.clone()
    };
    mutants.push(other_root(0));
    mutants.push(other_root(2));
    mutants.push(other_root(99));

    for (n, mutant) in mutants.iter().enumerate() {
        assert!(
            verify(&rules, mutant).is_err(),
            "mutant {n} was accepted: {mutant:?}"
        );
    }
}

#[test]
fn nodes_may_be_cloned_and_compared_so_callers_can_diff_proofs() {
    let a = review_proof();
    let b = a.clone();
    assert_eq!(a, b);
    let c: Vec<Node> = a.nodes.iter().rev().cloned().collect();
    assert_ne!(a.nodes, c);
}
