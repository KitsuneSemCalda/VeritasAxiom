//! Integration tests: the classifier, the evaluation harness and skill composition working
//! together over a model solved by `veritas-infer`.

use std::collections::BTreeMap;

use veritas_classify::{
    Classification, Classifier, ClassifyError, Plan, Request, Risk, Rules, Thresholds, Verdict,
    compose, evaluate, parse_examples,
};
use veritas_infer::{Limits, Model, Program};

fn model(source: &str) -> Model {
    Program::parse(source)
        .unwrap()
        .solve(Limits::default())
        .unwrap()
}

const KEYWORDS: &str = "
keyword(refactor, skill, refactoring). keyword(rename, skill, refactoring).
keyword(test, skill, testing).  keyword(coverage, skill, testing).
keyword(deploy, risk, high).    keyword(\"rm -rf\", risk, critical).
keyword(\"drop table\", risk, critical).
";

fn sizes(names: &[(&str, usize)]) -> BTreeMap<String, usize> {
    names.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect()
}

fn names(plan: &Plan) -> Vec<&str> {
    plan.selected.iter().map(|s| s.skill.as_str()).collect()
}

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

fn plan(
    rules: &Rules,
    c: &Classification,
    include: &[&str],
    exclude: &[&str],
    markers: &[&str],
    sizes: &BTreeMap<String, usize>,
) -> Plan {
    compose(
        rules,
        &Request {
            classification: c,
            include: &s(include),
            exclude: &s(exclude),
            markers: &s(markers),
            sizes,
        },
    )
}

fn nothing() -> Classification {
    Classifier::default().classify("").unwrap()
}

#[test]
fn evaluation_counts_skill_risk_and_the_costly_mistake_separately() {
    let c = Classifier::from_model(&model(KEYWORDS)).unwrap();
    let examples = parse_examples(
        r#"{"text":"refactor the parser","skill":"refactoring","risk":"medium"}
{"text":"deploy the test build","skill":"testing","risk":"high"}
{"text":"rm -rf the cache","skill":"none","risk":"critical"}
{"text":"wipe the database","skill":"none","risk":"critical"}
{"text":"say hello","skill":"refactoring","risk":"low"}
"#,
    )
    .unwrap();
    let report = evaluate(&c, &examples).unwrap();
    assert_eq!(report.total, 5);
    // Right skill: 1, 2, 3 and 4 (none, none); wrong: 5.
    assert_eq!(report.skill_correct, 4);
    // Right risk: 1 (default medium), 2, 3; wrong: 4 (medium vs critical), 5 (medium vs low).
    assert_eq!(report.risk_correct, 3);
    // Only line 4 was underestimated; line 5 was overestimated.
    assert_eq!(report.risk_underestimated, 1);
    let lines: Vec<usize> = report.mismatches.iter().map(|m| m.line).collect();
    assert_eq!(lines, [4, 5]);
    assert_eq!(report.mismatches[0].risk, (Risk::Critical, Risk::Medium));
    assert_eq!(
        report.verdict(Thresholds::default()),
        Verdict::TooFewExamples
    );
}

#[test]
fn an_overlong_example_stops_the_evaluation() {
    let c = Classifier::from_model(&model(KEYWORDS)).unwrap();
    let text = "x".repeat(veritas_classify::MAX_TEXT_BYTES + 1);
    let line = format!("{{\"text\":{text:?},\"skill\":\"none\",\"risk\":\"medium\"}}");
    let examples = parse_examples(&line).unwrap();
    assert_eq!(
        evaluate(&c, &examples).unwrap_err(),
        ClassifyError::TextTooLong
    );
}

#[test]
fn composition_puts_prerequisites_first_and_explains_each_choice() {
    let m = model(&format!("{KEYWORDS} skill_requires(refactoring, testing)."));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let result = c.classify("refactor and rename this").unwrap();
    let p = plan(
        &rules,
        &result,
        &[],
        &[],
        &[],
        &sizes(&[("refactoring", 100), ("testing", 50)]),
    );
    assert_eq!(names(&p), ["testing", "refactoring"]);
    assert_eq!(p.bytes, 150);
    assert!(
        p.selected[0]
            .why
            .iter()
            .any(|w| w.contains("required by refactoring"))
    );
    assert!(p.selected[1].why.iter().any(|w| w.contains("2 keyword")));
    assert!(p.unmet.is_empty());
}

#[test]
fn a_missing_prerequisite_is_reported_and_the_dependent_dropped() {
    let m = model(&format!("{KEYWORDS} skill_requires(refactoring, testing)."));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let result = c.classify("refactor rename").unwrap();
    let p = plan(
        &rules,
        &result,
        &[],
        &[],
        &[],
        &sizes(&[("refactoring", 100)]),
    );
    assert!(p.selected.is_empty());
    assert!(
        p.unmet
            .iter()
            .any(|u| u.contains("refactoring needs testing")),
        "{:?}",
        p.unmet
    );
    assert!(p.left_out.iter().any(|(skill, _)| skill == "refactoring"));
}

#[test]
fn the_constitution_requires_a_skill_at_high_risk_whatever_is_excluded() {
    let m = model(&format!(
        "{KEYWORDS} skill_required_at_risk(verification, high)."
    ));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let lib = sizes(&[("verification", 10)]);

    let calm = c.classify("tidy up").unwrap();
    assert!(plan(&rules, &calm, &[], &[], &[], &lib).selected.is_empty());

    let risky = c.classify("deploy it").unwrap();
    let p = plan(&rules, &risky, &[], &["verification"], &[], &lib);
    assert_eq!(names(&p), ["verification"]);
    assert!(
        p.selected[0]
            .why
            .iter()
            .any(|w| w.contains("exclusion was refused"))
    );

    let critical = c.classify("rm -rf /").unwrap();
    assert_eq!(
        names(&plan(&rules, &critical, &[], &[], &[], &lib)),
        ["verification"]
    );
}

#[test]
fn a_conflict_keeps_the_stronger_signal() {
    let m = model(&format!(
        "{KEYWORDS} skill_conflicts(refactoring, testing)."
    ));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let lib = sizes(&[("refactoring", 10), ("testing", 10)]);
    let result = c.classify("refactor rename and test").unwrap();
    let p = plan(&rules, &result, &[], &[], &[], &lib);
    assert_eq!(names(&p), ["refactoring"]);
    assert!(
        p.left_out
            .iter()
            .any(|(skill, why)| skill == "testing" && why.contains("conflicts"))
    );
    // Naming the weaker one explicitly outranks the keyword count.
    let p = plan(&rules, &result, &["testing"], &[], &[], &lib);
    assert_eq!(names(&p), ["testing"]);
}

#[test]
fn project_markers_add_skills_and_the_budget_drops_the_weakest() {
    let m = model(&format!(
        "{KEYWORDS} skill_marker(\"Cargo.toml\", rust_craft). skill_budget(120)."
    ));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    assert_eq!(rules.budget(), Some(120));
    let lib = sizes(&[("refactoring", 100), ("rust_craft", 60)]);
    let result = c.classify("refactor rename").unwrap();

    let p = plan(&rules, &result, &[], &[], &["Cargo.toml"], &lib);
    assert_eq!(
        names(&p),
        ["refactoring"],
        "the weaker rust_craft does not fit the budget"
    );
    assert!(p.bytes <= 120);
    assert!(p.left_out.iter().any(|(skill, _)| skill == "rust_craft"));

    let p = plan(&rules, &result, &["rust_craft"], &[], &["Cargo.toml"], &lib);
    assert!(
        names(&p).contains(&"rust_craft"),
        "an explicit request is never dropped for budget"
    );
}

#[test]
fn a_skill_that_is_not_in_the_library_is_never_selected() {
    let m = model(KEYWORDS);
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let result = c.classify("refactor rename").unwrap();
    let p = plan(&rules, &result, &["ghost"], &[], &[], &sizes(&[]));
    assert!(p.selected.is_empty());
    assert!(
        p.left_out
            .iter()
            .any(|(skill, why)| skill == "ghost" && why.contains("library"))
    );
}

#[test]
fn composition_ignores_the_order_of_its_inputs() {
    let m = model(&format!(
        "{KEYWORDS} skill_requires(refactoring, testing). skill_marker(\"Cargo.toml\", rust_craft). skill_marker(\"Makefile\", build)."
    ));
    let c = Classifier::from_model(&m).unwrap();
    let rules = Rules::from_model(&m).unwrap();
    let lib = sizes(&[
        ("refactoring", 1),
        ("testing", 1),
        ("rust_craft", 1),
        ("build", 1),
    ]);
    let result = c.classify("refactor rename").unwrap();
    let a = plan(
        &rules,
        &result,
        &["build", "rust_craft"],
        &[],
        &["Cargo.toml", "Makefile"],
        &lib,
    );
    let b = plan(
        &rules,
        &result,
        &["rust_craft", "build"],
        &[],
        &["Makefile", "Cargo.toml"],
        &lib,
    );
    assert_eq!(a, b);
}

#[test]
fn bad_composition_rules_are_refused() {
    for facts in [
        "skill_requires(a, a).",
        "skill_requires(a, b). skill_requires(b, a).",
        "skill_requires(a, b). skill_requires(b, c). skill_requires(c, a).",
        "skill_conflicts(a, a).",
        "skill_required_at_risk(a, extreme).",
        "skill_budget(0).",
        "skill_budget(-5).",
        "skill_budget(lots).",
        "skill_requires(1, b).",
    ] {
        assert!(
            matches!(
                Rules::from_model(&model(facts)),
                Err(ClassifyError::BadRule(_))
            ),
            "{facts}"
        );
    }
}

#[test]
fn no_rules_is_an_empty_rule_set_that_selects_by_keyword_alone() {
    let m = model(KEYWORDS);
    let rules = Rules::from_model(&m).unwrap();
    assert!(rules.is_empty());
    assert_eq!(rules.budget(), None);
    let c = Classifier::from_model(&m).unwrap();
    let result = c.classify("write a test with coverage").unwrap();
    let p = plan(&rules, &result, &[], &[], &[], &sizes(&[("testing", 5)]));
    assert_eq!(names(&p), ["testing"]);
    assert_eq!(
        names(&plan(
            &rules,
            &nothing(),
            &[],
            &[],
            &[],
            &sizes(&[("testing", 5)])
        )),
        Vec::<&str>::new()
    );
}
