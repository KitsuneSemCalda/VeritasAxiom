use super::*;

fn v(name: &str) -> Term {
    Term::Var(name.to_owned())
}
fn c(value: &str) -> Term {
    Term::Const(value.to_owned())
}
fn atom(pred: &str, args: Vec<Term>) -> Atom {
    Atom {
        pred: pred.to_owned(),
        args,
    }
}
fn pos(a: Atom) -> Literal {
    Literal {
        atom: a,
        negated: false,
    }
}
fn neg(a: Atom) -> Literal {
    Literal {
        atom: a,
        negated: true,
    }
}
fn node(pred: &str, args: &[&str], basis: Basis) -> Node {
    Node {
        pred: pred.to_owned(),
        args: args.iter().map(ToString::to_string).collect(),
        basis,
    }
}
fn hash(text: &str) -> String {
    sha256_hex(text)
}

/// 0 input(changed, 1).      3 waived(none).
/// 1 risky(F) :- changed(F), flagged(F).   (flagged is asserted below)
/// 2 review(F) :- risky(F), not waived(F).
/// 4 flagged(a).
fn rules() -> Vec<Rule> {
    vec![
        Rule {
            head: atom("input", vec![c("changed"), c("1")]),
            body: vec![],
        },
        Rule {
            head: atom("risky", vec![v("F")]),
            body: vec![
                pos(atom("changed", vec![v("F")])),
                pos(atom("flagged", vec![v("F")])),
            ],
        },
        Rule {
            head: atom("review", vec![v("F")]),
            body: vec![
                pos(atom("risky", vec![v("F")])),
                neg(atom("waived", vec![v("F")])),
            ],
        },
        Rule {
            head: atom("waived", vec![c("none")]),
            body: vec![],
        },
        Rule {
            head: atom("flagged", vec![c("a")]),
            body: vec![],
        },
    ]
}

fn good() -> Graph {
    Graph {
        nodes: vec![
            node(
                "changed",
                &["a"],
                Basis::Evidence {
                    source: "git_diff".into(),
                    sha256: hash("changed(a)"),
                },
            ),
            node("flagged", &["a"], Basis::Asserted),
            node(
                "risky",
                &["a"],
                Basis::Rule {
                    rule: 1,
                    premises: vec![0, 1],
                    absent: vec![],
                },
            ),
            node(
                "review",
                &["a"],
                Basis::Rule {
                    rule: 2,
                    premises: vec![2],
                    absent: vec!["waived(a)".into()],
                },
            ),
        ],
        root: 3,
    }
}

fn fault(graph: &Graph) -> Fault {
    verify(&rules(), graph).unwrap_err().fault
}

#[test]
fn a_sound_proof_is_accepted_and_reports_what_it_assumes() {
    let report = verify(&rules(), &good()).unwrap();
    assert_eq!(report.nodes, 4);
    assert_eq!(report.negations_assumed, ["waived(a)"]);
}

#[test]
fn a_bad_root_is_refused() {
    let mut g = good();
    g.root = 9;
    assert_eq!(fault(&g), Fault::BadRoot);
    g.nodes.clear();
    g.root = 0;
    assert_eq!(fault(&g), Fault::BadRoot);
}

#[test]
fn an_asserted_node_must_be_a_fact_of_the_rules() {
    let mut g = good();
    g.nodes[1] = node("flagged", &["zzz"], Basis::Asserted);
    assert_eq!(fault(&g), Fault::NotAsserted);
}

#[test]
fn evidence_needs_a_declaration_the_right_arity_and_its_own_hash() {
    let mut g = good();
    g.nodes[0].pred = "undeclared".into();
    assert_eq!(fault(&g), Fault::UndeclaredInput);

    let mut g = good();
    g.nodes[0].args = vec!["a".into(), "b".into()];
    assert_eq!(fault(&g), Fault::UndeclaredInput);

    // A predicate some rule defines cannot be evidence, even if it were declared.
    let mut r = rules();
    r.push(Rule {
        head: atom("input", vec![c("risky"), c("1")]),
        body: vec![],
    });
    let mut g = good();
    g.nodes[2] = node(
        "risky",
        &["a"],
        Basis::Evidence {
            source: "agent".into(),
            sha256: hash("risky(a)"),
        },
    );
    g.nodes.truncate(3);
    g.root = 2;
    assert_eq!(verify(&r, &g).unwrap_err().fault, Fault::UndeclaredInput);

    let mut g = good();
    g.nodes[0].args = vec!["b".into()]; // the hash was for changed(a)
    assert_eq!(fault(&g), Fault::BadHash);
}

#[test]
fn a_rule_node_is_checked_against_the_rule() {
    let mut g = good();
    if let Basis::Rule { rule, .. } = &mut g.nodes[2].basis {
        *rule = 99;
    }
    assert_eq!(fault(&g), Fault::UnknownRule);

    let mut g = good();
    if let Basis::Rule { rule, .. } = &mut g.nodes[2].basis {
        *rule = 3; // a fact
    }
    assert_eq!(fault(&g), Fault::RuleHasNoBody);

    // Too few premises, and one too many.
    let mut g = good();
    if let Basis::Rule { premises, .. } = &mut g.nodes[2].basis {
        premises.pop();
    }
    assert_eq!(fault(&g), Fault::WrongShape);
    let mut g = good();
    if let Basis::Rule { absent, .. } = &mut g.nodes[3].basis {
        absent.clear();
    }
    assert_eq!(fault(&g), Fault::WrongShape);

    // Premises in the wrong order do not match the literals.
    let mut g = good();
    if let Basis::Rule { premises, .. } = &mut g.nodes[2].basis {
        premises.reverse();
    }
    assert_eq!(fault(&g), Fault::PremiseMismatch);

    // A premise that is not lower-numbered, even if it would match.
    let mut g = good();
    g.nodes.push(node("flagged", &["a"], Basis::Asserted));
    if let Basis::Rule { premises, .. } = &mut g.nodes[2].basis {
        premises[1] = 4;
    }
    assert_eq!(fault(&g), Fault::PremiseOrder);
    let mut g = good();
    if let Basis::Rule { premises, .. } = &mut g.nodes[2].basis {
        premises[1] = 2; // itself
    }
    assert_eq!(fault(&g), Fault::PremiseOrder);
}

#[test]
fn inconsistent_bindings_and_wrong_heads_are_refused() {
    // risky(b) from changed(a) and flagged(a): F would be both a and b.
    let mut g = good();
    g.nodes[2].args = vec!["b".into()];
    assert_eq!(fault(&g), Fault::HeadMismatch);

    // Premises that disagree on F.
    let mut g = good();
    g.nodes[0] = node(
        "changed",
        &["b"],
        Basis::Evidence {
            source: "s".into(),
            sha256: hash("changed(b)"),
        },
    );
    assert_eq!(fault(&g), Fault::PremiseMismatch);

    let mut g = good();
    g.nodes[2].pred = "review".into();
    assert_eq!(fault(&g), Fault::HeadMismatch);
}

#[test]
fn a_head_variable_not_bound_by_the_premises_lets_nothing_through() {
    // p(X, Y) :- q(X).  Y is bound by nothing, so p(a, anything) must not verify.
    let r = vec![
        Rule {
            head: atom("q", vec![c("a")]),
            body: vec![],
        },
        Rule {
            head: atom("p", vec![v("X"), v("Y")]),
            body: vec![pos(atom("q", vec![v("X")]))],
        },
    ];
    let g = Graph {
        nodes: vec![
            node("q", &["a"], Basis::Asserted),
            node(
                "p",
                &["a", "forged"],
                Basis::Rule {
                    rule: 1,
                    premises: vec![0],
                    absent: vec![],
                },
            ),
        ],
        root: 1,
    };
    assert_eq!(verify(&r, &g).unwrap_err().fault, Fault::HeadMismatch);
}

#[test]
fn absent_claims_must_be_the_instantiated_negated_literal() {
    let mut g = good();
    if let Basis::Rule { absent, .. } = &mut g.nodes[3].basis {
        absent[0] = "waived(b)".into();
    }
    assert_eq!(fault(&g), Fault::AbsentMismatch);
}

#[test]
fn a_proof_cannot_use_a_fact_and_its_negation() {
    // The graph also proves waived(a)'s pattern: asserting `not waived(a)` is then contradicted.
    let mut r = rules();
    r.push(Rule {
        head: atom("waived", vec![c("a")]),
        body: vec![],
    });
    let mut g = good();
    g.nodes.insert(0, node("waived", &["a"], Basis::Asserted));
    // Re-number: premises shift by one.
    if let Basis::Rule { premises, .. } = &mut g.nodes[3].basis {
        *premises = vec![1, 2];
    }
    if let Basis::Rule { premises, .. } = &mut g.nodes[4].basis {
        *premises = vec![3];
    }
    g.root = 4;
    assert_eq!(verify(&r, &g).unwrap_err().fault, Fault::AbsentContradicted);

    // A fact of the rules denies the claim even when it is not in the graph.
    let mut r = rules();
    r[3] = Rule {
        head: atom("waived", vec![c("a")]),
        body: vec![],
    };
    assert_eq!(
        verify(&r, &good()).unwrap_err().fault,
        Fault::AbsentContradicted
    );
}

#[test]
fn a_wildcard_negation_is_denied_by_any_matching_fact() {
    // blocked(X) :- request(X), not approved(X, _).
    let r = vec![
        Rule {
            head: atom("request", vec![c("d")]),
            body: vec![],
        },
        Rule {
            head: atom("approved", vec![c("d"), c("alice")]),
            body: vec![],
        },
        Rule {
            head: atom("blocked", vec![v("X")]),
            body: vec![
                pos(atom("request", vec![v("X")])),
                neg(atom("approved", vec![v("X"), v("_#1")])),
            ],
        },
    ];
    let g = Graph {
        nodes: vec![
            node("request", &["d"], Basis::Asserted),
            node(
                "blocked",
                &["d"],
                Basis::Rule {
                    rule: 2,
                    premises: vec![0],
                    absent: vec!["approved(d, _)".into()],
                },
            ),
        ],
        root: 1,
    };
    assert_eq!(verify(&r, &g).unwrap_err().fault, Fault::AbsentContradicted);
}

#[test]
fn padding_the_graph_with_unused_nodes_is_refused() {
    let mut g = good();
    g.nodes.insert(1, node("flagged", &["a"], Basis::Asserted));
    // premise ids shift for nodes after the insertion
    if let Basis::Rule { premises, .. } = &mut g.nodes[3].basis {
        *premises = vec![0, 2];
    }
    if let Basis::Rule { premises, .. } = &mut g.nodes[4].basis {
        *premises = vec![3];
    }
    g.root = 4;
    assert_eq!(fault(&g), Fault::Unreachable);
}

#[test]
fn a_shared_premise_is_checked_once_and_used_twice() {
    // top(X) :- left(X), right(X) with left and right both from base(X).
    let r = vec![
        Rule {
            head: atom("base", vec![c("a")]),
            body: vec![],
        },
        Rule {
            head: atom("left", vec![v("X")]),
            body: vec![pos(atom("base", vec![v("X")]))],
        },
        Rule {
            head: atom("right", vec![v("X")]),
            body: vec![pos(atom("base", vec![v("X")]))],
        },
        Rule {
            head: atom("top", vec![v("X")]),
            body: vec![
                pos(atom("left", vec![v("X")])),
                pos(atom("right", vec![v("X")])),
            ],
        },
    ];
    let rule_node = |pred: &str, rule, premises: Vec<usize>| {
        node(
            pred,
            &["a"],
            Basis::Rule {
                rule,
                premises,
                absent: vec![],
            },
        )
    };
    let g = Graph {
        nodes: vec![
            node("base", &["a"], Basis::Asserted),
            rule_node("left", 1, vec![0]),
            rule_node("right", 2, vec![0]),
            rule_node("top", 3, vec![1, 2]),
        ],
        root: 3,
    };
    assert_eq!(verify(&r, &g).unwrap().nodes, 4);
}
