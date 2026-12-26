//! Truth maintenance: dependencies, invalidation, alternative justifications, conflicts, and a
//! differential check of the fixpoint against a recursive reference on random dependency graphs.

use std::collections::BTreeSet;
use std::path::PathBuf;

use proptest::prelude::*;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::names::{ConstitutionVersion, EntityId};
use veritas_engine::{
    Conflict, Graph, Justification, Ledger, Refusal, Request, Support, build_model,
    constitution_version,
};
use veritas_infer::{Limits, Model};

fn load() -> (Model, ConstitutionVersion) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root).unwrap()).unwrap();
    let constitution = Constitution::load(&root, &manifest).unwrap();
    (
        build_model(&constitution, Limits::default()).unwrap(),
        constitution_version(&constitution),
    )
}

fn graph(entities: &[&str]) -> Graph {
    let mut g = Graph::new();
    for e in entities {
        g.declare(e, "claim").unwrap();
    }
    g
}

fn just(id: &str, conclusion: &str, premises: &[&str]) -> Justification {
    Justification {
        id: id.parse().unwrap(),
        conclusion: conclusion.parse().unwrap(),
        premises: premises.iter().map(|p| (*p).parse().unwrap()).collect(),
        rule: "modus_ponens".into(),
        engine: false,
    }
}

fn change(entity: &str, axis: &str, to: &str) -> Request {
    Request {
        entity: entity.parse().unwrap(),
        kind: "claim".into(),
        axis: axis.into(),
        to: to.into(),
        rule: "observation".into(),
        evidence: vec!["obs-1".parse().unwrap()],
        origin: "observed".into(),
        authority: None,
        justification: "the file changed".into(),
    }
}

#[test]
fn losing_a_premise_invalidates_what_rested_only_on_it() {
    let (model, v) = load();
    let mut g = graph(&["e1", "c1", "k"]);
    g.justify(just("j1", "c1", &["e1"])).unwrap();
    g.justify(just("j2", "k", &["c1"])).unwrap();
    let mut ledger = Ledger::new();
    assert_eq!(g.assess(&model, &ledger).valid.len(), 3);
    ledger
        .apply(&model, &v, change("e1", "freshness", "stale"))
        .unwrap();
    assert_eq!(g.support(&model, &ledger, "k"), Support::Invalid);
    let added = g.maintain(&model, &v, &mut ledger).unwrap();
    let touched: Vec<(&str, &str)> = added
        .iter()
        .map(|r| (r.request.entity.as_str(), r.request.to.as_str()))
        .collect();
    assert_eq!(touched, [("c1", "stale"), ("k", "stale")]);
    // The record says why and on what: the lost premise, by name, under the maintenance rule.
    assert_eq!(added[0].request.evidence, ["e1"]);
    assert_eq!(added[1].request.evidence, ["c1"]);
    assert!(
        added
            .iter()
            .all(|r| r.request.rule == "truth_maintenance" && r.request.origin == "computed")
    );
    // Nothing more follows, and the history replays.
    assert!(g.maintain(&model, &v, &mut ledger).unwrap().is_empty());
    assert_eq!(
        Ledger::from_jsonl(&model, &ledger.to_jsonl()).unwrap(),
        ledger
    );
}

#[test]
fn a_conclusion_with_another_sufficient_justification_is_kept() {
    let (model, v) = load();
    let mut g = graph(&["e1", "e2", "k"]);
    g.justify(just("j1", "k", &["e1"])).unwrap();
    g.justify(just("j2", "k", &["e2"])).unwrap();
    let mut ledger = Ledger::new();
    let effect = g
        .what_if(&model, &ledger, change("e1", "freshness", "stale"))
        .unwrap();
    assert_eq!(effect.lost.iter().collect::<Vec<_>>(), ["e1"]);
    assert_eq!(effect.kept.iter().collect::<Vec<_>>(), ["k"]);
    assert!(ledger.records().is_empty(), "a what-if changes nothing");
    ledger
        .apply(&model, &v, change("e1", "freshness", "stale"))
        .unwrap();
    assert!(g.maintain(&model, &v, &mut ledger).unwrap().is_empty());
    assert_eq!(g.support(&model, &ledger, "k"), Support::Valid);
    // Both gone: now it is lost.
    ledger
        .apply(&model, &v, change("e2", "standing", "refuted"))
        .unwrap();
    assert_eq!(g.support(&model, &ledger, "k"), Support::Invalid);
}

#[test]
fn a_ring_of_conclusions_holds_nothing_up() {
    let (model, v) = load();
    let mut g = graph(&["a", "b"]);
    g.justify(just("j1", "a", &["b"])).unwrap();
    g.justify(just("j2", "b", &["a"])).unwrap();
    let mut ledger = Ledger::new();
    assert!(g.assess(&model, &ledger).valid.is_empty());
    assert_eq!(g.maintain(&model, &v, &mut ledger).unwrap().len(), 2);
    // With a grounded entry into the ring, both stand.
    let mut g = graph(&["a", "b", "ground"]);
    g.justify(just("j1", "a", &["b"])).unwrap();
    g.justify(just("j2", "b", &["a"])).unwrap();
    g.justify(just("j3", "a", &["ground"])).unwrap();
    assert_eq!(g.assess(&model, &Ledger::new()).valid.len(), 3);
}

#[test]
fn absence_from_the_graph_is_unknown_not_false() {
    let (model, _) = load();
    let g = graph(&["x"]);
    assert_eq!(
        g.support(&model, &Ledger::new(), "never-heard-of"),
        Support::Unknown
    );
    assert_eq!(g.support(&model, &Ledger::new(), "x"), Support::Valid);
}

#[test]
fn a_conflict_between_valid_entities_contradicts_both_once() {
    let (model, v) = load();
    let mut g = graph(&["p", "q", "r"]);
    g.conflict(Conflict {
        id: "c1".parse().unwrap(),
        a: "p".parse().unwrap(),
        b: "q".parse().unwrap(),
    })
    .unwrap();
    let mut ledger = Ledger::new();
    assert_eq!(g.assess(&model, &ledger).open_conflicts, ["c1"]);
    let added = g.maintain(&model, &v, &mut ledger).unwrap();
    assert_eq!(added.len(), 2);
    assert!(
        added
            .iter()
            .all(|r| r.request.to == "contradicted" && r.request.evidence == ["c1"])
    );
    assert_eq!(
        ledger.state(&model, "r", "standing").as_deref(),
        Some("open")
    );
    assert!(g.assess(&model, &ledger).open_conflicts.is_empty());
    assert!(g.maintain(&model, &v, &mut ledger).unwrap().is_empty());
    // A contradicted premise takes its conclusions with it.
    let mut g2 = graph(&["p", "q", "k"]);
    g2.conflict(Conflict {
        id: "c1".parse().unwrap(),
        a: "p".parse().unwrap(),
        b: "q".parse().unwrap(),
    })
    .unwrap();
    g2.justify(just("j", "k", &["p"])).unwrap();
    let mut l2 = Ledger::new();
    g2.maintain(&model, &v, &mut l2).unwrap();
    assert_eq!(l2.state(&model, "k", "freshness").as_deref(), Some("stale"));
}

#[test]
fn a_step_the_constitution_forbids_is_not_made_by_maintenance_either() {
    let (model, _) = load();
    let g = graph(&["e"]);
    let mut ledger = Ledger::new();
    ledger
        .apply(
            &model,
            &"v".parse().unwrap(),
            change("e", "standing", "refuted"),
        )
        .unwrap();
    // refuted is terminal: a what-if that would reopen it is refused, like the real step.
    assert!(
        g.what_if(&model, &ledger, change("e", "standing", "open"))
            .is_err()
    );
}

#[test]
fn a_bad_graph_is_refused_at_the_door() {
    let mut g = graph(&["a", "b"]);
    assert!(
        g.declare("a", "evidence").is_err(),
        "a kind does not change"
    );
    assert!(g.declare("", "claim").is_err());
    assert!(matches!(
        g.justify(just("j", "a", &[])),
        Err(Refusal::Missing(_))
    ));
    assert!(g.justify(just("j", "a", &["a"])).is_err(), "self-support");
    assert!(g.justify(just("j", "a", &["ghost"])).is_err());
    assert!(g.justify(just("j", "ghost", &["a"])).is_err());
    g.justify(just("j", "a", &["b"])).unwrap();
    assert!(g.justify(just("j", "b", &["a"])).is_err(), "a repeated id");
    assert!(
        g.conflict(Conflict {
            id: "c".parse().unwrap(),
            a: "a".parse().unwrap(),
            b: "a".parse().unwrap()
        })
        .is_err()
    );
    assert!(
        g.conflict(Conflict {
            id: "c".parse().unwrap(),
            a: "a".parse().unwrap(),
            b: "ghost".parse().unwrap()
        })
        .is_err()
    );
}

const N: usize = 7;

/// Reference: recursion over a graph whose conclusions come after their premises.
fn reference(n: usize, just: &[(usize, Vec<usize>)], bad: &BTreeSet<usize>) -> BTreeSet<usize> {
    fn valid(i: usize, just: &[(usize, Vec<usize>)], bad: &BTreeSet<usize>) -> bool {
        if bad.contains(&i) {
            return false;
        }
        let mine: Vec<&Vec<usize>> = just
            .iter()
            .filter(|(c, _)| *c == i)
            .map(|(_, p)| p)
            .collect();
        mine.is_empty()
            || mine
                .iter()
                .any(|ps| ps.iter().all(|p| valid(*p, just, bad)))
    }
    (0..n).filter(|i| valid(*i, just, bad)).collect()
}

proptest! {
    /// The fixpoint equals the recursive definition, `maintain` is idempotent and leaves a history
    /// that replays, and what it marks is exactly the entities whose support is gone.
    #[test]
    fn the_fixpoint_agrees_with_the_recursive_definition(
        edges in prop::collection::vec((1usize..N, prop::collection::vec(0usize..N, 1..4)), 0..10),
        bad in prop::collection::btree_set(0usize..N, 0..4),
    ) {
        let (model, v) = load();
        let names: Vec<String> = (0..N).map(|i| format!("n{i}")).collect();
        let mut g = Graph::new();
        for n in &names { g.declare(n, "claim").unwrap(); }
        // Premises of a conclusion are lower-numbered: the graph is acyclic.
        let mut kept = Vec::new();
        for (k, (c, ps)) in edges.iter().enumerate() {
            let ps: Vec<usize> = ps.iter().copied().filter(|p| p < c).collect::<BTreeSet<_>>().into_iter().collect();
            if ps.is_empty() { continue; }
            let premises: Vec<&str> = ps.iter().map(|p| names[*p].as_str()).collect();
            g.justify(just(&format!("j{k}"), &names[*c], &premises)).unwrap();
            kept.push((*c, ps));
        }
        let mut ledger = Ledger::new();
        for i in &bad { ledger.apply(&model, &v, change(&names[*i], "freshness", "stale")).unwrap(); }
        let want: BTreeSet<EntityId> = reference(N, &kept, &bad).into_iter().map(|i| names[i].parse().unwrap()).collect();
        prop_assert_eq!(&g.assess(&model, &ledger).valid, &want);

        let added = g.maintain(&model, &v, &mut ledger).unwrap();
        // Marked entities were derived, were fine, and are not valid; nothing valid was touched.
        for r in &added { prop_assert!(!want.contains(&r.request.entity)); }
        prop_assert_eq!(&g.assess(&model, &ledger).valid, &want);
        prop_assert!(g.maintain(&model, &v, &mut ledger).unwrap().is_empty());
        prop_assert_eq!(&Ledger::from_jsonl(&model, &ledger.to_jsonl()).unwrap(), &ledger);
    }
}

/// A justification needs all its premises, not one of them.
#[test]
fn a_justification_needs_every_premise() {
    let (model, v) = load();
    let mut g = graph(&["e1", "e2", "k"]);
    g.justify(just("j", "k", &["e1", "e2"])).unwrap();
    let mut ledger = Ledger::new();
    ledger
        .apply(&model, &v, change("e2", "freshness", "stale"))
        .unwrap();
    assert_eq!(g.support(&model, &ledger, "k"), Support::Invalid);
}

/// Justifications added in the worst order for a naive fixpoint (the last conclusion first): the
/// assessment stays linear. At this size the round-by-round version took over thirty seconds.
#[test]
fn a_long_chain_added_backwards_is_assessed_in_linear_time() {
    let (model, v) = load();
    let n = 9_000;
    let mut g = Graph::new();
    for i in 0..n {
        g.declare(&format!("n{i}"), "claim").unwrap();
    }
    for i in (1..n).rev() {
        g.justify(just(
            &format!("j{i}"),
            &format!("n{i}"),
            &[&format!("n{}", i - 1)],
        ))
        .unwrap();
    }
    let started = std::time::Instant::now();
    let mut ledger = Ledger::new();
    assert_eq!(g.assess(&model, &ledger).valid.len(), n);
    ledger
        .apply(&model, &v, change("n0", "freshness", "stale"))
        .unwrap();
    let after = g.assess(&model, &ledger);
    assert_eq!(after.valid.len(), 0);
    assert_eq!(after.unsupported.len(), n - 1);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
}

/// Todo P1: `justify_once` is `justify` that accepts the same justification again, and nothing else.
#[test]
fn justify_once_repeats_quietly_but_refuses_what_justify_refuses() {
    let mut g = graph(&["a", "b"]);
    g.justify_once(just("j1", "a", &["b"])).unwrap();
    g.justify_once(just("j1", "a", &["b"])).unwrap();
    assert_eq!(g.justifications().len(), 1);
    // A second justification for the same conclusion is a different id, and is kept.
    g.justify_once(just("j2", "a", &["b"])).unwrap();
    assert_eq!(g.justifications().len(), 2);
    // No premises, an undeclared entity, a cycle onto itself: still refused, nothing added.
    assert!(g.justify_once(just("j3", "a", &[])).is_err());
    assert!(
        g.justify_once(just("j4", "a", &["never_declared"]))
            .is_err()
    );
    assert!(g.justify_once(just("j5", "a", &["a"])).is_err());
    assert_eq!(g.justifications().len(), 2);
}

/// Todo P1: one request builder for every server-side step: the voucher's origin, rule and words,
/// the caller's entity, axis, target and evidence; a bad name is an error, not a request.
#[test]
fn a_voucher_builds_the_request_and_checks_the_names() {
    let voucher = veritas_engine::Voucher {
        origin: "computed",
        rule: "r1",
        why: "words".into(),
    };
    let r = voucher
        .request("c1", "claim", "verification", "supported", &["e1", "e2"])
        .unwrap();
    assert_eq!((r.origin.as_str(), r.rule.as_str()), ("computed", "r1"));
    assert_eq!(r.justification, "words");
    assert_eq!(r.evidence.len(), 2);
    assert!(r.authority.is_none());
    let none: &[&str] = &[];
    assert!(
        voucher
            .request("c1", "claim", "verification", "supported", none)
            .unwrap()
            .evidence
            .is_empty()
    );
    assert!(
        voucher
            .request("bad\nname", "claim", "verification", "supported", &["e1"])
            .is_err()
    );
    assert!(
        voucher
            .request("c1", "claim", "verification", "supported", &[""])
            .is_err()
    );
}
