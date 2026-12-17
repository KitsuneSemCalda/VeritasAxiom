//! Error type for the docs layer.

use std::path::PathBuf;

use thiserror::Error;

/// Result alias used throughout this crate.
pub type DocsResult<T> = Result<T, DocsError>;

/// Errors raised by the docs layer.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum DocsError {
    /// Filesystem I/O failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// A path crossed a symbolic-link or reparse-point boundary.
    #[error("path confinement refused {path}: {reason}")]
    Confinement {
        /// Path that failed confinement.
        path: PathBuf,
        /// Stable classification of the refusal.
        reason: &'static str,
    },

    /// Atomic-write tempfile persist failed.
    #[error(transparent)]
    Persist(#[from] tempfile::PersistError),
}
