//! What the learner may build, and how much it may spend.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
use veritas_infer::Limits;

use crate::error::LearnError;

/// Most predicates a body may draw on.
pub const MAX_BODY_PREDICATES: usize = 16;
/// Largest arity of any predicate in a bias.
pub const MAX_ARITY: usize = 4;
/// Most literals in a body.
pub const MAX_BODY_LITERALS: usize = 4;
/// Most distinct variables in a clause.
pub const MAX_VARS: usize = 6;
/// Most recursive clauses one hypothesis may hold.
pub const MAX_RECURSIVE_CLAUSES: usize = 4;
/// Hard ceiling on candidates generated, whatever a caller asks.
pub const CANDIDATES_CEILING: usize = 100_000;
/// Hard ceiling on candidates evaluated, whatever a caller asks.
pub const EVALUATIONS_CEILING: usize = 20_000;

/// A predicate a body may use.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct BodyPredicate {
    /// Its name: a lowercase letter, then lowercase letters, digits and `_`.
    pub pred: String,
    /// Its arity, 1 to [`MAX_ARITY`].
    pub arity: usize,
}

/// The shape of the hypotheses to look for.
///
/// Without it the space of clauses is unbounded. Every field is checked by [`crate::learn`] before
/// anything is generated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bias {
    /// The predicate to learn and its arity.
    pub target: BodyPredicate,
    /// The predicates a body may use, which are the predicates of the background.
    pub body: Vec<BodyPredicate>,
    /// Most literals in a body, 1 to [`MAX_BODY_LITERALS`].
    pub max_body: usize,
    /// Most distinct variables in a clause, at least the target's arity, at most [`MAX_VARS`].
    pub max_vars: usize,
    /// Whether a body literal may be `not p(...)`.
    pub negation: bool,
    /// Whether a clause may use the target predicate in its body, once and never negated. A
    /// recursive clause is chosen after the non-recursive ones and measured together with them, on
    /// the whole program. At most [`MAX_RECURSIVE_CLAUSES`] are added.
    pub recursion: bool,
    /// Whether every body literal must be connected to the head through shared variables.
    /// Default true. Within one dataset a literal with no variable in common with the rest has the
    /// same value for every example, so it can only repeat or empty the rest of the clause; leaving
    /// such candidates out loses nothing on the examples and avoids their cartesian products. Turn
    /// it off only to search the whole space.
    pub linked: bool,
    /// Most negative examples one accepted clause may derive. With recursion, a recursive clause
    /// is also added only if the whole hypothesis then derives no more than this; the plain
    /// clauses chosen before it are not rechecked against the total, so a hypothesis of several
    /// plain clauses may exceed it (the report's `train.false_positives` is the measured total).
    /// Default 0.
    pub max_false_positives: usize,
    /// Fewest positive examples one accepted clause must derive; a rule that fits one example is
    /// memorization. For a recursive clause, the fewest it must add to what the hypothesis already
    /// derived. Default 2.
    pub min_support: usize,
    /// One example in this many is held out of the search and only measured. 0 holds none out.
    /// Default 5.
    pub holdout_one_in: usize,
    /// Predicates the target must not be: the ones the constitution defines or declares as inputs.
    /// The caller fills it in; the library knows nothing about a constitution.
    pub reserved: BTreeSet<String>,
}

impl Bias {
    /// A bias for `target/arity` over `body` predicates, with the defaults above and a body of up
    /// to three literals and four variables.
    #[must_use]
    pub fn new(target: (&str, usize), body: &[(&str, usize)]) -> Self {
        let item = |(pred, arity): (&str, usize)| BodyPredicate {
            pred: pred.to_owned(),
            arity,
        };
        Self {
            target: item(target),
            body: body.iter().copied().map(item).collect(),
            max_body: 3,
            max_vars: 4,
            negation: false,
            recursion: false,
            linked: true,
            max_false_positives: 0,
            min_support: 2,
            holdout_one_in: 5,
            reserved: BTreeSet::new(),
        }
    }

    /// Check every field and return the bias with its body predicates sorted and unique, so the
    /// same bias in a different order is the same bias.
    pub(crate) fn checked(&self) -> Result<Self, LearnError> {
        let refuse = |message: &str| Err(LearnError::Bias(message.to_owned()));
        let mut bias = self.clone();
        bias.body.sort();
        bias.body.dedup();
        if bias.body.is_empty() || bias.body.len() > MAX_BODY_PREDICATES {
            return refuse("the body needs 1 to 16 predicates");
        }
        for item in std::iter::once(&bias.target).chain(&bias.body) {
            if !name_ok(&item.pred) {
                return refuse(
                    "a predicate name is a lowercase letter then lowercase letters, digits and _ (up to 64)",
                );
            }
            if !(1..=MAX_ARITY).contains(&item.arity) {
                return refuse("an arity is 1 to 4");
            }
        }
        if bias.body.iter().any(|b| b.pred == bias.target.pred) {
            return refuse("the target is not a body predicate; recursion has its own flag");
        }
        if bias.body.iter().any(|b| b.pred == "not") || bias.target.pred == "not" {
            return refuse("`not` is not a predicate name");
        }
        if !(1..=MAX_BODY_LITERALS).contains(&bias.max_body) {
            return refuse("max_body is 1 to 4");
        }
        if bias.max_vars < bias.target.arity || bias.max_vars > MAX_VARS {
            return refuse("max_vars is at least the target's arity and at most 6");
        }
        if bias.min_support == 0 {
            return refuse("min_support is at least 1");
        }
        if bias.holdout_one_in == 1 {
            return refuse(
                "holdout_one_in of 1 would hold out everything; use 0 for none or 2 and up",
            );
        }
        if bias.reserved.contains(&bias.target.pred) {
            return Err(LearnError::TargetReserved(bias.target.pred.clone()));
        }
        Ok(bias)
    }

    /// The canonical text that [`Bias::digest`] hashes.
    pub(crate) fn canonical(&self) -> String {
        let mut out = String::from("veritas-learn bias v1\n");
        let _ = writeln!(out, "target\t{}\t{}", self.target.pred, self.target.arity);
        for b in &self.body {
            let _ = writeln!(out, "body\t{}\t{}", b.pred, b.arity);
        }
        let _ = writeln!(
            out,
            "limits\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.max_body,
            self.max_vars,
            self.negation,
            self.recursion,
            self.linked,
            self.max_false_positives,
            self.min_support,
            self.holdout_one_in
        );
        for pred in &self.reserved {
            let _ = writeln!(out, "reserved\t{pred}");
        }
        out
    }

    /// SHA-256 of the canonical bias, in lowercase hex.
    pub(crate) fn digest(&self) -> String {
        hex(&Sha256::digest(self.canonical().as_bytes()))
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 64
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// What one search may spend. Every number is capped, so a request cannot ask for more than the
/// ceilings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLimits {
    /// Candidate clauses generated, at most [`CANDIDATES_CEILING`].
    pub max_candidates: usize,
    /// Candidates solved, at most [`EVALUATIONS_CEILING`]. The search and the pruning stop at it.
    /// The final rescoring, one solve per kept clause, is counted in `evaluated` but is not cut by
    /// it (its numbers are the report's), and the whole-hypothesis solves that start the stages
    /// and measure train and holdout are not counted.
    pub max_evaluations: usize,
    /// The step budget of each solve.
    pub solve: Limits,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            max_candidates: 20_000,
            max_evaluations: 5_000,
            solve: Limits { max_steps: 100_000 },
        }
    }
}

impl SearchLimits {
    pub(crate) fn checked(self) -> Result<Self, LearnError> {
        if self.max_candidates > CANDIDATES_CEILING || self.max_evaluations > EVALUATIONS_CEILING {
            return Err(LearnError::TooLarge {
                what: "the search limits",
                limit: CANDIDATES_CEILING,
            });
        }
        Ok(self)
    }
}
