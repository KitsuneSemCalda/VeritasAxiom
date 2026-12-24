//! Mutation audit of the checker: every single-field change to the reference proof, and to the
//! rules it is checked against, is refused, except the changes that cannot affect the proof.
//! `mod common` builds the policy of `unit.rs`.

mod common;

use common::*;
use veritas_proof::{Basis, Graph, Term, verify};

/// Every graph one field away from `base`.
fn graph_mutants(base: &Graph) -> Vec<(String, Graph)> {
    let mut out: Vec<(String, Graph)> = Vec::new();
    let mut add = |label: String, edit: &dyn Fn(&mut Graph)| {
        let mut g = base.clone();
        edit(&mut g);
        out.push((label, g));
    };
    add("root moved".into(), &|g| g.root = 2);
    add("root out of range".into(), &|g| g.root = g.nodes.len());
    for (i, node) in base.nodes.iter().enumerate() {
        add(format!("node {i}: predicate"), &|g| {
            g.nodes[i].pred.push('x')
        });
        add(format!("node {i}: argument dropped"), &|g| {
            g.nodes[i].args.pop();
        });
        add(format!("node {i}: argument added"), &|g| {
            g.nodes[i].args.push("a".into());
        });
        for j in 0..node.args.len() {
            add(format!("node {i}: argument {j}"), &|g| {
                g.nodes[i].args[j] = "zz".into()
            });
        }
        match &node.basis {
            Basis::Asserted => {
                add(format!("node {i}: asserted -> evidence"), &|g| {
                    g.nodes[i].basis = evidence(&format!("{}(a)", g.nodes[i].pred));
                });
            }
            Basis::Evidence { .. } => {
                add(format!("node {i}: evidence -> asserted"), &|g| {
                    g.nodes[i].basis = Basis::Asserted
                });
                add(format!("node {i}: hash"), &|g| {
                    if let Basis::Evidence { sha256, .. } = &mut g.nodes[i].basis {
                        sha256.replace_range(0..1, if sha256.starts_with('0') { "1" } else { "0" });
                    }
                });
                add(format!("node {i}: hash emptied"), &|g| {
                    if let Basis::Evidence { sha256, .. } = &mut g.nodes[i].basis {
                        sha256.clear();
                    }
                });
            }
            Basis::Rule {
                rule,
                premises,
                absent,
            } => {
                add(format!("node {i}: rule + 1"), &|g| {
                    if let Basis::Rule { rule, .. } = &mut g.nodes[i].basis {
                        *rule += 1;
                    }
                });
                add(format!("node {i}: rule out of range"), &|g| {
                    if let Basis::Rule { rule, .. } = &mut g.nodes[i].basis {
                        *rule = 99;
                    }
                });
                add(format!("node {i}: rule -> asserted"), &|g| {
                    g.nodes[i].basis = Basis::Asserted
                });
                let _ = rule;
                for p in 0..premises.len() {
                    for other in 0..base.nodes.len() {
                        if other != premises[p] {
                            add(format!("node {i}: premise {p} -> {other}"), &|g| {
                                if let Basis::Rule { premises, .. } = &mut g.nodes[i].basis {
                                    premises[p] = other;
                                }
                            });
                        }
                    }
                    add(format!("node {i}: premise {p} dropped"), &|g| {
                        if let Basis::Rule { premises, .. } = &mut g.nodes[i].basis {
                            premises.remove(p);
                        }
                    });
                }
                add(format!("node {i}: premise added"), &|g| {
                    if let Basis::Rule { premises, .. } = &mut g.nodes[i].basis {
                        premises.push(0);
                    }
                });
                for a in 0..absent.len() {
                    add(format!("node {i}: absent {a} changed"), &|g| {
                        if let Basis::Rule { absent, .. } = &mut g.nodes[i].basis {
                            absent[a] = "waived(b)".into();
                        }
                    });
                    add(format!("node {i}: absent {a} wildcard"), &|g| {
                        if let Basis::Rule { absent, .. } = &mut g.nodes[i].basis {
                            absent[a] = "waived(_)".into();
                        }
                    });
                    add(format!("node {i}: absent {a} dropped"), &|g| {
                        if let Basis::Rule { absent, .. } = &mut g.nodes[i].basis {
                            absent.remove(a);
                        }
                    });
                }
                add(format!("node {i}: absent added"), &|g| {
                    if let Basis::Rule { absent, .. } = &mut g.nodes[i].basis {
                        absent.push("waived(a)".into());
                    }
                });
            }
        }
    }
    // A fact the proof's own negation denies, added anywhere before the conclusion.
    add("contradicting node inserted".into(), &|g| {
        g.nodes.insert(0, node("waived", &["a"], Basis::Asserted));
        g.root += 1;
        for n in &mut g.nodes {
            if let Basis::Rule { premises, .. } = &mut n.basis {
                for p in premises {
                    *p += 1;
                }
            }
        }
    });
    add("unused node appended".into(), &|g| {
        g.nodes.push(node("flagged", &["a"], Basis::Asserted));
    });
    out
}

#[test]
fn every_single_field_change_to_the_proof_is_refused() {
    let rules = policy();
    let base = review_proof();
    assert!(verify(&rules, &base).is_ok());
    let mutants = graph_mutants(&base);
    assert!(mutants.len() >= 40, "{} mutants", mutants.len());
    let accepted: Vec<&str> = mutants
        .iter()
        .filter(|(_, g)| verify(&rules, g).is_ok())
        .map(|(label, _)| label.as_str())
        .collect();
    assert!(accepted.is_empty(), "accepted mutants: {accepted:#?}");
}

#[test]
fn the_evidence_source_label_is_the_one_field_that_may_change() {
    let mut g = review_proof();
    if let Basis::Evidence { source, .. } = &mut g.nodes[0].basis {
        *source = "someone else".into();
    }
    assert!(verify(&policy(), &g).is_ok());
}

#[test]
fn every_single_change_to_a_rule_the_proof_uses_is_refused() {
    let base = review_proof();
    let used: Vec<usize> = (0..policy().len()).filter(|i| *i != 2).collect(); // waived(none) is unused
    let mut accepted = Vec::new();
    for &r in &used {
        let mut variants: Vec<(String, Vec<veritas_proof::Rule>)> = Vec::new();
        let drop = |rules: &mut Vec<veritas_proof::Rule>| {
            rules.remove(r);
        };
        let mut v1 = policy();
        drop(&mut v1);
        variants.push((format!("rule {r} dropped"), v1));
        let mut v2 = policy();
        v2[r].head.pred.push('x');
        variants.push((format!("rule {r} head predicate"), v2));
        for a in 0..policy()[r].head.args.len() {
            let mut v3 = policy();
            v3[r].head.args[a] = Term::Const("zz".into());
            variants.push((format!("rule {r} head argument {a}"), v3));
        }
        for b in 0..policy()[r].body.len() {
            let mut v4 = policy();
            v4[r].body[b].negated = !v4[r].body[b].negated;
            variants.push((format!("rule {r} literal {b} negation flipped"), v4));
            let mut v5 = policy();
            v5[r].body.remove(b);
            variants.push((format!("rule {r} literal {b} dropped"), v5));
            let mut v6 = policy();
            v6[r].body[b].atom.pred.push('x');
            variants.push((format!("rule {r} literal {b} predicate"), v6));
        }
        for (label, rules) in variants {
            if verify(&rules, &base).is_ok() {
                accepted.push(label);
            }
        }
    }
    assert!(accepted.is_empty(), "accepted rule mutants: {accepted:#?}");
}
