//! Measuring the classifier against examples labeled by the operator.

use serde_json::Value as Json;

use crate::{Classifier, ClassifyError, Risk};

/// One labeled request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Example {
    /// 1-based line in the file, for reports.
    pub line: usize,
    /// The request text.
    pub text: String,
    /// The expected skill, or `None` when no skill should be chosen.
    pub skill: Option<String>,
    /// The expected risk level.
    pub risk: Risk,
}

/// Minimum accuracy, as whole percents, before the keyword baseline is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// Skill accuracy.
    pub skill_percent: u64,
    /// Risk accuracy.
    pub risk_percent: u64,
    /// Most examples, as whole percents, whose risk may be lower than the label: the costly
    /// mistake gets its own ceiling on top of the overall accuracy.
    pub risk_underestimated_max_percent: u64,
    /// Fewest examples a verdict needs.
    pub min_examples: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            skill_percent: 85,
            risk_percent: 95,
            risk_underestimated_max_percent: 2,
            min_examples: 50,
        }
    }
}

/// Parse JSON Lines: one object per line with string fields `text`, `skill` (`"none"` for no
/// skill) and `risk`. Blank lines are skipped; unknown fields are refused so typos show up.
///
/// # Errors
/// [`ClassifyError::BadExample`] with the line number.
pub fn parse_examples(source: &str) -> Result<Vec<Example>, ClassifyError> {
    let mut out = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let line = index + 1;
        if raw.trim().is_empty() {
            continue;
        }
        let bad = |message: &str| ClassifyError::BadExample {
            line,
            message: message.to_owned(),
        };
        let Json::Object(fields) = serde_json::from_str(raw).map_err(|e| bad(&e.to_string()))?
        else {
            return Err(bad("expected a JSON object"));
        };
        if let Some(extra) = fields
            .keys()
            .find(|key| !matches!(key.as_str(), "text" | "skill" | "risk"))
        {
            return Err(bad(&format!("unknown field `{extra}`")));
        }
        let field = |name: &str| {
            fields
                .get(name)
                .and_then(Json::as_str)
                .ok_or_else(|| bad(&format!("`{name}` must be a string")))
        };
        let skill = field("skill")?;
        out.push(Example {
            line,
            text: field("text")?.to_owned(),
            skill: (skill != "none").then(|| skill.to_owned()),
            risk: Risk::parse(field("risk")?).map_err(|e| bad(&e.to_string()))?,
        });
    }
    Ok(out)
}

/// One wrong answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// Line of the example.
    pub line: usize,
    /// The start of the request text.
    pub excerpt: String,
    /// Expected and chosen skill (`None` is no skill).
    pub skill: (Option<String>, Option<String>),
    /// Expected and chosen risk.
    pub risk: (Risk, Risk),
}

/// Results of running a [`Classifier`] over examples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Examples run.
    pub total: usize,
    /// Examples with the right skill.
    pub skill_correct: usize,
    /// Examples with the right risk.
    pub risk_correct: usize,
    /// Examples where the chosen risk was lower than the expected one: the costly mistake.
    pub risk_underestimated: usize,
    /// Every example that was wrong in skill or risk.
    pub mismatches: Vec<Mismatch>,
}

/// Whether the baseline meets its [`Thresholds`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Both accuracies are high enough.
    Pass,
    /// Too few examples to say.
    TooFewExamples,
    /// An accuracy is below its threshold: evaluate a model backend.
    Fail,
}

impl Report {
    /// Apply `thresholds` with integer arithmetic, no rounding.
    #[must_use]
    pub fn verdict(&self, thresholds: Thresholds) -> Verdict {
        let total = u64::try_from(self.total).unwrap_or(u64::MAX);
        let enough = |correct: usize, percent: u64| {
            u64::try_from(correct).unwrap_or(0).saturating_mul(100) >= total.saturating_mul(percent)
        };
        let few_underestimates = u64::try_from(self.risk_underestimated)
            .unwrap_or(u64::MAX)
            .saturating_mul(100)
            <= total.saturating_mul(thresholds.risk_underestimated_max_percent);
        if self.total < thresholds.min_examples {
            Verdict::TooFewExamples
        } else if enough(self.skill_correct, thresholds.skill_percent)
            && enough(self.risk_correct, thresholds.risk_percent)
            && few_underestimates
        {
            Verdict::Pass
        } else {
            Verdict::Fail
        }
    }
}

/// Run `classifier` over `examples`.
///
/// # Errors
/// [`ClassifyError::TextTooLong`] when an example text exceeds the limit.
pub fn evaluate(classifier: &Classifier, examples: &[Example]) -> Result<Report, ClassifyError> {
    let mut report = Report {
        total: examples.len(),
        skill_correct: 0,
        risk_correct: 0,
        risk_underestimated: 0,
        mismatches: Vec::new(),
    };
    for example in examples {
        let got = classifier.classify(&example.text)?;
        let skill_ok = got.skill == example.skill;
        let risk_ok = got.risk == example.risk;
        report.skill_correct += usize::from(skill_ok);
        report.risk_correct += usize::from(risk_ok);
        report.risk_underestimated += usize::from(got.risk < example.risk);
        if !(skill_ok && risk_ok) {
            report.mismatches.push(Mismatch {
                line: example.line,
                excerpt: example.text.chars().take(80).collect(),
                skill: (example.skill.clone(), got.skill),
                risk: (example.risk, got.risk),
            });
        }
    }
    Ok(report)
}
