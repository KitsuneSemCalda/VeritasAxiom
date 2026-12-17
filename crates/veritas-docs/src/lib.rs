//! Atomic writes, tree confinement and frontmatter parsing.
//!
//! `atomic`, `confinement` and `frontmatter_yaml` are adapted from `ai-memory-wiki`
//! (MIT, Fabio Akita); see the repository `NOTICE`.

mod atomic;
mod confinement;
mod error;
pub mod frontmatter_yaml;

pub use confinement::{validate_tree, write_confined};
pub use error::{DocsError, DocsResult};
