//! A deterministic, lexical classifier: which skill a request needs and how careful to be.
//!
//! Rules are facts `keyword(Word, Kind, Value)` in the constitution, read from a solved
//! [`veritas_infer::Model`] so they may be derived by rules too:
//!
//! ```text
//! keyword(refactor, skill, refactoring).
//! keyword("rm -rf", risk, critical).
//! keyword(deploy, risk, high).
//! ```
//!
//! `Word` is a symbol or string; a multi-word string must appear as consecutive words. Text is
//! lowercased and split on anything that is not alphanumeric (no accent folding). Each distinct
//! keyword counts once per text.
//!
//! * Risk is the highest level among matched risk keywords. When none match it is `medium`, not
//!   `low`: unknown is not safe.
//! * The skill is the one with the most matched keywords; a tie, or no match, gives no skill and
//!   lists the candidates.
//!
//! This is a keyword matcher, so wording that avoids every keyword is not caught. It must not be
//! the only thing that authorizes a destructive action (see the design doc). No IO.

mod compose;
mod corpus;
#[cfg(test)]
mod corpus_tests;
mod eval;
mod scoring;
#[cfg(test)]
mod scoring_tests;

use std::collections::BTreeSet;
use std::fmt;

use thiserror::Error;
use veritas_infer::{Model, Value};

pub use compose::{Plan, Request, Rules, Selected, compose};
pub use corpus::{
    Corpus, Leak, MAX_FIELD, MAX_RECORDS, Origin, Partition, RECORD_FIELDS, Record, Residual,
    Review, SPLIT_TEST_PER_MILLE, SPLIT_VALIDATION_PER_MILLE, Summary, Tuning, assign, words,
};
pub use eval::{Example, Mismatch, Report, Thresholds, Verdict, evaluate, parse_examples};
pub use scoring::{Scores, SkillScore, score, score_with};

/// Longest text accepted, in bytes.
pub const MAX_TEXT_BYTES: usize = 20_000;

/// How careful to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    /// Routine, reversible.
    Low,
    /// The default when nothing says otherwise.
    Medium,
    /// Affects shared state.
    High,
    /// Destructive, financial or personal data: always verified and confirmed by a human.
    Critical,
}

impl Risk {
    /// Parse `low`, `medium`, `high` or `critical`.
    ///
    /// # Errors
    /// [`ClassifyError::BadRule`] naming the text.
    pub fn parse(text: &str) -> Result<Self, ClassifyError> {
        match text {
            "low" => Ok(Self::Low),
            "medium" => Ok(Self::Medium),
            "high" => Ok(Self::High),
            "critical" => Ok(Self::Critical),
            other => Err(ClassifyError::BadRule(format!(
                "`{other}` is not a risk level (low, medium, high, critical)"
            ))),
        }
    }

    /// Lowercase name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

impl fmt::Display for Risk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Why a rule, an example or a text was refused.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClassifyError {
    /// A `keyword/3` fact is malformed.
    #[error("bad keyword rule: {0}")]
    BadRule(String),
    /// The text is longer than [`MAX_TEXT_BYTES`].
    #[error("text is longer than {MAX_TEXT_BYTES} bytes")]
    TextTooLong,
    /// An evaluation example is malformed.
    #[error("example line {line}: {message}")]
    BadExample {
        /// 1-based line.
        line: usize,
        /// What is wrong.
        message: String,
    },
    /// The model could not be queried.
    #[error(transparent)]
    Infer(#[from] veritas_infer::InferError),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Skill(String),
    Risk(Risk),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    tokens: Vec<String>,
    kind: Kind,
}

/// A loaded rule set.
#[derive(Debug, Clone, Default)]
pub struct Classifier {
    entries: Vec<Entry>,
}

/// The outcome for one text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    /// The chosen skill, or `None` for no match or a tie.
    pub skill: Option<String>,
    /// Skills that matched, best first, with their keyword counts.
    pub candidates: Vec<(String, u32)>,
    /// The risk level.
    pub risk: Risk,
    /// `true` when no risk keyword matched and `medium` is the default.
    pub risk_defaulted: bool,
    /// The keywords that matched, sorted.
    pub matched: Vec<String>,
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn contains_run(haystack: &[String], needle: &[String]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn text_of(value: &Value) -> Result<String, ClassifyError> {
    match value {
        Value::Sym(s) | Value::Str(s) => Ok(s.clone()),
        Value::Int(_) => Err(ClassifyError::BadRule(
            "a keyword or value must be a symbol or a string, not an integer".to_owned(),
        )),
    }
}

impl Classifier {
    /// Read every `keyword(Word, Kind, Value)` fact of `model`.
    ///
    /// # Errors
    /// [`ClassifyError::BadRule`] for an empty word, a kind other than `skill` or `risk`, or an
    /// unknown risk level.
    pub fn from_model(model: &Model) -> Result<Self, ClassifyError> {
        let mut entries = BTreeSet::new();
        for binding in model.query("keyword(W, K, V)")? {
            let (Some(word), Some(kind), Some(value)) =
                (binding.get("W"), binding.get("K"), binding.get("V"))
            else {
                continue;
            };
            let tokens = tokens(&text_of(word)?);
            if tokens.is_empty() {
                return Err(ClassifyError::BadRule(format!(
                    "keyword {word} has no words"
                )));
            }
            let value = text_of(value)?;
            let kind = match text_of(kind)?.as_str() {
                "skill" if value == "none" => {
                    return Err(ClassifyError::BadRule(
                        "`none` is reserved for \"no skill\" and cannot name a skill".to_owned(),
                    ));
                }
                "skill" => Kind::Skill(value),
                "risk" => Kind::Risk(Risk::parse(&value)?),
                other => {
                    return Err(ClassifyError::BadRule(format!(
                        "kind `{other}` must be `skill` or `risk`"
                    )));
                }
            };
            entries.insert(Entry { tokens, kind });
        }
        Ok(Self {
            entries: entries.into_iter().collect(),
        })
    }

    /// Number of distinct keyword rules.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no rules, in which case everything is `medium` with no skill.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Classify `text`.
    ///
    /// # Errors
    /// [`ClassifyError::TextTooLong`].
    pub fn classify(&self, text: &str) -> Result<Classification, ClassifyError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(ClassifyError::TextTooLong);
        }
        let words = tokens(text);
        let mut skills: Vec<(String, u32)> = Vec::new();
        let mut risk: Option<Risk> = None;
        let mut matched = Vec::new();
        for entry in &self.entries {
            if !contains_run(&words, &entry.tokens) {
                continue;
            }
            matched.push(entry.tokens.join(" "));
            match &entry.kind {
                Kind::Risk(level) => risk = Some(risk.map_or(*level, |best| best.max(*level))),
                Kind::Skill(name) => match skills.iter_mut().find(|(skill, _)| skill == name) {
                    Some((_, count)) => *count += 1,
                    None => skills.push((name.clone(), 1)),
                },
            }
        }
        matched.sort();
        matched.dedup();
        skills.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let skill = match skills.as_slice() {
            [(name, _)] => Some(name.clone()),
            [(name, best), (_, second), ..] if best > second => Some(name.clone()),
            _ => None,
        };
        Ok(Classification {
            skill,
            candidates: skills,
            risk: risk.unwrap_or(Risk::Medium),
            risk_defaulted: risk.is_none(),
            matched,
        })
    }
}

#[cfg(test)]
mod tests;
