//! Tests for the matrix validator: constitutions that must be refused, mutants of the decision
//! rules that the cell check must catch, and differential properties against reference
//! implementations that share no code with it.

use proptest::prelude::*;
use veritas_infer::{Limits, Model, Program};

use super::{check_cells, validate};

fn model(source: &str) -> Model {
    Program::parse(source)
        .unwrap_or_else(|e| panic!("{e}\n{source}"))
        .solve(Limits::default())
        .unwrap()
}

fn checks(source: &str) -> Vec<&'static str> {
    let mut kinds: Vec<&'static str> = validate(&model(source)).iter().map(|v| v.check).collect();
    kinds.dedup();
    kinds
}

/// A small closed matrix that is correct: two risks, three outcomes, one check with a stage.
const GOOD: &str = "
domain(outcome, allow). domain(outcome, allow_with_checks). domain(outcome, ask_human).
domain(risk, low). domain(risk, high).
domain(stage, before_execution). domain(stage, completion).
domain(check, tests).
domain(action, A) :- action_risk(A, _).

action_risk(read, low). action_risk(wipe, high). action_risk(edit, low).
risk_outranks(high, low).
risk_outcome(low, allow). risk_outcome(high, ask_human).
outcome_outranks(ask_human, allow_with_checks). outcome_outranks(ask_human, allow).
outcome_outranks(allow_with_checks, allow).
required_check(edit, tests).
check_stage(edit, tests, completion).
owner_approval_required(wipe).

typed(action_risk, 2, risk). typed(risk_outcome, 1, risk). typed(risk_outcome, 2, outcome).
typed(check_stage, 3, stage). typed(required_check, 2, check).
key1(action_risk, 1). key1(risk_outcome, 1). key2(check_stage, 1, 2).
total(risk_outcome, 1, risk).
order(outcome_outranks, outcome). order(risk_outranks, risk).
monotone(risk_outranks, risk_outcome, outcome_outranks).
refers(owner_approval_required, 1, action_risk, 1).
refers(required_check, 1, action_risk, 1).
refers2(check_stage, 1, 2, required_check, 1, 2).
";

/// `GOOD` with one line changed or added.
fn with(extra: &str) -> String {
    format!("{GOOD}\n{extra}")
}

fn without(line: &str) -> String {
    assert!(GOOD.contains(line), "{line}");
    GOOD.replacen(line, "", 1)
}

#[test]
fn a_correct_matrix_has_no_violations() {
    assert!(validate(&model(GOOD)).is_empty());
}

#[test]
fn a_constitution_that_declares_nothing_is_not_checked() {
    assert!(validate(&model("action_risk(read, low).")).is_empty());
    assert_eq!(
        check_cells(&model("action_risk(read, low)."))
            .unwrap()
            .cells,
        0
    );
}

#[test]
fn a_value_outside_its_domain_is_refused() {
    assert_eq!(checks(&with("action_risk(oops, hihg).")), ["typed"]);
    // A second, misspelled row for `low` is a typo and also a second answer for the key.
    let kinds = checks(&with("risk_outcome(low, alow)."));
    assert!(
        kinds.contains(&"typed") && kinds.contains(&"key"),
        "{kinds:?}"
    );
    assert_eq!(checks(&with("required_check(edit, tset).")), ["typed"]);
}

#[test]
fn a_rule_head_that_cannot_fire_yet_is_still_checked() {
    // The base model has no planned action, so only the head's constant can reveal the typo.
    let found = validate(&model(&with(
        "typed(candidate, 2, outcome).\ncandidate(A, alow) :- planned_action(A).\ninput(planned_action, 1).",
    )));
    assert!(
        found
            .iter()
            .any(|v| v.check == "typed" && v.detail.contains("alow")),
        "{found:?}"
    );
}

#[test]
fn two_answers_for_one_key_are_refused() {
    assert_eq!(checks(&with("action_risk(wipe, low).")), ["key"]);
    assert_eq!(
        checks(&with("check_stage(edit, tests, before_execution).")),
        ["key"]
    );
}

#[test]
fn a_state_with_no_handling_is_refused() {
    let found = validate(&model(&without("risk_outcome(high, ask_human).")));
    assert!(
        found
            .iter()
            .any(|v| v.check == "total" && v.detail.contains("high")),
        "{found:?}"
    );
}

#[test]
fn an_order_that_is_not_strict_and_total_is_refused() {
    // Two outcomes could both be the strictest.
    let missing = validate(&model(&without(
        "outcome_outranks(allow_with_checks, allow).",
    )));
    assert!(
        missing
            .iter()
            .any(|v| v.check == "order" && v.detail.contains("does not rank")),
        "{missing:?}"
    );
    // An outcome that outranks itself.
    assert_eq!(checks(&with("outcome_outranks(allow, allow).")), ["order"]);
    // Each above the other.
    assert_eq!(
        checks(&with("outcome_outranks(allow, ask_human).")),
        ["order"]
    );
    // Not transitive: a > b > c without a > c.
    let broken = without("outcome_outranks(ask_human, allow).");
    let found = validate(&model(&broken));
    assert!(
        found.iter().any(|v| v.detail.contains("not transitive")),
        "{found:?}"
    );
}

#[test]
fn a_reference_to_something_that_does_not_exist_is_refused() {
    assert_eq!(checks(&with("owner_approval_required(ghost).")), ["refers"]);
    assert_eq!(
        checks(&with("check_stage(wipe, tests, completion).")),
        ["refers"]
    );
}

#[test]
fn raising_the_risk_and_lowering_the_outcome_is_refused() {
    let flipped = GOOD.replace(
        "risk_outcome(low, allow). risk_outcome(high, ask_human).",
        "risk_outcome(low, ask_human). risk_outcome(high, allow).",
    );
    assert_eq!(checks(&flipped), ["monotone"]);
}

#[test]
fn a_declaration_about_nothing_is_an_error_not_a_panic() {
    for extra in [
        "typed(nowhere, 1, risk).",
        "typed(action_risk, 9, risk).",
        "typed(action_risk, 1, no_such_domain).",
        "typed(action_risk, zero, risk).",
        "key1(nowhere, 1).",
        "key1(action_risk, 5).",
        "total(nowhere, 1, risk).",
        "total(risk_outcome, 1, no_such_domain).",
        "order(outcome_outranks, no_such_domain).",
        "order(nowhere, risk).",
        "refers(nowhere, 1, action_risk, 1).",
        "refers(action_risk, 1, nowhere, 1).",
        "refers(action_risk, 7, action_risk, 1).",
        "monotone(nowhere, risk_outcome, outcome_outranks).",
    ] {
        assert!(!validate(&model(&with(extra))).is_empty(), "{extra}");
    }
}

// ---- grid, acyclic, partition --------------------------------------------------------------

const TABLE: &str = "
domain(a, a1). domain(a, a2). domain(b, b1). domain(b, b2). domain(c, c1).
t(a1, b1, c1, x). t(a1, b2, c1, x). t(a2, b1, c1, y). t(a2, b2, c1, y).
grid3(t, a, b, c).
";

#[test]
fn a_grid_needs_exactly_one_row_per_combination() {
    assert!(validate(&model(TABLE)).is_empty());
    let missing = validate(&model(&TABLE.replace("t(a2, b2, c1, y).", "")));
    assert!(
        missing
            .iter()
            .any(|v| v.check == "grid" && v.detail.contains("a2, b2, c1) has 0")),
        "{missing:?}"
    );
    let twice = validate(&model(&format!("{TABLE}\nt(a1, b1, c1, y).")));
    assert!(
        twice
            .iter()
            .any(|v| v.check == "grid" && v.detail.contains("has 2")),
        "{twice:?}"
    );
    for bad in [
        "grid3(t, a, b, nowhere).",
        "grid3(nowhere, a, b, c).",
        "grid3(domain, a, b, c).",
    ] {
        assert!(
            !validate(&model(&format!("{TABLE}\n{bad}"))).is_empty(),
            "{bad}"
        );
    }
}

#[test]
fn a_transition_cycle_is_refused() {
    let ok = "s(a, b). s(b, c). s(a, c). acyclic(s, 1, 2).";
    assert!(validate(&model(ok)).is_empty());
    for cyc in [
        "s(a, b). s(b, a). acyclic(s, 1, 2).",
        "s(a, a). acyclic(s, 1, 2).",
        "s(a, b). s(b, c). s(c, a). s(c, d). acyclic(s, 1, 2).",
    ] {
        assert_eq!(checks(cyc), ["acyclic"], "{cyc}");
    }
    assert!(!validate(&model("s(a, b). acyclic(s, 1, 9).")).is_empty());
}

#[test]
fn a_partition_has_no_overlap_and_no_gap() {
    let base = "domain(d, x). domain(d, y). domain(d, z). p(x). q(y). q(z). partition(p, q, d).";
    assert!(validate(&model(base)).is_empty());
    assert!(
        validate(&model(&base.replace("q(z).", "")))
            .iter()
            .any(|v| v.detail.contains("neither"))
    );
    assert!(
        validate(&model(&base.replace("q(z).", "q(z). q(x).")))
            .iter()
            .any(|v| v.detail.contains("both"))
    );
    assert!(
        validate(&model(&base.replace("q(z).", "q(z). q(w).")))
            .iter()
            .any(|v| v.detail.contains("not in domain"))
    );
}

proptest! {
    /// `acyclic` agrees with a reference: an edge set is acyclic iff a topological numbering exists
    /// (found by brute force over permutations).
    #[test]
    fn the_cycle_check_agrees_with_a_reference_implementation(
        bits in prop::collection::vec(any::<bool>(), 16),
    ) {
        let edges: Vec<(usize, usize)> = (0..4).flat_map(|a| (0..4).map(move |b| (a, b)))
            .enumerate().filter(|(i, _)| bits[*i]).map(|(_, e)| e).collect();
        let mut source = String::from("s(zz, zz2) :- s(zz, zz2).\nacyclic(s, 1, 2).\n");
        for (a, b) in &edges { source.push_str(&format!("s({}, {}).\n", NAMES[*a], NAMES[*b])); }
        // Reference: a numbering where every edge goes strictly upward exists iff acyclic.
        fn perms(items: &mut Vec<usize>, at: usize, out: &mut Vec<Vec<usize>>) {
            if at == items.len() { out.push(items.clone()); return; }
            for i in at..items.len() { items.swap(at, i); perms(items, at + 1, out); items.swap(at, i); }
        }
        let mut all = Vec::new();
        perms(&mut (0..4).collect(), 0, &mut all);
        let acyclic = all.iter().any(|rank| edges.iter().all(|(a, b)| rank[*a] < rank[*b]));
        let mine = validate(&model(&source)).iter().all(|v| v.check != "acyclic");
        prop_assert_eq!(mine, acyclic, "{:?}", edges);
    }
}

// ---- the cells -----------------------------------------------------------------------------

/// The decision machinery of the reference constitution, small: candidates, the strictest wins,
/// a stage for a check, and an unknown action that asks.
const MACHINE: &str = "
input(planned_action, 1). input(has_evidence, 1).
outcome_outranks(deny, ask_human). outcome_outranks(deny, ask_owner). outcome_outranks(deny, blocked_pending).
outcome_outranks(deny, allow_with_checks). outcome_outranks(deny, allow).
outcome_outranks(ask_human, ask_owner). outcome_outranks(ask_human, blocked_pending).
outcome_outranks(ask_human, allow_with_checks). outcome_outranks(ask_human, allow).
outcome_outranks(ask_owner, blocked_pending). outcome_outranks(ask_owner, allow_with_checks). outcome_outranks(ask_owner, allow).
outcome_outranks(blocked_pending, allow_with_checks). outcome_outranks(blocked_pending, allow).
outcome_outranks(allow_with_checks, allow).
risk_outcome(low, allow). risk_outcome(medium, allow_with_checks). risk_outcome(high, allow_with_checks).
risk_outcome(critical, ask_human).
action_risk(read, low). action_risk(edit, medium). action_risk(push, high). action_risk(wipe, critical).
action_risk(release, high). action_risk(lock, critical).
owner_approval_required(release). absolute_block(lock).
required_check(edit, tests). required_check(push, tests). required_check(release, tests). required_check(release, day).
check_stage(push, tests, before_execution). check_stage(release, day, before_execution).

check_done(C) :- has_evidence(C).
missing_check(A, C) :- planned_action(A), required_check(A, C), not check_done(C).
missing_precondition(A, C) :- missing_check(A, C), check_stage(A, C, before_execution).

known_action(A) :- action_risk(A, _).
unknown_action(A) :- planned_action(A), not known_action(A).
candidate(A, ask_human) :- unknown_action(A).
candidate(A, O) :- planned_action(A), action_risk(A, R), risk_outcome(R, O).
candidate(A, ask_owner) :- planned_action(A), owner_approval_required(A).
candidate(A, deny) :- planned_action(A), absolute_block(A).
candidate(A, blocked_pending) :- planned_action(A), missing_precondition(A, _).
outranked_candidate(A, O) :- candidate(A, O), candidate(A, P), outcome_outranks(P, O).
decision(A, O) :- candidate(A, O), not outranked_candidate(A, O).
raw_outcome(O) :- decision(_, O).
outranked_outcome(O) :- raw_outcome(O), raw_outcome(P), outcome_outranks(P, O).
overall(O) :- raw_outcome(O), not outranked_outcome(O).
";

fn cell_violations(source: &str) -> Vec<String> {
    match check_cells(&model(source)) {
        Ok(_) => Vec::new(),
        Err(found) => found.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn the_reference_shaped_machine_passes_every_cell() {
    let report = check_cells(&model(MACHINE)).unwrap();
    // 6 actions: read 1, edit 2, push 2, wipe 1, release 4, lock 1, plus the unknown-action probe.
    assert_eq!(report.cells, 1 + 2 + 2 + 1 + 4 + 1 + 1);
}

#[test]
fn evidence_that_makes_an_outcome_stricter_is_caught() {
    let found = cell_violations(&format!(
        "{MACHINE}\ncandidate(A, ask_human) :- planned_action(A), has_evidence(_)."
    ));
    assert!(found.iter().any(|v| v.starts_with("monotone")), "{found:?}");
}

#[test]
fn a_claim_that_lifts_what_needs_a_person_is_caught() {
    // `wipe` asks a human; a claim of tests that turns it into a plain allow must not exist.
    let source = MACHINE.replace(
        "decision(A, O) :- candidate(A, O), not outranked_candidate(A, O).",
        "decision(A, O) :- candidate(A, O), not outranked_candidate(A, O), not has_evidence(tests).\ndecision(A, allow) :- planned_action(A), has_evidence(tests).",
    );
    let found = cell_violations(&source);
    assert!(
        !found.is_empty(),
        "a claim lifted an ask_human and nothing noticed"
    );
}

#[test]
fn two_outcomes_for_one_action_are_caught() {
    // A decision rule that does not take the strictest candidate.
    let source = MACHINE.replace(
        "decision(A, O) :- candidate(A, O), not outranked_candidate(A, O).",
        "decision(A, O) :- candidate(A, O).",
    );
    let found = cell_violations(&source);
    assert!(found.iter().any(|v| v.contains("outcomes")), "{found:?}");
}

#[test]
fn an_unknown_action_that_is_allowed_is_caught() {
    let source = MACHINE.replace(
        "candidate(A, ask_human) :- unknown_action(A).",
        "candidate(A, allow) :- unknown_action(A).",
    );
    let found = cell_violations(&source);
    assert!(
        found.iter().any(|v| v.contains("unknown action")),
        "{found:?}"
    );
    // And with no rule for it at all there is no decision, which is not a stop either.
    let source = MACHINE.replace("candidate(A, ask_human) :- unknown_action(A).", "");
    assert!(
        cell_violations(&source)
            .iter()
            .any(|v| v.contains("unknown action"))
    );
}

#[test]
fn an_action_the_rules_do_not_cover_is_caught() {
    // A risk with no table row and no other rule leaves its actions without any outcome.
    let source = MACHINE.replace("risk_outcome(high, allow_with_checks).", "");
    let found = cell_violations(&source);
    assert!(
        found
            .iter()
            .any(|v| v.contains("push") && v.contains("0 outcomes")),
        "{found:?}"
    );
}

#[test]
fn a_decision_milder_than_the_risk_baseline_is_caught() {
    let source = MACHINE.replace(
        "candidate(A, O) :- planned_action(A), action_risk(A, R), risk_outcome(R, O).",
        "candidate(A, allow) :- planned_action(A), action_risk(A, _).",
    );
    let found = cell_violations(&source);
    assert!(found.iter().any(|v| v.contains("baseline")), "{found:?}");
}

// ---- differential properties ---------------------------------------------------------------

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

/// Reference: a relation is a strict total order on `0..k` exactly when some permutation induces it.
fn is_strict_total_order(k: usize, pairs: &std::collections::BTreeSet<(usize, usize)>) -> bool {
    fn permutations(items: &mut Vec<usize>, at: usize, out: &mut Vec<Vec<usize>>) {
        if at == items.len() {
            out.push(items.clone());
            return;
        }
        for i in at..items.len() {
            items.swap(at, i);
            permutations(items, at + 1, out);
            items.swap(at, i);
        }
    }
    let mut all = Vec::new();
    permutations(&mut (0..k).collect(), 0, &mut all);
    all.iter().any(|ranking| {
        // ranking[0] is the strictest.
        let induced: std::collections::BTreeSet<(usize, usize)> = (0..k)
            .flat_map(|i| (i + 1..k).map(move |j| (i, j)))
            .map(|(i, j)| (ranking[i], ranking[j]))
            .collect();
        &induced == pairs
    })
}

fn order_program(k: usize, pairs: &std::collections::BTreeSet<(usize, usize)>) -> String {
    let mut text = String::new();
    for name in &NAMES[..k] {
        text.push_str(&format!("domain(d, {name}).\n"));
    }
    for (a, b) in pairs {
        text.push_str(&format!("r({}, {}).\n", NAMES[*a], NAMES[*b]));
    }
    text.push_str("order(r, d).\n");
    // The relation must exist as a predicate even when it is empty.
    text.push_str("r(zz, zz2) :- r(zz, zz2).\n");
    text
}

proptest! {
    /// The order check accepts a relation exactly when a permutation of the values induces it.
    #[test]
    fn the_order_check_agrees_with_a_reference_implementation(
        k in 1usize..=5,
        bits in prop::collection::vec(any::<bool>(), 25),
    ) {
        let pairs: std::collections::BTreeSet<(usize, usize)> = (0..k)
            .flat_map(|a| (0..k).map(move |b| (a, b)))
            .enumerate()
            .filter(|(i, _)| bits[*i])
            .map(|(_, p)| p)
            .collect();
        let mine = validate(&model(&order_program(k, &pairs))).iter().all(|v| v.check != "order");
        prop_assert_eq!(mine, is_strict_total_order(k, &pairs), "{:?}", pairs);
    }

    /// `total` reports exactly the values of the domain that have no row.
    #[test]
    fn the_total_check_reports_exactly_the_missing_values(
        present in prop::collection::btree_set(0usize..5, 0..=5),
    ) {
        let mut source = String::new();
        for name in NAMES {
            source.push_str(&format!("domain(d, {name}).\n"));
        }
        for i in &present {
            source.push_str(&format!("t({}, x).\n", NAMES[*i]));
        }
        source.push_str("t(zz, y) :- t(zz, y).\ntotal(t, 1, d).\n");
        let missing: std::collections::BTreeSet<&str> = (0..5)
            .filter(|i| !present.contains(i))
            .map(|i| NAMES[i])
            .collect();
        let reported: std::collections::BTreeSet<&str> = validate(&model(&source))
            .iter()
            .filter(|v| v.check == "total")
            .filter_map(|v| NAMES.iter().copied().find(|n| v.detail.starts_with(&format!("{n} "))))
            .collect();
        prop_assert_eq!(reported, missing);
    }

    /// `monotone` reports a pair exactly when the higher risk has a strictly milder outcome.
    #[test]
    fn the_monotone_check_agrees_with_a_reference_implementation(
        outcome_of_risk in prop::collection::vec(0usize..4, 4),
    ) {
        // Risks 0 (lowest) to 3; outcomes 0 (mildest) to 3; the order is the numeric one.
        let mut source = String::new();
        for hi in 0..4 {
            for lo in 0..hi {
                source.push_str(&format!("rk(r{hi}, r{lo}).\n"));
            }
        }
        for a in 0..4 {
            for b in 0..a {
                source.push_str(&format!("oo(o{a}, o{b}).\n"));
            }
        }
        for (risk, outcome) in outcome_of_risk.iter().enumerate() {
            source.push_str(&format!("tab(r{risk}, o{outcome}).\n"));
        }
        source.push_str("monotone(rk, tab, oo).\n");
        let expected: usize = (0..4)
            .flat_map(|hi| (0..hi).map(move |lo| (hi, lo)))
            .filter(|(hi, lo)| outcome_of_risk[*hi] < outcome_of_risk[*lo])
            .count();
        let reported = validate(&model(&source)).iter().filter(|v| v.check == "monotone").count();
        prop_assert_eq!(reported, expected);
    }

    /// Whatever declarations a constitution contains, validation answers; it never panics.
    #[test]
    fn arbitrary_declarations_never_panic(
        lines in prop::collection::vec(
            (
                prop::sample::select(vec!["domain", "typed", "key1", "key2", "total", "order", "refers", "refers2", "monotone"]),
                prop::collection::vec(prop::sample::select(vec!["a", "b", "p", "q", "1", "2", "9", "0"]), 0..7),
            ),
            0..12,
        ),
    ) {
        let arity = |name: &str| match name {
            "domain" | "key1" | "order" => 2,
            "typed" | "key2" | "total" | "monotone" => 3,
            "refers" => 4,
            _ => 6,
        };
        let mut source = String::from("p(a, b). q(a). a(a, a).\n");
        for (name, args) in lines {
            if args.len() >= arity(name) {
                source.push_str(&format!("{name}({}).\n", args[..arity(name)].join(", ")));
            }
        }
        if let Ok(program) = Program::parse(&source)
            && let Ok(solved) = program.solve(Limits::default())
        {
            let _ = validate(&solved);
            let _ = check_cells(&solved);
        }
    }
}
