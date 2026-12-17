use veritas_infer::{Limits, Program};

use super::*;

fn classifier(rules: &str) -> Classifier {
    let model = Program::parse(rules)
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    Classifier::from_model(&model).unwrap()
}

const RULES: &str = r#"
keyword(refactor, skill, refactoring).
keyword(rename, skill, refactoring).
keyword(bug, skill, debugging).
keyword(crash, skill, debugging).
keyword(stacktrace, skill, debugging).
keyword(deploy, risk, high).
keyword("drop table", risk, critical).
keyword(delete, risk, critical).
keyword(read, risk, low).
"#;

#[test]
fn picks_the_skill_with_the_most_keywords_and_the_highest_risk() {
    let c = classifier(RULES);
    let got = c
        .classify("Please fix the crash and read the stacktrace")
        .unwrap();
    assert_eq!(got.skill.as_deref(), Some("debugging"));
    assert_eq!(got.candidates, [("debugging".to_owned(), 2)]);
    assert_eq!(got.risk, Risk::Low);
    assert!(!got.risk_defaulted);
    let got = c
        .classify("read the logs, then DELETE the old rows and deploy")
        .unwrap();
    assert_eq!(
        got.risk,
        Risk::Critical,
        "the highest matched level wins over a low one"
    );
}

#[test]
fn a_tie_between_skills_chooses_none_and_lists_the_candidates() {
    let got = classifier(RULES)
        .classify("rename the function that has a bug")
        .unwrap();
    assert_eq!(got.skill, None);
    assert_eq!(
        got.candidates,
        [("debugging".to_owned(), 1), ("refactoring".to_owned(), 1)]
    );
}

#[test]
fn nothing_matching_is_medium_risk_and_no_skill() {
    let got = classifier(RULES).classify("hello there").unwrap();
    assert_eq!(
        (got.skill, got.risk, got.risk_defaulted),
        (None, Risk::Medium, true)
    );
    assert!(got.matched.is_empty());
    // A matched skill with no risk keyword is still medium, not low.
    let got = classifier(RULES).classify("refactor this").unwrap();
    assert_eq!(
        (got.skill.as_deref(), got.risk, got.risk_defaulted),
        (Some("refactoring"), Risk::Medium, true)
    );
}

#[test]
fn an_empty_rule_set_classifies_everything_as_unknown() {
    let c = classifier("p(a).");
    assert!(c.is_empty());
    let got = c.classify("delete everything").unwrap();
    assert_eq!((got.skill, got.risk), (None, Risk::Medium));
}

#[test]
fn matching_is_by_whole_word_and_case_insensitive() {
    let c = classifier(RULES);
    assert_eq!(
        c.classify("undeployed").unwrap().risk,
        Risk::Medium,
        "no substring match"
    );
    assert_eq!(c.classify("deployment").unwrap().risk, Risk::Medium);
    assert_eq!(c.classify("DePlOy!").unwrap().risk, Risk::High);
    assert_eq!(c.classify("(deploy)").unwrap().risk, Risk::High);
    assert_eq!(
        c.classify("DROP   TABLE users;").unwrap().risk,
        Risk::Critical
    );
    assert_eq!(
        c.classify("drop the table").unwrap().risk,
        Risk::Medium,
        "phrase needs adjacent words"
    );
}

#[test]
fn each_keyword_counts_once_per_text() {
    let got = classifier(RULES).classify("bug bug bug crash").unwrap();
    assert_eq!(got.candidates, [("debugging".to_owned(), 2)]);
}

#[test]
fn keywords_can_be_derived_by_rules() {
    let c = classifier(
        "scary(wipe). scary(purge).
         keyword(W, risk, critical) :- scary(W).",
    );
    assert_eq!(c.classify("purge the cache").unwrap().risk, Risk::Critical);
    assert_eq!(c.len(), 2);
}

#[test]
fn malformed_keyword_facts_are_refused() {
    for rules in [
        "keyword(x, risk, extreme).",
        "keyword(x, colour, red).",
        "keyword(1, skill, a).",
        "keyword(\"  \", skill, a).",
        "keyword(x, skill, 7).",
    ] {
        let model = Program::parse(rules)
            .unwrap()
            .solve(Limits::default())
            .unwrap();
        assert!(
            matches!(
                Classifier::from_model(&model),
                Err(ClassifyError::BadRule(_))
            ),
            "{rules:?} must be refused"
        );
    }
}

#[test]
fn oversized_text_is_refused() {
    let c = classifier(RULES);
    assert_eq!(
        c.classify(&"a".repeat(MAX_TEXT_BYTES + 1)),
        Err(ClassifyError::TextTooLong)
    );
    assert!(c.classify(&"a".repeat(MAX_TEXT_BYTES)).is_ok());
}

#[test]
fn unicode_words_are_matched() {
    let c = classifier("keyword(\"excluir\", risk, critical). keyword(\"ÉPICO\", skill, x).");
    assert_eq!(c.classify("Excluir o banco").unwrap().risk, Risk::Critical);
    assert_eq!(c.classify("épico!").unwrap().skill.as_deref(), Some("x"));
}

fn labeled(n: usize, text: &str, skill: &str, risk: &str) -> String {
    (0..n)
        .map(|_| format!("{{\"text\": {text:?}, \"skill\": \"{skill}\", \"risk\": \"{risk}\"}}\n"))
        .collect()
}

#[test]
fn evaluation_counts_right_and_wrong_answers() {
    let c = classifier(RULES);
    let source = format!(
        "{}{}{}",
        labeled(3, "refactor and rename", "refactoring", "medium"),
        labeled(1, "delete the data", "none", "critical"),
        "\n{\"text\": \"deploy it\", \"skill\": \"none\", \"risk\": \"critical\"}\n",
    );
    let report = evaluate(&c, &parse_examples(&source).unwrap()).unwrap();
    assert_eq!(
        (report.total, report.skill_correct, report.risk_correct),
        (5, 5, 4)
    );
    assert_eq!(
        report.risk_underestimated, 1,
        "deploy is high, expected critical"
    );
    assert_eq!(report.mismatches.len(), 1);
    assert_eq!(report.mismatches[0].line, 6);
    assert_eq!(report.mismatches[0].risk, (Risk::Critical, Risk::High));
    assert_eq!(
        report.verdict(Thresholds::default()),
        Verdict::TooFewExamples
    );
}

#[test]
fn the_verdict_applies_both_thresholds_exactly() {
    let c = classifier(RULES);
    let make = |wrong_skill: usize, wrong_risk: usize| {
        let mut source = labeled(
            100 - wrong_skill - wrong_risk,
            "refactor",
            "refactoring",
            "medium",
        );
        source += &labeled(wrong_skill, "refactor", "debugging", "medium");
        // A low label against a medium answer is an overestimate: wrong, but not the costly direction.
        source += &labeled(wrong_risk, "refactor", "refactoring", "low");
        evaluate(&c, &parse_examples(&source).unwrap()).unwrap()
    };
    let t = Thresholds::default();
    assert_eq!(make(15, 0).verdict(t), Verdict::Pass, "85% skill is enough");
    assert_eq!(make(16, 0).verdict(t), Verdict::Fail, "84% skill is not");
    assert_eq!(make(0, 5).verdict(t), Verdict::Pass, "95% risk is enough");
    assert_eq!(make(0, 6).verdict(t), Verdict::Fail, "94% risk is not");
}

#[test]
fn malformed_examples_name_the_line() {
    for (source, line) in [
        ("{\"text\": \"a\", \"skill\": \"x\"}", 1),
        (
            "\n{\"text\": \"a\", \"skill\": \"x\", \"risk\": \"extreme\"}",
            2,
        ),
        (
            "{\"text\": \"a\", \"skill\": \"x\", \"risk\": \"low\", \"extra\": 1}",
            1,
        ),
        ("not json", 1),
        ("[1]", 1),
        ("{\"text\": 5, \"skill\": \"x\", \"risk\": \"low\"}", 1),
    ] {
        match parse_examples(source) {
            Err(ClassifyError::BadExample { line: got, .. }) => assert_eq!(got, line, "{source:?}"),
            other => panic!("{source:?}: {other:?}"),
        }
    }
    assert!(parse_examples("").unwrap().is_empty());
}

#[test]
fn too_many_underestimated_risks_fail_even_with_high_overall_accuracy() {
    let c = classifier(RULES);
    let build = |underestimated: usize, overestimated: usize| {
        let mut source = labeled(
            100 - underestimated - overestimated,
            "refactor",
            "refactoring",
            "medium",
        );
        // `refactor` is medium, so a critical label is an underestimate and a low label an overestimate.
        source += &labeled(underestimated, "refactor", "refactoring", "critical");
        source += &labeled(overestimated, "refactor", "refactoring", "low");
        evaluate(&c, &parse_examples(&source).unwrap()).unwrap()
    };
    let t = Thresholds::default();
    assert_eq!(
        build(2, 0).verdict(t),
        Verdict::Pass,
        "2% underestimated is the ceiling"
    );
    assert_eq!(
        build(3, 0).verdict(t),
        Verdict::Fail,
        "3% underestimated is over it"
    );
    // The same number of wrong answers in the harmless direction is fine.
    assert_eq!(build(0, 5).verdict(t), Verdict::Pass);
}

#[test]
fn a_skill_named_none_is_reserved() {
    let model = Program::parse("keyword(x, skill, none).")
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    assert!(matches!(
        Classifier::from_model(&model),
        Err(ClassifyError::BadRule(_))
    ));
}
