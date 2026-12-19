use std::collections::BTreeMap;

use proptest::prelude::*;
use veritas_infer::{Limits, Program};

use super::*;
use crate::Classifier;

const RULES: &str = r#"
keyword(refactor, skill, refactoring).
keyword(bug, skill, debugging).
keyword(slow, skill, performance).
keyword(hack, skill, quick_hacks).
keyword(clean, skill, clean_code).
keyword(deploy, risk, high).
keyword(delete, risk, critical).
skill_requires(refactoring, testing).
skill_requires(testing, verification_method).
skill_conflicts(quick_hacks, clean_code).
skill_required_at_risk(safety, high).
skill_marker("Cargo.toml", rust_craft).
skill_budget(1000).
"#;

fn model(rules: &str) -> veritas_infer::Model {
    Program::parse(rules)
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

fn setup() -> (Classifier, Rules) {
    let m = model(RULES);
    (
        Classifier::from_model(&m).unwrap(),
        Rules::from_model(&m).unwrap(),
    )
}

fn sizes(names: &[&str]) -> BTreeMap<String, usize> {
    names.iter().map(|n| ((*n).to_owned(), 100)).collect()
}

const ALL: [&str; 9] = [
    "refactoring",
    "testing",
    "verification_method",
    "debugging",
    "performance",
    "quick_hacks",
    "clean_code",
    "safety",
    "rust_craft",
];

fn plan(text: &str, include: &[&str], exclude: &[&str], markers: &[&str]) -> Plan {
    let (classifier, rules) = setup();
    let got = classifier.classify(text).unwrap();
    let own = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    compose(
        &rules,
        &Request {
            classification: &got,
            include: &own(include),
            exclude: &own(exclude),
            markers: &own(markers),
            sizes: &sizes(&ALL),
        },
    )
}

fn names(plan: &Plan) -> Vec<&str> {
    plan.selected.iter().map(|s| s.skill.as_str()).collect()
}

#[test]
fn several_skills_are_chosen_and_prerequisites_come_first_with_reasons() {
    let got = plan("refactor this slow code", &[], &[], &["Cargo.toml"]);
    let order = names(&got);
    // refactoring needs testing which needs verification_method: both come before it.
    let pos = |n: &str| order.iter().position(|s| *s == n).unwrap();
    assert!(pos("verification_method") < pos("testing") && pos("testing") < pos("refactoring"));
    assert!(order.contains(&"performance") && order.contains(&"rust_craft"));
    let testing = got.selected.iter().find(|s| s.skill == "testing").unwrap();
    assert_eq!(testing.why, ["required by refactoring"]);
    let rust = got
        .selected
        .iter()
        .find(|s| s.skill == "rust_craft")
        .unwrap();
    assert_eq!(rust.why, ["the project has Cargo.toml"]);
}

#[test]
fn explicit_inclusion_and_exclusion_are_honoured_and_explained() {
    let got = plan("fix the bug", &["performance"], &["debugging"], &[]);
    assert_eq!(names(&got), ["performance"]);
    assert!(
        got.left_out
            .contains(&("debugging".to_owned(), "excluded by the request".to_owned()))
    );
}

#[test]
fn an_exclusion_cannot_remove_what_the_constitution_requires_at_this_risk() {
    let got = plan("deploy it", &[], &["safety"], &[]);
    let safety = got
        .selected
        .iter()
        .find(|s| s.skill == "safety")
        .expect("kept");
    assert!(
        safety
            .why
            .iter()
            .any(|w| w.contains("exclusion was refused")),
        "{safety:?}"
    );
    // At a lower risk it is not required, and an exclusion simply holds.
    assert!(!names(&plan("fix the bug", &[], &["safety"], &[])).contains(&"safety"));
    assert!(!names(&plan("fix the bug", &[], &[], &[])).contains(&"safety"));
}

#[test]
fn a_conflict_keeps_the_stronger_signal_and_says_why() {
    // Two keywords for clean_code against one for quick_hacks.
    let got = plan("clean clean hack", &[], &[], &[]);
    assert!(names(&got).contains(&"clean_code") && !names(&got).contains(&"quick_hacks"));
    assert!(
        got.left_out
            .iter()
            .any(|(s, why)| s == "quick_hacks" && why.contains("conflicts with clean_code"))
    );
    // An explicit request outranks the count.
    let got = plan("clean clean hack", &["quick_hacks"], &[], &[]);
    assert!(names(&got).contains(&"quick_hacks") && !names(&got).contains(&"clean_code"));
}

#[test]
fn a_prerequisite_that_is_excluded_or_missing_is_reported_and_drops_the_dependent() {
    let got = plan("refactor", &[], &["testing"], &[]);
    assert!(!names(&got).contains(&"refactoring"));
    assert!(
        got.unmet
            .iter()
            .any(|u| u.contains("refactoring needs testing (excluded)"))
    );
    let (classifier, rules) = setup();
    let c = classifier.classify("refactor").unwrap();
    let only = sizes(&["refactoring"]);
    let got = compose(
        &rules,
        &Request {
            classification: &c,
            include: &[],
            exclude: &[],
            markers: &[],
            sizes: &only,
        },
    );
    assert!(got.selected.is_empty());
    assert!(
        got.unmet
            .iter()
            .any(|u| u.contains("not in the skill library"))
    );
}

#[test]
fn the_budget_drops_the_weakest_and_never_a_required_or_explicit_skill() {
    let (classifier, _) = setup();
    let m = model(&RULES.replace("skill_budget(1000)", "skill_budget(250)"));
    let rules = Rules::from_model(&m).unwrap();
    let c = classifier.classify("fix the bug and slow, deploy").unwrap();
    let include = vec!["debugging".to_owned()];
    let got = compose(
        &rules,
        &Request {
            classification: &c,
            include: &include,
            exclude: &[],
            markers: &[],
            sizes: &sizes(&ALL),
        },
    );
    assert!(got.bytes <= 250, "{got:?}");
    assert!(names(&got).contains(&"safety") && names(&got).contains(&"debugging"));
    assert!(
        got.left_out
            .iter()
            .any(|(s, why)| s == "performance" && why.contains("budget"))
    );
}

#[test]
fn a_cycle_of_prerequisites_or_a_self_conflict_is_refused_at_load() {
    for bad in [
        "skill_requires(a, b). skill_requires(b, a).",
        "skill_requires(a, a).",
        "skill_conflicts(a, a).",
        "skill_required_at_risk(a, extreme).",
        "skill_budget(0).",
    ] {
        assert!(Rules::from_model(&model(bad)).is_err(), "{bad}");
    }
}

#[test]
fn no_rules_means_the_lexical_candidates_unchanged() {
    let m = model("keyword(bug, skill, debugging).\nkeyword(slow, skill, performance).");
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    assert!(rules.is_empty());
    let got = c.classify("bug slow").unwrap();
    let all = sizes(&["debugging", "performance"]);
    let p = compose(
        &rules,
        &Request {
            classification: &got,
            include: &[],
            exclude: &[],
            markers: &[],
            sizes: &all,
        },
    );
    assert_eq!(names(&p), ["debugging", "performance"]);
}

proptest! {
    /// Whatever is asked, the plan is deterministic and independent of list order, refuses nothing
    /// it should keep, never holds a conflicting pair unless the constitution requires both, never
    /// selects what was excluded unless required, and always places prerequisites first.
    #[test]
    fn plans_obey_their_own_rules(
        text in prop::sample::select(vec!["refactor", "bug slow", "clean hack", "deploy refactor", "delete clean", "nothing"]),
        include in prop::collection::vec(prop::sample::select(ALL.to_vec()), 0..4),
        exclude in prop::collection::vec(prop::sample::select(ALL.to_vec()), 0..4),
        markers in prop::collection::vec(prop::sample::select(vec!["Cargo.toml", "x"]), 0..3),
    ) {
        let (classifier, rules) = setup();
        let got = classifier.classify(text).unwrap();
        let own = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let all = sizes(&ALL);
        let run = |inc: Vec<String>, exc: Vec<String>, mk: Vec<String>| compose(&rules, &Request {
            classification: &got, include: &inc, exclude: &exc, markers: &mk, sizes: &all });
        let a = run(own(&include), own(&exclude), own(&markers));
        let (mut i2, mut e2, mut m2) = (own(&include), own(&exclude), own(&markers));
        i2.reverse(); e2.reverse(); m2.reverse();
        prop_assert_eq!(&a, &run(i2, e2, m2), "order of the lists must not matter");

        let order = names(&a);
        let required = |s: &str| a.selected.iter().find(|x| x.skill == s)
            .is_some_and(|x| x.why.iter().any(|w| w.contains("constitution requires")));
        for s in &exclude {
            prop_assert!(!order.contains(s) || required(s), "{s} was excluded");
        }
        prop_assert!(!(order.contains(&"quick_hacks") && order.contains(&"clean_code")));
        let pos = |n: &str| order.iter().position(|s| *s == n);
        for (s, p) in [("refactoring", "testing"), ("testing", "verification_method")] {
            if let Some(i) = pos(s) {
                prop_assert!(pos(p).is_some_and(|j| j < i), "{p} must come before {s}: {order:?}");
            }
        }
        prop_assert!(a.bytes <= 1000 || a.selected.iter().all(|x| x.why.iter().any(|w| w.contains("asked for") || w.contains("constitution") || w.contains("required by"))));
    }
}

/// Found by the property test: an excluded prerequisite of a prerequisite dropped `testing`, and
/// the next round pulled it back in for `refactoring`, leaving a chain with a hole in it.
#[test]
fn a_dropped_skill_is_not_pulled_back_in_by_what_needs_it() {
    let got = plan("deploy refactor", &[], &["verification_method"], &[]);
    assert!(!names(&got).contains(&"testing") && !names(&got).contains(&"refactoring"));
    assert!(
        got.unmet
            .iter()
            .any(|u| u.contains("testing needs verification_method (excluded)"))
    );
    assert!(
        got.unmet
            .iter()
            .any(|u| u.contains("refactoring needs testing (itself unavailable)"))
    );
    // The constitution's own requirement is untouched.
    assert!(names(&got).contains(&"safety"));
}
