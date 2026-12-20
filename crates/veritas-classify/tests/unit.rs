//! Unit tests: tokenization, matching, risk and skill selection on a classifier built from
//! `keyword/3` facts, plus the example file format and the verdict arithmetic.

use veritas_classify::{
    Classifier, ClassifyError, Example, MAX_TEXT_BYTES, Report, Risk, Thresholds, Verdict,
    parse_examples,
};
use veritas_infer::{Limits, Program};

fn classifier(facts: &str) -> Classifier {
    let model = Program::parse(facts)
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    Classifier::from_model(&model).unwrap()
}

fn bad_rules(facts: &str) -> ClassifyError {
    let model = Program::parse(facts)
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    Classifier::from_model(&model).unwrap_err()
}

#[test]
fn risk_levels_are_ordered_and_named() {
    assert!(Risk::Low < Risk::Medium && Risk::Medium < Risk::High && Risk::High < Risk::Critical);
    for (text, level) in [
        ("low", Risk::Low),
        ("medium", Risk::Medium),
        ("high", Risk::High),
        ("critical", Risk::Critical),
    ] {
        assert_eq!(Risk::parse(text).unwrap(), level);
        assert_eq!(level.name(), text);
        assert_eq!(level.to_string(), text);
    }
    assert!(Risk::parse("Critical").is_err());
    assert!(Risk::parse("").is_err());
}

#[test]
fn no_rules_means_medium_risk_and_no_skill() {
    let c = classifier("");
    assert!(c.is_empty());
    let result = c.classify("delete everything").unwrap();
    assert_eq!(result.risk, Risk::Medium);
    assert!(result.risk_defaulted);
    assert_eq!(result.skill, None);
    assert!(result.candidates.is_empty() && result.matched.is_empty());
}

#[test]
fn matching_is_case_insensitive_and_splits_on_punctuation() {
    let c = classifier("keyword(deploy, risk, high).");
    for text in [
        "Deploy now",
        "DEPLOY",
        "please, deploy!",
        "re-deploy",
        "x/deploy/y",
        "deploy",
    ] {
        assert_eq!(c.classify(text).unwrap().risk, Risk::High, "{text}");
    }
}

#[test]
fn a_keyword_must_be_a_whole_word() {
    let c = classifier("keyword(deploy, risk, high).");
    for text in ["deployment", "redeploys", "undeployed", "deplo y"] {
        assert!(c.classify(text).unwrap().risk_defaulted, "{text}");
    }
}

#[test]
fn a_multi_word_keyword_needs_consecutive_words() {
    let c = classifier("keyword(\"rm -rf\", risk, critical).");
    assert_eq!(c.classify("run rm -rf /tmp").unwrap().risk, Risk::Critical);
    assert_eq!(c.classify("RM   -RF").unwrap().risk, Risk::Critical);
    assert!(c.classify("rm the -rf flag").unwrap().risk_defaulted);
    assert!(c.classify("rf rm").unwrap().risk_defaulted);
}

#[test]
fn accents_are_not_folded() {
    let c = classifier("keyword(\"produção\", risk, high).");
    assert_eq!(c.classify("PRODUÇÃO agora").unwrap().risk, Risk::High);
    assert!(c.classify("producao").unwrap().risk_defaulted);
}

#[test]
fn the_highest_matched_risk_wins() {
    let c = classifier(
        "keyword(read, risk, low). keyword(deploy, risk, high). keyword(drop, risk, critical).",
    );
    assert_eq!(c.classify("read and deploy").unwrap().risk, Risk::High);
    assert_eq!(c.classify("read deploy drop").unwrap().risk, Risk::Critical);
    let only_low = c.classify("just read").unwrap();
    assert_eq!(only_low.risk, Risk::Low);
    assert!(!only_low.risk_defaulted);
}

#[test]
fn the_skill_with_the_most_keywords_wins_and_ties_choose_none() {
    let c = classifier(
        "keyword(refactor, skill, refactoring). keyword(rename, skill, refactoring).
         keyword(test, skill, testing). keyword(coverage, skill, testing). keyword(mock, skill, testing).",
    );
    let r = c.classify("refactor and rename").unwrap();
    assert_eq!(r.skill.as_deref(), Some("refactoring"));
    let r = c.classify("refactor then test").unwrap();
    assert_eq!(r.skill, None, "a tie chooses nothing");
    assert_eq!(r.candidates.len(), 2);
    let r = c.classify("refactor test coverage").unwrap();
    assert_eq!(r.skill.as_deref(), Some("testing"));
    assert_eq!(r.candidates[0], ("testing".to_owned(), 2));
}

#[test]
fn a_repeated_word_counts_once() {
    let c = classifier(
        "keyword(test, skill, testing). keyword(refactor, skill, refactoring). keyword(rename, skill, refactoring).",
    );
    let r = c.classify("test test test test refactor rename").unwrap();
    assert_eq!(r.skill.as_deref(), Some("refactoring"));
    assert_eq!(
        r.candidates,
        [("refactoring".to_owned(), 2), ("testing".to_owned(), 1)]
    );
}

#[test]
fn matched_keywords_are_sorted_and_unique() {
    let c = classifier("keyword(b, risk, low). keyword(a, risk, low). keyword(\"c d\", skill, x).");
    assert_eq!(c.classify("c d a b a").unwrap().matched, ["a", "b", "c d"]);
}

#[test]
fn rules_derived_by_inference_are_read_too() {
    let c = classifier(
        "danger(wipe). danger(purge).
         keyword(W, risk, critical) :- danger(W).",
    );
    assert_eq!(c.len(), 2);
    assert_eq!(c.classify("purge it").unwrap().risk, Risk::Critical);
}

#[test]
fn duplicate_rules_are_counted_once() {
    let c = classifier("keyword(a, risk, low). keyword(\"a\", risk, low).");
    assert_eq!(c.len(), 1);
}

#[test]
fn malformed_keyword_facts_are_refused() {
    for facts in [
        "keyword(\"\", risk, high).",
        "keyword(\"  !! \", risk, high).",
        "keyword(a, color, red).",
        "keyword(a, risk, extreme).",
        "keyword(1, risk, high).",
        "keyword(a, risk, 3).",
        "keyword(a, skill, none).",
    ] {
        assert!(
            matches!(bad_rules(facts), ClassifyError::BadRule(_)),
            "{facts}"
        );
    }
}

#[test]
fn text_over_the_limit_is_refused_and_at_the_limit_is_fine() {
    let c = classifier("keyword(a, risk, low).");
    assert!(c.classify(&"a ".repeat(MAX_TEXT_BYTES / 2)).is_ok());
    assert_eq!(
        c.classify(&"a".repeat(MAX_TEXT_BYTES + 1)),
        Err(ClassifyError::TextTooLong)
    );
}

#[test]
fn examples_parse_with_none_meaning_no_skill() {
    let source = "{\"text\":\"fix bug\",\"skill\":\"debugging\",\"risk\":\"low\"}\n\n{\"text\":\"hello\",\"skill\":\"none\",\"risk\":\"medium\"}\n";
    let examples = parse_examples(source).unwrap();
    assert_eq!(examples.len(), 2);
    assert_eq!(examples[0].line, 1);
    assert_eq!(examples[0].skill.as_deref(), Some("debugging"));
    assert_eq!(examples[1].line, 3);
    assert_eq!(examples[1].skill, None);
    assert_eq!(examples[1].risk, Risk::Medium);
}

#[test]
fn bad_example_lines_report_their_number() {
    for (source, line) in [
        ("not json", 1),
        ("[1]", 1),
        (
            "{\"text\":\"a\",\"skill\":\"x\",\"risk\":\"low\"}\n{\"text\":\"a\"}",
            2,
        ),
        ("{\"text\":\"a\",\"skill\":\"x\",\"risk\":\"huge\"}", 1),
        (
            "{\"text\":\"a\",\"skill\":\"x\",\"risk\":\"low\",\"extra\":1}",
            1,
        ),
        ("{\"text\":1,\"skill\":\"x\",\"risk\":\"low\"}", 1),
    ] {
        match parse_examples(source) {
            Err(ClassifyError::BadExample { line: got, .. }) => assert_eq!(got, line, "{source}"),
            other => panic!("{source}: {other:?}"),
        }
    }
}

fn report(total: usize, skill: usize, risk: usize, under: usize) -> Report {
    Report {
        total,
        skill_correct: skill,
        risk_correct: risk,
        risk_underestimated: under,
        mismatches: vec![],
    }
}

#[test]
fn the_verdict_uses_exact_integer_thresholds() {
    let t = Thresholds::default();
    assert_eq!(
        (
            t.skill_percent,
            t.risk_percent,
            t.risk_underestimated_max_percent,
            t.min_examples
        ),
        (85, 95, 2, 50)
    );
    assert_eq!(report(100, 85, 95, 2).verdict(t), Verdict::Pass);
    assert_eq!(report(100, 84, 95, 2).verdict(t), Verdict::Fail);
    assert_eq!(report(100, 85, 94, 2).verdict(t), Verdict::Fail);
    assert_eq!(report(100, 85, 95, 3).verdict(t), Verdict::Fail);
    assert_eq!(report(49, 49, 49, 0).verdict(t), Verdict::TooFewExamples);
    assert_eq!(report(50, 50, 50, 0).verdict(t), Verdict::Pass);
}

#[test]
fn the_verdict_cannot_overflow() {
    let r = report(usize::MAX, usize::MAX, usize::MAX, 0);
    let _ = r.verdict(Thresholds::default());
}

#[test]
fn an_example_is_plain_data() {
    let e = Example {
        line: 1,
        text: "t".into(),
        skill: None,
        risk: Risk::Low,
    };
    assert_eq!(e.clone(), e);
}
