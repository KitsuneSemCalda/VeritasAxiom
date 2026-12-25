//! Property tests for the inference engine: the parser never panics, the solver agrees with an
//! independent reference evaluator on positive programs, and every answer has a coherent proof.

use std::collections::BTreeSet;

use proptest::prelude::*;
use veritas_infer::{InferError, Limits, Program, TaskFact, Value, parse_query_atom};

const ARITY: [usize; 3] = [1, 2, 2];
const CONSTS: u8 = 4;
const VARS: u8 = 3;

#[derive(Clone, Debug)]
enum Term {
    C(u8),
    V(u8),
}

#[derive(Clone, Debug)]
struct Atom {
    pred: usize,
    args: Vec<Term>,
    negated: bool,
}

#[derive(Clone, Debug)]
struct Rule {
    head: Atom,
    body: Vec<Atom>,
}

fn term() -> impl Strategy<Value = Term> {
    prop_oneof![(0..CONSTS).prop_map(Term::C), (0..VARS).prop_map(Term::V)]
}

fn atom(negated: bool) -> impl Strategy<Value = Atom> {
    (0..ARITY.len()).prop_flat_map(move |pred| {
        proptest::collection::vec(term(), ARITY[pred]).prop_map(move |args| Atom {
            pred,
            args,
            negated,
        })
    })
}

fn render_atom(atom: &Atom) -> String {
    let args: Vec<String> = atom
        .args
        .iter()
        .map(|t| match t {
            Term::C(n) => format!("c{n}"),
            Term::V(n) => format!("V{n}"),
        })
        .collect();
    let not = if atom.negated { "not " } else { "" };
    format!("{not}p{}({})", atom.pred, args.join(", "))
}

fn render(rules: &[Rule]) -> String {
    rules
        .iter()
        .map(|rule| {
            if rule.body.is_empty() {
                format!("{}.\n", render_atom(&rule.head))
            } else {
                let body: Vec<String> = rule.body.iter().map(render_atom).collect();
                format!("{} :- {}.\n", render_atom(&rule.head), body.join(", "))
            }
        })
        .collect()
}

fn vars_of(atoms: &[Atom]) -> Vec<u8> {
    let mut out = Vec::new();
    for atom in atoms.iter().filter(|a| !a.negated) {
        for term in &atom.args {
            if let Term::V(n) = term
                && !out.contains(n)
            {
                out.push(*n);
            }
        }
    }
    out
}

/// Replace variables the positive body does not bind with constants, so the rule is safe.
fn bind(atom: &mut Atom, bound: &[u8]) {
    for term in &mut atom.args {
        if let Term::V(n) = term
            && !bound.contains(n)
        {
            *term = Term::C(*n % CONSTS);
        }
    }
}

fn rule(allow_negation: bool) -> impl Strategy<Value = Rule> {
    let literal = if allow_negation {
        prop_oneof![3 => atom(false), 1 => atom(true)].boxed()
    } else {
        atom(false).boxed()
    };
    (atom(false), proptest::collection::vec(literal, 0..4)).prop_map(|(mut head, mut body)| {
        // Put positive literals first so negated ones are checked against bound variables.
        body.sort_by_key(|a| a.negated);
        let bound = vars_of(&body);
        for atom in body.iter_mut().filter(|a| a.negated) {
            bind(atom, &bound);
        }
        bind(&mut head, &bound);
        Rule { head, body }
    })
}

/// 400 cases, or `PROPTEST_CASES` when set (a longer run before a change to the evaluator).
fn cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(400)
}

fn program(allow_negation: bool) -> impl Strategy<Value = Vec<Rule>> {
    proptest::collection::vec(rule(allow_negation), 1..9)
}

type Fact = (usize, Vec<u8>);

/// Naive positive Datalog: repeat every rule over every substitution until nothing is new.
fn reference(rules: &[Rule]) -> BTreeSet<Fact> {
    fn walk(
        body: &[Atom],
        at: usize,
        env: &mut [Option<u8>; 3],
        facts: &BTreeSet<Fact>,
        out: &mut Vec<[Option<u8>; 3]>,
    ) {
        let Some(atom) = body.get(at) else {
            out.push(*env);
            return;
        };
        for (pred, tuple) in facts {
            if *pred != atom.pred {
                continue;
            }
            let saved = *env;
            let fits = atom.args.iter().zip(tuple).all(|(term, value)| match term {
                Term::C(c) => c == value,
                Term::V(v) => match env[usize::from(*v)] {
                    Some(bound) => bound == *value,
                    None => {
                        env[usize::from(*v)] = Some(*value);
                        true
                    }
                },
            });
            if fits {
                walk(body, at + 1, env, facts, out);
            }
            *env = saved;
        }
    }
    let mut facts = BTreeSet::new();
    loop {
        let before = facts.len();
        for rule in rules {
            let mut found = Vec::new();
            walk(&rule.body, 0, &mut [None; 3], &facts, &mut found);
            for env in found {
                let tuple = rule
                    .head
                    .args
                    .iter()
                    .map(|t| match t {
                        Term::C(c) => *c,
                        Term::V(v) => env[usize::from(*v)].expect("safe rule"),
                    })
                    .collect();
                facts.insert((rule.head.pred, tuple));
            }
        }
        if facts.len() == before {
            return facts;
        }
    }
}

fn constant(value: &Value) -> u8 {
    match value {
        Value::Sym(s) => s.trim_start_matches('c').parse().unwrap(),
        other => panic!("unexpected value {other:?}"),
    }
}

fn query_all(model: &veritas_infer::Model, pred: usize) -> BTreeSet<Fact> {
    let names = ["A", "B"];
    let args: Vec<&str> = names[..ARITY[pred]].to_vec();
    let query = format!("p{pred}({})", args.join(", "));
    model
        .query(&query)
        .unwrap()
        .iter()
        .map(|binding| (pred, args.iter().map(|n| constant(&binding[*n])).collect()))
        .collect()
}

fn ground(fact: &Fact) -> String {
    let args: Vec<String> = fact.1.iter().map(|c| format!("c{c}")).collect();
    format!("p{}({})", fact.0, args.join(", "))
}

/// Every node of a proof graph must hold in the model, cite only lower-numbered nodes, and every
/// negated premise it records must really be absent.
fn check_proof(model: &veritas_infer::Model, graph: &veritas_infer::ProofGraph) {
    assert!(graph.root < graph.nodes.len());
    for (id, node) in graph.nodes.iter().enumerate() {
        assert!(
            model.explain(&node.fact).unwrap().is_some(),
            "{} is cited but does not hold",
            node.fact
        );
        if let veritas_infer::Basis::Rule {
            premises, absent, ..
        } = &node.basis
        {
            assert!(
                premises.iter().all(|&premise| premise < id),
                "premise out of order"
            );
            for text in absent {
                assert!(
                    model.query(text).unwrap().is_empty(),
                    "{text} is both absent and derived"
                );
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn parsing_arbitrary_text_never_panics(text in "\\PC{0,200}") {
        let _ = Program::parse(&text);
    }

    #[test]
    fn parsing_token_soup_never_panics(text in "[a-zA-Z_0-9(),.:%\"\\\\ \\n\\t-]{0,160}") {
        if let Ok(program) = Program::parse(&text) {
            let _ = program.solve(Limits { max_steps: 5_000 });
        }
        let _ = parse_query_atom(&text);
    }

    #[test]
    fn querying_a_model_with_arbitrary_text_never_panics(text in "\\PC{0,80}") {
        let model = Program::parse("p0(c0). p1(c0, c1).").unwrap().solve(Limits::default()).unwrap();
        let _ = model.query(&text);
        let _ = model.explain(&text);
    }

    /// On positive programs the model is exactly the least fixpoint an independent evaluator finds.
    #[test]
    fn positive_programs_match_the_reference_evaluator(rules in program(false)) {
        let source = render(&rules);
        let parsed = Program::parse(&source);
        prop_assert!(parsed.is_ok(), "a safe positive program was refused: {:?}\n{}", parsed.err(), source);
        let model = parsed.unwrap().solve(Limits { max_steps: 2_000_000 }).unwrap();
        let expected = reference(&rules);
        for pred in 0..ARITY.len() {
            let got = query_all(&model, pred);
            let want: BTreeSet<Fact> = expected.iter().filter(|f| f.0 == pred).cloned().collect();
            prop_assert_eq!(got, want, "predicate p{} in\n{}", pred, source);
        }
    }

    /// With negation: either a clean refusal or a model whose every answer has a sound proof.
    #[test]
    fn programs_with_negation_have_coherent_proofs(rules in program(true)) {
        let source = render(&rules);
        let Ok(parsed) = Program::parse(&source) else { return Ok(()) };
        let Ok(model) = parsed.solve(Limits { max_steps: 2_000_000 }) else { return Ok(()) };
        for pred in 0..ARITY.len() {
            for fact in query_all(&model, pred) {
                let proof = model.explain(&ground(&fact)).unwrap();
                prop_assert!(proof.is_some(), "{} is an answer without a proof in\n{}", ground(&fact), source);
                let proof = proof.unwrap();
                prop_assert_eq!(&proof.nodes[proof.root].fact, &ground(&fact));
                check_proof(&model, &proof);
            }
        }
    }

    /// Semi-naive evaluation derives exactly the facts the textbook loop does, with negation too,
    /// and never needs more of the budget.
    #[test]
    fn semi_naive_equals_naive(rules in program(true), steps in 0u64..3_000) {
        let Ok(parsed) = Program::parse(&render(&rules)) else { return Ok(()) };
        let limits = Limits { max_steps: 5_000_000 };
        let naive = parsed.solve_naive(limits, &[]).unwrap();
        let fast = parsed.solve(limits).unwrap();
        for pred in 0..ARITY.len() {
            prop_assert_eq!(query_all(&fast, pred), query_all(&naive, pred), "predicate p{} in\n{}", pred, render(&rules));
        }
        // Under any smaller budget the fast evaluation fails only if the naive one does.
        let small = Limits { max_steps: steps };
        if parsed.solve_naive(small, &[]).is_ok() {
            prop_assert!(parsed.solve(small).is_ok(), "needed more steps than the naive loop under {steps}\n{}", render(&rules));
        }
    }

    /// Per-task input facts take the same three evaluation paths to the same answers, through
    /// recursion and negation over inputs, and under a small budget the fast paths fail only if
    /// the naive one does.
    #[test]
    fn task_facts_agree_across_evaluators(
        a in proptest::collection::btree_set(0u8..CONSTS, 0..5),
        b in proptest::collection::btree_set((0u8..CONSTS, 0u8..CONSTS), 0..9),
        steps in 0u64..400,
    ) {
        const POLICY: &str = "input(a, 1). input(b, 2).\n\
            reach(X) :- a(X).\n\
            reach(Y) :- reach(X), b(X, Y).\n\
            dead(X) :- b(X, Y), not reach(Y).\n\
            lone(X) :- a(X), not b(X, X).\n";
        let program = Program::parse(POLICY).unwrap();
        let mut task: Vec<TaskFact> = a
            .iter()
            .map(|x| TaskFact::parse(&format!("a(c{x})"), "t").unwrap())
            .collect();
        task.extend(b.iter().map(|(x, y)| TaskFact::parse(&format!("b(c{x}, c{y})"), "t").unwrap()));
        let answers = |model: &veritas_infer::Model| -> Vec<String> {
            let mut out = Vec::new();
            for query in ["reach(A)", "dead(A)", "lone(A)"] {
                let mut rows: Vec<String> =
                    model.query(query).unwrap().iter().map(|row| format!("{query}{:?}", row["A"])).collect();
                rows.sort();
                out.extend(rows);
            }
            out
        };
        let big = Limits { max_steps: 5_000_000 };
        let naive = answers(&program.solve_naive(big, &task).unwrap());
        prop_assert_eq!(&answers(&program.solve_with(big, &task).unwrap()), &naive);
        prop_assert_eq!(&answers(&program.solve_unplanned(big, &task).unwrap()), &naive);
        let small = Limits { max_steps: steps };
        if program.solve_naive(small, &task).is_ok() {
            prop_assert!(program.solve_with(small, &task).is_ok(), "needed more steps than naive under {steps}");
        }
    }

    /// Rendering a program's rules and parsing the text gives the same rules back, for any string
    /// constant (quotes, backslashes, control and non-ASCII characters), extreme integers and
    /// anonymous variables.
    #[test]
    fn rendered_rules_parse_back_to_the_same_rules(
        text in proptest::collection::vec(any::<char>(), 0..12).prop_map(|c| c.into_iter().collect::<String>()),
        int in prop_oneof![Just(i64::MIN), Just(i64::MAX), any::<i64>()],
        negated in any::<bool>(),
    ) {
        let escaped = format!("{text:?}");
        let sign = if negated { "not " } else { "" };
        let source = format!(
            "base({escaped}, {int}, sym).\nout(X, _) :- base(X, _, _), {sign}base(_, {int}, Y), other(Y, _).\nother(sym, 1).\n"
        );
        let Ok(program) = Program::parse(&source) else { return Ok(()) };
        let Ok(model) = program.solve(Limits { max_steps: 100_000 }) else { return Ok(()) };
        let rendered: String = (0..model.rules().len())
            .map(|i| format!("{}\n", model.rule_text(i).unwrap()))
            .collect();
        let Ok(again) = Program::parse(&rendered) else {
            return Err(TestCaseError::fail(format!("rendered text does not parse:\n{rendered}")));
        };
        prop_assert_eq!(again.rules(), program.rules(), "\n{}", rendered);
    }

    /// A ground atom written the way the engine writes one (`Value`'s `Display`, as in
    /// `derive.rs::render`) parses back to the same predicate and the same constants: symbols,
    /// extreme integers, strings with quotes, backslashes, control and non-ASCII characters, and
    /// an atom with no arguments.
    #[test]
    fn a_rendered_ground_atom_parses_back_to_the_same_atom(
        pred in prop_oneof![Just("p"), Just("edge"), Just("zero_arity")],
        args in proptest::collection::vec(
            prop_oneof![
                prop_oneof![Just("a"), Just("alice"), Just("x1"), Just("a_b")]
                    .prop_map(|s| Value::Sym(s.to_owned())),
                prop_oneof![Just(i64::MIN), Just(i64::MAX), Just(0i64), any::<i64>()].prop_map(Value::Int),
                proptest::collection::vec(any::<char>(), 0..8)
                    .prop_map(|c| Value::Str(c.into_iter().collect())),
            ],
            0..4,
        ),
    ) {
        let text = if args.is_empty() {
            pred.to_owned()
        } else {
            let shown: Vec<String> = args.iter().map(ToString::to_string).collect();
            format!("{pred}({})", shown.join(", "))
        };
        let Ok(atom) = parse_query_atom(&text) else {
            return Err(TestCaseError::fail(format!("rendered atom does not parse: {text}")));
        };
        prop_assert_eq!(atom.pred, pred, "{}", text);
        let back: Vec<veritas_infer::Term> =
            args.into_iter().map(veritas_infer::Term::Const).collect();
        prop_assert_eq!(atom.args, back, "{}", text);
    }

    /// What the engine does with an answer: write it out as a ground atom and ask the model about
    /// that text. Every answer must be found again, with a proof, whatever its constants hold.
    #[test]
    fn every_answer_written_out_is_a_fact_the_model_holds_and_explains(
        pairs in proptest::collection::vec(
            (
                proptest::collection::vec(any::<char>(), 0..6)
                    .prop_map(|c| c.into_iter().collect::<String>()),
                prop_oneof![Just(i64::MIN), Just(i64::MAX), any::<i64>()],
            ),
            1..5,
        ),
    ) {
        let mut source = String::new();
        for (text, int) in &pairs {
            source.push_str(&format!("base({text:?}, {int}).\n"));
        }
        source.push_str("out(X, Y) :- base(X, Y).\n");
        // Every constant here is written the way `Value` renders it, so the program must parse.
        let program = match Program::parse(&source) {
            Ok(program) => program,
            Err(error) => return Err(TestCaseError::fail(format!("{error}:\n{source}"))),
        };
        let model = program.solve(Limits { max_steps: 100_000 }).unwrap();
        let answers = model.query("out(X, Y)").unwrap();
        prop_assert!(!answers.is_empty());
        for binding in answers {
            let ground = format!("out({}, {})", binding["X"], binding["Y"]);
            prop_assert!(model.holds(&ground).unwrap(), "does not hold: {}", ground);
            prop_assert!(model.explain(&ground).unwrap().is_some(), "no proof: {}", ground);
        }
    }

    /// A tiny budget is an error, never a hang or a partial model.
    #[test]
    fn a_small_budget_fails_cleanly(rules in program(false), steps in 0u64..40) {
        match Program::parse(&render(&rules)).unwrap().solve(Limits { max_steps: steps }) {
            Ok(_) | Err(InferError::BudgetExceeded { .. }) => {}
            Err(other) => prop_assert!(false, "unexpected error {other}"),
        }
    }
}
