//! Inductive learning of Datalog rules over `veritas-infer`.
//!
//! A library with no IO, clock or randomness: the same input gives the same output. So far it
//! holds the dataset (ground atoms, labeled examples, a canonical order, a version that names the
//! content), the evaluation of candidate clauses against it, and a bounded search for clauses
//! without recursion. See `docs/design/learn.md` for the plan and its limits.

mod bias;
mod clause;
mod dataset;
mod error;
mod eval;
mod fact;
mod report;
mod search;

pub use bias::{
    Bias, BodyPredicate, CANDIDATES_CEILING, EVALUATIONS_CEILING, MAX_ARITY, MAX_BODY_LITERALS,
    MAX_BODY_PREDICATES, MAX_RECURSIVE_CLAUSES, MAX_VARS, SearchLimits,
};
pub use clause::{Clause, MAX_CLAUSE_BYTES};
pub use dataset::{
    DATASET_FIELDS, Dataset, DatasetVersion, EXAMPLE_FIELDS, Example, MAX_BACKGROUND,
    MAX_CONSTRAINTS, MAX_EXAMPLES, MAX_JSON_BYTES, META_FIELDS, Meta, Origin, Provenance, Review,
    VIOLATION,
};
pub use error::LearnError;
pub use eval::{Coverage, MAX_CLAUSES, Metrics, Ratio, evaluate};
pub use fact::{Fact, Label, MAX_FACT_BYTES, MAX_LABEL_CHARS};
pub use report::{
    Budget, HOLDOUT_MIN_PER_CLASS, HoldoutReading, LearnedClause, Report, SearchStats, Stages,
};
pub use search::learn;

#[cfg(test)]
mod constraints_tests;
#[cfg(test)]
mod eval_tests;
#[cfg(test)]
mod limits_tests;
#[cfg(test)]
mod provenance_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod tests;
