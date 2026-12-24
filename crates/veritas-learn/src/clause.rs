//! One candidate rule, checked by the evaluator's own parser.

use veritas_infer::{Program, Rule};

use crate::error::LearnError;
use crate::fact::render_atom;

/// Longest clause text accepted, in bytes.
pub const MAX_CLAUSE_BYTES: usize = 1024;

/// A rule with a body: `head :- literal, not literal.`
///
/// It is built only by parsing, and `veritas-infer` has the final say: a clause that is unsafe,
/// breaks stratification or is not exactly one rule is refused here. The canonical text is checked
/// to parse back to the same rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    rule: Rule,
    text: String,
}

impl Clause {
    /// Parse one clause.
    ///
    /// # Errors
    /// [`LearnError::BadClause`] when the text is not exactly one rule with a non-empty body that
    /// the evaluator accepts, [`LearnError::TooLarge`] over [`MAX_CLAUSE_BYTES`].
    pub fn parse(input: &str) -> Result<Self, LearnError> {
        let bad = |reason: &str| LearnError::BadClause {
            text: input.chars().take(80).collect(),
            reason: reason.to_owned(),
        };
        if input.len() > MAX_CLAUSE_BYTES {
            return Err(LearnError::TooLarge {
                what: "a clause",
                limit: MAX_CLAUSE_BYTES,
            });
        }
        let program = Program::parse(input).map_err(|error| bad(&error.to_string()))?;
        let [rule] = program.rules() else {
            return Err(bad("expected exactly one rule"));
        };
        if rule.body.is_empty() {
            return Err(bad("a clause needs a body; a fact is not a rule"));
        }
        let text = render(rule).ok_or_else(|| bad("a string has a control character"))?;
        match Program::parse(&text) {
            Ok(back) if back.rules() == [rule.clone()] => Ok(Self {
                rule: rule.clone(),
                text,
            }),
            _ => Err(bad("it does not survive being written out")),
        }
    }

    /// The canonical text, ending in `.`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The rule, for inspecting its predicates.
    #[must_use]
    pub fn rule(&self) -> &Rule {
        &self.rule
    }
}

fn render(rule: &Rule) -> Option<String> {
    let mut out = render_atom(&rule.head)?;
    out.push_str(" :- ");
    for (i, literal) in rule.body.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        if literal.negated {
            out.push_str("not ");
        }
        out.push_str(&render_atom(&literal.atom)?);
    }
    out.push('.');
    Some(out)
}
