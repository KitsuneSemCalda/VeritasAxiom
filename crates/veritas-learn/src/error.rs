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
    /// The JSON is malformed or has a field the format does not define.
    #[error("dataset JSON: {0}")]
    Json(String),
}
