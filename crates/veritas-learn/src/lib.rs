//! Inductive learning of Datalog rules over `veritas-infer`.
//!
//! A library with no IO, clock or randomness: the same input gives the same output. This first
//! increment holds the dataset: ground atoms, labeled examples, a canonical order and a version
//! that names the content. See `docs/design/learn.md` for the plan and its limits.

mod dataset;
mod error;
mod fact;

pub use dataset::{Dataset, DatasetVersion, Example, MAX_BACKGROUND, MAX_EXAMPLES, MAX_JSON_BYTES};
pub use error::LearnError;
pub use fact::{Fact, Label, MAX_FACT_BYTES, MAX_LABEL_CHARS};

#[cfg(test)]
mod tests;
