//! Every size limit at its edge: the largest value is accepted, one more is refused by name, and
//! nothing is truncated or turned into an empty answer on the way. The limits are the library's
//! own constants, so a test that follows them moves with them.

use veritas_infer::Limits;

use crate::{
    Bias, CANDIDATES_CEILING, Clause, Dataset, EVALUATIONS_CEILING, Example, Fact, LearnError,
    MAX_ARITY, MAX_BACKGROUND, MAX_BODY_LITERALS, MAX_BODY_PREDICATES, MAX_CLAUSE_BYTES,
    MAX_CLAUSES, MAX_EXAMPLES, MAX_FACT_BYTES, MAX_JSON_BYTES, MAX_LABEL_CHARS, MAX_VARS,
    SearchLimits, evaluate, learn,
};

fn too_large<T: std::fmt::Debug>(result: Result<T, LearnError>) -> bool {
    matches!(result, Err(LearnError::TooLarge { .. }))
}

fn facts(n: usize) -> Vec<Fact> {
    (0..n)
        .map(|i| Fact::parse(&format!("p({i})")).unwrap())
        .collect()
}

fn examples(n: usize, prefix: &str, pred: &str) -> Vec<Example> {
    (0..n)
        .map(|i| Example::new(&format!("{prefix}{i}"), &format!("{pred}({i})"), "t").unwrap())
        .collect()
}

#[test]
fn the_background_and_each_kind_of_example_are_accepted_at_their_limit_and_refused_above_it() {
    assert!(Dataset::new(facts(MAX_BACKGROUND), vec![], vec![]).is_ok());
    assert!(too_large(Dataset::new(
        facts(MAX_BACKGROUND + 1),
        vec![],
        vec![]
    )));
    assert!(Dataset::new(vec![], examples(MAX_EXAMPLES, "p", "t"), vec![]).is_ok());
    assert!(too_large(Dataset::new(
        vec![],
        examples(MAX_EXAMPLES + 1, "p", "t"),
        vec![]
    )));
    assert!(Dataset::new(vec![], vec![], examples(MAX_EXAMPLES, "n", "t")).is_ok());
    assert!(too_large(Dataset::new(
        vec![],
        vec![],
        examples(MAX_EXAMPLES + 1, "n", "t")
    )));
    // Both polarities at their limit together: each limit is its own.
    assert!(
        Dataset::new(
            vec![],
            examples(MAX_EXAMPLES, "p", "t"),
            examples(MAX_EXAMPLES, "n", "u")
        )
        .is_ok()
    );
}

/// A fact whose canonical text is exactly `bytes` long.
fn fact_of(bytes: usize) -> String {
    let frame = "p(\"\")".len();
    format!("p(\"{}\")", "x".repeat(bytes - frame))
}

#[test]
fn a_fact_and_a_clause_and_a_label_are_accepted_at_their_byte_limits() {
    assert!(Fact::parse(&fact_of(MAX_FACT_BYTES)).is_ok());
    assert!(too_large(Fact::parse(&fact_of(MAX_FACT_BYTES + 1))));

    let clause = |bytes: usize| {
        let head = "t(X) :- p(X, \"";
        let tail = "\").";
        format!(
            "{head}{}{tail}",
            "x".repeat(bytes - head.len() - tail.len())
        )
    };
    assert!(Clause::parse(&clause(MAX_CLAUSE_BYTES)).is_ok());
    assert!(too_large(Clause::parse(&clause(MAX_CLAUSE_BYTES + 1))));

    let label = |n: usize| "l".repeat(n);
    assert!(Example::new(&label(MAX_LABEL_CHARS), "t(a)", "s").is_ok());
    assert!(Example::new(&label(MAX_LABEL_CHARS + 1), "t(a)", "s").is_err());
    assert!(Example::new("e", "t(a)", &label(MAX_LABEL_CHARS)).is_ok());
    assert!(Example::new("e", "t(a)", &label(MAX_LABEL_CHARS + 1)).is_err());
}

#[test]
fn a_hypothesis_is_measured_at_its_size_limit_and_refused_above_it() {
    let data = Dataset::new(facts(3), examples(1, "p", "t"), vec![]).unwrap();
    let one = Clause::parse("t(X) :- p(X).").unwrap();
    let limits = Limits::default();
    assert!(evaluate(&data, &vec![one.clone(); MAX_CLAUSES], limits).is_ok());
    assert!(too_large(evaluate(
        &data,
        &vec![one; MAX_CLAUSES + 1],
        limits
    )));
}

#[test]
fn the_json_form_is_read_at_its_byte_limit_and_refused_above_it() {
    // An unknown field is refused, so the padding is white space after a complete object.
    let object = "{\"background\": []}";
    let pad = |bytes: usize| format!("{object}{}", " ".repeat(bytes - object.len()));
    // Exactly at the limit it is read as the empty dataset it is.
    assert!(Dataset::from_json(&pad(MAX_JSON_BYTES)).is_ok());
    assert!(too_large(Dataset::from_json(&pad(MAX_JSON_BYTES + 1))));
}

#[test]
fn deeply_nested_json_is_a_typed_refusal_not_a_stack_overflow() {
    // Far below the byte limit and far above any depth the parser accepts.
    let depth = 200_000;
    let json = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    assert!(matches!(
        Dataset::from_json(&json),
        Err(LearnError::Json(_))
    ));
    let object = format!(
        "{{\"background\": {}{}}}",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    assert!(matches!(
        Dataset::from_json(&object),
        Err(LearnError::Json(_))
    ));
}

fn bias_of(preds: usize, arity: usize) -> Bias {
    let names: Vec<String> = (0..preds).map(|i| format!("q{i}")).collect();
    let body: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), arity)).collect();
    let mut bias = Bias::new(("t", 1), &body);
    bias.holdout_one_in = 0;
    bias
}

fn tiny() -> Dataset {
    tiny_of(1)
}

/// One background fact `q0` of the given arity and one positive example.
fn tiny_of(arity: usize) -> Dataset {
    Dataset::new(
        vec![Fact::parse(&format!("q0({})", vec!["a"; arity].join(", "))).unwrap()],
        vec![Example::new("p1", "t(a)", "s").unwrap()],
        vec![],
    )
    .unwrap()
}

#[test]
fn the_bias_is_accepted_at_each_of_its_limits_and_refused_one_past() {
    let quick = SearchLimits {
        max_candidates: 200,
        max_evaluations: 20,
        ..SearchLimits::default()
    };
    let learns = |bias: &Bias| learn(&tiny(), bias, &quick);
    assert!(learns(&bias_of(MAX_BODY_PREDICATES, 1)).is_ok());
    assert!(matches!(
        learns(&bias_of(MAX_BODY_PREDICATES + 1, 1)),
        Err(LearnError::Bias(_))
    ));
    let wide = |arity: usize| learn(&tiny_of(arity), &bias_of(1, arity), &quick);
    assert!(wide(MAX_ARITY).is_ok());
    assert!(matches!(wide(MAX_ARITY + 1), Err(LearnError::Bias(_))));
    let mut widest = bias_of(2, 1);
    (widest.max_body, widest.max_vars) = (MAX_BODY_LITERALS, MAX_VARS);
    assert!(learns(&widest).is_ok());
    let mut narrowest = bias_of(2, 1);
    (narrowest.max_body, narrowest.max_vars) = (1, 1);
    assert!(learns(&narrowest).is_ok());
}

#[test]
fn the_search_limits_are_accepted_at_their_ceilings_and_refused_above_them() {
    let at = |candidates: usize, evaluations: usize| {
        learn(
            &tiny(),
            &bias_of(2, 1),
            &SearchLimits {
                max_candidates: candidates,
                max_evaluations: evaluations,
                ..SearchLimits::default()
            },
        )
    };
    assert!(at(CANDIDATES_CEILING, EVALUATIONS_CEILING).is_ok());
    assert!(too_large(at(CANDIDATES_CEILING + 1, 1)));
    assert!(too_large(at(1, EVALUATIONS_CEILING + 1)));
    assert!(too_large(at(usize::MAX, usize::MAX)));
}

#[test]
fn a_label_or_atom_made_of_hostile_characters_is_refused_or_survives_exactly() {
    for text in [
        "p(\"\u{0}\")",
        "p(\"\u{202e}\")",
        "p(\"\\u{0}\")",
        "p(a)\u{0}",
        "p(a) q(b)",
        "p(",
        "",
        "\u{feff}p(a)",
    ] {
        match Fact::parse(text) {
            Err(_) => {}
            // What is accepted writes out as one atom that reads back the same.
            Ok(fact) => assert_eq!(Fact::parse(fact.as_str()).unwrap(), fact, "{text:?}"),
        }
    }
    // An arity far beyond what a bias allows is still one fact, and the search refuses it by name
    // instead of reading the rule that cannot match as "covers nothing".
    let wide = format!("q0({})", vec!["a"; 100].join(", "));
    let data = Dataset::new(
        vec![Fact::parse(&wide).unwrap()],
        vec![Example::new("p1", "t(a)", "s").unwrap()],
        vec![],
    )
    .unwrap();
    assert!(matches!(
        learn(&data, &bias_of(1, 1), &SearchLimits::default()),
        Err(LearnError::Arity { .. })
    ));
}
