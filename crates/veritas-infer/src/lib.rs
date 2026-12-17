//! A small Datalog engine: facts, rules, stratified negation, a step budget and proof traces.
//!
//! No function symbols exist in the language, so the set of derivable facts is finite and
//! evaluation terminates; the step budget in [`Limits`] still bounds the work, because a finite
//! result can be enormous. Evaluation is bottom-up: each stratum is iterated to a fixpoint, and
//! every derived fact remembers the rule and premises of its first derivation so it can be
//! explained. No IO.
//!
//! ```text
//! parent(alice, bob).
//! ancestor(X, Y) :- parent(X, Y).
//! ancestor(X, Z) :- parent(X, Y), ancestor(Y, Z).
//! blocked(X)     :- request(X), not approved(X).   % `_` is an anonymous variable
//! ```
//!
//! Variables start with an uppercase letter or `_`; constants are lowercase symbols, integers and
//! `"strings"`. Static checks run in [`Program::parse`]: every non-anonymous variable must occur
//! in a positive body literal (safety), arities must agree, and negation must be stratifiable.

mod parse;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use thiserror::Error;

pub use parse::parse_query_atom;

/// A constant.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {
    /// A lowercase symbol such as `alice`.
    Sym(String),
    /// A 64-bit integer.
    Int(i64),
    /// A quoted string.
    Str(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sym(s) => f.write_str(s),
            Self::Int(i) => write!(f, "{i}"),
            Self::Str(s) => write!(f, "{s:?}"),
        }
    }
}

/// A variable or a constant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Term {
    /// A variable. Anonymous variables (`_`) are renamed `_#n`, one per occurrence.
    Var(String),
    /// A constant.
    Const(Value),
}

/// `predicate(term, ...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atom {
    /// Predicate name.
    pub pred: String,
    /// Arguments.
    pub args: Vec<Term>,
}

/// A body literal, possibly negated.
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
    /// The body literals.
    pub body: Vec<Literal>,
}

/// Why a program was refused or a run stopped.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum InferError {
    /// The source does not parse.
    #[error("line {line}: {message}")]
    Syntax {
        /// 1-based line.
        line: usize,
        /// What was expected.
        message: String,
    },
    /// A variable is not bound by a positive body literal.
    #[error("unsafe rule `{rule}`: variable {variable} is not bound by a positive literal")]
    Unsafe {
        /// The rule, rendered.
        rule: String,
        /// The unbound variable.
        variable: String,
    },
    /// A predicate is used with two different arities.
    #[error("predicate {pred} is used with arity {first} and {second}")]
    Arity {
        /// Predicate name.
        pred: String,
        /// First arity seen.
        first: usize,
        /// Conflicting arity.
        second: usize,
    },
    /// Negation is part of a dependency cycle.
    #[error("negation through recursion involving predicate {pred} is not stratifiable")]
    NotStratifiable {
        /// A predicate on the cycle.
        pred: String,
    },
    /// The step budget ran out before a fixpoint.
    #[error("step budget of {steps} exhausted before reaching a fixpoint")]
    BudgetExceeded {
        /// The budget that was exceeded.
        steps: u64,
    },
}

/// Evaluation limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Candidate tuples examined, across all rules and iterations.
    pub max_steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_steps: 1_000_000,
        }
    }
}

/// A checked program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    rules: Vec<Rule>,
    arity: BTreeMap<String, usize>,
    stratum: BTreeMap<String, usize>,
}

type Tuple = Vec<Value>;
type Binding = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Derivation {
    rule: usize,
    premises: Vec<(String, Tuple)>,
    absent: Vec<String>,
}

/// All facts that follow from a [`Program`].
#[derive(Debug, Clone)]
pub struct Model {
    rules: Vec<Rule>,
    facts: BTreeMap<String, BTreeMap<Tuple, Option<Derivation>>>,
}

/// Why a fact holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    /// The fact, rendered.
    pub fact: String,
    /// The rule that derived it; `None` for an asserted fact.
    pub rule: Option<String>,
    /// Proofs of the positive premises.
    pub premises: Vec<Proof>,
    /// Negated premises that held (the atom was absent).
    pub absent: Vec<String>,
}

impl Program {
    /// Parse and check `source`.
    ///
    /// # Errors
    /// [`InferError::Syntax`], [`InferError::Unsafe`], [`InferError::Arity`] or
    /// [`InferError::NotStratifiable`].
    pub fn parse(source: &str) -> Result<Self, InferError> {
        let rules = parse::parse_program(source)?;
        let mut arity = BTreeMap::new();
        for rule in &rules {
            check_safety(rule)?;
            for atom in std::iter::once(&rule.head).chain(rule.body.iter().map(|l| &l.atom)) {
                let first = *arity.entry(atom.pred.clone()).or_insert(atom.args.len());
                if first != atom.args.len() {
                    return Err(InferError::Arity {
                        pred: atom.pred.clone(),
                        first,
                        second: atom.args.len(),
                    });
                }
            }
        }
        let stratum = stratify(&rules, &arity)?;
        Ok(Self {
            rules,
            arity,
            stratum,
        })
    }

    /// The rules and facts, in source order.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Compute every derivable fact, or fail when the budget runs out.
    ///
    /// Work is bounded by `limits.max_steps` candidate tuples. Naive iteration re-examines old
    /// facts on every pass, which is simple and fine for rule sets of constitution size; a
    /// semi-naive variant is the first thing to try if a real workload needs it.
    ///
    /// # Errors
    /// [`InferError::BudgetExceeded`].
    pub fn solve(&self, limits: Limits) -> Result<Model, InferError> {
        let mut facts: BTreeMap<String, BTreeMap<Tuple, Option<Derivation>>> = BTreeMap::new();
        for pred in self.arity.keys() {
            facts.insert(pred.clone(), BTreeMap::new());
        }
        for rule in self.rules.iter().filter(|rule| rule.body.is_empty()) {
            let tuple = rule
                .head
                .args
                .iter()
                .filter_map(|term| match term {
                    Term::Const(value) => Some(value.clone()),
                    Term::Var(_) => None,
                })
                .collect();
            facts
                .entry(rule.head.pred.clone())
                .or_default()
                .insert(tuple, None);
        }
        let mut steps = 0u64;
        let top = self.stratum.values().copied().max().unwrap_or(0);
        for level in 0..=top {
            let in_level: Vec<usize> = self
                .rules
                .iter()
                .enumerate()
                .filter(|(_, rule)| !rule.body.is_empty() && self.stratum[&rule.head.pred] == level)
                .map(|(index, _)| index)
                .collect();
            loop {
                let mut derived: BTreeMap<(String, Tuple), Derivation> = BTreeMap::new();
                for &index in &in_level {
                    self.apply_rule(index, &facts, &mut derived, &mut steps, limits)?;
                }
                if derived.is_empty() {
                    break;
                }
                for ((pred, tuple), derivation) in derived {
                    facts
                        .entry(pred)
                        .or_default()
                        .entry(tuple)
                        .or_insert(Some(derivation));
                }
            }
        }
        Ok(Model {
            rules: self.rules.clone(),
            facts,
        })
    }

    fn apply_rule(
        &self,
        index: usize,
        facts: &BTreeMap<String, BTreeMap<Tuple, Option<Derivation>>>,
        derived: &mut BTreeMap<(String, Tuple), Derivation>,
        steps: &mut u64,
        limits: Limits,
    ) -> Result<(), InferError> {
        let rule = &self.rules[index];
        // Positive literals first so every variable a negated literal needs is already bound.
        let mut order: Vec<&Literal> = rule.body.iter().filter(|l| !l.negated).collect();
        order.extend(rule.body.iter().filter(|l| l.negated));
        let mut frontier = vec![(Binding::new(), Vec::new(), Vec::new())];
        for literal in order {
            let mut next = Vec::new();
            let table = facts.get(&literal.atom.pred);
            for (binding, premises, absent) in frontier {
                let mut any = false;
                for tuple in table.into_iter().flat_map(BTreeMap::keys) {
                    *steps += 1;
                    if *steps > limits.max_steps {
                        return Err(InferError::BudgetExceeded {
                            steps: limits.max_steps,
                        });
                    }
                    let Some(extended) = unify(&literal.atom.args, tuple, &binding) else {
                        continue;
                    };
                    any = true;
                    if literal.negated {
                        break;
                    }
                    let mut premises = premises.clone();
                    premises.push((literal.atom.pred.clone(), tuple.clone()));
                    next.push((extended, premises, absent.clone()));
                }
                if literal.negated && !any {
                    let mut absent = absent;
                    absent.push(render_atom(&literal.atom, &binding));
                    next.push((binding, premises, absent));
                }
            }
            frontier = next;
            if frontier.is_empty() {
                return Ok(());
            }
        }
        for (binding, premises, absent) in frontier {
            let tuple: Tuple = rule
                .head
                .args
                .iter()
                .filter_map(|term| match term {
                    Term::Const(value) => Some(value.clone()),
                    Term::Var(name) => binding.get(name).cloned(),
                })
                .collect();
            let known = facts
                .get(&rule.head.pred)
                .is_some_and(|table| table.contains_key(&tuple));
            if !known {
                derived
                    .entry((rule.head.pred.clone(), tuple))
                    .or_insert(Derivation {
                        rule: index,
                        premises,
                        absent,
                    });
            }
        }
        Ok(())
    }
}

impl Model {
    /// Every binding of the variables in `query` (an atom such as `ancestor(alice, X)`).
    ///
    /// # Errors
    /// [`InferError::Syntax`] when `query` is not a single atom.
    pub fn query(&self, query: &str) -> Result<Vec<BTreeMap<String, Value>>, InferError> {
        let atom = parse_query_atom(query)?;
        let Some(table) = self.facts.get(&atom.pred) else {
            return Ok(Vec::new());
        };
        Ok(table
            .keys()
            .filter_map(|tuple| unify(&atom.args, tuple, &Binding::new()))
            .collect())
    }

    /// The proof of a ground fact such as `ancestor(alice, carol)`, or `None` if it does not hold.
    ///
    /// # Errors
    /// [`InferError::Syntax`] when `fact` is not a single ground atom.
    pub fn explain(&self, fact: &str) -> Result<Option<Proof>, InferError> {
        let atom = parse_query_atom(fact)?;
        let tuple: Option<Tuple> = atom
            .args
            .iter()
            .map(|term| match term {
                Term::Const(value) => Some(value.clone()),
                Term::Var(_) => None,
            })
            .collect();
        let tuple = tuple.ok_or_else(|| InferError::Syntax {
            line: 1,
            message: "explain needs a ground atom".to_owned(),
        })?;
        Ok(self.proof(&atom.pred, &tuple))
    }

    fn proof(&self, pred: &str, tuple: &Tuple) -> Option<Proof> {
        let entry = self.facts.get(pred)?.get(tuple)?;
        let fact = render_tuple(pred, tuple);
        Some(match entry {
            None => Proof {
                fact,
                rule: None,
                premises: Vec::new(),
                absent: Vec::new(),
            },
            Some(derivation) => Proof {
                fact,
                rule: Some(render_rule(&self.rules[derivation.rule])),
                premises: derivation
                    .premises
                    .iter()
                    .filter_map(|(pred, tuple)| self.proof(pred, tuple))
                    .collect(),
                absent: derivation.absent.clone(),
            },
        })
    }
}

fn unify(args: &[Term], tuple: &[Value], binding: &Binding) -> Option<Binding> {
    if args.len() != tuple.len() {
        return None;
    }
    // Check first and clone only on success: most candidate tuples fail, and cloning the
    // binding for each of them dominated the cost of a join.
    let mut added: Vec<(&str, &Value)> = Vec::new();
    for (term, value) in args.iter().zip(tuple) {
        match term {
            Term::Const(constant) if constant != value => return None,
            Term::Const(_) => {}
            Term::Var(name) => {
                let bound = binding.get(name).or_else(|| {
                    added
                        .iter()
                        .find(|(var, _)| var == name)
                        .map(|(_, value)| *value)
                });
                match bound {
                    Some(bound) if bound != value => return None,
                    Some(_) => {}
                    None => added.push((name, value)),
                }
            }
        }
    }
    let mut out = binding.clone();
    for (name, value) in added {
        out.insert(name.to_owned(), value.clone());
    }
    Some(out)
}

fn is_anonymous(name: &str) -> bool {
    name.starts_with("_#")
}

fn check_safety(rule: &Rule) -> Result<(), InferError> {
    let bound: BTreeSet<&str> = rule
        .body
        .iter()
        .filter(|literal| !literal.negated)
        .flat_map(|literal| &literal.atom.args)
        .filter_map(|term| match term {
            Term::Var(name) => Some(name.as_str()),
            Term::Const(_) => None,
        })
        .collect();
    let needs = rule.head.args.iter().chain(
        rule.body
            .iter()
            .filter(|literal| literal.negated)
            .flat_map(|literal| &literal.atom.args),
    );
    for term in needs {
        if let Term::Var(name) = term
            // Anonymous variables inside a negated literal mean "no such tuple exists".
            && !bound.contains(name.as_str())
            && !(is_anonymous(name)
                && !rule.head.args.contains(term))
        {
            return Err(InferError::Unsafe {
                rule: render_rule(rule),
                variable: name.clone(),
            });
        }
    }
    Ok(())
}

/// Assign each predicate the lowest stratum such that positive dependencies are not above it and
/// negative ones are strictly below it. More strata than predicates means a cycle through negation.
fn stratify(
    rules: &[Rule],
    arity: &BTreeMap<String, usize>,
) -> Result<BTreeMap<String, usize>, InferError> {
    let mut stratum: BTreeMap<String, usize> = arity.keys().map(|p| (p.clone(), 0)).collect();
    let limit = arity.len();
    loop {
        let mut changed = false;
        for rule in rules {
            for literal in &rule.body {
                let needed = stratum[&literal.atom.pred] + usize::from(literal.negated);
                let head = stratum.get_mut(&rule.head.pred);
                if let Some(head) = head
                    && *head < needed
                {
                    if needed > limit {
                        return Err(InferError::NotStratifiable {
                            pred: rule.head.pred.clone(),
                        });
                    }
                    *head = needed;
                    changed = true;
                }
            }
        }
        if !changed {
            return Ok(stratum);
        }
    }
}

fn render_atom(atom: &Atom, binding: &Binding) -> String {
    render_terms(
        &atom.pred,
        atom.args.iter().map(|term| match term {
            Term::Const(value) => value.to_string(),
            Term::Var(name) => binding
                .get(name)
                .map_or_else(|| "_".to_owned(), ToString::to_string),
        }),
    )
}

fn render_tuple(pred: &str, tuple: &[Value]) -> String {
    render_terms(pred, tuple.iter().map(ToString::to_string))
}

fn render_terms(pred: &str, args: impl Iterator<Item = String>) -> String {
    let args: Vec<String> = args.collect();
    if args.is_empty() {
        pred.to_owned()
    } else {
        format!("{pred}({})", args.join(", "))
    }
}

fn render_rule(rule: &Rule) -> String {
    let show = |atom: &Atom| {
        render_terms(
            &atom.pred,
            atom.args.iter().map(|term| match term {
                Term::Const(value) => value.to_string(),
                Term::Var(name) if is_anonymous(name) => "_".to_owned(),
                Term::Var(name) => name.clone(),
            }),
        )
    };
    if rule.body.is_empty() {
        return format!("{}.", show(&rule.head));
    }
    let body: Vec<String> = rule
        .body
        .iter()
        .map(|l| format!("{}{}", if l.negated { "not " } else { "" }, show(&l.atom)))
        .collect();
    format!("{} :- {}.", show(&rule.head), body.join(", "))
}

#[cfg(test)]
mod tests;
