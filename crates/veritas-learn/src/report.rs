//! What a search found and what it cost.

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::bias::hex;
use crate::clause::Clause;
use crate::dataset::DatasetVersion;
use crate::eval::Metrics;

/// One accepted clause and what it does on its own, on the examples the search could see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedClause {
    /// The rule.
    pub clause: Clause,
    /// Whether the clause uses the target predicate in its body.
    pub recursive: bool,
    /// Positive training examples it derives. When the hypothesis has a recursive clause (which
    /// derives nothing alone) these are the ones each clause adds to the clauses before it, in
    /// order; otherwise the ones it derives on its own.
    pub positives: usize,
    /// Negative training examples it derives, counted the same way. Non-zero only when the bias
    /// allowed false positives.
    pub negatives: usize,
}

/// How much the search did, and whether it stopped for lack of budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchStats {
    /// Candidate clauses generated.
    pub generated: usize,
    /// Candidates solved.
    pub evaluated: usize,
    /// Candidates the evaluator refused, left out.
    pub skipped: usize,
    /// True when a limit stopped the search: some candidates were never judged, so a missing rule
    /// does not show that none exists.
    pub exhausted: bool,
}

/// The outcome of one search.
///
/// Deterministic: the same dataset, bias and limits give an identical report. The id names the
/// content, so an edited report no longer matches it. A forger who recomputes the id is not
/// stopped: it is integrity, not authenticity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The dataset searched.
    pub dataset: DatasetVersion,
    /// SHA-256 of the bias, in hex.
    pub bias_digest: String,
    /// The version of this crate.
    pub learner: &'static str,
    /// Training examples seen by the search (positive, negative).
    pub train_examples: (usize, usize),
    /// Held-out examples, never seen by the search (positive, negative).
    pub holdout_examples: (usize, usize),
    /// The accepted clauses, in the order they were chosen.
    pub hypothesis: Vec<LearnedClause>,
    /// The whole hypothesis on the training examples.
    pub train: Metrics,
    /// The whole hypothesis on the held-out examples.
    pub holdout: Metrics,
    /// The cost.
    pub search: SearchStats,
}

impl Report {
    /// The clauses alone, as the evaluator takes them.
    #[must_use]
    pub fn clauses(&self) -> Vec<Clause> {
        self.hypothesis.iter().map(|l| l.clause.clone()).collect()
    }

    /// The text the id hashes: every field, in a fixed order.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut out = String::from("veritas-learn report v1\n");
        let _ = writeln!(out, "dataset\t{}", self.dataset.as_str());
        let _ = writeln!(out, "bias\t{}", self.bias_digest);
        let _ = writeln!(out, "learner\t{}", self.learner);
        let _ = writeln!(
            out,
            "examples\t{}\t{}\t{}\t{}",
            self.train_examples.0,
            self.train_examples.1,
            self.holdout_examples.0,
            self.holdout_examples.1
        );
        for learned in &self.hypothesis {
            let _ = writeln!(
                out,
                "clause\t{}\t{}\t{}\t{}",
                learned.recursive,
                learned.positives,
                learned.negatives,
                learned.clause.as_str()
            );
        }
        for (name, m) in [("train", &self.train), ("holdout", &self.holdout)] {
            let _ = writeln!(
                out,
                "{name}\t{}\t{}\t{}\t{}",
                m.true_positives, m.false_positives, m.false_negatives, m.true_negatives
            );
        }
        let s = &self.search;
        let _ = writeln!(
            out,
            "search\t{}\t{}\t{}\t{}",
            s.generated, s.evaluated, s.skipped, s.exhausted
        );
        out
    }

    /// SHA-256 of [`Report::canonical`], in lowercase hex.
    #[must_use]
    pub fn id(&self) -> String {
        hex(&Sha256::digest(self.canonical().as_bytes()))
    }
}
