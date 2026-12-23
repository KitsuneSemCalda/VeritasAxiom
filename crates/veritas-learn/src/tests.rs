use crate::{Dataset, Example, Fact, LearnError, MAX_EXAMPLES, MAX_LABEL_CHARS};

fn fact(text: &str) -> Fact {
    Fact::parse(text).unwrap()
}

fn example(id: &str, atom: &str) -> Example {
    Example::new(id, atom, "operator").unwrap()
}

fn dataset() -> Dataset {
    Dataset::new(
        vec![fact("parent(a, b)"), fact("parent(b, c)")],
        vec![example("p1", "grandparent(a, c)")],
        vec![example("n1", "grandparent(a, b)")],
    )
    .unwrap()
}

#[test]
fn a_fact_has_one_canonical_spelling() {
    assert_eq!(fact("parent( a ,b ).").as_str(), "parent(a, b)");
    assert_eq!(fact("parent(a, b)"), fact("parent(a,b)."));
    assert_eq!(fact("n(-3, \"x y\")").as_str(), "n(-3, \"x y\")");
    assert_eq!(fact("flag").as_str(), "flag");
    assert_eq!(fact("p(a)").pred(), "p");
}

#[test]
fn a_string_with_a_newline_or_quote_survives_being_written_out() {
    let f = fact("note(\"line one\\nline \\\"two\\\" \\\\ end\")");
    assert_eq!(Fact::parse(f.as_str()).unwrap(), f);
    assert!(!f.as_str().contains('\n'));
}

#[test]
fn only_one_ground_atom_is_a_fact() {
    for bad in [
        "parent(X, b)",
        "parent(a, _)",
        "p(1). q(X) :- r(X)",
        "p(a). q(b)",
        "q(X) :- r(X).",
        "p(a) :- q(a)",
        "not p(a)",
        "",
        "   ",
        "p(",
        "p(a)) ",
    ] {
        assert!(
            matches!(Fact::parse(bad), Err(LearnError::BadFact { .. })),
            "{bad:?} was accepted"
        );
    }
}

#[test]
fn a_string_the_canonical_form_cannot_spell_is_refused() {
    // The parser reads a raw tab inside quotes, but the canonical encoding is tab-separated.
    assert!(matches!(
        Fact::parse("p(\"a\tb\")"),
        Err(LearnError::BadFact { .. })
    ));
    assert!(matches!(
        Fact::parse("p(\"a\rb\")"),
        Err(LearnError::BadFact { .. })
    ));
}

#[test]
fn a_fact_over_its_limit_is_refused_by_name() {
    let long = format!("p(\"{}\")", "x".repeat(600));
    assert!(matches!(
        Fact::parse(&long),
        Err(LearnError::TooLarge { .. })
    ));
}

#[test]
fn labels_refuse_what_would_break_the_encoding() {
    for bad in [
        String::new(),
        "  ".into(),
        "a\tb".into(),
        "a\nb".into(),
        "x".repeat(MAX_LABEL_CHARS + 1),
    ] {
        assert!(
            matches!(
                Example::new(&bad, "p(a)", "operator"),
                Err(LearnError::BadLabel { what: "id", .. })
            ),
            "id {bad:?}"
        );
        assert!(
            matches!(
                Example::new("e1", "p(a)", &bad),
                Err(LearnError::BadLabel { what: "source", .. })
            ),
            "source {bad:?}"
        );
    }
    assert!(Example::new(&"x".repeat(MAX_LABEL_CHARS), "p(a)", "operator").is_ok());
}

#[test]
fn the_same_content_in_any_order_has_the_same_version() {
    let one = Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(a, b)"),
        ],
        vec![example("p1", "g(a, c)"), example("p2", "g(a, d)")],
        vec![example("n1", "g(a, b)")],
    )
    .unwrap();
    let other = Dataset::new(
        vec![fact("parent(b, c)"), fact("parent(a, b)")],
        vec![example("p2", "g(a, d)"), example("p1", "g(a, c)")],
        vec![example("n1", "g(a, b)")],
    )
    .unwrap();
    assert_eq!(one, other);
    assert_eq!(one.version(), other.version());
    assert_eq!(one.version().as_str().len(), 64);
    assert_eq!(one.background().len(), 2, "a repeated fact counts once");
}

#[test]
fn any_change_to_the_content_changes_the_version() {
    let base = dataset().version();
    let changed = [
        // a background fact
        Dataset::new(
            vec![fact("parent(a, b)"), fact("parent(b, d)")],
            vec![example("p1", "grandparent(a, c)")],
            vec![example("n1", "grandparent(a, b)")],
        ),
        // an extra background fact
        Dataset::new(
            vec![
                fact("parent(a, b)"),
                fact("parent(b, c)"),
                fact("parent(c, d)"),
            ],
            vec![example("p1", "grandparent(a, c)")],
            vec![example("n1", "grandparent(a, b)")],
        ),
        // an example's atom
        Dataset::new(
            vec![fact("parent(a, b)"), fact("parent(b, c)")],
            vec![example("p1", "grandparent(a, d)")],
            vec![example("n1", "grandparent(a, b)")],
        ),
        // an example's id
        Dataset::new(
            vec![fact("parent(a, b)"), fact("parent(b, c)")],
            vec![example("p9", "grandparent(a, c)")],
            vec![example("n1", "grandparent(a, b)")],
        ),
        // an example's source
        Dataset::new(
            vec![fact("parent(a, b)"), fact("parent(b, c)")],
            vec![Example::new("p1", "grandparent(a, c)", "someone else").unwrap()],
            vec![example("n1", "grandparent(a, b)")],
        ),
        // the polarity: the same atoms, swapped sides
        Dataset::new(
            vec![fact("parent(a, b)"), fact("parent(b, c)")],
            vec![example("p1", "grandparent(a, b)")],
            vec![example("n1", "grandparent(a, c)")],
        ),
    ];
    for (i, result) in changed.into_iter().enumerate() {
        assert_ne!(
            result.unwrap().version(),
            base,
            "change {i} kept the version"
        );
    }
}

#[test]
fn fields_cannot_be_moved_across_a_separator() {
    // Without a separator these two would encode the same.
    let a = Dataset::new(
        vec![],
        vec![Example::new("a b", "p(x)", "c").unwrap()],
        vec![],
    )
    .unwrap();
    let b = Dataset::new(
        vec![],
        vec![Example::new("a", "p(x)", "b c").unwrap()],
        vec![],
    )
    .unwrap();
    assert_ne!(a.version(), b.version());
}

#[test]
fn an_id_is_unique_across_both_polarities() {
    let duplicate = Dataset::new(
        vec![],
        vec![example("e1", "p(a)")],
        vec![example("e1", "p(b)")],
    );
    assert_eq!(duplicate, Err(LearnError::DuplicateId("e1".into())));
    let twice = Dataset::new(
        vec![],
        vec![example("e1", "p(a)"), example("e1", "p(b)")],
        vec![],
    );
    assert_eq!(twice, Err(LearnError::DuplicateId("e1".into())));
}

#[test]
fn one_atom_cannot_be_both_positive_and_negative() {
    let clash = Dataset::new(
        vec![],
        vec![example("p1", "p(a, b)")],
        vec![example("n1", "p( a,b ).")],
    );
    assert_eq!(clash, Err(LearnError::Contradiction("p(a, b)".into())));
}

#[test]
fn a_dataset_over_its_limits_is_refused_not_truncated() {
    let many: Vec<Example> = (0..=MAX_EXAMPLES)
        .map(|i| example(&format!("e{i}"), &format!("p({i})")))
        .collect();
    assert!(matches!(
        Dataset::new(vec![], many, vec![]),
        Err(LearnError::TooLarge { .. })
    ));
    let json = format!(
        "{{\"background\": [], \"pad\": \"{}\"}}",
        "x".repeat(5 << 20)
    );
    assert!(matches!(
        Dataset::from_json(&json),
        Err(LearnError::TooLarge { .. })
    ));
}

#[test]
fn json_reads_the_same_dataset_as_the_constructor() {
    let json = r#"{
        "background": ["parent(a, b).", "parent(b, c)"],
        "positives": [{"id": "p1", "atom": "grandparent(a, c)", "source": "operator"}],
        "negatives": [{"id": "n1", "atom": "grandparent(a, b)", "source": "operator"}]
    }"#;
    assert_eq!(Dataset::from_json(json).unwrap(), dataset());
    assert_eq!(
        Dataset::from_json("{}").unwrap().version(),
        Dataset::new(vec![], vec![], vec![]).unwrap().version()
    );
}

#[test]
fn json_refuses_what_the_format_does_not_define() {
    for bad in [
        "not json",
        r#"{"background": "parent(a, b)"}"#,
        r#"{"extra": []}"#,
        r#"{"positives": [{"id": "p1", "atom": "p(a)"}]}"#,
        r#"{"positives": [{"id": "p1", "atom": "p(a)", "source": "s", "weight": 3}]}"#,
        // rule syntax in a fact position is data, never a clause
        r#"{"background": ["p(1). q(X) :- r(X)"]}"#,
        r#"{"positives": [{"id": "p1", "atom": "q(X) :- r(X).", "source": "s"}]}"#,
        // a control character in a label
        "{\"positives\": [{\"id\": \"p\\t1\", \"atom\": \"p(a)\", \"source\": \"s\"}]}",
    ] {
        assert!(Dataset::from_json(bad).is_err(), "{bad} was accepted");
    }
}
