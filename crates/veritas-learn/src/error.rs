//! What can go wrong building a dataset.

use thiserror::Error;

/// Why a dataset, or a piece of one, was refused.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum LearnError {
    /// A fact is not one ground atom the evaluator accepts.
    #[error("not a ground atom ({reason}): {text}")]
    BadFact {
        /// The text, cut to a bounded length.
        text: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A label (an example id or a source) is empty, too long or has a control character.
    #[error("a {what} must be 1 to {max} characters without control characters")]
    BadLabel {
        /// Which label: `id` or `source`.
        what: &'static str,
        /// The longest accepted length.
        max: usize,
    },
    /// A collection or text is over its limit.
    #[error("{what} is over its limit of {limit}")]
    TooLarge {
        /// What is too large.
        what: &'static str,
        /// The limit.
        limit: usize,
    },
    /// Two examples have the same id.
    #[error("example id {0:?} is used twice")]
    DuplicateId(String),
    /// The same atom is both a positive and a negative example.
    #[error("{0} is labeled both positive and negative")]
    Contradiction(String),
    /// A candidate clause is not exactly one rule with a body that the evaluator accepts.
    #[error("not a usable clause ({reason}): {text}")]
    BadClause {
        /// The text, cut to a bounded length.
        text: String,
        /// What is wrong with it.
        reason: String,
    },
    /// A predicate is used with two arities, so one use could never match the other.
    #[error("predicate {pred} has arity {first} and arity {second}")]
    Arity {
        /// The predicate.
        pred: String,
        /// One arity.
        first: usize,
        /// The other.
        second: usize,
    },
    /// An example is also a background fact, so it would be covered by being stated.
    #[error("{0} is both an example and a background fact")]
    ExampleInBackground(String),
    /// The evaluator refused the program or ran out of budget. Never read as "covers nothing".
    #[error("evaluation: {0}")]
    Infer(#[from] veritas_infer::InferError),
    /// The bias asks for something the learner does not do or cannot bound.
    #[error("bias: {0}")]
    Bias(String),
    /// The target predicate is one the caller reserved (the constitution defines it).
    #[error("the target predicate {0} is reserved and cannot be learned")]
    TargetReserved(String),
    /// The background already defines the target predicate with facts.
    #[error("the background already has facts for the target predicate {0}")]
    TargetDefined(String),
    /// An example is about some other predicate than the target.
    #[error("example {0} is not about the target predicate")]
    ExampleNotTarget(String),
    /// A hard constraint is not a clause with a `violation(...)` head of arity 1 to 4, or there are
    /// too many of them, or the target or a body predicate is `violation`.
    #[error("constraint: {0}")]
    Constraint(String),
    /// The hypothesis the search ended with derives a `violation` atom. Never returned for a
    /// hypothesis the search checked; a backstop that says the checks have a hole.
    #[error("the final hypothesis violates a hard constraint")]
    ConstraintViolated,
    /// An example's provenance does not hold together.
    #[error("provenance: {0}")]
    Provenance(String),
    /// The JSON is malformed or has a field the format does not define.
    #[error("dataset JSON: {0}")]
    Json(String),
}
