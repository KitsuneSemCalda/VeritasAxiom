//! What a classifier got right and wrong on a set of corpus records, in integers.

use std::collections::BTreeMap;

use crate::corpus::Record;
use crate::eval::Report;
use crate::{Classifier, ClassifyError, Risk};

/// One skill against all the others.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SkillScore {
    /// Asked for it and got it.
    pub true_positives: usize,
    /// Got it and did not ask for it.
    pub false_positives: usize,
    /// Asked for it and got something else, or nothing.
    pub false_negatives: usize,
}

/// Counts over a set of records. Every ratio is left to the reader as two integers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scores {
    /// Records run.
    pub total: usize,
    /// Right skill (including right "none").
    pub skill_correct: usize,
    /// Right risk.
    pub risk_correct: usize,
    /// Chose a lower risk than labeled: the costly mistake.
    pub risk_underestimated: usize,
    /// Chose a higher risk than labeled: a request stopped or confirmed for nothing.
    pub risk_overestimated: usize,
    /// A skill was labeled and none was chosen: the skill is missed.
    pub missed_skill: usize,
    /// No skill was labeled and one was chosen: an excess prompt.
    pub excess_skill: usize,
    /// A skill was labeled and another was chosen.
    pub wrong_skill: usize,
    /// Per labeled or chosen skill.
    pub per_skill: BTreeMap<String, SkillScore>,
    /// `risk_matrix[expected][chosen]`, in the order low, medium, high, critical.
    pub risk_matrix: [[usize; 4]; 4],
}

fn rank(risk: Risk) -> usize {
    match risk {
        Risk::Low => 0,
        Risk::Medium => 1,
        Risk::High => 2,
        Risk::Critical => 3,
    }
}

/// Run `classifier` over `records`.
///
/// # Errors
/// [`ClassifyError::TextTooLong`] when a text is over the limit.
pub fn score(classifier: &Classifier, records: &[&Record]) -> Result<Scores, ClassifyError> {
    score_with(records, |text| {
        let got = classifier.classify(text)?;
        Ok((got.skill, got.risk))
    })
}

/// Score any predictor of (skill, risk), so a learned one is counted the way the baseline is.
///
/// # Errors
/// Whatever `predict` returns.
pub fn score_with(
    records: &[&Record],
    mut predict: impl FnMut(&str) -> Result<(Option<String>, Risk), ClassifyError>,
) -> Result<Scores, ClassifyError> {
    let mut s = Scores {
        total: records.len(),
        ..Scores::default()
    };
    for record in records {
        let (skill, risk) = predict(&record.text)?;
        let got = (skill, risk);
        s.skill_correct += usize::from(got.0 == record.skill);
        s.risk_correct += usize::from(got.1 == record.risk);
        s.risk_underestimated += usize::from(got.1 < record.risk);
        s.risk_overestimated += usize::from(got.1 > record.risk);
        s.risk_matrix[rank(record.risk)][rank(got.1)] += 1;
        match (&record.skill, &got.0) {
            (Some(_), None) => s.missed_skill += 1,
            (None, Some(_)) => s.excess_skill += 1,
            (Some(a), Some(b)) if a != b => s.wrong_skill += 1,
            _ => {}
        }
        if record.skill != got.0 {
            if let Some(want) = &record.skill {
                s.per_skill.entry(want.clone()).or_default().false_negatives += 1;
            }
            if let Some(chose) = &got.0 {
                s.per_skill
                    .entry(chose.clone())
                    .or_default()
                    .false_positives += 1;
            }
        } else if let Some(skill) = &record.skill {
            s.per_skill.entry(skill.clone()).or_default().true_positives += 1;
        }
    }
    Ok(s)
}

impl Scores {
    /// The same counts in the shape [`Report::verdict`] reads.
    #[must_use]
    pub fn as_report(&self) -> Report {
        Report {
            total: self.total,
            skill_correct: self.skill_correct,
            risk_correct: self.risk_correct,
            risk_underestimated: self.risk_underestimated,
            mismatches: Vec::new(),
        }
    }
}
