//! What a dataset says about its own examples: where they came from, who stands behind them, which
//! atoms are explicitly unknown, and what the dataset calls itself.

use crate::{
    Bias, Dataset, Example, Fact, LearnError, Origin, Provenance, Review, SearchLimits, learn,
};

fn parse(extra_example: &str, rest: &str) -> Result<Dataset, LearnError> {
    Dataset::from_json(&format!(
        r#"{{"background": ["parent(a, b)", "parent(b, c)", "parent(c, d)"],
            "positives": [{{"id": "p1", "atom": "grandparent(a, c)", "source": "ana"{extra_example}}}],
            "negatives": []{rest}}}"#
    ))
}

fn refusal(extra_example: &str) -> String {
    match parse(extra_example, "") {
        Err(LearnError::Provenance(m)) => m,
        other => panic!("expected a provenance refusal, got {other:?}"),
    }
}

#[test]
fn provenance_meta_and_unknowns_are_read_and_part_of_the_version() {
    let plain = parse("", "").unwrap();
    let full = parse(
        r#", "origin": "human_curated", "review": "reviewed", "annotator": "ana", "uncertainty": "close call""#,
        r#", "unknowns": [{"id": "u1", "atom": "grandparent(b, d)", "source": "ana", "origin": "synthetic", "review": "unreviewed"}],
            "meta": {"name": "family", "version": "3", "domain": "kinship", "task": "grandparent", "license": "CC0-1.0", "background_version": "b2"}"#,
    )
    .unwrap();
    let p = full.positives()[0].provenance().unwrap();
    assert_eq!(
        (p.origin, p.review),
        (Origin::HumanCurated, Review::Reviewed)
    );
    assert_eq!(p.annotator.as_ref().unwrap().as_str(), "ana");
    assert!(p.independent());
    assert_eq!(full.unknowns().len(), 1);
    assert_eq!(full.meta().domain.as_ref().unwrap().as_str(), "kinship");
    assert_ne!(plain.version(), full.version());
    let text = full.canonical();
    assert!(
        text.contains("M\tdomain\tkinship\n")
            && text.contains("U\tu1\tana\tgrandparent(b, d)\torigin=synthetic")
    );
    assert!(text.contains("P\tp1\tana\tgrandparent(a, c)\torigin=human_curated\treview=reviewed\tannotator=ana\tuncertainty=close call"));
}

#[test]
fn a_dataset_without_any_of_it_keeps_the_text_and_so_the_version_it_had() {
    let plain = parse("", "").unwrap();
    assert_eq!(
        plain.canonical(),
        "veritas-learn dataset v1\nB\tparent(a, b)\nB\tparent(b, c)\nB\tparent(c, d)\nP\tp1\tana\tgrandparent(a, c)\n"
    );
}

#[test]
fn provenance_that_does_not_hold_together_is_refused_by_name() {
    assert!(
        refusal(r#", "origin": "human_curated", "review": "unreviewed""#).contains("annotator")
    );
    assert!(refusal(r#", "origin": "synthetic", "review": "reviewed""#).contains("annotator"));
    assert!(refusal(r#", "origin": "observed", "review": "unreviewed""#).contains("review before"));
    assert!(refusal(r#", "origin": "synthetic", "review": "disputed""#).contains("uncertainty"));
    // Any one field asks for the two that cannot be guessed.
    assert!(refusal(r#", "annotator": "ana""#).contains("`origin`"));
    assert!(refusal(r#", "origin": "synthetic""#).contains("`review`"));
    assert!(
        refusal(r#", "origin": "invented", "review": "reviewed", "annotator": "a""#)
            .contains("`origin`")
    );
    assert!(matches!(
        parse(
            r#", "origin": "synthetic", "review": "unreviewed", "extra": 1"#,
            ""
        ),
        Err(LearnError::Json(_))
    ));
}

#[test]
fn only_a_reviewed_human_observed_or_verified_example_is_independent() {
    for origin in Origin::ALL {
        for review in Review::ALL {
            let p = Provenance {
                origin: *origin,
                review: *review,
                annotator: None,
                uncertainty: None,
            };
            let expected = *review == Review::Reviewed
                && !matches!(origin, Origin::Synthetic | Origin::AgentProposed);
            assert_eq!(p.independent(), expected, "{origin:?} {review:?}");
        }
    }
}

#[test]
fn an_unknown_is_never_a_label_a_fact_or_a_repeat() {
    let with = |unknown: &str| {
        parse(
            "",
            &format!(r#", "unknowns": [{{"id": "u1", "atom": "{unknown}", "source": "ana"}}]"#),
        )
    };
    assert!(with("grandparent(b, d)").is_ok());
    assert!(matches!(
        with("grandparent(a, c)"),
        Err(LearnError::Contradiction(_))
    ));
    let repeated = parse(
        "",
        r#", "unknowns": [{"id": "p1", "atom": "grandparent(b, d)", "source": "ana"}]"#,
    );
    assert!(matches!(repeated, Err(LearnError::DuplicateId(_))));
    let twice = parse(
        "",
        r#", "unknowns": [{"id": "u1", "atom": "grandparent(b, d)", "source": "a"}, {"id": "u1", "atom": "grandparent(a, d)", "source": "a"}]"#,
    );
    assert!(matches!(twice, Err(LearnError::DuplicateId(_))));
    // An atom already stated as background is no question.
    let stated = Dataset::new(vec![Fact::parse("q(a)").unwrap()], vec![], vec![])
        .unwrap()
        .with_unknowns(vec![Example::new("u", "q(a)", "s").unwrap()]);
    assert!(matches!(stated, Err(LearnError::ExampleInBackground(_))));
}

#[test]
fn what_a_rule_derives_among_the_unknowns_is_not_counted_for_or_against_it() {
    let bias = {
        let mut b = Bias::new(("grandparent", 2), &[("parent", 2)]);
        b.holdout_one_in = 0;
        b.min_support = 1;
        b
    };
    let base = parse("", "").unwrap();
    // grandparent(b, d) is derived by the learned rule and is declared unknown, not negative.
    let with = parse(
        "",
        r#", "unknowns": [{"id": "u1", "atom": "grandparent(b, d)", "source": "ana"}]"#,
    )
    .unwrap();
    let a = learn(&base, &bias, &SearchLimits::default()).unwrap();
    let b = learn(&with, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(a.hypothesis, b.hypothesis);
    assert_eq!((a.train, a.holdout), (b.train, b.holdout));
    assert_eq!(b.train.false_positives, 0);
    // An unknown about some other predicate is refused like any other example.
    let stray = parse(
        "",
        r#", "unknowns": [{"id": "u1", "atom": "parent(x, y)", "source": "ana"}]"#,
    )
    .unwrap();
    assert!(matches!(
        learn(&stray, &bias, &SearchLimits::default()),
        Err(LearnError::ExampleNotTarget(_))
    ));
}

#[test]
fn the_order_of_unknowns_and_an_unknown_meta_field_do_not_matter_or_are_refused() {
    let u = |id: &str, atom: &str| format!(r#"{{"id": "{id}", "atom": "{atom}", "source": "s"}}"#);
    let one = parse(
        "",
        &format!(
            r#", "unknowns": [{}, {}]"#,
            u("u1", "grandparent(b, d)"),
            u("u2", "grandparent(a, d)")
        ),
    )
    .unwrap();
    let two = parse(
        "",
        &format!(
            r#", "unknowns": [{}, {}]"#,
            u("u2", "grandparent(a, d)"),
            u("u1", "grandparent(b, d)")
        ),
    )
    .unwrap();
    assert_eq!(one.version(), two.version());
    assert!(matches!(
        parse("", r#", "meta": {"owner": "x"}"#),
        Err(LearnError::Json(_))
    ));
    assert!(matches!(
        parse(
            "",
            &format!(r#", "meta": {{"name": "{}"}}"#, "n".repeat(65))
        ),
        Err(LearnError::BadLabel { .. })
    ));
}
