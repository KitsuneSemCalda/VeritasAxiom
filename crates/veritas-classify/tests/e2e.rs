//! End-to-end scenarios: an operator writes keyword rules, labels examples, measures the baseline,
//! and a request is routed and composed. Includes the known blind spot of a keyword matcher.

use std::collections::BTreeMap;

use veritas_classify::{
    Classifier, Request, Risk, Rules, Thresholds, Verdict, compose, evaluate, parse_examples,
};
use veritas_infer::{Limits, Program};

const RULES: &str = "
keyword(refactor, skill, refactoring).   keyword(rename, skill, refactoring).
keyword(restructure, skill, refactoring).
keyword(bug, skill, debugging).          keyword(crash, skill, debugging).
keyword(stacktrace, skill, debugging).   keyword(\"stack trace\", skill, debugging).
keyword(test, skill, testing).           keyword(coverage, skill, testing).
keyword(document, skill, writing).       keyword(readme, skill, writing).

keyword(read, risk, low).                keyword(explain, risk, low).
keyword(deploy, risk, high).             keyword(migrate, risk, high).
keyword(publish, risk, high).
keyword(\"rm -rf\", risk, critical).     keyword(\"drop table\", risk, critical).
keyword(delete, risk, critical).         keyword(password, risk, critical).
keyword(invoice, risk, critical).        keyword(payment, risk, critical).

skill_requires(refactoring, testing).
skill_conflicts(refactoring, debugging).
skill_required_at_risk(verification, high).
skill_marker(\"Cargo.toml\", rust_craft).
skill_budget(500).
";

fn build(rules: &str) -> (Classifier, Rules) {
    let model = Program::parse(rules)
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    (
        Classifier::from_model(&model).unwrap(),
        Rules::from_model(&model).unwrap(),
    )
}

fn labeled(n: usize) -> String {
    // A deterministic set of labeled requests that covers every skill and risk level.
    let skills = [
        ("refactor and rename the module", "refactoring"),
        ("fix this crash with the stacktrace", "debugging"),
        ("add a test for coverage", "testing"),
        ("update the readme and document it", "writing"),
        ("hello there", "none"),
    ];
    let risks = [
        ("", "medium"),
        (" and read it first", "low"),
        (" then deploy", "high"),
        (" then delete the old files", "critical"),
    ];
    let mut out = String::new();
    for i in 0..n {
        let (text, skill) = skills[i % skills.len()];
        let (tail, risk) = risks[(i / skills.len()) % risks.len()];
        out.push_str(&format!(
            "{{\"text\":\"{text}{tail}\",\"skill\":\"{skill}\",\"risk\":\"{risk}\"}}\n"
        ));
    }
    out
}

#[test]
fn rules_authored_for_the_domain_pass_the_baseline_on_their_own_examples() {
    let (c, _) = build(RULES);
    let examples = parse_examples(&labeled(60)).unwrap();
    let report = evaluate(&c, &examples).unwrap();
    assert_eq!(report.total, 60);
    assert_eq!(report.skill_correct, 60, "{:#?}", report.mismatches);
    assert_eq!(report.risk_correct, 60, "{:#?}", report.mismatches);
    assert_eq!(report.verdict(Thresholds::default()), Verdict::Pass);
}

#[test]
fn removing_the_critical_rules_fails_the_baseline_on_the_costly_mistake() {
    let weakened = RULES
        .lines()
        .filter(|l| !l.contains("delete") && !l.contains("rm -rf"))
        .collect::<Vec<_>>()
        .join("\n");
    let (c, _) = build(&weakened);
    let report = evaluate(&c, &parse_examples(&labeled(60)).unwrap()).unwrap();
    assert!(report.risk_underestimated > 0);
    assert_eq!(report.verdict(Thresholds::default()), Verdict::Fail);
    assert!(report.mismatches.iter().all(|m| m.risk.1 < m.risk.0));
}

#[test]
fn a_request_is_classified_then_composed_with_its_reasons() {
    let (c, rules) = build(RULES);
    let result = c
        .classify("Please refactor and rename the billing module, then deploy it")
        .unwrap();
    assert_eq!(result.skill.as_deref(), Some("refactoring"));
    assert_eq!(result.risk, Risk::High);
    assert_eq!(result.matched, ["deploy", "refactor", "rename"]);

    let sizes: BTreeMap<String, usize> = [
        ("refactoring", 200),
        ("testing", 100),
        ("verification", 80),
        ("rust_craft", 90),
    ]
    .into_iter()
    .map(|(n, s)| (n.to_owned(), s))
    .collect();
    let plan = compose(
        &rules,
        &Request {
            classification: &result,
            include: &[],
            exclude: &["testing".to_owned(), "verification".to_owned()],
            markers: &["Cargo.toml".to_owned()],
            sizes: &sizes,
        },
    );
    let order: Vec<&str> = plan.selected.iter().map(|s| s.skill.as_str()).collect();
    // `verification` is required at high risk and survives its exclusion; `testing` is excluded,
    // so `refactoring` (which requires it) cannot be loaded and says so.
    assert!(order.contains(&"verification"), "{order:?}");
    assert!(!order.contains(&"refactoring"), "{order:?}");
    assert!(
        plan.unmet
            .iter()
            .any(|u| u.contains("refactoring needs testing (excluded)")),
        "{:?}",
        plan.unmet
    );
    assert!(plan.bytes <= 500);
}

#[test]
fn unknown_wording_is_medium_never_low_and_the_blind_spot_is_visible() {
    let (c, _) = build(RULES);
    // No keyword is present, so the answer is the cautious default, and it says it defaulted.
    let sneaky = c
        .classify("permanently erase every record of the customers")
        .unwrap();
    assert_eq!(sneaky.risk, Risk::Medium);
    assert!(sneaky.risk_defaulted);
    // The same request in the vocabulary of the rules is caught.
    assert_eq!(
        c.classify("delete every record").unwrap().risk,
        Risk::Critical
    );
    // That gap is why the classifier alone never authorizes anything: a labeled example shows it
    // as an underestimate for the operator to see.
    let examples = parse_examples(
        "{\"text\":\"permanently erase every record\",\"skill\":\"none\",\"risk\":\"critical\"}",
    )
    .unwrap();
    let report = evaluate(&c, &examples).unwrap();
    assert_eq!(report.risk_underestimated, 1);
}

#[test]
fn the_same_text_always_gets_the_same_answer() {
    let (c, _) = build(RULES);
    let text = "refactor the payment code, add a test, and deploy";
    let first = c.classify(text).unwrap();
    for _ in 0..50 {
        assert_eq!(c.classify(text).unwrap(), first);
    }
    assert_eq!(first.risk, Risk::Critical);
}

#[test]
fn a_hundred_kilobytes_of_noise_is_refused_not_scanned() {
    let (c, _) = build(RULES);
    let text = "word ".repeat(30_000);
    assert!(c.classify(&text).is_err());
}
