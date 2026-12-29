use std::collections::BTreeSet;

use proptest::prelude::*;
use sha2::Digest as _;
use veritas_infer::Limits;

use crate::search::{generate, split};
use crate::{Bias, Clause, Dataset, Example, Fact, LearnError, SearchLimits, evaluate, learn};

fn fact(text: &str) -> Fact {
    Fact::parse(text).unwrap()
}

fn example(id: &str, atom: &str) -> Example {
    Example::new(id, atom, "test").unwrap()
}

fn family_dataset(extra_negatives: &[&str]) -> Dataset {
    let mut negatives = vec![
        example("n1", "grandparent(a, b)"),
        example("n2", "grandparent(a, d)"),
        example("n3", "grandparent(c, a)"),
    ];
    for (i, atom) in extra_negatives.iter().enumerate() {
        negatives.push(example(&format!("x{i}"), atom));
    }
    Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(c, d)"),
        ],
        vec![
            example("p1", "grandparent(a, c)"),
            example("p2", "grandparent(b, d)"),
        ],
        negatives,
    )
    .unwrap()
}

fn no_holdout(mut bias: Bias) -> Bias {
    bias.holdout_one_in = 0;
    bias
}

fn grandparent_bias() -> Bias {
    no_holdout(Bias::new(("grandparent", 2), &[("parent", 2)]))
}

#[test]
fn it_learns_grandparent_from_parent_exactly() {
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let rules: Vec<&str> = report
        .hypothesis
        .iter()
        .map(|l| l.clause.as_str())
        .collect();
    assert_eq!(
        rules,
        ["grandparent(V0, V1) :- parent(V0, V2), parent(V2, V1)."]
    );
    assert_eq!(
        (report.train.true_positives, report.train.false_negatives),
        (2, 0)
    );
    assert_eq!(
        (report.train.false_positives, report.train.true_negatives),
        (0, 3)
    );
    assert_eq!(report.holdout_examples, (0, 0));
    assert!(!report.search.exhausted, "{:?}", report.search);
    assert_eq!(report.hypothesis[0].positives, 2);
    assert_eq!(report.hypothesis[0].negatives, 0);
}

#[test]
fn the_same_inputs_give_an_identical_report_and_id() {
    let data = family_dataset(&[]);
    let a = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    let b = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    assert_eq!(a, b);
    assert_eq!(a.canonical(), b.canonical());
    assert_eq!(a.id(), b.id());
    assert_eq!(a.id().len(), 64);

    // The order of the body predicates is not part of the bias.
    let mut one = grandparent_bias();
    one.body = Bias::new(("grandparent", 2), &[("parent", 2), ("zzz", 1)]).body;
    let mut other = one.clone();
    other.body.reverse();
    let (x, y) = (
        learn(&data, &one, &SearchLimits::default()).unwrap(),
        learn(&data, &other, &SearchLimits::default()).unwrap(),
    );
    assert_eq!(x.id(), y.id());

    // Any change of input moves the id.
    let more = family_dataset(&["grandparent(d, a)"]);
    let c = learn(&more, &grandparent_bias(), &SearchLimits::default()).unwrap();
    assert_ne!(a.id(), c.id());
    let mut stricter = grandparent_bias();
    stricter.min_support = 1;
    assert_ne!(
        a.id(),
        learn(&data, &stricter, &SearchLimits::default())
            .unwrap()
            .id()
    );
}

#[test]
fn running_out_of_candidates_or_evaluations_says_so() {
    let data = family_dataset(&[]);
    let total = generate(&grandparent_bias().checked().unwrap(), 1_000_000)
        .0
        .len();
    assert!(total > 10);

    let few = SearchLimits {
        max_candidates: 3,
        ..SearchLimits::default()
    };
    let report = learn(&data, &grandparent_bias(), &few).unwrap();
    assert!(report.search.exhausted);
    assert_eq!(report.search.generated, 3);

    let few = SearchLimits {
        max_evaluations: 2,
        ..SearchLimits::default()
    };
    let report = learn(&data, &grandparent_bias(), &few).unwrap();
    assert!(report.search.exhausted);
    assert_eq!(report.search.evaluated, 2);

    // Exactly enough is not exhausted.
    let exact = SearchLimits {
        max_candidates: total,
        ..SearchLimits::default()
    };
    assert!(
        !learn(&data, &grandparent_bias(), &exact)
            .unwrap()
            .search
            .exhausted
    );
    let one_short = SearchLimits {
        max_candidates: total - 1,
        ..SearchLimits::default()
    };
    assert!(
        learn(&data, &grandparent_bias(), &one_short)
            .unwrap()
            .search
            .exhausted
    );
}

#[test]
fn a_solve_that_runs_out_of_steps_is_not_read_as_a_rule_that_fails() {
    let tight = SearchLimits {
        solve: Limits { max_steps: 1 },
        ..SearchLimits::default()
    };
    match learn(&family_dataset(&[]), &grandparent_bias(), &tight) {
        Ok(report) => {
            assert!(report.search.exhausted);
            assert!(report.search.skipped > 0);
        }
        Err(LearnError::Infer(_)) => {}
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_bias_that_cannot_be_trusted_is_refused() {
    let data = family_dataset(&[]);
    let base = grandparent_bias;
    let mut cases: Vec<(&str, Bias)> = Vec::new();
    let mut add = |name, change: &dyn Fn(&mut Bias)| {
        let mut b = base();
        change(&mut b);
        cases.push((name, b));
    };
    add("no body", &|b| b.body.clear());
    add("name with a space", &|b| b.body[0].pred = "par ent".into());
    add("name with a paren", &|b| b.body[0].pred = "p(a).q".into());
    add("uppercase name", &|b| b.body[0].pred = "Parent".into());
    add("the word not", &|b| b.body[0].pred = "not".into());
    add("arity 0", &|b| b.body[0].arity = 0);
    add("arity 5", &|b| b.body[0].arity = 5);
    add("target in the body", &|b| {
        b.body[0].pred = "grandparent".into()
    });
    add("max_body 0", &|b| b.max_body = 0);
    add("max_body 5", &|b| b.max_body = 5);
    add("max_vars below arity", &|b| b.max_vars = 1);
    add("max_vars 7", &|b| b.max_vars = 7);
    add("min_support 0", &|b| b.min_support = 0);
    add("holdout everything", &|b| b.holdout_one_in = 1);
    for (name, bias) in cases {
        assert!(
            matches!(
                learn(&data, &bias, &SearchLimits::default()),
                Err(LearnError::Bias(_))
            ),
            "{name}"
        );
    }
    let ceiling = SearchLimits {
        max_candidates: usize::MAX,
        ..SearchLimits::default()
    };
    assert!(matches!(
        learn(&data, &base(), &ceiling),
        Err(LearnError::TooLarge { .. })
    ));
}

#[test]
fn a_target_the_constitution_defines_is_refused() {
    // The guard that keeps a learned rule from extending `action/2`, `input/2` or a matrix table.
    let data = Dataset::new(
        vec![fact("signal(a, b)")],
        vec![example("p1", "action(a, b)"), example("p2", "action(c, d)")],
        vec![],
    )
    .unwrap();
    let mut bias = no_holdout(Bias::new(("action", 2), &[("signal", 2)]));
    assert!(learn(&data, &bias, &SearchLimits::default()).is_ok());
    bias.reserved.insert("action".to_owned());
    assert_eq!(
        learn(&data, &bias, &SearchLimits::default()),
        Err(LearnError::TargetReserved("action".into()))
    );
}

#[test]
fn the_target_cannot_already_be_defined_or_mixed_with_other_predicates() {
    let defined = Dataset::new(
        vec![fact("parent(a, b)"), fact("grandparent(x, y)")],
        vec![example("p1", "grandparent(a, c)")],
        vec![],
    )
    .unwrap();
    assert_eq!(
        learn(&defined, &grandparent_bias(), &SearchLimits::default()),
        Err(LearnError::TargetDefined("grandparent".into()))
    );
    let other = Dataset::new(
        vec![fact("parent(a, b)")],
        vec![example("p1", "uncle(a, c)")],
        vec![],
    )
    .unwrap();
    assert_eq!(
        learn(&other, &grandparent_bias(), &SearchLimits::default()),
        Err(LearnError::ExampleNotTarget("uncle(a, c)".into()))
    );
    let arity = Bias::new(("grandparent", 2), &[("parent", 1)]);
    assert!(matches!(
        learn(&family_dataset(&[]), &arity, &SearchLimits::default()),
        Err(LearnError::Arity { .. })
    ));
}

#[test]
fn a_rule_that_fits_one_example_is_not_accepted() {
    let data = Dataset::new(
        vec![fact("parent(a, b)"), fact("parent(b, c)")],
        vec![example("p1", "grandparent(a, c)")],
        vec![example("n1", "grandparent(a, b)")],
    )
    .unwrap();
    let report = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    assert!(report.hypothesis.is_empty(), "{:?}", report.hypothesis);
    assert_eq!(report.train.false_negatives, 1);

    let mut one = grandparent_bias();
    one.min_support = 1;
    let report = learn(&data, &one, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis.len(), 1);
}

#[test]
fn noise_is_only_tolerated_when_the_bias_says_so_and_the_report_shows_it() {
    // One mislabeled negative: the true rule derives it.
    // A cycle looks the same from every node, so no rule can tell grandparent(a, c) from
    // grandparent(c, e): the wrong label cannot be separated by a more specific rule.
    let data = Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(c, d)"),
            fact("parent(d, e)"),
            fact("parent(e, a)"),
        ],
        vec![
            example("p1", "grandparent(a, c)"),
            example("p2", "grandparent(b, d)"),
        ],
        vec![
            example("n1", "grandparent(a, b)"),
            // Wrongly labeled negative: it does follow from the facts.
            example("n2", "grandparent(c, e)"),
        ],
    )
    .unwrap();
    let strict = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    assert!(strict.hypothesis.is_empty());
    let mut tolerant = grandparent_bias();
    tolerant.max_false_positives = 1;
    let report = learn(&data, &tolerant, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis.len(), 1);
    assert_eq!(report.hypothesis[0].negatives, 1);
    assert_eq!(report.train.false_positives, 1);
}

#[test]
fn negation_is_used_only_when_allowed() {
    let data = Dataset::new(
        vec![
            fact("person(a)"),
            fact("person(b)"),
            fact("person(c)"),
            fact("person(d)"),
            fact("married(b)"),
            fact("married(d)"),
        ],
        vec![example("p1", "single(a)"), example("p2", "single(c)")],
        vec![example("n1", "single(b)"), example("n2", "single(d)")],
    )
    .unwrap();
    let mut bias = no_holdout(Bias::new(("single", 1), &[("person", 1), ("married", 1)]));
    let without = learn(&data, &bias, &SearchLimits::default()).unwrap();
    assert!(without.hypothesis.is_empty(), "{:?}", without.hypothesis);
    assert!(without.search.generated > 0);
    bias.negation = true;
    let with = learn(&data, &bias, &SearchLimits::default()).unwrap();
    let rules: Vec<&str> = with.hypothesis.iter().map(|l| l.clause.as_str()).collect();
    assert_eq!(rules, ["single(V0) :- person(V0), not married(V0)."]);
    assert_eq!(with.train.true_positives, 2);
    assert_eq!(with.train.false_positives, 0);
}

#[test]
fn the_holdout_is_chosen_by_id_alone_and_never_seen_by_the_search() {
    let positives = |tag: &str| -> Vec<Example> {
        (0..12)
            .map(|i| example(&format!("p{i:02}"), &format!("grandparent(n{i}, {tag}{i})")))
            .collect()
    };
    let background: Vec<Fact> = (0..12)
        .flat_map(|i| {
            [
                fact(&format!("parent(n{i}, m{i})")),
                fact(&format!("parent(m{i}, o{i})")),
            ]
        })
        .collect();
    let build = |tag: &str| Dataset::new(background.clone(), positives(tag), vec![]).unwrap();
    let (a, b) = (build("o"), build("zz"));
    let held = |d: &Dataset| -> BTreeSet<String> {
        split(d, 5)
            .unwrap()
            .1
            .positives()
            .iter()
            .map(|e| e.id().as_str().to_owned())
            .collect()
    };
    // Same ids, different atoms: the same examples are held out.
    assert_eq!(held(&a), held(&b));
    assert!(!held(&a).is_empty() && held(&a).len() < 12);
    let (train, hold) = split(&a, 5).unwrap();
    assert_eq!(train.positives().len() + hold.positives().len(), 12);

    // `a` has a rule that explains everything; in `b` the held-out examples are unexplainable.
    let mut bias = Bias::new(("grandparent", 2), &[("parent", 2)]);
    bias.max_body = 2;
    let report_a = learn(&a, &bias, &SearchLimits::default()).unwrap();
    let report_b = learn(&b, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(report_a.holdout.true_positives, report_a.holdout_examples.0);
    // Positives of `b` were never derivable at all; the search found nothing, and said so by
    // counts rather than by pretending.
    assert!(report_b.hypothesis.is_empty());
    assert_eq!(report_b.train.false_negatives, report_b.train_examples.0);

    // Changing only the held-out examples changes nothing the search chose.
    let mut changed: Vec<Example> = Vec::new();
    for e in a.positives() {
        if held(&a).contains(e.id().as_str()) {
            changed.push(example(e.id().as_str(), "grandparent(q, q)"));
        } else {
            changed.push(e.clone());
        }
    }
    let altered = Dataset::new(background.clone(), changed, vec![]).unwrap();
    let report_c = learn(&altered, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(report_a.hypothesis, report_c.hypothesis);
    assert_ne!(report_a.holdout, report_c.holdout);
}

#[test]
fn candidates_are_few_canonical_and_in_a_fixed_order() {
    let bias = |negation, max_body| {
        let mut b = Bias::new(("t", 2), &[("p", 2)]);
        b.negation = negation;
        b.max_body = max_body;
        b.checked().unwrap()
    };
    // One literal that must bind both head variables: p(V0, V1) or p(V1, V0).
    let (one, cut) = generate(&bias(false, 1), 100);
    assert_eq!(one, ["t(V0, V1) :- p(V0, V1).", "t(V0, V1) :- p(V1, V0)."]);
    assert!(!cut);
    // A negated literal alone never binds the head, so it is never generated.
    assert_eq!(generate(&bias(true, 1), 100).0, one);

    let (many, _) = generate(&bias(true, 3), 100_000);
    assert_eq!(many, generate(&bias(true, 3), 100_000).0);
    let unique: BTreeSet<&String> = many.iter().collect();
    assert_eq!(unique.len(), many.len(), "a candidate was generated twice");
    // Shorter bodies first.
    let lengths: Vec<usize> = many.iter().map(|t| t.matches('(').count()).collect();
    assert!(lengths.windows(2).all(|w| w[0] <= w[1]), "{lengths:?}");
    // Everything generated is accepted by the evaluator's parser.
    for text in &many {
        assert!(Clause::parse(text).is_ok(), "{text}");
    }
    assert!(many.iter().any(|t| t.contains("not p(")));
}

/// Connectivity by a different method from the generator's: components of variables, merged by
/// every literal, with the head's variables as the first one.
fn connected(text: &str) -> bool {
    let rule = Clause::parse(text).unwrap().rule().clone();
    let names = |atom: &veritas_infer::Atom| -> Vec<String> {
        atom.args
            .iter()
            .filter_map(|t| match t {
                veritas_infer::Term::Var(v) => Some(v.clone()),
                veritas_infer::Term::Const(_) => None,
            })
            .collect()
    };
    let mut groups: Vec<BTreeSet<String>> = vec![names(&rule.head).into_iter().collect()];
    for literal in &rule.body {
        let vars: BTreeSet<String> = names(&literal.atom).into_iter().collect();
        let (touching, rest): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| !g.is_disjoint(&vars));
        groups = rest;
        groups.push(touching.into_iter().flatten().chain(vars).collect());
    }
    groups.len() == 1
}

#[test]
fn linking_leaves_out_exactly_the_candidates_that_share_no_variable() {
    let make = |linked| {
        let mut b = Bias::new(("t", 2), &[("p", 2), ("q", 2)]);
        b.max_body = 2;
        b.max_vars = 4;
        b.linked = linked;
        b.checked().unwrap()
    };
    let (with, _) = generate(&make(true), 1_000_000);
    let (without, _) = generate(&make(false), 1_000_000);
    let kept: BTreeSet<&String> = with.iter().collect();
    let all: BTreeSet<&String> = without.iter().collect();
    assert!(kept.is_subset(&all));
    assert!(
        with.len() < without.len(),
        "{} {}",
        with.len(),
        without.len()
    );
    for text in &with {
        assert!(connected(text), "linked search generated {text}");
    }
    for text in all.difference(&kept) {
        assert!(!connected(text), "linking dropped {text}");
    }
    // A clause the unlinked space has and linking drops: a side condition on unrelated variables.
    assert!(without.contains(&"t(V0, V1) :- p(V0, V1), q(V2, V3).".to_owned()));
    assert!(!with.contains(&"t(V0, V1) :- p(V0, V1), q(V2, V3).".to_owned()));
    // Linking is part of the bias, so it is part of the report's identity.
    let data = family_dataset(&[]);
    let mut off = grandparent_bias();
    off.linked = false;
    assert_ne!(
        learn(&data, &grandparent_bias(), &SearchLimits::default())
            .unwrap()
            .id(),
        learn(&data, &off, &SearchLimits::default()).unwrap().id()
    );
}

/// The clause as (head arity, literals as (predicate, negated, variable numbers)), numbering
/// variables by their `V<n>` names.
fn shape(text: &str) -> (usize, Vec<(String, bool, Vec<usize>)>) {
    let rule = Clause::parse(text).unwrap().rule().clone();
    let number = |atom: &veritas_infer::Atom| -> Vec<usize> {
        atom.args
            .iter()
            .map(|t| match t {
                veritas_infer::Term::Var(v) => v[1..].parse().unwrap(),
                veritas_infer::Term::Const(_) => panic!("a constant in {text}"),
            })
            .collect()
    };
    let literals = rule
        .body
        .iter()
        .map(|l| (l.atom.pred.clone(), l.negated, number(&l.atom)))
        .collect();
    (rule.head.args.len(), literals)
}

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut all = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            all.push(tail);
        }
    }
    all
}

/// The same for every clause that differs only by the order of its literals and the names of its
/// non-head variables: the smallest sorted literal list over every renaming.
fn canonical_key(text: &str, max_vars: usize) -> Vec<(String, bool, Vec<usize>)> {
    let (head, literals) = shape(text);
    let others: Vec<usize> = (head..max_vars).collect();
    permutations(&others)
        .into_iter()
        .map(|perm| {
            let rename = |v: usize| if v < head { v } else { perm[v - head] };
            let mut renamed: Vec<_> = literals
                .iter()
                .map(|(p, n, args)| (p.clone(), *n, args.iter().map(|&v| rename(v)).collect()))
                .collect();
            renamed.sort();
            renamed
        })
        .min()
        .unwrap()
}

#[test]
fn a_candidate_is_written_in_an_order_that_is_cheap_to_join() {
    let mut bias = Bias::new(("t", 2), &[("p", 2), ("q", 1)]);
    bias.max_body = 3;
    bias.negation = true;
    let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
    assert!(all.len() > 100);
    for text in &all {
        let (head, literals) = shape(text);
        let mut bound: BTreeSet<usize> = BTreeSet::new();
        let mut negated_seen = false;
        for (i, (_, negated, args)) in literals.iter().enumerate() {
            if *negated {
                negated_seen = true;
                assert!(
                    args.iter().all(|v| bound.contains(v)),
                    "unbound negation in {text}"
                );
                continue;
            }
            assert!(
                !negated_seen,
                "a positive literal after a negated one in {text}"
            );
            // The first literal, or one that starts another part of the body, mentions a head
            // variable; every other literal shares a variable with what precedes it. (A body whose
            // parts meet only through the head is a product by nature, not by ordering.)
            let shares = args.iter().any(|v| bound.contains(v));
            let touches_head = args.iter().any(|&v| v < head);
            // Or it is tied to the rest only by a negated literal, which can filter only once its
            // variables are bound, so the positive part is a product whatever the order.
            let tied_by_negation = literals
                .iter()
                .any(|(_, n, later)| *n && later.iter().any(|v| args.contains(v)));
            assert!(
                shares || touches_head || tied_by_negation,
                "literal {i} shares no variable with what precedes it in {text}"
            );
            if i > 0 && !shares {
                // It starts a new part, so nothing later could have continued the current one.
                assert!(
                    literals[i + 1..]
                        .iter()
                        .filter(|(_, n, _)| !n)
                        .all(|(_, _, later)| !later.iter().any(|v| bound.contains(v))),
                    "a literal that continues a part comes after one that starts a new part in {text}"
                );
            }
            bound.extend(args.iter().copied());
        }
    }
}

#[test]
fn a_clause_is_generated_once_however_its_literals_were_reached() {
    // 28 clauses of two literals over one binary predicate, minus the four whose second literal
    // adds nothing (`p(V0, V1), p(V0, V2)` and its three mirror images).
    for (max_body, expected) in [(1, 2), (2, 24)] {
        let mut bias = Bias::new(("t", 2), &[("p", 2)]);
        bias.max_body = max_body;
        let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
        let keys: BTreeSet<_> = all.iter().map(|t| canonical_key(t, 4)).collect();
        assert_eq!(
            keys.len(),
            all.len(),
            "max_body {max_body}: a clause came out twice"
        );
        assert_eq!(all.len(), expected, "max_body {max_body}");
    }
    let mut bias = Bias::new(("t", 2), &[("p", 2), ("q", 1)]);
    bias.max_body = 3;
    bias.negation = true;
    let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
    let keys: BTreeSet<_> = all.iter().map(|t| canonical_key(t, 4)).collect();
    assert_eq!(keys.len(), all.len(), "an isomorphic clause came out twice");

    // The grandparent rule in the two orders a naive generator reaches it by.
    let mut bias = Bias::new(("t", 2), &[("p", 2)]);
    bias.max_body = 2;
    let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
    assert!(all.contains(&"t(V0, V1) :- p(V0, V2), p(V2, V1).".to_owned()));
    assert!(!all.contains(&"t(V0, V1) :- p(V2, V1), p(V0, V2).".to_owned()));
}

#[test]
fn a_hostile_search_space_ends_at_its_limits() {
    let names: Vec<String> = (0..16).map(|i| format!("q{i}")).collect();
    let body: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 3)).collect();
    let mut bias = no_holdout(Bias::new(("t", 2), &body));
    bias.max_body = 4;
    bias.max_vars = 6;
    bias.negation = true;
    let data = Dataset::new(
        names
            .iter()
            .map(|n| fact(&format!("{n}(a, b, c)")))
            .collect(),
        vec![example("p1", "t(a, b)"), example("p2", "t(b, c)")],
        vec![],
    )
    .unwrap();
    let limits = SearchLimits {
        max_candidates: 5_000,
        max_evaluations: 50,
        ..SearchLimits::default()
    };
    let report = learn(&data, &bias, &limits).unwrap();
    assert!(report.search.exhausted);
    assert!(report.search.evaluated <= 50);
    assert!(report.search.generated <= 5_000);
}

fn node(i: u8) -> String {
    format!("n{i}")
}

fn scenario(edges: &[(u8, u8)], labels: &[(u8, u8, bool)]) -> Dataset {
    let mut background: Vec<Fact> = edges
        .iter()
        .map(|(a, b)| fact(&format!("parent({}, {})", node(*a), node(*b))))
        .collect();
    background.extend((0..6).map(|i| fact(&format!("person({})", node(i)))));
    background.push(fact("married(n0)"));
    let (mut positives, mut negatives) = (Vec::new(), Vec::new());
    let mut seen = BTreeSet::new();
    for (i, &(a, b, positive)) in labels.iter().enumerate() {
        let atom = format!("gp({}, {})", node(a), node(b));
        if !seen.insert(atom.clone()) {
            continue;
        }
        let e = example(&format!("e{i:03}"), &atom);
        if positive {
            positives.push(e)
        } else {
            negatives.push(e)
        }
    }
    Dataset::new(background, positives, negatives).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever the labels, the search is deterministic, respects its own bias, and the measured
    /// coverage of the whole hypothesis is the union of what each clause covers alone, which is
    /// the fact that lets the search solve each candidate only once.
    #[test]
    fn the_search_respects_its_bias_and_coverage_is_a_union(
        edges in proptest::collection::vec((0u8..6, 0u8..6), 0..12),
        labels in proptest::collection::vec((0u8..6, 0u8..6, any::<bool>()), 0..14),
        max_fp in 0usize..3,
        min_support in 1usize..3,
    ) {
        let data = scenario(&edges, &labels);
        let mut bias = Bias::new(("gp", 2), &[("parent", 2), ("person", 1), ("married", 1)]);
        bias.max_body = 2;
        bias.negation = true;
        bias.max_false_positives = max_fp;
        bias.min_support = min_support;
        let limits = SearchLimits { max_candidates: 600, max_evaluations: 600, ..SearchLimits::default() };
        let report = learn(&data, &bias, &limits).unwrap();
        prop_assert_eq!(&report, &learn(&data, &bias, &limits).unwrap());

        for learned in &report.hypothesis {
            prop_assert!(learned.positives >= min_support);
            prop_assert!(learned.negatives <= max_fp);
        }
        prop_assert!(report.hypothesis.len() <= report.train_examples.0.max(1));

        let (train, _) = split(&data, bias.holdout_one_in).unwrap();
        let clauses = report.clauses();
        let whole = evaluate(&train, &clauses, limits.solve).unwrap();
        let mut union_positives = vec![false; train.positives().len()];
        let mut union_negatives = vec![false; train.negatives().len()];
        for clause in &clauses {
            let alone = evaluate(&train, std::slice::from_ref(clause), limits.solve).unwrap();
            for (u, c) in union_positives.iter_mut().zip(alone.positives()) { *u |= c; }
            for (u, c) in union_negatives.iter_mut().zip(alone.negatives()) { *u |= c; }
        }
        prop_assert_eq!(whole.positives(), &union_positives[..]);
        prop_assert_eq!(whole.negatives(), &union_negatives[..]);
        prop_assert_eq!(report.train, whole.metrics());
        let m = report.train;
        prop_assert_eq!(m.true_positives + m.false_negatives, report.train_examples.0);
        prop_assert_eq!(m.false_positives + m.true_negatives, report.train_examples.1);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    /// Linking never costs fit: on the examples, a literal unconnected to the rest has one value
    /// for all of them, so the unlinked space adds no coverage the linked one lacks.
    #[test]
    fn linking_does_not_change_what_fits_the_examples(
        edges in proptest::collection::vec((0u8..6, 0u8..6), 0..10),
        labels in proptest::collection::vec((0u8..6, 0u8..6, any::<bool>()), 0..12),
    ) {
        let data = scenario(&edges, &labels);
        let mut linked = Bias::new(("gp", 2), &[("parent", 2), ("person", 1), ("married", 1)]);
        linked.max_body = 2;
        linked.negation = true;
        let mut unlinked = linked.clone();
        unlinked.linked = false;
        let limits = SearchLimits { max_candidates: 20_000, max_evaluations: 20_000, ..SearchLimits::default() };
        let a = learn(&data, &linked, &limits).unwrap();
        let b = learn(&data, &unlinked, &limits).unwrap();
        prop_assume!(!a.search.exhausted && !b.search.exhausted);
        prop_assert!(a.search.generated <= b.search.generated);
        prop_assert_eq!(a.train, b.train);
        prop_assert_eq!(a.holdout, b.holdout);
    }
}

fn chain_ancestors(len: usize) -> Dataset {
    let background: Vec<Fact> = (0..len)
        .map(|i| fact(&format!("parent(n{i}, n{})", i + 1)))
        .collect();
    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    for from in 0..=len {
        for to in 0..=len {
            let atom = format!("ancestor(n{from}, n{to})");
            let e = example(&format!("e{from}x{to}"), &atom);
            if from < to {
                positives.push(e);
            } else {
                negatives.push(e);
            }
        }
    }
    Dataset::new(background, positives, negatives).unwrap()
}

fn ancestor_bias() -> Bias {
    let mut bias = no_holdout(Bias::new(("ancestor", 2), &[("parent", 2)]));
    bias.max_body = 2;
    bias.recursion = true;
    bias
}

#[test]
fn it_learns_ancestor_with_a_base_clause_and_a_recursive_one() {
    let data = chain_ancestors(5);
    let report = learn(&data, &ancestor_bias(), &SearchLimits::default()).unwrap();
    let kinds: Vec<(bool, &str)> = report
        .hypothesis
        .iter()
        .map(|l| (l.recursive, l.clause.as_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            (false, "ancestor(V0, V1) :- parent(V0, V1)."),
            (
                true,
                "ancestor(V0, V1) :- parent(V0, V2), ancestor(V2, V1)."
            )
        ],
        "{report:#?}"
    );
    // 5 direct pairs, then the 10 that need the recursive clause.
    assert_eq!(report.hypothesis[0].positives, 5);
    assert_eq!(report.hypothesis[1].positives, 10);
    assert_eq!(report.hypothesis[1].negatives, 0);
    let m = report.train;
    assert_eq!((m.true_positives, m.false_negatives), (15, 0));
    assert_eq!(m.false_positives, 0);
    assert!(!report.search.exhausted, "{:?}", report.search);
    assert_eq!(
        report,
        learn(&data, &ancestor_bias(), &SearchLimits::default()).unwrap()
    );

    // The same data without the flag: the direct pairs and those two steps apart (nine of the 15);
    // the ones further apart need recursion.
    let mut flat = ancestor_bias();
    flat.recursion = false;
    let report = learn(&data, &flat, &SearchLimits::default()).unwrap();
    assert!(report.hypothesis.iter().all(|l| !l.recursive));
    assert_eq!(report.train.true_positives, 9);
    assert_eq!(report.train.false_negatives, 6);
}

#[test]
fn recursion_adds_nothing_when_a_plain_rule_already_explains_the_examples() {
    let data = family_dataset(&[]);
    let plain = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    let mut with = grandparent_bias();
    with.recursion = true;
    let report = learn(&data, &with, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis, plain.hypothesis);
    assert_eq!(report.train, plain.train);
    assert_ne!(report.id(), plain.id(), "the bias is part of the identity");
}

#[test]
fn a_cycle_terminates_and_is_learned() {
    // Two separate cycles of nine (longer ones, so that a few steps forward or back do not reach
    // everything). On a cycle everyone is their own ancestor, so the fixpoint is
    // finite; the pairs across cycles are the negatives that rule out a rule joining unrelated
    // parents.
    let mut background = Vec::new();
    for prefix in ["a", "b"] {
        for i in 0..9 {
            background.push(fact(&format!(
                "parent({prefix}{i}, {prefix}{})",
                (i + 1) % 9
            )));
        }
    }
    let mut positives = Vec::new();
    for prefix in ["a", "b"] {
        for from in 0..9 {
            for to in 0..9 {
                positives.push(example(
                    &format!("p{prefix}{from}{to}"),
                    &format!("ancestor({prefix}{from}, {prefix}{to})"),
                ));
            }
        }
    }
    let negatives = vec![
        example("n1", "ancestor(a0, b0)"),
        example("n2", "ancestor(a1, b2)"),
        example("n3", "ancestor(b0, a0)"),
        example("n4", "ancestor(b2, a1)"),
    ];
    let data = Dataset::new(background, positives, negatives).unwrap();
    let report = learn(&data, &ancestor_bias(), &SearchLimits::default()).unwrap();
    assert_eq!(report.train.true_positives, 162, "{report:#?}");
    assert_eq!(report.train.false_positives, 0);
    assert!(report.hypothesis.iter().any(|l| l.recursive));
    assert!(!report.search.exhausted);
}

#[test]
fn recursion_that_cannot_be_measured_in_budget_is_exhausted_not_accepted() {
    let tight = SearchLimits {
        solve: Limits { max_steps: 40 },
        ..SearchLimits::default()
    };
    match learn(&chain_ancestors(8), &ancestor_bias(), &tight) {
        Ok(report) => {
            assert!(report.search.exhausted);
            assert!(
                report
                    .hypothesis
                    .iter()
                    .all(|l| !l.recursive || l.positives >= 2)
            );
        }
        Err(LearnError::Infer(_)) => {}
        Err(other) => panic!("{other:?}"),
    }
    let few = SearchLimits {
        max_evaluations: 3,
        ..SearchLimits::default()
    };
    let report = learn(&chain_ancestors(5), &ancestor_bias(), &few).unwrap();
    assert!(report.search.exhausted);
    assert!(report.search.evaluated <= 3);
}

#[test]
fn a_recursive_clause_must_add_enough_and_not_exceed_the_false_positive_bound() {
    // A negative that the closure derives: ancestor(n0, n4) labeled false.
    let mut background: Vec<Fact> = (0..4)
        .map(|i| fact(&format!("parent(n{i}, n{})", i + 1)))
        .collect();
    background.push(fact("parent(m0, m1)"));
    let positives: Vec<Example> = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (0, 2),
        (1, 3),
        (0, 3),
        (1, 4),
    ]
    .iter()
    .map(|(a, b)| example(&format!("p{a}{b}"), &format!("ancestor(n{a}, n{b})")))
    .chain([example("pm", "ancestor(m0, m1)")])
    .collect();
    let wrong = Dataset::new(
        background.clone(),
        positives.clone(),
        vec![
            example("bad", "ancestor(n0, n4)"),
            // Only a rule joining any parent to any child derives these two.
            example("x1", "ancestor(n3, n1)"),
            example("x2", "ancestor(n2, n1)"),
        ],
    )
    .unwrap();
    // With no false positive allowed the recursive clause, which derives ancestor(n0, n4), is out.
    let strict = learn(&wrong, &ancestor_bias(), &SearchLimits::default()).unwrap();
    assert!(
        strict.hypothesis.iter().all(|l| !l.recursive),
        "{strict:#?}"
    );
    assert_eq!(strict.train.false_positives, 0);
    // With one allowed it is in, and the report shows what it cost.
    let mut tolerant = ancestor_bias();
    tolerant.max_false_positives = 1;
    let report = learn(&wrong, &tolerant, &SearchLimits::default()).unwrap();
    let recursive = report.hypothesis.iter().find(|l| l.recursive).unwrap();
    assert_eq!(recursive.negatives, 1);
    assert!(report.train.false_positives <= 1);

    // Too little added: one deep pair cannot support a recursive clause with min_support 2.
    let sparse = Dataset::new(
        (0..3)
            .map(|i| fact(&format!("parent(n{i}, n{})", i + 1)))
            .collect(),
        vec![
            example("a", "ancestor(n0, n1)"),
            example("b", "ancestor(n1, n2)"),
            example("c", "ancestor(n2, n3)"),
            example("d", "ancestor(n0, n2)"),
        ],
        vec![
            // Without these a rule joining any parent to any child fits everything, no recursion.
            example("x", "ancestor(n3, n0)"),
            example("y", "ancestor(n2, n1)"),
            example("z", "ancestor(n1, n1)"),
        ],
    )
    .unwrap();
    let report = learn(&sparse, &ancestor_bias(), &SearchLimits::default()).unwrap();
    assert!(
        report.hypothesis.iter().all(|l| !l.recursive),
        "{report:#?}"
    );
}

#[test]
fn recursive_candidates_have_one_target_literal_and_are_not_their_own_head() {
    let mut bias = Bias::new(("t", 2), &[("p", 2)]);
    bias.max_body = 2;
    bias.recursion = true;
    bias.negation = true;
    let bias = bias.checked().unwrap();
    let (all, cut) = crate::search::generate_in(&bias, 100_000, true);
    assert!(!cut && all.len() > 40);
    for text in &all {
        let (head, literals) = shape(text);
        let targets: Vec<_> = literals.iter().filter(|(p, _, _)| p == "t").collect();
        assert_eq!(targets.len(), 1, "{text}");
        assert!(!targets[0].1, "a negated target in {text}");
        assert_ne!(
            targets[0].2,
            (0..head).collect::<Vec<_>>(),
            "head restated in {text}"
        );
        assert!(Clause::parse(text).is_ok(), "{text}");
    }
    let keys: BTreeSet<_> = all.iter().map(|t| canonical_key(t, 4)).collect();
    assert_eq!(keys.len(), all.len(), "an isomorphic clause came out twice");
    assert!(all.contains(&"t(V0, V1) :- p(V0, V2), t(V2, V1).".to_owned()));
    assert!(all.contains(&"t(V0, V1) :- p(V2, V1), t(V0, V2).".to_owned()));
    assert!(all.contains(&"t(V0, V1) :- t(V1, V0).".to_owned()));
}

fn naive_metrics(train: &Dataset, clauses: &[Clause], limits: Limits) -> crate::Metrics {
    let program = crate::eval::build(train, clauses).unwrap();
    let model = program.solve_naive(limits, &[]).unwrap();
    crate::eval::read(train, &model).unwrap().metrics()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// With recursion on, whatever the labels: the hypothesis measures the same under the naive
    /// loop, recursion stays within its bounds, and a recursive clause is only there with a reason.
    #[test]
    fn recursive_hypotheses_measure_the_same_under_the_naive_loop(
        edges in proptest::collection::vec((0u8..5, 0u8..5), 0..9),
        labels in proptest::collection::vec((0u8..5, 0u8..5, any::<bool>()), 0..14),
        max_fp in 0usize..2,
    ) {
        let data = scenario(&edges, &labels);
        let mut bias = Bias::new(("gp", 2), &[("parent", 2)]);
        bias.max_body = 2;
        bias.recursion = true;
        bias.max_false_positives = max_fp;
        let limits = SearchLimits { max_candidates: 2_000, max_evaluations: 2_000, ..SearchLimits::default() };
        let report = learn(&data, &bias, &limits).unwrap();
        prop_assert_eq!(&report, &learn(&data, &bias, &limits).unwrap());

        let recursive = report.hypothesis.iter().filter(|l| l.recursive).count();
        prop_assert!(recursive <= crate::MAX_RECURSIVE_CLAUSES);
        let (train, _) = split(&data, bias.holdout_one_in).unwrap();
        let clauses = report.clauses();
        prop_assert_eq!(report.train, naive_metrics(&train, &clauses, Limits { max_steps: 5_000_000 }));
        for learned in report.hypothesis.iter().filter(|l| l.recursive) {
            prop_assert!(learned.positives >= bias.min_support);
            let (_, literals) = shape(learned.clause.as_str());
            prop_assert_eq!(literals.iter().filter(|(p, _, _)| p == "gp").count(), 1);
        }
        if recursive > 0 {
            prop_assert!(report.train.false_positives <= max_fp);
        }
    }
}

#[test]
fn the_evaluation_cap_holds_at_every_value_including_the_pruning_stage() {
    for cap in 0..60 {
        let limits = SearchLimits {
            max_evaluations: cap,
            ..SearchLimits::default()
        };
        let Ok(report) = learn(&chain_ancestors(8), &ancestor_bias(), &limits) else {
            continue;
        };
        // The search and the pruning stop at the cap; the final rescoring (one solve per kept
        // clause) is counted and not cut.
        let allowed = cap + report.hypothesis.len();
        assert!(
            report.search.evaluated <= allowed,
            "cap {cap}: {} solves were counted, {allowed} allowed",
            report.search.evaluated
        );
    }
}

/// Without recursion `max_false_positives` is a limit per clause (see `Bias`), so two clauses that
/// are each within it may together exceed it. The report must then show the real total.
#[test]
fn without_recursion_the_false_positive_limit_is_per_clause_and_the_report_shows_the_total() {
    // `t(X) :- u(X)` derives one negative (n1), `t(X) :- v(X)` another (n2).
    let data = Dataset::new(
        ["u(a)", "u(n1)", "v(b)", "v(n2)"].map(fact).to_vec(),
        vec![example("p1", "t(a)"), example("p2", "t(b)")],
        vec![example("n1", "t(n1)"), example("n2", "t(n2)")],
    )
    .unwrap();
    let mut bias = no_holdout(Bias::new(("t", 1), &[("u", 1), ("v", 1)]));
    bias.min_support = 1;
    bias.max_false_positives = 1;
    let report = learn(&data, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis.len(), 2, "{report:#?}");
    assert!(report.hypothesis.iter().all(|l| l.negatives <= 1));
    assert_eq!(
        report.train.false_positives, 2,
        "the total is measured, not assumed"
    );
    assert_eq!(report.train.true_positives, 2);
    // Turning recursion on does not recheck the plain clauses against the total either: only a
    // recursive clause is held to it, and this data gives recursion nothing to add.
    bias.recursion = true;
    let report = learn(&data, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis.len(), 2, "{report:#?}");
    assert!(report.hypothesis.iter().all(|l| !l.recursive));
    assert_eq!(report.train.false_positives, 2);
}

#[test]
fn zero_budgets_end_in_a_typed_answer_never_a_panic_or_a_rule() {
    let data = family_dataset(&[]);
    for limits in [
        SearchLimits {
            max_candidates: 0,
            ..SearchLimits::default()
        },
        SearchLimits {
            max_evaluations: 0,
            ..SearchLimits::default()
        },
        SearchLimits {
            solve: Limits { max_steps: 0 },
            ..SearchLimits::default()
        },
    ] {
        match learn(&data, &grandparent_bias(), &limits) {
            Ok(report) => {
                assert!(report.hypothesis.is_empty(), "{limits:?}: {report:#?}");
                assert!(report.search.exhausted, "{limits:?}: not marked exhausted");
            }
            Err(LearnError::Infer(_) | LearnError::TooLarge { .. }) => {}
            Err(other) => panic!("{limits:?}: {other:?}"),
        }
    }
}

#[test]
fn an_atom_nobody_labeled_is_unknown_and_never_counts_against_a_rule() {
    // `t(X) :- u(X)` also derives t(c) and t(d), which no example mentions: they are unknown, not
    // negatives, so the rule has no false positive and is kept at a limit of zero.
    let data = Dataset::new(
        ["u(a)", "u(b)", "u(c)", "u(d)"].map(fact).to_vec(),
        vec![example("p1", "t(a)"), example("p2", "t(b)")],
        vec![example("n1", "t(z)")],
    )
    .unwrap();
    let mut bias = no_holdout(Bias::new(("t", 1), &[("u", 1)]));
    bias.min_support = 1;
    let report = learn(&data, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(report.hypothesis.len(), 1, "{report:#?}");
    assert_eq!(report.train.false_positives, 0, "{report:#?}");
    assert_eq!(report.train.true_positives, 2);
    assert_eq!(report.train.true_negatives, 1);
}

#[test]
fn the_report_does_not_depend_on_the_order_the_dataset_was_given_in() {
    // Twelve labeled examples so that the holdout is not empty, and recursion on so that the
    // second stage runs too.
    let parents: Vec<(String, String)> = (0..8)
        .map(|i| (format!("n{i}"), format!("n{}", i + 1)))
        .collect();
    let background = |reverse: bool| {
        let mut list: Vec<Fact> = parents
            .iter()
            .map(|(a, b)| fact(&format!("parent({a}, {b})")))
            .collect();
        if reverse {
            list.reverse();
        }
        list
    };
    let labeled = |reverse: bool| {
        let mut positives: Vec<Example> = (0..6)
            .map(|i| example(&format!("p{i}"), &format!("ancestor(n{i}, n{})", i + 2)))
            .collect();
        let mut negatives: Vec<Example> = (0..6)
            .map(|i| example(&format!("q{i}"), &format!("ancestor(n{}, n{i})", i + 3)))
            .collect();
        if reverse {
            positives.reverse();
            negatives.reverse();
        }
        (positives, negatives)
    };
    let (p1, n1) = labeled(false);
    let (p2, n2) = labeled(true);
    let one = Dataset::new(background(false), p1, n1).unwrap();
    let other = Dataset::new(background(true), p2, n2).unwrap();
    let mut bias = Bias::new(("ancestor", 2), &[("parent", 2)]);
    bias.recursion = true;
    bias.holdout_one_in = 3;
    let a = learn(&one, &bias, &SearchLimits::default()).unwrap();
    let b = learn(&other, &bias, &SearchLimits::default()).unwrap();
    assert_eq!(a.canonical(), b.canonical());
    assert_eq!(a.id(), b.id());
    assert!(
        a.holdout.true_positives
            + a.holdout.false_positives
            + a.holdout.true_negatives
            + a.holdout.false_negatives
            > 0,
        "the holdout was empty: {a:#?}"
    );
}

// ---- P4: what a report says about the search ---------------------------------------------------

fn lines_starting<'a>(text: &'a str, prefix: &str) -> Vec<&'a str> {
    text.lines().filter(|l| l.starts_with(prefix)).collect()
}

#[test]
fn a_report_carries_the_restrictions_it_was_searched_under_and_they_hash_to_the_digest() {
    let mut bias = grandparent_bias();
    bias.max_body = 2;
    bias.max_false_positives = 1;
    let report = learn(&family_dataset(&[]), &bias, &SearchLimits::default()).unwrap();
    assert!(
        report
            .restrictions
            .contains(&"limits\t2\t4\tfalse\tfalse\ttrue\t1\t2\t0".to_owned()),
        "{:?}",
        report.restrictions
    );
    assert!(
        report
            .restrictions
            .contains(&"target\tgrandparent\t2".to_owned())
    );
    assert!(report.restrictions.contains(&"body\tparent\t2".to_owned()));
    // What is stored is what was hashed, so a reader can check it.
    let text = format!(
        "veritas-learn bias v1\n{}\n",
        report.restrictions.join("\n")
    );
    assert_eq!(
        crate::bias::hex(&sha2::Sha256::digest(text.as_bytes())),
        report.bias_digest
    );
    assert!(report.canonical().contains("\nrestriction\tlimits\t2\t4\t"));
}

#[test]
fn a_report_carries_the_budget_and_two_runs_that_differ_only_in_it_differ_in_the_report() {
    let bias = grandparent_bias();
    let spent = SearchLimits::default();
    let cut = SearchLimits {
        max_evaluations: 2,
        ..SearchLimits::default()
    };
    let (a, b) = (
        learn(&family_dataset(&[]), &bias, &spent).unwrap(),
        learn(&family_dataset(&[]), &bias, &cut).unwrap(),
    );
    // The digest covers the bias and not the limits: it cannot tell these two apart. The report can.
    assert_eq!(a.bias_digest, b.bias_digest);
    assert_ne!(a.budget, b.budget);
    assert_eq!(
        (
            b.budget.max_candidates,
            b.budget.max_evaluations,
            b.budget.max_steps
        ),
        (20_000, 2, 100_000)
    );
    assert_ne!(a.id(), b.id());
    assert!(b.search.exhausted && b.search.evaluated == 2);
    assert!(b.canonical().contains("\nbudget\t20000\t2\t100000\n"));
}

#[test]
fn every_candidate_is_counted_once_by_the_reason_it_was_dropped() {
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let s = report.search;
    // Both ways of failing the bias happen on this data, and are told apart.
    assert!(s.rejected_false_positives > 0, "{s:?}");
    assert!(s.rejected_support > 0, "{s:?}");
    // Nothing is counted twice: the drops, the skips and the clauses kept fit inside what was solved.
    assert_eq!(s.skipped, s.skipped_budget + s.skipped_refused);
    assert!(
        s.rejected_support + s.rejected_false_positives + s.skipped + report.hypothesis.len()
            <= s.evaluated + s.skipped,
        "{s:?}"
    );
    let line = lines_starting(&report.canonical(), "rejected\t")[0].to_owned();
    assert_eq!(
        line,
        format!(
            "rejected\t{}\t{}\t{}\t{}",
            s.rejected_support, s.rejected_false_positives, s.skipped_budget, s.skipped_refused
        )
    );
}

#[test]
fn a_candidate_whose_solve_runs_out_of_steps_is_counted_as_not_judged() {
    let tight = SearchLimits {
        solve: Limits { max_steps: 12 },
        ..SearchLimits::default()
    };
    let report = learn(&family_dataset(&[]), &grandparent_bias(), &tight).unwrap();
    let s = report.search;
    assert!(s.skipped_budget > 0, "{s:?}");
    assert!(
        s.exhausted,
        "a candidate that was not judged must say the search is not exhaustive"
    );
    assert_eq!(s.skipped, s.skipped_budget + s.skipped_refused);
}

#[test]
fn a_report_counts_the_examples_by_the_source_label_they_carry() {
    let ex = |id: &str, atom: &str, source: &str| Example::new(id, atom, source).unwrap();
    let data = Dataset::new(
        vec![
            fact("parent(a, b)"),
            fact("parent(b, c)"),
            fact("parent(c, d)"),
        ],
        vec![
            ex("p1", "grandparent(a, c)", "reviewer-1"),
            ex("p2", "grandparent(b, d)", "reviewer-1"),
        ],
        vec![
            ex("n1", "grandparent(a, b)", "reviewer-2"),
            ex("n2", "grandparent(a, d)", "reviewer-1"),
        ],
    )
    .unwrap();
    let report = learn(&data, &grandparent_bias(), &SearchLimits::default()).unwrap();
    assert_eq!(
        report.sources,
        vec![
            ("reviewer-1".to_owned(), 2, 1),
            ("reviewer-2".to_owned(), 0, 1)
        ]
    );
    assert!(report.canonical().contains("\nsource\treviewer-1\t2\t1\n"));
}

#[test]
fn the_new_lines_come_after_every_v1_line_and_leave_them_where_they_were() {
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let text = report.canonical();
    let kinds: Vec<&str> = text
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    let first = |kind: &str| kinds.iter().position(|k| *k == kind).unwrap();
    let last = |kind: &str| kinds.iter().rposition(|k| *k == kind).unwrap();
    assert_eq!(kinds[0], "veritas-learn report v4");
    assert!(last("clause") < first("train") && first("train") < first("holdout"));
    assert!(first("holdout") < first("search") && first("search") < first("budget"));
    assert!(first("budget") < first("rejected") && first("rejected") < first("background"));
    assert!(first("background") < first("stages"));
    assert!(first("stages") < first("restriction"));
    assert!(last("restriction") < first("source"));
    // What `--promote-learned` reads keeps its shape: five fields on a `clause` and a `search` line,
    // the last of `search` being `exhausted`.
    for line in lines_starting(&text, "clause\t") {
        assert_eq!(line.split('\t').count(), 5, "{line}");
    }
    let search = lines_starting(&text, "search\t")[0];
    assert_eq!(search.split('\t').count(), 5);
    assert_eq!(search.split('\t').nth(4), Some("false"));
}

#[test]
fn the_two_reasons_for_dropping_a_candidate_are_not_swapped_or_merged() {
    // With a false-positive limit nothing can exceed, no candidate is dropped for false positives,
    // however many are dropped for want of support.
    let mut lax = grandparent_bias();
    lax.max_false_positives = 1_000;
    let report = learn(&family_dataset(&[]), &lax, &SearchLimits::default()).unwrap();
    assert_eq!(
        report.search.rejected_false_positives, 0,
        "{:?}",
        report.search
    );
    assert!(report.search.rejected_support > 0, "{:?}", report.search);
    // With a support floor nothing can miss, no candidate is dropped for support, and the ones that
    // derive a negative are still dropped for false positives.
    let mut eager = grandparent_bias();
    eager.min_support = 1;
    let report = learn(&family_dataset(&[]), &eager, &SearchLimits::default()).unwrap();
    assert!(
        report.search.rejected_false_positives > 0,
        "{:?}",
        report.search
    );
    // A candidate with no positive at all is below any floor, so it is still counted as such.
    assert!(report.search.rejected_support > 0, "{:?}", report.search);
}

#[test]
fn the_two_kinds_of_skip_are_kept_apart_and_only_running_out_of_steps_ends_exhaustiveness() {
    // No candidate `learn` generates today is refused by the evaluator (the background holds only
    // facts and the target is never negated), so this branch is checked on its own.
    let mut s = crate::SearchStats {
        generated: 0,
        evaluated: 0,
        skipped: 0,
        skipped_budget: 0,
        skipped_refused: 0,
        rejected_support: 0,
        rejected_false_positives: 0,
        rejected_constraints: 0,
        exhausted: false,
        stages: crate::Stages::default(),
    };
    s.skip_refused();
    assert_eq!(
        (s.skipped, s.skipped_budget, s.skipped_refused, s.exhausted),
        (1, 0, 1, false)
    );
    s.skip_budget();
    assert_eq!(
        (s.skipped, s.skipped_budget, s.skipped_refused, s.exhausted),
        (2, 1, 1, true)
    );
}

// ---- P4: clauses that mean the same as a shorter one -----------------------------------------------

#[test]
fn a_literal_that_adds_nothing_does_not_make_a_new_candidate() {
    let mut bias = Bias::new(("t", 2), &[("p", 2)]);
    bias.max_body = 2;
    let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
    for redundant in [
        "t(V0, V1) :- p(V0, V1), p(V0, V2).",
        "t(V0, V1) :- p(V0, V1), p(V2, V1).",
        "t(V0, V1) :- p(V1, V0), p(V1, V2).",
        "t(V0, V1) :- p(V1, V0), p(V2, V0).",
    ] {
        assert!(
            !all.contains(&redundant.to_owned()),
            "{redundant} was generated"
        );
    }
    // The clause each one means is still there, and a join that is not redundant is too.
    assert!(all.contains(&"t(V0, V1) :- p(V0, V1).".to_owned()));
    assert!(all.contains(&"t(V0, V1) :- p(V0, V2), p(V2, V1).".to_owned()));
    // A literal that repeats a variable the other does not is not redundant: `p(V0, V0)` is stricter.
    assert!(all.contains(&"t(V0, V1) :- p(V0, V0), p(V0, V1).".to_owned()));
}

/// An independent check of redundancy, written over the clause text and not over the generator's
/// own literal lists: every body literal of `text` is tried as the one to leave out.
fn has_removable_literal(text: &str) -> bool {
    type Lit = (String, Vec<String>);
    fn lit(s: &str) -> Lit {
        let (pred, rest) = s.split_once('(').unwrap();
        (
            pred.trim().to_owned(),
            rest.trim_end_matches(')')
                .split(',')
                .map(|a| a.trim().to_owned())
                .collect(),
        )
    }
    fn go(i: usize, from: &[Lit], into: &[Lit], map: &mut Vec<(String, String)>) -> bool {
        let Some((pred, args)) = from.get(i) else {
            return true;
        };
        for (p2, a2) in into {
            if p2 != pred || a2.len() != args.len() {
                continue;
            }
            let mark = map.len();
            let mut ok = true;
            for (a, b) in args.iter().zip(a2) {
                match map.iter().find(|(x, _)| x == a) {
                    Some((_, to)) if to != b => {
                        ok = false;
                        break;
                    }
                    Some(_) => {}
                    None => map.push((a.clone(), b.clone())),
                }
            }
            if ok && go(i + 1, from, into, map) {
                return true;
            }
            map.truncate(mark);
        }
        false
    }
    let (head, body) = text.trim_end_matches('.').split_once(" :- ").unwrap();
    let head = lit(head);
    let literals: Vec<Lit> = body
        .split("), ")
        .map(|l| lit(&format!("{})", l.trim_end_matches(')'))))
        .collect();
    (0..literals.len()).any(|k| {
        let rest: Vec<Lit> = literals
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != k)
            .map(|(_, l)| l.clone())
            .collect();
        // Keep the head's variables; the rest is a valid body only if it still binds them.
        let binds = head
            .1
            .iter()
            .all(|v| rest.iter().any(|(_, a)| a.contains(v)));
        let mut map: Vec<(String, String)> =
            head.1.iter().map(|v| (v.clone(), v.clone())).collect();
        !rest.is_empty() && binds && go(0, &literals, &rest, &mut map)
    })
}

#[test]
fn no_generated_candidate_has_a_literal_that_could_be_left_out_and_the_counts_match_the_oracle() {
    // Counts measured before the filter by an independent script (1566 and 111 candidates), less the
    // ones it found equivalent to a shorter candidate (344 and 56).
    for (bias, expected) in [
        (Bias::new(("t", 2), &[("p", 2), ("q", 2)]), 1566 - 344),
        (Bias::new(("t", 1), &[("p", 2), ("u", 1)]), 111 - 56),
    ] {
        let (all, cut) = generate(&bias.checked().unwrap(), 1_000_000);
        assert!(!cut);
        assert_eq!(all.len(), expected);
        for text in &all {
            assert!(
                !has_removable_literal(text),
                "{text} has a literal that adds nothing"
            );
        }
    }
}

#[test]
fn leaving_out_the_redundant_clauses_changes_no_hypothesis_only_the_work() {
    // The learner picks the shorter of two clauses that cover the same, so a redundant one could
    // never have been chosen. The search still finds the same rules, in fewer solves.
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let rules: Vec<&str> = report
        .hypothesis
        .iter()
        .map(|l| l.clause.as_str())
        .collect();
    assert_eq!(
        rules,
        ["grandparent(V0, V1) :- parent(V0, V2), parent(V2, V1)."]
    );
    let (all, _) = generate(&grandparent_bias().checked().unwrap(), 20_000);
    assert_eq!(report.search.generated, all.len());
    assert!(all.iter().all(|t| !has_removable_literal(t)));
}

#[test]
fn recursive_and_negated_candidates_have_no_literal_that_adds_nothing_either() {
    let mut bias = Bias::new(("t", 2), &[("p", 2), ("u", 1)]);
    bias.max_body = 3;
    bias.negation = true;
    bias.recursion = true;
    let bias = bias.checked().unwrap();
    let (plain, _) = generate(&bias, 1_000_000);
    let (recursive, _) = crate::search::generate_in(&bias, 1_000_000, true);
    assert!(!plain.is_empty() && !recursive.is_empty());
    for text in plain.iter().chain(&recursive) {
        assert!(
            !has_removable_literal(text),
            "{text} has a literal that adds nothing"
        );
    }
    // A negated literal that restates what the positive part already requires is not free to drop,
    // and one that filters something is kept.
    assert!(plain.iter().any(|t| t.contains("not ")));
}

#[test]
fn a_clause_that_needs_two_literals_left_out_at_once_is_still_redundant() {
    // `p(V0, V2), not u(V2)` is `p(V0, V1), not u(V1)` again. Leaving out `p(V0, V2)` alone would leave
    // `not u(V2)` with nothing to bind it, so the clause is only redundant as a pair.
    let mut bias = Bias::new(("t", 1), &[("p", 2), ("u", 1)]);
    bias.max_body = 4;
    bias.negation = true;
    let (all, cut) = generate(&bias.checked().unwrap(), 1_000_000);
    assert!(!cut);
    assert!(all.contains(&"t(V0) :- p(V0, V1), not u(V1).".to_owned()));
    for text in &all {
        assert!(
            !has_removable_literal(text),
            "{text} has a literal that adds nothing"
        );
    }
    assert!(
        !all.iter().any(|t| t.matches("not u(").count() == 2
            && t.matches("p(V0, V").count() == 2
            && t.matches(", ").count() == 4),
        "the doubled clause was generated"
    );
}

#[test]
fn a_negated_literal_is_never_redundant_because_of_a_positive_one() {
    // `p(V0, V1), not p(V0, V1)` is a clause nothing satisfies; it is not `p(V0, V1)`.
    let mut bias = Bias::new(("t", 2), &[("p", 2)]);
    bias.max_body = 2;
    bias.negation = true;
    let (all, _) = generate(&bias.checked().unwrap(), 1_000_000);
    assert!(
        all.contains(&"t(V0, V1) :- p(V0, V1), not p(V0, V1).".to_owned()),
        "{all:?}"
    );
}

#[test]
fn the_holdout_reading_follows_the_class_sizes_at_their_edges() {
    use crate::{HOLDOUT_MIN_PER_CLASS as MIN, HoldoutReading};
    let base = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    // No holdout was asked for: zeros that are not a measurement.
    assert_eq!(base.holdout_examples, (0, 0));
    assert_eq!(base.holdout_reading(), HoldoutReading::Empty);
    assert!(base.holdout_reading().warning().is_some());

    let with = |p: usize, n: usize| {
        let mut r = base.clone();
        r.holdout_examples = (p, n);
        r.holdout_reading()
    };
    assert_eq!(with(MIN, MIN), HoldoutReading::Sized);
    assert_eq!(with(MIN - 1, MIN), HoldoutReading::Thin);
    assert_eq!(with(MIN, MIN - 1), HoldoutReading::Thin);
    assert_eq!(with(0, 500), HoldoutReading::Thin);
    assert_eq!(with(500, 0), HoldoutReading::Thin);
    assert_eq!(with(1, 0), HoldoutReading::Thin);
    assert_eq!(HoldoutReading::Sized.warning(), None);
    assert!(HoldoutReading::Thin.warning().is_some());
}

#[test]
fn a_small_dataset_with_a_holdout_is_read_as_thin_not_as_a_verdict() {
    // Twelve labeled examples, one in three held out: the holdout cannot reach ten per class.
    let mut bias = Bias::new(("grandparent", 2), &[("parent", 2)]);
    bias.holdout_one_in = 3;
    let report = learn(&family_dataset(&[]), &bias, &SearchLimits::default()).unwrap();
    assert_ne!(report.holdout_reading(), crate::HoldoutReading::Sized);
}

// ---- P3: every solve, by stage, against a counter the search does not write -------------------

fn calls() -> usize {
    crate::eval::CALLS.with(std::cell::Cell::get)
}

/// One search with `cap` evaluations, and the number of solves the evaluator was really asked for.
fn counted(cap: usize, dataset: &Dataset, bias: &Bias) -> Option<(crate::Report, usize)> {
    let limits = SearchLimits {
        max_evaluations: cap,
        ..SearchLimits::default()
    };
    let before = calls();
    let report = learn(dataset, bias, &limits).ok()?;
    Some((report, calls() - before))
}

#[test]
fn the_reported_solves_by_stage_equal_the_calls_the_evaluator_received() {
    let data = chain_ancestors(8);
    let bias = ancestor_bias();
    let (mut base_stop, mut recursive_stop, mut pruning_stop, mut complete) = (0, 0, 0, 0);
    // The whole search needs 122 solves of the capped kinds; the sweep goes past that.
    for cap in 0..130 {
        let Some((report, asked)) = counted(cap, &data, &bias) else {
            continue;
        };
        let (s, g) = (report.search, report.search.stages);
        // The independent counter and the report agree, whichever stage the budget ended in.
        assert_eq!(g.total(), asked, "cap {cap}: {g:?}");
        // `evaluated` is what the cap bounds, plus the rescoring that is counted and not cut.
        assert_eq!(
            s.evaluated,
            g.base + g.recursive + g.pruning + g.rescoring,
            "cap {cap}"
        );
        assert!(g.whole <= 4, "cap {cap}: {g:?}");
        assert!(g.base + g.recursive + g.pruning <= cap, "cap {cap}: {g:?}");
        // Where the budget ended the search: the stages after it did not start.
        if s.exhausted && g.recursive == 0 {
            base_stop += 1;
            assert_eq!((g.pruning, g.rescoring), (0, 0), "cap {cap}");
        } else if s.exhausted && g.pruning == 0 {
            recursive_stop += 1;
        } else if s.exhausted {
            pruning_stop += 1;
        } else {
            complete += 1;
        }
    }
    assert!(
        base_stop > 0 && recursive_stop > 0 && pruning_stop > 0 && complete > 0,
        "the sweep did not end in every stage: {base_stop} {recursive_stop} {pruning_stop} {complete}"
    );
}

#[test]
fn the_solves_of_a_search_without_recursion_are_all_base_and_the_final_measurements() {
    let before = calls();
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let g = report.search.stages;
    assert_eq!(g.total(), calls() - before);
    assert_eq!((g.recursive, g.pruning, g.rescoring), (0, 0, 0));
    assert_eq!(g.whole, 2, "the train and the held-out measurement");
    assert_eq!(g.base, report.search.evaluated);
}

#[test]
fn a_stage_count_survives_into_the_canonical_text_and_changes_the_id() {
    let data = chain_ancestors(8);
    let bias = ancestor_bias();
    let (low, _) = counted(30, &data, &bias).unwrap();
    let (high, _) = counted(60, &data, &bias).unwrap();
    let line = |r: &crate::Report| lines_starting(&r.canonical(), "stages\t")[0].to_owned();
    let g = low.search.stages;
    assert_eq!(
        line(&low),
        format!(
            "stages\t{}\t{}\t{}\t{}\t{}",
            g.base, g.recursive, g.pruning, g.rescoring, g.whole
        )
    );
    assert_ne!(line(&low), line(&high));
    assert_ne!(low.id(), high.id());
}

#[test]
fn the_background_hash_follows_the_background_alone() {
    let run =
        |dataset: &Dataset| learn(dataset, &grandparent_bias(), &SearchLimits::default()).unwrap();
    let base = run(&family_dataset(&[]));
    // Another example, the same background: the dataset version moves, the background hash does not.
    let plain = family_dataset(&[]);
    let mut negatives = plain.negatives().to_vec();
    negatives.push(example("extra", "grandparent(b, a)"));
    let more = Dataset::new(
        plain.background().to_vec(),
        plain.positives().to_vec(),
        negatives,
    )
    .unwrap();
    let other = run(&more);
    assert_ne!(other.dataset, base.dataset);
    assert_eq!(other.background, base.background);
    // Another background fact: the hash moves, and it is in the text the id hashes.
    let plain = family_dataset(&[]);
    let mut background = plain.background().to_vec();
    background.push(fact("parent(z, y)"));
    let changed = Dataset::new(
        background,
        plain.positives().to_vec(),
        plain.negatives().to_vec(),
    )
    .unwrap();
    let after = run(&changed);
    assert_ne!(after.background, base.background);
    assert_eq!(base.background.len(), 64);
    assert!(
        base.canonical()
            .contains(&format!("background\t{}", base.background))
    );
    assert_ne!(base.id(), after.id());
}

#[test]
fn complexity_counts_clauses_and_body_literals() {
    let report = learn(
        &family_dataset(&[]),
        &grandparent_bias(),
        &SearchLimits::default(),
    )
    .unwrap();
    let (clauses, literals) = report.complexity();
    assert_eq!(clauses, report.hypothesis.len());
    let by_hand: usize = report
        .hypothesis
        .iter()
        .map(|l| l.clause.as_str().matches("), ").count() + 1)
        .sum();
    assert_eq!(literals, by_hand);
}
