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
    /// Candidates left out without a verdict: the sum of `skipped_budget` and `skipped_refused`.
    pub skipped: usize,
    /// Of `skipped`, the ones whose solve ran out of steps: they were not judged and may have been
    /// good rules.
    pub skipped_budget: usize,
    /// Of `skipped`, the ones the evaluator refused (a clause that does not parse back, does not
    /// stratify or fails for another reason).
    pub skipped_refused: usize,
    /// Candidates judged and dropped because they derived fewer positives than `min_support`
    /// (and were within the false-positive limit). Counted per judgement: the recursive stage
    /// may judge the same candidate again after a clause is added.
    pub rejected_support: usize,
    /// Candidates judged and dropped because they derived more negatives than
    /// `max_false_positives`, whatever their support. Counted per judgement, as above.
    pub rejected_false_positives: usize,
    /// True when a limit stopped the search: some candidates were never judged, so a missing rule
    /// does not show that none exists.
    pub exhausted: bool,
}

impl SearchStats {
    /// A candidate whose solve ran out of steps: not judged, and the search is not exhaustive.
    pub(crate) fn skip_budget(&mut self) {
        self.skipped += 1;
        self.skipped_budget += 1;
        self.exhausted = true;
    }

    /// A candidate the evaluator refused.
    pub(crate) fn skip_refused(&mut self) {
        self.skipped += 1;
        self.skipped_refused += 1;
    }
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
    /// What the search was allowed to build: the lines of the canonical bias (target, body
    /// predicates, the numeric limits, the predicates the constitution reserves). Their SHA-256
    /// is `bias_digest`, so a reader can check that these are the ones that were used.
    pub restrictions: Vec<String>,
    /// What the search was allowed to spend: candidates generated, candidates solved, and steps
    /// per solve. Not part of `bias_digest`.
    pub budget: Budget,
    /// The whole dataset's examples by the label their author gave as `source`:
    /// (label, positives, negatives), in label order. A label is a claim by whoever wrote the
    /// dataset; nothing here shows it is true.
    pub sources: Vec<(String, usize, usize)>,
}

/// The limits one search ran under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    /// Most candidate clauses generated.
    pub max_candidates: usize,
    /// Most candidates solved.
    pub max_evaluations: usize,
    /// Most inference steps in one solve.
    pub max_steps: u64,
}

/// How far the held-out counts can be trusted. Derived from the counts; not part of the id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldoutReading {
    /// No held-out example at all: the holdout counts are zeros that say nothing.
    Empty,
    /// A class has fewer than [`HOLDOUT_MIN_PER_CLASS`] examples. Even with no error on them the
    /// true error rate of that class may be near `3/n` (rule of three, 95%): 30% at ten, 60% at
    /// five. A good holdout score is then not evidence of generalization.
    Thin,
    /// Each class has at least [`HOLDOUT_MIN_PER_CLASS`] examples. Still one sample from the same
    /// dataset, not an independent one.
    Sized,
}

/// Fewest held-out examples per class for [`HoldoutReading::Sized`].
pub const HOLDOUT_MIN_PER_CLASS: usize = 10;

impl HoldoutReading {
    /// One line a reader sees beside the counts; `None` when there is nothing to warn about.
    #[must_use]
    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::Empty => Some("no held-out example: the holdout counts are not a measurement"),
            Self::Thin => Some(
                "held-out set under 10 examples in a class: a good score is weak evidence (error may still be near 3/n)",
            ),
            Self::Sized => None,
        }
    }
}

impl Report {
    /// How far the holdout counts can be trusted.
    #[must_use]
    pub fn holdout_reading(&self) -> HoldoutReading {
        let (p, n) = self.holdout_examples;
        if p + n == 0 {
            HoldoutReading::Empty
        } else if p < HOLDOUT_MIN_PER_CLASS || n < HOLDOUT_MIN_PER_CLASS {
            HoldoutReading::Thin
        } else {
            HoldoutReading::Sized
        }
    }

    /// The clauses alone, as the evaluator takes them.
    #[must_use]
    pub fn clauses(&self) -> Vec<Clause> {
        self.hypothesis.iter().map(|l| l.clause.clone()).collect()
    }

    /// The text the id hashes: every field, in a fixed order.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut out = String::from("veritas-learn report v2\n");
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
        // New in v2, after every v1 line and in lines of their own: a reader of v1 text that looks
        // up `clause` and `search` finds them where they were.
        let _ = writeln!(
            out,
            "budget\t{}\t{}\t{}",
            self.budget.max_candidates, self.budget.max_evaluations, self.budget.max_steps
        );
        let _ = writeln!(
            out,
            "rejected\t{}\t{}\t{}\t{}",
            s.rejected_support, s.rejected_false_positives, s.skipped_budget, s.skipped_refused
        );
        for line in &self.restrictions {
            let _ = writeln!(out, "restriction\t{line}");
        }
        for (label, positives, negatives) in &self.sources {
            let _ = writeln!(out, "source\t{label}\t{positives}\t{negatives}");
        }
        out
    }

    /// SHA-256 of [`Report::canonical`], in lowercase hex.
    #[must_use]
    pub fn id(&self) -> String {
        hex(&Sha256::digest(self.canonical().as_bytes()))
    }
}
