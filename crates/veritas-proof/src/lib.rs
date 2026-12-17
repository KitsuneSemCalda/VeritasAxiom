//! An independent, small checker for proof graphs.
//!
//! It knows nothing about how a Datalog engine evaluates: it receives the rules and a proof graph
//! in this crate's own types and checks every step by matching, so a bug in the engine's search
//! cannot also hide in the checker. [`verify`] accepts a graph only when
//!
//! - every `Asserted` node is a ground fact written in the rules;
//! - every `Evidence` node names a predicate declared with `input(name, arity).`, that no rule
//!   defines, and carries the SHA-256 of its own text;
//! - every `Rule` node instantiates a rule: its premises match the rule's positive literals in
//!   order under one consistent binding, every head variable is bound by them, and the head is
//!   the node's fact;
//! - premises always have lower ids than the node that uses them (so the graph is acyclic), and
//!   every node is reachable from the root.
//!
//! What it cannot check: that a negated literal really has no derivation. That needs the whole
//! model, so each such claim is returned in [`Report::negations_assumed`] for the caller to
//! confirm; the checker only rejects a claim that the graph itself contradicts.
//!
//! Constants and arguments are compared as rendered text, exactly as the engine prints them.
//! Variables named `_#...` are anonymous: each occurrence matches anything and binds nothing.
//! No IO.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use sha2::{Digest, Sha256};

/// A variable or a rendered constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    /// A variable; names starting with `_#` are anonymous.
    Var(String),
    /// A constant, rendered.
    Const(String),
}

/// `pred(term, ...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atom {
    /// Predicate name.
    pub pred: String,
    /// Arguments.
    pub args: Vec<Term>,
}

/// A body literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    /// The atom.
    pub atom: Atom,
    /// Whether it is `not atom`.
    pub negated: bool,
}

/// `head :- body.`; a fact has an empty body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The head.
    pub head: Atom,
    /// The body.
    pub body: Vec<Literal>,
}

/// How a node claims to hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// Written in the rules.
    Asserted,
    /// Supplied for the task.
    Evidence {
        /// Unverified source label (not checked here).
        source: String,
        /// Hex SHA-256 of the fact's text.
        sha256: String,
    },
    /// Derived by `rules[rule]`.
    Rule {
        /// Index into the rules slice.
        rule: usize,
        /// Node ids matching the rule's positive literals, in order.
        premises: Vec<usize>,
        /// The rule's negated literals, instantiated, in order (`_` for any value).
        absent: Vec<String>,
    },
}

/// One claimed fact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Predicate name.
    pub pred: String,
    /// Arguments, rendered.
    pub args: Vec<String>,
    /// Why it holds.
    pub basis: Basis,
}

/// A proof: nodes with premises before the nodes that use them, and the claimed conclusion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graph {
    /// The nodes.
    pub nodes: Vec<Node>,
    /// The fact being proved.
    pub root: usize,
}

/// What a successful check established and what it left to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Nodes checked.
    pub nodes: usize,
    /// Negated literals the proof relies on, which this checker cannot confirm.
    pub negations_assumed: Vec<String>,
}

/// Why a step was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fault {
    /// The root is not a node.
    BadRoot,
    /// An `Asserted` node is not a ground fact of the rules.
    NotAsserted,
    /// An `Evidence` node is not for a declared input predicate of that arity.
    UndeclaredInput,
    /// The evidence hash is not the SHA-256 of the fact's text.
    BadHash,
    /// The rule index is out of range.
    UnknownRule,
    /// The rule is a fact, so it cannot derive anything from premises.
    RuleHasNoBody,
    /// The number of premises or absent literals differs from the rule's.
    WrongShape,
    /// A premise id is not lower than the node's own id.
    PremiseOrder,
    /// A premise does not match its literal, or bindings disagree.
    PremiseMismatch,
    /// The head does not match the node, or a head variable is not bound by the premises.
    HeadMismatch,
    /// An absent literal is not the rule's negated literal instantiated.
    AbsentMismatch,
    /// The graph itself contains a fact an absent literal denies.
    AbsentContradicted,
    /// The node is not used by the conclusion.
    Unreachable,
}

/// A refused proof: which node and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejected {
    /// Node id the fault concerns.
    pub node: usize,
    /// The fault.
    pub fault: Fault,
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "node {}: {:?}", self.node, self.fault)
    }
}

impl std::error::Error for Rejected {}

fn anonymous(name: &str) -> bool {
    name.starts_with("_#")
}

fn render(pred: &str, args: &[String]) -> String {
    if args.is_empty() {
        pred.to_owned()
    } else {
        format!("{pred}({})", args.join(", "))
    }
}

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

type Binding<'a> = BTreeMap<&'a str, &'a str>;

/// Match literal arguments against values, extending `binding`; false on any disagreement.
fn unify<'a>(terms: &'a [Term], values: &'a [String], binding: &mut Binding<'a>) -> bool {
    if terms.len() != values.len() {
        return false;
    }
    terms.iter().zip(values).all(|(term, value)| match term {
        Term::Const(constant) => constant == value,
        Term::Var(name) if anonymous(name) => true,
        Term::Var(name) => *binding.entry(name).or_insert(value) == value,
    })
}

/// Check `graph` against `rules`.
///
/// # Errors
/// [`Rejected`] naming the first node that fails, in id order.
pub fn verify(rules: &[Rule], graph: &Graph) -> Result<Report, Rejected> {
    let reject = |node, fault| Err(Rejected { node, fault });
    if graph.root >= graph.nodes.len() {
        return reject(graph.root, Fault::BadRoot);
    }

    // Ground facts written in the rules, and the declared input predicates.
    let mut asserted: BTreeSet<String> = BTreeSet::new();
    let mut known: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut inputs: BTreeMap<&str, &str> = BTreeMap::new();
    for rule in rules.iter().filter(|rule| rule.body.is_empty()) {
        let args: Option<Vec<&str>> = rule
            .head
            .args
            .iter()
            .map(|term| match term {
                Term::Const(value) => Some(value.as_str()),
                Term::Var(_) => None,
            })
            .collect();
        let Some(args) = args else { continue };
        asserted.insert(render(
            &rule.head.pred,
            &args.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ));
        if rule.head.pred == "input"
            && let [name, arity] = args.as_slice()
        {
            inputs.insert(name, arity);
        }
        known.push((&rule.head.pred, args));
    }
    for node in &graph.nodes {
        known.push((&node.pred, node.args.iter().map(String::as_str).collect()));
    }

    let mut absent_all = Vec::new();
    for (id, node) in graph.nodes.iter().enumerate() {
        match &node.basis {
            Basis::Asserted => {
                if !asserted.contains(&render(&node.pred, &node.args)) {
                    return reject(id, Fault::NotAsserted);
                }
            }
            Basis::Evidence { sha256, .. } => {
                let declared =
                    inputs.get(node.pred.as_str()) == Some(&node.args.len().to_string().as_str());
                if !declared || rules.iter().any(|rule| rule.head.pred == node.pred) {
                    return reject(id, Fault::UndeclaredInput);
                }
                if *sha256 != sha256_hex(&render(&node.pred, &node.args)) {
                    return reject(id, Fault::BadHash);
                }
            }
            Basis::Rule {
                rule,
                premises,
                absent,
            } => {
                check_rule(rules, graph, id, *rule, premises, absent, &known)?;
                absent_all.extend(absent.iter().cloned());
            }
        }
    }

    // Everything must serve the conclusion: premises have lower ids, so one backward pass suffices.
    let mut used = vec![false; graph.nodes.len()];
    used[graph.root] = true;
    for id in (0..graph.nodes.len()).rev() {
        if used[id]
            && let Basis::Rule { premises, .. } = &graph.nodes[id].basis
        {
            for &premise in premises {
                used[premise] = true;
            }
        }
    }
    if let Some(id) = used.iter().position(|used| !used) {
        return reject(id, Fault::Unreachable);
    }
    Ok(Report {
        nodes: graph.nodes.len(),
        negations_assumed: absent_all,
    })
}

fn check_rule(
    rules: &[Rule],
    graph: &Graph,
    id: usize,
    rule: usize,
    premises: &[usize],
    absent: &[String],
    known: &[(&str, Vec<&str>)],
) -> Result<(), Rejected> {
    let fail = |fault| Err(Rejected { node: id, fault });
    let node = &graph.nodes[id];
    let Some(rule) = rules.get(rule) else {
        return fail(Fault::UnknownRule);
    };
    if rule.body.is_empty() {
        return fail(Fault::RuleHasNoBody);
    }
    let positive: Vec<&Literal> = rule.body.iter().filter(|l| !l.negated).collect();
    let negative: Vec<&Literal> = rule.body.iter().filter(|l| l.negated).collect();
    if premises.len() != positive.len() || absent.len() != negative.len() {
        return fail(Fault::WrongShape);
    }

    let mut binding = Binding::new();
    for (literal, &premise) in positive.iter().zip(premises) {
        if premise >= id {
            return fail(Fault::PremiseOrder);
        }
        let premise = &graph.nodes[premise];
        if premise.pred != literal.atom.pred
            || !unify(&literal.atom.args, &premise.args, &mut binding)
        {
            return fail(Fault::PremiseMismatch);
        }
    }

    // The head must be the node, and every head variable must come from the premises: a variable
    // bound only by the head would let any value through.
    let head = &rule.head;
    let head_matches = head.pred == node.pred
        && head.args.len() == node.args.len()
        && head
            .args
            .iter()
            .zip(&node.args)
            .all(|(term, value)| match term {
                Term::Const(constant) => constant == value,
                Term::Var(name) => {
                    !anonymous(name) && binding.get(name.as_str()) == Some(&value.as_str())
                }
            });
    if !head_matches {
        return fail(Fault::HeadMismatch);
    }

    for (literal, claimed) in negative.iter().zip(absent) {
        // `None` is a wildcard; an unbound named variable cannot be instantiated.
        let mut pattern: Vec<Option<&str>> = Vec::new();
        for term in &literal.atom.args {
            pattern.push(match term {
                Term::Const(constant) => Some(constant.as_str()),
                Term::Var(name) if anonymous(name) => None,
                Term::Var(name) => match binding.get(name.as_str()) {
                    Some(value) => Some(value),
                    None => return fail(Fault::AbsentMismatch),
                },
            });
        }
        let rendered: Vec<String> = pattern
            .iter()
            .map(|arg| arg.unwrap_or("_").to_owned())
            .collect();
        if *claimed != render(&literal.atom.pred, &rendered) {
            return fail(Fault::AbsentMismatch);
        }
        let denied = known.iter().any(|(pred, args)| {
            *pred == literal.atom.pred
                && args.len() == pattern.len()
                && args
                    .iter()
                    .zip(&pattern)
                    .all(|(arg, want)| want.is_none_or(|want| want == *arg))
        });
        if denied {
            return fail(Fault::AbsentContradicted);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
