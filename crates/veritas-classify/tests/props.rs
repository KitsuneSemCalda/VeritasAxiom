//! Property tests for the classifier: it never panics and its answer is stable under changes that
//! must not matter (case, word order, repetition) and monotone where risk is concerned.

use proptest::prelude::*;
use veritas_classify::{Classifier, MAX_TEXT_BYTES, Risk, parse_examples};
use veritas_infer::{Limits, Program};

const RULES: &str = r#"
keyword(refactor, skill, refactoring).
keyword(rename, skill, refactoring).
keyword(bug, skill, debugging).
keyword(crash, skill, debugging).
keyword(deploy, risk, high).
keyword(delete, risk, critical).
keyword(charge, risk, critical).
keyword(read, risk, low).
keyword("ação", risk, high).
"#;

fn classifier() -> Classifier {
    let model = Program::parse(RULES)
        .unwrap()
        .solve(Limits::default())
        .unwrap();
    Classifier::from_model(&model).unwrap()
}

const WORDS: &[&str] = &[
    "refactor", "rename", "bug", "crash", "deploy", "delete", "charge", "read", "ação", "the",
    "module", "please", "now", "x", "42",
];

fn sentence() -> impl Strategy<Value = Vec<&'static str>> {
    proptest::collection::vec(proptest::sample::select(WORDS), 0..14)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn arbitrary_text_never_panics(text in "\\PC{0,300}") {
        let _ = classifier().classify(&text);
    }

    #[test]
    fn case_does_not_matter(words in sentence()) {
        let c = classifier();
        let text = words.join(" ");
        prop_assert_eq!(c.classify(&text.to_uppercase()).unwrap(), c.classify(&text).unwrap());
    }

    #[test]
    fn word_order_and_repetition_do_not_matter(mut words in sentence()) {
        let c = classifier();
        let original = c.classify(&words.join(" ")).unwrap();
        words.reverse();
        let reversed = c.classify(&words.join(" ")).unwrap();
        prop_assert_eq!(&original, &reversed);
        let doubled = [words.clone(), words].concat().join(" ");
        prop_assert_eq!(c.classify(&doubled).unwrap(), original);
    }

    #[test]
    fn punctuation_between_words_does_not_matter(words in sentence(), sep in "[ ,.;:!?()\\-\\n\\t]{1,3}") {
        let c = classifier();
        prop_assert_eq!(
            c.classify(&words.join(&sep)).unwrap(),
            c.classify(&words.join(" ")).unwrap()
        );
    }

    /// Adding words can raise a detected risk but never lower it.
    #[test]
    fn a_detected_risk_never_drops_when_text_is_added(a in sentence(), b in sentence()) {
        let c = classifier();
        let before = c.classify(&a.join(" ")).unwrap();
        let after = c.classify(&[a.clone(), b].concat().join(" ")).unwrap();
        if !before.risk_defaulted {
            prop_assert!(after.risk >= before.risk, "{} -> {}", before.risk, after.risk);
        }
    }

    /// A critical keyword anywhere, as a whole word, makes the answer critical.
    #[test]
    fn a_critical_word_is_always_critical(a in sentence(), b in sentence()) {
        let text = [a, vec!["delete"], b].concat().join(" ");
        prop_assert_eq!(classifier().classify(&text).unwrap().risk, Risk::Critical);
    }

    /// Without any keyword the answer is "unknown, medium", never "low".
    #[test]
    fn text_without_keywords_is_medium_and_defaulted(words in proptest::collection::vec(proptest::sample::select(&["the", "module", "please", "now", "x", "42"][..]), 0..10)) {
        let got = classifier().classify(&words.join(" ")).unwrap();
        prop_assert_eq!((got.skill, got.risk, got.risk_defaulted), (None, Risk::Medium, true));
    }

    /// A keyword glued to other letters is a different word and must not match.
    #[test]
    fn keywords_match_whole_words_only(
        keyword in proptest::sample::select(&["refactor", "deploy", "delete", "charge", "read", "bug"][..]),
        prefix in "[a-z]{0,4}", suffix in "[a-z]{0,4}",
    ) {
        prop_assume!(!prefix.is_empty() || !suffix.is_empty());
        let got = classifier().classify(&format!("{prefix}{keyword}{suffix}")).unwrap();
        prop_assert!(got.matched.is_empty(), "{prefix}{keyword}{suffix} matched {:?}", got.matched);
    }

    #[test]
    fn long_text_is_refused_not_scanned(extra in 1usize..2000) {
        prop_assert!(classifier().classify(&"a".repeat(MAX_TEXT_BYTES + extra)).is_err());
    }

    #[test]
    fn example_files_never_panic(text in "\\PC{0,300}") {
        let _ = parse_examples(&text);
    }

    #[test]
    fn jsonish_example_lines_never_panic(
        text in "[a-z]{0,8}", skill in "[a-z]{0,8}", risk in "[a-z]{0,8}", noise in "[{}\":, a-z]{0,20}",
    ) {
        let line = format!("{{\"text\": \"{text}\", \"skill\": \"{skill}\", \"risk\": \"{risk}\"{noise}}}");
        let _ = parse_examples(&line);
    }
}
