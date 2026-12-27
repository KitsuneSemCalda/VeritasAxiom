//! What a set of clauses covers, measured by solving it with `veritas-infer`.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use veritas_infer::{Limits, Model, Program};

use crate::clause::Clause;
use crate::dataset::Dataset;
use crate::error::LearnError;

/// Most clauses in one hypothesis.
pub const MAX_CLAUSES: usize = 32;

/// Which examples a hypothesis covers, in the dataset's order (by id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coverage {
    positives: Vec<bool>,
    negatives: Vec<bool>,
    violations: usize,
}

impl Coverage {
    /// How many `violation` atoms the background, the hypothesis and the dataset's hard
    /// constraints derive together. Anything above zero is a hypothesis the search must refuse,
    /// whatever it scores.
    #[must_use]
    pub fn violations(&self) -> usize {
        self.violations
    }

    /// For each positive example, whether the hypothesis derives it.
    #[must_use]
    pub fn positives(&self) -> &[bool] {
        &self.positives
    }

    /// For each negative example, whether the hypothesis derives it.
    #[must_use]
    pub fn negatives(&self) -> &[bool] {
        &self.negatives
    }

    /// The four counts.
    #[must_use]
    pub fn metrics(&self) -> Metrics {
        let count = |list: &[bool], wanted| list.iter().filter(|&&c| c == wanted).count();
        Metrics {
            true_positives: count(&self.positives, true),
            false_negatives: count(&self.positives, false),
            false_positives: count(&self.negatives, true),
            true_negatives: count(&self.negatives, false),
        }
    }
}

/// Counts of how a hypothesis does on a set of examples. Integers, so nothing that selects or
/// orders depends on floating-point behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    /// Positives the hypothesis derives.
    pub true_positives: usize,
    /// Negatives the hypothesis derives.
    pub false_positives: usize,
    /// Positives it does not derive.
    pub false_negatives: usize,
    /// Negatives it does not derive.
    pub true_negatives: usize,
}

impl Metrics {
    /// Of what it derives among the examples, the share that is positive. `None` when it derives
    /// none, since 0/0 is not a number.
    #[must_use]
    pub fn precision(&self) -> Option<Ratio> {
        Ratio::new(
            self.true_positives,
            self.true_positives + self.false_positives,
        )
    }

    /// Of the positives, the share it derives. `None` when there are none.
    #[must_use]
    pub fn recall(&self) -> Option<Ratio> {
        Ratio::new(
            self.true_positives,
            self.true_positives + self.false_negatives,
        )
    }
}

/// A fraction compared by cross-multiplication: `1/2` equals `2/4`, and no float is involved.
#[derive(Debug, Clone, Copy)]
pub struct Ratio {
    num: usize,
    den: usize,
}

impl Ratio {
    /// `None` when the denominator is zero.
    #[must_use]
    pub fn new(num: usize, den: usize) -> Option<Self> {
        (den != 0).then_some(Self { num, den })
    }

    /// The numerator.
    #[must_use]
    pub fn num(&self) -> usize {
        self.num
    }

    /// The denominator, never zero.
    #[must_use]
    pub fn den(&self) -> usize {
        self.den
    }
}

impl PartialEq for Ratio {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ratio {}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ratio {
    fn cmp(&self, other: &Self) -> Ordering {
        // usize to u128 never loses a bit, and a product of two of them fits.
        let left = self.num as u128 * other.den as u128;
        let right = other.num as u128 * self.den as u128;
        left.cmp(&right)
    }
}

impl std::fmt::Display for Ratio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}

// Calls of `evaluate` on this thread: the independent counter that tests compare the report's
// per-stage totals with. It does not exist outside tests.
#[cfg(test)]
thread_local! {
    pub(crate) static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Solve the background plus `clauses` and report which examples hold.
///
/// # Errors
/// [`LearnError::TooLarge`] over [`MAX_CLAUSES`]; [`LearnError::Arity`] when a clause uses a
/// predicate with a different arity than an example or a background fact (it could never match,
/// and the answer would read as "covers nothing"); [`LearnError::Infer`] when the evaluator refuses
/// the program or the step budget runs out. An exhausted budget is an error, never zero coverage.
pub fn evaluate(
    dataset: &Dataset,
    clauses: &[Clause],
    limits: Limits,
) -> Result<Coverage, LearnError> {
    #[cfg(test)]
    CALLS.with(|calls| calls.set(calls.get() + 1));
    let program = build(dataset, clauses)?;
    let model = program.solve(limits)?;
    read(dataset, &model)
}

/// The background facts and the clauses as one checked program.
pub(crate) fn build(dataset: &Dataset, clauses: &[Clause]) -> Result<Program, LearnError> {
    if clauses.len() > MAX_CLAUSES {
        return Err(LearnError::TooLarge {
            what: "the hypothesis",
            limit: MAX_CLAUSES,
        });
    }
    check_arities(dataset, clauses)?;
    let mut source = String::new();
    for fact in dataset.background() {
        let _ = writeln!(source, "{}.", fact.as_str());
    }
    for clause in clauses.iter().chain(dataset.constraints()) {
        let _ = writeln!(source, "{}", clause.as_str());
    }
    Ok(Program::parse(&source)?)
}

/// Which examples the solved model derives.
pub(crate) fn read(dataset: &Dataset, model: &Model) -> Result<Coverage, LearnError> {
    let holds = |examples: &[crate::dataset::Example]| -> Result<Vec<bool>, LearnError> {
        examples
            .iter()
            .map(|e| Ok(model.holds(e.atom().as_str())?))
            .collect()
    };
    // One query per arity a constraint head has; the same atom is never counted twice.
    let mut arities: Vec<usize> = dataset
        .constraints()
        .iter()
        .map(|c| c.rule().head.args.len())
        .collect();
    arities.sort_unstable();
    arities.dedup();
    let mut violations = 0;
    for n in arities {
        let args: Vec<String> = (0..n).map(|i| format!("V{i}")).collect();
        violations += model
            .query(&format!(
                "{}({})",
                crate::dataset::VIOLATION,
                args.join(", ")
            ))?
            .len();
    }
    Ok(Coverage {
        positives: holds(dataset.positives())?,
        negatives: holds(dataset.negatives())?,
        violations,
    })
}

/// Examples are not part of the program, so the evaluator cannot compare their arity with the
/// clauses'. A mismatch would make an example uncoverable without any error.
fn check_arities(dataset: &Dataset, clauses: &[Clause]) -> Result<(), LearnError> {
    let mut known: BTreeMap<&str, usize> = BTreeMap::new();
    for example in dataset.positives().iter().chain(dataset.negatives()) {
        known.insert(example.atom().pred(), example.atom().atom().args.len());
    }
    for clause in clauses {
        let rule = clause.rule();
        let atoms = std::iter::once(&rule.head).chain(rule.body.iter().map(|l| &l.atom));
        for atom in atoms {
            if let Some(&arity) = known.get(atom.pred.as_str())
                && arity != atom.args.len()
            {
                return Err(LearnError::Arity {
                    pred: atom.pred.clone(),
                    first: arity,
                    second: atom.args.len(),
                });
            }
        }
    }
    Ok(())
}
