//! End-to-end scenarios: a realistic rule set from source text to an explained decision, the way
//! the engine drives the library for one task.

use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use veritas_infer::{Basis, Limits, Model, Program, ProofGraph, TaskFact};

/// Deployment gate: who may ship what, with an approval trail.
const GATE: &str = r#"
input(requested, 2).
input(approved_by, 2).
input(incident_open, 1).

owner(alice, billing). owner(bob, search). owner(carol, billing).
critical(billing).
lead(dana).

owns(U, S)         :- owner(U, S).
has_approval(S)    :- approved_by(S, _).
lead_approved(S)   :- approved_by(S, A), lead(A).
frozen(S)          :- incident_open(S).
may_deploy(U, S)   :- requested(U, S), owns(U, S), not frozen(S), not critical(S).
may_deploy(U, S)   :- requested(U, S), owns(U, S), not frozen(S), critical(S), lead_approved(S).
denied(U, S)       :- requested(U, S), not may_deploy(U, S).
"#;

fn task(items: &[(&str, &str)]) -> Vec<TaskFact> {
    items
        .iter()
        .map(|(a, s)| TaskFact::parse(a, s).unwrap())
        .collect()
}

fn solve(items: &[(&str, &str)]) -> Model {
    Program::parse(GATE)
        .unwrap()
        .solve_with(Limits::default(), &task(items))
        .unwrap()
}

fn holds(model: &Model, query: &str) -> bool {
    !model.query(query).unwrap().is_empty()
}

fn sha(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

#[test]
fn inequality_is_not_part_of_the_language_so_a_rule_using_it_is_refused() {
    assert!(Program::parse("p(X, Y) :- q(X), q(Y), X != Y. q(1).").is_err());
}

#[test]
fn an_owner_may_deploy_a_noncritical_service() {
    let m = solve(&[("requested(bob, search)", "chat")]);
    assert!(holds(&m, "may_deploy(bob, search)"));
    assert!(!holds(&m, "denied(bob, search)"));
}

#[test]
fn a_non_owner_is_denied() {
    let m = solve(&[("requested(bob, billing)", "chat")]);
    assert!(!holds(&m, "may_deploy(bob, billing)"));
    assert!(holds(&m, "denied(bob, billing)"));
}

#[test]
fn a_critical_service_needs_a_leads_approval() {
    let without = solve(&[("requested(alice, billing)", "chat")]);
    assert!(holds(&without, "denied(alice, billing)"));
    let with_peer = solve(&[
        ("requested(alice, billing)", "chat"),
        ("approved_by(billing, carol)", "ticket"),
    ]);
    assert!(
        holds(&with_peer, "denied(alice, billing)"),
        "a peer is not a lead"
    );
    let with_lead = solve(&[
        ("requested(alice, billing)", "chat"),
        ("approved_by(billing, dana)", "ticket"),
    ]);
    assert!(holds(&with_lead, "may_deploy(alice, billing)"));
}

#[test]
fn an_open_incident_freezes_everything_even_with_approval() {
    let m = solve(&[
        ("requested(alice, billing)", "chat"),
        ("approved_by(billing, dana)", "ticket"),
        ("incident_open(billing)", "pager"),
    ]);
    assert!(holds(&m, "denied(alice, billing)"));
    assert!(!holds(&m, "may_deploy(alice, billing)"));
}

#[test]
fn the_explanation_of_an_approval_names_every_supporting_claim_and_its_origin() {
    let m = solve(&[
        ("requested(alice, billing)", "chat"),
        ("approved_by(billing, dana)", "ticket"),
    ]);
    let proof: ProofGraph = m.explain("may_deploy(alice, billing)").unwrap().unwrap();

    let mut sources: Vec<(String, String)> = Vec::new();
    let mut absent_claims = Vec::new();
    for node in &proof.nodes {
        match &node.basis {
            Basis::Evidence { source, sha256, .. } => {
                assert_eq!(*sha256, sha(&node.fact), "hash of {}", node.fact);
                sources.push((node.fact.clone(), source.clone()));
            }
            Basis::Rule { absent, .. } => absent_claims.extend(absent.clone()),
            Basis::Asserted => {}
        }
    }
    sources.sort();
    assert_eq!(
        sources,
        [
            ("approved_by(billing, dana)".to_owned(), "ticket".to_owned()),
            ("requested(alice, billing)".to_owned(), "chat".to_owned()),
        ]
    );
    assert!(
        absent_claims.iter().any(|a| a == "frozen(billing)"),
        "{absent_claims:?}"
    );
}

#[test]
fn explaining_the_same_decision_twice_gives_the_same_proof() {
    let items = [
        ("requested(alice, billing)", "chat"),
        ("approved_by(billing, dana)", "ticket"),
    ];
    let a = solve(&items)
        .explain("may_deploy(alice, billing)")
        .unwrap()
        .unwrap();
    let b = solve(&items)
        .explain("may_deploy(alice, billing)")
        .unwrap()
        .unwrap();
    assert_eq!(a, b);
}

#[test]
fn the_order_of_task_facts_does_not_change_any_answer() {
    let mut items = vec![
        ("requested(alice, billing)", "chat"),
        ("requested(bob, search)", "chat"),
        ("approved_by(billing, dana)", "ticket"),
        ("incident_open(search)", "pager"),
    ];
    let forward = solve(&items);
    items.reverse();
    let backward = solve(&items);
    for query in ["may_deploy(U, S)", "denied(U, S)", "frozen(S)"] {
        assert_eq!(
            forward.query(query).unwrap(),
            backward.query(query).unwrap(),
            "{query}"
        );
    }
}
