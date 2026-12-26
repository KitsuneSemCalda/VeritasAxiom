//! A small Datalog engine: facts, rules, stratified negation, a step budget and proof traces.
//!
//! No function symbols exist in the language, so the set of derivable facts is finite and
//! evaluation terminates; the step budget in [`Limits`] still bounds the work, because a finite
//! result can be enormous. Evaluation is bottom-up: each stratum is iterated to a fixpoint, and
//! every derived fact remembers the rule and premises of its first derivation so it can be
//! explained as a proof graph. No IO.
//!
//! Per-task facts: the program declares which predicates the caller may assert with
//! `input(name, arity).` facts, and [`Program::solve_with`] accepts [`TaskFact`]s for exactly those
//! predicates. Each one is recorded as evidence (a source label and the SHA-256 of its text) and
//! appears in proofs as such; nothing persists between calls.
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
use std::fmt::{self, Write as _};

use sha2::{Digest, Sha256};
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
    /// An `input` declaration or a task fact is not acceptable.
    #[error("{message}")]
    Input {
        /// What is wrong.
        message: String,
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
    /// Candidate tuples examined, across all rules and iterations. It also caps the partial
    /// bindings a single join keeps at `max_steps / 8` (at least 1024), which bounds its memory.
    pub max_steps: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_steps: 1_000_000,
        }
    }
}

/// Partial bindings one join may hold at once: an eighth of the step budget, but never fewer
/// than this many, so a small budget still lets a small join finish.
const MIN_BINDINGS: usize = 1_024;

/// The value a literal's first argument has already, from a constant or a bound variable.
fn known_first<'a>(literal: &'a Literal, binding: &'a Binding) -> Option<&'a Value> {
    match literal.atom.args.first()? {
        Term::Const(value) => Some(value),
        Term::Var(name) => binding.get(name),
    }
}

fn max_bindings(limits: Limits) -> usize {
    usize::try_from(limits.max_steps / 8)
        .unwrap_or(usize::MAX)
        .max(MIN_BINDINGS)
}

/// How a program is evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Strategy {
    /// Every pass re-derives from every fact, scanning whole tables, joining in written order. The
    /// independent reference.
    Naive,
    /// Each pass starts from what the last one derived and looks tuples up by a known first
    /// argument, joining in written order.
    SemiNaive,
    /// Semi-naive, joining in an order that avoids cartesian products where the written one does
    /// not.
    Planned,
}

/// The order to join the positive literals of a body, as indices into it.
///
/// The first literal stays first. After that the next is the first remaining one that can use what
/// is already bound: it shares a variable with the literals placed, or its first argument is a
/// constant (so it can be looked up), or it has no variables. Failing that, the first remaining
/// one. A body whose written order already has that property keeps it exactly, so nothing that
/// worked before changes; one that joins two unrelated literals first and a connecting one later
/// stops building the product between them.
fn plan(positives: &[&Literal]) -> Vec<usize> {
    let mut bound: BTreeSet<&str> = BTreeSet::new();
    let mut left: Vec<usize> = (0..positives.len()).collect();
    let mut order = Vec::with_capacity(positives.len());
    while !left.is_empty() {
        let pick = if order.is_empty() {
            0
        } else {
            left.iter()
                .position(|&at| usable(positives[at], &bound))
                .unwrap_or(0)
        };
        let at = left.remove(pick);
        for term in &positives[at].atom.args {
            if let Term::Var(name) = term {
                bound.insert(name);
            }
        }
        order.push(at);
    }
    order
}

fn usable(literal: &Literal, bound: &BTreeSet<&str>) -> bool {
    let args = &literal.atom.args;
    matches!(args.first(), Some(Term::Const(_)))
        || args.iter().all(|term| matches!(term, Term::Const(_)))
        || args
            .iter()
            .any(|term| matches!(term, Term::Var(name) if bound.contains(name.as_str())))
}

/// A checked program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    rules: Vec<Rule>,
    arity: BTreeMap<String, usize>,
    stratum: BTreeMap<String, usize>,
    inputs: BTreeMap<String, usize>,
}

type Tuple = Vec<Value>;
type Binding = BTreeMap<String, Value>;
type Delta = BTreeMap<String, BTreeSet<Tuple>>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Derivation {
    rule: usize,
    premises: Vec<(String, Tuple)>,
    absent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Origin {
    /// A fact written in the program.
    Asserted,
    /// A task fact; the index is into `Model::evidence`.
    Evidence(usize),
    Derived(Derivation),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct EvidenceRecord {
    source: String,
    sha256: String,
    computed: bool,
}

/// All facts that follow from a [`Program`].
#[derive(Debug, Clone)]
pub struct Model {
    program: Program,
    limits: Limits,
    facts: BTreeMap<String, BTreeMap<Tuple, Origin>>,
    evidence: Vec<EvidenceRecord>,
}

/// A ground fact the caller asserts for one task, with where it came from.
///
/// The source is a label the server cannot verify; the proof shows it next to the SHA-256 of the
/// fact's text so a reader can tell which claim came from where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskFact {
    pred: String,
    tuple: Tuple,
    source: String,
    computed: bool,
}

/// Longest accepted source label, in characters.
pub const MAX_SOURCE_CHARS: usize = 64;

impl TaskFact {
    /// Parse a ground atom such as `changed_file("src/lib.rs")`.
    ///
    /// # Errors
    /// [`InferError::Syntax`] when `atom` is not one atom, [`InferError::Input`] when it has a
    /// variable or when `source` is empty, too long or contains a control character.
    pub fn parse(atom: &str, source: &str) -> Result<Self, InferError> {
        let atom = parse_query_atom(atom)?;
        let tuple: Option<Tuple> = atom
            .args
            .iter()
            .map(|term| match term {
                Term::Const(value) => Some(value.clone()),
                Term::Var(_) => None,
            })
            .collect();
        let tuple = tuple.ok_or_else(|| InferError::Input {
            message: format!("task fact {} must be ground", atom.pred),
        })?;
        if source.trim().is_empty()
            || source.chars().count() > MAX_SOURCE_CHARS
            || source.chars().any(char::is_control)
        {
            return Err(InferError::Input {
                message: format!(
                    "the source of a task fact must be 1 to {MAX_SOURCE_CHARS} characters without control characters"
                ),
            });
        }
        Ok(Self {
            pred: atom.pred,
            tuple,
            source: source.to_owned(),
            computed: false,
        })
    }

    /// Like [`TaskFact::parse`], for a fact the server itself computed (a classifier verdict, a
    /// `calc` result) rather than one a caller claims. Proofs mark it so; the label is not what
    /// makes it trusted, so a caller cannot imitate it by choosing a source name.
    ///
    /// # Errors
    /// As [`TaskFact::parse`].
    pub fn computed(atom: &str, source: &str) -> Result<Self, InferError> {
        Ok(Self {
            computed: true,
            ..Self::parse(atom, source)?
        })
    }

    /// The predicate this fact asserts.
    #[must_use]
    pub fn pred(&self) -> &str {
        &self.pred
    }
}

/// How a fact in a proof is justified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// Written in the program.
    Asserted,
    /// Supplied for this task.
    Evidence {
        /// The unverified source label.
        source: String,
        /// Hex SHA-256 of the fact's text, `pred(a, b)`.
        sha256: String,
        /// Whether the server computed the fact itself instead of a caller claiming it.
        computed: bool,
    },
    /// Derived by a rule.
    Rule {
        /// Index into [`Program::rules`].
        rule: usize,
        /// Node ids of the positive premises, in the order of the rule's positive literals.
        premises: Vec<usize>,
        /// The negated literals that held, instantiated (`_` stands for any value), in rule order.
        absent: Vec<String>,
    },
}

/// One fact of a proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofNode {
    /// Predicate name.
    pub pred: String,
    /// Arguments, rendered (`alice`, `7`, `"text"`).
    pub args: Vec<String>,
    /// The fact, rendered.
    pub fact: String,
    /// Why it holds.
    pub basis: Basis,
}

/// Why a fact holds: a DAG in which a fact used by several premises appears once.
///
/// Nodes are ordered so that every premise has a lower id than the node that uses it, which also
/// makes the graph acyclic by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofGraph {
    /// The nodes.
    pub nodes: Vec<ProofNode>,
    /// Id of the fact being explained.
    pub root: usize,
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
        let inputs = read_inputs(&rules)?;
        for (name, &declared) in &inputs {
            let known = *arity.entry(name.clone()).or_insert(declared);
            if known != declared {
                return Err(InferError::Arity {
                    pred: name.clone(),
                    first: known,
                    second: declared,
                });
            }
        }
        let stratum = stratify(&rules, &arity)?;
        Ok(Self {
            rules,
            arity,
            stratum,
            inputs,
        })
    }

    /// The rules and facts, in source order.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Compute every derivable fact, or fail when the budget runs out.
    ///
    /// Work is bounded by `limits.max_steps` candidate tuples. Evaluation is semi-naive: after a
    /// stratum's first pass, only derivations that use a fact the previous pass produced are
    /// searched. A join looks tuples up by a known first argument (the tables are sorted); a literal
    /// whose bound argument is any other column still scans the whole table, so a long recursive
    /// chain can cost about its length times the size of the table it joins.
    ///
    /// # Errors
    /// [`InferError::BudgetExceeded`].
    pub fn solve(&self, limits: Limits) -> Result<Model, InferError> {
        self.solve_with(limits, &[])
    }

    /// Whether `pred` appears in the program: as a fact, a rule head, a body literal or an
    /// `input` declaration.
    #[must_use]
    pub fn knows(&self, pred: &str) -> bool {
        self.arity.contains_key(pred)
    }

    /// Like [`Program::solve`], with `task` facts asserted for this call only.
    ///
    /// Only predicates declared with `input(name, arity).` accept task facts, so a caller cannot
    /// add to or contradict what the rules define. A repeated fact keeps its first source.
    ///
    /// # Errors
    /// [`InferError::Input`] for an undeclared predicate or a wrong arity;
    /// [`InferError::BudgetExceeded`].
    pub fn solve_with(&self, limits: Limits, task: &[TaskFact]) -> Result<Model, InferError> {
        self.solve_inner(limits, task, Strategy::Planned)
    }

    /// Semi-naive evaluation with the body literals joined in the order they are written. It gives
    /// the same model and the same proofs as [`Program::solve_with`], which may join in another
    /// order; it exists so tests can compare the two.
    ///
    /// # Errors
    /// As [`Program::solve_with`].
    #[doc(hidden)]
    pub fn solve_unplanned(&self, limits: Limits, task: &[TaskFact]) -> Result<Model, InferError> {
        self.solve_inner(limits, task, Strategy::SemiNaive)
    }

    /// The textbook loop that re-derives from every fact on each pass. It gives the same model as
    /// [`Program::solve_with`] and is much slower; it exists so tests can compare the two.
    ///
    /// # Errors
    /// As [`Program::solve_with`].
    #[doc(hidden)]
    pub fn solve_naive(&self, limits: Limits, task: &[TaskFact]) -> Result<Model, InferError> {
        self.solve_inner(limits, task, Strategy::Naive)
    }

    fn solve_inner(
        &self,
        limits: Limits,
        task: &[TaskFact],
        strategy: Strategy,
    ) -> Result<Model, InferError> {
        let mut facts: BTreeMap<String, BTreeMap<Tuple, Origin>> = BTreeMap::new();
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
                .insert(tuple, Origin::Asserted);
        }
        let mut evidence = Vec::new();
        for fact in task {
            match self.inputs.get(&fact.pred) {
                None => {
                    return Err(InferError::Input {
                        message: format!(
                            "{} is not declared as an input predicate; declared: [{}]",
                            fact.pred,
                            self.inputs.keys().cloned().collect::<Vec<_>>().join(", ")
                        ),
                    });
                }
                Some(&arity) if arity != fact.tuple.len() => {
                    return Err(InferError::Input {
                        message: format!(
                            "{} takes {arity} arguments, got {}",
                            fact.pred,
                            fact.tuple.len()
                        ),
                    });
                }
                Some(_) => {}
            }
            let table = facts.entry(fact.pred.clone()).or_default();
            if table.contains_key(&fact.tuple) {
                continue;
            }
            let text = render_tuple(&fact.pred, &fact.tuple);
            evidence.push(EvidenceRecord {
                source: fact.source.clone(),
                sha256: sha256_hex(&text),
                computed: fact.computed,
            });
            table.insert(fact.tuple.clone(), Origin::Evidence(evidence.len() - 1));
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
            // The first pass of a stratum sees every fact. After that only what the previous pass
            // derived can start a new derivation, because everything below this stratum is final
            // and a negated literal only looks below.
            let mut delta: Option<Delta> = None;
            loop {
                let mut derived: BTreeMap<(String, Tuple), Derivation> = BTreeMap::new();
                for &index in &in_level {
                    self.apply_rule(
                        index,
                        &facts,
                        delta.as_ref(),
                        &mut derived,
                        &mut steps,
                        limits,
                        strategy,
                    )?;
                }
                if derived.is_empty() {
                    break;
                }
                let mut next = Delta::new();
                for ((pred, tuple), derivation) in derived {
                    next.entry(pred.clone()).or_default().insert(tuple.clone());
                    facts
                        .entry(pred)
                        .or_default()
                        .entry(tuple)
                        .or_insert(Origin::Derived(derivation));
                }
                delta = (strategy != Strategy::Naive).then_some(next);
            }
        }
        Ok(Model {
            program: self.clone(),
            limits,
            facts,
            evidence,
        })
    }

    /// Apply one rule. With a `delta` (the facts derived by the previous pass) only derivations
    /// that use at least one of them are searched: for each positive literal in turn, that literal
    /// is restricted to the delta and the others see every fact. Without one, all facts are used.
    #[allow(clippy::too_many_arguments)]
    fn apply_rule(
        &self,
        index: usize,
        facts: &BTreeMap<String, BTreeMap<Tuple, Origin>>,
        delta: Option<&Delta>,
        derived: &mut BTreeMap<(String, Tuple), Derivation>,
        steps: &mut u64,
        limits: Limits,
        strategy: Strategy,
    ) -> Result<(), InferError> {
        let positives: Vec<&Literal> = self.rules[index]
            .body
            .iter()
            .filter(|literal| !literal.negated)
            .collect();
        let Some(delta) = delta else {
            return self.join(
                index, &positives, None, facts, derived, steps, limits, strategy,
            );
        };
        for (position, literal) in positives.iter().enumerate() {
            if let Some(changed) = delta.get(&literal.atom.pred) {
                let restricted = Some((position, changed));
                self.join(
                    index, &positives, restricted, facts, derived, steps, limits, strategy,
                )?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn join(
        &self,
        index: usize,
        positives: &[&Literal],
        restricted: Option<(usize, &BTreeSet<Tuple>)>,
        facts: &BTreeMap<String, BTreeMap<Tuple, Origin>>,
        derived: &mut BTreeMap<(String, Tuple), Derivation>,
        steps: &mut u64,
        limits: Limits,
        strategy: Strategy,
    ) -> Result<(), InferError> {
        let rule = &self.rules[index];
        let indexed = strategy != Strategy::Naive;
        // Positive literals first, in the rule's order, so the premises of a proof come out in that
        // order too and every variable a negated literal needs is already bound. The restricted
        // literal stays where it is. The semi-naive path looks tuples up by a known first argument,
        // so the order now changes the cost; it is kept because the premises of a proof come out in
        // the rule's order.
        let evaluation = if strategy == Strategy::Planned {
            plan(positives)
        } else {
            (0..positives.len()).collect()
        };
        let reordered = evaluation.iter().enumerate().any(|(i, &p)| i != p);
        let mut order: Vec<(usize, &Literal)> =
            evaluation.iter().map(|&p| (p, positives[p])).collect();
        order.extend(
            rule.body
                .iter()
                .filter(|literal| literal.negated)
                .map(|literal| (usize::MAX, literal)),
        );
        let mut frontier = vec![(Binding::new(), Vec::new(), Vec::new())];
        for (position, literal) in order {
            let mut next = Vec::new();
            let table = facts.get(&literal.atom.pred);
            for (binding, premises, absent) in frontier {
                let mut any = false;
                // With a first argument that is already known, only the tuples that start with it
                // are candidates: the tables are sorted, so they are one contiguous range. The
                // naive evaluator keeps scanning every tuple, so it stays an independent reference
                // for this lookup.
                let key = if indexed {
                    known_first(literal, &binding)
                } else {
                    None
                };
                let tuples: Box<dyn Iterator<Item = &Tuple>> = match (restricted, key) {
                    (Some((only, changed)), Some(first)) if only == position => Box::new(
                        changed
                            .range(vec![first.clone()]..)
                            .take_while(move |tuple| tuple.first() == Some(first)),
                    ),
                    (Some((only, changed)), None) if only == position => Box::new(changed.iter()),
                    (_, Some(first)) => Box::new(
                        table
                            .into_iter()
                            .flat_map(move |t| t.range(vec![first.clone()]..))
                            .map(|(tuple, _)| tuple)
                            .take_while(move |tuple| tuple.first() == Some(first)),
                    ),
                    (_, None) => Box::new(table.into_iter().flat_map(BTreeMap::keys)),
                };
                for tuple in tuples {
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
                    let mut premises: Vec<(String, Tuple)> = premises.clone();
                    premises.push((literal.atom.pred.clone(), tuple.clone()));
                    next.push((extended, premises, absent.clone()));
                    // Each partial binding keeps its premises until the rule finishes (about a
                    // kilobyte measured), so the steps alone left the memory of a join with a
                    // wide intermediate result at over a gigabyte. The same budget caps them.
                    if next.len() > max_bindings(limits) {
                        return Err(InferError::BudgetExceeded {
                            steps: limits.max_steps,
                        });
                    }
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
        // Premises are reported in the order the rule is written, whatever order they were joined
        // in, and of several derivations of one fact in this call the one that comes first in that
        // order is kept: the one the written order would have found first.
        let mut slot = vec![0; positives.len()];
        for (joined, &written) in evaluation.iter().enumerate() {
            slot[written] = joined;
        }
        let mut chosen: BTreeMap<Tuple, Derivation> = BTreeMap::new();
        for (binding, premises, absent) in frontier {
            let premises = if reordered {
                slot.iter().map(|&at| premises[at].clone()).collect()
            } else {
                premises
            };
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
            if known {
                continue;
            }
            let derivation = Derivation {
                rule: index,
                premises,
                absent,
            };
            if reordered {
                match chosen.entry(tuple) {
                    std::collections::btree_map::Entry::Occupied(mut held) => {
                        if derivation.premises < held.get().premises {
                            held.insert(derivation);
                        }
                    }
                    std::collections::btree_map::Entry::Vacant(free) => {
                        free.insert(derivation);
                    }
                }
            } else {
                derived
                    .entry((rule.head.pred.clone(), tuple))
                    .or_insert(derivation);
            }
        }
        for (tuple, derivation) in chosen {
            derived
                .entry((rule.head.pred.clone(), tuple))
                .or_insert(derivation);
        }
        Ok(())
    }
}

impl Model {
    /// The rules this model was solved from, in source order (index = [`Basis::Rule::rule`]).
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.program.rules
    }

    /// A rule rendered as source text.
    #[must_use]
    pub fn rule_text(&self, index: usize) -> Option<String> {
        self.program.rules.get(index).map(render_rule)
    }

    /// The same program solved again with `task` facts, under the limits of the first solve.
    /// This model is left unchanged.
    ///
    /// # Errors
    /// As [`Program::solve_with`].
    pub fn with_task_facts(&self, task: &[TaskFact]) -> Result<Self, InferError> {
        self.program.solve_with(self.limits, task)
    }

    /// Whether the program mentions `pred` at all (as a fact, a rule head or in a body). A query
    /// for a predicate it does not know answers with no bindings, exactly as a query that simply
    /// has none; this is how a caller tells a misspelt or missing name from an empty answer.
    #[must_use]
    pub fn knows(&self, pred: &str) -> bool {
        self.program.knows(pred)
    }

    /// Whether `atom` names a predicate the program has, with the number of arguments the program
    /// uses for it. [`Model::query`] and [`Model::explain`] answer an unknown name or a wrong
    /// arity with no result, the same as a real empty answer; call this first where that
    /// difference matters.
    ///
    /// # Errors
    /// [`InferError::Syntax`] when `atom` is not a single atom; [`InferError::Input`] for an
    /// unknown predicate or a different arity.
    pub fn check_atom(&self, atom: &str) -> Result<(), InferError> {
        let atom = parse_query_atom(atom)?;
        match self.program.arity.get(&atom.pred) {
            None => Err(InferError::Input {
                message: format!("unknown predicate `{}`", atom.pred),
            }),
            Some(&n) if n != atom.args.len() => Err(InferError::Input {
                message: format!(
                    "predicate `{}` takes {n} arguments, the atom has {}",
                    atom.pred,
                    atom.args.len()
                ),
            }),
            Some(_) => Ok(()),
        }
    }

    /// Whether the ground atom `fact`, such as `ancestor(alice, carol)`, is in the model.
    ///
    /// The answer of [`Model::query`] for a ground atom, found by looking the tuple up instead of
    /// scanning the predicate's table, so the cost does not grow with the table. An unknown
    /// predicate, or one with another arity, simply does not hold.
    ///
    /// # Errors
    /// [`InferError::Syntax`] when `fact` is not a single ground atom.
    pub fn holds(&self, fact: &str) -> Result<bool, InferError> {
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
            message: "holds needs a ground atom".to_owned(),
        })?;
        Ok(self
            .facts
            .get(&atom.pred)
            .is_some_and(|table| table.contains_key(&tuple)))
    }

    /// Every binding of the variables in `query` (an atom such as `ancestor(alice, X)`).
    ///
    /// An unknown predicate and a wrong arity give an empty answer, the same as a predicate with
    /// no matching facts: use [`Model::knows`] to tell them apart, and never read the empty answer
    /// as a negative fact about a predicate the program does not declare.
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
    pub fn explain(&self, fact: &str) -> Result<Option<ProofGraph>, InferError> {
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
        Ok(self.proof_graph(&atom.pred, &tuple))
    }

    /// Post-order walk with an explicit stack: a long derivation chain must not overflow the call
    /// stack, and a fact shared by several premises is visited once.
    fn proof_graph(&self, pred: &str, tuple: &Tuple) -> Option<ProofGraph> {
        self.facts.get(pred)?.get(tuple)?;
        let mut nodes: Vec<ProofNode> = Vec::new();
        let mut ids: BTreeMap<(String, Tuple), usize> = BTreeMap::new();
        let mut stack = vec![(pred.to_owned(), tuple.clone(), false)];
        while let Some((pred, tuple, expanded)) = stack.pop() {
            if ids.contains_key(&(pred.clone(), tuple.clone())) {
                continue;
            }
            let origin = self.facts.get(&pred)?.get(&tuple)?;
            if let Origin::Derived(derivation) = origin
                && !expanded
            {
                stack.push((pred.clone(), tuple.clone(), true));
                for (p, t) in derivation.premises.iter().rev() {
                    stack.push((p.clone(), t.clone(), false));
                }
                continue;
            }
            let basis = match origin {
                Origin::Asserted => Basis::Asserted,
                Origin::Evidence(index) => {
                    let record = &self.evidence[*index];
                    Basis::Evidence {
                        source: record.source.clone(),
                        sha256: record.sha256.clone(),
                        computed: record.computed,
                    }
                }
                Origin::Derived(derivation) => Basis::Rule {
                    rule: derivation.rule,
                    premises: derivation
                        .premises
                        .iter()
                        .map(|key| ids.get(key).copied())
                        .collect::<Option<Vec<_>>>()?,
                    absent: derivation.absent.clone(),
                },
            };
            nodes.push(ProofNode {
                fact: render_tuple(&pred, &tuple),
                args: tuple.iter().map(ToString::to_string).collect(),
                pred: pred.clone(),
                basis,
            });
            ids.insert((pred, tuple), nodes.len() - 1);
        }
        let root = nodes.len().checked_sub(1)?;
        Some(ProofGraph { nodes, root })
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

fn sha256_hex(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// Read the `input(name, arity).` declarations. They are facts only, name a predicate no rule or
/// fact defines, and so cannot be used to let a caller redefine what the constitution states.
fn read_inputs(rules: &[Rule]) -> Result<BTreeMap<String, usize>, InferError> {
    let bad = |message: String| InferError::Input { message };
    let mut inputs = BTreeMap::new();
    for rule in rules.iter().filter(|rule| rule.head.pred == "input") {
        let [
            Term::Const(Value::Sym(name)),
            Term::Const(Value::Int(arity)),
        ] = rule.head.args.as_slice()
        else {
            return Err(bad(
                "input/2 declares a predicate: `input(name, arity).`".to_owned()
            ));
        };
        if !rule.body.is_empty() {
            return Err(bad(format!(
                "input({name}, ...) must be a fact, not a rule"
            )));
        }
        let arity = usize::try_from(*arity).map_err(|_| {
            bad(format!(
                "input({name}, {arity}): the arity cannot be negative"
            ))
        })?;
        if inputs
            .insert(name.clone(), arity)
            .is_some_and(|old| old != arity)
        {
            return Err(bad(format!(
                "input({name}, ...) is declared twice with different arities"
            )));
        }
    }
    for name in inputs.keys() {
        if rules.iter().any(|rule| rule.head.pred == *name) {
            return Err(bad(format!(
                "{name} is declared as an input, so no rule or fact may define it"
            )));
        }
    }
    Ok(inputs)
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
            && (!is_anonymous(name) || rule.head.args.contains(term))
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
