use proptest::prelude::*;

use crate::{ClassifyError, Corpus, Leak, Origin, Partition, Review, assign};

/// One record as a line; `extra` is more `"field": value` pairs.
fn line(id: &str, family: &str, text: &str, partition: &str, extra: &str) -> String {
    let base = format!(
        r#"{{"id": "{id}", "family": "{family}", "lang": "en", "text": "{text}", "skill": "debugging", "risk": "medium", "partition": "{partition}", "origin": "synthetic", "review": "unreviewed", "license": "CC0-1.0"{extra}}}"#
    );
    base
}

fn ok(source: &str) -> Corpus {
    Corpus::parse(source).unwrap()
}

fn message(source: &str) -> String {
    match Corpus::parse(source) {
        Err(ClassifyError::BadExample { message, .. }) => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_record_is_read_with_every_field() {
    let corpus = ok(
        r#"{"id": "a.1", "family": "f-1", "lang": "pt", "text": "o build falha", "skill": "none", "risk": "high", "partition": "test", "origin": "human_curated", "review": "reviewed", "annotator": "ana", "license": "CC0-1.0", "domain": "ci", "project": "p", "date": "2026-12-26", "note": "borderline"}"#,
    );
    let r = &corpus.records()[0];
    assert_eq!(
        (r.id.as_str(), r.family.as_str(), r.lang.as_str()),
        ("a.1", "f-1", "pt")
    );
    assert_eq!(r.skill, None);
    assert_eq!(
        (r.partition, r.origin, r.review),
        (Partition::Test, Origin::HumanCurated, Review::Reviewed)
    );
    assert_eq!(r.annotator.as_deref(), Some("ana"));
    assert_eq!(r.date.as_deref(), Some("2026-12-26"));
    assert!(r.independent());
}

#[test]
fn what_does_not_hold_together_is_refused_by_name() {
    let good = line("a", "f", "the build fails", "training", "");
    let with = |from: &str, to: &str| good.replace(from, to);
    assert!(message(&with("\"lang\": \"en\"", "\"lang\": \"fr\"")).contains("`lang`"));
    assert!(message(&with("\"id\": \"a\"", "\"id\": \"A b\"")).contains("lowercase"));
    assert!(
        message(&with(
            "\"partition\": \"training\"",
            "\"partition\": \"eval\""
        ))
        .contains("partition")
    );
    assert!(message(&with("\"risk\": \"medium\"", "\"risk\": \"severe\"")).contains("severe"));
    assert!(
        message(&format!("{},\"typo\": 1}}", &good[..good.len() - 1])).contains("unknown field")
    );
    assert!(message(&with(", \"license\": \"CC0-1.0\"", "")).contains("`license` is required"));
    assert!(
        message(&format!(
            "{},\"date\": \"26/12/2026\"}}",
            &good[..good.len() - 1]
        ))
        .contains("YYYY-MM-DD")
    );
    // Provenance: a person's work needs a person's name; observed text needs a review; a dispute
    // needs its reason.
    assert!(message(&with("\"synthetic\"", "\"human_curated\"")).contains("annotator"));
    assert!(message(&with("\"unreviewed\"", "\"reviewed\"")).contains("annotator"));
    assert!(message(&with("\"synthetic\"", "\"observed\"")).contains("review before"));
    assert!(message(&with("\"unreviewed\"", "\"disputed\"")).contains("`note`"));
    assert!(message("[1]").contains("object"));
    assert!(message("not json").len() > 3);
}

#[test]
fn ids_are_unique_and_a_pair_points_both_ways() {
    let a = line("a", "f1", "first request text here", "training", "");
    assert!(message(&format!("{a}\n{a}")).contains("also on line 1"));
    let paired = |x: &str, y: &str| {
        format!(
            "{}\n{}",
            line(
                "a",
                "f1",
                "first request text here",
                "training",
                &format!(r#", "pair": "{x}""#)
            ),
            line("b", "f1", "the opposite request there", "training", y)
        )
    };
    assert!(message(&paired("b", "")).contains("does not name"));
    assert!(message(&paired("zz", "")).contains("is not a record"));
    assert!(Corpus::parse(&paired("b", r#", "pair": "a""#)).is_ok());
}

#[test]
fn only_a_reviewed_human_or_observed_test_record_is_independent() {
    let mut checked = 0;
    for origin in Origin::ALL {
        for review in Review::ALL {
            for partition in Partition::ALL {
                let extra = format!(
                    r#", "origin": "{}", "review": "{}", "partition": "{}", "annotator": "ana", "note": "n""#,
                    origin.name(),
                    review.name(),
                    partition.name()
                );
                // Later keys win in `serde_json` objects, so each line overrides the defaults.
                let source = line("a", "f", "some request words here", "training", &extra);
                let Ok(corpus) = Corpus::parse(&source) else {
                    continue;
                };
                checked += 1;
                let expected = *partition == Partition::Test
                    && *review == Review::Reviewed
                    && !matches!(origin, Origin::Synthetic | Origin::AgentProposed);
                assert_eq!(
                    corpus.records()[0].independent(),
                    expected,
                    "{origin:?} {review:?} {partition:?}"
                );
            }
        }
    }
    // Observed needs a review and a dispute needs a note (given), so most of the 75 combinations
    // are valid records and were checked.
    assert!(checked >= 60, "{checked}");
}

#[test]
fn tuning_sees_training_and_validation_and_never_the_held_out_labels() {
    let rows = |test_skill: &str, test_risk: &str| {
        [
            line("t1", "f1", "alpha beta gamma delta one", "training", ""),
            line("v1", "f2", "epsilon zeta eta theta two", "validation", ""),
            line("x1", "f3", "iota kappa lambda mu three", "test", "")
                .replace("\"debugging\"", &format!("\"{test_skill}\""))
                .replace("\"medium\"", &format!("\"{test_risk}\"")),
            line("r1", "f4", "nu xi omicron pi four", "regression", ""),
        ]
        .join("\n")
    };
    let (a, b) = (
        ok(&rows("debugging", "medium")),
        ok(&rows("security", "critical")),
    );
    let view = |c: &Corpus| {
        let t = c.tuning();
        let ids = |v: &[&crate::Record]| v.iter().map(|r| (*r).clone()).collect::<Vec<_>>();
        (ids(&t.training), ids(&t.validation))
    };
    assert_eq!(view(&a), view(&b), "held-out labels reached tuning");
    let (training, validation) = view(&a);
    assert_eq!((training.len(), validation.len()), (1, 1));
}

#[test]
fn leaks_are_found_across_partitions_and_not_within_one() {
    let clean = [
        line(
            "a",
            "f1",
            "the build fails only on the ci server",
            "training",
            "",
        ),
        line(
            "b",
            "f2",
            "rename this function across the module",
            "test",
            "",
        ),
    ]
    .join("\n");
    assert_eq!(ok(&clean).leaks(), vec![]);

    let family = [
        line(
            "a",
            "same",
            "the build fails only on the ci server",
            "training",
            "",
        ),
        line(
            "b",
            "same",
            "rename this function across the module",
            "test",
            "",
        ),
    ]
    .join("\n");
    assert!(matches!(
        ok(&family).leaks()[..],
        [Leak::SharedFamily { .. }]
    ));

    // Case, accents and punctuation do not make a different text.
    let same = [
        line(
            "a",
            "f1",
            "O build falhou na integração contínua!",
            "training",
            "",
        ),
        line(
            "b",
            "f2",
            "o BUILD falhou na integracao continua",
            "test",
            "",
        ),
    ]
    .join("\n");
    assert!(matches!(ok(&same).leaks()[..], [Leak::SameText { .. }]));

    let near = [
        line(
            "a",
            "f1",
            "the checkout total is wrong when a coupon is applied",
            "training",
            "",
        ),
        line(
            "b",
            "f2",
            "the checkout total is wrong when a coupon is applied twice",
            "validation",
            "",
        ),
    ]
    .join("\n");
    assert!(
        matches!(ok(&near).leaks()[..], [Leak::NearDuplicate { percent, .. }] if percent >= 80)
    );

    // The same pair of texts in one partition is the author's business, not a leak.
    let within = [
        line(
            "a",
            "f1",
            "the checkout total is wrong when a coupon is applied",
            "training",
            "",
        ),
        line(
            "b",
            "f2",
            "the checkout total is wrong when a coupon is applied twice",
            "training",
            "",
        ),
    ]
    .join("\n");
    assert_eq!(ok(&within).leaks(), vec![]);

    let split = [
        line(
            "a",
            "f1",
            "the build fails only on the ci server",
            "training",
            r#", "pair": "b""#,
        ),
        line(
            "b",
            "f2",
            "rename this function across the module",
            "test",
            r#", "pair": "a""#,
        ),
    ]
    .join("\n");
    assert!(
        ok(&split)
            .leaks()
            .iter()
            .any(|l| matches!(l, Leak::SplitPair { .. }))
    );
}

#[test]
fn a_project_or_a_day_on_both_sides_is_counted_not_hidden() {
    let source = [
        line(
            "a",
            "f1",
            "first request text here",
            "training",
            r#", "project": "p1", "date": "2026-01-01""#,
        ),
        line(
            "b",
            "f2",
            "second request words there",
            "test",
            r#", "project": "p1", "date": "2026-02-02""#,
        ),
        line(
            "c",
            "f3",
            "third request items over",
            "test",
            r#", "project": "p2""#,
        ),
    ]
    .join("\n");
    let residual = ok(&source).residual_overlap();
    assert_eq!(residual.len(), 1);
    assert_eq!(
        (residual[0].kind, residual[0].values.clone()),
        ("project", vec!["p1".to_owned()])
    );
}

#[test]
fn the_split_depends_on_the_family_alone() {
    assert_eq!(
        assign("login bug", 100, 200),
        assign("LOGIN  bug", 100, 200)
    );
    // A variant that arrives later, with any id, lands with its family.
    let first = assign("checkout-total", 100, 200);
    for _ in 0..3 {
        assert_eq!(assign("checkout-total", 100, 200), first);
    }
    // Over many families the shares follow the ratios.
    let (mut train, mut valid, mut test) = (0, 0, 0);
    for i in 0..5000 {
        match assign(&format!("family-{i}"), 100, 200) {
            Partition::Training => train += 1,
            Partition::Validation => valid += 1,
            Partition::Test => test += 1,
            _ => unreachable!(),
        }
    }
    assert!((800..=1200).contains(&test), "{test}");
    assert!((400..=600).contains(&valid), "{valid}");
    assert!(train > 3200, "{train}");
}

#[test]
fn the_summary_counts_what_the_report_will_print() {
    let source = [
        line("a", "f1", "first request text here", "training", ""),
        line(
            "b",
            "f2",
            "second request words there",
            "test",
            r#", "note": "unsure""#,
        ),
    ]
    .join("\n");
    let s = ok(&source).summary();
    assert_eq!((s.total, s.families, s.independent), (2, 2, 0));
    assert_eq!(s.by_partition["training"], 1);
    assert_eq!(s.by_partition_lang["test/en"], 1);
    assert_eq!(s.disputed, vec!["b".to_owned()]);
}

proptest! {
    #[test]
    fn arbitrary_text_is_a_typed_answer_never_a_panic(text in "\\PC{0,400}") {
        let _ = Corpus::parse(&text);
        let _ = Corpus::parse(&format!("{{\"id\": \"{text}\"}}"));
    }
}

#[test]
fn a_record_placed_by_hand_against_the_family_split_is_listed_and_the_hand_placed_kinds_are_not() {
    use crate::{SPLIT_TEST_PER_MILLE, SPLIT_VALIDATION_PER_MILLE};
    let family = (0..)
        .map(|i| format!("fam-{i}"))
        .find(|f| {
            assign(f, SPLIT_VALIDATION_PER_MILLE, SPLIT_TEST_PER_MILLE) == Partition::Training
        })
        .unwrap();
    let right = line("a", &family, "first request text here", "training", "");
    let moved = line("b", &family, "second request words there", "test", "");
    let by_hand = line(
        "c",
        "other-fam",
        "third request items over",
        "adversarial",
        "",
    );
    assert_eq!(ok(&right).misassigned(), Vec::<&crate::Record>::new());
    let corpus = ok(&[right, moved, by_hand].join("\n"));
    let ids: Vec<&str> = corpus.misassigned().iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["b"]);
}
