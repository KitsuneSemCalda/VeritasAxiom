//! The epistemic ledger against the reference constitution: allowed and refused steps, the audit
//! trail, and recovery from a stored history that was tampered with.

use std::path::PathBuf;

use proptest::prelude::*;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::names::{ConstitutionVersion, EntityId};
use veritas_engine::{Ledger, Refusal, Request, build_model, constitution_version};
use veritas_infer::{Limits, Model};

fn load() -> (Model, ConstitutionVersion) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let manifest_dir = tempfile::tempdir().unwrap();
    let manifest = manifest_dir.path().join("MANIFEST.sha256");
    std::fs::write(&manifest, generate_manifest(&root).unwrap()).unwrap();
    let constitution = Constitution::load(&root, &manifest).unwrap();
    (
        build_model(&constitution, Limits::default()).unwrap(),
        constitution_version(&constitution),
    )
}

fn step(entity: &str, axis: &str, to: &str, origin: &str, evidence: &[&str]) -> Request {
    Request {
        entity: entity.parse().unwrap(),
        kind: "claim".into(),
        axis: axis.into(),
        to: to.into(),
        rule: "r1".into(),
        evidence: evidence.iter().map(|e| e.parse().unwrap()).collect(),
        origin: origin.into(),
        authority: None,
        justification: "because".into(),
    }
}

#[test]
fn a_claim_climbs_one_step_at_a_time() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("unknown")
    );
    for (to, origin, evidence) in [
        ("unverified", "agent_declared", vec![]),
        ("supported", "agent_declared", vec!["e1"]),
        ("verified", "observed", vec!["e1"]),
    ] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, origin, &evidence),
            )
            .unwrap();
    }
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("verified")
    );
    let trail: Vec<(&str, &str)> = ledger
        .history("c1")
        .map(|r| (r.from.as_str(), r.request.to.as_str()))
        .collect();
    assert_eq!(
        trail,
        [
            ("unknown", "unverified"),
            ("unverified", "supported"),
            ("supported", "verified")
        ]
    );
    assert!(ledger.records().iter().all(|r| r.constitution == version));
}

#[test]
fn nobody_skips_a_step_or_goes_back() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    let skip = ledger.apply(
        &model,
        &version,
        step("c1", "verification", "verified", "human", &["e"]),
    );
    assert!(matches!(skip, Err(Refusal::NoSuchStep(_))), "{skip:?}");
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, "observed", &["e"]),
            )
            .unwrap();
    }
    ledger
        .apply(
            &model,
            &version,
            step("c1", "verification", "verified", "observed", &["e"]),
        )
        .unwrap();
    for back in ["supported", "unverified", "unknown"] {
        assert!(matches!(
            ledger.apply(
                &model,
                &version,
                step("c1", "verification", back, "human", &["e"])
            ),
            Err(Refusal::NoSuchStep(_))
        ));
    }
    assert_eq!(ledger.records().len(), 4 - 1, "refusals leave no trace");
}

/// The agent cannot promote its own claim, however it words the justification.
#[test]
fn the_agents_word_never_verifies() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, "agent_declared", &["e"]),
            )
            .unwrap();
    }
    for origin in ["agent_declared", "unknown"] {
        let refused = ledger.apply(
            &model,
            &version,
            step("c1", "verification", "verified", origin, &["e"]),
        );
        assert!(
            matches!(refused, Err(Refusal::Missing(ref w)) if w.contains("trusted origin")),
            "{origin}: {refused:?}"
        );
    }
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("supported")
    );
    // Authentic evidence alone is not verification of the claim: it reaches `supported` only.
    ledger
        .apply(
            &model,
            &version,
            step("c1", "verification", "verified", "computed", &["e"]),
        )
        .unwrap();
}

/// A learned rule recorded as `learned:<id>` carries an origin the constitution does not trust:
/// `agent_declared`. However it is named, it stays short of `verified`; only an observed, computed,
/// independent or human origin gets there. A made-up origin such as `learned` is not a weaker
/// origin but no origin: the ledger refuses it before any step.
#[test]
fn a_learned_rule_never_reaches_verified_on_its_own() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    let id = "learned:".to_owned() + &"ab".repeat(32);
    assert!(!model.holds("trusted_origin(agent_declared)").unwrap());
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step(&id, "verification", to, "agent_declared", &["e"]),
            )
            .unwrap();
    }
    for origin in ["agent_declared", "unknown"] {
        let refused = ledger.apply(
            &model,
            &version,
            step(&id, "verification", "verified", origin, &["e"]),
        );
        assert!(
            matches!(refused, Err(Refusal::Missing(ref w)) if w.contains("trusted origin")),
            "{origin}: {refused:?}"
        );
    }
    for invented in ["learned", "learner", "Observed", "observed "] {
        let refused = ledger.apply(
            &model,
            &version,
            step(&id, "verification", "verified", invented, &["e"]),
        );
        assert!(
            matches!(refused, Err(Refusal::Unknown(_))),
            "{invented}: {refused:?}"
        );
    }
    assert_eq!(
        ledger.state(&model, &id, "verification").as_deref(),
        Some("supported")
    );
    // The control: an origin the constitution trusts does get there, so the refusals above come
    // from the origin and not from something else about this entity.
    ledger
        .apply(
            &model,
            &version,
            step(&id, "verification", "verified", "computed", &["e"]),
        )
        .unwrap();
}

#[test]
fn a_step_that_rests_on_evidence_names_it() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    ledger
        .apply(
            &model,
            &version,
            step("c1", "verification", "unverified", "agent_declared", &[]),
        )
        .unwrap();
    let refused = ledger.apply(
        &model,
        &version,
        step("c1", "verification", "supported", "agent_declared", &[]),
    );
    assert!(matches!(refused, Err(Refusal::Missing(_))), "{refused:?}");
    let mut blank = step("c1", "verification", "supported", "agent_declared", &["e"]);
    blank.justification = "  ".into();
    assert!(matches!(
        ledger.apply(&model, &version, blank),
        Err(Refusal::Missing(_))
    ));
}

#[test]
fn the_axes_are_independent_and_a_contradiction_stays_visible() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, "agent_declared", &["e"]),
            )
            .unwrap();
    }
    ledger
        .apply(
            &model,
            &version,
            step("c1", "standing", "contradicted", "observed", &["e2"]),
        )
        .unwrap();
    ledger
        .apply(
            &model,
            &version,
            step("c1", "freshness", "stale", "observed", &["tree-changed"]),
        )
        .unwrap();
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("supported")
    );
    assert_eq!(
        ledger.state(&model, "c1", "standing").as_deref(),
        Some("contradicted")
    );
    // A contradicted claim does not go back to open, only forward to refuted.
    assert!(
        ledger
            .apply(
                &model,
                &version,
                step("c1", "standing", "open", "independent", &["e"])
            )
            .is_err()
    );
    ledger
        .apply(
            &model,
            &version,
            step("c1", "standing", "refuted", "independent", &["e3"]),
        )
        .unwrap();
    // Staleness can be cleared: revalidation is a cycle by design.
    ledger
        .apply(
            &model,
            &version,
            step("c1", "freshness", "current", "observed", &["rerun"]),
        )
        .unwrap();
    assert_eq!(ledger.census(&model, "standing").get("refuted"), Some(&1));
}

#[test]
fn an_entity_keeps_its_kind_and_inputs_cannot_carry_syntax() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    ledger
        .apply(
            &model,
            &version,
            step("c1", "verification", "unverified", "agent_declared", &[]),
        )
        .unwrap();
    let mut other = step("c1", "verification", "supported", "agent_declared", &["e"]);
    other.kind = "evidence".into();
    assert!(ledger.apply(&model, &version, other).is_err());
    for (axis, to, origin, kind) in [
        ("verification), x(", "supported", "human", "claim"),
        ("verification", "supported) :- x(", "human", "claim"),
        ("verification", "supported", "human\n", "claim"),
        ("verification", "supported", "nobody", "claim"),
        ("verification", "supported", "human", "claim)."),
        ("", "", "", ""),
    ] {
        let mut request = step("c2", axis, to, origin, &["e"]);
        request.kind = kind.into();
        assert!(
            ledger.apply(&model, &version, request).is_err(),
            "{axis} {to} {origin} {kind}"
        );
    }
    // An entity name with a control character, or too long, cannot be built at all.
    assert!("c3\n".parse::<EntityId>().is_err());
    assert!("x".repeat(200).parse::<EntityId>().is_err());
    // A stored history that carries one is refused as damaged rather than replayed.
    let mut stored = Ledger::new();
    stored
        .apply(
            &model,
            &version,
            step("c4", "verification", "unverified", "agent_declared", &[]),
        )
        .unwrap();
    let good = stored.to_jsonl();
    for name in ["c4\\n", ""] {
        let edited = good.replace("\"entity\":\"c4\"", &format!("\"entity\":\"{name}\""));
        assert_ne!(edited, good);
        assert!(
            matches!(
                Ledger::from_jsonl(&model, &edited),
                Err(Refusal::Corrupt(_))
            ),
            "{name:?}"
        );
    }
}

fn built() -> (Model, ConstitutionVersion, Ledger, String) {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, "agent_declared", &["e"]),
            )
            .unwrap();
    }
    ledger
        .apply(
            &model,
            &version,
            step("c1", "verification", "verified", "independent", &["e"]),
        )
        .unwrap();
    ledger
        .apply(
            &model,
            &version,
            step("c2", "freshness", "stale", "observed", &["t"]),
        )
        .unwrap();
    let text = ledger.to_jsonl();
    (model, version, ledger, text)
}

#[test]
fn a_stored_history_comes_back_whole() {
    let (model, _, ledger, text) = built();
    assert_eq!(Ledger::from_jsonl(&model, &text).unwrap(), ledger);
    assert_eq!(Ledger::from_jsonl(&model, "").unwrap(), Ledger::new());
}

#[test]
fn a_tampered_history_is_refused() {
    let (model, _, _, text) = built();
    let lines: Vec<&str> = text.lines().collect();
    let corrupt = |s: String| matches!(Ledger::from_jsonl(&model, &s), Err(Refusal::Corrupt(_)));
    // A record dropped, reordered, repeated or cut.
    assert!(corrupt([lines[0], lines[2], lines[3]].join("\n")));
    assert!(corrupt([lines[1], lines[0], lines[2], lines[3]].join("\n")));
    assert!(corrupt([lines[0], lines[0], lines[1], lines[2]].join("\n")));
    assert!(corrupt(format!(
        "{}\n{}",
        lines[0],
        &lines[1][..lines[1].len() / 2]
    )));
    // A field changed without fixing the hash: the justification, the origin, the constitution.
    for (from, to) in [
        ("because", "trust me"),
        ("independent", "human"),
        ("\"e\"", "\"zz\""),
    ] {
        let edited = text.replacen(from, to, 1);
        assert_ne!(edited, text, "{from}");
        assert!(corrupt(edited), "{from}");
    }
}

/// Even a history with a valid chain is refused if its steps are not allowed by the rules now:
/// someone who can write the file cannot add a promotion by hashing it properly.
#[test]
fn a_forged_but_well_chained_promotion_is_refused() {
    let (model, version) = load();
    // Build the forgery with a constitution that allowed it: the same file with the origin check off.
    let mut weak = Ledger::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
    let dir = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&root).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|e| e == "md") {
            let text = std::fs::read_to_string(entry.path()).unwrap();
            let text = text.replace(
                "step_needs_trusted_origin(verification, supported, verified).",
                "",
            );
            std::fs::write(dir.path().join(entry.file_name()), text).unwrap();
        }
    }
    let manifest = tempfile::tempdir().unwrap();
    let manifest = manifest.keep().join("M");
    std::fs::write(&manifest, generate_manifest(dir.path()).unwrap()).unwrap();
    let weak_constitution = Constitution::load(dir.path(), &manifest).unwrap();
    let weak_model = build_model(&weak_constitution, Limits::default()).unwrap();
    for to in ["unverified", "supported", "verified"] {
        weak.apply(
            &weak_model,
            &"weak".parse().unwrap(),
            step("c1", "verification", to, "agent_declared", &["e"]),
        )
        .unwrap();
    }
    let refused = Ledger::from_jsonl(&model, &weak.to_jsonl());
    assert!(matches!(refused, Err(Refusal::Missing(_))), "{refused:?}");
    let _ = version;
}

proptest! {
    /// Whatever sequence of requests arrives, the ledger only ever holds a chain that replays, and
    /// every `from` is the previous `to` on that axis.
    #[test]
    fn any_sequence_leaves_a_history_that_replays(
        steps in prop::collection::vec(
            (0usize..3, prop::sample::select(vec!["verification", "standing", "freshness", "bogus"]),
             prop::sample::select(vec!["unverified", "supported", "verified", "open", "contradicted", "refuted", "stale", "current", "x"]),
             prop::sample::select(vec!["agent_declared", "observed", "human", "unknown", "computed"]),
             any::<bool>()),
            0..40),
    ) {
        let (model, version) = load();
        let mut ledger = Ledger::new();
        for (who, axis, to, origin, with_evidence) in steps {
            let evidence: &[&str] = if with_evidence { &["e"] } else { &[] };
            let _ = ledger.apply(&model, &version, step(&format!("c{who}"), axis, to, origin, evidence));
        }
        prop_assert_eq!(&Ledger::from_jsonl(&model, &ledger.to_jsonl()).unwrap(), &ledger);
        for r in ledger.records() {
            let before = ledger.records().iter().take(r.seq as usize).rev()
                .find(|p| p.request.entity == r.request.entity && p.request.axis == r.request.axis)
                .map(|p| p.request.to.clone());
            if let Some(before) = before { prop_assert_eq!(&r.from, &before); }
            // `verified` is never reached on an origin the constitution does not trust.
            if r.request.to == "verified" && r.request.axis == "verification" {
                prop_assert!(!["agent_declared", "unknown"].contains(&r.request.origin.as_str()));
            }
        }
    }
}

/// A human origin names who answers for it; the agent's calls never carry one.
#[test]
fn a_human_origin_needs_an_authority() {
    let (model, version) = load();
    let mut ledger = Ledger::new();
    for to in ["unverified", "supported"] {
        ledger
            .apply(
                &model,
                &version,
                step("c1", "verification", to, "agent_declared", &["e"]),
            )
            .unwrap();
    }
    for authority in [None, Some(String::new()), Some("  ".to_owned())] {
        let mut request = step("c1", "verification", "verified", "human", &["e"]);
        request.authority = authority;
        assert!(
            matches!(ledger.apply(&model, &version, request), Err(Refusal::Missing(ref w)) if w.contains("authority"))
        );
    }
    let mut request = step("c1", "verification", "verified", "human", &["e"]);
    request.authority = Some("the owner".into());
    let record = ledger.apply(&model, &version, request).unwrap();
    assert_eq!(record.request.authority.as_deref(), Some("the owner"));
}

/// `Ledger::check` reads these predicates; a query for a name the constitution lacks answers "no
/// bindings", the same as an empty relation, so a misspelling in the engine would turn a
/// requirement off without a sign. The reference constitution defines every one of them. (A
/// constitution that leaves a `step_needs_*` rule out has chosen to ask for nothing there; that is
/// its operator's decision, and `a_forged_but_well_chained_promotion_is_refused` relies on it.)
#[test]
fn every_predicate_the_ledger_reads_is_defined_by_the_reference_constitution() {
    let (model, _) = load();
    for pred in [
        "domain",
        "initial_state",
        "trusted_origin",
        "origin_needs_authority",
        "step_needs_evidence",
        "step_needs_trusted_origin",
        "verification_step",
        "standing_step",
        "freshness_step",
        "invalidation_effect",
        "conflict_effect",
        "premise_admissible",
    ] {
        assert!(model.knows(pred), "{pred}");
    }
    assert!(!model.knows("step_needs_trusted_orign"));
}

/// Todo P1: one `climb`, walking the ladder the constitution declares (`verification_step`).
#[test]
fn climb_follows_the_constitution_ladder_and_stops_where_asked() {
    use veritas_engine::Voucher;
    let (model, version) = load();
    let observed = |why: &str| Voucher {
        origin: "observed",
        rule: "r1",
        why: why.to_owned(),
    };
    let mut ledger = Ledger::new();
    ledger
        .climb(
            &model,
            &version,
            ("c1", "claim"),
            "supported",
            "e1",
            &observed("seen"),
        )
        .unwrap();
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("supported")
    );
    // Two rungs, each recorded with the server's origin and its own words.
    let records = ledger.records();
    assert_eq!(records.len(), 2);
    assert!(
        records
            .iter()
            .all(|r| r.request.origin == "observed" && r.request.justification == "seen")
    );

    // Already there, or asked for a lower rung: nothing is recorded.
    ledger
        .climb(
            &model,
            &version,
            ("c1", "claim"),
            "supported",
            "e1",
            &observed("again"),
        )
        .unwrap();
    ledger
        .climb(
            &model,
            &version,
            ("c1", "claim"),
            "unverified",
            "e1",
            &observed("down"),
        )
        .unwrap();
    // A target that is not on the ladder is not a reason to invent a step.
    ledger
        .climb(
            &model,
            &version,
            ("c1", "claim"),
            "bogus",
            "e1",
            &observed("x"),
        )
        .unwrap();
    assert_eq!(ledger.records().len(), 2);

    // The last rung needs a trusted origin: a voucher that is only the agent's cannot reach it.
    let agent = Voucher {
        origin: "agent_declared",
        rule: "r1",
        why: "claimed".into(),
    };
    assert!(
        ledger
            .climb(&model, &version, ("c1", "claim"), "verified", "e1", &agent)
            .is_err()
    );
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("supported")
    );
    ledger
        .climb(
            &model,
            &version,
            ("c1", "claim"),
            "verified",
            "e1",
            &observed("seen"),
        )
        .unwrap();
    assert_eq!(
        ledger.state(&model, "c1", "verification").as_deref(),
        Some("verified")
    );
}
