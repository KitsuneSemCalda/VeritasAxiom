//! Inductive learning of Datalog rules over `veritas-infer`.
//!
//! A library with no IO, clock or randomness: the same input gives the same output. So far it
//! holds the dataset (ground atoms, labeled examples, a canonical order, a version that names the
//! content) and the evaluation of candidate clauses against it. See `docs/design/learn.md` for the plan and its limits.

mod clause;
mod dataset;
mod error;
mod eval;
mod fact;

pub use clause::{Clause, MAX_CLAUSE_BYTES};
pub use dataset::{Dataset, DatasetVersion, Example, MAX_BACKGROUND, MAX_EXAMPLES, MAX_JSON_BYTES};
pub use error::LearnError;
pub use eval::{Coverage, MAX_CLAUSES, Metrics, Ratio, evaluate};
pub use fact::{Fact, Label, MAX_FACT_BYTES, MAX_LABEL_CHARS};

#[cfg(test)]
mod eval_tests;
#[cfg(test)]
mod tests;
