//! Builders shared by the proof test files.
#![allow(dead_code)]

use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use veritas_proof::{Atom, Basis, Graph, Literal, Node, Rule, Term};

pub fn v(name: &str) -> Term {
    Term::Var(name.to_owned())
}
pub fn c(value: &str) -> Term {
    Term::Const(value.to_owned())
}
pub fn atom(pred: &str, args: Vec<Term>) -> Atom {
    Atom {
        pred: pred.to_owned(),
        args,
    }
}
pub fn pos(a: Atom) -> Literal {
    Literal {
        atom: a,
        negated: false,
    }
}
pub fn neg(a: Atom) -> Literal {
    Literal {
        atom: a,
        negated: true,
    }
}
pub fn fact(a: Atom) -> Rule {
    Rule {
        head: a,
        body: vec![],
    }
}
pub fn rule(head: Atom, body: Vec<Literal>) -> Rule {
    Rule { head, body }
}
pub fn node(pred: &str, args: &[&str], basis: Basis) -> Node {
    Node {
        pred: pred.to_owned(),
        args: args.iter().map(ToString::to_string).collect(),
        basis,
    }
}
pub fn sha(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}
pub fn evidence(text: &str) -> Basis {
    Basis::Evidence {
        source: "test".into(),
        sha256: sha(text),
    }
}
pub fn derived(rule: usize, premises: &[usize], absent: &[&str]) -> Basis {
    Basis::Rule {
        rule,
        premises: premises.to_vec(),
        absent: absent.iter().map(ToString::to_string).collect(),
    }
}

/// A small release-policy program:
///
/// ```text
/// 0 input(changed, 1).
/// 1 flagged(a).            2 waived(none).
/// 3 risky(F)  :- changed(F), flagged(F).
/// 4 review(F) :- risky(F), not waived(F).
/// ```
pub fn policy() -> Vec<Rule> {
    vec![
        fact(atom("input", vec![c("changed"), c("1")])),
        fact(atom("flagged", vec![c("a")])),
        fact(atom("waived", vec![c("none")])),
        rule(
            atom("risky", vec![v("F")]),
            vec![
                pos(atom("changed", vec![v("F")])),
                pos(atom("flagged", vec![v("F")])),
            ],
        ),
        rule(
            atom("review", vec![v("F")]),
            vec![
                pos(atom("risky", vec![v("F")])),
                neg(atom("waived", vec![v("F")])),
            ],
        ),
    ]
}

/// The proof of `review(a)` under [`policy`].
pub fn review_proof() -> Graph {
    Graph {
        nodes: vec![
            node("changed", &["a"], evidence("changed(a)")),
            node("flagged", &["a"], Basis::Asserted),
            node("risky", &["a"], derived(3, &[0, 1], &[])),
            node("review", &["a"], derived(4, &[2], &["waived(a)"])),
        ],
        root: 3,
    }
}
